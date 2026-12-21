// The link is a capability to control this host. Keep the key in this closure
// for reconnects, never in cookies, persistent storage, HTTP paths or logs.
import { mobile } from "./mobile.js";
import { browsers } from "./browser.js";
import { heartbeat, paired, forget, scanCode, stopCamera, Remote, initialize } from "./pair.js";

if (window.top !== window.self) throw new Error("Open Cormac in a separate tab.");
let key = location.hash.slice(1);
history.replaceState(null, "", location.pathname);
let remote, invitation;
const cancel = document.querySelector("#cancel");
const scan = document.querySelector("#scan");
const approval = document.querySelector("#approval");
const saved = document.querySelector("#saved");
const cover = document.querySelector("#cover");
const workspace = document.querySelector("#workspace");
const canvas = document.querySelector("canvas");
const form = document.querySelector("form");
const field = document.querySelector("input");
let monitor, socket, retry, started = false, active = 0, serial = 0, delay = 500;
let inbox = [], queued = 0;

function show(message, login = false, busy = true) {
    approval.hidden = true;
    saved.hidden = true;
    cancel.hidden = !remote;
    scan.hidden = true;
    workspace.inert = true;
    cover.hidden = false;
    document.querySelector("#status").textContent = message;
    document.querySelector("progress").hidden = login || !busy;
    form.hidden = !login;
    if (login) field.focus();
}

function reset() {
    monitor?.stop();
    monitor = null;
    clearTimeout(retry);
    const old = socket;
    socket = null;
    active = 0;
    inbox = [];
    queued = 0;
    old?.close();
    panes.disconnect();
    touch.clearTouch();
}

function fail(message) {
    reset();
    key = "";
    show(message, false, false);
}

function size(data) {
    return typeof data === "string" ? 2 * data.length : data.byteLength;
}

function transmit(data) {
    if (!active || socket?.readyState !== WebSocket.OPEN || socket.bufferedAmount > 4194304) return false;
    socket.send(data);
    return true;
}

function openSocket(pane) {
    if (remote) return remote.open(pane);
    const route = pane ? "/v1/browser/" + pane : "/v1/ws";
    const socket = new WebSocket("ws://" + location.host + route);
    socket.addEventListener("open", () => socket.send(key), {once:true});
    return socket;
}
const panes = browsers(workspace, id => active ? openSocket(id) : null);
const touch = mobile(canvas, workspace);
globalThis.Cormac = {
    ...touch,
    ...panes.api,
    epoch: () => active,
    take() {
        const next = inbox.shift();
        if (next !== undefined) queued -= size(next);
        return next;
    },
    submit: transmit,
    write: transmit,
    connected(checkConnection) {
        if (cover.hidden) return;
        delay = 500;
        if (checkConnection) monitor = heartbeat(socket, () => {
            reset();
            if (sessionEnded()) return;
            show("The host stopped responding. Reconnecting…");
            retry = setTimeout(connect, delay);
        });
        cover.hidden = true;
        workspace.inert = false;
        canvas.focus();
        panes.resume();
    },
    resync() { socket?.close(); },
    incompatible() { fail("The host and web client are incompatible. Rebuild the web client and open a fresh link."); },
};

function sessionEnded() {
    if (!remote?.temporary) return false;
    remote = null;
    show("One-time access ended. Pair again on the host to reconnect.", false, false);
    cancel.textContent = "Back to devices";
    cancel.hidden = false;
    return true;
}

function connect() {
    reset();
    if (sessionEnded()) return;
    show("Connecting to the host…");
    const ws = openSocket();
    socket = ws;
    ws.binaryType = "arraybuffer";
    ws.onmessage = ({ data }) => {
        if (socket !== ws) return;
        monitor?.received();
        if (data === "pong") return;
        if (!active) active = ++serial;
        queued += size(data);
        if (queued > 256 * 1024 * 1024 || inbox.length >= 4096) {
            ws.close();
            return;
        }
        inbox.push(data);
    };
    ws.onclose = ({ code }) => {
        if (socket !== ws) return;
        reset();
        if (sessionEnded()) return;
        if (code === 1008) {
            key = "";
            if (remote) {
                remote = null;
                show("Access was declined, revoked or expired. Pair again on the host.", false, false);
                cancel.textContent = "Back to devices";
                cancel.hidden = false;
            } else {
                login("This link has expired. Copy a new web link from Cormac on the host.");
            }
            return;
        }
        show("Connection lost. Reconnecting to the host…");
        retry = setTimeout(connect, delay);
        delay = Math.min(delay * 2, 8000);
    };
}

async function start() {
    if (!started) {
        show("Loading the WebGPU workspace…");
        try {
            if (!navigator.gpu || !await navigator.gpu.requestAdapter()) {
                fail("WebGPU is unavailable. Use a WebGPU browser with hardware acceleration enabled.");
                return;
            }
            const { default: init } = await import("./cormac.js");
            await initialize(init, "cormac");
        } catch (error) {
            // winit transfers control to the browser event loop with this sentinel.
            if (!String(error).includes("Using exceptions for control flow")) {
                console.error(error);
                fail("Could not start Cormac. Check WebGPU support and rebuild the web client.");
                return;
            }
        }
        started = true;
    }
    connect();
}

function useRemote(device, ticket) {
    remote = new Remote(device, ticket, (text, code) => {
        if (!remote) return;
        show(text, false, false);
        approval.textContent = code ? code.slice(0,3) + " " + code.slice(3) : "";
        approval.hidden = !code;
    });
    invitation = undefined;
    start();
}

async function login(message) {
    show(message || "Open Remote Devices on the host to pair, or paste a private link.", true);
    field.placeholder = "Pairing code or private link";
    field.type = "password";
    field.maxLength = 1024;
    field.setAttribute("aria-label", "Private link");
    form.querySelector("button").textContent = "Connect";
    scan.hidden = false;
    const known = await paired().catch(() => []);
    if (form.hidden || invitation) return;
    saved.replaceChildren();
    for (const device of known) {
        const row = document.createElement("div");
        const connect = document.createElement("button");
        const remove = document.createElement("button");
        connect.textContent = "Connect · " + device.host.slice(0, 10);
        connect.title = device.name + " on " + device.host;
        connect.onclick = () => useRemote(device);
        remove.textContent = "Forget";
        remove.className = "secondary";
        remove.onclick = async () => {
            if (!confirm("Forget this host on this browser? You will need to pair again.")) return;
            await forget(device.host);
            row.remove();
        };
        row.append(connect, remove);
        saved.append(row);
    }
    saved.hidden = !known.length;
}

function route(value) {
    const input = value.trim().split("#").pop();
    key = "";
    const match = /^pair=([a-f0-9]{64})\.([\w-]{32})$/.exec(input);
    if (match) {
        invitation = {host:match[1], ticket:match[2]};
        show("Name this device, then compare the code on the host. Pair only with a host you trust.", true);
        cancel.hidden = false;
        field.type = "text";
        field.maxLength = 40;
        field.placeholder = "Device name";
        field.setAttribute("aria-label", "Device name");
        field.value = "";
        form.querySelector("button").textContent = "Pair";
    } else if (/^[\w-]{43}$/.test(input) && location.hostname === "127.0.0.1") {
        key = input;
        start();
    } else login(input ? "Use a valid pairing link from the host." : undefined);
}

form.onsubmit = async event => {
    event.preventDefault();
    const text = field.value.trim();
    if (!text) return;
    if (invitation && !/[\p{L}\p{N}]/u.test(text)) {
        document.querySelector("#status").textContent = "Enter a device name containing a letter or number.";
        field.focus();
        return;
    }
    field.value = "";
    if (!invitation) return route(text);
    const {host, ticket} = invitation;
    show("Preparing device…");
    const known = await paired().catch(() => []);
    const seed = known.find(entry => entry.host === host)?.seed ?? crypto.getRandomValues(new Uint8Array(32));
    useRemote({host, name:text, seed}, ticket);
};
scan.onclick = async () => {
    show("Point the camera at the QR code on the host.", false, false);
    cancel.hidden = false;
    try { await scanCode(route); }
    catch {
        stopCamera();
        login("Camera unavailable. Paste the invitation from the host instead.");
    }
};
cancel.onclick = () => {
    stopCamera();
    reset();
    location.reload();
};
window.addEventListener("pagehide", () => { stopCamera(); reset(); });
window.addEventListener("pageshow", event => {
    if (event.persisted) {
        if (remote || key) start();
        else location.reload();
    }
});
route(key);

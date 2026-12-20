// The link is a capability to control this Mac. Keep the key in this closure
// for reconnects, never in cookies, persistent storage, HTTP paths or logs.
import { browsers } from "/browser.js";

let key = location.hash.slice(1);
history.replaceState(null, "", "/");
const cover = document.querySelector("#cover");
const workspace = document.querySelector("#workspace");
const canvas = document.querySelector("canvas");
const form = document.querySelector("form");
const field = document.querySelector("input");
let socket, retry, started = false, active = 0, serial = 0, delay = 500;
let inbox = [], queued = 0;

function show(message, login = false, busy = true) {
    workspace.inert = true;
    cover.hidden = false;
    document.querySelector("#status").textContent = message;
    document.querySelector("progress").hidden = login || !busy;
    form.hidden = !login;
    if (login) field.focus();
}

function reset() {
    clearTimeout(retry);
    const old = socket;
    socket = null;
    active = 0;
    inbox = [];
    queued = 0;
    old?.close();
    panes.disconnect();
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

const panes = browsers(workspace, () => active ? key : "");
globalThis.Cormac = {
    ...panes.api,
    epoch: () => active,
    take() {
        const next = inbox.shift();
        if (next !== undefined) queued -= size(next);
        return next;
    },
    submit: transmit,
    write: transmit,
    connected() {
        if (cover.hidden) return;
        delay = 500;
        cover.hidden = true;
        workspace.inert = false;
        canvas.focus();
        panes.resume();
    },
    resync() { socket?.close(); },
    incompatible() { fail("The host and web client are incompatible. Rebuild the web client and open a fresh link."); },
};

function connect() {
    reset();
    show("Connecting to your Mac…");
    const ws = new WebSocket("ws://" + location.host + "/v1/ws");
    socket = ws;
    ws.binaryType = "arraybuffer";
    ws.onopen = () => {
        if (socket === ws) ws.send(key);
    };
    ws.onmessage = ({ data }) => {
        if (socket !== ws) return;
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
        if (code === 1008) {
            key = "";
            show("This link has expired. Copy a new web link from Cormac on your Mac.", true);
            return;
        }
        show("Connection lost. Reconnecting to your Mac…");
        retry = setTimeout(connect, delay);
        delay = Math.min(delay * 2, 8000);
    };
}

async function start() {
    if (!/^[\w-]{43}$/.test(key)) {
        show("Choose Copy Web Link in Cormac’s Workspace menu on your Mac, then paste the link here.", true);
        return;
    }
    if (!started) {
        show("Loading the WebGPU workspace…");
        try {
            if (!navigator.gpu || !await navigator.gpu.requestAdapter()) {
                fail("WebGPU is unavailable. Use a WebGPU browser with hardware acceleration enabled.");
                return;
            }
            const { default: init } = await import("/cormac.js");
            await init();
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

form.onsubmit = event => {
    event.preventDefault();
    key = field.value.trim().split("#").pop();
    field.value = "";
    start();
};
window.addEventListener("pagehide", reset);
window.addEventListener("pageshow", event => { if (event.persisted) start(); });
start();

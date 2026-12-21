// Load iroh and the camera decoder only when a remote connection is requested.
// Static hosts only need to serve ordinary files. The app bundle uses
// negotiated gzip and the deployment archive contains precompressed bytes.
export async function initialize(init, name) {
    if (!document.documentElement.hasAttribute("data-packed")) return init();
    const response = await fetch("./" + name + ".bin");
    if (!response.ok) throw new Error("Missing " + name + " client");
    const body = response.body.pipeThrough(new DecompressionStream("gzip"));
    return init({module_or_path:new Response(body, {headers:{"Content-Type":"application/wasm"}})});
}

let loading;
function transport() {
    return loading ??= import("./link.js").then(async module => {
        await initialize(module.default, "link");
        return module;
    });
}

// Device keys belong to this origin and this host. Never store invitation or
// loopback credentials. The origin serving these scripts must be trusted.
async function devices(mode, operation) {
    const db = await new Promise((resolve, reject) => {
        const req = indexedDB.open("Cormac devices", 1);
        req.onupgradeneeded = () => req.result.createObjectStore("macs", {keyPath:"host"});
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error);
    });
    try {
        return await new Promise((resolve, reject) => {
            const tx = db.transaction("macs", mode);
            const req = operation(tx.objectStore("macs"));
            tx.oncomplete = () => resolve(req.result);
            tx.onabort = () => reject(tx.error);
        });
    } finally { db.close(); }
}

export function paired() {
    return devices("readonly", store => store.getAll());
}
export function forget(host) {
    return devices("readwrite", store => store.delete(host));
}

let camera, scanning = 0;
export function stopCamera() {
    scanning++;
    camera?.getTracks().forEach(track => track.stop());
    camera = null;
    const video = document.querySelector("video");
    video.srcObject = null;
    video.hidden = true;
}

export async function scanCode(found) {
    stopCamera();
    const id = scanning;
    const video = document.querySelector("video");
    const stream = await navigator.mediaDevices.getUserMedia({video:{facingMode:"environment"}});
    if (id !== scanning) {
        stream.getTracks().forEach(t => t.stop());
        return;
    }
    camera = stream;
    video.srcObject = stream;
    video.hidden = false;
    await video.play();
    const {scan} = await transport();
    const canvas = document.createElement("canvas");
    const ctx = canvas.getContext("2d", {willReadFrequently:true});
    while (id === scanning) {
        const side = Math.min(video.videoWidth, video.videoHeight);
        if (side) {
            const n = Math.min(side, 640);
            canvas.width = canvas.height = n;
            ctx.drawImage(video,(video.videoWidth-side)/2,(video.videoHeight-side)/2,side,side,0,0,n,n);
            const pixels = ctx.getImageData(0,0,n,n).data;
            const gray = new Uint8Array(n*n);
            for (let i=0; i<gray.length; i++) gray[i] = pixels[4*i+1];
            const text = scan(n, n, gray);
            if (text) {
                stopCamera();
                found(text);
                return;
            }
        }
        await new Promise(resolve => setTimeout(resolve, 200));
    }
}

// One authenticated QUIC connection, with an independent bidirectional stream
// for the workspace and each Host pane. Preserve the existing socket API.
export class Remote {
    constructor(device, invite, status) {
        this.device = device;
        this.invite = invite;
        this.status = status;
    }
    open(pane) {
        return new Stream(this, pane);
    }
    async dial() {
        const module = await transport();
        return module.dial(this.device.host, this.device.seed);
    }
    async accepted(temporary) {
        this.temporary = temporary;
        if (!this.invite) return;
        this.invite = undefined;
        if (temporary) return;
        try {
            await devices("readwrite", store => store.put(this.device));
        } catch {
            this.status("Storage is unavailable. You’ll need to pair again after closing this tab.");
        }
    }
}

class Stream {
    readyState = WebSocket.CONNECTING;
    bufferedAmount = 0;
    writes = Promise.resolve();
    constructor(remote, pane) {
        this.remote = remote;
        this.pane = pane;
        this.binaryType = "blob";
        this.timer = setTimeout(() => this.close(), 30000);
        this.run().catch(() => this.close(this.peer?.denied() ? 1008 : 1006));
    }
    async run() {
        const remote = this.remote;
        if (this.pane) {
            this.peer = remote.peer;
        } else {
            const peer = await remote.dial();
            if (this.readyState === WebSocket.CLOSED) {
                peer.close();
                return;
            }
            this.peer = remote.peer = peer;
        }
        const stream = await this.peer.open(this.pane, this.pane ? undefined : remote.invite, remote.device.name);
        const reader = stream.take_reader();
        const writer = stream.take_writer();
        stream.free();
        if (this.readyState === WebSocket.CLOSED) {
            reader.free();
            writer.free();
            return;
        }
        this.writer = writer;
        try {
            let answer = await reader.read();
            if (typeof answer === "string" && answer.startsWith("pending:")) {
                clearTimeout(this.timer);
                this.timer = setTimeout(() => this.close(1008), 181000);
                remote.status("Compare this code and approve on the host", answer.slice(8));
                answer = await reader.read();
            }
            if (this.readyState === WebSocket.CLOSED) return;
            if (answer !== "ok" && (answer !== "once" || this.pane || !remote.invite)) return this.close(1008);
            clearTimeout(this.timer);
            if (!this.pane) await remote.accepted(answer === "once");
            if (this.readyState === WebSocket.CLOSED) return;
            this.readyState = WebSocket.OPEN;
            this.onopen?.();
            while (this.readyState === WebSocket.OPEN) {
                const data = await reader.read();
                if (this.readyState !== WebSocket.OPEN) break;
                this.onmessage?.({data: typeof data === "string" || this.binaryType === "arraybuffer" ?
                    data : new Blob([data])});
            }
        } finally { reader.free(); }
    }
    send(data) {
        if (this.readyState !== WebSocket.OPEN) return;
        // wasm-bindgen's view into Bevy memory is valid only for this call.
        const payload = typeof data === "string" ? data : data.slice();
        const n = typeof payload === "string" ? payload.length*2 : payload.byteLength;
        this.bufferedAmount += n;
        if (this.bufferedAmount > 6*1024*1024) return this.close();
        this.writes = this.writes.then(async () => {
            if (this.readyState === WebSocket.OPEN) await this.writer.write(payload);
            this.bufferedAmount -= n;
        }).catch(() => this.close());
    }
    close(code = 1006) {
        if (this.readyState === WebSocket.CLOSED) return;
        this.readyState = WebSocket.CLOSED;
        clearTimeout(this.timer);
        this.writes.then(() => this.writer?.free());
        if (!this.pane && this.peer) {
            this.peer.close();
            if (this.remote.peer === this.peer) this.remote.peer = null;
        }
        this.onclose?.({code});
    }
}

// A suspended tab or a sleeping laptop can retain an apparently open socket.
// Probe on wake and only reconnect after a fresh, unanswered foreground probe.
export function heartbeat(socket, lost, clock = window, page = document) {
    let timer, pending = false, stopped = false;
    function schedule(callback, ms) {
        clock.clearTimeout(timer);
        if (!stopped && !page.hidden) timer = clock.setTimeout(callback, ms);
    }
    function received() {
        pending = false;
        schedule(probe, 20000);
    }
    function probe() {
        if (stopped || page.hidden) return;
        const sent = clock.Date.now();
        pending = true;
        schedule(() => {
            if (!pending || stopped || page.hidden) return;
            // Do not count time asleep against the host.
            if (clock.Date.now() - sent > 30000) return probe();
            stop();
            lost();
        }, 15000);
        if (socket.readyState === 1) socket.send("ping");
    }
    function wake() {
        clock.clearTimeout(timer);
        pending = false;
        if (!page.hidden) probe();
    }
    function stop() {
        stopped = true;
        clock.clearTimeout(timer);
        page.removeEventListener("visibilitychange", wake);
        clock.removeEventListener("online", wake);
    }
    page.addEventListener("visibilitychange", wake);
    clock.addEventListener("online", wake);
    received();
    return {received, stop};
}

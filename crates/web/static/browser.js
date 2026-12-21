// The canvas owns workspace layout. Retain each DOM surface across scrolling,
// minimap transitions and project changes so forms and history stay intact.
export function browsers(workspace, openBrowser) {
    const pages = new Map(), events = [];
    function layout(data) {
        const keep = new Set();
        for (const pane of JSON.parse(data)) {
            keep.add(pane.id);
            if (!pages.has(pane.id) && pane.bounds) {
                const emit = (kind, value = "") => events.push(JSON.stringify({id:pane.id, kind, value}));
                pages.set(pane.id, new Page(workspace, pane.id, openBrowser, emit));
            }
            pages.get(pane.id)?.place(pane);
        }
        for (const [id, page] of pages) {
            if (keep.has(id)) continue;
            page.destroy();
            pages.delete(id);
        }
    }
    // A cross-origin iframe cannot bubble its clicks to the parent document.
    window.addEventListener("blur", () => setTimeout(() => {
        for (const page of pages.values()) {
            if (document.activeElement === page.frame) page.activate();
        }
    }, 0));
    document.addEventListener("visibilitychange", () => {
        for (const page of pages.values()) page.visibility();
    });
    return {
        api: {
            browserLayout: layout,
            browserTheme(data) {
                for (const [name, color] of JSON.parse(data)) {
                    workspace.style.setProperty("--" + name, color);
                }
            },
            browserMotion(id, action) {
                const page = pages.get(id);
                if (!page) return;
                if (action === "address") {
                    page.field.focus();
                    page.field.select();
                } else if (["reload","back","forward"].includes(action)) page[action].click();
            },
            browserEvent: () => events.shift(),
            browserAddress: (id, url, error) => pages.get(id)?.submit(url, error),
        },
        disconnect() {
            events.length = 0;
            for (const page of pages.values()) page.disconnect();
        },
        resume() {
            for (const page of pages.values()) page.resume();
        },
    };
}

function icon(path, size = 17) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor"
        stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${path}"/></svg>`;
}

function checked(value) {
    try {
        const url = new URL(value);
        if (["http:", "https:"].includes(url.protocol) && !url.username && !url.password &&
            url.origin !== location.origin && value.length <= 16384) return url;
    } catch { /* Show an inline error for unsupported saved addresses. */ }
}

class Page {
    constructor(workspace, id, openBrowser, emit) {
        this.id = id;
        this.openBrowser = openBrowser;
        this.emit = emit;
        this.mode = "embed";
        this.history = [];
        this.cursor = -1;
        this.pending = [];
        this.url = "";
        const root = this.root = document.createElement("section");
        root.className = "browser";
        root.setAttribute("aria-label", "Browser pane");
        root.innerHTML = `
            <nav aria-label="Browser controls">
                <button title="Back" aria-label="Back">${icon("M15 5l-7 7 7 7")}</button>
                <button title="Forward" aria-label="Forward">${icon("M9 5l7 7-7 7")}</button>
                <button title="Reload" aria-label="Reload">${icon("M20 5v6h-6 M20 11a8 8 0 1 0-2 7")}</button>
                <input aria-label="Web address" placeholder="Search or enter an address" spellcheck="false" autocomplete="off">
                <div class="modes">
                    <button title="Embed this page on your device">Embed</button>
                    <button title="Stream a browser running on the workspace host">Host</button>
                </div>
                <button title="Open on this device" aria-label="Open on this device">${icon("M14 4h6v6 M20 4l-9 9 M17 13v6H5V7h6")}</button>
            </nav>
            <div class="stage">
                <img hidden draggable="false" tabindex="0" alt="Interactive host browser">
                <div class="welcome">
                    ${icon("M2 12a10 10 0 1 0 20 0a10 10 0 1 0-20 0M2 12h20M12 2c-5 5-5 15 0 20 5-5 5-15 0-20", 46)}
                    <h2></h2><p></p>
                </div>
            </div>
            <footer><span role="status"></span><button hidden>Try Host</button></footer>`;
        workspace.append(root);
        this.field = root.querySelector("input");
        this.stage = root.querySelector(".stage");
        this.image = root.querySelector("img");
        this.welcome = root.querySelector(".welcome");
        this.footer = root.querySelector("footer");
        [this.back, this.forward, this.reload, this.embed, this.host, this.open, this.tryHost] =
            root.querySelectorAll("button");
        this.back.onclick = () => this.go(-1);
        this.forward.onclick = () => this.go(1);
        this.reload.onclick = () => {
            this.retries = 0;
            if (this.socket?.readyState === WebSocket.OPEN) this.send({type:"reload"});
            else this.load();
        };
        this.embed.onclick = () => this.switchMode("embed");
        this.tryHost.onclick = this.host.onclick = () => this.switchMode("host");
        this.open.onclick = () => {
            if (checked(this.url)) window.open(this.url, "_blank", "noopener,noreferrer");
        };
        this.field.onblur = () => { this.field.value = this.url; };
        this.field.onkeydown = e => {
            if (e.key === "Enter" && !e.isComposing) {
                e.preventDefault();
                this.emit("address", this.field.value);
            }
            if (e.key === "Escape") {
                this.field.value = this.url;
                this.field.blur();
                this.status();
            }
        };
        root.onpointerdown = root.onfocusin = () => this.activate();
        for (const name of ["keydown","keyup","wheel","pointerdown","pointerup"]) {
            root.addEventListener(name, e => e.stopPropagation());
        }
        root.addEventListener("keydown", e => {
            if (this.vim && e.ctrlKey && e.code === "Semicolon" && !e.metaKey && !e.altKey) {
                e.stopImmediatePropagation();
                e.preventDefault();
                if (!e.repeat) this.emit("vim");
            }
        }, true);
        installInput(this);
        this.resize = new ResizeObserver(() => this.measure());
        this.resize.observe(this.stage);
        // Browser zoom and changing monitors can change devicePixelRatio
        // without changing the pane's logical dimensions.
        this.displayChanged = () => { if (this.visible) this.measure(); };
        window.addEventListener("resize", this.displayChanged);
    }

    activate() {
        if (!this.active && !this.root.hidden) this.emit("activate");
    }

    place({url, profile, bounds, active, light, vim, normal}) {
        if (this.profile !== profile) {
            this.disconnect();
            this.profile = profile;
            this.chosen = !!profile;
            this.mode = profile ? "host" : "embed";
            this.embed.disabled = !!profile;
            this.embed.title = profile ? "Choose Auto in the card profile menu to use Embed" : "Embed on this device";
            this.model = undefined;
            this.pending = [];
            this.history = [];
            this.cursor = -1;
        }
        this.vim = vim;
        if (normal && bounds) document.querySelector("canvas").focus();
        const focus = active && !this.active;
        this.active = active;
        this.root.classList.toggle("light", light);
        this.root.hidden = !bounds;
        if (bounds) {
            const [x,y,w,h] = bounds;
            Object.assign(this.root.style, {left:"calc("+x+"px + env(safe-area-inset-left))", top:"calc("+y+"px + env(safe-area-inset-top))", width:w+"px", height:h+"px"});
        }
        if (this.model !== url) {
            this.model = url;
            const index = this.pending.indexOf(url);
            if (index >= 0) this.pending.splice(0, index+1);
            else {
                this.pending = [];
                this.visit(url);
            }
        }
        this.visibility();
        if (focus && bounds && !url) this.field.focus();
    }

    submit(url, error) {
        if (error || !checked(url)) {
            this.status(error || "Cannot open the workspace server inside itself.");
            this.field.select();
            return false;
        }
        if (url !== this.model || this.pending.length) {
            this.pending.push(url);
            if (this.pending.length > 32) this.pending.shift();
        }
        this.field.blur();
        this.visit(url);
        return true;
    }

    visit(url) {
        const target = checked(url);
        if (target && !this.chosen) {
            const local = ["localhost", "[::1]", "0.0.0.0"].includes(target.hostname) ||
                target.hostname.endsWith(".localhost") || /^127\.\d+\.\d+\.\d+$/.test(target.hostname);
            const search = target.hostname === "duckduckgo.com";
            this.mode = local || search ? "host" : "embed";
            // Keep a host session on the host through redirects to other sites.
            if (this.mode === "host") this.chosen = true;
        }
        this.url = url;
        this.field.value = url;
        if (target && this.history[this.cursor] !== url) {
            this.history.splice(++this.cursor, Infinity, url);
        }
        if (this.mode === "host" && target && this.socket?.readyState === WebSocket.OPEN) {
            // The workspace command navigates the shared renderer once. A
            // model update may also be a redirect or an in-page navigation.
            this.status();
        } else this.load();
    }

    go(delta) {
        if (this.mode === "host") {
            this.send({type:delta < 0 ? "back" : "forward"});
        } else {
            this.cursor += delta;
            this.emit("address", this.history[this.cursor]);
        }
    }

    switchMode(mode) {
        this.chosen = true;
        if (this.mode === mode) return;
        this.mode = mode;
        this.load();
    }

    status(text) {
        const host = this.mode === "host";
        this.footer.classList.toggle("live", host && !this.image.hidden);
        this.footer.querySelector("span").textContent = text ??
            (host ? "Shared Host  ·  " + (this.profile === "temporary" || !this.profile ? "Temporary" : "Profile " + this.profile) : "Embedded on this device");
        this.tryHost.hidden = host || !this.frame;
    }

    note(title, detail) {
        this.image.hidden = true;
        this.welcome.hidden = false;
        this.welcome.querySelector("h2").textContent = title;
        this.welcome.querySelector("p").textContent = detail;
    }

    load() {
        this.disconnect();
        this.frame?.remove();
        this.frame = null;
        this.emit("title");
        this.visible = !this.root.hidden && !document.hidden;
        const host = this.mode === "host";
        this.host.setAttribute("aria-pressed", host);
        this.embed.setAttribute("aria-pressed", !host);
        this.back.disabled = host || this.cursor <= 0;
        this.forward.disabled = host || this.cursor + 1 >= this.history.length;
        this.open.disabled = this.reload.disabled = !checked(this.url);
        this.status();
        if (!this.url) {
            this.note("Browse the web", "Enter an address above. Localhost opens on the workspace host by default.");
        } else if (!checked(this.url)) {
            this.note("Address unavailable", "Use an HTTP or HTTPS address. To preview local files, run a development server in a terminal.");
        } else if (host) {
            this.note("Connecting to host…", "Joining this pane’s browser on the workspace host.");
            this.resume();
        } else {
            const frame = this.frame = document.createElement("iframe");
            frame.title = "Embedded page";
            frame.setAttribute("sandbox", "allow-scripts allow-forms allow-same-origin");
            frame.referrerPolicy = "no-referrer";
            frame.src = this.url;
            this.welcome.hidden = true;
            this.stage.append(frame);
            this.status("Embedded on this device  ·  Page blocked?");
        }
    }

    send(action) {
        if (this.socket?.readyState === WebSocket.OPEN) {
            this.socket.send(JSON.stringify(action));
        }
    }

    measure() {
        if (!this.stage.clientWidth || !this.stage.clientHeight) return;
        this.width = Math.min(1920, Math.max(120, this.stage.clientWidth));
        this.height = Math.min(1440, Math.max(64, this.stage.clientHeight));
        this.send({type:"resize", width:this.width, height:this.height, scale:devicePixelRatio >= 1.5 ? 2 : 1});
    }

    visibility() {
        const visible = !this.root.hidden && !document.hidden;
        if (this.visible === visible) return;
        this.visible = visible;
        this.send({type:"visible", visible});
        if (visible && !this.failed) {
            if (this.socket) this.measure();
            else this.resume();
        }
    }

    resume() {
        if (!this.visible || this.mode !== "host" || this.socket || !checked(this.url)) return;
        const ws = this.socket = this.openBrowser(this.id);
        if (!ws) return;
        this.failed = false;
        ws.onopen = () => {
            if (ws !== this.socket) return;
            this.measure();
            this.send({type:"visible", visible:this.visible});
            this.status("Joining Host session…");
        };
        ws.onmessage = ({data}) => {
            if (ws !== this.socket) return;
            this.retries = 0;
            if (typeof data === "string") {
                const msg = JSON.parse(data);
                if (msg.error) {
                    this.failure(msg.error);
                } else if (checked(msg.url)) {
                    this.url = msg.url;
                    if (document.activeElement !== this.field) this.field.value = this.url;
                    this.back.disabled = !msg.back;
                    this.forward.disabled = !msg.forward;
                    this.emit("title", msg.title);
                    this.status();
                }
            } else {
                const last = this.blob;
                this.blob = URL.createObjectURL(new Blob([data], {type:"image/jpeg"}));
                this.image.src = this.blob;
                if (last) URL.revokeObjectURL(last);
                this.welcome.hidden = true;
                this.image.hidden = false;
                this.status();
            }
        };
        ws.onclose = () => {
            if (ws !== this.socket) return;
            this.disconnect();
            if ((this.retries ?? 0) >= 3) {
                this.failure("Reload to reconnect to this pane.");
                return;
            }
            this.retries = (this.retries ?? 0) + 1;
            this.status("Reconnecting to Host…");
            this.retry = setTimeout(() => this.resume(), 500 * this.retries);
        };
    }

    failure(detail) {
        this.disconnect();
        this.failed = true;
        this.note("Host browser unavailable", detail);
        this.status("Disconnected");
    }

    disconnect() {
        clearTimeout(this.retry);
        this.socket?.close();
        this.socket = null;
        if (this.mode === "host") {
            this.back.disabled = this.forward.disabled = true;
        }
        if (this.blob) URL.revokeObjectURL(this.blob);
        this.blob = null;
        this.image.hidden = true;
        this.image.removeAttribute("src");
        this.failed = false;
    }

    destroy() {
        this.disconnect();
        window.removeEventListener("resize", this.displayChanged);
        this.resize.disconnect();
        this.root.remove();
    }
}

function installInput(page) {
    const img = page.image;
    const modifiers = e => +e.altKey | (+e.ctrlKey << 1) | (+e.metaKey << 2) | (+e.shiftKey << 3);
    const clamp = n => Math.round(Math.max(-32768, Math.min(32767, n)));
    function pointer(event, e, clicks = 0, dx = 0, dy = 0) {
        const rect = img.getBoundingClientRect();
        if (!rect.width || !rect.height) return;
        const x = Math.max(0, Math.min(page.width, (e.clientX-rect.x)*page.width/rect.width));
        const y = Math.max(0, Math.min(page.height, (e.clientY-rect.y)*page.height/rect.height));
        const button = event === "wheel" || event === "move" && !e.buttons ? "none" :
            ["left", "middle", "right"][e.button] ?? "left";
        page.send({type:"pointer", event, x:Math.floor(x), y:Math.floor(y), button, buttons:e.buttons,
            clicks, modifiers:modifiers(e), dx:clamp(dx), dy:clamp(dy)});
    }
    let previous, clicks = 0, moving;
    img.onpointerdown = e => {
        e.preventDefault();
        img.focus();
        img.setPointerCapture(e.pointerId);
        clicks = previous && e.timeStamp - previous.timeStamp < 400 &&
            Math.hypot(e.clientX-previous.clientX, e.clientY-previous.clientY) < 5 ? (clicks % 3)+1 : 1;
        previous = e;
        pointer("down", e, clicks);
    };
    img.onpointerup = img.onpointercancel = e => {
        cancelAnimationFrame(moving);
        pointer("up", e, clicks);
    };
    img.onpointermove = e => {
        cancelAnimationFrame(moving);
        moving = requestAnimationFrame(() => pointer("move", e));
    };
    img.oncontextmenu = e => e.preventDefault();
    img.addEventListener("wheel", e => {
        e.preventDefault();
        const scale = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? page.height : 1;
        pointer("wheel", e, 0, e.deltaX * scale, e.deltaY * scale);
    }, {passive:false});
    img.onpaste = e => {
        e.preventDefault();
        const text = e.clipboardData.getData("text/plain");
        const chars = Array.from(text);
        for (let i=0; i<chars.length; i+=8192) {
            page.send({type:"paste", text:chars.slice(i, i+8192).join("")});
        }
    };
    img.onkeydown = img.onkeyup = e => {
        if ((e.ctrlKey || e.metaKey) && e.code === "KeyV") return;
        if (e.key === "Escape" && e.type === "keydown" && e.shiftKey) {
            document.querySelector("#cormac").focus();
            return;
        }
        e.preventDefault();
        page.send({type:"key", down:e.type==="keydown", key:e.key, code:e.code, vk:e.keyCode,
            modifiers:modifiers(e), repeat:e.repeat});
    };
}

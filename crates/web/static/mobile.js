// The canvas is the workspace. A real, focused text control is needed for
// software keyboards, composition and paste. Never mirror the PTY into the DOM.
export function mobile(canvas, workspace) {
    const queue = [];
    let touch = navigator.maxTouchPoints > 0 && matchMedia("(any-pointer: coarse)").matches;
    let gesture, composing = false, target = {kind:"none"};
    const input = document.createElement("textarea");
    input.id = "soft-input";
    input.setAttribute("aria-label", "Workspace keyboard");
    input.setAttribute("autocorrect", "off");
    input.autocapitalize = "off";
    input.autocomplete = "off";
    input.spellcheck = false;
    input.tabIndex = -1;
    const bar = document.createElement("div");
    bar.id = "soft-keys";
    bar.setAttribute("role", "toolbar");
    bar.setAttribute("aria-label", "Terminal keys");
    bar.hidden = true;
    workspace.append(input, bar);
    const typing = () => document.activeElement === input;
    const push = event => {
        if (!workspace.inert && queue.length < 512) queue.push(JSON.stringify(event));
    };
    function resize() {
        if (!touch) return;
        const viewport = window.visualViewport;
        const height = viewport?.height ?? innerHeight;
        workspace.style.height = Math.round(height) + "px";
        workspace.style.top = Math.round(viewport?.offsetTop ?? 0) + "px";
        workspace.classList.toggle("typing",typing());
        bar.hidden = !typing();
    }
    function reset() {
        input.value = " "; // Backspace must have something to delete on Android.
        input.setSelectionRange(1,1);
    }
    function open() {
        if (!typing()) {
            reset();
            input.focus({preventScroll:true});
        }
    }
    function close() {
        input.blur();
        canvas.focus({preventScroll:true});
    }
    window.visualViewport?.addEventListener("resize", resize);
    window.visualViewport?.addEventListener("scroll", resize);
    window.addEventListener("resize",resize);
    input.addEventListener("focus",resize);
    input.addEventListener("blur",()=>{composing=false; reset();resize();});
    input.addEventListener("compositionstart",()=>{composing=true;});
    input.addEventListener("compositionend",()=>{
        composing=false;
        // A final input event may still follow the composition.
        queueMicrotask(commit);
    });
    function commit() {
        if (composing || !typing()) return;
        const value = input.value;
        if (value === "") push({key:"Backspace"});
        else if (value !== " ") push({text:value.startsWith(" ") ? value.slice(1) : value});
        reset();
    }
    input.addEventListener("paste", e => {
        if (target.kind !== "terminal" || !e.clipboardData) return;
        e.preventDefault();
        push({paste:e.clipboardData.getData("text/plain")});
        reset();
    });
    input.addEventListener("input",commit);
    input.addEventListener("beforeinput",e=>{
        if (composing || e.isComposing) return;
        const key = {deleteContentBackward:"Backspace",insertLineBreak:"Enter",insertParagraph:"Enter"}[e.inputType];
        if (key && e.cancelable) {e.preventDefault();push({key});}
    });
    input.addEventListener("keydown",e=>{
        if (composing || e.isComposing || e.keyCode === 229) return;
        if (["Enter","Escape","Tab","Backspace","ArrowLeft","ArrowRight","ArrowUp","ArrowDown"].includes(e.key)) {
            e.preventDefault();
            push({key:e.key});
        } else if (e.ctrlKey && e.key === "c") {
            e.preventDefault();push({key:"Interrupt"});
        }
    });
    for (const [label,key] of [["Esc","Escape"],["Tab","Tab"],["Ctrl C","Interrupt"],["←","ArrowLeft"],["↑","ArrowUp"],["↓","ArrowDown"],["→","ArrowRight"],["Done",null]]) {
        const button = document.createElement("button");
        button.textContent = label;
        button.setAttribute("aria-label", key || label);
        button.onpointerdown = e=>e.preventDefault();
        button.onclick = ()=>key ? push({key}) : close();
        bar.append(button);
    }
    function handle(e) {
        if (e.pointerType !== "touch" && e.pointerType !== "pen") return;
        e.stopImmediatePropagation();
        e.preventDefault();
        if (workspace.inert) return;
        if (!touch) {touch=true;resize();}
        if (!e.isPrimary) {gesture=null;return;}
        const r = canvas.getBoundingClientRect();
        const x = e.clientX-r.left, y = e.clientY-r.top;
        if (e.type === "pointerdown") {
            gesture = {x,y,last:y};
            canvas.setPointerCapture(e.pointerId);
            return;
        }
        const g = gesture;
        if (!g) return;
        const dx = x-g.x, dy = y-g.y;
        if (!g.axis && Math.hypot(dx,dy)>9) g.axis=Math.abs(dx)>Math.abs(dy)?"x":"y";
        if (e.type === "pointermove" && g.axis === "y" && Math.abs(y-g.last)>=14) {
            push({scroll:[g.x,g.y,y-g.last]});
            g.last=y;
        }
        if (e.type === "pointerup") {
            if (g.axis === "x" && Math.abs(dx)>48) push({swipe:dx<0?1:-1});
            if (!g.axis) {
                if (["field","terminal","agent"].includes(target.kind) &&
                    x>=target.x && x<target.right && y>=target.y && y<target.bottom) open();
                push({tap:[x,y]});
            }
        }
        if (e.type === "pointerup" || e.type === "pointercancel") gesture=null;
    }
    for (const name of ["pointerdown","pointermove","pointerup","pointercancel"]) {
        canvas.addEventListener(name,handle,{capture:true, passive:false});
    }
    resize();
    return {
        touchMode:()=>!touch ? 0 : typing() ? 2 : 1,
        touchEvent:()=>queue.shift(),
        touchTarget(kind,x,y,width,height) {
            if (target.kind!==kind && typing()) close();
            target={kind,x,y,right:x+width,bottom:y+height};
        },
        clearTouch() {queue.length=0;gesture=null;input.blur();}
    };
}

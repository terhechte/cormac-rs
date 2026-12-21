// Executed only for a local control request. The page and all returned text are untrusted.
({action, index, text}) => {
    const controls = Array.from(document.querySelectorAll(
        'a[href],button,input:not([type=hidden]),textarea,select,[contenteditable=true],[role=button],[role=link]'
    )).filter(el => el.getClientRects().length && getComputedStyle(el).visibility === "visible")
      .slice(0, 500);
    if (action === "inspect" || action === "snapshot") {
        return {
            url: location.href, title: document.title, ready: document.readyState,
            text: (document.body?.innerText || "").slice(0, 32000),
            elements: controls.map((el, i) => ({
                index: i + 1, tag: el.localName, type: el.type, disabled: !!el.disabled,
                label: (el.getAttribute("aria-label") || el.labels?.[0]?.innerText ||
                    el.placeholder || el.innerText || el.title || "").trim().slice(0, 180)
            }))
        };
    }
    if (action === "find_text") return window.find(text, false, false, true);
    if (action === "scroll") {
        const delta = Math.round(window.innerHeight * 0.8);
        window.scrollBy(0, text === "down" ? delta : -delta);
        return {x: scrollX, y: scrollY};
    }
    const el = controls[index - 1];
    if (!el || el.disabled) throw Error("No enabled element at this index. Inspect the page again.");
    el.scrollIntoView({block: "center"});
    el.focus();
    if (action === "click") el.click();
    else if (action === "input") {
        if (el.isContentEditable) el.textContent = text;
        else {
            if (el.readOnly || !el.matches("input:not([type=file]),textarea,select"))
                throw Error("Choose an editable field");
            Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), "value").set.call(el, text);
        }
        el.dispatchEvent(new Event("input", {bubbles:true}));
        el.dispatchEvent(new Event("change", {bubbles:true}));
    }
    return {index};
}

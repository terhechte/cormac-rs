import test from "node:test";
import assert from "node:assert/strict";
import {heartbeat} from "../crates/web/static/pair.js";

function fixture() {
    const clock = new EventTarget(), page = new EventTarget();
    let now = 0, current, lost = 0;
    clock.Date = {now: () => now};
    clock.setTimeout = (run, delay) => current = {run, delay};
    clock.clearTimeout = () => current = null;
    const sent = [];
    const monitor = heartbeat({readyState:1, send: data => sent.push(data)}, () => lost++, clock, page);
    return {
        page, clock, monitor, sent,
        get lost() { return lost; },
        get timer() { return current; },
        fire(extra = 0) {
            const {delay, run} = current;
            current = null;
            now += delay + extra;
            run();
        }
    };
}

test("an idle workspace probes once and reconnects only after missed traffic", () => {
    const f = fixture();
    f.fire();
    assert.deepEqual(f.sent, ["ping"]);
    f.monitor.received();
    f.fire();
    assert.equal(f.lost, 0);
    f.fire();
    assert.equal(f.lost, 1);
    f.clock.dispatchEvent(new Event("online"));
    assert.equal(f.timer, null);
    assert.deepEqual(f.sent, ["ping","ping"]);
});

test("hidden tabs pause checks, wake gets a fresh probe and reset removes listeners", () => {
    const f = fixture();
    f.fire();
    f.page.hidden = true;
    f.page.dispatchEvent(new Event("visibilitychange"));
    assert.equal(f.timer, null);
    f.page.hidden = false;
    f.page.dispatchEvent(new Event("visibilitychange"));
    f.fire(120000);
    assert.equal(f.lost, 0);
    f.monitor.received();
    f.clock.dispatchEvent(new Event("online"));
    assert.deepEqual(f.sent, ["ping","ping","ping","ping"]);
    f.monitor.stop();
    f.page.dispatchEvent(new Event("visibilitychange"));
    assert.equal(f.timer, null);
});

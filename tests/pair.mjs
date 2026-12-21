import test from "node:test";
import assert from "node:assert/strict";
import {Remote} from "../crates/web/static/pair.js";

function fixture(answer) {
    const status = [], output = [], closed = [];
    const remote = new Remote({name: "Phone", host: "test", seed: new Uint8Array(32)}, "ticket",
        (...args) => status.push(args));
    const replies = ["pending:123456", answer, "snapshot"];
    remote.dial = async () => ({
        denied: () => false,
        close() { closed.push(true); },
        async open() {
            return {
                take_reader: () => ({
                    async read() {
                        if (!replies.length) throw new Error("Disconnected");
                        return replies.shift();
                    },
                    free() {}
                }),
                take_writer: () => ({free() {}}),
                free() {}
            };
        }
    });
    const stream = remote.open();
    const done = new Promise(resolve => {
        stream.onopen = () => output.push("open");
        stream.onmessage = ({data}) => output.push(data);
        stream.onclose = ({code}) => resolve(code);
    });
    return {remote, done, status, output, closed};
}

test("one-time pairing consumes the ticket and skips IndexedDB", async () => {
    const f = fixture("once");
    assert.equal(await f.done, 1006);
    assert.deepEqual(f.output, ["open", "snapshot"]);
    assert.equal(f.remote.temporary, true);
    assert.equal(f.remote.invite, undefined);
    // No browser storage is provided by this test. Any attempt would emit an error status.
    assert.equal(f.status.length, 1);
    assert.equal(f.status[0][1], "123456");
    assert.equal(f.closed.length, 1);
});

test("unknown pairing responses fail closed", async () => {
    const f = fixture("unknown");
    assert.equal(await f.done, 1008);
    assert.deepEqual(f.output, []);
});

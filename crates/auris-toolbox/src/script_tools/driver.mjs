import { Console } from "node:console";
import { readSync, writeSync } from "node:fs";
import { pathToFileURL } from "node:url";

globalThis.console = new Console(process.stderr);
let pending = Buffer.alloc(0);

function send(message) {
    const bytes = Buffer.from(JSON.stringify(message) + "\n");
    for (let offset = 0; offset < bytes.length;) {
        offset += writeSync(1, bytes, offset, bytes.length - offset);
    }
}

function receive() {
    const chunk = Buffer.alloc(8192);
    let newline = pending.indexOf(10);
    while (newline < 0) {
        const size = readSync(0, chunk);
        if (!size) throw new Error("Auris closed the script connection");
        const previous = pending.length;
        pending = Buffer.concat([pending, chunk.subarray(0, size)]);
        newline = pending.indexOf(10, previous);
    }
    const message = JSON.parse(pending.subarray(0, newline).toString("utf8"));
    pending = pending.subarray(newline + 1);
    return message;
}

try {
    const { inputs } = receive();
    const auris = {
        call(name, args = {}) {
            send({ kind: "call", name, arguments: args });
            return receive().result;
        },
    };
    const module = await import(pathToFileURL(process.argv[2]).href);
    const result = await module.default(auris, inputs);
    send({ kind: "done", result: result === undefined ? null : result });
} catch (error) {
    send({ kind: "error", message: String(error) });
}

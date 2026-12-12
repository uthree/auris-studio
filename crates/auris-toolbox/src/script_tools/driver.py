"""Run one local Python script over the Auris stdio protocol."""

import json
import runpy
import sys

protocol = sys.stdout.buffer
sys.stdout = sys.stderr


def send(message):
    protocol.write(json.dumps(message, ensure_ascii=True, allow_nan=False).encode("utf-8") + b"\n")
    protocol.flush()


def receive():
    line = sys.stdin.buffer.readline()
    if not line:
        raise RuntimeError("Auris closed the script connection")
    return json.loads(line)


class Auris:
    def call(self, name, arguments=None):
        send({"kind": "call", "name": name, "arguments": {} if arguments is None else arguments})
        return receive()["result"]


try:
    inputs = receive()["inputs"]
    module = runpy.run_path(sys.argv[1])
    send({"kind": "done", "result": module["main"](Auris(), inputs)})
except Exception as error:  # noqa: BLE001 - Report arbitrary script failures to the host.
    send({"kind": "error", "message": f"{type(error).__name__}: {error}"})

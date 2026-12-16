"""Stand-in for sidecar/server.py used by the sidecar lifecycle tests.

Speaks the same protocol without torch. The text of a generate request
selects a behaviour: "fail", "crash", "garbage", "slow"; anything else works.
"""

import hashlib
import json
import math
import os
import select
import struct
import sys
import time
import wave

if os.environ.get("FAKE_DIE_AT_START"):
    print("Traceback: cannot import torch", file=sys.stderr, flush=True)
    sys.exit(1)
if os.environ.get("FAKE_SILENT"):
    time.sleep(30)
    sys.exit(0)

buf = b""


def read_line():
    global buf
    while b"\n" not in buf:
        chunk = os.read(0, 65536)
        if not chunk:
            sys.exit(0)  # stdin closed: parent gone
        buf += chunk
    line, buf = buf.split(b"\n", 1)
    return line


def stdin_has_data():
    if sys.platform == "win32":
        # select() takes sockets only on Windows: ask the pipe instead.
        import ctypes
        import msvcrt

        avail = ctypes.c_ulong(0)
        ok = ctypes.windll.kernel32.PeekNamedPipe(
            ctypes.c_void_p(msvcrt.get_osfhandle(0)), None, 0, None, ctypes.byref(avail), None
        )
        return bool(ok) and avail.value > 0
    r, _, _ = select.select([0], [], [], 0)
    return bool(r)


def pending():
    """True when another request was sent before this one was answered."""
    if b"\n" in buf:
        return True
    return stdin_has_data()


def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()


send({"type": "hello", "protocol": 1, "pid": os.getpid(), "python": "fake"})
loads = 0
loaded = False
max_concurrent = 1
last_generate = None
designs = 0
last_design = None

while True:
    req = json.loads(read_line())
    rid, op = req.get("id"), req.get("op")
    if op == "load":
        send({"type": "progress", "id": rid, "stage": "loading-model", "message": "fake load"})
        loads += 1
        loaded = True
        send({"type": "result", "id": rid, "result": {
            "device": "cpu", "dtype": "float32", "sample_rate": 24000, "load_secs": 0.1,
            "fallbacks": [{"device": "mps", "error": "simulated"}]}})
    elif op == "generate":
        if not loaded:
            send({"type": "error", "id": rid, "kind": "not_loaded", "message": "not loaded"})
            continue
        text = req.get("text")
        last_generate = {"language": req.get("language"), "voice": req.get("voice")}
        send({"type": "progress", "id": rid, "stage": "generating", "message": None})
        if text == "fail":
            send({"type": "error", "id": rid, "kind": "bad_output", "message": "requested failure"})
            continue
        if text == "crash":
            print("RuntimeError: simulated crash", file=sys.stderr, flush=True)
            os._exit(3)
        if text == "garbage":
            sys.stdout.write("Loading weights: 50%\n")
            send({"type": "weird", "id": rid})
        if text == "slow":
            time.sleep(1.0)
        time.sleep(0.02)
        if pending():
            max_concurrent = 2
        send({"type": "result", "id": rid, "result": {
            "duration_secs": 1.0, "sample_rate": 24000, "elapsed_secs": 0.02, "rtf": 0.02}})
    elif op == "create_voice":
        if not loaded:
            send({"type": "error", "id": rid, "kind": "not_loaded", "message": "not loaded"})
            continue
        send({"type": "progress", "id": rid, "stage": "cloning", "message": None})
        out = req.get("output")
        if req.get("ref_text") == "crash":
            # Die after writing part of the profile.
            with open(out, "wb") as f:
                f.write(b"half")
            os._exit(3)
        if req.get("ref_text") == "fail":
            send({"type": "error", "id": rid, "kind": "bad_request", "message": "requested failure"})
            continue
        with open(out + ".tmp", "wb") as f:
            f.write(b"profile:" + req.get("ref_text", "").encode())
        os.replace(out + ".tmp", out)
        send({"type": "result", "id": rid, "result": {
            "ref_text": req.get("ref_text"), "ref_secs": 3.0, "elapsed_secs": 0.01}})
    elif op == "design":
        if not loaded:
            send({"type": "error", "id": rid, "kind": "not_loaded", "message": "not loaded"})
            continue
        send({"type": "progress", "id": rid, "stage": "generating", "message": None})
        designs += 1
        seed, instruct = req.get("seed"), req.get("instruct")
        last_design = {"seed": seed, "instruct": instruct, "language": req.get("language"),
                       "text": req.get("text")}
        # A tone that depends only on what decides the voice: same request,
        # same samples; another seed or instruct, another tone.
        h = hashlib.sha256(f"{seed}|{instruct}|{req.get('text')}".encode()).digest()
        freq = 100 + h[0] + h[1] / 256
        rate, n = 24000, 24000 * 2
        frames = b"".join(
            struct.pack("<h", int(8000 * math.sin(2 * math.pi * freq * i / rate))) for i in range(n))
        out = req.get("output")
        with wave.open(out + ".tmp", "wb") as w:
            w.setnchannels(1)
            w.setsampwidth(2)
            w.setframerate(rate)
            w.writeframes(frames)
        os.replace(out + ".tmp", out)
        send({"type": "result", "id": rid, "result": {
            "duration_secs": 2.0, "sample_rate": rate, "elapsed_secs": 0.01, "rtf": 0.005}})
    elif op == "design_args":
        send({"type": "result", "id": rid, "result": {"designs": designs, "last": last_design}})
    elif op == "generate_args":
        send({"type": "result", "id": rid, "result": last_generate})
    elif op == "stats":
        send({"type": "result", "id": rid, "result": {"loads": loads, "max_concurrent": max_concurrent}})
    elif op == "unload":
        loaded = False
        send({"type": "result", "id": rid, "result": {}})
    elif op == "shutdown":
        send({"type": "result", "id": rid, "result": {}})
        sys.exit(0)
    else:
        send({"type": "error", "id": rid, "kind": "bad_request", "message": f"Unknown op: {op}"})

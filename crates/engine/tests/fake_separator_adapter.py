"""A fake separator adapter for cs-engine's tests: host.py drives it like the
real one. The "vocals" are the input at half level. Pure Python (no numpy):
the protocol tests run with a bare interpreter. CS_FAKE_SLOW makes each
chunk take that many seconds (for cancellation)."""

import array
import os
import time

_loaded = False


def load(model_dir, device):
    global _loaded
    if device != "cpu":
        raise RuntimeError("cpu only")
    _loaded = True
    return {"dtype": "float32"}


def unload():
    global _loaded
    _loaded = False


def separate(input_path, output_path, channels, sample_rate, progress):
    if not _loaded:
        raise RuntimeError("not loaded")
    a = array.array("f")
    with open(input_path, "rb") as f:
        a.frombytes(f.read())
    slow = float(os.environ.get("CS_FAKE_SLOW", "0"))
    chunks = 4
    for k in range(chunks):
        if slow:
            time.sleep(slow)
        progress((k + 1) / chunks)
    out = array.array("f", (x * 0.5 for x in a))
    with open(output_path + ".tmp", "wb") as f:
        out.tofile(f)
    os.replace(output_path + ".tmp", output_path)
    with open(os.path.join(os.path.dirname(output_path), "fake-pid"), "w") as f:
        f.write(str(os.getpid()))
    return {"frames": len(a) // 2, "channels": channels, "rate": sample_rate}

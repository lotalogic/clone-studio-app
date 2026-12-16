"""A fake TTS adapter for cs-engine's tests: run by the real host.py with a
bare python3 (no numpy, no torch). Writes a tiny profile, speaks a sine."""

import json
import math
import os

_loaded = {"n": 0}


def load(model_dir, device):
    if os.environ.get("FAKE_FAIL_LOAD"):
        raise RuntimeError("simulated load failure")
    _loaded["n"] += 1
    return {"dtype": "float32"}


def create_voice(ref_audio, ref_text, language, output):
    with open(output, "w") as f:
        json.dump({"ref": os.path.basename(ref_audio or ""), "text": ref_text}, f)
    return {"ref_text": ref_text, "ref_secs": 3.0}


def generate(text, language, profile, preset, speed, exaggeration=0.5, cfg_weight=0.5):
    if text == "crash":
        os._exit(3)
    if text == "network":
        import socket

        socket.create_connection(("example.com", 443))
    sr = 24000
    n = int(sr * 0.5 * (speed or 1.0))
    # A declared parameter reached the adapter: its length says so.
    if exaggeration != 0.5:
        n = int(n * 2)
    who = preset or os.path.basename(profile or "")
    amp = 1.5 if who == "loud" else 0.3
    return [amp * math.sin(2 * math.pi * 440 * i / sr) for i in range(n)], sr


def unload():
    _loaded["n"] = 0

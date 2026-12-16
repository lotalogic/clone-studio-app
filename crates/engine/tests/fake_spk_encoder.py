#!/usr/bin/env python3
"""Stand-in for spk-encoder-cli: <spk-encoder.gguf> --audio <pcm.npy> <out.npy> [--gpu|--cpu].

Checks that the input is a float32 [n] .npy (44.1 kHz PCM, so no ffmpeg) and
writes a float32 [192] embedding. FAKE_ENCODER_FAIL makes it fail;
FAKE_ENCODER_GARBAGE makes it write a wrong file.
"""

import os
import struct
import sys

args = sys.argv[1:]
audio = args[args.index("--audio") + 1]
out = [a for a in args[1:] if a not in ("--audio", audio, "--gpu", "--cpu")][0]
if os.environ.get("FAKE_ENCODER_FAIL"):
    print("spk-encoder: cannot load model", file=sys.stderr)
    sys.exit(2)
data = open(audio, "rb").read()
assert data[:6] == b"\x93NUMPY", "not npy"
hlen = struct.unpack("<H", data[8:10])[0]
header = data[10:10 + hlen].decode()
assert "'<f4'" in header and "(%d,)" % ((len(data) - 10 - hlen) // 4) in header, header
print("spk-encoder: %d samples" % ((len(data) - 10 - hlen) // 4), file=sys.stderr)
dims = 10 if os.environ.get("FAKE_ENCODER_GARBAGE") else 192
h = "{'descr': '<f4', 'fortran_order': False, 'shape': (%d,), }" % dims
h = h.ljust(117) + "\n"
with open(out, "wb") as f:
    f.write(b"\x93NUMPY\x01\x00" + struct.pack("<H", len(h)) + h.encode())
    f.write(b"".join(struct.pack("<f", 0.01 * (i + 1)) for i in range(dims)))

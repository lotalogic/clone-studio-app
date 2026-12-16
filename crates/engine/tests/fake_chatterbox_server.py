#!/usr/bin/env python3
"""Stand-in for chatterbox-server used by the Chatterbox lifecycle tests.

Same command line and HTTP routes as the real server, no model. The text of
a generate request selects a behaviour: "fail" (400), "crash" (exits),
"slow" (answers after 3 s); anything else returns 0.5 s of a 24 kHz tone.
POST /v1/voices writes a small file at "voice_file". GET /last returns the
last request body. GET /v1/capabilities reports Japanese kanji as read
unless FAKE_NO_JA_DICT is set.
"""

import io
import json
import math
import os
import socketserver
import struct
import sys
import time
import wave
from http.server import BaseHTTPRequestHandler, HTTPServer

if os.environ.get("FAKE_DIE_AT_START"):
    print("error: Engine: failed to load T3 GGUF", file=sys.stderr, flush=True)
    sys.exit(1)

args = sys.argv[1:]
port = int(args[args.index("--port") + 1])
host = args[args.index("--host") + 1]
t3 = args[args.index("--model") + 1]
s3gen = args[args.index("--s3gen-gguf") + 1]
assert "--gpu" in args or "--cpu" in args
token = os.environ.get("CHATTERBOX_ACCESS_TOKEN", "")
last = {}


def tone(secs=0.5, rate=24000):
    buf = io.BytesIO()
    with wave.open(buf, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(rate)
        n = int(secs * rate)
        w.writeframes(b"".join(
            struct.pack("<h", int(8000 * math.sin(i * 440 * 2 * math.pi / rate)))
            for i in range(n)))
    return buf.getvalue()


class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        print("fake-chatterbox: " + (a[0] % a[1:]), file=sys.stderr, flush=True)

    def reply(self, code, body, ctype="application/json", headers=()):
        if isinstance(body, (dict, list)):
            body = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        for k, v in headers:
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(body)

    def authorised(self):
        if self.headers.get("Authorization") != "Bearer " + token:
            self.reply(401, {"detail": "access denied"})
            return False
        return True

    def do_GET(self):
        if not self.authorised():
            return
        if self.path == "/v1/health":
            self.reply(200, {"status": "ok", "t3": t3, "s3gen": s3gen})
        elif self.path == "/v1/capabilities":
            self.reply(200, {
                "variant": "t3_mtl",
                "japanese_kanji": not os.environ.get("FAKE_NO_JA_DICT"),
                "sample_rate": 24000,
            })
        elif self.path == "/last":
            self.reply(200, last)
        else:
            self.reply(404, {"detail": "Not Found"})

    def do_POST(self):
        if not self.authorised():
            return
        n = int(self.headers.get("Content-Length", "0"))
        body = json.loads(self.rfile.read(n))
        last.clear()
        last.update(body)
        if self.path == "/v1/voices":
            with wave.open(body["reference_audio"], "rb") as w:
                assert w.getnchannels() == 1 and w.getsampwidth() == 2
            with open(body["voice_file"], "wb") as f:
                f.write(b"CBXVOICE1\n" + b"\0" * 16)
            self.reply(200, {"voice_file": body["voice_file"], "ms": 1.0})
            return
        text = body.get("text", "")
        if text == "fail":
            self.reply(400, {"detail": "requested failure"})
        elif text == "crash":
            print("fake-chatterbox: simulated crash", file=sys.stderr, flush=True)
            os._exit(3)
        else:
            if text == "slow":
                time.sleep(3)
            self.reply(200, tone(), "audio/wav",
                       [("X-Audio-Ms", "500"), ("X-T3-Ms", "1"), ("X-S3Gen-Ms", "2")])


class Server(HTTPServer):
    def server_bind(self):
        # HTTPServer's own bind resolves the host's FQDN, which can hang.
        socketserver.TCPServer.server_bind(self)
        self.server_name, self.server_port = host, port


srv = Server((host, port), H)
print(f"chatterbox-server listening on http://{host}:{port}", flush=True)
srv.serve_forever()

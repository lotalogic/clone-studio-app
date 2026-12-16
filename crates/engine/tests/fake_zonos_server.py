#!/usr/bin/env python3
"""Stand-in for zonos3-server used by the ZONOS lifecycle tests.

Same command line and HTTP routes as the real server, no model. The text of
a generate request selects a behaviour: "fail" (400), "invalid" (422),
"crash" (exits), "slow" (answers after 3 s); anything else returns 0.5 s of
a 44.1 kHz tone. GET /last returns the last generate body.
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
    print("zonos3: cannot open backbone", file=sys.stderr, flush=True)
    sys.exit(1)

args = sys.argv[1:]
port = int(args[args.index("--port") + 1])
host = args[args.index("--host") + 1]
assert args.index("--batch") > 0
backbone = args[0]
token = os.environ.get("ZONOS3_ACCESS_TOKEN", "")
last = {}
if os.environ.get("FAKE_SLOW_START"):
    time.sleep(float(os.environ["FAKE_SLOW_START"]))


def tone(secs=0.5, rate=44100):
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
        print("fake-zonos: " + (a[0] % a[1:]), file=sys.stderr, flush=True)

    def reply(self, code, body, ctype="application/json"):
        if isinstance(body, (dict, list)):
            body = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def authorised(self):
        if self.headers.get("Authorization") != "Bearer " + token:
            self.reply(403, b"Access denied", "text/plain")
            return False
        return True

    def do_GET(self):
        if not self.authorised():
            return
        if self.path == "/v2/health":
            self.reply(200, {"status": "ok", "backbone": backbone})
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
        text = body.get("text", "")
        if text == "fail":
            self.reply(400, {"detail": "requested failure"})
        elif text == "invalid":
            self.reply(422, {"detail": [{"loc": ["body", "speaker_mode"], "msg": "bad value", "type": "enum"}]})
        elif text == "crash":
            print("fake-zonos: simulated crash", file=sys.stderr, flush=True)
            os._exit(3)
        else:
            if text == "slow":
                time.sleep(3)
            self.reply(200, tone(), "audio/wav")


class Server(HTTPServer):
    def server_bind(self):
        # HTTPServer's own bind resolves the host's FQDN, which can hang.
        socketserver.TCPServer.server_bind(self)
        self.server_name, self.server_port = host, port


srv = Server((host, port), H)
print(f"zonos3-server: listening on http://{host}:{port}", file=sys.stderr, flush=True)
srv.serve_forever()

#!/usr/bin/env python3
"""Stand-in for llama.cpp's llama-server used by the LLM lifecycle tests.

Same command line and key handling as the real server (-m, --host, --port,
LLAMA_API_KEY), no model. GET /health answers 503 for a short while ("loading
model"), then 200, without a key, like the real one. Every other route needs
`Authorization: Bearer <LLAMA_API_KEY>` (401 otherwise). GET /args returns the
command line. POST /v1/chat/completions streams a short OpenAI-style answer;
if the last message contains "slow" it waits 2 s first.

Env: FAKE_DIE_AT_START=1 exits at once with an error line;
FAKE_LOAD_SECS (default 0.3) is how long /health says 503.
"""

import json
import os
import sys
import time
from http.server import BaseHTTPRequestHandler, HTTPServer
from socketserver import ThreadingMixIn

if os.environ.get("FAKE_DIE_AT_START"):
    print("llama_model_load: error: failed to load model", file=sys.stderr, flush=True)
    sys.exit(1)

args = sys.argv[1:]
port = int(args[args.index("--port") + 1])
host = args[args.index("--host") + 1]
alias = args[args.index("--alias") + 1]
key = os.environ.get("LLAMA_API_KEY", "")
ready_at = time.time() + float(os.environ.get("FAKE_LOAD_SECS", "0.3"))
print("main: server is listening on http://%s:%d" % (host, port), file=sys.stderr, flush=True)


class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def reply(self, code, body):
        data = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def authorised(self):
        if self.headers.get("Authorization") != "Bearer " + key:
            self.reply(401, {"error": {"code": 401, "message": "Invalid API Key",
                                       "type": "authentication_error"}})
            return False
        return True

    def do_GET(self):
        if self.path == "/health":
            if time.time() < ready_at:
                self.reply(503, {"error": {"code": 503, "message": "Loading model",
                                           "type": "unavailable_error"}})
            else:
                self.reply(200, {"status": "ok"})
            return
        if not self.authorised():
            return
        if self.path == "/args":
            self.reply(200, sys.argv[1:])
        else:
            self.reply(404, {"error": {"code": 404, "message": "not found"}})

    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(n) if n else b"{}"
        if not self.authorised():
            return
        if self.path != "/v1/chat/completions":
            self.reply(404, {"error": {"code": 404, "message": "not found"}})
            return
        body = json.loads(raw or b"{}")
        msgs = body.get("messages") or []
        last = str(msgs[-1].get("content", "")) if msgs else ""
        if "slow" in last:
            time.sleep(2)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Connection", "close")
        self.end_headers()
        for piece in ["Bon", "jour."]:
            chunk = {"id": "c1", "object": "chat.completion.chunk", "model": alias,
                     "choices": [{"index": 0, "delta": {"content": piece}, "finish_reason": None}]}
            self.wfile.write(b"data: " + json.dumps(chunk).encode() + b"\n\n")
            self.wfile.flush()
        end = {"id": "c1", "object": "chat.completion.chunk", "model": alias,
               "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}
        self.wfile.write(b"data: " + json.dumps(end).encode() + b"\n\n")
        self.wfile.write(b"data: [DONE]\n\n")
        self.wfile.flush()
        self.close_connection = True


class S(ThreadingMixIn, HTTPServer):
    daemon_threads = True


S((host, port), H).serve_forever()

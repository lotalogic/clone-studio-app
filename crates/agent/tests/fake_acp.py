"""A stand-in for `agy` (Antigravity CLI) in the assistant's CLI tests.

Usage (from a generated wrapper script, the same shape as fake_cli.py's):
    fake_acp.py agy <version> <plan.json> <record.json> <unused> [cli args...]

`--version`, `usage --json` and `models` answer like the real program.
`acp ...` is an Agent Client Protocol server on stdio (JSON-RPC 2.0, one
message per line) speaking the shapes recorded from the real program
(1.5.24, identifiers replaced). <plan.json> says how the session behaves:

    {"session": "<id>",                 the id `session/new` answers
     "commands": ["plan", ...],         announced after the session opens;
                                        null: never announced
     "open_error": {"code":..,"message":..}   `session/new` fails with it
     "resume_error": {...}              `session/resume` fails with it
     "model_error": {...}               `session/set_model` fails with it
     "turn": [steps...],                what a prompt does, in order
     "stop": "end_turn", "usage": {...} the prompt's answer}

Steps:
    {"text": "..."}                     an answer chunk
    {"thought": "..."}                  a thought chunk
    {"mcp": "list_voices", "args": {}}  a tool of the session's MCP server:
        announced, permission asked, then (allowed) called over HTTP with
        the address and header `session/new` gave; with "generic": true
        through the program's one `call_mcp_tool`, as it does when the
        server's tools are many ("server" names another server)
    {"permission": "run_command"}       asks permission for that tool and
        records the answer; a denial ends the turn, as the real program
    {"tool_call": "search_web"}         a tool that starts without asking
    {"request": "fs/read_text_file"}    another request to the client
    {"sleep": 30}                       wait; a `session/cancel` ends the
        prompt with stopReason "cancelled"
    {"raw": "not json"}                 a raw line on stdout
    {"stderr": "..."}                   a line on stderr
    {"exit": 3}                         exit now with that code

It records what it was given (arguments, working directory, environment
names, the agent file found in the working folder, every request's
parameters, permission answers, MCP calls) into <record.json>.
"""
import json
import os
import queue
import sys
import threading
import urllib.error
import urllib.request

for stream in (sys.stdin, sys.stdout, sys.stderr):
    stream.reconfigure(encoding="utf-8", newline="\n")

_mode, version, plan_path, record_path, _unused = sys.argv[1:6]
args = sys.argv[6:]

if args[:1] == ["--version"]:
    print(version)
    sys.exit(0)
if args[:2] == ["usage", "--json"]:
    print(json.dumps({"models": []}))
    sys.exit(0)
if args[:1] == ["models"]:
    print("Fetching available models...")
    print("gemini-4-neon-low\tGemini 4 Neon (Low)")
    print("gemini-4-neon-high\tGemini 4 Neon (High)")
    sys.exit(0)

with open(plan_path, encoding="utf-8") as f:
    plan = json.load(f)

record = {"args": args, "cwd": os.getcwd(), "env": sorted(os.environ.keys()),
          "requests": [], "permissions": [], "mcp_calls": [], "cancelled": False,
          "stdin_closed": False, "agent_file": None}


def after(flag):
    return args[args.index(flag) + 1] if flag in args else None


agent = after("--agent")
if agent:
    path = os.path.join(os.getcwd(), ".agents", "agents", agent + ".md")
    if os.path.exists(path):
        with open(path, encoding="utf-8", newline="") as f:
            record["agent_file"] = f.read()


def save():
    # Replaced whole: the client may kill this process at any moment.
    tmp = record_path + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(record, f, ensure_ascii=False, indent=1)
    os.replace(tmp, record_path)


save()

inbox = queue.Queue()


def reader():
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            inbox.put(json.loads(line))
        except ValueError:
            pass
    inbox.put(None)


threading.Thread(target=reader, daemon=True).start()


def send(msg):
    print(json.dumps(msg, ensure_ascii=False), flush=True)


def result(id_, value):
    send({"jsonrpc": "2.0", "id": id_, "result": value})


def error(id_, value):
    send({"jsonrpc": "2.0", "id": id_, "error": value})


session = plan.get("session", "11111111-2222-4333-8444-555555555555")
server = {}
asked = 0


def update(body):
    send({"jsonrpc": "2.0", "method": "session/update",
          "params": {"sessionId": session, "update": body}})


def announce():
    names = plan.get("commands", ["plan", "grill-me", "learn"])
    if names is not None:
        update({"sessionUpdate": "available_commands_update",
                "availableCommands": [{"name": n, "description": "..."} for n in names]})


def mcp_call(tool, arguments):
    headers = {h["name"]: h["value"] for h in server.get("headers", [])}
    headers.update({"Content-Type": "application/json",
                    "Accept": "application/json, text/event-stream",
                    "MCP-Protocol-Version": "2025-06-18"})
    body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                       "params": {"name": tool, "arguments": arguments}}).encode()
    req = urllib.request.Request(server.get("url", ""), data=body, method="POST", headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return {"status": r.status, "body": json.loads(r.read())}
    except urllib.error.HTTPError as e:
        return {"status": e.code, "body": e.read().decode("utf-8", "replace")}


class Cancelled(Exception):
    pass


def closed():
    record["stdin_closed"] = True
    save()
    sys.exit(0)


def wait(seconds, want_id=None):
    """The answer to request `want_id`, or None after `seconds`."""
    import time
    end = time.monotonic() + seconds
    while True:
        left = end - time.monotonic()
        if left <= 0:
            return None
        try:
            msg = inbox.get(timeout=left)
        except queue.Empty:
            return None
        if msg is None:
            closed()
        if msg.get("method") == "session/cancel":
            record["cancelled"] = True
            save()
            raise Cancelled()
        if want_id is not None and msg.get("id") == want_id and "method" not in msg:
            return msg


def ask(name, raw=None):
    """Asks permission for `name`; whether it was allowed."""
    global asked
    asked += 1
    rid = str(asked)
    call = {"toolCallId": "call_" + rid, "name": name, "status": "pending"}
    if raw is not None:
        call.update({"args": raw, "rawInput": raw, "kind": "execute"})
    send({"jsonrpc": "2.0", "id": rid, "method": "session/request_permission",
          "params": {"sessionId": session,
                     "toolCall": call,
                     "options": [{"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                                 {"optionId": "deny", "name": "Deny", "kind": "reject_once"}]}})
    answer = wait(30, rid) or {}
    outcome = (answer.get("result") or {}).get("outcome") or {}
    record["permissions"].append({"name": name, "outcome": outcome})
    save()
    return outcome.get("outcome") == "selected" and outcome.get("optionId") == "allow"


def run_turn(prompt_id):
    for step in plan.get("turn", []):
        if "text" in step:
            update({"sessionUpdate": "agent_message_chunk",
                    "content": {"type": "text", "text": step["text"]}})
        elif "thought" in step:
            update({"sessionUpdate": "agent_thought_chunk",
                    "content": {"type": "text", "text": step["thought"]}})
        elif "mcp" in step:
            name = "mcp_%s_%s" % (server.get("name", ""), step["mcp"])
            raw = None
            if step.get("generic"):
                name = "call_mcp_tool"
                raw = {"ServerName": step.get("server", server.get("name", "")),
                       "ToolName": step["mcp"], "Arguments": step.get("args", {})}
            started = {"sessionUpdate": "tool_call", "toolCallId": "call_x", "name": name,
                       "status": "in_progress"}
            if raw is not None:
                started.update({"args": raw, "rawInput": raw, "kind": "execute"})
            update(started)
            if ask(name, raw):
                record["mcp_calls"].append(
                    {"tool": step["mcp"], "result": mcp_call(step["mcp"], step.get("args", {}))})
                save()
                update(dict(started, sessionUpdate="tool_call_update", status="completed"))
            else:
                break
        elif "permission" in step:
            if not ask(step["permission"]):
                break
        elif "tool_call" in step:
            update({"sessionUpdate": "tool_call", "toolCallId": "call_y",
                    "name": step["tool_call"], "status": "in_progress"})
        elif "request" in step:
            send({"jsonrpc": "2.0", "id": "other", "method": step["request"],
                  "params": {"sessionId": session}})
            answer = wait(30, "other") or {}
            record["requests"].append({"method": "(answer)", "params": answer.get("error")})
            save()
        elif "sleep" in step:
            wait(step["sleep"])
        elif "raw" in step:
            print(step["raw"], flush=True)
        elif "stderr" in step:
            sys.stderr.write(step["stderr"] + "\n")
            sys.stderr.flush()
        elif "exit" in step:
            save()
            os._exit(step["exit"])
    answer = {"stopReason": plan.get("stop", "end_turn")}
    if "usage" in plan:
        answer["usage"] = plan["usage"]
    result(prompt_id, answer)


while True:
    msg = inbox.get()
    if msg is None:
        closed()
    method = msg.get("method")
    if method is None:
        continue
    record["requests"].append({"method": method, "params": msg.get("params")})
    save()
    rid = msg.get("id")
    params = msg.get("params") or {}
    if method == "initialize":
        result(rid, {"protocolVersion": plan.get("protocol", 1),
                     "agentCapabilities": {"loadSession": True},
                     "authMethods": []})
    elif method in ("session/new", "session/resume"):
        failure = plan.get("open_error" if method == "session/new" else "resume_error")
        if failure:
            error(rid, failure)
            continue
        server = (params.get("mcpServers") or [{}])[0]
        if method == "session/new":
            result(rid, {"sessionId": session})
        else:
            session = params.get("sessionId")
            result(rid, {})
        announce()
    elif method == "session/set_model":
        if plan.get("model_error"):
            error(rid, plan["model_error"])
        else:
            result(rid, {})
    elif method == "session/prompt":
        try:
            run_turn(rid)
        except Cancelled:
            result(rid, {"stopReason": "cancelled"})
    elif rid is not None:
        error(rid, {"code": -32601, "message": "Method not found"})

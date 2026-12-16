"""A stand-in for `claude`, `codex` or `opencode` in the assistant's CLI tests.

Usage (from a generated wrapper script):
    fake_cli.py <claude|codex|opencode> <version> <script.jsonl> <record.json> <catalog.json> [cli args...]

`--version`, `claude auth status`, `codex login status` and `codex debug
models` answer like the real programs. Anything else is a turn: it records
what it was given (arguments, working directory, stdin, environment names,
the private files it was pointed at) into <record.json>, then replays
<script.jsonl> line by line on stdout. Lines holding a "fake" key are
directives instead of output:
    {"fake": "mcp", "tool": "list_voices", "args": {}}  call the MCP server the
        command line names, with the token from the environment, like the CLI
    {"fake": "sleep", "secs": 30}                       wait (cancellation tests)
    {"fake": "raw", "text": "not json"}                 print a raw line
    {"fake": "stderr", "text": "..."}                   write to stderr
    {"fake": "exit", "code": 3}                          exit now with that code
"""
import json
import os
import stat
import sys
import time
import urllib.request

# UTF-8 everywhere, as the real CLIs (Windows' Python defaults to the ANSI
# code page for files and pipes).
for stream in (sys.stdin, sys.stdout, sys.stderr):
    stream.reconfigure(encoding="utf-8")

mode, version, script, record_path, catalog = sys.argv[1:6]
args = sys.argv[6:]
record = {"args": args, "cwd": os.getcwd(), "env": sorted(os.environ.keys()),
          "path": os.environ.get("PATH"), "home": os.environ.get("HOME"), "mcp_calls": []}


def save():
    with open(record_path, "w", encoding="utf-8") as f:
        json.dump(record, f, ensure_ascii=False, indent=1)


def after(flag):
    return args[args.index(flag) + 1] if flag in args else None


def configs():
    """Codex `-c key=value` pairs."""
    out = {}
    for i, a in enumerate(args):
        if a == "-c" and i + 1 < len(args):
            k, _, v = args[i + 1].partition("=")
            out[k] = v
    return out


def file_info(path):
    if not path or not os.path.exists(path):
        return None
    mode_bits = stat.S_IMODE(os.stat(path).st_mode)
    with open(path, encoding="utf-8") as f:
        return {"mode": oct(mode_bits), "text": f.read()}


def mcp_endpoint():
    if mode == "opencode":
        cfg = json.loads(file_info(os.environ["OPENCODE_CONFIG"])["text"])
        srv = cfg["mcp"]["servers"]["clone-studio"]
        auth = srv["headers"]["Authorization"]
        for k, v in os.environ.items():
            auth = auth.replace("{env:%s}" % k, v)
        return srv["url"], auth
    if mode == "claude":
        cfg = json.loads(file_info(after("--mcp-config"))["text"])
        srv = cfg["mcpServers"]["clone-studio"]
        auth = srv["headers"]["Authorization"]
        for k, v in os.environ.items():
            auth = auth.replace("${%s}" % k, v)
        return srv["url"], auth
    c = configs()
    url = json.loads(c["mcp_servers.clone-studio.url"])
    var = json.loads(c["mcp_servers.clone-studio.bearer_token_env_var"])
    return url, "Bearer " + os.environ.get(var, "")


def mcp_call(tool, arguments):
    url, auth = mcp_endpoint()
    body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                       "params": {"name": tool, "arguments": arguments}}).encode()
    req = urllib.request.Request(url, data=body, method="POST", headers={
        "Authorization": auth, "Content-Type": "application/json",
        "Accept": "application/json, text/event-stream", "MCP-Protocol-Version": "2025-06-18"})
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return {"status": r.status, "body": json.loads(r.read())}
    except urllib.error.HTTPError as e:
        return {"status": e.code, "body": e.read().decode("utf-8", "replace")}


def codex_refusal(tool):
    """Codex 0.172.0's rule for MCP calls in `exec` with approval_policy
    "never": a tool whose annotations say destructive or open-world (MCP's
    default when a hint is missing) needs an approval nobody can give, so
    the call is refused, unless the server or the tool is pre-approved."""
    if mode != "codex":
        return None
    c = configs()
    approved = any(json.loads(c.get(k, '""') or '""') == "approve" for k in [
        "mcp_servers.clone-studio.default_tools_approval_mode",
        "mcp_servers.clone-studio.tools.%s.approval_mode" % tool])
    if approved:
        return None
    url, auth = mcp_endpoint()
    body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}).encode()
    req = urllib.request.Request(url, data=body, method="POST", headers={
        "Authorization": auth, "Content-Type": "application/json",
        "Accept": "application/json, text/event-stream", "MCP-Protocol-Version": "2025-06-18"})
    with urllib.request.urlopen(req, timeout=30) as r:
        raw = r.read().decode()
    if raw.startswith("data:") or "\ndata:" in raw:
        raw = [l[5:] for l in raw.splitlines() if l.startswith("data:")][-1]
    tools = json.loads(raw)["result"]["tools"]
    a = next((t.get("annotations") or {} for t in tools if t["name"] == tool), {})
    if a.get("destructiveHint", True) or a.get("openWorldHint", True):
        return "MCP tool call requires approval, but approval policy is never"
    return None


if args[:1] == ["--version"]:
    print({"claude": f"{version} (Claude Code)", "codex": f"codex-cli {version}",
           "opencode": f"opencode v{version}"}[mode])
    sys.exit(0)
if mode == "opencode" and args[:2] == ["auth", "list"]:
    print(json.dumps([{"id": "opencode"}]))
    sys.exit(0)
if mode == "claude" and args[:2] == ["auth", "status"]:
    print(json.dumps({"loggedIn": True, "authMethod": "claude.ai", "subscriptionType": "max",
                      "email": "someone@example.com"}))
    sys.exit(0)
if mode == "codex" and args[:2] == ["login", "status"]:
    print("Logged in using ChatGPT")
    sys.exit(0)
if mode == "codex" and args[:2] == ["debug", "models"]:
    with open(catalog, encoding="utf-8") as f:
        sys.stdout.write(f.read())
    sys.exit(0)

record["stdin"] = sys.stdin.read()
if mode == "opencode":
    config_dir = os.environ.get("OPENCODE_CONFIG_DIR", "")
    record["opencode_config_file"] = file_info(os.environ.get("OPENCODE_CONFIG"))
    agent = after("--agent")
    record["opencode_agent_file"] = file_info(os.path.join(config_dir, "agents", f"{agent}.md"))
    record["opencode_dir"] = sorted(
        os.path.relpath(os.path.join(r, f), config_dir) for r, _, fs in os.walk(config_dir) for f in fs)
    record["opencode_env"] = {k: v for k, v in os.environ.items() if k.startswith("OPENCODE_")}
elif mode == "claude":
    record["system_prompt_file"] = file_info(after("--system-prompt-file"))
    record["mcp_config_file"] = file_info(after("--mcp-config"))
else:
    path = json.loads(configs().get("model_catalog_json", '""') or '""')
    record["catalog_file"] = file_info(path)
save()

with open(script, encoding="utf-8") as f:
    for line in f:
        line = line.rstrip("\n")
        if not line.strip():
            continue
        d = None
        try:
            d = json.loads(line)
        except ValueError:
            pass
        if isinstance(d, dict) and "fake" in d:
            kind = d["fake"]
            if kind == "mcp":
                refused = codex_refusal(d["tool"])
                if refused:
                    record["mcp_calls"].append({"tool": d["tool"], "refused": refused})
                    print(json.dumps({"type": "item.completed", "item": {
                        "id": "refused", "type": "mcp_tool_call", "server": "clone-studio",
                        "tool": d["tool"], "status": "failed", "error": {"message": refused}}}),
                          flush=True)
                else:
                    record["mcp_calls"].append({"tool": d["tool"], "result": mcp_call(d["tool"], d.get("args", {}))})
                save()
            elif kind == "sleep":
                time.sleep(d["secs"])
            elif kind == "raw":
                print(d["text"], flush=True)
            elif kind == "stderr":
                sys.stderr.write(d["text"] + "\n")
                sys.stderr.flush()
            elif kind == "exit":
                save()
                sys.exit(d["code"])
            continue
        print(line, flush=True)
save()

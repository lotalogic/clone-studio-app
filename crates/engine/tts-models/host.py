"""Clone Studio TTS model host: runs one model's adapter over the sidecar
protocol (JSON lines; see crates/engine/src/protocol.rs and sidecar.rs).

usage: python -I -B host.py <adapter.py>

The adapter is our code, shipped with the app next to its manifest. It
defines:

    load(model_dir, device) -> dict | None      # dtype, notes
    create_voice(ref_audio, ref_text, language, output) -> dict | None
    generate(text, language, profile, preset, speed) -> (samples, sample_rate)
    unload() -> None                             # optional

A voice separator's adapter (crates/engine/separators/) defines instead of
create_voice and generate:

    separate(input, output, channels, sample_rate, progress) -> dict | None

which reads raw float32 interleaved audio from `input`, writes the
separated stem to `output` in the same layout, and calls
`progress(fraction)` as it goes.

`profile` is the path of a voice profile written by create_voice; `preset`
is a preset voice id (from the manifest) instead. Exactly one is set.

This host never lets the adapter touch the network: every file was
downloaded and checked by the Rust engine, and any socket is refused.
"""

import os
import sys

# Never touch the network: the app downloads the models itself.
for _k in ("HF_HUB_OFFLINE", "TRANSFORMERS_OFFLINE", "HF_DATASETS_OFFLINE"):
    os.environ[_k] = "1"
os.environ.setdefault("HF_HUB_DISABLE_TELEMETRY", "1")
os.environ.setdefault("TOKENIZERS_PARALLELISM", "false")
os.environ.setdefault("TQDM_DISABLE", "1")
os.environ.setdefault("HF_HUB_DISABLE_PROGRESS_BARS", "1")

# The protocol stream is a private copy of stdout; fd 1 goes to stderr so
# that any print, Python or native, becomes a log line.
_PROTO_FD = os.dup(1)
os.dup2(2, 1)
sys.stdout = sys.stderr

# The requests come on a private copy of stdin, and fd 0 (the process's
# standard input handle) becomes NUL. Windows: a thread blocked reading a
# synchronous pipe blocks every other use of that pipe's file object, and
# loading a native library queries the standard handles (the C runtime's
# start-up does): importing numpy hung for good while the reader thread
# waited for the next request (Kokoro's load, 2026-11-26).
_REQ_FD = os.dup(0)
_nul = os.open(os.devnull, os.O_RDONLY)
os.dup2(_nul, 0)
os.close(_nul)
if sys.platform == "win32":
    import ctypes as _ctypes
    import msvcrt as _msvcrt

    _ctypes.windll.kernel32.SetStdHandle(-10, _ctypes.c_void_p(_msvcrt.get_osfhandle(0)))
    # The host's console (hidden: CREATE_NO_WINDOW) to UTF-8: console
    # programs a library starts (a `cmd.exe` behind `os.popen`) write their
    # messages to the inherited stderr in the console's output code page,
    # the OEM one by default (cp850: "ex\x82cutable"), which is not UTF-8.
    _ctypes.windll.kernel32.SetConsoleOutputCP(65001)
sys.stdin = open(os.devnull, encoding="utf-8")
_requests = os.fdopen(_REQ_FD, "rb")

import importlib.util  # noqa: E402
import json  # noqa: E402
import math  # noqa: E402
import queue  # noqa: E402
import socket  # noqa: E402
import threading  # noqa: E402
import time  # noqa: E402
import traceback  # noqa: E402
import wave  # noqa: E402

PROTOCOL_VERSION = 1


class NetworkRefused(OSError):
    pass


def _refuse(*_a, **_k):
    raise NetworkRefused("Clone Studio's TTS host refuses network access: every file is downloaded by the app.")


# Offline by construction, not by convention: no library can open a
# connection (Unix sockets for local IPC stay allowed).
_orig_connect = socket.socket.connect


def _guarded_connect(self, address):
    if self.family == getattr(socket, "AF_UNIX", None):
        return _orig_connect(self, address)
    _refuse()


socket.socket.connect = _guarded_connect
socket.socket.connect_ex = lambda self, address: _guarded_connect(self, address) or 0
socket.create_connection = _refuse
socket.getaddrinfo = _refuse

if sys.platform == "win32":
    # Windows has no native socketpair: Python makes one from a listening
    # loopback socket and a connect() to it, which the guard above would
    # refuse, and asyncio's event loop needs one. It is local IPC, as
    # AF_UNIX is elsewhere: the connect goes only to the listener made here.
    def _local_socketpair(family=socket.AF_INET, type=socket.SOCK_STREAM, proto=0):
        lsock = socket.socket(family, type, proto)
        try:
            lsock.bind(("127.0.0.1", 0))
            lsock.listen(1)
            csock = socket.socket(family, type, proto)
            try:
                _orig_connect(csock, lsock.getsockname()[:2])
                ssock, _ = lsock.accept()
            except BaseException:
                csock.close()
                raise
        finally:
            lsock.close()
        return ssock, csock

    socket.socketpair = _local_socketpair

_proto = os.fdopen(_PROTO_FD, "w", encoding="utf-8", buffering=1)
_send_lock = threading.Lock()


def send(obj):
    line = json.dumps(obj, ensure_ascii=False, allow_nan=False)
    with _send_lock:
        _proto.write(line + "\n")
        _proto.flush()


def log(msg):
    print(f"[tts-host] {msg}", file=sys.stderr, flush=True)


class RequestError(Exception):
    def __init__(self, kind, message):
        super().__init__(message)
        self.kind = kind


def _stdin_reader(q):
    for raw in _requests:
        q.put(raw)
    os._exit(0)


_WIN_MEMORY = None


def _windows_peak_working_set():
    """Peak working set of this process in bytes.

    The function is looked up once, on the main thread before the sampling
    thread starts (see `Peak`): looking it up again from that thread every
    50 ms (`WinDLL` is a LoadLibrary) deadlocked with the main thread
    loading numpy's extension DLL under the loader lock (Kokoro's load hung
    for good, 2026-11-26)."""
    global _WIN_MEMORY
    import ctypes

    if _WIN_MEMORY is None:
        from ctypes import wintypes

        class Counters(ctypes.Structure):
            _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD)] + [
                (n, ctypes.c_size_t)
                for n in (
                    "PeakWorkingSetSize",
                    "WorkingSetSize",
                    "QuotaPeakPagedPoolUsage",
                    "QuotaPagedPoolUsage",
                    "QuotaPeakNonPagedPoolUsage",
                    "QuotaNonPagedPoolUsage",
                    "PagefileUsage",
                    "PeakPagefileUsage",
                )
            ]

        k32 = ctypes.WinDLL("kernel32")
        k32.GetCurrentProcess.restype = wintypes.HANDLE
        info = k32.K32GetProcessMemoryInfo
        info.argtypes = [wintypes.HANDLE, ctypes.POINTER(Counters), wintypes.DWORD]
        _WIN_MEMORY = (info, k32.GetCurrentProcess(), Counters)
    info, process, Counters = _WIN_MEMORY
    c = Counters()
    c.cb = ctypes.sizeof(Counters)
    if not info(process, ctypes.byref(c), c.cb):
        return None
    return c.PeakWorkingSetSize


def footprint_bytes():
    """Physical footprint (what Activity Monitor shows; RSS misses the MPS
    allocator), else peak RSS."""
    if sys.platform == "darwin":
        try:
            import ctypes

            libc = ctypes.CDLL("/usr/lib/libSystem.B.dylib")
            buf = ctypes.create_string_buffer(512)
            # rusage_info_v2: uuid[16], then u64 fields; ri_phys_footprint at 72.
            if libc.proc_pid_rusage(os.getpid(), 2, buf) == 0:
                return int.from_bytes(buf.raw[72:80], "little")
        except Exception:  # noqa: BLE001
            pass
    if sys.platform == "win32":
        # No `resource` module: the peak working set, as peak RSS elsewhere.
        try:
            return _windows_peak_working_set()
        except Exception:  # noqa: BLE001
            return None
    try:
        import resource

        rss = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
        return rss if sys.platform == "darwin" else rss * 1024
    except Exception:  # noqa: BLE001
        return None


class Peak:
    """The highest footprint seen, sampled every 50 ms."""

    def __init__(self):
        # First reading here, on the main thread: it sets up what the
        # sampling thread then only calls (no library loading from it).
        self.value = footprint_bytes() or 0
        threading.Thread(target=self._loop, daemon=True).start()

    def _loop(self):
        while True:
            f = footprint_bytes() or 0
            if f > self.value:
                self.value = f
            time.sleep(0.05)

    def reset(self):
        self.value = footprint_bytes() or 0


PEAK = Peak()


def mb(b):
    return None if b is None else round(b / 2**20, 1)


def _as_floats(audio):
    """A flat list of floats (numpy is optional: the protocol tests run
    with a bare interpreter)."""
    try:
        import numpy as np

        return np.asarray(audio, dtype=np.float32).reshape(-1)
    except ImportError:
        return [float(x) for x in audio]


def write_wav(path, audio, sr):
    import array

    pcm = array.array("h", (int(max(-1.0, min(1.0, float(x))) * 32767.0) for x in audio))
    if sys.byteorder == "big":
        pcm.byteswap()
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    tmp = path + ".tmp"
    with wave.open(tmp, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(sr)
        w.writeframes(pcm.tobytes())
    os.replace(tmp, path)


def limit_peak(audio, ceiling=0.97):
    """Scales the clip down if it would clip (Chatterbox exceeds full scale
    on deep voices). Never raises the level."""
    audio = _as_floats(audio)
    if len(audio) == 0:
        raise RequestError("bad_output", "The model produced no audio.")
    peak = 0.0
    for x in audio:
        if not math.isfinite(float(x)):
            raise RequestError("bad_output", "The model produced invalid audio (NaN or infinity).")
        peak = max(peak, abs(float(x)))
    if peak > ceiling:
        audio = [float(x) * (ceiling / peak) for x in audio]
    return audio, peak


def read_preset(path):
    """A preset voice's profile is a small JSON file naming the preset."""
    try:
        with open(path, "rb") as f:
            head = f.read(4096)
        if head.lstrip().startswith(b"{"):
            obj = json.loads(head.decode("utf-8"))
            p = obj.get("preset")
            if isinstance(p, str) and p:
                return p
    except (OSError, ValueError):
        pass
    return None


def candidates(pref):
    order = [d for d in os.environ.get("CS_DEVICES", "cpu").split(",") if d]
    if pref in ("auto", None):
        return order
    return [pref]


class Host:
    def __init__(self, adapter):
        self.adapter = adapter
        self.info = None
        self.model_dir = None

    def status(self, _req, _p):
        return {
            "offline": os.environ.get("HF_HUB_OFFLINE") == "1" and socket.create_connection is _refuse,
            "model": os.environ.get("CS_MODEL_ID"),
            "loaded": self.info is not None,
            "footprint_mb": mb(footprint_bytes()),
        }

    def load(self, req, progress):
        model_dir = req.get("model_dir")
        if not model_dir or not os.path.isdir(model_dir):
            raise RequestError("model_missing", f"Model folder not found: {model_dir}")
        if self.info is not None and self.model_dir == model_dir:
            return self.info
        progress("loading-model", None)
        PEAK.reset()
        failures = []
        t0 = time.perf_counter()
        for device in candidates(req.get("device")):
            try:
                t1 = time.perf_counter()
                extra = self.adapter.load(model_dir, device) or {}
                load_secs = time.perf_counter() - t1
            except Exception as e:  # noqa: BLE001
                traceback.print_exc(file=sys.stderr)
                failures.append({"device": device, "error": f"{type(e).__name__}: {e}"})
                try:
                    if hasattr(self.adapter, "unload"):
                        self.adapter.unload()
                except Exception:  # noqa: BLE001
                    pass
                continue
            self.model_dir = model_dir
            self.info = {
                "device": device,
                "dtype": extra.get("dtype", "float32"),
                "sample_rate": int(os.environ.get("CS_SAMPLE_RATE", "24000")),
                "import_secs": round(t1 - t0, 3),
                "load_secs": round(load_secs, 3),
                "fallbacks": failures,
                "torch": extra.get("torch"),
                "peak_rss_mb": mb(PEAK.value),
            }
            log(f"loaded on {device} in {load_secs:.1f}s, footprint {mb(footprint_bytes())} MB")
            return self.info
        raise RequestError("load_failed", "; ".join(f"{f['device']}: {f['error']}" for f in failures))

    def create_voice(self, req, progress):
        self._need_loaded(req, progress)
        progress("cloning", None)
        t0 = time.perf_counter()
        out = req.get("output")
        if not out:
            raise RequestError("bad_request", "output is required")
        r = self.adapter.create_voice(req.get("ref_audio"), req.get("ref_text") or "", req.get("language"), out) or {}
        if not os.path.isfile(out):
            raise RequestError("bad_output", "The model wrote no voice profile.")
        return {
            "ref_text": r.get("ref_text", req.get("ref_text") or ""),
            "ref_secs": float(r.get("ref_secs", 0.0)),
            "elapsed_secs": round(time.perf_counter() - t0, 3),
        }

    def generate(self, req, progress):
        self._need_loaded(req, progress)
        text = (req.get("text") or "").strip()
        if not text:
            raise RequestError("bad_request", "There is no text to speak.")
        voice = req.get("voice")
        preset = req.get("preset") or (read_preset(voice) if voice else None)
        profile = None if preset else voice
        if not preset and not (profile and os.path.isfile(profile)):
            raise RequestError("voice_missing", "The voice profile is missing.")
        progress("generating", None)
        PEAK.reset()
        t0 = time.perf_counter()
        # The model's declared parameters (manifest `[[parameters]]`), checked
        # in Rust before they reach here; keyword arguments of the adapter.
        params = req.get("params") or {}
        audio, sr = self.adapter.generate(text, req.get("language"), profile, preset, req.get("speed"), **params)
        elapsed = time.perf_counter() - t0
        audio, raw_peak = limit_peak(audio)
        write_wav(req["output"], audio, int(sr))
        dur = len(audio) / float(sr)
        return {
            "duration_secs": round(dur, 3),
            "sample_rate": int(sr),
            "elapsed_secs": round(elapsed, 3),
            "rtf": round(elapsed / dur, 3) if dur else None,
            "peak_rss_mb": mb(PEAK.value),
            "gpu_mb": mb(footprint_bytes()),
            "raw_peak": round(raw_peak, 4),
        }

    def separate(self, req, progress):
        if not hasattr(self.adapter, "separate"):
            raise RequestError("bad_request", "This model does not separate audio.")
        self._need_loaded(req, progress)
        src, dst = req.get("input"), req.get("output")
        if not src or not dst or not os.path.isfile(src):
            raise RequestError("bad_request", "input (an existing file) and output are required")
        PEAK.reset()
        t0 = time.perf_counter()
        # The fraction travels as the message of a "generating" progress
        # line, a stage the Rust side already knows.
        r = self.adapter.separate(
            src,
            dst,
            int(req.get("channels") or 2),
            int(req.get("sample_rate") or 0),
            lambda f: progress("generating", f"{float(f):.4f}"),
        ) or {}
        if not os.path.isfile(dst):
            raise RequestError("bad_output", "The model wrote no audio.")
        r.update({"elapsed_secs": round(time.perf_counter() - t0, 3), "peak_rss_mb": mb(PEAK.value)})
        return r

    def unload(self, _req, _p):
        if self.info is not None and hasattr(self.adapter, "unload"):
            self.adapter.unload()
        self.info = None
        return {"footprint_mb": mb(footprint_bytes())}

    def _need_loaded(self, req, progress):
        if self.info is None:
            md = req.get("model_dir") or os.environ.get("CS_MODEL_DIR")
            self.load({"model_dir": md, "device": "auto"}, progress)


def load_adapter(path):
    spec = importlib.util.spec_from_file_location("cs_adapter", path)
    if spec is None or spec.loader is None:
        raise SystemExit(f"cannot load adapter {path}")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def sanitize(obj):
    if isinstance(obj, float) and not math.isfinite(obj):
        return None
    if isinstance(obj, dict):
        return {k: sanitize(v) for k, v in obj.items()}
    if isinstance(obj, list):
        return [sanitize(v) for v in obj]
    return obj


def main():
    if len(sys.argv) < 2:
        raise SystemExit("usage: host.py <adapter.py>")
    q = queue.Queue()
    threading.Thread(target=_stdin_reader, args=(q,), daemon=True).start()
    adapter = load_adapter(sys.argv[1])
    host = Host(adapter)
    ops = {
        "status": host.status,
        "load": host.load,
        "unload": host.unload,
        "create_voice": host.create_voice,
        "generate": host.generate,
        "separate": host.separate,
        "ping": lambda _r, _p: {},
    }
    send({"type": "hello", "protocol": PROTOCOL_VERSION, "pid": os.getpid(), "python": sys.version.split()[0]})
    while True:
        raw = q.get()
        try:
            req = json.loads(raw)
            if not isinstance(req, dict):
                raise ValueError("request is not an object")
        except Exception as e:  # noqa: BLE001
            send({"type": "error", "id": None, "kind": "bad_request", "message": f"Invalid request: {e}"})
            continue
        rid = req.get("id")
        op = req.get("op")

        def progress(stage, message, rid=rid):
            send({"type": "progress", "id": rid, "stage": stage, "message": message})

        if op == "shutdown":
            send({"type": "result", "id": rid, "result": {}})
            _proto.flush()
            os._exit(0)
        handler = ops.get(op)
        if handler is None:
            send({"type": "error", "id": rid, "kind": "bad_request", "message": f"Unknown op: {op}"})
            continue
        try:
            send({"type": "result", "id": rid, "result": sanitize(handler(req, progress))})
        except RequestError as e:
            send({"type": "error", "id": rid, "kind": e.kind, "message": str(e)})
        except NetworkRefused as e:
            traceback.print_exc(file=sys.stderr)
            send({"type": "error", "id": rid, "kind": "network_refused", "message": str(e)})
        except Exception as e:  # noqa: BLE001
            traceback.print_exc(file=sys.stderr)
            kind = "out_of_memory" if "out of memory" in str(e).lower() else "internal"
            send({"type": "error", "id": rid, "kind": kind, "message": f"{type(e).__name__}: {e}"})


if __name__ == "__main__":
    main()

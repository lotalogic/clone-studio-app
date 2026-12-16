"""Clone Studio OmniVoice sidecar.

Speaks JSON lines: one request per line on stdin, responses and events on
stdout, logs on stderr. Started and owned by the Rust engine (cs-engine);
see crates/engine/README.md for the protocol.

Requests:  {"id": 1, "op": "load", ...}
Events:    {"type": "hello", ...}                      (once, at start)
           {"type": "progress", "id": 1, "stage": "...", "message": "..."}
Responses: {"type": "result", "id": 1, "result": {...}}
           {"type": "error", "id": 1, "kind": "...", "message": "..."}
"""

import os
import sys

# Never touch the network: the app downloads the models itself.
for _k in ("HF_HUB_OFFLINE", "TRANSFORMERS_OFFLINE", "HF_DATASETS_OFFLINE"):
    os.environ[_k] = "1"
os.environ.setdefault("HF_HUB_DISABLE_TELEMETRY", "1")
os.environ.setdefault("TOKENIZERS_PARALLELISM", "false")
# Progress bars are noise in a log forwarded line by line.
os.environ.setdefault("TQDM_DISABLE", "1")
os.environ.setdefault("HF_HUB_DISABLE_PROGRESS_BARS", "1")

# Protect the protocol stream: keep a private copy of the real stdout and
# point fd 1 (and sys.stdout) at stderr, so prints from any library, Python or
# native, end up as log lines instead of corrupting the JSON stream.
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
sys.stdin = open(os.devnull, encoding="utf-8")
_requests = os.fdopen(_REQ_FD, "rb")

import gc  # noqa: E402
import json  # noqa: E402
import math  # noqa: E402
import queue  # noqa: E402
import threading  # noqa: E402
import time  # noqa: E402
import traceback  # noqa: E402
import wave  # noqa: E402

PROTOCOL_VERSION = 1

_proto = os.fdopen(_PROTO_FD, "w", encoding="utf-8", buffering=1)
_send_lock = threading.Lock()


def send(obj):
    line = json.dumps(obj, ensure_ascii=False, allow_nan=False)
    with _send_lock:
        _proto.write(line + "\n")
        _proto.flush()


def log(msg):
    print(f"[sidecar] {msg}", file=sys.stderr, flush=True)


class RequestError(Exception):
    """An error meant for the user, with a machine-readable kind."""

    def __init__(self, kind, message):
        super().__init__(message)
        self.kind = kind


def _stdin_reader(q):
    # Exit as soon as stdin closes, even in the middle of a generation: the
    # parent is gone (or dropped us) and nobody will read the result.
    for raw in _requests:
        q.put(raw)
    os._exit(0)


def _windows_peak_working_set():
    """Peak working set of this process in bytes (Windows has no
    `resource` module)."""
    import ctypes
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
    k32.K32GetProcessMemoryInfo.argtypes = [wintypes.HANDLE, ctypes.POINTER(Counters), wintypes.DWORD]
    c = Counters()
    c.cb = ctypes.sizeof(Counters)
    if not k32.K32GetProcessMemoryInfo(k32.GetCurrentProcess(), ctypes.byref(c), c.cb):
        return None
    return c.PeakWorkingSetSize


def _peak_rss_mb():
    if sys.platform == "win32":
        try:
            b = _windows_peak_working_set()
            return None if b is None else round(b / (1024 * 1024), 1)
        except Exception:
            return None
    try:
        import resource

        rss = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
        # Bytes on macOS, kilobytes on Linux.
        return round(rss / (1024 * 1024 if sys.platform == "darwin" else 1024), 1)
    except Exception:
        return None


def _gpu_mb():
    """Accelerator memory: peak allocated on CUDA, driver total on MPS."""
    try:
        import torch

        if torch.cuda.is_available():
            return round(torch.cuda.max_memory_allocated() / 2**20, 1)
        if torch.backends.mps.is_available():
            return round(torch.mps.driver_allocated_memory() / 2**20, 1)
    except Exception:
        pass
    return None


class Engine:
    def __init__(self):
        self.model = None
        self.info = None
        self.model_dir = None
        self._prompts = {}

    # ------------------------------------------------------------ load

    def load(self, req, progress):
        model_dir = req.get("model_dir")
        pref = req.get("device", "auto")
        if not model_dir or not os.path.isdir(model_dir):
            raise RequestError("model_missing", f"OmniVoice model folder not found: {model_dir}")
        if self.model is not None and self.model_dir == model_dir and pref in ("auto", self.info["device"]):
            return self.info
        self.unload({}, progress)

        progress("loading-model", "Importing PyTorch and OmniVoice")
        t0 = time.perf_counter()
        import torch
        from omnivoice import OmniVoice

        import_secs = time.perf_counter() - t0
        if pref == "auto":
            candidates = []
            if torch.cuda.is_available():
                candidates.append("cuda:0")
            if torch.backends.mps.is_available():
                candidates.append("mps")
            candidates.append("cpu")
        elif pref == "cuda":
            candidates = ["cuda:0"]
        else:
            candidates = [pref]

        # Diagnostics: pretend these devices fail, to exercise the fallback.
        forced = {d for d in os.environ.get("CS_SIDECAR_FAIL_DEVICES", "").split(",") if d}
        failures = []
        for device in candidates:
            dtype = torch.float32 if device == "cpu" else torch.float16
            progress("loading-model", f"Loading OmniVoice on {device}")
            t1 = time.perf_counter()
            model = None
            try:
                if device in forced or device.split(":")[0] in forced:
                    raise RuntimeError("forced failure (CS_SIDECAR_FAIL_DEVICES)")
                model = OmniVoice.from_pretrained(model_dir, device_map=device, dtype=dtype)
                load_secs = time.perf_counter() - t1
                # Before the warm-up, so the check below runs the override too.
                split_off_reason = install_split_uncond(model)
                progress("loading-model", f"Checking OmniVoice on {device}")
                t2 = time.perf_counter()
                out = model.generate(text="Hello.", language="en", num_step=4)
                check_audio(out[0] if out else None)
                warmup_secs = time.perf_counter() - t2
            except Exception as e:  # noqa: BLE001 - any failure means "try the next device"
                msg = f"{type(e).__name__}: {e}"
                log(f"device {device} failed: {msg}")
                traceback.print_exc(file=sys.stderr)
                failures.append({"device": device, "error": msg[:2000]})
                del model
                free_memory()
                continue
            self.model = model
            self.model_dir = model_dir
            self.info = {
                "device": device,
                "dtype": str(dtype).replace("torch.", ""),
                "sample_rate": int(model.sampling_rate),
                "import_secs": round(import_secs, 3),
                "load_secs": round(load_secs, 3),
                "warmup_secs": round(warmup_secs, 3),
                "fallbacks": failures,
                "torch": torch.__version__,
                "peak_rss_mb": _peak_rss_mb(),
                # Informational; the Rust side ignores fields it does not know.
                "split_uncond": split_uncond_active(model),
            }
            log(f"loaded on {device} ({self.info['dtype']}) in {load_secs:.1f}s")
            if self.info["split_uncond"]:
                log("split-uncond: active")
            else:
                log(f"split-uncond: inactive ({split_off_reason or 'disabled after a runtime error'})")
            return self.info
        detail = "; ".join(f"{f['device']}: {f['error']}" for f in failures)
        raise RequestError("load_failed", f"OmniVoice could not run on any device ({detail})")

    def unload(self, _req, _progress):
        if self.model is None:
            return {}
        self.model = None
        self.info = None
        self.model_dir = None
        self._prompts.clear()
        free_memory()
        return {}

    def _require_model(self):
        if self.model is None:
            raise RequestError("not_loaded", "The voice model is not loaded.")
        return self.model

    # ------------------------------------------------------------ voice

    def create_voice(self, req, progress):
        model = self._require_model()
        ref_audio = req.get("ref_audio")
        ref_text = (req.get("ref_text") or "").strip()
        output = req.get("output")
        if not ref_audio or not os.path.isfile(ref_audio):
            raise RequestError("bad_request", f"Reference recording not found: {ref_audio}")
        if not ref_text:
            # Without a transcript OmniVoice would download its own Whisper.
            raise RequestError("bad_request", "The reference transcript is empty.")
        if not output:
            raise RequestError("bad_request", "No output path for the voice profile.")
        progress("cloning", "Encoding the reference recording")
        t0 = time.perf_counter()
        prompt = model.create_voice_clone_prompt(ref_audio=ref_audio, ref_text=ref_text)
        os.makedirs(os.path.dirname(os.path.abspath(output)), exist_ok=True)
        tmp = output + ".tmp"
        prompt.save(tmp)
        os.replace(tmp, output)
        self._prompts.pop(output, None)
        tokens = prompt.ref_audio_tokens
        return {
            "ref_text": prompt.ref_text,
            "ref_secs": round(tokens.shape[-1] / model.audio_tokenizer.config.frame_rate, 3),
            "elapsed_secs": round(time.perf_counter() - t0, 3),
        }

    def _prompt(self, path):
        from omnivoice import VoiceClonePrompt

        if not path or not os.path.isfile(path):
            raise RequestError("voice_missing", f"Voice profile not found: {path}")
        # Re-cloning a voice in place renames a new profile over the old one:
        # a new inode, even if the modification times compare equal.
        st = os.stat(path)
        key = (st.st_ino, st.st_mtime_ns, st.st_size)
        cached = self._prompts.get(path)
        if cached and cached[0] == key:
            return cached[1]
        prompt = VoiceClonePrompt.load(path)
        self._prompts[path] = (key, prompt)
        return prompt

    def generate(self, req, progress):
        model = self._require_model()
        text = (req.get("text") or "").strip()
        output = req.get("output")
        if not text:
            raise RequestError("bad_request", "There is no text to speak.")
        if not output:
            raise RequestError("bad_request", "No output path for the audio.")
        prompt = self._prompt(req.get("voice"))
        kwargs = {}
        for key in ("num_step", "guidance_scale", "speed"):
            if req.get(key) is not None:
                kwargs[key] = req[key]
        progress("generating", None)
        t0 = time.perf_counter()
        audios = model.generate(
            text=text,
            language=req.get("language") or None,
            voice_clone_prompt=prompt,
            **kwargs,
        )
        elapsed = time.perf_counter() - t0
        audio = check_audio(audios[0] if audios else None)
        sr = int(model.sampling_rate)
        write_wav(output, audio, sr)
        duration = len(audio) / sr
        return {
            "duration_secs": round(duration, 3),
            "sample_rate": sr,
            "elapsed_secs": round(elapsed, 3),
            "rtf": round(elapsed / duration, 3) if duration > 0 else None,
            "peak_rss_mb": _peak_rss_mb(),
            "gpu_mb": _gpu_mb(),
        }

    def design(self, req, progress):
        """Voice design: speaks `text` in a voice described by `instruct`
        (OmniVoice's attribute list, e.g. "female, young adult"), with no
        reference. The random generators are seeded first, so one seed and
        one instruct give the same voice again (on the same device)."""
        model = self._require_model()
        text = (req.get("text") or "").strip()
        output = req.get("output")
        instruct = req.get("instruct")
        seed = req.get("seed")
        if not text:
            raise RequestError("bad_request", "There is no text to speak.")
        if not output:
            raise RequestError("bad_request", "No output path for the audio.")
        if instruct is not None and not isinstance(instruct, str):
            raise RequestError("bad_request", "instruct must be a string.")
        if not isinstance(seed, int) or isinstance(seed, bool) or not 0 <= seed < 2**32:
            raise RequestError("bad_request", "seed must be an integer from 0 to 2^32 - 1.")
        kwargs = {}
        for key in ("num_step", "guidance_scale"):
            if req.get(key) is not None:
                kwargs[key] = req[key]
        progress("generating", None)
        seed_everything(seed)
        t0 = time.perf_counter()
        try:
            audios = model.generate(
                text=text,
                language=req.get("language") or None,
                instruct=instruct or None,
                **kwargs,
            )
        except ValueError as e:
            # OmniVoice refuses instruct items it does not know.
            raise RequestError("bad_request", str(e)) from e
        elapsed = time.perf_counter() - t0
        audio = check_audio(audios[0] if audios else None)
        sr = int(model.sampling_rate)
        write_wav(output, audio, sr)
        duration = len(audio) / sr
        return {
            "duration_secs": round(duration, 3),
            "sample_rate": sr,
            "elapsed_secs": round(elapsed, 3),
            "rtf": round(elapsed / duration, 3) if duration > 0 else None,
            "peak_rss_mb": _peak_rss_mb(),
            "gpu_mb": _gpu_mb(),
        }


def seed_everything(seed):
    import random

    import numpy as np
    import torch

    random.seed(seed)
    np.random.seed(seed)
    # Seeds the CPU, CUDA and MPS generators alike.
    torch.manual_seed(seed)


def check_audio(audio):
    import numpy as np

    if audio is None or len(audio) == 0:
        raise RequestError("bad_output", "The model produced no audio.")
    audio = np.asarray(audio, dtype=np.float32).reshape(-1)
    if not np.isfinite(audio).all():
        raise RequestError("bad_output", "The model produced invalid audio (NaN or infinity).")
    return audio


def write_wav(path, audio, sr):
    import numpy as np

    pcm = (np.clip(audio, -1.0, 1.0) * 32767.0).astype("<i2")
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    tmp = path + ".tmp"
    with wave.open(tmp, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(sr)
        w.writeframes(pcm.tobytes())
    os.replace(tmp, path)


def free_memory():
    gc.collect()
    try:
        import torch

        if torch.cuda.is_available():
            torch.cuda.empty_cache()
        if torch.backends.mps.is_available():
            torch.mps.empty_cache()
    except Exception:
        pass


# ---------------------------------------------------------------- split-uncond
#
# OmniVoice's classifier-free guidance runs a batch of two rows per decoding
# step: [conditional, unconditional]. The unconditional row only holds the
# target tokens, but upstream pads it to the conditional length (style + text +
# reference audio + target); the padded positions attend only to themselves, so
# they change nothing in the target logits yet cost a forward over the whole
# reference at every step. Running the unconditional row on its own, over the
# target tokens only, gives the same logits (up to fp16 rounding) and was
# measured 27-42 % faster on MPS with an unchanged Whisper WER. Do not expect
# token-identical audio for the same seed: the iterative decode amplifies any
# rounding difference, exactly as upstream does when only the batch padding
# changes, so compare logits, not outputs.
#
# This replaces the private OmniVoice._generate_iterative, so it is tied to the
# exact upstream code it was written against: on any other omnivoice version or
# source it stays off. After an upgrade, re-read the upstream method, re-run the
# logits equivalence check, then update _SPLIT_UNCOND_FOR.
_SPLIT_UNCOND_FOR = (
    "0.2.1",
    # sha256 of inspect.getsource(OmniVoice._generate_iterative) in 0.2.1.
    "73de190dbf2fe162915070db54f3df7afcbff4a3eb3bb24ce7918734df3cfc23",
)


def install_split_uncond(model):
    """Installs the override on this model instance. Returns None when it is
    installed, otherwise why not (upstream then runs unchanged)."""
    if os.environ.get("CLONE_STUDIO_SPLIT_UNCOND", "1") == "0":
        return "disabled by CLONE_STUDIO_SPLIT_UNCOND=0"
    try:
        import hashlib
        import importlib.metadata
        import inspect

        from omnivoice.models import omnivoice as ovm

        version = importlib.metadata.version("omnivoice")
        method = type(model)._generate_iterative
        digest = hashlib.sha256(inspect.getsource(method).encode()).hexdigest()
        if (version, digest) != _SPLIT_UNCOND_FOR:
            return (f"omnivoice {version}: _generate_iterative is not the "
                    f"{_SPLIT_UNCOND_FOR[0]} code this override was written for")
        helpers = (ovm._get_time_steps, ovm._gumbel_sample)
        upstream = model._generate_iterative
    except Exception as e:  # noqa: BLE001 - any doubt means "keep upstream"
        return f"install failed: {type(e).__name__}: {e}"

    def generate_iterative(task, gen_config):
        if task.batch_size != 1 or not model._split_uncond_on:
            return upstream(task, gen_config)
        try:
            return _split_uncond_iterative(model, task, gen_config, *helpers)
        except Exception as e:  # noqa: BLE001
            if "out of memory" in str(e).lower():
                raise  # upstream needs more memory, not less
            # A bug here must not cost the user their generation: switch off
            # for the rest of this process and redo the work upstream's way.
            log(f"split-uncond: disabled after {type(e).__name__}: {e}")
            traceback.print_exc(file=sys.stderr)
            model._split_uncond_on = False
            return upstream(task, gen_config)

    model._split_uncond_on = True
    model._generate_iterative = generate_iterative
    return None


def split_uncond_active(model):
    return bool(getattr(model, "_split_uncond_on", False))


def _split_uncond_iterative(model, task, gen_config, get_time_steps, gumbel_sample):
    """OmniVoice 0.2.1 _generate_iterative for a batch of one, with the
    unconditional row run as its own forward of target length. Everything
    else (schedule, scoring, layer penalty, Gumbel noise, top-k unmasking)
    follows upstream step for step, so the random draws happen in the same
    order and with the same shapes."""
    import torch

    cfg = model.config
    with torch.inference_mode():
        inp = model._prepare_inference_inputs(
            task.texts[0], task.target_lens[0], task.ref_texts[0], task.ref_audio_tokens[0],
            task.langs[0], task.instructs[0], gen_config.denoise,
        )
        c_ids, c_mask = inp["input_ids"], inp["audio_mask"]
        c_len, t_len = c_ids.size(2), task.target_lens[0]
        u_ids = c_ids[..., -t_len:].clone()
        u_mask = c_mask[..., -t_len:].clone()
        # Full bidirectional attention within each row, as upstream builds it.
        c_att = torch.ones((1, 1, c_len, c_len), dtype=torch.bool, device=model.device)
        u_att = torch.ones((1, 1, t_len, t_len), dtype=torch.bool, device=model.device)
        n_cb, mask_id = cfg.num_audio_codebook, cfg.audio_mask_id
        tokens = torch.full((1, n_cb, t_len), mask_id, dtype=torch.long, device=model.device)

        ts = get_time_steps(t_start=0.0, t_end=1.0, num_step=gen_config.num_step,
                            t_shift=gen_config.t_shift).tolist()
        total = rem = t_len * n_cb
        sched = []
        for step in range(gen_config.num_step):
            last = step == gen_config.num_step - 1
            num = rem if last else min(math.ceil(total * (ts[step + 1] - ts[step])), rem)
            sched.append(int(num))
            rem -= int(num)

        layer_ids = torch.arange(n_cb, device=model.device).view(1, -1, 1)
        for k in sched:
            # Upstream also runs the forward when k == 0, but discards it.
            if k <= 0:
                continue
            c_logits = model(input_ids=c_ids, audio_mask=c_mask, attention_mask=c_att).logits
            c_logits = c_logits[:, :, c_len - t_len:c_len, :].to(torch.float32)
            u_logits = model(input_ids=u_ids, audio_mask=u_mask, attention_mask=u_att).logits
            u_logits = u_logits.to(torch.float32)
            pred, scores = model._predict_tokens_with_scoring(c_logits, u_logits, gen_config)
            scores = scores - (layer_ids * gen_config.layer_penalty_factor)
            if gen_config.position_temperature > 0.0:
                scores = gumbel_sample(scores, gen_config.position_temperature)
            scores.masked_fill_(tokens != mask_id, -float("inf"))
            _, topk_idx = torch.topk(scores.flatten(), k)
            flat = tokens.flatten()
            flat[topk_idx] = pred.flatten()[topk_idx]
            tokens.copy_(flat.view_as(tokens))
            c_ids[..., c_len - t_len:c_len] = tokens
            u_ids[...] = tokens
        return [tokens[0]]


def main():
    q = queue.Queue()
    threading.Thread(target=_stdin_reader, args=(q,), daemon=True).start()
    engine = Engine()
    ops = {
        "load": engine.load,
        "unload": engine.unload,
        "create_voice": engine.create_voice,
        "generate": engine.generate,
        "design": engine.design,
        "ping": lambda _req, _p: {},
    }
    send(
        {
            "type": "hello",
            "protocol": PROTOCOL_VERSION,
            "pid": os.getpid(),
            "python": sys.version.split()[0],
        }
    )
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
            result = handler(req, progress)
            send({"type": "result", "id": rid, "result": sanitize(result)})
        except RequestError as e:
            send({"type": "error", "id": rid, "kind": e.kind, "message": str(e)})
        except Exception as e:  # noqa: BLE001
            traceback.print_exc(file=sys.stderr)
            kind = "out_of_memory" if "out of memory" in str(e).lower() else "internal"
            send({"type": "error", "id": rid, "kind": kind, "message": f"{type(e).__name__}: {e}"})


def sanitize(obj):
    """JSON cannot carry NaN; replace it rather than failing the response."""
    if isinstance(obj, float) and not math.isfinite(obj):
        return None
    if isinstance(obj, dict):
        return {k: sanitize(v) for k, v in obj.items()}
    if isinstance(obj, list):
        return [sanitize(v) for v in obj]
    return obj


if __name__ == "__main__":
    main()

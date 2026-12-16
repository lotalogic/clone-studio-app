"""Kyutai's Pocket TTS through the pocket-tts package (PyTorch, CPU).

One model per language, under <model_dir>/<code>/: `model.safetensors`
(public, voice encoder zeroed: ready-made voices only) or
`model-cloning.safetensors` (gated, with the encoder: cloning too),
`tokenizer.json`, and `voices/<name>.safetensors`, the voice states Kyutai
computed with that language's weights. All were downloaded and checked by
the app; nothing is fetched here: the package's own config for the language
is read and its `hf://` paths are replaced by these local files.

A preset id is `<code>-<name>` (`fr-estelle`); a cloned voice's profile is
the state pocket-tts exports after the reference (`export_model_state`),
tied to the language it was made with. The model of one language is kept;
another language reloads it (about a second).
"""

import os
import tempfile
from pathlib import Path

NAMES = {
    "en": "english",
    "fr": "french",
    "de": "german",
    "es": "spanish",
    "it": "italian",
    "pt": "portuguese",
    "nl": "dutch",
}

_dir = None
_model = None
_lang = None
_cloning = False
_states = {}


def load(model_dir, device):
    global _dir
    if device != "cpu":
        raise RuntimeError("Pocket TTS runs on the CPU only")
    import torch
    import pocket_tts  # noqa: F401  (the slow import, done at load)

    _dir = Path(model_dir)
    langs = [c for c in NAMES if (_dir / c / "tokenizer.json").is_file()]
    if not langs:
        raise RuntimeError("no Pocket TTS language is installed")
    return {"dtype": "float32", "torch": torch.__version__, "notes": "languages: " + ",".join(langs)}


def _weights(code):
    d = _dir / code
    cloning = d / "model-cloning.safetensors"
    if cloning.is_file():
        return cloning, True
    plain = d / "model.safetensors"
    if plain.is_file():
        return plain, False
    raise RuntimeError(f"Pocket TTS is not installed for {code!r}")


def _ensure(code):
    """The model of language `code`, loaded from the local files."""
    global _model, _lang, _cloning
    code = (code or "").split("-")[0].split("_")[0]
    if code not in NAMES:
        raise RuntimeError(f"Pocket TTS does not speak {code!r}")
    if _model is not None and _lang == code:
        return _model
    import yaml
    from pocket_tts import TTSModel
    from pocket_tts.utils.config import CONFIGS_DIR

    weights, cloning = _weights(code)
    tokenizer = _dir / code / "tokenizer.json"
    cfg = yaml.safe_load((CONFIGS_DIR / f"{NAMES[code]}.yaml").read_text(encoding="utf-8"))
    cfg["weights_path"] = str(weights)
    cfg["weights_path_without_voice_cloning"] = None
    cfg["flow_lm"]["lookup_table"]["tokenizer_path"] = str(tokenizer)
    fd, path = tempfile.mkstemp(suffix=".yaml", dir=str(_dir / code))
    with os.fdopen(fd, "w", encoding="utf-8") as f:
        yaml.safe_dump(cfg, f)
    try:
        model = TTSModel.load_model(config=path)
    finally:
        os.unlink(path)
    _model, _lang, _cloning = model, code, cloning
    _states.clear()
    return model


def _state(model, file):
    s = _states.get(file)
    if s is None:
        s = model.get_state_for_audio_prompt(Path(file))
        if len(_states) >= 4:
            _states.pop(next(iter(_states)))
        _states[file] = s
    return s


def create_voice(ref_audio, ref_text, language, output):
    from pocket_tts import export_model_state

    model = _ensure(language)
    if not _cloning:
        raise RuntimeError(
            "Pocket TTS is installed without its voice encoder (the gated files): it cannot clone. "
            "Add a Hugging Face token whose account accepted Kyutai's terms, then install it again."
        )
    import wave

    secs = 0.0
    try:
        with wave.open(str(ref_audio), "rb") as w:
            secs = w.getnframes() / float(w.getframerate())
    except Exception:  # noqa: BLE001 (not a 16-bit WAV: soundfile reads it)
        pass
    state = model.get_state_for_audio_prompt(Path(ref_audio))
    tmp = output + ".tmp.safetensors"
    export_model_state(state, tmp)
    os.replace(tmp, output)
    return {"ref_text": "", "ref_secs": secs}


def generate(text, language, profile, preset, speed, **_params):
    if preset:
        code, _, name = preset.partition("-")
        file = _dir / code / "voices" / (name.replace("-", "_") + ".safetensors")
        if not file.is_file():
            raise RuntimeError(f"unknown Pocket TTS voice {preset!r}")
    else:
        code, file = language, Path(profile)
    model = _ensure(code)
    audio = model.generate_audio(_state(model, str(file)), text)
    return audio.detach().cpu().numpy().reshape(-1), model.sample_rate


def unload():
    global _model, _lang
    _model = None
    _lang = None
    _states.clear()

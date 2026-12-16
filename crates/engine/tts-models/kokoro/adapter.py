"""Kokoro-82M through kokoro-onnx (ONNX Runtime, CPU): preset voices only.

Phonemes come from misaki's espeak-ng G2P, the route upstream's French
example takes (`examples/french.py` of kokoro-onnx 0.6.1); espeak-ng itself
is the library and data bundled in the espeakng-loader wheel, so nothing is
installed on the system. Kokoro does not clone: create_voice refuses.
"""

import os

# Upstream's voice id prefix: the espeak-ng language its phonemes need.
ESPEAK = {
    "a": "en-us",
    "b": "en-gb",
    "e": "es",
    "f": "fr-fr",
    "h": "hi",
    "i": "it",
    "j": "ja",
    "p": "pt-br",
    "z": "cmn",
}

_kokoro = None
_g2p = {}


def load(model_dir, device):
    global _kokoro
    if device != "cpu":
        raise RuntimeError("this adapter runs Kokoro on the CPU only")
    from kokoro_onnx import Kokoro

    _kokoro = Kokoro(
        os.path.join(model_dir, "kokoro-v1.0.onnx"),
        os.path.join(model_dir, "voices-v1.0.bin"),
    )
    return {"dtype": "float32"}


def _phonemes(text, lang):
    g = _g2p.get(lang)
    if g is None:
        from misaki.espeak import EspeakG2P

        g = EspeakG2P(language=lang)
        _g2p[lang] = g
    phonemes, _ = g(text)
    return phonemes


def create_voice(ref_audio, ref_text, language, output):
    raise RuntimeError("Kokoro does not clone voices: use one of its preset voices.")


def generate(text, language, profile, preset, speed, **_params):
    if not preset:
        raise RuntimeError("Kokoro speaks only with its preset voices.")
    lang = ESPEAK.get(preset[:1])
    if lang is None:
        raise RuntimeError(f"unknown Kokoro voice {preset!r}")
    speed = float(speed or 1.0)
    speed = min(max(speed, 0.5), 2.0)
    samples, sr = _kokoro.create(_phonemes(text, lang), voice=preset, speed=speed, is_phonemes=True)
    return samples, sr


def unload():
    global _kokoro
    _kokoro = None
    _g2p.clear()

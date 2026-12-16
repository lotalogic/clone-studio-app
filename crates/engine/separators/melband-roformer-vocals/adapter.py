"""Mel-Band RoFormer (vocals) by Kimberley Jensen, run by lucidrains'
BS-RoFormer 0.3.10 (MIT) in float32 on the CPU: music and effects out, the
voices kept (stereo in, stereo out, same rate and length).

Driven by host.py's `separate` op. The input and output are raw float32
little-endian files, interleaved stereo at 44.1 kHz (the Rust engine
resamples and keeps float samples throughout: the AAC decode of the trial's
excerpt exceeded 0 dBFS, which a 16-bit file would have clipped).

Chunking follows Kim's demix_track (the trial's `sep_melband.py`): chunks of
8 s (352,800 samples), two overlaps (a 4 s step), linear fades over a tenth
of a chunk, reflect padding at both ends.

The CPU only, by measurement (voice isolation trial, 2026-11-25, 120 s of
audio on the M2 Pro): CPU 116 s at a 3.7 GB peak footprint; MPS needed two
workarounds (the STFT on the CPU, complex scatter emulated) for 75 s at
8.9 GB, too much next to anything else on a 16 GB machine.
"""

import os
import sys

# Development only (CLONE_STUDIO_SEPARATOR_PYTHON): an interpreter outside
# the managed environment finds the extra packages here. Never set by a
# build users get.
for _p in filter(None, os.environ.get("CS_EXTRA_SYS_PATH", "").split(os.pathsep)):
    sys.path.insert(0, _p)

CHECKPOINT = "MelBandRoformer.ckpt"
SAMPLE_RATE = 44100
CHUNK = 352800
OVERLAPS = 2

# The model's configuration (Kim's config_vocals_mel_band_roformer.yaml):
# numbers only, so the unlicensed configuration file is not shipped.
CONFIG = dict(
    dim=384,
    depth=6,
    stereo=True,
    num_stems=1,
    time_transformer_depth=1,
    freq_transformer_depth=1,
    num_bands=60,
    dim_head=64,
    heads=8,
    attn_dropout=0,
    ff_dropout=0,
    flash_attn=True,
    dim_freqs_in=1025,
    sample_rate=SAMPLE_RATE,
    stft_n_fft=2048,
    stft_hop_length=441,
    stft_win_length=2048,
    stft_normalized=False,
    mask_estimator_depth=2,
    multi_stft_resolution_loss_weight=1.0,
    multi_stft_resolutions_window_sizes=(4096, 2048, 1024, 512, 256),
    multi_stft_hop_size=147,
    multi_stft_normalized=False,
)

_model = None
_device = None


def load(model_dir, device):
    global _model, _device
    if device != "cpu":
        raise RuntimeError("this adapter runs the separator on the CPU only")
    import torch
    from bs_roformer import MelBandRoformer

    model = MelBandRoformer(**CONFIG)
    # weights_only: the checkpoint is a plain state dict; no pickled code runs.
    sd = torch.load(os.path.join(model_dir, CHECKPOINT), map_location="cpu", weights_only=True)
    model.load_state_dict(sd, strict=True)
    model.eval()
    _model, _device = model, device
    return {"dtype": "float32", "torch": torch.__version__}


def unload():
    global _model
    _model = None


def separate(input_path, output_path, channels, sample_rate, progress):
    """Reads `input_path` (raw f32, interleaved), writes the vocals stem to
    `output_path` in the same layout. `progress(fraction)` after each chunk."""
    import numpy as np
    import torch
    from torch import nn

    if _model is None:
        raise RuntimeError("the separator is not loaded")
    if int(sample_rate) != SAMPLE_RATE:
        raise RuntimeError(f"the separator takes {SAMPLE_RATE} Hz, got {sample_rate}")
    if int(channels) != 2:
        raise RuntimeError("the separator takes stereo audio")
    raw = np.fromfile(input_path, dtype="<f4")
    if raw.size == 0 or raw.size % 2:
        raise RuntimeError("the input audio is empty or not stereo")
    mix = torch.from_numpy(raw.reshape(-1, 2).T.copy())
    total_in = mix.shape[1]
    step = CHUNK // OVERLAPS
    fade = CHUNK // 10
    border = CHUNK - step
    padded = total_in > 2 * border
    if padded:
        mix = nn.functional.pad(mix, (border, border), mode="reflect")
    win = torch.ones(CHUNK)
    win[-fade:] *= torch.linspace(1, 0, fade)
    win[:fade] *= torch.linspace(0, 1, fade)
    total = mix.shape[1]
    n_chunks = max(1, (total + step - 1) // step)
    with torch.no_grad():
        res = torch.zeros(mix.shape)
        cnt = torch.zeros(mix.shape)
        i, k = 0, 0
        while i < total:
            part = mix[:, i : i + CHUNK]
            n = part.shape[-1]
            if n < CHUNK:
                mode = "reflect" if n > CHUNK // 2 + 1 else "constant"
                part = nn.functional.pad(part, (0, CHUNK - n), mode=mode)
            y = _model(part.unsqueeze(0))[0]
            if y.dim() == 3:
                y = y[0]
            w = win.clone()
            if i == 0:
                w[:fade] = 1
            elif i + CHUNK >= total:
                w[-fade:] = 1
            res[:, i : i + n] += y[:, :n] * w[:n]
            cnt[:, i : i + n] += w[:n]
            i += step
            k += 1
            progress(min(1.0, k / n_chunks))
        est = (res / cnt).numpy()
    est = np.nan_to_num(est)
    if padded:
        est = est[:, border:-border]
    if est.shape[1] != total_in:
        raise RuntimeError("the separated audio does not have the input's length")
    out = np.ascontiguousarray(est.T.astype("<f4"))
    tmp = output_path + ".tmp"
    out.tofile(tmp)
    os.replace(tmp, output_path)
    return {"frames": int(total_in), "chunks": int(k)}

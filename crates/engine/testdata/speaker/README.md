The CAM++ reference vector of the speaker trial (`~/Dev/speaker-trial`,
`scripts/make_reference.py`, 2026-11-24), used by
`speaker::models::campplus` tests.

- `ref_3s.wav`: 3.00 s, 16 kHz mono PCM16, cut from Multilingual
  LibriSpeech French, test speaker 1406 (`1028_1406_1028_000000`, from 1 s
  to 4 s). MLS is CC-BY-4.0 (Pratap et al., 2020, facebook/multilingual_librispeech).
  SHA-256 77dc4ef84a5df0325433669b7f44bf4940f51cf3cff1e618acbea3d806ceecbb.
- `campplus.json`: the fbank rows 0 to 2 and the last row (298 frames)
  from kaldi-native-fbank with 3D-Speaker's settings, and the embedding of
  `3dspeaker_speech_campplus_sv_en_voxceleb_16k.onnx` (SHA-256 98daf9bc…)
  computed with onnxruntime on the original file.

The fbank test always runs. The embedding test needs the model: set
`CLONE_STUDIO_SPEAKER_MODEL_DIR` to a folder holding the ONNX file.

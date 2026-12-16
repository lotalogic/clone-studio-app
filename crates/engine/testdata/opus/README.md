# Opus packets

`packets-440hz.bin` is not a file format: bare Opus packets (each a
16-bit little-endian length, then the packet) that the web engine's
WebCodecs `AudioEncoder` made in a WKWebView from 1.5 s of 440 Hz at half
scale, 48 kHz mono, 32 kb/s (`src-tauri/examples/audio_encode_probe.rs
--write-fixture`), for the Ogg muxer's test (`src/media/ogg_opus.rs`). Like the rest of the repository it is under Apache-2.0.

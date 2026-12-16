# Audio fixtures

Tiny files for the decoder tests (`src/media/file/tests.rs`). All of them are
the same synthetic signal, generated on the developer's machine on
2026-11-21 (no recording of anyone, no third-party material): 440 Hz for
2 s, 0.5 s of silence, 880 Hz for 1.5 s, mono 16 kHz, made with ffmpeg's
`sine` and `anullsrc` sources. Like the rest of the repository they are
under Apache-2.0.

| File | Encoded with |
| --- | --- |
| `tone.mp3` | ffmpeg + LAME, 24 kb/s |
| `tone.m4a` | macOS `afconvert`, AAC 24 kb/s in M4A |
| `tone-aac.caf` | macOS `afconvert`, AAC in CAF |
| `voice-aac.3gp` | macOS `afconvert`, AAC in 3GP (resampled to 12 kHz) |
| `tone.flac` | ffmpeg FLAC, resampled to 8 kHz |
| `tone-vorbis.ogg` | `oggenc -q -1` |
| `tone.opus` | ffmpeg + libopus 12 kb/s, Ogg |
| `voice-note.ogg` | ffmpeg + libopus 16 kb/s, stereo, Ogg (like a WhatsApp or Telegram voice note) |
| `tone-mp3.mkv` | ffmpeg, MP3 in Matroska |
| `video.mp4`, `video.mov` | ffmpeg, 16x16 black H.264 video + AAC |
| `video.webm` | ffmpeg, 16x16 black VP8 video + Opus |

WAV, AIFF, CAF (PCM), AMR and the large-file cases are built by the tests
themselves.

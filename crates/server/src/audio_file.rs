/****************************************************************************
**
** Copyright (C) 2026 Vince Ricosti
** Contact: https://https://lotalogic.com/#contact
**
** This file is part of Clone Studio.
**
** $CS_BEGIN_LICENSE:AGPL$
** Commercial License Usage
** Licensees holding a valid commercial Clone Studio license may use this
** file in accordance with the commercial license agreement provided with
** the Software or, alternatively, in accordance with the terms contained
** in a written agreement between you and the copyright holder. For
** licensing terms and conditions see the file COMMERCIAL.md.
**
** GNU Affero General Public License Usage
** Alternatively, this file may be used under the terms of the GNU Affero
** General Public License version 3 as published by the Free Software
** Foundation and appearing in the file LICENSE included in the packaging
** of this file. Please review the following information to ensure the
** GNU Affero General Public License version 3 requirements will be met:
** https://www.gnu.org/licenses/agpl-3.0.html.
**
** SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial
** $CS_END_LICENSE$
**
****************************************************************************/

//! Audio files named by an agent: the only filesystem access the local API
//! exposes. A path must be absolute, name an existing regular file of a
//! known audio type and a bounded size, and decode as audio of a bounded
//! duration; nothing else is read, and nothing is ever written there.
//!
//! Every function here does blocking file I/O or DSP.

use cs_engine::WHISPER_SAMPLE_RATE;
use cs_engine::zonos::audio::{Mono, read_wav, resample};
use std::path::{Component, Path, PathBuf};

use crate::studio::{ApiError, ApiResult};

/// Larger files are refused before anything is decoded. A 10 min WAV at
/// 48 kHz stereo 16-bit is 110 MB.
pub const MAX_FILE_BYTES: u64 = 200 * 1024 * 1024;

/// The extensions cs-engine decodes (the same decoder as the app's "From an
/// audio file" mode): WAV through hound, everything else through symphonia.
pub const AUDIO_EXTENSIONS: &[&str] = cs_engine::media::SUPPORTED_EXTENSIONS;

/// The file types, as tool descriptions name them.
pub const AUDIO_TYPES: &str = cs_engine::media::SUPPORTED_FORMATS;

/// Checks an agent's path and resolves it (symlinks included). Errors name
/// the rule that failed, never the file's content.
pub fn checked_audio_path(raw: &str) -> ApiResult<PathBuf> {
    if raw.is_empty() || raw.contains('\0') {
        return Err(ApiError::invalid("The path is empty or malformed."));
    }
    let path = Path::new(raw);
    if !path.is_absolute() {
        return Err(ApiError::invalid(format!(
            "The path must be absolute (it is resolved on the machine running Clone Studio): {raw}"
        )));
    }
    if path.components().any(|c| c == Component::ParentDir) {
        return Err(ApiError::invalid(
            "The path must not contain '..'. Give the file's full path.",
        ));
    }
    if let Some(why) = windows_refusal(path) {
        return Err(ApiError::invalid(why));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !AUDIO_EXTENSIONS.contains(&ext.as_str()) {
        return Err(ApiError::invalid(format!(
            "Unsupported file type. Clone Studio reads {AUDIO_TYPES}."
        )));
    }
    let resolved = std::fs::canonicalize(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => ApiError::not_found(format!("No such file: {raw}")),
        _ => ApiError::failed(format!("Cannot open {raw}: {e}")),
    })?;
    let meta = std::fs::metadata(&resolved)
        .map_err(|e| ApiError::failed(format!("Cannot open {raw}: {e}")))?;
    if !meta.is_file() {
        return Err(ApiError::invalid(format!("Not a regular file: {raw}")));
    }
    // A link may lead where the path itself could not go.
    if let Some(why) = windows_refusal(&resolved) {
        return Err(ApiError::invalid(why));
    }
    if meta.len() == 0 {
        return Err(ApiError::invalid(format!("The file is empty: {raw}")));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(ApiError::invalid(format!(
            "The file is too large ({} MB, at most {} MB).",
            meta.len() / (1024 * 1024),
            MAX_FILE_BYTES / (1024 * 1024)
        )));
    }
    Ok(crate::workflows::browser::plain_path(resolved))
}

/// What a Windows path must not be, whoever names it: a network share
/// (`\\server\share\…`, also as `\\?\UNC\…`), since opening one makes
/// Windows sign in to that server with the user's credentials, and a text
/// from the web could name an attacker's; and a device or object path
/// (`\\.\pipe\…`, `\\?\GLOBALROOT\…`), which is no file. Drive paths, plain
/// or verbatim (`\\?\C:\…`), pass. Nothing to refuse elsewhere.
fn windows_refusal(path: &Path) -> Option<&'static str> {
    #[cfg(windows)]
    {
        use std::path::Prefix;
        if let Some(Component::Prefix(p)) = path.components().next() {
            return match p.kind() {
                Prefix::Disk(_) | Prefix::VerbatimDisk(_) => None,
                Prefix::UNC(..) | Prefix::VerbatimUNC(..) => Some(
                    "Files on a network share are not read: copy the file to a local drive first.",
                ),
                Prefix::DeviceNS(_) | Prefix::Verbatim(_) => {
                    Some("The path must name a file on a local drive (C:\\…).")
                }
            };
        }
    }
    let _ = path;
    None
}

fn is_wav(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav") || e.eq_ignore_ascii_case("wave"))
}

fn too_long(secs: f64, max_secs: f64) -> ApiError {
    ApiError::invalid(format!(
        "The audio is too long ({secs:.0} s, at most {max_secs:.0} s). Cut it first."
    ))
}

/// Decodes a file accepted by [`checked_audio_path`] to mono at its own
/// rate. Refuses audio longer than `max_secs` (a WAV from its header, before
/// reading the samples) and files without any audio.
pub fn decode_mono(path: &Path, max_secs: f64) -> ApiResult<Mono> {
    let unreadable =
        |e: &dyn std::fmt::Display| ApiError::invalid(format!("Not a readable audio file: {e}"));
    let mono = if is_wav(path) {
        let reader = hound::WavReader::open(path).map_err(|e| unreadable(&e))?;
        let spec = reader.spec();
        if spec.sample_rate == 0 || spec.channels == 0 {
            return Err(unreadable(&"no channels or a zero sample rate"));
        }
        let secs = f64::from(reader.duration()) / f64::from(spec.sample_rate);
        if secs > max_secs {
            return Err(too_long(secs, max_secs));
        }
        drop(reader);
        read_wav(path).map_err(|e| unreadable(&e))?
    } else {
        // The headers first: a file too long, or in a codec that cannot be
        // decoded, is refused before any decoding, with a message naming it.
        let probe = cs_engine::media::probe_audio_file(path).map_err(|e| match e {
            cs_engine::EngineError::UnsupportedAudioFile { .. } => ApiError::invalid(e.to_string()),
            e => unreadable(&e),
        })?;
        if probe.duration_secs > max_secs + 0.5 {
            return Err(too_long(probe.duration_secs, max_secs));
        }
        // Decoding stops a little past the limit, so memory stays bounded
        // whatever the headers said.
        let d = cs_engine::media::decode_range(path, 0.0, max_secs + 0.5)
            .map_err(|e| unreadable(&e))?;
        let secs = d.duration_secs();
        if secs > max_secs {
            return Err(too_long(secs, max_secs));
        }
        Mono {
            samples: d.samples,
            rate: d.sample_rate,
        }
    };
    if mono.samples.is_empty() {
        return Err(ApiError::invalid("The file contains no audio."));
    }
    Ok(mono)
}

/// What the speech-to-text models take: 16 kHz mono.
pub fn to_whisper_rate(mono: &Mono) -> ApiResult<Vec<f32>> {
    resample(mono, WHISPER_SAMPLE_RATE)
        .map(|m| m.samples)
        .map_err(|e| ApiError::failed(e.to_string()))
}

/// Writes mono samples as a 16-bit WAV (what cs-audio reads back).
pub fn write_wav(path: &Path, mono: &Mono) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: mono.rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).map_err(std::io::Error::other)?;
    for &s in &mono.samples {
        let s = if s.is_finite() {
            s.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        w.write_sample((s * 32767.0).round() as i16)
            .map_err(std::io::Error::other)?;
    }
    w.finalize().map_err(std::io::Error::other)
}

#[cfg(test)]
pub(crate) fn test_wav(path: &Path, secs: f32, rate: u32) {
    let n = (secs * rate as f32) as usize;
    let samples = (0..n)
        .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.3)
        .collect();
    write_wav(path, &Mono { samples, rate }).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_checked() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("a.wav");
        test_wav(&wav, 1.0, 16_000);
        let code = |raw: &str| checked_audio_path(raw).unwrap_err().code;
        use crate::studio::ErrorCode::*;
        assert_eq!(code(""), InvalidArgument);
        assert_eq!(code("a.wav"), InvalidArgument, "relative");
        assert_eq!(code("~/a.wav"), InvalidArgument, "no shell expansion");
        let dotdot = format!("{}/x/../a.wav", dir.path().display());
        assert_eq!(code(&dotdot), InvalidArgument);
        let txt = dir.path().join("notes.txt");
        std::fs::write(&txt, b"hello").unwrap();
        assert_eq!(code(txt.to_str().unwrap()), InvalidArgument, "not audio");
        let missing = dir.path().join("missing.wav");
        assert_eq!(code(missing.to_str().unwrap()), NotFound);
        let folder = dir.path().join("folder.wav");
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(code(folder.to_str().unwrap()), InvalidArgument);
        let empty = dir.path().join("empty.wav");
        std::fs::write(&empty, b"").unwrap();
        assert_eq!(code(empty.to_str().unwrap()), InvalidArgument);
        let ok = checked_audio_path(wav.to_str().unwrap()).unwrap();
        assert!(ok.is_absolute());
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_are_checked() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("A.wav");
        test_wav(&wav, 1.0, 16_000);
        let code = |raw: &str| checked_audio_path(raw).unwrap_err().code;
        use crate::studio::ErrorCode::*;
        let plain = wav.to_str().unwrap().to_string();
        // Drive paths: plain, verbatim, forward slashes, another case.
        let ok = checked_audio_path(&plain).unwrap();
        assert!(!ok.to_string_lossy().starts_with(r"\\?\"), "{ok:?}");
        assert_eq!(checked_audio_path(&format!(r"\\?\{plain}")).unwrap(), ok);
        assert_eq!(checked_audio_path(&plain.replace('\\', "/")).unwrap(), ok);
        assert!(checked_audio_path(&plain.to_uppercase()).is_ok());
        // Relative to the current drive, or to a drive's current folder.
        assert_eq!(code(r"\Users\a.wav"), InvalidArgument);
        assert_eq!(code(r"C:a.wav"), InvalidArgument);
        // Shares and devices, refused before anything is opened.
        for raw in [
            r"\\nas\music\a.wav",
            r"\\?\UNC\nas\music\a.wav",
            r"//nas/music/a.wav",
            r"\\.\pipe\a.wav",
            r"\\?\GLOBALROOT\Device\a.wav",
        ] {
            let e = checked_audio_path(raw).unwrap_err();
            assert_eq!(e.code, InvalidArgument, "{raw}");
        }
        let dotdot = format!(r"\\?\{}\x\..\A.wav", dir.path().display());
        assert_eq!(code(&dotdot), InvalidArgument);
    }

    #[test]
    fn a_renamed_text_file_is_not_audio() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["fake.wav", "fake.m4a", "fake.mp3", "fake.ogg"] {
            let p = dir.path().join(name);
            std::fs::write(&p, b"this is not audio at all, just some text").unwrap();
            let p = checked_audio_path(p.to_str().unwrap()).unwrap();
            let e = decode_mono(&p, 60.0).unwrap_err();
            assert_eq!(e.code, crate::studio::ErrorCode::InvalidArgument, "{e}");
        }
    }

    #[test]
    fn compressed_formats_go_through_the_engine_decoder() {
        let fixtures = std::fs::canonicalize(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine/testdata/audio"),
        )
        .unwrap();
        for name in [
            "tone.mp3",
            "tone.flac",
            "voice-note.ogg",
            "video.webm",
            "tone.m4a",
        ] {
            let p = checked_audio_path(fixtures.join(name).to_str().unwrap())
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            let m = decode_mono(&p, 60.0).unwrap_or_else(|e| panic!("{name}: {e}"));
            let secs = m.samples.len() as f64 / f64::from(m.rate);
            assert!((secs - 4.0).abs() < 0.1, "{name}: {secs}");
            // Too long for the limit: refused from the headers.
            let e = decode_mono(&p, 2.0).unwrap_err();
            assert!(e.message.contains("too long"), "{name}: {e}");
        }
        // An AMR voice note is named as such.
        let dir = tempfile::tempdir().unwrap();
        let amr = dir.path().join("memo.3gp");
        let mut bytes = b"#!AMR\n".to_vec();
        bytes.extend(std::iter::repeat_n(0x7cu8, 100));
        std::fs::write(&amr, bytes).unwrap();
        let p = checked_audio_path(amr.to_str().unwrap()).unwrap();
        let e = decode_mono(&p, 60.0).unwrap_err();
        assert_eq!(e.code, crate::studio::ErrorCode::InvalidArgument);
        assert!(e.message.contains("AMR"), "{e}");
        assert!(AUDIO_TYPES.contains("Opus") && AUDIO_TYPES.contains("MP3"));
        assert!(AUDIO_EXTENSIONS.contains(&"ogg") && AUDIO_EXTENSIONS.contains(&"webm"));
    }

    #[test]
    fn duration_is_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("long.wav");
        test_wav(&wav, 3.0, 8_000);
        let e = decode_mono(&wav, 2.0).unwrap_err();
        assert!(e.message.contains("too long"), "{e}");
        let m = decode_mono(&wav, 5.0).unwrap();
        assert_eq!(m.rate, 8_000);
        assert_eq!(m.samples.len(), 24_000);
        let s = to_whisper_rate(&m).unwrap();
        assert_eq!(s.len(), 48_000);
    }
}

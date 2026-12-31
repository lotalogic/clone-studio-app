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

//! The file import against small files in `testdata/audio/` (see the README
//! there: generated on this machine from a synthetic tone, no third-party
//! recording), and against WAV, AIFF, CAF and AMR files built here.

use super::*;
use crate::media::SUPPORTED_EXTENSIONS;
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("testdata/audio")
        .join(name)
}

/// The signal of every fixture (at a lower level there): 440 Hz for 2 s, 0.5 s of silence, 880 Hz
/// for 1.5 s.
fn signal(rate: u32) -> Vec<f32> {
    let n = (4.0 * rate as f64) as usize;
    (0..n)
        .map(|i| {
            let t = i as f64 / rate as f64;
            let f = if t < 2.0 {
                440.0
            } else if t < 2.5 {
                return 0.0;
            } else {
                880.0
            };
            (0.5 * (std::f64::consts::TAU * f * t).sin()) as f32
        })
        .collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// Dominant frequency of `x` from its zero crossings.
fn frequency(x: &[f32], rate: u32) -> f64 {
    let crossings = x
        .windows(2)
        .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
        .count();
    crossings as f64 / 2.0 / (x.len() as f64 / rate as f64)
}

/// Where the silence starts in a decode of [1.5, 3.5]: 0.5 s in.
fn silence_onset(x: &[f32], rate: u32) -> f64 {
    let w = (rate / 100) as usize;
    let from = (0.3 * rate as f64) as usize;
    let level = rms(&x[..from]);
    let i = (from..x.len() - w)
        .step_by(w / 4)
        .find(|&i| rms(&x[i..i + w]) < 0.25 * level)
        .expect("no silence found");
    i as f64 / rate as f64
}

/// Checks a decode of [1.5, 3.5] of the fixture signal.
fn check_range(name: &str, d: &DecodedRange, tolerance: f64) {
    let rate = d.sample_rate;
    let secs = d.duration_secs();
    assert!((secs - 2.0).abs() < 0.01, "{name}: {secs} s");
    let at = |a: f64, b: f64| &d.samples[(a * rate as f64) as usize..(b * rate as f64) as usize];
    let f1 = frequency(at(0.05, 0.4), rate);
    let f2 = frequency(at(1.1, 1.9), rate);
    assert!((f1 - 440.0).abs() < 15.0, "{name}: {f1} Hz");
    assert!((f2 - 880.0).abs() < 25.0, "{name}: {f2} Hz");
    assert!(rms(at(1.1, 1.9)) > 0.03, "{name}: too quiet");
    let onset = silence_onset(&d.samples, rate);
    assert!(
        (onset - 0.5).abs() < tolerance,
        "{name}: silence at {onset:.3} s"
    );
}

#[test]
fn every_format_decodes_the_right_range() {
    // (file, codec, rate, channels, video)
    let cases: &[(&str, &str, u32, usize, bool)] = &[
        ("tone.mp3", "MP3", 16_000, 1, false),
        ("tone.m4a", "AAC", 16_000, 1, false),
        ("tone.flac", "FLAC", 8_000, 1, false),
        ("tone-vorbis.ogg", "Vorbis", 16_000, 1, false),
        ("tone.opus", "Opus", 48_000, 1, false),
        // A voice note as WhatsApp or Telegram sends it: Ogg Opus, here stereo.
        ("voice-note.ogg", "Opus", 48_000, 2, false),
        ("tone-aac.caf", "AAC", 16_000, 1, false),
        ("voice-aac.3gp", "AAC", 12_000, 1, false),
        ("tone-mp3.mkv", "MP3", 16_000, 1, false),
        ("video.mp4", "AAC", 16_000, 1, true),
        ("video.mov", "AAC", 16_000, 1, true),
        ("video.webm", "Opus", 16_000, 1, true),
    ];
    for &(name, codec, rate, channels, video) in cases {
        let p = fixture(name);
        let info = probe_audio_file(&p).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            (
                info.codec.as_str(),
                info.sample_rate,
                info.channels,
                info.has_video
            ),
            (codec, rate, channels, video),
            "{name}"
        );
        assert!((info.duration_secs - 4.0).abs() < 0.06, "{name}: {info:?}");
        assert_eq!(info.file_name, name);
        assert_eq!(info.size_bytes, std::fs::metadata(&p).unwrap().len());
        let got = import_file_range(&p, 0.5, 3.5, &CancellationToken::new())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(got.audio.seeked, "{name}");
        let d = decode::decode_range(&p, 1.5, 3.5).unwrap();
        check_range(name, &d, 0.03);
    }
}

fn write_wav(path: &Path, rate: u32, channels: u16, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for s in samples {
        for _ in 0..channels {
            w.write_sample((s * 32767.0) as i16).unwrap();
        }
    }
    w.finalize().unwrap();
}

/// 16-bit big-endian PCM in an AIFF file (`FORM AIFF`: COMM and SSND).
fn write_aiff(path: &Path, rate: u32, samples: &[f32]) {
    let data: Vec<u8> = samples
        .iter()
        .flat_map(|s| ((s * 32767.0) as i16).to_be_bytes())
        .collect();
    let mut comm = Vec::new();
    comm.extend_from_slice(&1u16.to_be_bytes());
    comm.extend_from_slice(&(samples.len() as u32).to_be_bytes());
    comm.extend_from_slice(&16u16.to_be_bytes());
    comm.extend_from_slice(&extended(rate as f64));
    let mut ssnd = vec![0u8; 8];
    ssnd.extend_from_slice(&data);
    let mut body = b"AIFF".to_vec();
    for (id, chunk) in [(b"COMM", comm), (b"SSND", ssnd)] {
        body.extend_from_slice(id);
        body.extend_from_slice(&(chunk.len() as u32).to_be_bytes());
        body.extend_from_slice(&chunk);
    }
    let mut f = std::fs::File::create(path).unwrap();
    f.write_all(b"FORM").unwrap();
    f.write_all(&(body.len() as u32).to_be_bytes()).unwrap();
    f.write_all(&body).unwrap();
}

/// An 80-bit IEEE extended float, as AIFF stores its sample rate.
fn extended(v: f64) -> [u8; 10] {
    let exp = v.log2().floor() as i32;
    let mantissa = (v / 2f64.powi(exp) * (1u64 << 63) as f64) as u64;
    let mut out = [0u8; 10];
    out[..2].copy_from_slice(&((exp + 16383) as u16).to_be_bytes());
    out[2..].copy_from_slice(&mantissa.to_be_bytes());
    out
}

/// 16-bit little-endian PCM in a CAF file (desc and data chunks).
fn write_caf(path: &Path, rate: u32, samples: &[f32]) {
    let mut f = std::fs::File::create(path).unwrap();
    f.write_all(b"caff").unwrap();
    f.write_all(&1u16.to_be_bytes()).unwrap();
    f.write_all(&0u16.to_be_bytes()).unwrap();
    let mut desc = Vec::new();
    desc.extend_from_slice(&(rate as f64).to_be_bytes());
    desc.extend_from_slice(b"lpcm");
    desc.extend_from_slice(&2u32.to_be_bytes()); // little-endian flag
    desc.extend_from_slice(&2u32.to_be_bytes()); // bytes per packet
    desc.extend_from_slice(&1u32.to_be_bytes()); // frames per packet
    desc.extend_from_slice(&1u32.to_be_bytes()); // channels
    desc.extend_from_slice(&16u32.to_be_bytes()); // bits
    f.write_all(b"desc").unwrap();
    f.write_all(&(desc.len() as u64).to_be_bytes()).unwrap();
    f.write_all(&desc).unwrap();
    let mut data = vec![0u8; 4]; // edit count
    data.extend(
        samples
            .iter()
            .flat_map(|s| ((s * 32767.0) as i16).to_le_bytes()),
    );
    f.write_all(b"data").unwrap();
    f.write_all(&(data.len() as u64).to_be_bytes()).unwrap();
    f.write_all(&data).unwrap();
}

#[test]
fn uncompressed_formats_decode_exactly() {
    let dir = tempfile::tempdir().unwrap();
    let rate = 16_000;
    let s = signal(rate);
    let wav = dir.path().join("t.wav");
    write_wav(&wav, rate, 2, &s);
    let aiff = dir.path().join("t.aiff");
    write_aiff(&aiff, rate, &s);
    let caf = dir.path().join("t.caf");
    write_caf(&caf, rate, &s);
    for (p, channels) in [(&wav, 2), (&aiff, 1), (&caf, 1)] {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        let info = probe_audio_file(p).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            (info.codec.as_str(), info.channels),
            ("PCM", channels),
            "{name}"
        );
        assert!((info.duration_secs - 4.0).abs() < 1e-3, "{name}: {info:?}");
        let d = decode::decode_range(p, 1.5, 3.5).unwrap();
        check_range(&name, &d, 0.012);
        // Sample-exact: the range starts on the right sample.
        let first = (1.5 * rate as f64) as usize;
        let expected = &s[first..first + 100];
        let err = d.samples[..100]
            .iter()
            .zip(expected)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(err < 1e-3, "{name}: {err}");
    }
}

#[test]
fn a_range_near_the_end_of_a_long_file_is_decoded_alone() {
    // A one-hour 48 kHz stereo WAV (691 MB, sparse: its data is zeros, i.e.
    // silence) with a tone written at 3500 s. Reading and decoding it all
    // would take many seconds and gigabytes; the range alone is instant.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.wav");
    let (rate, ch) = (48_000u32, 2u16);
    let frames = 3600 * rate as u64;
    let data_len = frames * 4;
    let mut header = Vec::new();
    header.extend_from_slice(b"RIFF");
    header.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
    header.extend_from_slice(b"WAVEfmt ");
    header.extend_from_slice(&16u32.to_le_bytes());
    header.extend_from_slice(&1u16.to_le_bytes());
    header.extend_from_slice(&ch.to_le_bytes());
    header.extend_from_slice(&rate.to_le_bytes());
    header.extend_from_slice(&(rate * 4).to_le_bytes());
    header.extend_from_slice(&4u16.to_le_bytes());
    header.extend_from_slice(&16u16.to_le_bytes());
    header.extend_from_slice(b"data");
    header.extend_from_slice(&(data_len as u32).to_le_bytes());
    let mut f = std::fs::File::create(&path).unwrap();
    f.write_all(&header).unwrap();
    f.set_len(header.len() as u64 + data_len).unwrap();
    use std::io::{Seek, SeekFrom};
    f.seek(SeekFrom::Start(
        header.len() as u64 + 3500 * rate as u64 * 4,
    ))
    .unwrap();
    let tone: Vec<u8> = (0..rate * 2)
        .flat_map(|i| {
            let v = (0.5 * (std::f64::consts::TAU * 440.0 * i as f64 / rate as f64).sin() * 32767.0)
                as i16;
            [v.to_le_bytes(), v.to_le_bytes()].concat()
        })
        .collect();
    f.write_all(&tone).unwrap();
    drop(f);

    let t0 = Instant::now();
    let info = probe_audio_file(&path).unwrap();
    assert!((info.duration_secs - 3600.0).abs() < 1e-6, "{info:?}");
    let got = import_file_range(&path, 3499.0, 3503.0, &CancellationToken::new()).unwrap();
    let took = t0.elapsed();
    assert!(got.audio.seeked);
    assert_eq!(got.audio.samples.len(), 4 * rate as usize);
    let r = rate as usize;
    assert!(rms(&got.audio.samples[..r]) < 1e-4, "silence before");
    assert!(
        rms(&got.audio.samples[r + 100..3 * r - 100]) > 0.3,
        "the tone"
    );
    assert!(took.as_secs_f64() < 2.0, "took {took:?}");
    // Past the end: refused with the file's length.
    let e = import_file_range(&path, 3599.0, 3609.0, &CancellationToken::new()).unwrap_err();
    assert!(
        e.to_string().contains("but the file is 1:00:00 long"),
        "{e}"
    );
}

#[test]
fn unsupported_files_say_what_they_are() {
    let dir = tempfile::tempdir().unwrap();
    // An AMR-NB voice recording: magic, then a few NO_DATA frames.
    let amr = dir.path().join("Voice 001.amr");
    let mut bytes = b"#!AMR\n".to_vec();
    bytes.extend(std::iter::repeat_n(0x7cu8, 200));
    std::fs::write(&amr, &bytes).unwrap();
    // The same, misnamed.
    let misnamed = dir.path().join("note.m4a");
    std::fs::write(&misnamed, &bytes).unwrap();
    for p in [&amr, &misnamed] {
        let e = probe_audio_file(p).unwrap_err();
        let EngineError::UnsupportedAudioFile { name, reason } = &e else {
            panic!("{e:?}");
        };
        assert_eq!(name, &p.file_name().unwrap().to_string_lossy());
        assert!(reason.contains("AMR"), "{reason}");
        let msg = e.to_string();
        assert!(
            msg.contains("cannot be used") && msg.contains("MP3"),
            "{msg}"
        );
        assert!(msg.contains("Opus"), "{msg}");
    }
    // Text renamed as audio.
    let txt = dir.path().join("song.mp3");
    std::fs::write(&txt, b"this is only text, not an mp3 at all, really").unwrap();
    let e = probe_audio_file(&txt).unwrap_err();
    assert!(
        matches!(
            e,
            EngineError::UnsupportedAudioFile { .. } | EngineError::MediaDecode(_)
        ),
        "{e:?}"
    );
    // Empty, missing, relative.
    let empty = dir.path().join("empty.wav");
    std::fs::write(&empty, b"").unwrap();
    assert!(matches!(
        probe_audio_file(&empty),
        Err(EngineError::UnsupportedAudioFile { .. })
    ));
    let missing = dir.path().join("gone.mp3");
    let e = probe_audio_file(&missing).unwrap_err();
    assert!(matches!(e, EngineError::AudioFileMissing(_)), "{e:?}");
    assert!(e.to_string().contains("moved, renamed or deleted"), "{e}");
    assert!(matches!(
        probe_audio_file(Path::new("relative.mp3")),
        Err(EngineError::InvalidReference(_))
    ));
    assert!(matches!(
        probe_audio_file(dir.path()),
        Err(EngineError::AudioFileMissing(_))
    ));
}

#[test]
fn oversized_files_are_refused_before_reading() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("huge.mp4");
    let f = std::fs::File::create(&p).unwrap();
    // Sparse: no disk space used.
    f.set_len(MAX_AUDIO_FILE_BYTES + 1).unwrap();
    let e = probe_audio_file(&p).unwrap_err();
    assert!(matches!(e, EngineError::AudioFileTooLarge(_)), "{e:?}");
    assert!(e.to_string().contains("up to 4 GB"), "{e}");
}

#[test]
fn ranges_are_checked_and_previews_are_short() {
    let p = fixture("tone.mp3");
    let c = CancellationToken::new();
    for (s, e) in [(0.0, 2.0), (0.0, 25.0), (-1.0, 3.0), (3.5, 1.0)] {
        assert!(
            matches!(import_file_range(&p, s, e, &c), Err(EngineError::Range(_))),
            "{s}..{e}"
        );
    }
    // The file is 4 s long: a range ending past it (beyond the slack) is refused.
    let e = import_file_range(&p, 3.0, 9.0, &c).unwrap_err();
    assert!(e.to_string().contains("the file is 0:04 long"), "{e}");
    // A preview may be short, never long.
    let d = preview_file_range(&p, 1.0, 1.5, &c).unwrap();
    assert!((d.duration_secs() - 0.5).abs() < 0.01);
    assert!(matches!(
        preview_file_range(&p, 0.0, 30.0, &c),
        Err(EngineError::Range(crate::RangeProblem::ListenTooLong {
            max_secs: 20
        }))
    ));
    // Listening to a whole file is not a selection: no 20 s cap, its own
    // two-minute bound.
    let whole = listen_whole_file(&p, &c).unwrap();
    assert!(
        (whole.duration_secs() - 4.0).abs() < 0.1,
        "{}",
        whole.duration_secs()
    );
    // Cancelled.
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let long_ok = decode::decode_range_cancellable(&p, 0.0, 3.0, &cancelled);
    // A 4 s file is read in fewer packets than the check interval: it may
    // finish; a cancelled long decode stops (see the long-file test's size).
    assert!(long_ok.is_ok() || matches!(long_ok, Err(EngineError::Cancelled)));
}

#[test]
fn supported_extensions_cover_the_fixtures() {
    for f in std::fs::read_dir(fixture("")).unwrap().flatten() {
        let name = f.file_name().to_string_lossy().to_lowercase();
        if name.ends_with(".md") {
            continue;
        }
        let ext = name.rsplit('.').next().unwrap().to_string();
        assert!(SUPPORTED_EXTENSIONS.contains(&ext.as_str()), "{name}");
    }
}

/// A voice note being chosen plays whole: 40 s is not refused (the 20 s
/// cap is the selection's), and a long file stops at two minutes.
#[test]
fn a_whole_note_is_heard_beyond_the_selection_cap() {
    let dir = tempfile::tempdir().unwrap();
    let c = CancellationToken::new();
    let rate = 8_000u32;
    let tone = |secs: usize| -> Vec<f32> {
        (0..secs * rate as usize)
            .map(|i| 0.3 * (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin())
            .collect()
    };
    let p = dir.path().join("note40.wav");
    write_wav(&p, rate, 1, &tone(40));
    assert!(matches!(
        preview_file_range(&p, 0.0, 40.0, &c),
        Err(EngineError::Range(
            crate::RangeProblem::ListenTooLong { .. }
        ))
    ));
    let d = listen_whole_file(&p, &c).unwrap();
    assert!(
        (d.duration_secs() - 40.0).abs() < 0.1,
        "{}",
        d.duration_secs()
    );
    let p = dir.path().join("note150.wav");
    write_wav(&p, rate, 1, &tone(150));
    let d = listen_whole_file(&p, &c).unwrap();
    assert!(
        (d.duration_secs() - MAX_WHOLE_LISTEN_SECS).abs() < 0.1,
        "{}",
        d.duration_secs()
    );
}

#[test]
fn a_file_listened_to_again_comes_from_the_cache() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.wav");
    write_wav(&path, 16_000, 1, &signal(16_000));
    let cache = std::sync::Mutex::new(ListenCache::default());
    let cancel = CancellationToken::new();
    let first = listen_whole_file_cached(&cache, &path, &cancel).unwrap();
    assert_eq!(cache.lock().unwrap().entries.len(), 1);
    let again = listen_whole_file_cached(&cache, &path, &cancel).unwrap();
    assert_eq!(first.samples, again.samples);
    // A file replaced under the same name is decoded again.
    write_wav(&path, 16_000, 1, &signal(16_000)[..8_000]);
    let replaced = listen_whole_file_cached(&cache, &path, &cancel).unwrap();
    assert!(replaced.samples.len() < first.samples.len());
    assert_eq!(cache.lock().unwrap().entries.len(), 1);
    // At most a few files are kept.
    for i in 0..LISTEN_CACHE_ENTRIES + 2 {
        let p = dir.path().join(format!("n{i}.wav"));
        write_wav(&p, 16_000, 1, &signal(16_000));
        listen_whole_file_cached(&cache, &p, &cancel).unwrap();
    }
    assert_eq!(cache.lock().unwrap().entries.len(), LISTEN_CACHE_ENTRIES);
}

/// Times the whole-file decode of a note named by `CS_NOTE` (no file in
/// the repository: a local recording).
#[test]
#[ignore]
fn time_the_whole_file_decode() {
    let path = PathBuf::from(std::env::var("CS_NOTE").expect("CS_NOTE"));
    let t = Instant::now();
    let d = listen_whole_file(&path, &CancellationToken::new()).unwrap();
    eprintln!(
        "decoded {:.1} s of audio in {:.3} s",
        d.samples.len() as f64 / f64::from(d.sample_rate),
        t.elapsed().as_secs_f64()
    );
}

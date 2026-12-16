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

//! `Clip::trim_silence` on real (synthesised) speech: macOS `say` sentences in
//! French and English (on Windows, the system's SAPI voices through
//! PowerShell's System.Speech), padded with low-level noise of known
//! length. Writing the speech to a file plays no sound. Run with:
//!
//! ```sh
//! cargo test -p cs-audio --release --test trim_say -- --ignored --nocapture
//! ```

#![cfg(any(target_os = "macos", windows))]

use std::path::Path;
use std::process::Command;
use std::time::Instant;

use cs_audio::{Clip, TrimOptions};

const RATE: u32 = 48_000;

struct Case {
    voice: &'static str,
    text: &'static str,
    pad_start: f32,
    pad_end: f32,
    /// Background noise RMS in dBFS.
    noise_db: f32,
    /// Gain applied to the speech, in dB (negative: a quieter speaker).
    gain_db: f32,
    clicks: bool,
}

const CASES: &[Case] = &[
    Case {
        voice: "Thomas",
        text: "Franchement, on dit soixante-dix, quatre-vingts et quatre-vingt-dix.",
        pad_start: 2.0,
        pad_end: 3.0,
        noise_db: -58.0,
        gain_db: 0.0,
        clicks: false,
    },
    Case {
        voice: "Thomas",
        text: "Souvent, je bois mon café en regardant passer les bus.",
        pad_start: 3.5,
        pad_end: 2.5,
        noise_db: -58.0,
        gain_db: 0.0,
        clicks: true,
    },
    Case {
        voice: "Samantha",
        text: "Honestly, she sells seashells by the seashore.",
        pad_start: 4.0,
        pad_end: 4.0,
        noise_db: -50.0,
        gain_db: 0.0,
        clicks: false,
    },
    Case {
        voice: "Daniel",
        text: "Seventy, eighty, ninety, and then we stopped for a rest.",
        pad_start: 2.5,
        pad_end: 3.5,
        noise_db: -55.0,
        gain_db: 0.0,
        clicks: true,
    },
    Case {
        voice: "Samantha",
        text: "Five fresh fish. [[slnc 1500]] Then the boat left the dock.",
        pad_start: 3.0,
        pad_end: 2.0,
        noise_db: -58.0,
        gain_db: 0.0,
        clicks: false,
    },
    Case {
        voice: "Thomas",
        text: "Il fait froid ce soir, prends ta veste.",
        pad_start: 2.0,
        pad_end: 2.0,
        noise_db: -55.0,
        gain_db: -20.0,
        clicks: false,
    },
];

/// Windows: the case's language picks the SAPI voice (French for the
/// macOS French voice, else English), `[[slnc N]]` becomes an SSML break,
/// and the voice writes a 48 kHz 16-bit mono WAV directly.
#[cfg(windows)]
fn synth(dir: &Path, i: usize, c: &Case) -> Clip {
    let wav = dir.join(format!("{i}.wav"));
    let culture = if c.voice == "Thomas" {
        "fr-FR"
    } else {
        "en-US"
    };
    let mut ssml_text = c.text.replace('&', "&amp;").replace('<', "&lt;");
    while let Some(a) = ssml_text.find("[[slnc ") {
        let Some(b) = ssml_text[a..].find("]]") else {
            break;
        };
        let ms = ssml_text[a + 7..a + b].trim().to_string();
        ssml_text.replace_range(a..a + b + 2, &format!("<break time=\"{ms}ms\"/>"));
    }
    let ssml = format!(
        "<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='{culture}'>{ssml_text}</speak>"
    );
    // Values go through the environment, not into the script's text.
    let script = "Add-Type -AssemblyName System.Speech; \
        $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
        $v = $s.GetInstalledVoices() | Where-Object { $_.VoiceInfo.Culture.Name -eq $env:CS_CULTURE } | Select-Object -First 1; \
        if (-not $v) { exit 3 }; \
        $s.SelectVoice($v.VoiceInfo.Name); \
        $f = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo 48000, ([System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen), ([System.Speech.AudioFormat.AudioChannel]::Mono); \
        $s.SetOutputToWaveFile($env:CS_WAV, $f); \
        $s.SpeakSsml($env:CS_SSML); \
        $s.Dispose()";
    let ok = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("CS_CULTURE", culture)
        .env("CS_WAV", &wav)
        .env("CS_SSML", &ssml)
        .status()
        .expect("run powershell")
        .success();
    assert!(ok, "no SAPI voice for {culture}, or synthesis failed");
    let clip = Clip::load_wav(&wav).unwrap();
    assert_eq!(clip.sample_rate, RATE);
    clip
}

#[cfg(target_os = "macos")]
fn synth(dir: &Path, i: usize, c: &Case) -> Clip {
    let aiff = dir.join(format!("{i}.aiff"));
    let wav = dir.join(format!("{i}.wav"));
    let ok = Command::new("say")
        .args(["-v", c.voice, "-o"])
        .arg(&aiff)
        .arg(c.text)
        .status()
        .expect("run say")
        .success();
    assert!(ok, "say failed for voice {}", c.voice);
    let ok = Command::new("afconvert")
        .args(["-f", "WAVE", "-d", "LEI16@48000"])
        .arg(&aiff)
        .arg(&wav)
        .status()
        .expect("run afconvert")
        .success();
    assert!(ok, "afconvert failed");
    let clip = Clip::load_wav(&wav).unwrap();
    assert_eq!(clip.sample_rate, RATE);
    clip
}

/// Deterministic white noise, uniform, with the given RMS.
fn noise(n: usize, rms: f32, seed: u64) -> Vec<f32> {
    let mut x = seed;
    let g = rms * 3f32.sqrt();
    (0..n)
        .map(|_| {
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            let v = x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40;
            g * (v as f32 / (1u64 << 23) as f32 - 1.0)
        })
        .collect()
}

fn db(x: f32) -> f32 {
    10f32.powf(x / 20.0)
}

#[test]
#[ignore = "needs macOS `say` and `afconvert`, or Windows SAPI voices (fr-FR, en-US)"]
fn trims_say_speech_padded_with_noise() {
    let dir = std::env::temp_dir().join(format!("cs-audio-trim-say-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ms = |samples: i64| samples as f32 * 1000.0 / RATE as f32;
    let opts = TrimOptions::default();
    let mut failures = Vec::new();

    for (i, c) in CASES.iter().enumerate() {
        let tts = synth(&dir, i, c);
        let gain = db(c.gain_db);
        let speech: Vec<f32> = tts.samples.iter().map(|s| s * gain).collect();
        // Ground truth: the TTS file is digitally clean, so the speech spans
        // from the first to the last sample above -70 dBFS (scaled with the
        // speech gain so a quieter speaker has the same truth), counting only
        // samples whose 20 ms frame of speech is louder than the noise the
        // test adds: speech buried under that noise is not in the take any
        // more, and no trimmer can be asked to keep it (a quiet voice's
        // release burst under -55 dBFS noise, Windows' Hortense at -20 dB).
        // At full level this changes nothing measurable: the samples it can
        // leave out are a faint tail under the noise, and every sample the
        // `lost_loud` check counts (within 30 dB of the peak) sits in a frame
        // far above it. Both truths are printed.
        let noise_rms = db(c.noise_db);
        let frame = RATE as usize / 50;
        let heard: Vec<bool> = speech
            .chunks(frame)
            .map(|f| (f.iter().map(|x| x * x).sum::<f32>() / f.len() as f32).sqrt() > noise_rms)
            .collect();
        let audible = db(-70.0) * gain;
        let counts = |k: usize, x: f32| x.abs() > audible && heard[k / frame];
        let first_raw = speech.iter().position(|s| s.abs() > audible).unwrap();
        let last_raw = speech.iter().rposition(|s| s.abs() > audible).unwrap();
        let first = (0..speech.len()).find(|&k| counts(k, speech[k])).unwrap();
        let last = (0..speech.len())
            .rev()
            .find(|&k| counts(k, speech[k]))
            .unwrap();
        println!(
            "case {i}: truth above the noise starts {:.0} ms later and ends {:.0} ms earlier than the sample-only truth",
            ms((first - first_raw) as i64),
            ms((last_raw - last) as i64),
        );

        let pad_a = (c.pad_start * RATE as f32) as usize;
        let pad_b = (c.pad_end * RATE as f32) as usize;
        let mut s = noise(pad_a + speech.len() + pad_b, db(c.noise_db), 1 + i as u64);
        for (k, x) in speech.iter().enumerate() {
            s[pad_a + k] += x;
        }
        if c.clicks {
            // A 10 ms decaying click at -6 dBFS 0.3 s from each end, like a
            // mouse button picked up by the mic.
            let click = noise(RATE as usize / 100, 0.5, 77);
            for at in [RATE as usize * 3 / 10, s.len() - RATE as usize * 3 / 10] {
                for (k, x) in click.iter().enumerate() {
                    s[at + k] += x * (-(k as f32) / 120.0).exp();
                }
            }
        }
        let len = s.len();
        let clip = Clip::new(s, RATE);

        let t0 = Instant::now();
        let t = clip.trim_silence(&opts);
        let elapsed = t0.elapsed();

        let kept_a = (t.removed_start_secs * RATE as f32).round() as i64;
        let kept_b = kept_a + t.clip.samples.len() as i64;
        let truth_a = (pad_a + first) as i64;
        let truth_b = (pad_a + last + 1) as i64;
        // Speech samples outside the kept range that are within 30 dB of
        // the speech peak, i.e. clearly audible speech, not its faint edge,
        // and above the added noise (as for the truth).
        let peak = speech.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let lost_loud = speech
            .iter()
            .enumerate()
            .filter(|&(k, x)| {
                let p = (pad_a + k) as i64;
                (p < kept_a || p >= kept_b) && x.abs() > peak * db(-30.0) && heard[k / frame]
            })
            .count();
        println!(
            "case {i} {:<8} noise {:>3} dB gain {:>3} dB clicks {:<5} | \
             speech {:.2}..{:.2} s, kept {:.2}..{:.2} s of {:.2} s | \
             padding left (negative = speech cut): start {:>4.0} ms, end {:>4.0} ms | \
             loud speech samples cut: {} | {:?}",
            c.voice,
            c.noise_db,
            c.gain_db,
            c.clicks,
            truth_a as f32 / RATE as f32,
            truth_b as f32 / RATE as f32,
            kept_a as f32 / RATE as f32,
            kept_b as f32 / RATE as f32,
            len as f32 / RATE as f32,
            ms(truth_a - kept_a),
            ms(kept_b - truth_b),
            lost_loud,
            elapsed,
        );
        let left_a = ms(truth_a - kept_a);
        let left_b = ms(kept_b - truth_b);
        if !t.speech_found
            || lost_loud > 0
            || !(0.0..=1000.0).contains(&left_a)
            || !(0.0..=1000.0).contains(&left_b)
        {
            failures.push(i);
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();

    // Speed on a full-length (30 s) take.
    let mut long = noise(RATE as usize * 30, db(-58.0), 9);
    for (k, x) in noise(RATE as usize * 20, 0.05, 10).iter().enumerate() {
        long[RATE as usize * 5 + k] += x;
    }
    let long = Clip::new(long, RATE);
    let t0 = Instant::now();
    let t = long.trim_silence(&opts);
    println!("30 s take at 48 kHz trimmed in {:?}", t0.elapsed());
    assert!(t.speech_found);

    assert!(failures.is_empty(), "cases failed: {failures:?}");
}

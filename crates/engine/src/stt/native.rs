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

//! transcribe.cpp (through the `transcribe-cpp` crate), in process: the
//! runtime of every family. It reads whisper.cpp `.bin` files as they are and
//! Parakeet GGUF files, on one ggml (Metal, CUDA or Vulkan per the crate's
//! features, else the CPU).
//!
//! One runtime on purpose: linking whisper-rs next to it puts two ggml
//! versions in one binary, which the linker silently mixes.

use super::{SttEngine, SttFamily, WHISPER_SAMPLE_RATE};
use crate::error::{EngineError, Result};
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use transcribe_cpp::{
    CancelToken, Error as TcError, Model, ModelOptions, RunExtension, RunOptions, Session,
    SessionOptions, TimestampKind, WhisperRunOptions,
};

static RUNTIME_INIT: OnceLock<std::result::Result<(), String>> = OnceLock::new();

/// Initialises transcribe.cpp logging and dynamic backend modules once per
/// process, before any thread enumerates devices or loads a model.
///
/// In static builds (macOS Metal, plain CPU) `init_backends_default` is a
/// no-op. In `dynamic-backends` builds (Windows/Linux Vulkan or CUDA) no
/// backend is compiled in until this scans the directory containing
/// `transcribe.dll` / `libtranscribe.so`; a missing Vulkan loader or driver
/// skips the GPU module cleanly and leaves the CPU backend active.
pub fn ensure_runtime_ready() -> Result<()> {
    RUNTIME_INIT
        .get_or_init(|| {
            // Route transcribe.cpp's and ggml's chatter to the `log` crate
            // (target `transcribe_cpp`) instead of stderr before backend
            // modules register.
            transcribe_cpp::init_logging();
            transcribe_cpp::init_backends_default()
                .map_err(|e| format!("could not initialise speech-to-text backends: {e}"))
        })
        .clone()
        .map_err(EngineError::Stt)
}

/// Shortest input given to Parakeet: 0.1 s (see `transcribe`).
const PARAKEET_MIN_SAMPLES: usize = WHISPER_SAMPLE_RATE as usize / 10;

/// How often a running transcription looks at the app's cancel token. The
/// library polls its own flag between decode steps; this only bridges the
/// two, so a cancel lands within this delay plus one step.
const CANCEL_POLL: Duration = Duration::from_millis(10);

/// A loaded model and its one session. Loading and transcribing block: call
/// them from a blocking thread.
pub struct NativeModel {
    family: SttFamily,
    /// A session runs one call at a time (`&mut`); the `Transcriber` already
    /// serialises transcriptions, so this lock is never contended.
    session: Mutex<Session>,
    /// Kept for its lifetime only: the session holds the model alive too.
    _model: Model,
    /// The backend device transcribe.cpp chose ("Vulkan0", "CPU").
    device: String,
}

impl NativeModel {
    /// Loads a whisper.cpp `.bin` or a GGUF file and checks that it is the
    /// architecture `family` expects (a file of the wrong family would load
    /// and then be driven with the wrong options).
    pub fn load(path: &Path, family: SttFamily) -> Result<Self> {
        ensure_runtime_ready()?;
        if !path.is_file() {
            return Err(EngineError::Stt(format!(
                "could not load the model: {} is missing",
                path.display()
            )));
        }
        let model = Model::load_with(path, &ModelOptions::default())
            .map_err(|e| EngineError::Stt(format!("could not load the model: {e}")))?;
        let arch = model.arch();
        if arch != family.arch() {
            return Err(EngineError::Stt(format!(
                "could not load the model: {} holds a {arch:?} model, expected {:?}",
                path.display(),
                family.arch()
            )));
        }
        let device = model.backend().to_string();
        log::info!(
            "speech-to-text runtime: transcribe.cpp {}, {arch} on {device}",
            transcribe_cpp::version(),
        );
        let session = model
            .session_with(&SessionOptions {
                n_threads: threads(),
                ..SessionOptions::default()
            })
            .map_err(|e| EngineError::Stt(format!("could not load the model: {e}")))?;
        Ok(Self {
            family,
            session: Mutex::new(session),
            _model: model,
            device,
        })
    }

    fn options(&self, language: Option<&str>) -> RunOptions {
        let mut o = RunOptions {
            timestamps: TimestampKind::None,
            ..RunOptions::default()
        };
        match self.family {
            SttFamily::Whisper => {
                // None auto-detects. Greedy at temperature 0 with Whisper's
                // own fallback to higher temperatures on a bad decode, as
                // whisper.cpp did; a fixed seed keeps a fallback decode
                // reproducible, which a comparison needs.
                o.language = language.map(String::from);
                o.family = Some(RunExtension::Whisper(WhisperRunOptions {
                    temperature: Some(0.0),
                    seed: Some(1),
                    ..WhisperRunOptions::default()
                }));
            }
            // Parakeet v3 takes a language hint, checks it against the
            // languages it knows and then ignores it: an unknown code would
            // only turn a transcription into an error.
            SttFamily::Parakeet | SttFamily::Granite | SttFamily::CanaryQwen => {}
            SttFamily::Qwen3Asr | SttFamily::Voxtral | SttFamily::Nemotron | SttFamily::Cohere => {
                o.language = language.map(String::from)
            }
        }
        o
    }
}

impl SttEngine for NativeModel {
    fn device(&self) -> Option<String> {
        Some(self.device.clone())
    }

    fn transcribe(
        &self,
        samples: &[f32],
        language: Option<&str>,
        cancel: Option<&CancellationToken>,
    ) -> Result<String> {
        if samples.is_empty() {
            return Ok(String::new());
        }
        if cancel.is_some_and(|t| t.is_cancelled()) {
            return Err(EngineError::Cancelled);
        }
        let options = self.options(language);
        let mut session = self.session.lock().map_err(|_| {
            EngineError::Internal("speech-to-text session poisoned by an earlier panic".into())
        })?;
        // whisper.cpp needed a pad to 1.1 s; transcribe.cpp pads a Whisper
        // clip to its 30 s window itself. Parakeet refuses fewer than about
        // 200 samples (its mel front end), so a click-length take is padded
        // with silence, which it transcribes as nothing.
        let padded;
        let samples = if matches!(self.family, SttFamily::Parakeet | SttFamily::Nemotron)
            && samples.len() < PARAKEET_MIN_SAMPLES
        {
            padded = [samples, &vec![0.0; PARAKEET_MIN_SAMPLES - samples.len()]].concat();
            &padded[..]
        } else {
            samples
        };
        let outcome = match cancel {
            None => session.run(samples, &options),
            Some(token) => run_cancellable(&mut session, samples, &options, token),
        };
        let transcript = match outcome {
            Ok(t) => t,
            Err(TcError::Aborted { .. }) => return Err(EngineError::Cancelled),
            // A decode cut at the token budget or stopped on a loop: whisper.cpp
            // returned such text as it was, so keep the partial one.
            Err(
                TcError::OutputTruncated {
                    message,
                    partial: Some(partial),
                }
                | TcError::OutputRepetition {
                    message,
                    partial: Some(partial),
                },
            ) => {
                log::warn!(
                    "speech-to-text: decode stopped early ({message}); keeping the partial text"
                );
                *partial
            }
            Err(e) => return Err(EngineError::Stt(e.to_string())),
        };
        Ok(transcript.text.trim().to_string())
    }
}

/// Runs with the library's abort flag raised when `token` is cancelled. The
/// library has its own token type (an atomic it polls between decode
/// steps), so a watcher thread copies the app's token into it for the
/// duration of the run, and stops when the run returns.
fn run_cancellable(
    session: &mut Session,
    samples: &[f32],
    options: &RunOptions,
    token: &CancellationToken,
) -> std::result::Result<transcribe_cpp::Transcript, TcError> {
    let flag = CancelToken::new();
    session.set_cancel_token(&flag);
    let (done, finished) = mpsc::channel::<()>();
    let outcome = std::thread::scope(|scope| {
        let watcher_flag = flag.clone();
        scope.spawn(move || {
            loop {
                if token.is_cancelled() {
                    watcher_flag.cancel();
                    return;
                }
                match finished.recv_timeout(CANCEL_POLL) {
                    Err(RecvTimeoutError::Timeout) => continue,
                    // The run returned (sender dropped).
                    _ => return,
                }
            }
        });
        let outcome = session.run(samples, options);
        drop(done);
        outcome
    });
    // The session is reused: the next run must not see this flag.
    session.clear_cancel_token();
    outcome
}

fn threads() -> i32 {
    std::thread::available_parallelism()
        .map(|n| n.get().min(8))
        .unwrap_or(4) as i32
}

/// The 16 kHz rate is the library's too (`Capabilities::native_sample_rate`).
const _: () = assert!(WHISPER_SAMPLE_RATE == 16_000);

#[cfg(test)]
mod tests {
    //! The ignored tests need real model files, named by env vars:
    //! `CS_WHISPER_MODEL` (a whisper.cpp `.bin`), `CS_PARAKEET_MODEL` (a
    //! Parakeet GGUF), and for the clip tests `CS_STT_CLIP` (a 16 kHz mono
    //! 16-bit WAV of French speech). For example:
    //!
    //! ```sh
    //! CS_WHISPER_MODEL=~/…/ggml-large-v3-turbo-q5_0.bin \
    //! CS_PARAKEET_MODEL=~/…/parakeet-tdt-0.6b-v3-Q8_0.gguf \
    //! CS_STT_CLIP=~/…/1795172847092.wav \
    //!   cargo test -p cs-engine --features metal -- --ignored --test-threads 1 stt::native
    //! ```
    use super::*;
    use std::path::PathBuf;
    use std::time::Instant;

    #[test]
    fn missing_file_is_a_readable_error() {
        let Err(err) = NativeModel::load(Path::new("/nonexistent/ggml.bin"), SttFamily::Whisper)
        else {
            panic!("loaded a missing file");
        };
        assert!(matches!(err, EngineError::Stt(_)), "{err:?}");
        assert!(err.to_string().contains("missing"), "{err}");
    }

    #[test]
    fn a_file_that_is_no_model_is_a_readable_error() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("ggml-x.bin");
        std::fs::write(&p, b"not a model at all, just some bytes").unwrap();
        for family in [SttFamily::Whisper, SttFamily::Parakeet] {
            let Err(err) = NativeModel::load(&p, family) else {
                panic!("loaded garbage");
            };
            assert!(err.to_string().contains("could not load"), "{err}");
        }
    }

    fn env_path(var: &str) -> PathBuf {
        PathBuf::from(std::env::var(var).unwrap_or_else(|_| panic!("set {var}")))
    }

    fn tone(secs: f32) -> Vec<f32> {
        (0..(WHISPER_SAMPLE_RATE as f32 * secs) as usize)
            .map(|i| (i as f32 * 0.05).sin() * 0.2)
            .collect()
    }

    /// 16-bit mono 16 kHz WAV (the trial clips), through hound.
    fn read_clip(path: &Path) -> Vec<f32> {
        let mut r = hound::WavReader::open(path).unwrap();
        let spec = r.spec();
        assert_eq!((spec.channels, spec.sample_rate), (1, 16_000), "{spec:?}");
        r.samples::<i16>()
            .map(|s| s.unwrap() as f32 / 32768.0)
            .collect()
    }

    /// The callback runs inside the library during a real inference: a
    /// token cancelled before the run ends in `Cancelled`; one cancelled
    /// from another thread in the middle of a run does too when the family
    /// polls during the run (`mid_run`: Whisper polls between decode steps;
    /// Parakeet v3 only before the run, which then completes). Either way
    /// the session still works afterwards (the flag does not stick).
    fn cancel_works(model: &NativeModel, mid_run: bool) {
        let speech = std::env::var("CS_STT_CLIP")
            .map(|p| read_clip(Path::new(&p)))
            .unwrap_or_else(|_| tone(8.0));
        // Long enough to still be running when the cancel lands.
        let long: Vec<f32> = speech.iter().copied().cycle().take(16_000 * 60).collect();
        let token = CancellationToken::new();
        let first = model.transcribe(&speech, Some("fr"), Some(&token)).unwrap();

        token.cancel();
        let err = model
            .transcribe(&speech, Some("fr"), Some(&token))
            .unwrap_err();
        assert!(matches!(err, EngineError::Cancelled), "{err:?}");

        let token = CancellationToken::new();
        let t = token.clone();
        let canceller = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            t.cancel();
        });
        let started = Instant::now();
        let outcome = model.transcribe(&long, Some("fr"), Some(&token));
        let took = started.elapsed();
        canceller.join().unwrap();
        if mid_run {
            assert!(
                matches!(outcome, Err(EngineError::Cancelled)),
                "a 60 s run was not cancelled after {took:?}: {outcome:?}"
            );
        } else {
            assert!(
                matches!(outcome, Ok(_) | Err(EngineError::Cancelled)),
                "{outcome:?}"
            );
        }
        eprintln!(
            "cancel 150 ms into a 60 s run: {} after {took:?}",
            if outcome.is_ok() {
                "completed"
            } else {
                "cancelled"
            }
        );

        // Not cancelled any more: same text as before.
        let again = model.transcribe(&speech, Some("fr"), None).unwrap();
        assert_eq!(again, first);
    }

    #[test]
    #[ignore]
    fn whisper_abort_callback_runs_and_cancels() {
        let model = NativeModel::load(&env_path("CS_WHISPER_MODEL"), SttFamily::Whisper).unwrap();
        cancel_works(&model, true);
    }

    #[test]
    #[ignore]
    fn parakeet_abort_callback_runs_and_cancels() {
        let model = NativeModel::load(&env_path("CS_PARAKEET_MODEL"), SttFamily::Parakeet).unwrap();
        cancel_works(&model, false);
    }

    #[test]
    #[ignore]
    fn wrong_family_is_refused() {
        let w = env_path("CS_WHISPER_MODEL");
        let err = NativeModel::load(&w, SttFamily::Parakeet)
            .err()
            .expect("a Whisper file loaded as Parakeet");
        assert!(err.to_string().contains("\"whisper\""), "{err}");
    }

    /// Very short input is never an error: Whisper is padded to its 30 s
    /// window by the library, Parakeet by us below 0.1 s (it refuses fewer
    /// than about 200 samples). Prints what each heard, silence included.
    #[test]
    #[ignore]
    fn short_clips_are_transcribed() {
        let clip = read_clip(&env_path("CS_STT_CLIP"));
        for (var, family) in [
            ("CS_WHISPER_MODEL", SttFamily::Whisper),
            ("CS_PARAKEET_MODEL", SttFamily::Parakeet),
        ] {
            let model = NativeModel::load(&env_path(var), family).unwrap();
            for n in [
                1usize, 100, 200, 256, 300, 400, 512, 800, 1_000, 1_600, 4_800, 16_000,
            ] {
                let text = model
                    .transcribe(&clip[..n.min(clip.len())], Some("fr"), None)
                    .unwrap_or_else(|e| panic!("{family:?}, {n} samples: {e}"));
                eprintln!("{family:?}, {n} samples: {text:?}");
            }
            let silence = model.transcribe(&vec![0.0; 8_000], Some("fr"), None);
            eprintln!("{family:?}, 0.5 s of silence: {silence:?}");
            silence.unwrap();
        }
    }

    #[test]
    fn runtime_initialises_with_cpu_floor() {
        ensure_runtime_ready().expect("first init");
        ensure_runtime_ready().expect("idempotent second init");
        assert!(
            transcribe_cpp::device_count() >= 1,
            "no compute devices registered"
        );
        assert!(
            transcribe_cpp::backend_available(transcribe_cpp::Backend::Cpu),
            "CPU backend must always be available"
        );
        assert!(
            transcribe_cpp::devices().iter().any(|d| d.kind == "cpu"),
            "no cpu device in {:?}",
            transcribe_cpp::devices()
        );
    }
}

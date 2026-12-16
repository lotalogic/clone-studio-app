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

//! `zonos3-server` as a [`TtsEngine`]: started on the first request on a free
//! loopback port with a random access token, polled until `/v2/health`
//! answers, requests serialised, restarted when it died, killed on
//! shutdown, unload and drop (it has no clean-shutdown request).
//!
//! Cloning does not need the server: `spk-encoder-cli` writes the speaker
//! embedding (`voice.npy`) from a 44.1 kHz `.npy` of the reference.

use super::audio;
use super::conditions::ReferenceConditions;
use crate::error::{EngineError, Result};
use crate::progress::{VoiceProgress, VoiceStage};
use crate::registry::ModelId;
use crate::sidecar::{LogSink, PrepareFn};
use crate::tts::{
    CreateVoiceRequest, GenerateInfo, GenerateRequest, ProgressFn, TtsEngine, VoiceInfo,
};
use async_trait::async_trait;
use base64::Engine as _;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::AsyncRead;
use tokio::process::{Child, Command};

/// Lines of server output kept to explain a crash.
const OUTPUT_TAIL: usize = 30;

/// How long a failed request waits for the server's exit before calling
/// it a connection error rather than a crash (see `request_failed`).
const CRASH_EXIT_WAIT: Duration = Duration::from_secs(3);

#[derive(Clone)]
pub struct ZonosConfig {
    pub server_program: PathBuf,
    pub encoder_program: PathBuf,
    /// `gguf/backbone-ptq.gguf`; the server finds `zac-keep2.gguf` beside it.
    pub backbone: PathBuf,
    /// `gguf/spk-encoder.gguf`.
    pub speaker_encoder: PathBuf,
    /// Extra environment for both programs (the library search path).
    pub env: Vec<(OsString, OsString)>,
    /// Run the encoder on the GPU (`--gpu`; falls back to the CPU).
    pub gpu: bool,
    pub start_timeout: Duration,
    /// Longest wait for one generation; the server is restarted after it.
    pub request_timeout: Duration,
    pub encoder_timeout: Duration,
    pub log: LogSink,
    /// Run before each server start and each clone, e.g. to check that the
    /// model is installed.
    pub prepare: Option<PrepareFn>,
    /// Records the server so it cannot outlive the app (`children.rs`).
    pub registry: Option<Arc<crate::children::ChildRegistry>>,
}

impl ZonosConfig {
    /// The installed layout: binaries in `runtime`, weights in
    /// `<model_dir>/gguf/`.
    pub fn new(runtime: &super::Runtime, model_dir: &Path) -> Self {
        let gguf = model_dir.join("gguf");
        Self {
            server_program: runtime.server_path(),
            encoder_program: runtime.encoder_path(),
            backbone: gguf.join("backbone-ptq.gguf"),
            speaker_encoder: gguf.join("spk-encoder.gguf"),
            env: runtime.library_env(),
            gpu: true,
            start_timeout: Duration::from_secs(60),
            request_timeout: Duration::from_secs(300),
            encoder_timeout: Duration::from_secs(120),
            log: Arc::new(|l| log::info!(target: "cs_engine::zonos", "{l}")),
            prepare: None,
            registry: None,
        }
    }
}

/// How long [`ZonosServer::shutdown`] waits for a request in flight.
const SHUTDOWN_WAIT: Duration = Duration::from_millis(1500);

struct Process {
    child: Child,
    base_url: String,
    token: String,
    pid: Option<u32>,
    /// After `child`: dropped once the child is killed.
    _guard: Option<crate::children::Guard>,
}

#[derive(Default)]
struct State {
    proc: Option<Process>,
    starts: u32,
}

pub struct ZonosServer {
    config: ZonosConfig,
    // Held for a whole request: this is what serialises them.
    inner: tokio::sync::Mutex<State>,
    tail: Arc<Mutex<VecDeque<String>>>,
    client: reqwest::Client,
    /// Set by [`ZonosServer::shutdown`]: a start waiting for the server's
    /// health gives up at once instead of holding the lock shutdown needs.
    stopping: std::sync::atomic::AtomicBool,
    stop_now: tokio::sync::Notify,
    live_running: std::sync::atomic::AtomicBool,
}

fn stopped_while_starting() -> EngineError {
    EngineError::StoppedWhileStarting
}

impl ZonosServer {
    pub fn new(config: ZonosConfig) -> Self {
        let client = reqwest::Client::builder()
            // Loopback only: a system proxy must not see the token or text.
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_default();
        Self {
            config,
            inner: tokio::sync::Mutex::new(State::default()),
            tail: Arc::default(),
            client,
            stopping: std::sync::atomic::AtomicBool::new(false),
            stop_now: tokio::sync::Notify::new(),
            live_running: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Whether the server process is running now (non-blocking).
    pub fn is_running_now(&self) -> bool {
        self.live_running.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Whether the server is configured to request GPU acceleration (`--gpu`).
    pub fn gpu_requested(&self) -> bool {
        self.config.gpu
    }

    /// PID of the running server, if any.
    pub async fn pid(&self) -> Option<u32> {
        self.inner.lock().await.proc.as_ref().and_then(|p| p.pid)
    }

    /// How many times a server was started (tests and diagnostics).
    pub async fn starts(&self) -> u32 {
        self.inner.lock().await.starts
    }

    /// Starts the server now if it is not running.
    pub async fn start(&self, progress: ProgressFn<'_>) -> Result<()> {
        let mut st = self.inner.lock().await;
        self.ensure_started(&mut st, progress).await
    }

    /// Kills the server (it has no clean-shutdown request; it holds no state
    /// worth saving). The next request starts a new one.
    ///
    /// A start in progress (the server loading, up to `start_timeout`) is
    /// abandoned: at app exit it once held the lock past the app's 5 s wait
    /// ("the voice engine did not stop in time", 2026-11-26: the exit came
    /// while a preload was starting the server). A request still running
    /// after [`SHUTDOWN_WAIT`] is left to end with the process: its server
    /// is a child killed with it (`kill_on_drop`, the job or watchdog).
    pub async fn shutdown(&self) {
        use std::sync::atomic::Ordering;
        self.stopping.store(true, Ordering::SeqCst);
        self.stop_now.notify_waiters();
        let st = tokio::time::timeout(SHUTDOWN_WAIT, self.inner.lock()).await;
        let Ok(mut st) = st else {
            self.stopping.store(false, Ordering::SeqCst);
            (self.config.log)("ZONOS3-Mini server busy with a request; not waited for");
            return;
        };
        if let Some(mut p) = st.proc.take() {
            let _ = p.child.kill().await;
            (self.config.log)("ZONOS3-Mini server stopped");
        }
        self.live_running.store(false, Ordering::Release);
        self.stopping.store(false, Ordering::SeqCst);
    }

    async fn ensure_started(&self, st: &mut State, progress: ProgressFn<'_>) -> Result<()> {
        if let Some(p) = st.proc.as_mut() {
            match p.child.try_wait() {
                Ok(None) => return Ok(()),
                _ => {
                    (self.config.log)("ZONOS3-Mini server had exited; restarting");
                    st.proc = None;
                    self.live_running
                        .store(false, std::sync::atomic::Ordering::Release);
                }
            }
        }
        // Shutting down: no new server (a start queued behind the lock
        // would otherwise begin one as shutdown waits).
        if self.stopping.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(stopped_while_starting());
        }
        progress(VoiceProgress {
            stage: VoiceStage::StartingEngine,
            message: None,
        });
        if let Some(prepare) = &self.config.prepare {
            prepare().await?;
        }
        let started = Instant::now();
        let proc = self.spawn().await?;
        (self.config.log)(&format!(
            "ZONOS3-Mini server ready (pid {:?}) in {:.2}s",
            proc.pid,
            started.elapsed().as_secs_f64()
        ));
        st.starts += 1;
        st.proc = Some(proc);
        self.live_running
            .store(true, std::sync::atomic::Ordering::Release);
        Ok(())
    }

    async fn spawn(&self) -> Result<Process> {
        let cfg = &self.config;
        let port = free_port()?;
        let token = random_token();
        let mut cmd = Command::new(&cfg.server_program);
        cmd.arg(&cfg.backbone)
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            // Two rows, not two requests: speaker guidance runs each step
            // with and without the speaker, and the server refuses it below 2.
            .args(["--batch", "2"])
            // The server defaults to the GPU only on Apple Silicon; elsewhere
            // (a Windows Vulkan build) it must be asked. Without a GPU device
            // it falls back to the CPU (`backend-device.h`), so a CPU-only
            // build takes the flag too.
            .args(cfg.gpu.then_some("--gpu"))
            .envs(cfg.env.iter().map(|(k, v)| (k, v)))
            .env("ZONOS3_ACCESS_TOKEN", &token)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        no_window(&mut cmd);
        if let Ok(mut t) = self.tail.lock() {
            t.clear();
        }
        let mut child = cmd.spawn().map_err(|e| {
            EngineError::SidecarStart(format!(
                "could not run {}: {e}",
                cfg.server_program.display()
            ))
        })?;
        if let Some(out) = child.stdout.take() {
            self.forward(out);
        }
        if let Some(err) = child.stderr.take() {
            self.forward(err);
        }
        let pid = child.id();
        let guard = match (&cfg.registry, pid) {
            (Some(r), Some(pid)) => Some(r.track("zonos3-server", pid, true).await),
            _ => None,
        };
        let base_url = format!("http://127.0.0.1:{port}");
        let deadline = Instant::now() + cfg.start_timeout;
        loop {
            if let Ok(Some(status)) = child.try_wait() {
                // Let the output tasks drain the last lines.
                tokio::time::sleep(Duration::from_millis(50)).await;
                let detail = self.tail_text();
                return Err(EngineError::SidecarStart(if detail.is_empty() {
                    format!("the server exited ({status})")
                } else {
                    detail
                }));
            }
            let request = self
                .client
                .get(format!("{base_url}/v2/health"))
                .bearer_auth(&token)
                .timeout(Duration::from_secs(2))
                .send();
            // A loading server leaves the request pending: shutdown must
            // not wait for it.
            let health = tokio::select! {
                r = request => r,
                _ = self.stop_now.notified() => {
                    let _ = child.kill().await;
                    return Err(stopped_while_starting());
                }
            };
            match health {
                Ok(r) if r.status().is_success() => break,
                Ok(r) if r.status().as_u16() == 403 => {
                    // Another program answers on that port.
                    let _ = child.kill().await;
                    return Err(EngineError::SidecarStart(format!(
                        "port {port} is used by another program"
                    )));
                }
                _ => {}
            }
            if self.stopping.load(std::sync::atomic::Ordering::SeqCst) {
                let _ = child.kill().await;
                return Err(stopped_while_starting());
            }
            if Instant::now() > deadline {
                let _ = child.kill().await;
                return Err(EngineError::SidecarStart(format!(
                    "no answer within {}s",
                    cfg.start_timeout.as_secs()
                )));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Ok(Process {
            child,
            base_url,
            token,
            pid,
            _guard: guard,
        })
    }

    /// Sends the lines of a child pipe to the log and keeps the last ones.
    fn forward(&self, pipe: impl AsyncRead + Unpin + Send + 'static) {
        let log = self.config.log.clone();
        let tail = self.tail.clone();
        tokio::spawn(async move {
            let mut lines = crate::children::lossy_lines(pipe);
            while let Ok(Some(l)) = lines.next_line().await {
                let l = l.rsplit('\r').next().unwrap_or(&l).trim_end().to_string();
                if l.is_empty() {
                    continue;
                }
                // ggml's Metal backend reports every shader it compiles
                // (hundreds of lines per start): kept for crash reports only.
                if !l.starts_with("ggml_metal_library_compile_pipeline") {
                    log(&l);
                }
                push_tail(&tail, l);
            }
        });
    }

    fn tail_text(&self) -> String {
        self.tail
            .lock()
            .map(|t| {
                let n = t.len().saturating_sub(5);
                t.iter().skip(n).cloned().collect::<Vec<_>>().join("\n")
            })
            .unwrap_or_default()
    }

    /// Reaps a dead or stuck server and builds the error.
    async fn crashed(&self, st: &mut State) -> EngineError {
        if let Some(mut p) = st.proc.take() {
            let status = match p.child.try_wait() {
                Ok(Some(s)) => Some(s),
                _ => {
                    let _ = p.child.kill().await;
                    None
                }
            };
            (self.config.log)(&format!(
                "ZONOS3-Mini server exited ({status:?}); it will restart on the next request"
            ));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        EngineError::SidecarCrashed(self.tail_text())
    }

    /// One `POST /v2/generate`; returns the WAV bytes and the time the
    /// request took (the server start, if any, excluded).
    async fn post_generate(
        &self,
        body: &Value,
        progress: ProgressFn<'_>,
    ) -> Result<(Vec<u8>, Instant, f64)> {
        let mut st = self.inner.lock().await;
        self.ensure_started(&mut st, progress).await?;
        progress(VoiceProgress {
            stage: VoiceStage::Generating,
            message: None,
        });
        let Some(p) = st.proc.as_ref() else {
            return Err(EngineError::Internal("voice engine not started".into()));
        };
        let send = self
            .client
            .post(format!("{}/v2/generate", p.base_url))
            .bearer_auth(&p.token)
            .json(body)
            .send();
        let started = Instant::now();
        let resp = match tokio::time::timeout(self.config.request_timeout, send).await {
            Err(_) => {
                // Still busy with it: guidance takes both batch rows, so every
                // later request would wait. Start afresh next time.
                let _ = self.crashed(&mut st).await;
                return Err(EngineError::Sidecar {
                    kind: "timeout".into(),
                    message: format!(
                        "The voice engine did not answer within {} s.",
                        self.config.request_timeout.as_secs()
                    ),
                });
            }
            Ok(Err(e)) => return Err(self.request_failed(&mut st, e).await),
            Ok(Ok(r)) => r,
        };
        let status = resp.status().as_u16();
        let bytes = match resp.bytes().await {
            Ok(b) => b,
            Err(e) => return Err(self.request_failed(&mut st, e).await),
        };
        if status != 200 {
            return Err(http_error(status, &bytes));
        }
        Ok((bytes.to_vec(), started, started.elapsed().as_secs_f64()))
    }

    async fn request_failed(&self, st: &mut State, e: reqwest::Error) -> EngineError {
        // A crash mid-request closes the connection before the process is
        // seen to exit: the exit is signalled only once its teardown is done
        // (on Windows a fake also runs under a batch file, whose cmd.exe
        // exits after it). Measured 2026-11-27 under the test suite's load:
        // 4 ms to 1.06 s, past the former fixed 100 ms grace. So wait for
        // the exit itself, boundedly: a live server that dropped the
        // connection only costs this wait.
        let exited = match st.proc.as_mut() {
            None => true,
            Some(p) => tokio::time::timeout(CRASH_EXIT_WAIT, p.child.wait())
                .await
                .is_ok(),
        };
        if exited {
            return self.crashed(st).await;
        }
        EngineError::Sidecar {
            kind: "connection".into(),
            message: format!("The voice engine did not answer: {e}"),
        }
    }

    /// Runs the speaker encoder on `npy` (44.1 kHz PCM) into `out`.
    async fn encode(&self, npy: &Path, out: &Path) -> Result<()> {
        let cfg = &self.config;
        let mut cmd = Command::new(&cfg.encoder_program);
        cmd.arg(&cfg.speaker_encoder)
            .arg("--audio")
            .arg(npy)
            .arg(out)
            .arg(if cfg.gpu { "--gpu" } else { "--cpu" })
            .envs(cfg.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        no_window(&mut cmd);
        let child = cmd.spawn().map_err(|e| {
            EngineError::SidecarStart(format!(
                "could not run {}: {e}",
                cfg.encoder_program.display()
            ))
        })?;
        // Windows: dies with the app too (held until the end of the call).
        let _tree = crate::children::Tree::of(&child);
        let output = tokio::time::timeout(cfg.encoder_timeout, child.wait_with_output())
            .await
            .map_err(|_| EngineError::Sidecar {
                kind: "timeout".into(),
                message: format!(
                    "The speaker encoder did not finish within {} s.",
                    cfg.encoder_timeout.as_secs()
                ),
            })?
            .map_err(|e| EngineError::SidecarStart(format!("speaker encoder: {e}")))?;
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        for l in text.lines().filter(|l| !l.trim().is_empty()) {
            (cfg.log)(l);
        }
        if !output.status.success() {
            let last: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
            let detail = last[last.len().saturating_sub(3)..].join("\n");
            return Err(EngineError::Sidecar {
                kind: "clone_failed".into(),
                message: format!(
                    "Could not compute the voice from the recording ({}). {detail}",
                    output.status
                ),
            });
        }
        Ok(())
    }
}

#[async_trait]
impl TtsEngine for ZonosServer {
    /// Writes the speaker embedding to `req.profile_path`. `req.ref_text` is
    /// not used and is returned as is.
    async fn create_voice(
        &self,
        req: &CreateVoiceRequest,
        progress: ProgressFn<'_>,
    ) -> Result<VoiceInfo> {
        if let Some(prepare) = &self.config.prepare {
            prepare().await?;
        }
        progress(VoiceProgress {
            stage: VoiceStage::Cloning,
            message: None,
        });
        let started = Instant::now();
        let npy = req.profile_path.with_extension("reference-44k.npy");
        let (wav, n2) = (req.ref_wav.clone(), npy.clone());
        let ref_secs = tokio::task::spawn_blocking(move || audio::reference_npy(&wav, &n2))
            .await
            .map_err(|e| EngineError::Internal(e.to_string()))??;
        let encoded = self.encode(&npy, &req.profile_path).await;
        let _ = tokio::fs::remove_file(&npy).await;
        encoded?;
        let bytes = tokio::fs::read(&req.profile_path)
            .await
            .map_err(|e| EngineError::io(&req.profile_path, e))?;
        if let Err(e) = audio::check_embedding(&bytes) {
            let _ = tokio::fs::remove_file(&req.profile_path).await;
            return Err(EngineError::Protocol(format!(
                "the speaker encoder wrote an unusable file: {e}"
            )));
        }
        Ok(VoiceInfo {
            ref_text: req.ref_text.clone(),
            ref_secs,
            elapsed_secs: started.elapsed().as_secs_f64(),
        })
    }

    /// `req.options` (OmniVoice's decoding settings) do not apply and are
    /// ignored.
    async fn generate(
        &self,
        req: &GenerateRequest,
        progress: ProgressFn<'_>,
    ) -> Result<GenerateInfo> {
        let embedding = tokio::fs::read(&req.profile_path)
            .await
            .map_err(|e| EngineError::io(&req.profile_path, e))?;
        let language =
            match req.language.as_deref() {
                None => None,
                Some(l) => Some(super::server_language(l).ok_or_else(|| {
                    EngineError::LanguageUnsupported {
                        model: ModelId::Zonos3Mini,
                        language: l.to_string(),
                    }
                })?),
            };
        let body = generate_body(&req.text, language, &embedding, req.conditions.as_ref());
        let (wav, dispatched, elapsed_secs) = self.post_generate(&body, progress).await?;
        let mono = audio::read_wav_bytes(&wav).map_err(|e| {
            EngineError::Protocol(format!("the server returned an invalid WAV: {e}"))
        })?;
        crate::pyenv::write_atomic(&req.output_wav, &wav).await?;
        let duration_secs = mono.duration_secs();
        Ok(GenerateInfo {
            total_secs: None,
            dispatched_at: Some(dispatched),
            duration_secs,
            sample_rate: mono.rate,
            elapsed_secs,
            rtf: (duration_secs > 0.0).then(|| elapsed_secs / duration_secs),
            peak_rss_mb: None,
            gpu_mb: None,
            model: ModelId::Zonos3Mini,
        })
    }

    /// Starts the server, which loads the model as it starts.
    async fn preload(&self, progress: ProgressFn<'_>) -> Result<()> {
        self.start(progress).await
    }

    /// The server cannot drop its model: it is stopped.
    async fn unload(&self) -> Result<()> {
        self.shutdown().await;
        Ok(())
    }
}

const SPEAKER_CFG_SCALE: f64 = 2.0;
const TEMPERATURE: f64 = 0.9;

/// The body of `POST /v2/generate`: a buffered 16-bit WAV, voice from the
/// inline speaker embedding (the checkpoint's default `reference` mode needs
/// codec encoders the app does not install). `language` drives only the
/// text normalisation; `None` leaves the server's default (US English).
///
/// Speaker guidance and a warmer temperature are set because the server
/// defaults (guidance off, 0.75) gave a flatter delivery, further from the
/// speaker: on 2026-11-20, similarity to the reference went from 0.79 to
/// 0.86 and the user picked this pair by ear. Guidance 3 added stray
/// syllables.
///
/// `conditions`, the voice's measured prompt conditions, add
/// `condition_values` (the speaking rate only, clamped, lower for a short
/// text: see [`ReferenceConditions::condition_values`]); without them every condition
/// row stays unknown, as for voices cloned before they were measured.
pub fn generate_body(
    text: &str,
    language: Option<&str>,
    embedding_npy: &[u8],
    conditions: Option<&ReferenceConditions>,
) -> Value {
    let mut body = json!({
        "text": text,
        "speaker_mode": "embedding",
        "speaker_embedding_base64": base64::engine::general_purpose::STANDARD.encode(embedding_npy),
        "speaker_cfg_scale": SPEAKER_CFG_SCALE,
        "temperature": TEMPERATURE,
        "stream": false,
        "format": "wav",
    });
    if let Some(l) = language {
        body["language"] = json!(l);
    }
    if let Some(values) = conditions.and_then(|c| c.condition_values(text)) {
        body["condition_values"] = values;
    }
    body
}

/// Turns a non-200 answer into an error. 400 carries `{"detail": "..."}`,
/// 422 `{"detail": [{"loc", "msg", "type"}]}`, 403 is plain text.
pub fn http_error(status: u16, body: &[u8]) -> EngineError {
    let parsed: Option<Value> = serde_json::from_slice(body).ok();
    let detail = parsed.as_ref().and_then(|v| v.get("detail"));
    let text = match detail {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|i| {
                let loc = i
                    .get("loc")
                    .and_then(Value::as_array)
                    .map(|l| {
                        l.iter()
                            .map(|p| p.as_str().map_or_else(|| p.to_string(), String::from))
                            .collect::<Vec<_>>()
                            .join(".")
                    })
                    .unwrap_or_default();
                let msg = i.get("msg").and_then(Value::as_str).unwrap_or("invalid");
                if loc.is_empty() {
                    msg.to_string()
                } else {
                    format!("{loc}: {msg}")
                }
            })
            .collect::<Vec<_>>()
            .join("; "),
        _ => String::from_utf8_lossy(body)
            .trim()
            .chars()
            .take(300)
            .collect(),
    };
    let (kind, message) = match status {
        400 => ("bad_request", text),
        422 => ("invalid_request", format!("Invalid request: {text}")),
        403 => (
            "access_denied",
            "The voice engine refused the request (access token).".to_string(),
        ),
        s if s >= 500 => ("server_error", format!("The voice engine failed: {text}")),
        _ => ("http_error", format!("HTTP {status}: {text}")),
    };
    EngineError::Sidecar {
        kind: kind.to_string(),
        message,
    }
}

/// A port free right now on 127.0.0.1. Another program could take it before
/// the server binds it; the start then fails and the next request retries.
fn free_port() -> Result<u16> {
    let l = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|e| EngineError::SidecarStart(format!("no free local port: {e}")))?;
    l.local_addr()
        .map(|a| a.port())
        .map_err(|e| EngineError::SidecarStart(format!("no free local port: {e}")))
}

/// 128 bits from the OS-seeded keys of `RandomState`: keeps other local
/// programs from driving the server; it is not a long-lived secret.
fn random_token() -> String {
    (0..2)
        .map(|i| {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u32(std::process::id());
            h.write_u128(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos(),
            );
            h.write_u8(i);
            format!("{:016x}", h.finish())
        })
        .collect()
}

fn push_tail(tail: &Mutex<VecDeque<String>>, line: String) {
    if let Ok(mut t) = tail.lock() {
        if t.len() == OUTPUT_TAIL {
            t.pop_front();
        }
        t.push_back(line);
    }
}

use crate::children::no_window;

#[cfg(test)]
pub(crate) mod tests;

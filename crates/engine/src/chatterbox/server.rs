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

//! `chatterbox-server` as a [`TtsEngine`]: started on the first request on
//! a free loopback port with a random access token, polled until
//! `/v1/health` answers, requests serialised, restarted when it died,
//! killed on shutdown, unload and drop (it has no clean-shutdown request).
//!
//! Cloning goes through the same server (`POST /v1/voices`): the voice
//! encoders are part of the two model files it holds.

use crate::children::no_window;
use crate::error::{EngineError, Result};
use crate::progress::{VoiceProgress, VoiceStage};
use crate::sidecar::{LogSink, PrepareFn};
use crate::tts::{
    CreateVoiceRequest, GenerateInfo, GenerateRequest, ProgressFn, TtsEngine, VoiceInfo,
};
use crate::zonos::audio;
use crate::zonos::server::http_error;
use async_trait::async_trait;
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
/// it a connection error rather than a crash (as `zonos::server`).
const CRASH_EXIT_WAIT: Duration = Duration::from_secs(3);
/// How long [`ChatterboxServer::shutdown`] waits for a request in flight.
const SHUTDOWN_WAIT: Duration = Duration::from_millis(1500);
/// The reference the server accepts: strictly more than this many seconds
/// (shorter ones give undersized conditioning, which upstream refuses).
pub const MIN_REFERENCE_SECS: f64 = 5.0;
/// What a ready-made voice's profile holds instead of baked tensors: the
/// voice embedded in the model files, which a request without a voice uses.
const BUILT_IN_PROFILE_PREFIX: u8 = b'{';
const PROCESS_KIND: &str = "chatterbox-server";

#[derive(Clone)]
pub struct ChatterboxConfig {
    pub server_program: PathBuf,
    /// The T3 model (text to speech tokens), with the tokenizer.
    pub t3: PathBuf,
    /// The S3Gen model (speech tokens to audio), with the voice encoders.
    pub s3gen: PathBuf,
    /// Extra environment for the server (the library search path).
    pub env: Vec<(OsString, OsString)>,
    /// Ask for the GPU (`--gpu`); a build without one runs on the CPU.
    pub gpu: bool,
    pub start_timeout: Duration,
    /// Longest wait for one generation or one clone; the server is
    /// restarted after it.
    pub request_timeout: Duration,
    pub log: LogSink,
    /// Run before each server start, e.g. to check the model is installed.
    pub prepare: Option<PrepareFn>,
    /// Records the server so it cannot outlive the app (`children.rs`).
    pub registry: Option<Arc<crate::children::ChildRegistry>>,
}

impl ChatterboxConfig {
    /// The installed layout: the server in `runtime`, the two model files
    /// in `model_dir` under the names the entry lists them by, T3 first.
    pub fn new(runtime: &crate::zonos::Runtime, t3: PathBuf, s3gen: PathBuf) -> Self {
        Self {
            server_program: runtime.server_path(),
            t3,
            s3gen,
            env: runtime.library_env(),
            gpu: true,
            start_timeout: Duration::from_secs(120),
            request_timeout: Duration::from_secs(300),
            log: Arc::new(|l| log::info!(target: "cs_engine::chatterbox", "{l}")),
            prepare: None,
            registry: None,
        }
    }
}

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

pub struct ChatterboxServer {
    config: ChatterboxConfig,
    // Held for a whole request: this is what serialises them.
    inner: tokio::sync::Mutex<State>,
    tail: Arc<Mutex<VecDeque<String>>>,
    client: reqwest::Client,
    /// Set by [`ChatterboxServer::shutdown`]: a start waiting for the
    /// server's health gives up at once instead of holding the lock
    /// shutdown needs.
    stopping: std::sync::atomic::AtomicBool,
    stop_now: tokio::sync::Notify,
    live_running: std::sync::atomic::AtomicBool,
}

impl ChatterboxServer {
    pub fn new(config: ChatterboxConfig) -> Self {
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

    /// Kills the server; the next request starts a new one. A start in
    /// progress is abandoned, and a request still running after
    /// [`SHUTDOWN_WAIT`] is left to end with the process (as
    /// `ZonosServer::shutdown`, for the same reason: the app's exit must
    /// not wait behind a model load).
    pub async fn shutdown(&self) {
        use std::sync::atomic::Ordering;
        self.stopping.store(true, Ordering::SeqCst);
        self.stop_now.notify_waiters();
        let st = tokio::time::timeout(SHUTDOWN_WAIT, self.inner.lock()).await;
        let Ok(mut st) = st else {
            self.stopping.store(false, Ordering::SeqCst);
            (self.config.log)("Chatterbox server busy with a request; not waited for");
            return;
        };
        if let Some(mut p) = st.proc.take() {
            let _ = p.child.kill().await;
            (self.config.log)("Chatterbox server stopped");
        }
        self.live_running.store(false, Ordering::Release);
        self.stopping.store(false, Ordering::SeqCst);
    }

    async fn ensure_started(&self, st: &mut State, progress: ProgressFn<'_>) -> Result<()> {
        if let Some(p) = st.proc.as_mut() {
            match p.child.try_wait() {
                Ok(None) => return Ok(()),
                _ => {
                    (self.config.log)("Chatterbox server had exited; restarting");
                    st.proc = None;
                    self.live_running
                        .store(false, std::sync::atomic::Ordering::Release);
                }
            }
        }
        if self.stopping.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(EngineError::StoppedWhileStarting);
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
            "Chatterbox server ready (pid {:?}) in {:.2}s",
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
        cmd.arg("--model")
            .arg(&cfg.t3)
            .arg("--s3gen-gguf")
            .arg(&cfg.s3gen)
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .arg(if cfg.gpu { "--gpu" } else { "--cpu" })
            .envs(cfg.env.iter().map(|(k, v)| (k, v)))
            .env("CHATTERBOX_ACCESS_TOKEN", &token)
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
            (Some(r), Some(pid)) => Some(r.track(PROCESS_KIND, pid, true).await),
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
                .get(format!("{base_url}/v1/health"))
                .bearer_auth(&token)
                .timeout(Duration::from_secs(2))
                .send();
            // The server listens only once both models are loaded, so the
            // request is refused or pending until then: shutdown must not
            // wait for it.
            let health = tokio::select! {
                r = request => r,
                _ = self.stop_now.notified() => {
                    let _ = child.kill().await;
                    return Err(EngineError::StoppedWhileStarting);
                }
            };
            match health {
                Ok(r) if r.status().is_success() => break,
                Ok(r) if r.status().as_u16() == 401 => {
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
                return Err(EngineError::StoppedWhileStarting);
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
        // Japanese kanji need the dictionary beside the server (a build
        // tree may have none): said once per start, since the server then
        // refuses a text with kanji.
        let caps = self
            .client
            .get(format!("{base_url}/v1/capabilities"))
            .bearer_auth(&token)
            .timeout(Duration::from_secs(2))
            .send()
            .await;
        if let Ok(r) = caps
            && let Ok(v) = r.json::<Value>().await
            && japanese_kanji(&v) == Some(false)
        {
            (cfg.log)(
                "Chatterbox server: no Japanese dictionary beside it, Japanese is read in kana only",
            );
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
                // ggml's Metal backend reports every shader it compiles:
                // kept for crash reports only.
                if !l.starts_with("ggml_metal_library_compile_pipeline") {
                    log(&l);
                }
                if let Ok(mut t) = tail.lock() {
                    if t.len() == OUTPUT_TAIL {
                        t.pop_front();
                    }
                    t.push_back(l);
                }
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
                "Chatterbox server exited ({status:?}); it will restart on the next request"
            ));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        EngineError::SidecarCrashed(self.tail_text())
    }

    /// One POST to `path`; returns the answer's headers and body and the
    /// time the request took (the server start, if any, excluded).
    async fn post(
        &self,
        path: &str,
        body: &Value,
        stage: VoiceStage,
        progress: ProgressFn<'_>,
    ) -> Result<(reqwest::header::HeaderMap, Vec<u8>, Instant, f64)> {
        let mut st = self.inner.lock().await;
        self.ensure_started(&mut st, progress).await?;
        progress(VoiceProgress {
            stage,
            message: None,
        });
        let Some(p) = st.proc.as_ref() else {
            return Err(EngineError::Internal("voice engine not started".into()));
        };
        let send = self
            .client
            .post(format!("{}{path}", p.base_url))
            .bearer_auth(&p.token)
            .json(body)
            .send();
        let started = Instant::now();
        let resp = match tokio::time::timeout(self.config.request_timeout, send).await {
            Err(_) => {
                // Still busy with it, and requests are served one at a
                // time: every later one would wait. Start afresh next time.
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
        let headers = resp.headers().clone();
        let bytes = match resp.bytes().await {
            Ok(b) => b,
            Err(e) => return Err(self.request_failed(&mut st, e).await),
        };
        if status != 200 {
            return Err(http_error(status, &bytes));
        }
        Ok((
            headers,
            bytes.to_vec(),
            started,
            started.elapsed().as_secs_f64(),
        ))
    }

    async fn request_failed(&self, st: &mut State, e: reqwest::Error) -> EngineError {
        // A crash closes the connection before the process is seen to
        // exit: wait for the exit itself, boundedly (see `zonos::server`).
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
}

/// The server reads paths as UTF-8 text.
fn path_text(p: &Path) -> Result<String> {
    p.to_str()
        .map(str::to_string)
        .ok_or_else(|| EngineError::Internal(format!("path is not valid Unicode: {}", p.display())))
}

/// What `GET /v1/capabilities` says of Japanese kanji: read (the
/// dictionary is loaded) or not; `None` from a server that does not say (a
/// build older than the dictionary).
pub fn japanese_kanji(capabilities: &Value) -> Option<bool> {
    capabilities.get("japanese_kanji").and_then(Value::as_bool)
}

/// The body of `POST /v1/generate`. `voice_file` is absent for the voice
/// embedded in the model files. `params` are the entry's declared
/// parameters under the server's own field names (`model_params`).
pub fn generate_body(
    text: &str,
    language: Option<&str>,
    voice_file: Option<&str>,
    params: &serde_json::Map<String, Value>,
) -> Value {
    let mut body = json!({ "text": text });
    if let Some(l) = language {
        body["language"] = json!(l);
    }
    if let Some(v) = voice_file {
        body["voice_file"] = json!(v);
    }
    for (k, v) in params {
        body[k.as_str()] = v.clone();
    }
    body
}

#[async_trait]
impl TtsEngine for ChatterboxServer {
    /// Bakes the voice profile of the reference into `req.profile_path`.
    /// `req.ref_text` is not used and is returned as is.
    async fn create_voice(
        &self,
        req: &CreateVoiceRequest,
        progress: ProgressFn<'_>,
    ) -> Result<VoiceInfo> {
        let started = Instant::now();
        // The server wants a mono 16-bit WAV: write one beside the profile
        // whatever the reference's own layout.
        let mono_wav = req.profile_path.with_extension("reference-mono.wav");
        let (src, dest) = (req.ref_wav.clone(), mono_wav.clone());
        let ref_secs = tokio::task::spawn_blocking(move || -> Result<f64> {
            let mono = audio::read_wav(&src)?;
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: mono.rate,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let bad = |e: hound::Error| EngineError::Internal(format!("reference copy: {e}"));
            let mut w = hound::WavWriter::create(&dest, spec).map_err(bad)?;
            for s in &mono.samples {
                w.write_sample((s.clamp(-1.0, 1.0) * 32767.0).round() as i16)
                    .map_err(bad)?;
            }
            w.finalize().map_err(bad)?;
            Ok(mono.duration_secs())
        })
        .await
        .map_err(|e| EngineError::Internal(e.to_string()))?;
        let result = async {
            let ref_secs = ref_secs?;
            if ref_secs <= MIN_REFERENCE_SECS {
                return Err(EngineError::Sidecar {
                    kind: "reference_too_short".into(),
                    message: format!(
                        "The recording holds {ref_secs:.1} s: this model needs more than \
                         {MIN_REFERENCE_SECS:.0} s to clone a voice."
                    ),
                });
            }
            let body = json!({
                "reference_audio": path_text(&mono_wav)?,
                "voice_file": path_text(&req.profile_path)?,
            });
            self.post("/v1/voices", &body, VoiceStage::Cloning, progress)
                .await?;
            Ok(ref_secs)
        }
        .await;
        let _ = tokio::fs::remove_file(&mono_wav).await;
        let ref_secs = result?;
        if !tokio::fs::try_exists(&req.profile_path)
            .await
            .unwrap_or(false)
        {
            return Err(EngineError::Protocol(
                "the server answered without writing the voice profile".into(),
            ));
        }
        Ok(VoiceInfo {
            ref_text: req.ref_text.clone(),
            ref_secs,
            elapsed_secs: started.elapsed().as_secs_f64(),
        })
    }

    /// `req.options` (OmniVoice's decoding settings) and `req.conditions`
    /// (ZONOS3-Mini's) do not apply and are ignored.
    async fn generate(
        &self,
        req: &GenerateRequest,
        progress: ProgressFn<'_>,
    ) -> Result<GenerateInfo> {
        // A ready-made voice's profile is a small JSON object, not baked
        // tensors: the voice embedded in the model files.
        let mut first = [0u8; 1];
        let built_in = {
            use tokio::io::AsyncReadExt;
            let mut f = tokio::fs::File::open(&req.profile_path)
                .await
                .map_err(|e| EngineError::io(&req.profile_path, e))?;
            f.read(&mut first)
                .await
                .map_err(|e| EngineError::io(&req.profile_path, e))?
                == 1
                && first[0] == BUILT_IN_PROFILE_PREFIX
        };
        let voice = if built_in {
            None
        } else {
            Some(path_text(&req.profile_path)?)
        };
        let body = generate_body(
            &req.text,
            req.language.as_deref(),
            voice.as_deref(),
            &req.params,
        );
        let (headers, wav, dispatched, elapsed_secs) = self
            .post("/v1/generate", &body, VoiceStage::Generating, progress)
            .await?;
        let mono = audio::read_wav_bytes(&wav).map_err(|e| {
            EngineError::Protocol(format!("the server returned an invalid WAV: {e}"))
        })?;
        crate::pyenv::write_atomic(&req.output_wav, &wav).await?;
        let duration_secs = mono.duration_secs();
        if let (Some(t3), Some(s3)) = (headers.get("X-T3-Ms"), headers.get("X-S3Gen-Ms")) {
            log::debug!(
                target: "cs_engine::chatterbox",
                "generated {duration_secs:.2} s: T3 {} ms, S3Gen {} ms",
                t3.to_str().unwrap_or("?"),
                s3.to_str().unwrap_or("?")
            );
        }
        Ok(GenerateInfo {
            total_secs: None,
            dispatched_at: Some(dispatched),
            duration_secs,
            sample_rate: mono.rate,
            elapsed_secs,
            rtf: (duration_secs > 0.0).then(|| elapsed_secs / duration_secs),
            peak_rss_mb: None,
            gpu_mb: None,
            model: super::model(),
        })
    }

    /// Starts the server, which loads both models as it starts.
    async fn preload(&self, progress: ProgressFn<'_>) -> Result<()> {
        self.start(progress).await
    }

    /// The server cannot drop its models: it is stopped.
    async fn unload(&self) -> Result<()> {
        self.shutdown().await;
        Ok(())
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

#[cfg(test)]
pub(crate) mod tests;

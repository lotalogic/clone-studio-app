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

//! `audiocpp_server` as a [`TtsEngine`]: started on the first request on a
//! free loopback port with the entry's one model file, polled until
//! `/health` answers, requests serialised, restarted when it died, killed
//! on shutdown, unload and drop.
//!
//! The server has no access token: it binds 127.0.0.1 on a port chosen at
//! each start, and any local program that finds the port can ask it to
//! speak, or to read a WAV file it names as a reference voice. It writes
//! no file.
//!
//! A cloned voice's profile is its reference itself (a mono 16-bit WAV),
//! sent by path with each request; the transcript a model needs sits
//! beside it ([`transcript_path`]). The server keeps the prepared
//! reference of the last request, so a voice is encoded once per run.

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
/// How long [`AudiocppServer::shutdown`] waits for a request in flight.
const SHUTDOWN_WAIT: Duration = Duration::from_millis(1500);
/// The id the one configured model answers to in requests.
const MODEL_ID: &str = "m";
/// Upstream's diagnostic when the `--backend` asked for has no device or is
/// not in the build (`describe_missing_device`, audio.cpp 0.9.7
/// `src/framework/core/backend.cpp`): a protocol string, matched to tell a
/// missing GPU from any other failed start.
const NO_DEVICE: &str = "backend requested but";

#[derive(Clone)]
pub struct AudiocppConfig {
    /// The catalogue entry this server runs.
    pub model_id: crate::ModelId,
    /// The server's name in the child registry: `tts:<entry id>`.
    pub process_kind: &'static str,
    /// The entry's model needs the reference's transcript to clone.
    pub needs_transcript: bool,
    pub server_program: PathBuf,
    /// The model's one GGUF file.
    pub model: PathBuf,
    /// The server's name for the model's architecture (`--family`).
    pub family: String,
    /// The server's task for it (`--task`).
    pub task: String,
    /// `--session-option <family>.<key>=<value>`, from the entry's
    /// `engine_options` keys `session.<family>.<key>`.
    pub session_options: Vec<(String, String)>,
    /// `--backend` when the installed build records none: the one the
    /// installed build was made with is used (see [`super::CPU`] for the
    /// fallback when its device is missing).
    pub backend: String,
    pub threads: usize,
    pub start_timeout: Duration,
    /// Longest wait for one generation; the server is restarted after it.
    pub request_timeout: Duration,
    pub log: LogSink,
    /// Run before each server start, e.g. to check the model is installed.
    pub prepare: Option<PrepareFn>,
    /// Records the server so it cannot outlive the app (`children.rs`).
    pub registry: Option<Arc<crate::children::ChildRegistry>>,
    /// The server's temporary folder (`TMP`, `TEMP`, `TMPDIR`): it unpacks
    /// model files into `<temp>/audiocpp-gguf/` (measured on 0.9.7 on
    /// Windows), which must stay under the app's data root. `None`: the
    /// system's.
    pub temp_dir: Option<PathBuf>,
}

impl AudiocppConfig {
    pub fn new(
        runtime: &super::AudiocppRuntime,
        model_id: crate::ModelId,
        model: PathBuf,
        family: &str,
        task: &str,
    ) -> Self {
        Self {
            model_id,
            // One per entry for the life of the process.
            process_kind: Box::leak(format!("tts:{}", model_id.as_str()).into_boxed_str()),
            needs_transcript: false,
            server_program: runtime.server_path(),
            model,
            family: family.to_string(),
            task: task.to_string(),
            session_options: Vec::new(),
            // The platform's build without needs (no probe here: the record
            // of the installed build is what a start reads).
            backend: super::VARIANTS
                .iter()
                .rfind(|v| v.target == crate::llm::runtime::current_target())
                .map_or(super::CPU, |v| v.backend)
                .to_string(),
            threads: std::thread::available_parallelism().map_or(4, |n| n.get().min(8)),
            // A model of several GB is read and uploaded to the device.
            start_timeout: Duration::from_secs(300),
            request_timeout: Duration::from_secs(300),
            log: Arc::new(|l| log::info!(target: "cs_engine::audiocpp", "{l}")),
            prepare: None,
            registry: None,
            temp_dir: None,
        }
    }
}

struct Process {
    child: Child,
    base_url: String,
    pid: Option<u32>,
    /// Backend argument actually running (`cuda`, `vulkan`, `metal`, `cpu`).
    backend: String,
    /// After `child`: dropped once the child is killed.
    _guard: Option<crate::children::Guard>,
}

#[derive(Default)]
struct State {
    proc: Option<Process>,
    starts: u32,
}

pub struct AudiocppServer {
    config: AudiocppConfig,
    // Held for a whole request: this is what serialises them.
    inner: tokio::sync::Mutex<State>,
    tail: Arc<Mutex<VecDeque<String>>>,
    client: reqwest::Client,
    /// Set by [`AudiocppServer::shutdown`]: a start waiting for the
    /// server's health gives up at once instead of holding the lock
    /// shutdown needs.
    stopping: std::sync::atomic::AtomicBool,
    stop_now: tokio::sync::Notify,
    /// Backend actually started with while running; cleared on exit/shutdown.
    live_backend: Mutex<Option<String>>,
}

impl AudiocppServer {
    pub fn new(config: AudiocppConfig) -> Self {
        let client = reqwest::Client::builder()
            // Loopback only: a system proxy must not see the text.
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
            live_backend: Mutex::new(None),
        }
    }

    /// Backend actually running now (`vulkan`, `cuda`, `metal`, `cpu`); `None`
    /// when the server is not running. Does not wait behind an active request.
    pub fn live_backend_now(&self) -> Option<String> {
        self.live_backend.lock().ok().and_then(|g| g.clone())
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
            (self.config.log)("audio.cpp server busy with a request; not waited for");
            return;
        };
        if let Some(mut p) = st.proc.take() {
            let _ = p.child.kill().await;
            (self.config.log)("audio.cpp server stopped");
        }
        if let Ok(mut g) = self.live_backend.lock() {
            *g = None;
        }
        self.stopping.store(false, Ordering::SeqCst);
    }

    async fn ensure_started(&self, st: &mut State, progress: ProgressFn<'_>) -> Result<()> {
        if let Some(p) = st.proc.as_mut() {
            match p.child.try_wait() {
                Ok(None) => return Ok(()),
                _ => {
                    (self.config.log)("audio.cpp server had exited; restarting");
                    st.proc = None;
                    if let Ok(mut g) = self.live_backend.lock() {
                        *g = None;
                    }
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
            "audio.cpp server ready (pid {:?}) in {:.2}s",
            proc.pid,
            started.elapsed().as_secs_f64()
        ));
        st.starts += 1;
        if let Ok(mut g) = self.live_backend.lock() {
            *g = Some(proc.backend.clone());
        }
        st.proc = Some(proc);
        Ok(())
    }

    /// Starts the server on the installed build's backend. A GPU backend
    /// that finds no device makes the server exit at once with upstream's
    /// diagnostic ([`NO_DEVICE`]: the build does not fall back by itself,
    /// `engine::core::init_backend` in 0.9.7 throws); the build is then
    /// recorded as refused on this machine and the server started again on
    /// the CPU backend every build carries. Other failures are returned.
    async fn spawn(&self) -> Result<Process> {
        let runtime = self
            .config
            .server_program
            .parent()
            .map(super::AudiocppRuntime::new);
        let rt = runtime.clone();
        let backend = tokio::task::spawn_blocking(move || {
            rt.and_then(|r| r.start_backend_on(crate::hardware::graphics_key_here()))
        })
        .await
        .map_err(|e| EngineError::Internal(e.to_string()))?
        .unwrap_or_else(|| self.config.backend.clone());
        match self.spawn_on(&backend).await {
            Err(EngineError::SidecarStart(_))
                if backend != super::CPU && self.tail_has(NO_DEVICE) =>
            {
                (self.config.log)(&format!(
                    "audio.cpp: the {backend} backend found no device; recorded, starting on the CPU"
                ));
                if let Some(rt) = runtime {
                    let recorded = tokio::task::spawn_blocking(move || {
                        rt.refuse_installed_on(crate::hardware::graphics_key_here())
                    })
                    .await;
                    if let Ok(Err(e)) = recorded {
                        (self.config.log)(&format!("audio.cpp: refusal not recorded: {e}"));
                    }
                }
                self.spawn_on(super::CPU).await
            }
            other => other,
        }
    }

    async fn spawn_on(&self, backend: &str) -> Result<Process> {
        let cfg = &self.config;
        let port = free_port()?;
        let mut cmd = Command::new(&cfg.server_program);
        cmd.arg("--no-ui")
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args(["--backend", backend])
            .args(["--threads", &cfg.threads.to_string()])
            .arg("--model")
            .arg(&cfg.model)
            .args(["--family", &cfg.family, "--model-id", MODEL_ID])
            .args(["--task", &cfg.task])
            .args(
                cfg.session_options
                    .iter()
                    .flat_map(|(k, v)| ["--session-option".to_string(), format!("{k}={v}")]),
            )
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        // The server looks for its `model_specs` folder beside itself, and
        // the Linux builds for their libraries through the loader path (no
        // `$ORIGIN` run path in them).
        if let Some(dir) = cfg.server_program.parent() {
            cmd.current_dir(dir);
            cmd.envs(crate::zonos::Runtime::new(dir.to_path_buf()).library_env());
        }
        if let Some(t) = &cfg.temp_dir {
            tokio::fs::create_dir_all(t)
                .await
                .map_err(|e| EngineError::io(t, e))?;
            for var in ["TMP", "TEMP", "TMPDIR"] {
                cmd.env(var, t);
            }
        }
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
            (Some(r), Some(pid)) => Some(r.track(cfg.process_kind, pid, true).await),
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
                .get(format!("{base_url}/health"))
                .timeout(Duration::from_secs(2))
                .send();
            // The server listens only once the model is loaded, so the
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
        Ok(Process {
            child,
            base_url,
            pid,
            backend: backend.to_string(),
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

    fn tail_has(&self, s: &str) -> bool {
        self.tail
            .lock()
            .is_ok_and(|t| t.iter().any(|l| l.contains(s)))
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
                "audio.cpp server exited ({status:?}); it will restart on the next request"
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

/// The preset a ready-made voice's profile names (`{"preset": id}`).
fn preset_of(profile: &[u8]) -> Option<String> {
    serde_json::from_slice::<Value>(profile)
        .ok()?
        .get("preset")?
        .as_str()
        .map(str::to_string)
}

/// Where the transcript of a cloned voice's reference is kept: beside the
/// profile, which is the reference audio itself.
pub fn transcript_path(profile: &Path) -> PathBuf {
    profile.with_extension("txt")
}

/// The voice of a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Voice {
    /// One embedded in the model file, by its id.
    Preset(String),
    /// A reference recording, with its transcript when there is one.
    Reference { wav: String, text: Option<String> },
}

/// A path as the server's JSON reader takes it: it refuses escaped
/// backslashes (measured on 0.9.7), and Windows accepts forward slashes.
fn path_text(p: &Path) -> Result<String> {
    p.to_str()
        .map(|s| s.replace('\\', "/"))
        .ok_or_else(|| EngineError::Internal(format!("path is not valid Unicode: {}", p.display())))
}

/// Where an `options.` request field goes: the request's `options` object.
const OPTIONS_PREFIX: &str = "options.";

/// The body of `POST /v1/audio/speech`. `params` are the entry's declared
/// parameters under the server's own field names (`model_params`): a
/// generic field at the top level, a family's own setting, named
/// `options.<name>`, in the `options` object (the server silently ignores
/// it at the top level; measured on 0.9.7).
pub fn speech_body(
    text: &str,
    language: Option<&str>,
    voice: &Voice,
    params: &serde_json::Map<String, Value>,
) -> Value {
    let mut body = json!({
        "model": MODEL_ID,
        "input": text,
        "response_format": "wav",
    });
    match voice {
        Voice::Preset(id) => body["voice"] = json!(id),
        Voice::Reference { wav, text } => {
            body["voice_ref"] = json!(wav);
            if let Some(t) = text {
                body["reference_text"] = json!(t);
            }
        }
    }
    if let Some(l) = language {
        body["language"] = json!(l);
    }
    let mut options = serde_json::Map::new();
    for (k, v) in params {
        match k.strip_prefix(OPTIONS_PREFIX) {
            Some(name) if !name.is_empty() => {
                options.insert(name.to_string(), v.clone());
            }
            _ => body[k.as_str()] = v.clone(),
        }
    }
    if !options.is_empty() {
        body["options"] = Value::Object(options);
    }
    body
}

#[async_trait]
impl TtsEngine for AudiocppServer {
    /// The profile is the reference as a mono 16-bit WAV; nothing is
    /// computed until the voice first speaks. The transcript is kept
    /// beside it for the models that need one.
    async fn create_voice(
        &self,
        req: &CreateVoiceRequest,
        _progress: ProgressFn<'_>,
    ) -> Result<VoiceInfo> {
        let started = Instant::now();
        let text = req.ref_text.trim().to_string();
        if self.config.needs_transcript && text.is_empty() {
            return Err(EngineError::Sidecar {
                kind: "transcript_required".into(),
                message: "This model needs the text of the recording to clone a voice.".into(),
            });
        }
        let (src, dest) = (req.ref_wav.clone(), req.profile_path.clone());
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
        .map_err(|e| EngineError::Internal(e.to_string()))??;
        if !text.is_empty() {
            crate::pyenv::write_atomic(&transcript_path(&req.profile_path), text.as_bytes())
                .await?;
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
        let profile = tokio::fs::read(&req.profile_path)
            .await
            .map_err(|e| EngineError::io(&req.profile_path, e))?;
        let voice = match preset_of(&profile) {
            Some(id) => Voice::Preset(id),
            None => Voice::Reference {
                wav: path_text(&req.profile_path)?,
                text: tokio::fs::read_to_string(transcript_path(&req.profile_path))
                    .await
                    .ok()
                    .filter(|t| !t.trim().is_empty()),
            },
        };
        let body = speech_body(&req.text, req.language.as_deref(), &voice, &req.params);
        let (_, wav, dispatched, elapsed_secs) = self
            .post("/v1/audio/speech", &body, VoiceStage::Generating, progress)
            .await?;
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
            model: self.config.model_id,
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

/// A port free right now on 127.0.0.1. Another program could take it before
/// the server binds it; the start then fails and the next request retries.
fn free_port() -> Result<u16> {
    let l = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|e| EngineError::SidecarStart(format!("no free local port: {e}")))?;
    l.local_addr()
        .map(|a| a.port())
        .map_err(|e| EngineError::SidecarStart(format!("no free local port: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_speech_request_names_the_preset_and_asks_for_wav() {
        let mut params = serde_json::Map::new();
        params.insert("seed".into(), json!(7));
        let b = speech_body(
            "Hello.",
            Some("en"),
            &Voice::Preset("casual_male".into()),
            &params,
        );
        assert_eq!(b["model"], MODEL_ID);
        assert_eq!(b["input"], "Hello.");
        assert_eq!(b["voice"], "casual_male");
        assert_eq!(b["response_format"], "wav");
        assert_eq!(b["language"], "en");
        assert_eq!(b["seed"], 7);
    }

    #[test]
    fn a_family_setting_goes_in_options_and_a_generic_one_on_top() {
        let mut params = serde_json::Map::new();
        params.insert("seed".into(), json!(42));
        params.insert("guidance_scale".into(), json!(0.5));
        params.insert("options.exaggeration".into(), json!(0.7));
        params.insert("options.cfm_steps".into(), json!(10));
        let b = speech_body("Hi.", Some("fr"), &Voice::Preset("a".into()), &params);
        assert_eq!(b["seed"], 42);
        assert_eq!(b["guidance_scale"], 0.5);
        assert_eq!(b["options"], json!({"exaggeration": 0.7, "cfm_steps": 10}));
        assert!(b.get("options.exaggeration").is_none() && b.get("exaggeration").is_none());
        // No family setting: no options object.
        let b = speech_body(
            "Hi.",
            None,
            &Voice::Preset("a".into()),
            &serde_json::Map::new(),
        );
        assert!(b.get("options").is_none());
    }

    #[test]
    fn a_cloned_voice_is_sent_as_its_reference_with_forward_slashes() {
        let wav = path_text(Path::new("C:\\voices\\a b\\voice.wav")).unwrap();
        assert_eq!(wav, "C:/voices/a b/voice.wav");
        let v = Voice::Reference {
            wav,
            text: Some("Hello there.".into()),
        };
        let b = speech_body("Hi.", None, &v, &serde_json::Map::new());
        assert_eq!(b["voice_ref"], "C:/voices/a b/voice.wav");
        assert_eq!(b["reference_text"], "Hello there.");
        assert!(b.get("voice").is_none() && b.get("language").is_none());
    }

    #[test]
    fn a_profile_names_its_preset_or_nothing() {
        assert_eq!(
            preset_of(br#"{"preset":"fr_female"}"#).as_deref(),
            Some("fr_female")
        );
        assert_eq!(preset_of(b"not json"), None);
        assert_eq!(preset_of(br#"{"other":1}"#), None);
    }
}

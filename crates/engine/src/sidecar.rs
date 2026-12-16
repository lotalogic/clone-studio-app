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

//! The OmniVoice sidecar: a long-lived Python process driven over JSON lines
//! (see `protocol`). Started on the first request, model loaded lazily,
//! requests serialised, restarted after a crash, killed on drop.

use crate::error::{EngineError, Result};
use crate::progress::{VoiceProgress, VoiceStage};
use crate::protocol::{self, Message, PROTOCOL_VERSION};
use crate::tts::{
    CreateVoiceRequest, DesignRequest, GenerateInfo, GenerateRequest, ProgressFn, TtsEngine,
    VoiceInfo,
};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc;

/// Lines of sidecar stderr kept to explain a crash.
const STDERR_TAIL: usize = 30;

/// Where inference should run. `Auto` tries CUDA, then MPS, then CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DevicePreference {
    #[default]
    Auto,
    Cuda,
    Mps,
    Cpu,
}

/// Sink for sidecar log lines (its stderr, plus lifecycle notes).
pub type LogSink = Arc<dyn Fn(&str) + Send + Sync>;

/// Async hook run before each start, e.g. to check the Python env and write
/// the server script.
pub type PrepareFn =
    Arc<dyn Fn() -> futures_util::future::BoxFuture<'static, Result<()>> + Send + Sync>;

#[derive(Clone)]
pub struct SidecarConfig {
    /// Interpreter, e.g. `<root>/sidecar/.venv/bin/python`.
    pub program: PathBuf,
    /// Arguments, e.g. `["-I", "<root>/sidecar/server.py"]`.
    pub args: Vec<OsString>,
    /// Extra environment variables.
    pub env: Vec<(OsString, OsString)>,
    /// OmniVoice snapshot directory.
    pub model_dir: PathBuf,
    pub device: DevicePreference,
    /// How long to wait for the `hello` line after spawning.
    pub start_timeout: Duration,
    /// How long `shutdown` waits for a clean exit before killing.
    pub shutdown_timeout: Duration,
    pub log: LogSink,
    pub prepare: Option<PrepareFn>,
    /// Records the sidecar so it cannot outlive the app (`children.rs`).
    /// It needs no watchdog: it exits when its stdin closes.
    pub registry: Option<Arc<crate::children::ChildRegistry>>,
    /// The process kind recorded in the registry and the model named in log
    /// lines: OmniVoice's by default, a manifest model's (`tts_models`).
    pub kind: &'static str,
    pub label: &'static str,
}

impl SidecarConfig {
    pub fn new(program: PathBuf, args: Vec<OsString>, model_dir: PathBuf) -> Self {
        Self {
            program,
            args,
            env: Vec::new(),
            model_dir,
            device: DevicePreference::Auto,
            start_timeout: Duration::from_secs(60),
            shutdown_timeout: Duration::from_secs(5),
            log: Arc::new(|l| log::info!(target: "cs_engine::sidecar", "{l}")),
            prepare: None,
            registry: None,
            kind: "omnivoice-sidecar",
            label: "OmniVoice",
        }
    }
}

/// What `load` reports: the device and dtype actually used, and why other
/// devices were skipped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoadInfo {
    pub device: String,
    pub dtype: String,
    pub sample_rate: u32,
    #[serde(default)]
    pub import_secs: f64,
    pub load_secs: f64,
    #[serde(default)]
    pub warmup_secs: f64,
    #[serde(default)]
    pub fallbacks: Vec<DeviceFailure>,
    #[serde(default)]
    pub torch: Option<String>,
    #[serde(default)]
    pub peak_rss_mb: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceFailure {
    pub device: String,
    pub error: String,
}

enum Incoming {
    Msg(Message),
    /// stdout closed: the process exited or is about to.
    Eof,
}

struct Process {
    child: Child,
    stdin: ChildStdin,
    rx: mpsc::UnboundedReceiver<Incoming>,
    pid: Option<u32>,
    loaded: Option<LoadInfo>,
    /// After `child`: dropped once the child is killed.
    _guard: Option<crate::children::Guard>,
}

#[derive(Debug, Clone, Default)]
struct LiveSidecar {
    device: Option<String>,
    dtype: Option<String>,
}

pub struct Sidecar {
    config: SidecarConfig,
    // A tokio mutex held for a whole request: this is what serialises them.
    inner: tokio::sync::Mutex<State>,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
    last_load: Mutex<Option<LoadInfo>>,
    /// Present only while the sidecar process is running; cleared on exit
    /// or shutdown. Read without waiting behind an active request.
    live: Mutex<Option<LiveSidecar>>,
}

#[derive(Default)]
struct State {
    proc: Option<Process>,
    next_id: u64,
    starts: u32,
}

impl Sidecar {
    pub fn new(config: SidecarConfig) -> Self {
        Self {
            config,
            inner: tokio::sync::Mutex::new(State::default()),
            stderr_tail: Arc::default(),
            last_load: Mutex::new(None),
            live: Mutex::new(None),
        }
    }

    /// Device and timings of the current (or last) model load.
    pub fn load_info(&self) -> Option<LoadInfo> {
        self.last_load.lock().ok().and_then(|g| g.clone())
    }

    /// `(device, dtype)` while the sidecar process is running now; `None`
    /// when not running. Does not wait behind an active request.
    pub fn live_info_now(&self) -> Option<(Option<String>, Option<String>)> {
        self.live
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|l| (l.device.clone(), l.dtype.clone())))
    }

    /// PID of the running sidecar, if any.
    pub async fn pid(&self) -> Option<u32> {
        self.inner.lock().await.proc.as_ref().and_then(|p| p.pid)
    }

    /// How many times a process was started (tests and diagnostics).
    pub async fn starts(&self) -> u32 {
        self.inner.lock().await.starts
    }

    /// Loads the model now if it is not loaded yet.
    pub async fn load(&self, progress: ProgressFn<'_>) -> Result<LoadInfo> {
        let mut st = self.inner.lock().await;
        self.ensure_loaded(&mut st, progress).await
    }

    /// Asks the sidecar to exit, killing it if it does not within the
    /// configured timeout. The next request starts a new one.
    pub async fn shutdown(&self) {
        let mut st = self.inner.lock().await;
        if let Ok(mut g) = self.live.lock() {
            *g = None;
        }
        let Some(p) = st.proc.take() else { return };
        let Process {
            mut child,
            mut stdin,
            _guard,
            ..
        } = p;
        st.next_id += 1;
        let line = protocol::encode_request(st.next_id, "shutdown", &json!({}));
        let _ = stdin.write_all(line.as_bytes()).await;
        let _ = stdin.flush().await;
        // Closed too: a process busy with a request (a separation being
        // cancelled) cannot read the shutdown request, but its reader thread
        // sees the end of input and exits at once, instead of the kill after
        // `shutdown_timeout`.
        drop(stdin);
        if tokio::time::timeout(self.config.shutdown_timeout, child.wait())
            .await
            .is_err()
        {
            let _ = child.kill().await;
        }
        drop(_guard);
    }

    /// Sends one request (starting the process if needed) and waits for its
    /// result. `needs_model` loads the model first when it is not loaded.
    pub async fn call(
        &self,
        op: &str,
        params: Value,
        needs_model: bool,
        progress: ProgressFn<'_>,
    ) -> Result<Value> {
        self.call_timed(op, params, needs_model, progress)
            .await
            .map(|(_, value)| value)
    }

    pub(crate) async fn call_timed(
        &self,
        op: &str,
        params: Value,
        needs_model: bool,
        progress: ProgressFn<'_>,
    ) -> Result<(Instant, Value)> {
        let mut st = self.inner.lock().await;
        if needs_model {
            self.ensure_loaded(&mut st, progress).await?;
        } else {
            self.ensure_started(&mut st, progress).await?;
        }
        self.request(&mut st, op, &params, progress).await
    }

    async fn ensure_loaded(&self, st: &mut State, progress: ProgressFn<'_>) -> Result<LoadInfo> {
        self.ensure_started(st, progress).await?;
        if let Some(info) = st.proc.as_ref().and_then(|p| p.loaded.clone()) {
            return Ok(info);
        }
        progress(VoiceProgress {
            stage: VoiceStage::LoadingModel,
            message: None,
        });
        let params = json!({
            "model_dir": self.config.model_dir,
            "device": self.config.device,
        });
        let (_, v) = self.request(st, "load", &params, progress).await?;
        let info: LoadInfo = serde_json::from_value(v)
            .map_err(|e| EngineError::Protocol(format!("load result: {e}")))?;
        for f in &info.fallbacks {
            (self.config.log)(&format!(
                "{} could not use {}: {}",
                self.config.label, f.device, f.error
            ));
        }
        (self.config.log)(&format!(
            "{} loaded on {} ({}) in {:.1}s",
            self.config.label, info.device, info.dtype, info.load_secs
        ));
        if let Some(p) = st.proc.as_mut() {
            p.loaded = Some(info.clone());
        }
        if let Ok(mut g) = self.last_load.lock() {
            *g = Some(info.clone());
        }
        if let Ok(mut g) = self.live.lock() {
            *g = Some(LiveSidecar {
                device: Some(info.device.clone()),
                dtype: Some(info.dtype.clone()),
            });
        }
        Ok(info)
    }

    async fn ensure_started(&self, st: &mut State, progress: ProgressFn<'_>) -> Result<()> {
        if let Some(p) = st.proc.as_mut() {
            match p.child.try_wait() {
                Ok(None) => return Ok(()),
                _ => {
                    (self.config.log)("voice engine process had exited; restarting");
                    st.proc = None;
                    if let Ok(mut g) = self.live.lock() {
                        *g = None;
                    }
                }
            }
        }
        progress(VoiceProgress {
            stage: VoiceStage::StartingEngine,
            message: None,
        });
        if let Some(prepare) = &self.config.prepare {
            prepare().await?;
        }
        let proc = self.spawn().await?;
        st.starts += 1;
        st.proc = Some(proc);
        if let Ok(mut g) = self.live.lock() {
            *g = Some(LiveSidecar::default());
        }
        Ok(())
    }

    async fn spawn(&self) -> Result<Process> {
        let cfg = &self.config;
        let mut cmd = Command::new(&cfg.program);
        cmd.args(&cfg.args)
            .envs(cfg.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        crate::children::no_window(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| {
            EngineError::SidecarStart(format!("could not run {}: {e}", cfg.program.display()))
        })?;
        let guard = match (&cfg.registry, child.id()) {
            (Some(r), Some(pid)) => Some(r.track(cfg.kind, pid, false).await),
            _ => None,
        };
        let (stdin, stdout, stderr) =
            match (child.stdin.take(), child.stdout.take(), child.stderr.take()) {
                (Some(i), Some(o), Some(e)) => (i, o, e),
                _ => return Err(EngineError::SidecarStart("pipes were not created".into())),
            };

        if let Ok(mut t) = self.stderr_tail.lock() {
            t.clear();
        }
        let tail = self.stderr_tail.clone();
        let log = cfg.log.clone();
        tokio::spawn(async move {
            let mut lines = crate::children::lossy_lines(stderr);
            while let Ok(Some(l)) = lines.next_line().await {
                // tqdm-style output rewrites one line with \r; keep the last.
                let l = l.rsplit('\r').next().unwrap_or(&l).trim_end().to_string();
                if l.is_empty() {
                    continue;
                }
                log(&l);
                if let Ok(mut t) = tail.lock() {
                    if t.len() == STDERR_TAIL {
                        t.pop_front();
                    }
                    t.push_back(l);
                }
            }
        });

        let (tx, mut rx) = mpsc::unbounded_channel();
        let log = cfg.log.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            loop {
                match lines.next_line().await {
                    Ok(Some(l)) => match protocol::decode_line(&l) {
                        None => {}
                        Some(Ok(m)) => {
                            if tx.send(Incoming::Msg(m)).is_err() {
                                return;
                            }
                        }
                        // Should not happen (the server moves fd 1 to stderr),
                        // but a stray line must not kill a working engine.
                        Some(Err(e)) => {
                            log(&format!("ignoring invalid line from voice engine: {e}"))
                        }
                    },
                    Ok(None) | Err(_) => {
                        let _ = tx.send(Incoming::Eof);
                        return;
                    }
                }
            }
        });

        let hello = tokio::time::timeout(cfg.start_timeout, rx.recv()).await;
        let pid = match hello {
            Ok(Some(Incoming::Msg(Message::Hello { protocol, pid, .. }))) => {
                if protocol != PROTOCOL_VERSION {
                    let _ = child.kill().await;
                    return Err(EngineError::SidecarStart(format!(
                        "protocol version {protocol}, expected {PROTOCOL_VERSION}"
                    )));
                }
                pid.or(child.id())
            }
            Ok(Some(Incoming::Msg(other))) => {
                let _ = child.kill().await;
                return Err(EngineError::Protocol(format!(
                    "expected hello, got {other:?}"
                )));
            }
            Ok(Some(Incoming::Eof)) | Ok(None) => {
                let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
                return Err(EngineError::SidecarStart(self.crash_detail()));
            }
            Err(_) => {
                let _ = child.kill().await;
                return Err(EngineError::SidecarStart(format!(
                    "no answer within {}s",
                    cfg.start_timeout.as_secs()
                )));
            }
        };
        Ok(Process {
            child,
            stdin,
            rx,
            pid,
            loaded: None,
            _guard: guard,
        })
    }

    async fn request(
        &self,
        st: &mut State,
        op: &str,
        params: &Value,
        progress: ProgressFn<'_>,
    ) -> Result<(Instant, Value)> {
        st.next_id += 1;
        let id = st.next_id;
        let line = protocol::encode_request(id, op, params);
        let Some(p) = st.proc.as_mut() else {
            return Err(EngineError::Internal("voice engine not started".into()));
        };
        let write = async {
            p.stdin.write_all(line.as_bytes()).await?;
            p.stdin.flush().await
        };
        let dispatched = Instant::now();
        if write.await.is_err() {
            return Err(self.crashed(st).await);
        }
        loop {
            let Some(p) = st.proc.as_mut() else {
                return Err(EngineError::Internal("voice engine vanished".into()));
            };
            match p.rx.recv().await {
                None | Some(Incoming::Eof) => return Err(self.crashed(st).await),
                // Leftovers of a request whose caller gave up (future dropped).
                Some(Incoming::Msg(
                    Message::Progress { id: Some(i), .. }
                    | Message::Result { id: Some(i), .. }
                    | Message::Error { id: Some(i), .. },
                )) if i != id => {}
                Some(Incoming::Msg(Message::Progress { stage, message, .. })) => {
                    match serde_json::from_value::<VoiceStage>(Value::String(stage.clone())) {
                        Ok(stage) => progress(VoiceProgress { stage, message }),
                        Err(_) => (self.config.log)(&format!(
                            "progress {stage}: {}",
                            message.unwrap_or_default()
                        )),
                    }
                }
                Some(Incoming::Msg(Message::Result { result, .. })) => {
                    return Ok((dispatched, result));
                }
                Some(Incoming::Msg(Message::Error { kind, message, .. })) => {
                    return Err(EngineError::Sidecar { kind, message });
                }
                Some(Incoming::Msg(Message::Hello { .. })) => {
                    return Err(EngineError::Protocol("unexpected hello".into()));
                }
            }
        }
    }

    /// Reaps a dead (or hopelessly broken) process and builds the error.
    async fn crashed(&self, st: &mut State) -> EngineError {
        if let Some(mut p) = st.proc.take() {
            let status = match tokio::time::timeout(Duration::from_secs(2), p.child.wait()).await {
                Ok(Ok(s)) => Some(s),
                _ => {
                    let _ = p.child.kill().await;
                    None
                }
            };
            (self.config.log)(&format!(
                "voice engine exited ({status:?}); it will restart on the next request"
            ));
        }
        // Let the stderr task drain the last lines.
        tokio::time::sleep(Duration::from_millis(50)).await;
        EngineError::SidecarCrashed(self.crash_detail())
    }

    fn crash_detail(&self) -> String {
        self.stderr_tail
            .lock()
            .map(|t| {
                t.iter()
                    .rev()
                    .take(5)
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default()
    }
}

#[async_trait]
impl TtsEngine for Sidecar {
    async fn create_voice(
        &self,
        req: &CreateVoiceRequest,
        progress: ProgressFn<'_>,
    ) -> Result<VoiceInfo> {
        let params = json!({
            "ref_audio": req.ref_wav,
            "ref_text": req.ref_text,
            "output": req.profile_path,
        });
        let v = self.call("create_voice", params, true, progress).await?;
        serde_json::from_value(v)
            .map_err(|e| EngineError::Protocol(format!("create_voice result: {e}")))
    }

    async fn generate(
        &self,
        req: &GenerateRequest,
        progress: ProgressFn<'_>,
    ) -> Result<GenerateInfo> {
        let params = json!({
            "text": req.text,
            "language": req.language,
            "voice": req.profile_path,
            "output": req.output_wav,
            "num_step": req.options.num_step,
            "speed": req.options.speed,
            "guidance_scale": req.options.guidance_scale,
        });
        let (dispatched, v) = self.call_timed("generate", params, true, progress).await?;
        let mut info: GenerateInfo = serde_json::from_value(v)
            .map_err(|e| EngineError::Protocol(format!("generate result: {e}")))?;
        info.dispatched_at = Some(dispatched);
        Ok(info)
    }

    async fn design(&self, req: &DesignRequest, progress: ProgressFn<'_>) -> Result<GenerateInfo> {
        let params = json!({
            "text": req.text,
            "language": req.language,
            "instruct": req.instruct,
            "seed": req.seed,
            "output": req.output_wav,
        });
        let v = self.call("design", params, true, progress).await?;
        serde_json::from_value(v).map_err(|e| EngineError::Protocol(format!("design result: {e}")))
    }

    async fn preload(&self, progress: ProgressFn<'_>) -> Result<()> {
        self.load(progress).await.map(|_| ())
    }

    async fn unload(&self) -> Result<()> {
        let mut st = self.inner.lock().await;
        if st.proc.is_none() {
            return Ok(());
        }
        self.request(&mut st, "unload", &json!({}), &|_| {}).await?;
        if let Some(p) = st.proc.as_mut() {
            p.loaded = None;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn fake_script() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fake_sidecar.py")
    }

    fn config(script: PathBuf) -> SidecarConfig {
        let mut c = SidecarConfig::new(
            crate::testutil::PYTHON.into(),
            vec![script.into()],
            "/models/omnivoice".into(),
        );
        c.start_timeout = Duration::from_secs(20);
        c.log = Arc::new(|_| {});
        c
    }

    fn fake() -> Sidecar {
        Sidecar::new(config(fake_script()))
    }

    fn gen_req(text: &str) -> GenerateRequest {
        GenerateRequest {
            text: text.into(),
            language: Some("fr".into()),
            profile_path: "/v/voice.pt".into(),
            output_wav: "/tmp/out.wav".into(),
            options: Default::default(),
            conditions: None,
            params: Default::default(),
        }
    }

    use crate::testutil::alive;

    async fn wait_dead(pid: u32) -> bool {
        for _ in 0..100 {
            if !alive(pid) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    }

    #[tokio::test]
    async fn starts_lazily_loads_once_and_reports_stages() {
        let s = fake();
        assert_eq!(s.pid().await, None);
        let stages = Mutex::new(Vec::new());
        let cb = |p: VoiceProgress| stages.lock().unwrap().push(p.stage);
        let r = s.generate(&gen_req("hello"), &cb).await.unwrap();
        assert_eq!(r.sample_rate, 24000);
        let r2 = s.generate(&gen_req("again"), &cb).await.unwrap();
        assert_eq!(r2.duration_secs, 1.0);
        assert_eq!(s.starts().await, 1);
        let info = s.load_info().unwrap();
        assert_eq!(info.device, "cpu");
        assert_eq!(info.fallbacks.len(), 1);
        let st = stages.lock().unwrap().clone();
        assert_eq!(
            st,
            vec![
                VoiceStage::StartingEngine,
                VoiceStage::LoadingModel,
                VoiceStage::LoadingModel,
                VoiceStage::Generating,
                VoiceStage::Generating,
            ]
        );
        // The fake counts loads: 1 means the second generate reused the model.
        let v = s.call("stats", json!({}), false, &|_| {}).await.unwrap();
        assert_eq!(v["loads"], 1);
    }

    /// The design request carries the seed and the instruct, and the fake
    /// (like the real server, which seeds its generators) answers the same
    /// request with the same audio.
    #[tokio::test]
    async fn design_requests_carry_the_seed() {
        let s = fake();
        let dir = tempfile::tempdir().unwrap();
        let req = |seed: u32, instruct: &str, out: &str| DesignRequest {
            text: "Bonjour.".into(),
            language: "fr".into(),
            instruct: instruct.into(),
            seed,
            output_wav: dir.path().join(out),
        };
        let a = req(7, "female, young adult", "a.wav");
        let info = s.design(&a, &|_| {}).await.unwrap();
        assert_eq!(info.sample_rate, 24000);
        let v = s
            .call("design_args", json!({}), false, &|_| {})
            .await
            .unwrap();
        assert_eq!(
            v["last"],
            json!({"seed": 7, "instruct": "female, young adult", "language": "fr", "text": "Bonjour."})
        );
        s.design(&req(7, "female, young adult", "b.wav"), &|_| {})
            .await
            .unwrap();
        s.design(&req(8, "female, young adult", "c.wav"), &|_| {})
            .await
            .unwrap();
        s.design(&req(7, "male, young adult", "d.wav"), &|_| {})
            .await
            .unwrap();
        let read = |f: &str| std::fs::read(dir.path().join(f)).unwrap();
        assert_eq!(read("a.wav"), read("b.wav"), "same seed, same audio");
        assert_ne!(read("a.wav"), read("c.wav"), "another seed, another voice");
        assert_ne!(read("a.wav"), read("d.wav"), "another spec, another voice");
    }

    #[tokio::test]
    async fn sidecar_errors_are_typed() {
        let s = fake();
        let err = s.generate(&gen_req("fail"), &|_| {}).await.unwrap_err();
        match err {
            EngineError::Sidecar { kind, message } => {
                assert_eq!(kind, "bad_output");
                assert_eq!(message, "requested failure");
            }
            e => panic!("unexpected {e:?}"),
        }
        // The process survives a request error.
        s.generate(&gen_req("ok"), &|_| {}).await.unwrap();
        assert_eq!(s.starts().await, 1);
    }

    #[tokio::test]
    async fn restarts_after_crash() {
        let logs = Arc::new(Mutex::new(Vec::<String>::new()));
        let l2 = logs.clone();
        let mut c = config(fake_script());
        c.log = Arc::new(move |l| l2.lock().unwrap().push(l.to_string()));
        let s = Sidecar::new(c);
        s.generate(&gen_req("ok"), &|_| {}).await.unwrap();
        let pid1 = s.pid().await.unwrap();
        let err = s.generate(&gen_req("crash"), &|_| {}).await.unwrap_err();
        assert!(matches!(err, EngineError::SidecarCrashed(_)), "{err:?}");
        assert!(
            err.to_string().contains("simulated crash"),
            "stderr tail in message: {err}"
        );
        assert_eq!(s.pid().await, None);
        // Next request: new process, model loaded again.
        s.generate(&gen_req("ok"), &|_| {}).await.unwrap();
        let pid2 = s.pid().await.unwrap();
        assert_ne!(pid1, pid2);
        assert_eq!(s.starts().await, 2);
        let v = s.call("stats", json!({}), false, &|_| {}).await.unwrap();
        assert_eq!(v["loads"], 1);
        assert!(
            logs.lock()
                .unwrap()
                .iter()
                .any(|l| l.contains("simulated crash"))
        );
    }

    #[tokio::test]
    async fn tolerates_garbage_on_stdout() {
        let s = fake();
        let r = s.generate(&gen_req("garbage"), &|_| {}).await.unwrap();
        assert_eq!(r.duration_secs, 1.0);
    }

    #[tokio::test]
    async fn ignores_results_of_abandoned_requests() {
        let s = Arc::new(fake());
        s.load(&|_| {}).await.unwrap();
        // Give up on a slow request; its late result must not be taken as
        // the answer to the next one.
        let s2 = s.clone();
        let slow = tokio::spawn(async move { s2.generate(&gen_req("slow"), &|_| {}).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        slow.abort();
        let _ = slow.await;
        let r = s.generate(&gen_req("ok"), &|_| {}).await.unwrap();
        assert_eq!(r.duration_secs, 1.0);
        assert_eq!(s.starts().await, 1);
    }

    #[tokio::test]
    async fn requests_are_serialised() {
        let s = Arc::new(fake());
        s.load(&|_| {}).await.unwrap();
        let mut tasks = Vec::new();
        for i in 0..8 {
            let s = s.clone();
            tasks.push(tokio::spawn(async move {
                s.generate(&gen_req(&format!("t{i}")), &|_| {}).await
            }));
        }
        for t in tasks {
            t.await.unwrap().unwrap();
        }
        let v = s.call("stats", json!({}), false, &|_| {}).await.unwrap();
        assert_eq!(v["max_concurrent"], 1);
    }

    #[tokio::test]
    async fn kills_process_on_drop_and_shutdown() {
        let s = fake();
        s.load(&|_| {}).await.unwrap();
        let pid = s.pid().await.unwrap();
        assert!(alive(pid));
        drop(s);
        assert!(wait_dead(pid).await, "sidecar {pid} survived drop");

        let s = fake();
        s.load(&|_| {}).await.unwrap();
        let pid = s.pid().await.unwrap();
        s.shutdown().await;
        assert!(wait_dead(pid).await);
        assert_eq!(s.pid().await, None);
    }

    #[tokio::test]
    async fn start_failures_are_reported() {
        let mut c = config(fake_script());
        c.program = "/nonexistent/python".into();
        let err = Sidecar::new(c).load(&|_| {}).await.unwrap_err();
        assert!(matches!(err, EngineError::SidecarStart(_)), "{err:?}");

        let mut c = config(fake_script());
        c.env.push(("FAKE_DIE_AT_START".into(), "1".into()));
        let err = Sidecar::new(c).load(&|_| {}).await.unwrap_err();
        assert!(err.to_string().contains("cannot import torch"), "{err}");

        let mut c = config(fake_script());
        c.env.push(("FAKE_SILENT".into(), "1".into()));
        c.start_timeout = Duration::from_millis(500);
        let err = Sidecar::new(c).load(&|_| {}).await.unwrap_err();
        assert!(err.to_string().contains("no answer"), "{err}");
    }

    #[tokio::test]
    async fn prepare_hook_runs_before_each_start() {
        let count = Arc::new(AtomicUsize::new(0));
        let c2 = count.clone();
        let mut c = config(fake_script());
        c.prepare = Some(Arc::new(move || {
            let c2 = c2.clone();
            Box::pin(async move {
                c2.fetch_add(1, Ordering::SeqCst);
                Ok(())
            })
        }));
        let s = Sidecar::new(c);
        s.load(&|_| {}).await.unwrap();
        s.load(&|_| {}).await.unwrap();
        assert_eq!(count.load(Ordering::SeqCst), 1);
        let _ = s.generate(&gen_req("crash"), &|_| {}).await;
        s.load(&|_| {}).await.unwrap();
        assert_eq!(count.load(Ordering::SeqCst), 2);

        let mut c = config(fake_script());
        c.prepare = Some(Arc::new(|| {
            Box::pin(async { Err(EngineError::PythonEnvMissing) })
        }));
        let err = Sidecar::new(c).load(&|_| {}).await.unwrap_err();
        assert!(matches!(err, EngineError::PythonEnvMissing));
    }

    /// The real server script, run by any python3: everything that does not
    /// need torch (handshake, bad requests, exit on stdin close).
    #[tokio::test]
    async fn real_server_script_basics() {
        let tmp = tempfile::tempdir().unwrap();
        let script = tmp.path().join("server.py");
        std::fs::write(&script, crate::pyenv::SERVER_PY).unwrap();
        let mut c = config(script);
        c.model_dir = tmp.path().join("missing");
        let s = Sidecar::new(c);
        let v = s.call("ping", json!({}), false, &|_| {}).await.unwrap();
        assert_eq!(v, json!({}));
        let err = s.call("nope", json!({}), false, &|_| {}).await.unwrap_err();
        assert!(
            matches!(err, EngineError::Sidecar { ref kind, .. } if kind == "bad_request"),
            "{err:?}"
        );
        let err = s.load(&|_| {}).await.unwrap_err();
        assert!(
            matches!(err, EngineError::Sidecar { ref kind, .. } if kind == "model_missing"),
            "{err:?}"
        );
        let err = s.generate(&gen_req("x"), &|_| {}).await.unwrap_err();
        assert!(
            matches!(err, EngineError::Sidecar { ref kind, .. } if kind == "model_missing"),
            "{err:?}"
        );
        let pid = s.pid().await.unwrap();
        // Closing stdin (parent gone) makes the server exit on its own.
        let mut st = s.inner.lock().await;
        let p = st.proc.as_mut().unwrap();
        let placeholder = if cfg!(windows) {
            Command::new("cmd.exe").args(["/d", "/c", "exit 0"]).spawn()
        } else {
            Command::new("true").spawn()
        };
        let mut child = std::mem::replace(&mut p.child, placeholder.unwrap());
        let stdin_owner = st.proc.take().unwrap();
        drop(stdin_owner);
        let status = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
        assert!(status.is_ok(), "server did not exit after stdin closed");
        assert!(wait_dead(pid).await);
    }
}

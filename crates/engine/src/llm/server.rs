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

//! `llama-server` as a managed process, modelled on the ZONOS3-Mini server:
//! started on demand on a free loopback port with a random API key, polled
//! until `GET /health` answers 200 (503 while the model loads), restarted
//! when it died or when another model is wanted, killed on shutdown, unload
//! and drop. It is an OpenAI-compatible server; the agent (`cs-agent`) talks
//! to it, this module only runs it.
//!
//! The key goes through the `LLAMA_API_KEY` environment variable, which the
//! server reads like `--api-key`, so it does not show in `ps`.
//!
//! Flags (from the trial of 2026-11-20): `--jinja` for the models' own chat
//! templates and native tool-call parsing, `-np 1` (one conversation),
//! `-ngl 999 -fa on` (everything on the GPU, flash attention; on Windows
//! `-fa off`, see [`FLASH_ATTENTION`], and only the layers that fit in the
//! GPU's free memory, see [`super::gpu`]), and
//! `--cache-ram 0 --ctx-checkpoints 8`: the default host prompt cache and 32
//! checkpoints cost up to 2.7 GB more. `--offline` keeps it off the network,
//! `--no-webui` drops the built-in chat page.
//!
//! An idle reaper kills the server when no request has been in flight for
//! the idle timeout (default 5 minutes), to give the memory back.

use super::registry::{LlmModel, Sampling};
use crate::error::{EngineError, Result};
use crate::sidecar::LogSink;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::AsyncRead;
use tokio::process::{Child, Command};

const OUTPUT_TAIL: usize = 30;
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Clone)]
pub struct LlmServerConfig {
    pub program: PathBuf,
    /// Extra environment (the library search path).
    pub env: Vec<(OsString, OsString)>,
    /// Longest wait for `/health` to answer 200: loading 7 GB of weights
    /// from a cold disk takes a while.
    pub start_timeout: Duration,
    pub log: LogSink,
    /// Records the server so it cannot outlive the app (`children.rs`).
    pub registry: Option<Arc<crate::children::ChildRegistry>>,
}

impl LlmServerConfig {
    pub fn new(runtime: &super::LlamaRuntime) -> Self {
        Self {
            program: runtime.server_path(),
            env: runtime.library_env(),
            start_timeout: Duration::from_secs(180),
            log: Arc::new(|l| log::info!(target: "cs_engine::llm", "{l}")),
            registry: None,
        }
    }
}

/// Where to reach the running server for one request.
#[derive(Debug, Clone, PartialEq)]
pub struct LlmEndpoint {
    /// e.g. `http://127.0.0.1:53211` (no trailing slash; the OpenAI routes
    /// are under `/v1`).
    pub base_url: String,
    /// Bearer token the server requires.
    pub api_key: String,
    /// The model's id, also its `--alias` (the `model` of requests).
    pub model_id: &'static str,
    pub context_size: u32,
    pub sampling: Sampling,
    /// Seconds this call spent starting the server; `None` when it was
    /// already running.
    pub load_secs: Option<f64>,
}

/// Runtime facts stored when `llama-server` starts (cleared on stop/exit).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmLiveInfo {
    pub model_id: &'static str,
    pub gpu_layers: u32,
    pub offload_note: String,
    pub flash_attention: bool,
}

struct Process {
    child: Child,
    base_url: String,
    api_key: String,
    pid: Option<u32>,
    model: &'static LlmModel,
    generation: u64,
    live: LlmLiveInfo,
    /// After `child`: dropped once the child is killed.
    _guard: Option<crate::children::Guard>,
}

#[derive(Default)]
struct State {
    proc: Option<Process>,
    starts: u32,
    generation: u64,
}

struct Activity {
    in_flight: AtomicUsize,
    last_used: Mutex<Instant>,
}

type IdleFn = Arc<dyn Fn(&'static LlmModel) + Send + Sync>;

struct Shared {
    config: LlmServerConfig,
    inner: tokio::sync::Mutex<State>,
    tail: Arc<Mutex<VecDeque<String>>>,
    client: reqwest::Client,
    activity: Activity,
    idle_timeout: Mutex<Duration>,
    on_idle: Mutex<Option<IdleFn>>,
    live: Mutex<Option<LlmLiveInfo>>,
}

pub struct LlmServer {
    shared: Arc<Shared>,
}

/// Marks a request in flight until dropped: the idle reaper leaves the
/// server alone meanwhile, and the idle clock restarts when it ends.
pub struct InFlight {
    shared: Arc<Shared>,
}

impl Drop for InFlight {
    fn drop(&mut self) {
        if let Ok(mut t) = self.shared.activity.last_used.lock() {
            *t = Instant::now();
        }
        self.shared
            .activity
            .in_flight
            .fetch_sub(1, Ordering::SeqCst);
    }
}

impl LlmServer {
    pub fn new(config: LlmServerConfig) -> Self {
        let client = reqwest::Client::builder()
            // Loopback only: a system proxy must not see the key.
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_default();
        Self {
            shared: Arc::new(Shared {
                config,
                inner: tokio::sync::Mutex::new(State::default()),
                tail: Arc::default(),
                client,
                activity: Activity {
                    in_flight: AtomicUsize::new(0),
                    last_used: Mutex::new(Instant::now()),
                },
                idle_timeout: Mutex::new(DEFAULT_IDLE_TIMEOUT),
                on_idle: Mutex::new(None),
                live: Mutex::new(None),
            }),
        }
    }

    /// Runtime details of the currently loaded `llama-server` without waiting
    /// behind an active start/stop.
    pub fn live_info_now(&self) -> Option<LlmLiveInfo> {
        self.shared.live.lock().ok().and_then(|g| g.clone())
    }

    pub fn set_idle_timeout(&self, d: Duration) {
        if let Ok(mut t) = self.shared.idle_timeout.lock() {
            *t = d;
        }
    }

    /// Called (from the reaper task) after it stopped an idle server.
    pub fn set_on_idle(&self, f: impl Fn(&'static LlmModel) + Send + Sync + 'static) {
        if let Ok(mut o) = self.shared.on_idle.lock() {
            *o = Some(Arc::new(f));
        }
    }

    /// Counts a request in flight until the guard drops. Take it before
    /// [`LlmServer::start`] so the reaper cannot stop the server between
    /// the start and the request.
    pub fn begin_request(&self) -> InFlight {
        self.shared
            .activity
            .in_flight
            .fetch_add(1, Ordering::SeqCst);
        InFlight {
            shared: self.shared.clone(),
        }
    }

    pub async fn pid(&self) -> Option<u32> {
        self.shared
            .inner
            .lock()
            .await
            .proc
            .as_ref()
            .and_then(|p| p.pid)
    }

    pub async fn starts(&self) -> u32 {
        self.shared.inner.lock().await.starts
    }

    /// The model of the server running now (a dead process counts as none).
    pub async fn running_model(&self) -> Option<&'static LlmModel> {
        let mut st = self.shared.inner.lock().await;
        let alive = st
            .proc
            .as_mut()
            .is_some_and(|p| matches!(p.child.try_wait(), Ok(None)));
        if !alive {
            st.proc = None;
            if let Ok(mut g) = self.shared.live.lock() {
                *g = None;
            }
        }
        st.proc.as_ref().map(|p| p.model)
    }

    /// [`LlmServer::running_model`] without waiting: `None` too while a
    /// start or a stop holds the state, since a start keeps it for the
    /// whole load of the model (tens of seconds). For what only describes
    /// the server (lists, settings); a decision that depends on the server
    /// being there waits with `running_model`.
    pub fn running_model_now(&self) -> Option<&'static LlmModel> {
        let mut st = self.shared.inner.try_lock().ok()?;
        let alive = st
            .proc
            .as_mut()
            .is_some_and(|p| matches!(p.child.try_wait(), Ok(None)));
        if !alive {
            st.proc = None;
            if let Ok(mut g) = self.shared.live.lock() {
                *g = None;
            }
        }
        st.proc.as_ref().map(|p| p.model)
    }

    /// Kills the server; returns the model it ran, if one was running.
    pub async fn shutdown(&self) -> Option<&'static LlmModel> {
        let mut st = self.shared.inner.lock().await;
        let p = st.proc.take()?;
        Some(kill(&self.shared, p).await)
    }

    /// Makes sure a server runs `model` from `gguf` and returns where to
    /// reach it. Restarts a dead server or one running another model.
    pub async fn start(&self, model: &'static LlmModel, gguf: &Path) -> Result<LlmEndpoint> {
        let shared = &self.shared;
        let mut st = shared.inner.lock().await;
        if let Some(p) = st.proc.as_mut() {
            let alive = matches!(p.child.try_wait(), Ok(None));
            if alive && p.model.id == model.id {
                return Ok(endpoint(p, model, None));
            }
            if !alive {
                (shared.config.log)("llama-server had exited; restarting");
            }
            if let Some(p) = st.proc.take() {
                kill(shared, p).await;
            }
        }
        let started = Instant::now();
        st.generation += 1;
        let generation = st.generation;
        let proc = spawn(shared, model, gguf, generation).await?;
        let secs = started.elapsed().as_secs_f64();
        (shared.config.log)(&format!(
            "llama-server ready with {} (pid {:?}) in {secs:.2}s",
            model.id, proc.pid
        ));
        st.starts += 1;
        let ep = endpoint(&proc, model, Some(secs));
        if let Ok(mut g) = shared.live.lock() {
            *g = Some(proc.live.clone());
        }
        st.proc = Some(proc);
        if let Ok(mut t) = shared.activity.last_used.lock() {
            *t = Instant::now();
        }
        tokio::spawn(reap_when_idle(shared.clone(), generation));
        Ok(ep)
    }
}

/// Flash attention. Off on Windows: the runtime there is the Vulkan build,
/// where it ran on the CPU (measured 2026-11-27, RX 5700 XT, b12588): a
/// 5,511-token prompt read at 164 tokens/s with it against 1,349 to 1,573
/// without, so the first token of a turn took 36 s. Without it generation is
/// slower (66 against 126 tokens/s), which a spoken answer hides better than
/// a silent half minute. Measured on that one AMD card only. Checked again
/// with Qwen3.5 9B Q4_K_M, all layers on the GPU: an 11k-token prompt at 161
/// tokens/s with it, 467 without; generation 46 against 47 tokens/s.
#[cfg(windows)]
const FLASH_ATTENTION: &str = "off";
#[cfg(not(windows))]
const FLASH_ATTENTION: &str = "on";

fn endpoint(p: &Process, model: &'static LlmModel, load_secs: Option<f64>) -> LlmEndpoint {
    LlmEndpoint {
        base_url: p.base_url.clone(),
        api_key: p.api_key.clone(),
        model_id: model.id,
        context_size: model.context_size,
        sampling: model.sampling,
        load_secs,
    }
}

async fn kill(shared: &Shared, mut p: Process) -> &'static LlmModel {
    let _ = p.child.kill().await;
    if let Ok(mut g) = shared.live.lock() {
        *g = None;
    }
    (shared.config.log)("llama-server stopped");
    p.model
}

/// Stops the server of `generation` once nothing has been in flight for the
/// idle timeout. Ends when that server is gone (stopped, replaced).
async fn reap_when_idle(shared: Arc<Shared>, generation: u64) {
    loop {
        let idle = shared
            .idle_timeout
            .lock()
            .map(|t| *t)
            .unwrap_or(DEFAULT_IDLE_TIMEOUT);
        let tick = (idle / 4).clamp(Duration::from_millis(50), Duration::from_secs(5));
        tokio::time::sleep(tick).await;
        let mut st = shared.inner.lock().await;
        if st.proc.as_ref().is_none_or(|p| p.generation != generation) {
            return;
        }
        let busy = shared.activity.in_flight.load(Ordering::SeqCst) > 0;
        let quiet = shared
            .activity
            .last_used
            .lock()
            .map(|t| t.elapsed() >= idle)
            .unwrap_or(false);
        if busy || !quiet {
            continue;
        }
        if let Some(p) = st.proc.take() {
            let model = kill(&shared, p).await;
            drop(st);
            (shared.config.log)(&format!(
                "llama-server unloaded after {}s idle",
                idle.as_secs()
            ));
            let cb = shared.on_idle.lock().ok().and_then(|o| o.clone());
            if let Some(cb) = cb {
                cb(model);
            }
        }
        return;
    }
}

async fn spawn(
    shared: &Shared,
    model: &'static LlmModel,
    gguf: &Path,
    generation: u64,
) -> Result<Process> {
    let cfg = &shared.config;
    let path = gguf.to_path_buf();
    let offload = tokio::task::spawn_blocking(move || super::gpu::offload_for(&path))
        .await
        .map_err(|e| EngineError::Internal(e.to_string()))?;
    (cfg.log)(&format!("llama-server GPU layers: {}", offload.note));
    let port = free_port()?;
    let api_key = random_token();
    let mut cmd = Command::new(&cfg.program);
    cmd.arg("-m")
        .arg(gguf)
        .args(["--host", "127.0.0.1", "--port", &port.to_string()])
        .args(["--ctx-size", &model.context_size.to_string()])
        .args(["-np", "1", "--jinja", "-fa", FLASH_ATTENTION])
        .args(["-ngl", &offload.layers.to_string()])
        .args(["--cache-ram", "0", "--ctx-checkpoints", "8"])
        .args(["--no-webui", "--offline", "--alias", model.id])
        .envs(cfg.env.iter().map(|(k, v)| (k, v)))
        .env("LLAMA_API_KEY", &api_key)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    no_window(&mut cmd);
    if let Ok(mut t) = shared.tail.lock() {
        t.clear();
    }
    let mut child = cmd.spawn().map_err(|e| {
        EngineError::LlmStart(format!("could not run {}: {e}", cfg.program.display()))
    })?;
    if let Some(out) = child.stdout.take() {
        forward(cfg.log.clone(), shared.tail.clone(), out);
    }
    if let Some(err) = child.stderr.take() {
        forward(cfg.log.clone(), shared.tail.clone(), err);
    }
    let pid = child.id();
    let guard = match (&cfg.registry, pid) {
        (Some(r), Some(pid)) => Some(r.track("llama-server", pid, true).await),
        _ => None,
    };
    let base_url = format!("http://127.0.0.1:{port}");
    let deadline = Instant::now() + cfg.start_timeout;
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let detail = tail_text(&shared.tail);
            return Err(EngineError::LlmStart(if detail.is_empty() {
                format!("llama-server exited ({status})")
            } else {
                detail
            }));
        }
        let health = shared
            .client
            .get(format!("{base_url}/health"))
            .bearer_auth(&api_key)
            .timeout(Duration::from_secs(2))
            .send()
            .await;
        match health {
            Ok(r) if r.status().is_success() => break,
            // 503: still loading the model. Anything else (401: another
            // program with another key) is not ours.
            Ok(r) if r.status().as_u16() != 503 => {
                let _ = child.kill().await;
                return Err(EngineError::LlmStart(format!(
                    "port {port} answered HTTP {} (another program?)",
                    r.status().as_u16()
                )));
            }
            _ => {}
        }
        if Instant::now() > deadline {
            let _ = child.kill().await;
            return Err(EngineError::LlmStart(format!(
                "the model did not load within {}s",
                cfg.start_timeout.as_secs()
            )));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let live = LlmLiveInfo {
        model_id: model.id,
        gpu_layers: offload.layers,
        offload_note: offload.note,
        flash_attention: FLASH_ATTENTION == "on",
    };
    Ok(Process {
        child,
        base_url,
        api_key,
        pid,
        model,
        generation,
        live,
        _guard: guard,
    })
}

fn forward(
    log: LogSink,
    tail: Arc<Mutex<VecDeque<String>>>,
    pipe: impl AsyncRead + Unpin + Send + 'static,
) {
    tokio::spawn(async move {
        let mut lines = crate::children::lossy_lines(pipe);
        while let Ok(Some(l)) = lines.next_line().await {
            let l = l.rsplit('\r').next().unwrap_or(&l).trim_end().to_string();
            if l.is_empty() {
                continue;
            }
            // Per-request and per-shader chatter is kept for crash reports.
            if !l.starts_with("ggml_metal_library_compile_pipeline") && !l.contains("slot ") {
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

fn tail_text(tail: &Mutex<VecDeque<String>>) -> String {
    tail.lock()
        .map(|t| {
            let n = t.len().saturating_sub(5);
            t.iter().skip(n).cloned().collect::<Vec<_>>().join("\n")
        })
        .unwrap_or_default()
}

fn free_port() -> Result<u16> {
    let l = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|e| EngineError::LlmStart(format!("no free local port: {e}")))?;
    l.local_addr()
        .map(|a| a.port())
        .map_err(|e| EngineError::LlmStart(format!("no free local port: {e}")))
}

/// 256 bits from the OS-seeded keys of `RandomState`: keeps other local
/// programs from using the server; not a long-lived secret.
fn random_token() -> String {
    (0..4)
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

use crate::children::no_window;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::llm::registry::LLM_MODELS;
    use crate::testutil::alive;

    pub(crate) fn fake_program() -> PathBuf {
        crate::testutil::fake_program(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fake_llama_server.py"),
        )
    }

    pub(crate) fn fake_config() -> LlmServerConfig {
        // Windows: the fake runs under a batch file; tracking gives the
        // server its job, so Python dies with it.
        let registry = cfg!(windows).then(|| {
            Arc::new(crate::children::ChildRegistry::new(
                std::env::temp_dir().join(format!("cs-llm-test-{}.json", random_token())),
            ))
        });
        LlmServerConfig {
            program: fake_program(),
            env: vec![],
            start_timeout: Duration::from_secs(20),
            log: Arc::new(|_| {}),
            registry,
        }
    }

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
    async fn the_state_is_described_without_waiting_for_a_start() {
        let s = LlmServer::new(fake_config());
        // What `start` holds for the whole load of the model.
        let starting = s.shared.inner.lock().await;
        assert!(s.running_model_now().is_none());
        drop(starting);
        assert!(s.running_model_now().is_none());
    }

    #[tokio::test]
    async fn starts_answers_with_the_key_and_restarts() {
        let s = LlmServer::new(fake_config());
        let gguf = Path::new("/nonexistent/model.gguf");
        let m = &LLM_MODELS[0];
        let ep = s.start(m, gguf).await.unwrap();
        assert!(ep.load_secs.is_some());
        assert_eq!(ep.model_id, m.id);
        assert_eq!(ep.api_key.len(), 64);
        // The fake checks the bearer key on every route.
        let c = reqwest::Client::builder().no_proxy().build().unwrap();
        let ok = c
            .post(format!("{}/v1/chat/completions", ep.base_url))
            .bearer_auth(&ep.api_key)
            .json(&serde_json::json!({"model": m.id, "stream": true, "messages": []}))
            .send()
            .await
            .unwrap();
        assert_eq!(ok.status(), 200);
        let body = ok.text().await.unwrap();
        assert!(body.contains("data: [DONE]"), "{body}");
        let denied = c
            .post(format!("{}/v1/chat/completions", ep.base_url))
            .bearer_auth("wrong")
            .send()
            .await
            .unwrap();
        assert_eq!(denied.status(), 401);
        // Flags reach the server.
        let args: Vec<String> = c
            .get(format!("{}/args", ep.base_url))
            .bearer_auth(&ep.api_key)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        for f in ["--jinja", "--offline", "--no-webui", "--cache-ram", "16384"] {
            assert!(args.iter().any(|a| a == f), "{f} in {args:?}");
        }
        assert!(
            !args.iter().any(|a| a == &ep.api_key),
            "key not on the command line"
        );

        // Same model: reused. Another model: restarted.
        let again = s.start(m, gguf).await.unwrap();
        assert_eq!((again.load_secs, &again.base_url), (None, &ep.base_url));
        let pid = s.pid().await.unwrap();
        let other = s.start(&LLM_MODELS[1], gguf).await.unwrap();
        assert!(other.load_secs.is_some());
        assert!(wait_dead(pid).await);
        assert_eq!(s.running_model().await.unwrap().id, LLM_MODELS[1].id);

        // Killed from outside: restarted on the next start.
        let pid = s.pid().await.unwrap();
        crate::testutil::kill(pid);
        // Until reaped it is a zombie (`kill -0` still succeeds):
        // `running_model` reaps it.
        let mut gone = false;
        for _ in 0..100 {
            if s.running_model().await.is_none() {
                gone = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(gone);
        s.start(m, gguf).await.unwrap();
        assert_eq!(s.starts().await, 3);
        let pid = s.pid().await.unwrap();
        assert_eq!(s.shutdown().await.unwrap().id, m.id);
        assert!(wait_dead(pid).await);
        assert!(s.shutdown().await.is_none());
    }

    #[tokio::test]
    async fn start_failure_reports_the_output() {
        let mut cfg = fake_config();
        cfg.env = vec![("FAKE_DIE_AT_START".into(), "1".into())];
        let s = LlmServer::new(cfg);
        let err = s
            .start(&LLM_MODELS[0], Path::new("/x.gguf"))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, EngineError::LlmStart(m) if m.contains("failed to load model")),
            "{err}"
        );
        let mut cfg = fake_config();
        cfg.program = PathBuf::from("/nonexistent/llama-server");
        let err = LlmServer::new(cfg)
            .start(&LLM_MODELS[0], Path::new("/x.gguf"))
            .await
            .unwrap_err();
        assert!(matches!(err, EngineError::LlmStart(_)));
    }

    #[tokio::test]
    async fn idle_server_is_reaped_unless_busy() {
        let s = LlmServer::new(fake_config());
        s.set_idle_timeout(Duration::from_millis(400));
        let fired = Arc::new(Mutex::new(Vec::new()));
        let f2 = fired.clone();
        s.set_on_idle(move |m| f2.lock().unwrap().push(m.id));
        let busy = s.begin_request();
        s.start(&LLM_MODELS[0], Path::new("/x.gguf")).await.unwrap();
        tokio::time::sleep(Duration::from_millis(900)).await;
        assert!(s.running_model().await.is_some(), "in flight: kept");
        drop(busy);
        let pid = s.pid().await.unwrap();
        tokio::time::sleep(Duration::from_millis(900)).await;
        assert!(s.running_model().await.is_none(), "idle: stopped");
        assert!(wait_dead(pid).await);
        assert_eq!(*fired.lock().unwrap(), vec![LLM_MODELS[0].id]);
    }
}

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

//! Self-tests of a whole assistant turn and of hands-free listening, in the
//! running app (debug builds only; test data only).
//!
//! `CLONE_STUDIO_SELFTEST=turn`: a synthetic utterance (the system's speech
//! synthesiser, written to a WAV, never played) goes the push-to-talk way:
//! the active speech-to-text model, the real Claude Code as the brain, its
//! tool call through the app's private MCP server, and the answer read
//! aloud with a ZONOS3-Mini ready-made voice (the system volume is lowered
//! for the test and restored). Claude Code talks to a fake Messages API
//! served here on 127.0.0.1, which scripts a `list_voices` call and then a
//! short answer, so no request reaches Anthropic and no subscription is
//! used. A second, typed turn is cancelled while the fake API holds its
//! answer: the CLI's process must be gone at once.
//!
//! ```powershell
//! $env:CLONE_STUDIO_DATA_DIR = 'D:\path\to\test-root'
//! $env:CLAUDE_CONFIG_DIR = 'D:\path\to\throwaway-claude-config'   # never ~/.claude
//! $env:CLONE_STUDIO_CLI_TEST_API = 'http://127.0.0.1:47699'
//! $env:CLONE_STUDIO_SELFTEST = 'turn'
//! target\debug\clone-studio.exe
//! ```
//!
//! `CLONE_STUDIO_SELFTEST=turn-codex`: the same two turns through the real
//! Codex (`codex exec`). The fake API speaks OpenAI's Responses API; Codex
//! reaches it through a provider of its own given on the command line
//! (`cs_agent::cli::command::test_config`, debug builds only), with every
//! other destination sent to a dead loopback proxy and the model list read
//! from the copy bundled with Codex. `CODEX_HOME` must be a throwaway
//! folder holding a dummy API-key login (the app requires a signed-in
//! Codex): `cmd /c "echo sk-selftest-not-a-key| codex login --with-api-key"`
//! with that `CODEX_HOME`.
//!
//! ```powershell
//! $env:CODEX_HOME = 'D:\path\to\throwaway-codex-home'   # never ~/.codex
//! $env:CLONE_STUDIO_SELFTEST = 'turn-codex'
//! ```
//!
//! `CLONE_STUDIO_SELFTEST=turn-local`: the same spoken turn with the local
//! model: the llama.cpp runtime and the registry's smaller model (Qwen3.5
//! 9B, 5.7 GB; `CLONE_STUDIO_SELFTEST_LLM=gemma-4-12b-it-q4_k_m` for the
//! default model) installed through the app's install command (downloaded, or
//! linked from `CLONE_STUDIO_LLM_MODEL_DIR` when it holds the file), the
//! provider set to `local`, the memory-fit verdict logged, then the prompt
//! cache's warm-up (`llm_warm.rs`) from an unloaded model, and the same
//! first spoken request three ways, each from a new conversation: after the
//! warm-up, cold (model unloaded, no warm-up: the cost after the idle
//! unload), and sent while a warm-up runs (`SUMMARY` lines: first token,
//! first audio, cached tokens). The first one (which
//! must call `list_voices` and be read aloud with a ZONOS3-Mini voice), two
//! more spoken requests (their first token shows the prompt prefix reused), both
//! servers' memory (working sets, GPU memory from the performance
//! counters), one plain request for llama-server's own speeds, a typed turn
//! cancelled while the model writes (its slot must go idle), and the idle
//! unload with a 30 s timeout. Check afterwards that no `llama-server.exe`
//! or `zonos3-server.exe` of the test outlives the app.
//!
//! ```powershell
//! $env:CLONE_STUDIO_DATA_DIR = 'D:\path\to\test-root'
//! $env:CLONE_STUDIO_LLM_MODEL_DIR = 'D:\folder\holding\the\gguf'   # optional
//! $env:CLONE_STUDIO_SELFTEST_LLM = 'gemma-4-12b-it-q4_k_m'         # optional
//! $env:CLONE_STUDIO_SELFTEST = 'turn-local'
//! ```
//!
//! `CLONE_STUDIO_SELFTEST=handsfree`: hands-free listening on the default
//! microphone in the `speakers` interruption mode (echo cancellation), a
//! short test sound played meanwhile, then off; the listener's own summary
//! line (chunks, speech detector frames, the canceller's ERLE and delay)
//! is in the log. The microphone may hear nothing.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

use crate::assistant::{self, Assistant, Outcome};
use crate::commands;
use crate::state::AppState;

type Res = std::result::Result<(), String>;

/// What the fake API saw and did, for the checks and the log.
#[derive(Default)]
struct Script {
    requests: Vec<String>,
    /// The `list_voices` result Claude Code sent back.
    tool_result: Option<String>,
}

struct Fake {
    script: Mutex<Script>,
    /// A request asked to wait arrived (the cancellation check).
    held: Notify,
}

/// Which vendor CLI the turn self-test drives.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Cli {
    Claude,
    Codex,
}

impl Cli {
    /// Its process image, its config-home variable and the user's own
    /// folder that variable must never name.
    fn image(self) -> &'static str {
        match self {
            Cli::Claude => "claude.exe",
            Cli::Codex => "codex.exe",
        }
    }

    fn config_var(self) -> &'static str {
        match self {
            Cli::Claude => "CLAUDE_CONFIG_DIR",
            Cli::Codex => "CODEX_HOME",
        }
    }

    fn user_folder(self) -> &'static str {
        match self {
            Cli::Claude => ".claude",
            Cli::Codex => ".codex",
        }
    }
}

pub(crate) async fn run_turn(app: &AppHandle, cli: Cli) -> Res {
    let url = crate::selftest::env("CLONE_STUDIO_CLI_TEST_API")
        .ok_or("set CLONE_STUDIO_CLI_TEST_API=http://127.0.0.1:<port>")?;
    let port: u16 = url
        .strip_prefix("http://127.0.0.1:")
        .and_then(|p| p.parse().ok())
        .ok_or("CLONE_STUDIO_CLI_TEST_API must be http://127.0.0.1:<port>")?;
    let var = cli.config_var();
    let config = crate::selftest::env(var).ok_or_else(|| {
        format!(
            "set {var} to a throwaway folder (never the user's ~/{})",
            cli.user_folder()
        )
    })?;
    let home = cs_agent::cli::platform::user_home().unwrap_or_default();
    let same = |a: &std::path::Path, b: &std::path::Path| {
        let canon = |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.into());
        canon(a)
            .to_string_lossy()
            .eq_ignore_ascii_case(&canon(b).to_string_lossy())
    };
    if same(std::path::Path::new(&config), &home.join(cli.user_folder())) {
        return Err(format!("{var} is the user's own {cli:?} configuration"));
    }
    let fake = Arc::new(Fake {
        script: Mutex::new(Script::default()),
        held: Notify::new(),
    });
    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .map_err(|e| format!("fake API on port {port}: {e}"))?;
    let served = fake.clone();
    tauri::async_runtime::spawn(async move {
        while let Ok((sock, _)) = listener.accept().await {
            let f = served.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = Box::pin(serve(sock, &f)).await {
                    log::warn!("selftest: fake API: {e}");
                }
            });
        }
    });

    let voice = crate::selftest::zonos_voice(app).await?;
    let mut patch = serde_json::Map::new();
    let brain = match cli {
        Cli::Claude => [
            ("assistant.provider", json!("claude-cli")),
            ("assistant.claude-cli.model", json!("haiku")),
            ("assistant.claude-cli.effort", json!("low")),
        ],
        Cli::Codex => [
            ("assistant.provider", json!("codex-cli")),
            ("assistant.codex-cli.model", json!("gpt-6-luna")),
            ("assistant.codex-cli.effort", json!("low")),
        ],
    };
    for (k, v) in brain.into_iter().chain([
        ("assistant.web", json!(false)),
        ("assistant.greeting", json!(false)),
        ("assistant.voice", json!(voice)),
        ("assistant.language", json!("en")),
    ]) {
        patch.insert(k.into(), v);
    }
    crate::settings_api::patch_user(app, patch)
        .await
        .map_err(|e| format!("settings: {e}"))?;
    skip_first_run(app).await?;

    let clip = utterance("Which voices do I have?").await?;
    let volume = quiet(app).await?;
    let result = turns(app, clip, &fake, cli).await;
    // The test root must not keep the CLI as its brain: a later launch
    // without the fake API would use the machine's own sign-in.
    let mut back = serde_json::Map::new();
    back.insert("assistant.provider".into(), json!("local"));
    if let Err(e) = crate::settings_api::patch_user(app, back).await {
        // The document refuses `local` without a local model installed; the
        // test root still must not keep the CLI, so the field is set as is.
        let forced = commands::update_settings(&app.state::<AppState>(), |s| {
            s.assistant_provider = cs_agent::ProviderKind::Local;
        })
        .await;
        log::info!("selftest: brain set back to local directly ({e}): {forced:?}");
    }
    let restored = unquiet(app, volume).await;
    log::info!("selftest: system volume restored to {restored:?} (was {volume})");
    for r in &fake
        .script
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .requests
    {
        log::info!("selftest: fake API saw {r}");
    }
    result
}

/// A fresh test root's first run is not done: once the stage page connects
/// (a few seconds after launch) it opens the brain chooser and the owner's
/// steps, whose spoken prompts hold the turn slot and answer the utterance
/// in code ("Which provider would you like to use?"). The test marks them
/// done; a chooser already open is cancelled.
async fn skip_first_run(app: &AppHandle) -> Res {
    commands::update_settings(&app.state::<AppState>(), |s| {
        s.init.brain = true;
        s.init.name = true;
        s.init.voice = true;
        // Without it the owner's steps stay due (`InitFlags::owner_pending`)
        // and a stage that connects late opens them in the middle of a turn.
        s.init.enrolment = true;
        s.init.enrolment_skipped = true;
        s.init.enrolment_offered = true;
        s.init.replay = false;
    })
    .await
    .map_err(|e| format!("settings: {e}"))?;
    if let Some(h) = app.try_state::<crate::stage::StageHost>()
        && h.workflows.active().await
    {
        let r = h.workflows.cancel(None).await.map(|_| ());
        log::info!("selftest: the stage's running workflow cancelled: {r:?}");
    }
    Ok(())
}

/// The user's words through the system's speech synthesiser, as a clip.
async fn utterance(text: &str) -> Result<cs_audio::Clip, String> {
    let wav =
        std::env::temp_dir().join(format!("cs-selftest-utterance-{}.wav", std::process::id()));
    synth(&wav, text).await?;
    let clip = cs_audio::Clip::load_wav(&wav).map_err(|e| e.to_string());
    let _ = std::fs::remove_file(&wav);
    let clip = clip?;
    log::info!(
        "selftest: utterance {:?} synthesised, {:.2} s",
        text,
        clip.duration_secs()
    );
    Ok(clip)
}

async fn turns(app: &AppHandle, clip: cs_audio::Clip, fake: &Fake, cli: Cli) -> Res {
    let pids = || cli_pids(cli.image());
    let before = pids();
    // A prompt the stage says at launch (the cancelled chooser's "Cancelled.")
    // holds the turn slot for a moment.
    let waited = Instant::now();
    let turn = loop {
        let t = Instant::now();
        match assistant::clip_turn(app, clip.clone()).await {
            Err(e) if e.to_string().contains("busy") && waited.elapsed().as_secs() < 30 => {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            r => break r.map(|turn| (turn, t)),
        }
    };
    let (turn, t) = turn.map_err(|e| format!("voice turn: {e}"))?;
    let total = t.elapsed().as_secs_f64();
    log::info!(
        "selftest: voice turn {:?} in {total:.1} s: heard {:?}, answer {:?}, tools {:?}, \
         transcribed in {:?} s, first token {:?} s, speech {:?}",
        turn.outcome,
        turn.user_text,
        turn.answer,
        turn.tool_calls
            .iter()
            .map(|c| format!("{} ok={:?}", c.name, c.ok))
            .collect::<Vec<_>>(),
        turn.timings.transcribe_secs,
        turn.timings.first_token_secs,
        turn.timings.speech,
    );
    if turn.outcome != Outcome::Complete {
        return Err(format!(
            "the voice turn ended {:?}: {:?}",
            turn.outcome, turn.error
        ));
    }
    let heard = turn.user_text.to_lowercase();
    if !heard.contains("voice") {
        return Err(format!("the transcript is {:?}", turn.user_text));
    }
    if !turn
        .tool_calls
        .iter()
        .any(|c| c.name.ends_with("list_voices") && c.ok == Some(true))
    {
        return Err("no successful list_voices call in the turn".into());
    }
    let (result, model_requests) = {
        let s = fake.script.lock().unwrap_or_else(|e| e.into_inner());
        let n = s
            .requests
            .iter()
            .filter(|r| r.contains("/v1/messages") || r.contains("/v1/responses"))
            .count();
        (s.tool_result.clone(), n)
    };
    // The run is trusted only if the CLI's model requests reached the fake.
    if model_requests < 2 {
        return Err(format!(
            "the fake API saw {model_requests} model requests: the CLI may have gone elsewhere"
        ));
    }
    let result = result.ok_or("the fake API got no tool result")?;
    log::info!(
        "selftest: list_voices reached the model through the private MCP ({} bytes)",
        result.len()
    );
    if !turn.answer.contains("one voice") {
        return Err(format!("unexpected answer {:?}", turn.answer));
    }
    if turn.spoken_with.is_none() {
        return Err("the answer was not spoken".into());
    }
    let left: Vec<u32> = pids().difference(&before).copied().collect();
    if !left.is_empty() {
        return Err(format!("the CLI still runs after its turn: {left:?}"));
    }

    // A turn cancelled while the CLI waits for the API.
    let before = pids();
    let typed = app.clone();
    let running = tauri::async_runtime::spawn(async move {
        let a = typed.state::<Assistant>();
        assistant::send_assistant_text(typed.clone(), a, "Please take your time.".into()).await
    });
    tokio::time::timeout(Duration::from_secs(60), fake.held.notified())
        .await
        .map_err(|_| "the held request never reached the fake API")?;
    let during: Vec<u32> = pids().difference(&before).copied().collect();
    if during.is_empty() {
        return Err("no CLI process during the held turn".into());
    }
    let t = Instant::now();
    let a = app.state::<Assistant>();
    assistant::cancel_assistant_turn(app.clone(), app.state::<AppState>(), a)
        .await
        .map_err(|e| e.to_string())?;
    let turn = tokio::time::timeout(Duration::from_secs(15), running)
        .await
        .map_err(|_| "the cancelled turn did not end")?
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let ended = t.elapsed();
    let mut gone = Duration::ZERO;
    while !pids().is_disjoint(&during.iter().copied().collect()) {
        if t.elapsed() > Duration::from_secs(5) {
            return Err(format!("the CLI survived the cancel: {during:?}"));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        gone = t.elapsed();
    }
    log::info!(
        "selftest: cancelled turn ended {:?} in {:.2} s; its CLI processes {during:?} gone after {:.2} s",
        turn.outcome,
        ended.as_secs_f64(),
        gone.max(ended).as_secs_f64(),
    );
    if turn.outcome != Outcome::Cancelled {
        return Err(format!("the held turn ended {:?}", turn.outcome));
    }
    Ok(())
}

// ---------------------------------------------------------------- local model

/// The registry model the local turn runs unless
/// `CLONE_STUDIO_SELFTEST_LLM` names another: the smaller entry.
const LOCAL_MODEL: &str = "qwen3.5-9b-q4_k_m";
const LOCAL_MODEL_VAR: &str = "CLONE_STUDIO_SELFTEST_LLM";
/// Spoken requests after the first one: their first token shows whether
/// llama-server reused the prompt's prefix (system prompt and tool schemas).
const FOLLOW_UPS: [&str; 2] = ["How many voices do I have?", "Which voices can I use?"];
/// The idle unload is checked with this timeout instead of the app's 5 min.
const LOCAL_IDLE: Duration = Duration::from_secs(30);

pub(crate) async fn run_turn_local(app: &AppHandle) -> Res {
    let s = || app.state::<AppState>();
    if let (Ok(roaming), Ok(local)) = (app.path().app_data_dir(), app.path().app_local_data_dir()) {
        let real = crate::data_home::peek(&roaming, &local);
        let canon = |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.into());
        if canon(s().engine.root()) == canon(&real) {
            return Err("the local turn test needs a test data root".into());
        }
    }
    let id = crate::selftest::env(LOCAL_MODEL_VAR).unwrap_or_else(|| LOCAL_MODEL.into());
    let model = cs_engine::llm::llm_model(&id)
        .ok_or_else(|| format!("{LOCAL_MODEL_VAR}: no registry entry {id:?}"))?;
    let voice = crate::selftest::zonos_voice(app).await?;

    let t = Instant::now();
    let linked = crate::selftest::env(cs_engine::llm::LLM_MODEL_DIR_VAR).is_some();
    assistant::install_llm_model(app.clone(), s(), model.id.into())
        .await
        .map_err(|e| format!("install_llm_model: {e}"))?;
    let rt = s().engine.llm_runtime_status().await;
    log::info!(
        "selftest: runtime {:?} ({:?} bytes) and {} ({} bytes, {}) installed in {:.1} s",
        rt.build,
        rt.bytes,
        model.id,
        model.file.size,
        if linked {
            "linked from the development folder"
        } else {
            "downloaded"
        },
        t.elapsed().as_secs_f64()
    );

    // The launch's warm-up (after the greeting's path) first, so it does not
    // cancel the test's own ones later.
    let t = Instant::now();
    while !crate::llm_warm::scheduled_once(app) && t.elapsed() < Duration::from_secs(60) {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let launch = crate::llm_warm::finished(app).await;
    log::info!(
        "selftest: the launch's warm-up ended {:?}",
        launch.map(|d| (d.secs, d.result))
    );

    let mut patch = serde_json::Map::new();
    for (k, v) in [
        ("assistant.provider", json!("local")),
        ("assistant.local.model", json!(model.id)),
        ("assistant.web", json!(false)),
        ("assistant.greeting", json!(false)),
        ("assistant.voice", json!(voice)),
        ("assistant.language", json!("en")),
        // Later launches of the test root keep the room's microphone closed.
        ("handsFree.atLaunch", json!(false)),
    ] {
        patch.insert(k.into(), v);
    }
    crate::settings_api::patch_user(app, patch)
        .await
        .map_err(|e| format!("settings: {e}"))?;
    skip_first_run(app).await?;

    // The rule the engine applies before the load (`llm/memory.rs`).
    let available = s()
        .engine
        .available_for_llm()
        .await
        .map_err(|e| e.to_string())?;
    log::info!(
        "selftest: memory fit {:?}: {:.2} GB needed (registry figure), {:?} GB available \
         (with what the load frees), {:?} GB total",
        cs_engine::llm::memory::judge(model.approx_memory_bytes, available),
        model.approx_memory_bytes as f64 / 1e9,
        available.map(|a| a as f64 / 1e9),
        cs_engine::llm::memory::total_bytes().map(|a| a as f64 / 1e9),
    );
    s().engine.set_llm_idle_timeout(LOCAL_IDLE);

    let clip = utterance("Which voices do I have?").await?;
    let mut follow_ups = Vec::new();
    for text in FOLLOW_UPS {
        follow_ups.push(utterance(text).await?);
    }
    // The stage may have connected since, and opened the owner's steps
    // before it saw the flags: those are cancelled again.
    tokio::time::sleep(Duration::from_secs(3)).await;
    if let Some(h) = app.try_state::<crate::stage::StageHost>()
        && h.workflows.active().await
    {
        let r = h.workflows.cancel(None).await.map(|_| ());
        log::info!("selftest: a workflow the stage opened was cancelled: {r:?}");
    }
    // The turns are fed synthetic clips: the room's microphone is closed, as
    // a press would, and a turn it started meanwhile is cancelled
    // (2026-11-27: speech in the room started turns of its own, which
    // interrupted the test's or held the slot while the model loaded).
    let hf = crate::handsfree::pause_by_user(app).await;
    let heard = assistant::slot_busy(app);
    if heard {
        assistant::cancel_assistant_turn(
            app.clone(),
            app.state::<AppState>(),
            app.state::<Assistant>(),
        )
        .await
        .map_err(|e| e.to_string())?;
    }
    log::info!(
        "selftest: hands-free paused for the test: mic open {}; a turn it started cancelled: {heard}",
        hf.mic_open
    );
    let volume = quiet(app).await?;
    let result = local_turns(app, clip, follow_ups).await;
    let restored = unquiet(app, volume).await;
    log::info!("selftest: system volume restored to {restored:?} (was {volume})");
    result
}

async fn local_turns(
    app: &AppHandle,
    clip: cs_audio::Clip,
    follow_ups: Vec<cs_audio::Clip>,
) -> Res {
    let engine = app.state::<AppState>().engine.clone();
    let llama_before = cli_pids("llama-server.exe");

    // 1. A warm-up from an unloaded model (the one the brain switch's effect
    // or the launch sends; theirs ran with the settings before the test's
    // patch), then the first request after it.
    let switched = crate::llm_warm::finished(app).await;
    log::info!(
        "selftest: the brain switch's warm-up ended {:?}",
        switched.map(|d| (d.secs, d.result))
    );
    fresh_start(app).await?;
    let mut warm = None;
    for _ in 0..5 {
        crate::llm_warm::schedule(app, crate::llm_warm::Why::Selftest);
        warm = crate::llm_warm::finished(app).await;
        // A prompt the stage says holds the turn slot for a moment.
        let busy = crate::llm_warm::Ended::Skipped(crate::llm_warm::Skip::TurnRunning);
        if !warm
            .as_ref()
            .is_some_and(|d| d.result.as_ref().err() == Some(&busy))
        {
            break;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    let warm = warm.ok_or("no warm-up ran")?;
    let warm_report = warm
        .result
        .clone()
        .map_err(|e| format!("the warm-up did not complete: {e:?}"))?;
    log::info!(
        "selftest: SUMMARY warm-up (model load included): {:.1} s in all, model load {:?} s, \
         request {:.1} s, usage {:?}",
        warm.secs,
        warm_report.load_secs,
        warm_report.request_secs,
        warm_report.usage,
    );
    let turn = local_turn(app, &clip, "first request after the warm-up").await?;
    let displayed = turn.tool_calls.iter().any(|c| {
        ["ui_show", "ui_patch", "show_sources", "show_view"]
            .iter()
            .any(|d| c.name.ends_with(d))
            && c.ok == Some(true)
    });
    if !turn
        .tool_calls
        .iter()
        .any(|c| c.name.ends_with("list_voices") && c.ok == Some(true))
    {
        return Err("no successful list_voices call in the turn".into());
    }
    // Once a scene is shown the rest of the turn is shown, not read
    // (`cs_agent::display`), unless its first sentence is short.
    if turn.spoken_with.is_none() {
        if !displayed {
            return Err("the answer was not spoken".into());
        }
        log::info!("selftest: the answer was shown on the stage and not read (the display rule)");
    }

    // Both servers resident at once (the LLM coexists with ZONOS3-Mini).
    let llama: Vec<u32> = cli_pids("llama-server.exe")
        .difference(&llama_before)
        .copied()
        .collect();
    let zonos = engine.zonos().pid().await;
    let (Some(&llama_pid), Some(zonos_pid)) = (llama.first(), zonos) else {
        return Err(format!(
            "after the turn: llama-server {llama:?}, zonos3-server {zonos:?}"
        ));
    };
    let gpu = gpu_memory(&[llama_pid, zonos_pid, std::process::id()]).await;
    let ws = |p| cs_engine::llm::memory::resident_bytes(p).map(|b| b as f64 / 1e9);
    log::info!(
        "selftest: resident together: llama-server {llama_pid} (working set {:?} GB), \
         zonos3-server {zonos_pid} ({:?} GB), the app ({:?} GB); GPU memory (dedicated, shared) MB {gpu:?}",
        ws(llama_pid),
        ws(zonos_pid),
        ws(std::process::id()),
    );

    // 2. The same first request cold: a new conversation, the model unloaded
    // (as after the idle unload), no warm-up: the load and the whole prompt.
    fresh_start(app).await?;
    local_turn(app, &clip, "first request cold (reload, no warm-up)").await?;

    // 3. A request arriving in the middle of a warm-up: it queues behind it
    // in llama-server and finds the prefix read.
    fresh_start(app).await?;
    let mid = Duration::from_secs_f64((warm.secs * 0.4).clamp(5.0, 60.0));
    crate::llm_warm::schedule(app, crate::llm_warm::Why::Selftest);
    tokio::time::sleep(mid).await;
    log::info!(
        "selftest: a request {:.0} s into a warm-up (still running: {})",
        mid.as_secs_f64(),
        engine.llm_loaded().await
    );
    local_turn(app, &clip, "first request sent during a warm-up").await?;
    let during = crate::llm_warm::finished(app).await;
    log::info!(
        "selftest: the warm-up the request came during ended {:?}",
        during.map(|d| (d.secs, d.result))
    );

    // Later requests: the same system prompt and tools lead the prompt, so
    // their first token shows the prefix reuse (or its absence).
    for (i, clip) in follow_ups.into_iter().enumerate() {
        // The previous answer's last sound may still hold the turn slot.
        let waited = Instant::now();
        let (turn, t) = loop {
            let t = Instant::now();
            match assistant::clip_turn(app, clip.clone()).await {
                Err(e) if e.to_string().contains("busy") && waited.elapsed().as_secs() < 30 => {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                r => break (r.map_err(|e| format!("follow-up turn {}: {e}", i + 2))?, t),
            }
        };
        log::info!(
            "selftest: local voice turn {} {:?} in {:.1} s: heard {:?}, answer {:?}, tools {:?}, \
             usage {:?}, timings {:?}",
            i + 2,
            turn.outcome,
            t.elapsed().as_secs_f64(),
            turn.user_text,
            turn.answer,
            turn.tool_calls
                .iter()
                .map(|c| format!("{} ok={:?}", c.name, c.ok))
                .collect::<Vec<_>>(),
            turn.usage,
            turn.timings,
        );
    }

    throughput(&engine).await?;

    // A typed turn cancelled while the model writes a long answer.
    let typed = app.clone();
    let running = tauri::async_runtime::spawn(async move {
        let a = typed.state::<Assistant>();
        assistant::send_assistant_text(
            typed.clone(),
            a,
            "Tell me a long story about a train, at least five hundred words.".into(),
        )
        .await
    });
    tokio::time::sleep(Duration::from_secs(4)).await;
    let t = Instant::now();
    assistant::cancel_assistant_turn(
        app.clone(),
        app.state::<AppState>(),
        app.state::<Assistant>(),
    )
    .await
    .map_err(|e| e.to_string())?;
    let turn = tokio::time::timeout(Duration::from_secs(15), running)
        .await
        .map_err(|_| "the cancelled turn did not end")?
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let ended = t.elapsed().as_secs_f64();
    let idle = slot_idle_after(&engine, t).await;
    log::info!(
        "selftest: cancelled turn ended {:?} in {ended:.2} s (answer so far {} chars); \
         the server's slot idle after {idle:?} s; llama-server still loaded: {}",
        turn.outcome,
        turn.answer.len(),
        engine.llm_loaded().await,
    );
    if turn.outcome != Outcome::Cancelled {
        return Err(format!("the long turn ended {:?}", turn.outcome));
    }
    if idle.is_none() {
        return Err("llama-server kept generating after the cancel".into());
    }

    // The idle unload, ZONOS3-Mini left loaded.
    let llama_pid = engine
        .llm_pid()
        .await
        .ok_or("no llama-server before the idle unload")?;
    let t = Instant::now();
    while engine.llm_loaded().await {
        if t.elapsed() > LOCAL_IDLE + Duration::from_secs(30) {
            return Err("the language model was not unloaded when idle".into());
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let gone = cli_pids("llama-server.exe").contains(&llama_pid);
    log::info!(
        "selftest: language model unloaded {:.1} s after the last request (idle timeout {} s); \
         its process still listed: {gone}; zonos3-server still running: {:?}",
        t.elapsed().as_secs_f64(),
        LOCAL_IDLE.as_secs(),
        engine.zonos().pid().await,
    );
    if gone {
        return Err("llama-server survived the idle unload".into());
    }
    Ok(())
}

/// One spoken turn with the local model, logged with its timeline as a
/// `SUMMARY` line; an error unless it completed.
async fn local_turn(
    app: &AppHandle,
    clip: &cs_audio::Clip,
    label: &str,
) -> Result<assistant::TurnDto, String> {
    // The previous answer's last sound may still hold the turn slot.
    let waited = Instant::now();
    let (turn, t) = loop {
        let t = Instant::now();
        match assistant::clip_turn(app, clip.clone()).await {
            Err(e) if e.to_string().contains("busy") && waited.elapsed().as_secs() < 30 => {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            r => break (r.map_err(|e| format!("{label}: {e}"))?, t),
        }
    };
    log::info!(
        "selftest: {label}: {:?} in {:.1} s: heard {:?}, answer {:?}, tools {:?}, model {}, \
         usage {:?}, timings {:?}",
        turn.outcome,
        t.elapsed().as_secs_f64(),
        turn.user_text,
        turn.answer,
        turn.tool_calls
            .iter()
            .map(|c| format!("{} ok={:?}", c.name, c.ok))
            .collect::<Vec<_>>(),
        turn.model,
        turn.usage,
        turn.timings,
    );
    let tl = turn.timings.timeline.clone().unwrap_or_default();
    let after_request = tl.first_token_secs.zip(tl.request_secs).map(|(f, r)| f - r);
    log::info!(
        "selftest: SUMMARY {label}: speech-to-text {:?} s, request sent at {:?} s, first token \
         {:?} s after it ({:?} s into the turn), first audio at {:?} s, model load {:.1} s; \
         usage over {} requests {:?}",
        tl.stt_secs,
        tl.request_secs,
        after_request,
        tl.first_token_secs,
        tl.first_audio_secs,
        turn.timings.model_load_secs,
        tl.requests,
        turn.usage,
    );
    if turn.outcome != Outcome::Complete {
        return Err(format!(
            "{label}: the turn ended {:?}: {:?}",
            turn.outcome, turn.error
        ));
    }
    Ok(turn)
}

/// A new conversation and the language model unloaded, as after the idle
/// unload; no warm-up running.
async fn fresh_start(app: &AppHandle) -> Res {
    crate::llm_warm::cancel(app);
    assistant::new_assistant_conversation(
        app.clone(),
        app.state::<AppState>(),
        app.state::<Assistant>(),
    )
    .await
    .map_err(|e| e.to_string())?;
    let engine = app.state::<AppState>().engine.clone();
    engine.unload_llm(cs_engine::UnloadReason::Requested).await;
    if engine.llm_loaded().await {
        return Err("the language model is still loaded".into());
    }
    Ok(())
}

/// One plain request to the running server: prompt and generation speeds as
/// llama-server reports them.
async fn throughput(engine: &cs_engine::Engine) -> Res {
    let session = engine.llm_session().await.map_err(|e| e.to_string())?;
    let ep = session.endpoint.clone();
    let body = json!({
        "model": ep.model_id,
        "messages": [{"role": "user", "content":
            "Count from one to sixty in words, separated by commas, and nothing else."}],
        "max_tokens": 400,
        "chat_template_kwargs": {"enable_thinking": false},
    });
    let t = Instant::now();
    let r = http_json(
        &ep.base_url,
        &ep.api_key,
        "POST",
        "/v1/chat/completions",
        Some(&body),
    )
    .await?;
    drop(session);
    let tm = &r["timings"];
    log::info!(
        "selftest: plain request in {:.2} s: prompt {} tokens at {:.0} tokens/s, generated {} \
         tokens at {:.1} tokens/s",
        t.elapsed().as_secs_f64(),
        tm["prompt_n"],
        tm["prompt_per_second"].as_f64().unwrap_or(0.0),
        tm["predicted_n"],
        tm["predicted_per_second"].as_f64().unwrap_or(0.0),
    );
    Ok(())
}

/// Seconds after `since` at which llama-server's slot stopped processing
/// (`GET /slots`); `None` if it still worked 10 s later or did not say.
async fn slot_idle_after(engine: &cs_engine::Engine, since: Instant) -> Option<f64> {
    let session = engine.llm_session().await.ok()?;
    let ep = session.endpoint.clone();
    drop(session);
    while since.elapsed() < Duration::from_secs(10) {
        let r = match http_json(&ep.base_url, &ep.api_key, "GET", "/slots", None).await {
            Ok(r) => r,
            Err(e) => {
                log::info!("selftest: /slots: {e}");
                return None;
            }
        };
        let Some(slots) = r.as_array() else {
            log::info!("selftest: /slots answered {r}");
            return None;
        };
        if !slots
            .iter()
            .any(|s| s["is_processing"].as_bool().unwrap_or(false))
        {
            return Some(since.elapsed().as_secs_f64());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    None
}

/// One HTTP/1.1 exchange with the loopback server, JSON both ways.
async fn http_json(
    base: &str,
    key: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, String> {
    let addr = base.strip_prefix("http://").ok_or("not a loopback URL")?;
    let mut sock = TcpStream::connect(addr).await.map_err(|e| e.to_string())?;
    let body = body.map(Value::to_string).unwrap_or_default();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {key}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    sock.write_all(req.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    sock.read_to_end(&mut raw)
        .await
        .map_err(|e| e.to_string())?;
    let end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("no HTTP head")?;
    let head = String::from_utf8_lossy(&raw[..end]).to_lowercase();
    let mut payload = raw[end + 4..].to_vec();
    if head.contains("transfer-encoding: chunked") {
        payload = dechunk(&payload);
    }
    serde_json::from_slice(&payload)
        .map_err(|e| format!("{}: {e}", head.lines().next().unwrap_or_default()))
}

/// Dedicated and shared GPU memory of those processes, in MB, from the
/// GPU performance counters (WMI class names are not localised).
async fn gpu_memory(pids: &[u32]) -> Vec<(u32, f64, f64)> {
    let script = "Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory | \
        ForEach-Object { \"$($_.Name);$($_.DedicatedUsage);$($_.SharedUsage)\" }";
    let mut cmd = std::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    crate::process::no_window(&mut cmd);
    let Ok(Ok(out)) = commands::blocking(move || cmd.output()).await else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    pids.iter()
        .map(|&pid| {
            let tag = format!("pid_{pid}_");
            let (d, s) = text
                .lines()
                .filter(|l| l.starts_with(&tag))
                .filter_map(|l| {
                    let mut f = l.split(';').skip(1);
                    Some((
                        f.next()?.trim().parse::<f64>().ok()?,
                        f.next()?.trim().parse::<f64>().ok()?,
                    ))
                })
                .fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
            (pid, d / 1e6, s / 1e6)
        })
        .collect()
}

/// The ids of every process of that image running now (the developer's own
/// CLI among them: callers compare sets).
fn cli_pids(image: &str) -> HashSet<u32> {
    let mut cmd = std::process::Command::new("tasklist");
    cmd.args(["/FO", "CSV", "/NH", "/FI"])
        .arg(format!("IMAGENAME eq {image}"));
    crate::process::no_window(&mut cmd);
    let Ok(out) = cmd.output() else {
        return HashSet::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split("\",\"").nth(1).and_then(|p| p.parse().ok()))
        .collect()
}

/// The system's speech synthesiser (SAPI, en-US) into a 16-bit WAV.
async fn synth(wav: &std::path::Path, text: &str) -> Res {
    let script = "Add-Type -AssemblyName System.Speech; \
        $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
        $v = $s.GetInstalledVoices() | Where-Object { $_.VoiceInfo.Culture.Name -eq 'en-US' } | Select-Object -First 1; \
        if (-not $v) { exit 3 }; \
        $s.SelectVoice($v.VoiceInfo.Name); \
        $f = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo 48000, ([System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen), ([System.Speech.AudioFormat.AudioChannel]::Mono); \
        $s.SetOutputToWaveFile($env:CS_WAV, $f); \
        $s.Speak($env:CS_TEXT); \
        $s.Dispose()";
    let mut cmd = std::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("CS_WAV", wav)
        .env("CS_TEXT", text);
    crate::process::no_window(&mut cmd);
    let ok = commands::blocking(move || cmd.status())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("powershell: {e}"))?
        .success();
    ok.then_some(())
        .ok_or_else(|| "no en-US SAPI voice, or synthesis failed".into())
}

// ---------------------------------------------------------------- fake API

/// One HTTP/1.1 request (Content-Length or chunked body), one answer, then
/// the connection is closed.
async fn serve(mut sock: TcpStream, fake: &Fake) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    let head_end = loop {
        let n = sock.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let line = head.lines().next().unwrap_or_default().to_string();
    let header = |name: &str| {
        head.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case(name)
                .then(|| v.trim().to_string())
        })
    };
    let mut body = buf[head_end..].to_vec();
    if let Some(len) = header("content-length").and_then(|v| v.parse::<usize>().ok()) {
        while body.len() < len {
            let n = sock.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..n]);
        }
    } else if header("transfer-encoding").is_some_and(|v| v.contains("chunked")) {
        while !body.windows(5).any(|w| w == b"0\r\n\r\n") {
            let n = sock.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..n]);
        }
        body = dechunk(&body);
    }
    let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if line.starts_with("HEAD ") {
        fake.note(format!("{line} -> 200"));
        let msg = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        return sock.write_all(msg).await;
    }
    if line.contains("count_tokens") {
        fake.note(format!("{line} -> 10 tokens"));
        let body = r#"{"input_tokens":10}"#;
        let msg = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        return sock.write_all(msg.as_bytes()).await;
    }
    if line.starts_with("POST ") && line.contains("/v1/responses") {
        return responses(sock, fake, &line, &req).await;
    }
    if !line.contains("/v1/messages") {
        fake.note(format!("{line} -> 404"));
        let msg = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        return sock.write_all(msg).await;
    }
    let model = req["model"].as_str().unwrap_or("claude-haiku").to_string();
    let tools: Vec<String> = req["tools"]
        .as_array()
        .map(|t| {
            t.iter()
                .filter_map(|t| t["name"].as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    // What the user said since the model last answered.
    let messages = req["messages"].as_array().cloned().unwrap_or_default();
    let since = messages
        .iter()
        .rposition(|m| m["role"] == "assistant")
        .map_or(0, |i| i + 1);
    let said: String = messages[since..]
        .iter()
        .flat_map(|m| match &m["content"] {
            Value::Array(a) => a
                .iter()
                .filter_map(|p| p["text"].as_str().map(String::from))
                .collect(),
            Value::String(s) => vec![s.clone()],
            _ => Vec::new(),
        })
        .collect::<Vec<_>>()
        .join(" ");
    // The scripted call's result, wherever Claude Code put it (it adds its
    // own reminder blocks and messages around the user's).
    let result = req["messages"].as_array().and_then(|m| {
        m.iter()
            .rev()
            .filter_map(|m| m["content"].as_array())
            .flatten()
            .find(|p| p["type"] == "tool_result" && p["tool_use_id"] == "toolu_selftest")
            .map(|p| p["content"].to_string())
    });
    let list_voices = tools.iter().find(|t| t.ends_with("__list_voices")).cloned();
    let reply = if list_voices.is_some() && said.contains("take your time") {
        Reply::Hold
    } else if let Some(r) = result {
        fake.script
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tool_result = Some(r);
        Reply::Text("You have one voice.")
    } else if let Some(name) = list_voices {
        Reply::Tool(name)
    } else {
        Reply::Text("OK.")
    };
    fake.note(format!(
        "{line}: model {model}, {} tools, stream {}, -> {}",
        tools.len(),
        req["stream"],
        reply.name()
    ));
    let stream = req["stream"].as_bool().unwrap_or(false);
    if !stream {
        let text = match &reply {
            Reply::Text(t) => t,
            _ => "OK.",
        };
        let body = json!({
            "id": "msg_selftest", "type": "message", "role": "assistant", "model": model,
            "content": [{"type": "text", "text": text}], "stop_reason": "end_turn",
            "stop_sequence": null, "usage": {"input_tokens": 10, "output_tokens": 3}
        })
        .to_string();
        let msg = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        return sock.write_all(msg.as_bytes()).await;
    }
    sock.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
    )
    .await?;
    let ev = |name: &str, data: Value| format!("event: {name}\ndata: {data}\n\n");
    let mut out = ev(
        "message_start",
        json!({"type": "message_start", "message": {
            "id": "msg_selftest", "type": "message", "role": "assistant", "model": model,
            "content": [], "stop_reason": null, "stop_sequence": null,
            "usage": {"input_tokens": 10, "output_tokens": 1}}}),
    );
    let stop = match &reply {
        Reply::Hold => {
            sock.write_all(out.as_bytes()).await?;
            fake.held.notify_one();
            // Never answered: the turn is cancelled meanwhile and the CLI
            // killed, which closes the connection.
            tokio::time::sleep(Duration::from_secs(120)).await;
            return Ok(());
        }
        Reply::Tool(name) => {
            out += &ev(
                "content_block_start",
                json!({"type": "content_block_start", "index": 0, "content_block":
                    {"type": "tool_use", "id": "toolu_selftest", "name": name, "input": {}}}),
            );
            out += &ev(
                "content_block_delta",
                json!({"type": "content_block_delta", "index": 0,
                    "delta": {"type": "input_json_delta", "partial_json": "{}"}}),
            );
            "tool_use"
        }
        Reply::Text(t) => {
            out += &ev(
                "content_block_start",
                json!({"type": "content_block_start", "index": 0,
                    "content_block": {"type": "text", "text": ""}}),
            );
            out += &ev(
                "content_block_delta",
                json!({"type": "content_block_delta", "index": 0,
                    "delta": {"type": "text_delta", "text": t}}),
            );
            "end_turn"
        }
    };
    out += &ev(
        "content_block_stop",
        json!({"type": "content_block_stop", "index": 0}),
    );
    out += &ev(
        "message_delta",
        json!({"type": "message_delta", "delta": {"stop_reason": stop, "stop_sequence": null},
            "usage": {"output_tokens": 5}}),
    );
    out += &ev("message_stop", json!({"type": "message_stop"}));
    sock.write_all(out.as_bytes()).await
}

/// Codex's request: OpenAI's Responses API, streamed (server-sent events).
/// The same script as the Messages one: a `list_voices` call, then the
/// answer once its output comes back; the "take your time" request held.
async fn responses(
    mut sock: TcpStream,
    fake: &Fake,
    line: &str,
    req: &Value,
) -> std::io::Result<()> {
    let model = req["model"].as_str().unwrap_or("gpt").to_string();
    if let Some(dump) = crate::selftest::env("CLONE_STUDIO_SELFTEST_DUMP") {
        // Test data only: the whole request, to see what the CLI sends.
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dump)
        {
            let _ = writeln!(f, "{req}");
        }
    }
    // Codex sends MCP tools as functions grouped in namespaces: 0.167.2 in an
    // `additional_tools` input item (namespace `mcp__clone_studio`), not in
    // the request's `tools`; both are read.
    let mut names = Vec::new();
    let mut list_voices: Option<(String, Option<String>)> = None;
    let extra = req["input"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| i["type"] == "additional_tools")
        .flat_map(|i| i["tools"].as_array().into_iter().flatten());
    for t in req["tools"].as_array().into_iter().flatten().chain(extra) {
        let ns = t["name"].as_str().map(String::from);
        let inner: Vec<&Value> = match t["tools"].as_array() {
            Some(a) => a.iter().collect(),
            None => vec![t],
        };
        for i in inner {
            let Some(n) = i["name"].as_str() else {
                continue;
            };
            names.push(n.to_string());
            if n.ends_with("list_voices") && list_voices.is_none() {
                let ns = ns.clone().filter(|_| t["tools"].is_array());
                list_voices = Some((n.to_string(), ns));
            }
        }
    }
    let input = req["input"].as_array().cloned().unwrap_or_default();
    let last_user = input.iter().rposition(|i| i["role"] == "user");
    let user_text = last_user
        .map(|i| input[i]["content"].to_string())
        .unwrap_or_default();
    let output = input[last_user.map_or(0, |i| i + 1)..]
        .iter()
        .find(|i| i["type"] == "function_call_output" && i["call_id"] == "call_selftest")
        .map(|i| i["output"].to_string());
    let reply = if user_text.contains("take your time") && output.is_none() {
        Reply::Hold
    } else if let Some(r) = output {
        fake.script
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tool_result = Some(r);
        Reply::Text("You have one voice.")
    } else if let Some((name, _)) = &list_voices {
        Reply::Tool(name.clone())
    } else {
        Reply::Text("OK.")
    };
    fake.note(format!(
        "{line}: model {model}, {} tools (list_voices in {:?}), stream {}, -> {}",
        names.len(),
        list_voices
            .as_ref()
            .map(|(_, ns)| ns.clone().unwrap_or_default()),
        req["stream"],
        reply.name()
    ));
    sock.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
    )
    .await?;
    let ev = |data: Value| {
        format!(
            "event: {}\ndata: {data}\n\n",
            data["type"].as_str().unwrap_or_default()
        )
    };
    let mut out = ev(json!({"type": "response.created", "response": {"id": "resp_selftest"}}));
    let item = match &reply {
        Reply::Hold => {
            sock.write_all(out.as_bytes()).await?;
            fake.held.notify_one();
            // Never answered: the turn is cancelled meanwhile and the CLI
            // killed, which closes the connection.
            tokio::time::sleep(Duration::from_secs(120)).await;
            return Ok(());
        }
        Reply::Tool(name) => {
            let mut item = json!({"type": "function_call", "id": "fc_selftest",
                "call_id": "call_selftest", "name": name, "arguments": "{}"});
            if let Some((_, Some(ns))) = &list_voices {
                item["namespace"] = json!(ns);
            }
            item
        }
        Reply::Text(t) => json!({"type": "message", "role": "assistant", "id": "msg_selftest",
            "content": [{"type": "output_text", "text": t, "annotations": []}]}),
    };
    out += &ev(json!({"type": "response.output_item.added", "output_index": 0, "item": item}));
    if let Reply::Text(t) = &reply {
        out += &ev(
            json!({"type": "response.output_text.delta", "item_id": "msg_selftest",
            "output_index": 0, "content_index": 0, "delta": t}),
        );
    }
    out += &ev(json!({"type": "response.output_item.done", "output_index": 0, "item": item}));
    out += &ev(
        json!({"type": "response.completed", "response": {"id": "resp_selftest",
        "usage": {"input_tokens": 10, "input_tokens_details": null, "output_tokens": 3,
            "output_tokens_details": null, "total_tokens": 13}}}),
    );
    sock.write_all(out.as_bytes()).await
}

enum Reply {
    Text(&'static str),
    Tool(String),
    Hold,
}

impl Reply {
    fn name(&self) -> String {
        match self {
            Reply::Text(t) => format!("text {t:?}"),
            Reply::Tool(n) => format!("tool_use {n}"),
            Reply::Hold => "held".into(),
        }
    }
}

impl Fake {
    fn note(&self, line: String) {
        log::info!("selftest: fake API: {line}");
        self.script
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .requests
            .push(line);
    }
}

fn dechunk(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = raw;
    while let Some(i) = rest.windows(2).position(|w| w == b"\r\n") {
        let size = usize::from_str_radix(
            String::from_utf8_lossy(&rest[..i])
                .split(';')
                .next()
                .unwrap_or("0")
                .trim(),
            16,
        )
        .unwrap_or(0);
        if size == 0 || rest.len() < i + 2 + size {
            break;
        }
        out.extend_from_slice(&rest[i + 2..i + 2 + size]);
        rest = &rest[(i + 4 + size).min(rest.len())..];
    }
    out
}

// ---------------------------------------------------------------- hands-free

pub(crate) async fn run_handsfree(app: &AppHandle) -> Res {
    let mut patch = serde_json::Map::new();
    patch.insert("handsFree.interruption".into(), json!("speakers"));
    patch.insert("assistant.greeting".into(), json!(false));
    crate::settings_api::patch_user(app, patch)
        .await
        .map_err(|e| format!("settings: {e}"))?;
    let t = Instant::now();
    let status = crate::handsfree::start(app)
        .await
        .map_err(|e| format!("hands-free start: {e}"))?;
    log::info!(
        "selftest: hands-free started in {:.2} s: {status:?}",
        t.elapsed().as_secs_f64()
    );
    tokio::time::sleep(Duration::from_secs(2)).await;
    let volume = quiet(app).await?;
    let mut ended = crate::selftest::events(app, commands::EV_PLAYBACK_ENDED);
    let played = commands::play_test_sound(app.clone(), app.state::<AppState>()).await;
    let waited = match &played {
        Ok(_) => crate::selftest::next(&mut ended, "the test sound's end", 10)
            .await
            .map(|_| ()),
        Err(e) => Err(e.to_string()),
    };
    let restored = unquiet(app, volume).await;
    log::info!("selftest: test sound {played:?}; system volume restored to {restored:?}");
    waited?;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let hf = app.state::<crate::handsfree::HandsFree>();
    let during = hf.status();
    log::info!("selftest: hands-free while listening: {during:?}");
    if during.error.is_some() {
        return Err(format!("hands-free failed: {:?}", during.error));
    }
    crate::handsfree::stop(app).await;
    // The listener thread logs its summary as it ends.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let after = hf.status();
    log::info!("selftest: hands-free after stop: {after:?}");
    if after.mic_open || during.state == crate::handsfree::HfState::Off {
        return Err("hands-free did not run, or did not close the microphone".into());
    }
    Ok(())
}

/// Where the system volume found before a test is kept until restored, so a
/// run killed in between gives it back at the next run.
fn volume_note(app: &AppHandle) -> std::path::PathBuf {
    app.state::<AppState>()
        .engine
        .root()
        .join("selftest-volume.txt")
}

/// Lowers the system volume for the test's sounds; returns the level to
/// give back (the one an interrupted earlier run noted, if any).
async fn quiet(app: &AppHandle) -> Result<u8, String> {
    let note = volume_note(app);
    let noted = std::fs::read_to_string(&note)
        .ok()
        .and_then(|s| s.trim().parse::<u8>().ok());
    let volume = match noted {
        Some(v) => {
            log::info!("selftest: an earlier run left the volume lowered; it was {v}");
            v
        }
        None => crate::volume::get_output_volume(app.clone()).await?,
    };
    std::fs::write(&note, volume.to_string()).map_err(|e| e.to_string())?;
    crate::volume::set_output_volume(app.clone(), 8).await?;
    Ok(volume)
}

/// The level an interrupted earlier run noted, given back and forgotten.
pub(crate) async fn restore_noted_volume(app: &AppHandle) {
    let note = volume_note(app);
    let Some(v) = std::fs::read_to_string(&note)
        .ok()
        .and_then(|s| s.trim().parse::<u8>().ok())
    else {
        return;
    };
    let r = unquiet(app, v).await;
    log::info!("selftest: an earlier run left the volume lowered; set back to {v}: {r:?}");
}

async fn unquiet(app: &AppHandle, volume: u8) -> Result<u8, String> {
    let r = crate::volume::set_output_volume(app.clone(), volume).await;
    if r.is_ok() {
        let _ = std::fs::remove_file(volume_note(app));
    }
    r
}

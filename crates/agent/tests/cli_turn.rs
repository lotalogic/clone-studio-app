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

//! Delegated turns end to end without the real CLIs: a fake `claude` /
//! `codex` (tests/fake_cli.py) replays streams recorded from the real
//! programs (tests/fixtures/cli, identifiers scrubbed) and calls the real
//! private MCP instance (cs-server tools on a fake engine) the way the CLIs
//! do. The wrapper is a `sh` script on Unix and, on Windows, a `.cmd` in
//! the plain shim shape `cli::launch` runs through its target (Python);
//! on Windows the tests skip themselves when no `python.exe` is found
//! (`CLONE_STUDIO_TEST_PYTHON` names one).
//!
//! Antigravity CLI is not a stream to replay but a two-way protocol: its
//! stand-in (tests/fake_acp.py) is a small Agent Client Protocol server
//! that follows a plan and speaks the shapes recorded from the real one.

use async_trait::async_trait;
use cs_agent::cli::CliKind;
use cs_agent::cli::brain::CliBrain;
use cs_agent::delegated::{McpAccess, TurnBridge, run_delegated_turn, start_private_mcp};
use cs_agent::speech::{Speaker, Utterance};
use cs_agent::{
    AgentConfig, AgentEvent, Conversation, PromptLanguage, ProviderKind, SpeechPlan, ToolRegistry,
    TurnInput, TurnOutcome,
};
use cs_engine::stt::registry::STT_MODELS;
use cs_engine::{ModelId, ModelInfo, SttModelInfo, Transcription, VoiceMeta};
use cs_server::clone_queue::{CloneQueue, Notify};
use cs_server::{AgentCloneQueue, ApiResult, Generated, HostAudio, Recorded, Studio, Tools};
use serde_json::{Value, json};
use std::ffi::OsString;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

// ---------------------------------------------------------------- fakes

/// Windows: the interpreter of the fake CLIs (`CLONE_STUDIO_TEST_PYTHON`,
/// else the first `python.exe` on PATH that is not the Store's stub).
#[cfg(windows)]
fn python() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("CLONE_STUDIO_TEST_PYTHON") {
        return Some(p.into());
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|d| !d.to_string_lossy().contains("WindowsApps"))
        .map(|d| d.join("python.exe"))
        .find(|p| p.is_file())
}

/// Whether the fake CLIs can run here (always on Unix: `python3`).
fn can_fake() -> bool {
    #[cfg(windows)]
    if python().is_none() {
        eprintln!("skipped: no python.exe for the fake CLI");
        return false;
    }
    true
}

/// A path as the fake CLI (Python's `os.getcwd`) reports it: Windows'
/// canonical form has a `\\?\` prefix Python does not show.
fn plain(p: &Path) -> String {
    let s = p.to_string_lossy().into_owned();
    s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(s)
}

/// No process is left whose command line holds `needle` (the fake CLI's
/// script path).
fn none_running(needle: &str) -> bool {
    #[cfg(unix)]
    {
        let out = std::process::Command::new("pgrep")
            .args(["-f", needle])
            .output()
            .unwrap();
        out.stdout.is_empty()
    }
    #[cfg(windows)]
    {
        let query = format!(
            "@(Get-CimInstance Win32_Process | Where-Object {{ $_.ProcessId -ne $PID -and $_.CommandLine -like '*{}*' }}).Count",
            needle.replace('\'', "''")
        );
        let out = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &query])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim() == "0"
    }
}

fn voice(id: &str, name: &str, model: ModelId) -> VoiceMeta {
    VoiceMeta {
        id: id.into(),
        name: name.into(),
        language: "fr".into(),
        model,
        ref_text: String::new(),
        ref_text_source: cs_engine::RefTextSource::None,
        created_unix: 0,
        engine: String::new(),
        source: None,
        cleaning: None,
        conditions: None,
        tuning: None,
        reference_level: None,
        output_level: None,
        original: None,
        clone_secs: None,
        original_dropped: false,
    }
}

struct FakeStudio {
    voices: Mutex<Vec<VoiceMeta>>,
    dir: PathBuf,
    spoken: Mutex<Vec<String>>,
    slow_ms: AtomicUsize,
}

#[async_trait]
impl Studio for FakeStudio {
    async fn voices(&self) -> Vec<VoiceMeta> {
        self.voices.lock().unwrap().clone()
    }
    async fn models(&self) -> Vec<ModelInfo> {
        ModelId::BUILT_IN.map(|m| ModelInfo::new(m, true)).to_vec()
    }
    async fn stt_models(&self) -> Vec<SttModelInfo> {
        vec![SttModelInfo::new(&STT_MODELS[0], true, true)]
    }
    async fn last_voice_id(&self) -> Option<String> {
        None
    }
    async fn generate(&self, voice_id: &str, text: &str) -> ApiResult<Generated> {
        let ms = self.slow_ms.load(Ordering::SeqCst) as u64;
        tokio::time::sleep(Duration::from_millis(ms)).await;
        self.spoken.lock().unwrap().push(text.into());
        Ok(Generated {
            clip_id: "c1".into(),
            wav_path: self.dir.join("c1.wav"),
            duration_secs: 1.0,
            voice_id: voice_id.into(),
            voice_name: "V".into(),
            language: "fr".into(),
            model: ModelId::Zonos3Mini,
            generate_secs: 0.1,
        })
    }
    async fn transcribe(&self, _s: Vec<f32>, _l: Option<String>) -> ApiResult<Transcription> {
        unreachable!()
    }
}

#[derive(Default)]
struct FakeHost {
    stops: AtomicUsize,
}

#[async_trait]
impl HostAudio for FakeHost {
    async fn play(&self, _: &Generated) -> ApiResult<()> {
        Ok(())
    }
    async fn stop(&self) -> ApiResult<bool> {
        self.stops.fetch_add(1, Ordering::SeqCst);
        Ok(true)
    }
    async fn record(&self, secs: f32) -> ApiResult<Recorded> {
        Ok(Recorded {
            samples: vec![0.0; (secs * 16_000.0) as usize],
            sample_rate: 16_000,
        })
    }
}

#[derive(Default)]
struct FakeSpeaker {
    said: Mutex<Vec<String>>,
}

#[async_trait]
impl Speaker for FakeSpeaker {
    async fn synthesize(&self, _voice: &str, text: &str) -> Result<Utterance, String> {
        Ok(Utterance {
            wav: PathBuf::from("/x.wav"),
            text: text.into(),
            duration_secs: 0.2,
            generate_secs: 0.01,
        })
    }
    async fn play(&self, u: &Utterance) -> Result<(), String> {
        self.said.lock().unwrap().push(u.text.clone());
        Ok(())
    }
    async fn stop(&self) {}
}

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cli");
const FAKE_CLI: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fake_cli.py");
const FAKE_ACP: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fake_acp.py");
const SYSTEM: &str = "Tu es l'assistant vocal de Clone Studio.";

struct Fx {
    dir: tempfile::TempDir,
    studio: Arc<FakeStudio>,
    host: Arc<FakeHost>,
    bridge: Arc<TurnBridge>,
    server: Option<cs_server::LocalServer>,
    mcp: McpAccess,
}

impl Fx {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let studio = Arc::new(FakeStudio {
            voices: Mutex::new(vec![
                voice("demo-fr", "Démo", ModelId::Omnivoice),
                voice("demo-en", "Demo", ModelId::Zonos3Mini),
            ]),
            dir: dir.path().to_path_buf(),
            spoken: Mutex::default(),
            slow_ms: AtomicUsize::new(0),
        });
        let host = Arc::new(FakeHost::default());
        let notify: Notify = Arc::new(|_| {});
        let queue = Arc::new(CloneQueue::new(dir.path().join("clone-requests"), notify));
        let tools = Tools::new(
            studio.clone(),
            Some(host.clone()),
            AgentCloneQueue::new(queue),
        )
        .with_views(Arc::new(cs_server::settings::RecordedViews::default()))
        .with_voice_deletion(Arc::new(
            cs_server::voice_deletion::RecordedDeletions::default(),
        ));
        let bridge = TurnBridge::new(ToolRegistry::studio(tools.clone()));
        let (server, mcp) = start_private_mcp(tools, bridge.clone()).await.unwrap();
        Self {
            dir,
            studio,
            host,
            bridge,
            server: Some(server),
            mcp,
        }
    }

    fn record_path(&self) -> PathBuf {
        self.dir.path().join("record.json")
    }

    fn record(&self) -> Value {
        serde_json::from_str(&std::fs::read_to_string(self.record_path()).unwrap()).unwrap()
    }

    /// A wrapper named like the real program, replaying `script`.
    fn program(&self, kind: CliKind, version: &str, script: &Path) -> PathBuf {
        let bin = self.dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let mode = match kind {
            CliKind::Claude => "claude",
            CliKind::Codex => "codex",
            CliKind::Agy => "agy",
            CliKind::Opencode => "opencode",
        };
        let fake = if kind == CliKind::Agy {
            FAKE_ACP
        } else {
            FAKE_CLI
        };
        #[cfg(windows)]
        {
            let exe = bin.join(format!("{}.cmd", kind.program()));
            let python = python().expect("checked by Fx::new");
            std::fs::write(
                &exe,
                format!(
                    "@\"{}\" -I \"{fake}\" {mode} {version} \"{}\" \"{}\" \"{FIXTURES}/codex_models.json\" %*\r\n",
                    python.display(),
                    script.display(),
                    self.record_path().display()
                ),
            )
            .unwrap();
            exe
        }
        #[cfg(unix)]
        {
            let exe = bin.join(kind.program());
            std::fs::write(
            &exe,
            format!(
                "#!/bin/sh\nexec python3 -I '{fake}' {mode} {version} '{}' '{}' '{FIXTURES}/codex_models.json' \"$@\"\n",
                script.display(),
                self.record_path().display()
            ),
        )
        .unwrap();
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
            exe
        }
    }

    fn brain(&self, kind: CliKind, script: &Path) -> CliBrain {
        let program = self.program(kind, "9.9.9", script);
        let codex_catalog = (kind == CliKind::Codex).then(|| {
            serde_json::from_str(
                &std::fs::read_to_string(format!("{FIXTURES}/codex_models.json")).unwrap(),
            )
            .unwrap()
        });
        CliBrain {
            developer: false,
            kind,
            program,
            model: Some(match kind {
                CliKind::Claude => "sonnet".into(),
                CliKind::Codex => "gpt-6-luna".into(),
                CliKind::Agy => "gemini-4-neon".into(),
                CliKind::Opencode => "opencode/model-a".into(),
            }),
            effort: Some("low".into()),
            home: self.dir.path().to_path_buf(),
            cwd: self.dir.path().join("cwd"),
            run_dir: self.dir.path().join("run"),
            codex_catalog,
            registry: None,
            timeout: Duration::from_secs(30),
            env: Arc::new(|k: &str| -> Option<OsString> {
                match k {
                    "LANG" => Some("fr_FR.UTF-8".into()),
                    "ANTHROPIC_API_KEY" => Some("sk-ant-should-never-pass".into()),
                    "OPENAI_API_KEY" => Some("sk-should-never-pass".into()),
                    // Windows: the system variables the allow-list passes
                    // (without SystemRoot, Python's ssl cannot even load).
                    _ if cfg!(windows) => std::env::var_os(k),
                    _ => None,
                }
            }),
        }
    }

    async fn stop(mut self) {
        if let Some(s) = self.server.take() {
            s.stop().await;
        }
    }
}

type Events = Arc<Mutex<Vec<AgentEvent>>>;

fn sink() -> (Events, cs_agent::EventSink) {
    let ev: Events = Arc::default();
    let e2 = ev.clone();
    (ev, Arc::new(move |e| e2.lock().unwrap().push(e)))
}

fn input(text: &str, speaker: Option<&Arc<FakeSpeaker>>) -> TurnInput {
    TurnInput {
        user_text: text.into(),
        system_prompt: SYSTEM.into(),
        web: false,
        images: Vec::new(),
        app_state: None,
        language: PromptLanguage::French,
        speech: speaker.map(|s| SpeechPlan {
            speaker: s.clone(),
            voice_id: "demo-en".into(),
            stream_sentences: true,
            display_mutes: true,
        }),
    }
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(FIXTURES).join(name)
}

fn deltas(ev: &Events) -> String {
    ev.lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Delta { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// A Claude stream built in the test (same shapes as the fixtures).
fn claude_script(dir: &Path, name: &str, lines: &[Value]) -> PathBuf {
    let p = dir.join(name);
    let text: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    std::fs::write(&p, text.join("\n")).unwrap();
    p
}

fn claude_init() -> Value {
    let tools: Vec<String> = cs_server::TOOL_NAMES
        .iter()
        .map(|t| format!("mcp__clone-studio__{t}"))
        .collect();
    json!({"type": "system", "subtype": "init", "session_id": "22222222-3333-4444-8555-666666666666",
           "tools": tools, "mcp_servers": [{"name": "clone-studio", "status": "connected"}], "model": "claude-sonnet-5-5"})
}

fn claude_delta(id: &str, text: &str) -> Vec<Value> {
    vec![
        json!({"type": "stream_event", "event": {"type": "message_start", "message": {"id": id}}}),
        json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": text}}}),
    ]
}

fn claude_result(text: &str) -> Value {
    json!({"type": "result", "subtype": "success", "is_error": false, "result": text,
           "session_id": "22222222-3333-4444-8555-666666666666",
           "usage": {"input_tokens": 3, "cache_read_input_tokens": 100, "cache_creation_input_tokens": 10, "output_tokens": 7}})
}

// ---------------------------------------------------------------- tests

#[tokio::test]
async fn claude_turn_end_to_end_and_the_run_is_restricted() {
    if !can_fake() {
        return;
    }
    let fx = Fx::new().await;
    let brain = fx.brain(CliKind::Claude, &fixture("claude_tool.jsonl"));
    let mut conv = Conversation::new();
    let (ev, emit) = sink();
    let speaker = Arc::new(FakeSpeaker::default());
    let r = run_delegated_turn(
        &brain,
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut conv,
        input("Quelles voix ai-je ?", Some(&speaker)),
        emit,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(r.outcome, TurnOutcome::Complete, "{:?}", r.error);
    assert!(r.answer.starts_with("Tu m'avais demandé"), "{}", r.answer);
    assert_eq!(
        deltas(&ev),
        r.answer,
        "deltas once, not repeated by the full message"
    );
    // The tool ran through the private MCP instance and the bridge.
    assert_eq!(r.tool_calls.len(), 1);
    assert_eq!(
        (r.tool_calls[0].name.as_str(), r.tool_calls[0].ok),
        ("list_voices", true)
    );
    let events = ev.lock().unwrap().clone();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::ToolStarted { name, .. } if name == "list_voices"))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::ToolFinished { ok: true, .. }))
    );
    let usage = r.usage.unwrap();
    assert!(usage.input_tokens > 0 && usage.output_tokens > 0);
    assert!(r.timings.first_token_secs.is_some());
    // Spoken sentence by sentence.
    assert!(!speaker.said.lock().unwrap().is_empty());
    // Session kept for the next turn.
    assert_eq!(
        conv.delegated
            .as_ref()
            .map(|d| (d.kind, d.session.as_str())),
        Some((
            ProviderKind::ClaudeCli,
            "11111111-2222-4333-8444-555555555555"
        ))
    );

    let rec = fx.record();
    let args: Vec<String> = serde_json::from_value(rec["args"].clone()).unwrap();
    let after = |f: &str| {
        args.iter()
            .position(|a| a == f)
            .map(|i| args[i + 1].clone())
    };
    assert_eq!(after("--tools").as_deref(), Some(""));
    assert_eq!(after("--permission-mode").as_deref(), Some("dontAsk"));
    assert!(args.contains(&"--strict-mcp-config".into()) && args.contains(&"--restricted".into()));
    assert!(after("--resume").is_none(), "first turn: new session");
    assert_eq!(rec["stdin"], "Quelles voix ai-je ?", "prompt through stdin");
    assert_eq!(
        rec["cwd"].as_str().unwrap(),
        plain(&fx.dir.path().join("cwd").canonicalize().unwrap())
    );
    // Private files: 0600, the prompt as given, no token in the MCP config.
    #[cfg(unix)]
    assert_eq!(rec["system_prompt_file"]["mode"], "0o600");
    assert_eq!(rec["system_prompt_file"]["text"], SYSTEM);
    #[cfg(unix)]
    assert_eq!(rec["mcp_config_file"]["mode"], "0o600");
    assert!(
        !rec["mcp_config_file"]["text"]
            .as_str()
            .unwrap()
            .contains(&fx.mcp.token)
    );
    // The environment: the token variable yes, API keys no.
    let env: Vec<String> = serde_json::from_value(rec["env"].clone()).unwrap();
    assert!(env.contains(&"CLONE_STUDIO_MCP_TOKEN".to_string()));
    assert!(
        !env.iter()
            .any(|k| k.starts_with("ANTHROPIC") || k.starts_with("OPENAI")),
        "{env:?}"
    );
    assert!(
        rec["path"]
            .as_str()
            .unwrap()
            .starts_with(fx.dir.path().join("bin").to_str().unwrap())
    );
    // The MCP call the fake CLI made succeeded with the token from its env.
    assert_eq!(rec["mcp_calls"][0]["result"]["status"], 200);
    assert_ne!(
        rec["mcp_calls"][0]["result"]["body"]["result"]["isError"],
        true
    );
    // The run's files are gone.
    assert!(
        std::fs::read_dir(fx.dir.path().join("run"))
            .unwrap()
            .next()
            .is_none()
    );

    // Second turn: the same session, resumed.
    let brain = fx.brain(CliKind::Claude, &fixture("claude_text.jsonl"));
    let (_, emit) = sink();
    let r = run_delegated_turn(
        &brain,
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut conv,
        input("Réponds juste: ok", None),
        emit,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(
        (r.outcome, r.answer.as_str()),
        (TurnOutcome::Complete, "ok")
    );
    let rec = fx.record();
    let args: Vec<String> = serde_json::from_value(rec["args"].clone()).unwrap();
    let i = args.iter().position(|a| a == "--resume").expect("resumed");
    assert_eq!(args[i + 1], "11111111-2222-4333-8444-555555555555");
    assert_eq!(conv.messages.len(), 4, "two user turns, two answers");
    fx.stop().await;
}

#[tokio::test]
async fn codex_turn_end_to_end_with_its_catalog_and_resume() {
    if !can_fake() {
        return;
    }
    let fx = Fx::new().await;
    let brain = fx.brain(CliKind::Codex, &fixture("codex_tool.jsonl"));
    let mut conv = Conversation::new();
    let (ev, emit) = sink();
    let r = run_delegated_turn(
        &brain,
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut conv,
        input("Quelles voix ?", None),
        emit,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(r.outcome, TurnOutcome::Complete, "{:?}", r.error);
    assert_eq!(r.answer, "Tu as deux voix. Démo et Demo.");
    assert_eq!(deltas(&ev), r.answer);
    assert_eq!(r.tool_calls.len(), 1);
    assert_eq!(r.usage.unwrap().input_tokens, 2400);
    let rec = fx.record();
    let args: Vec<String> = serde_json::from_value(rec["args"].clone()).unwrap();
    assert_eq!(&args[..2], ["exec", "--json"]);
    assert!(args.contains(&r#"sandbox_mode="read-only""#.to_string()));
    assert_eq!(args.last().map(String::as_str), Some("-"));
    // The catalog given to Codex: 0600, our prompt, no extra tools.
    let cat: Value = serde_json::from_str(rec["catalog_file"]["text"].as_str().unwrap()).unwrap();
    #[cfg(unix)]
    assert_eq!(rec["catalog_file"]["mode"], "0o600");
    for m in cat["models"].as_array().unwrap() {
        // Our prompt, then the line that there are no resources to list.
        let base = m["base_instructions"].as_str().unwrap();
        assert!(base.starts_with(SYSTEM), "{base}");
        assert!(base.ends_with("open_page, then control_page)."), "{base}");
        assert_eq!(m["tool_mode"], "direct");
        assert!(m["apply_patch_tool_type"].is_null());
    }
    assert_eq!(rec["mcp_calls"][0]["result"]["status"], 200);
    assert_eq!(
        conv.delegated.as_ref().map(|d| d.session.as_str()),
        Some("01a1fb34-0000-7000-8000-000000000001")
    );

    // Second turn: `exec resume <thread> -`; usage counted for the turn only
    // (Codex reports the thread's total).
    let (_, emit) = sink();
    let r = run_delegated_turn(
        &brain,
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut conv,
        input("Et maintenant ?", None),
        emit,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(r.outcome, TurnOutcome::Complete);
    assert_eq!(
        r.usage.unwrap().input_tokens,
        0,
        "same total as before: nothing new"
    );
    let args: Vec<String> = serde_json::from_value(fx.record()["args"].clone()).unwrap();
    assert_eq!(&args[..2], ["exec", "resume"]);
    assert_eq!(args[args.len() - 2], "01a1fb34-0000-7000-8000-000000000001");

    // A voice created on screen changes the app prompt without another chat message.
    // A resumed Codex thread would still see its initial list and old workflow step.
    let new_voice = voice("voice-new", "test John", ModelId::Zonos3Mini);
    fx.studio.voices.lock().unwrap().push(new_voice.clone());
    let mut sample = input(&format!("Fais-moi un test avec {}.", new_voice.name), None);
    sample.system_prompt.push_str(&format!(
        "\n- {} « {} », fr\nAucun workflow en cours.",
        new_voice.id, new_voice.name
    ));
    let (_, emit) = sink();
    let r = run_delegated_turn(
        &brain,
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut conv,
        sample,
        emit,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(r.outcome, TurnOutcome::Complete);
    let rec = fx.record();
    assert!(
        !rec["args"]
            .as_array()
            .unwrap()
            .iter()
            .any(|arg| arg == "resume")
    );
    let catalog: Value =
        serde_json::from_str(rec["catalog_file"]["text"].as_str().unwrap()).unwrap();
    let base = catalog["models"][0]["base_instructions"].as_str().unwrap();
    let call = &rec["mcp_calls"][0];
    assert_eq!(call["tool"], "list_voices");
    let voices = call["result"]["body"]["result"]["structuredContent"]["voices"]
        .as_array()
        .unwrap();
    assert!(
        voices
            .iter()
            .any(|v| v["name"] == new_voice.name && v["id"] == new_voice.id)
    );
    assert!(base.contains(&format!("{} « {} »", new_voice.id, new_voice.name)));
    assert!(base.contains("Aucun workflow en cours."));
    assert!(
        base.contains("Quelles voix ?"),
        "the conversation recap is kept"
    );
    assert_eq!(
        r.usage.unwrap().input_tokens,
        2400,
        "a fresh thread has its own totals"
    );
    fx.stop().await;
}

#[tokio::test]
async fn opencode_turn_end_to_end_with_its_configuration_and_resume() {
    if !can_fake() {
        return;
    }
    let fx = Fx::new().await;
    let brain = fx.brain(CliKind::Opencode, &fixture("opencode_tool.jsonl"));
    // Left from an earlier run: never read as opencode's configuration.
    let stale = fx.dir.path().join("run").join("opencode");
    std::fs::create_dir_all(stale.join("plugins")).unwrap();
    std::fs::write(stale.join("AGENTS.md"), "planted").unwrap();
    std::fs::write(stale.join("plugins").join("p.js"), "planted").unwrap();
    let mut conv = Conversation::new();
    let (ev, emit) = sink();
    let r = run_delegated_turn(
        &brain,
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut conv,
        input("Quelles voix ?", None),
        emit,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(r.outcome, TurnOutcome::Complete, "{:?}", r.error);
    assert_eq!(r.answer, "Tu as deux voix. Démo et Demo.");
    assert_eq!(deltas(&ev), r.answer);
    assert_eq!(r.tool_calls.len(), 1);
    // Summed over the turn's two steps.
    assert_eq!(r.usage.unwrap().input_tokens, 900 + 1000);
    let rec = fx.record();
    let args: Vec<String> = serde_json::from_value(rec["args"].clone()).unwrap();
    assert_eq!(
        args,
        [
            "run",
            "--standalone",
            "--archived",
            "--format",
            "json",
            "--agent",
            "clone-studio",
            "-m",
            "opencode/model-a"
        ]
    );
    assert!(rec["stdin"].as_str().unwrap().ends_with("Quelles voix ?"));
    // Its configuration folder holds our two files and nothing else.
    assert_eq!(
        rec["opencode_dir"],
        json!(
            ["agents/clone-studio.md", "opencode.json"]
                .map(|p| p.replace('/', std::path::MAIN_SEPARATOR_STR))
        )
    );
    let cfg: Value =
        serde_json::from_str(rec["opencode_config_file"]["text"].as_str().unwrap()).unwrap();
    assert_eq!(
        cfg["permissions"],
        json!([{"action": "*", "resource": "*", "effect": "deny"}])
    );
    assert_eq!(cfg["default_agent"], "clone-studio");
    assert_eq!(cfg["agents"]["build"]["disabled"], true);
    assert_eq!(
        cfg["mcp"]["servers"]["clone-studio"]["headers"]["Authorization"],
        "Bearer {env:CLONE_STUDIO_MCP_TOKEN}",
        "the token stays in the environment"
    );
    assert!(
        !rec["opencode_config_file"]["text"]
            .as_str()
            .unwrap()
            .contains(&fx.mcp.token)
    );
    let agent = rec["opencode_agent_file"]["text"].as_str().unwrap();
    assert!(agent.contains("action: \"clone-studio_*\""), "{agent}");
    assert!(agent.contains(SYSTEM), "{agent}");
    for k in [
        "OPENCODE_DISABLE_PROJECT_CONFIG",
        "OPENCODE_DISABLE_CLAUDE_CODE",
        "OPENCODE_DISABLE_AUTOUPDATE",
        "OPENCODE_DISABLE_MODELS_FETCH",
    ] {
        assert_eq!(rec["opencode_env"][k], "1", "{k}");
    }
    assert_eq!(rec["mcp_calls"][0]["result"]["status"], 200);
    assert_eq!(
        conv.delegated.as_ref().map(|d| d.session.as_str()),
        Some("ses_0a1b2c3d4e5fAbCdEfGhIjKl01")
    );
    // The run's files are gone.
    assert!(!fx.dir.path().join("run/opencode/opencode.json").exists());

    // Second turn: `--session <id>`.
    let (_, emit) = sink();
    let r = run_delegated_turn(
        &brain,
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut conv,
        input("Et maintenant ?", None),
        emit,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(r.outcome, TurnOutcome::Complete);
    let args: Vec<String> = serde_json::from_value(fx.record()["args"].clone()).unwrap();
    assert_eq!(
        &args[args.len() - 2..],
        ["--session", "ses_0a1b2c3d4e5fAbCdEfGhIjKl01"]
    );
    fx.stop().await;
}

#[tokio::test]
async fn failures_are_typed() {
    if !can_fake() {
        return;
    }
    let fx = Fx::new().await;
    let cases: Vec<(CliKind, PathBuf, &str)> = vec![
        (
            CliKind::Claude,
            fixture("claude_not_logged_in.jsonl"),
            "cli-not-logged-in",
        ),
        (
            CliKind::Claude,
            fixture("claude_bash_attempt.jsonl"),
            "cli-unsafe",
        ),
        (
            CliKind::Codex,
            fixture("codex_usage_limit.jsonl"),
            "quota-exceeded",
        ),
        (
            CliKind::Codex,
            fixture("codex_not_logged_in.jsonl"),
            "cli-not-logged-in",
        ),
        (
            CliKind::Codex,
            fixture("codex_command_attempt.jsonl"),
            "cli-unsafe",
        ),
        (
            CliKind::Opencode,
            fixture("opencode_bash_attempt.jsonl"),
            "cli-unsafe",
        ),
        (
            CliKind::Opencode,
            fixture("opencode_no_route.jsonl"),
            "model-not-found",
        ),
    ];
    for (kind, script, expected) in cases {
        let brain = fx.brain(kind, &script);
        let mut conv = Conversation::new();
        let (_, emit) = sink();
        let started = Instant::now();
        let r = run_delegated_turn(
            &brain,
            &fx.bridge,
            &fx.mcp,
            &AgentConfig::default(),
            &mut conv,
            input("x", None),
            emit,
            &CancellationToken::new(),
        )
        .await;
        assert_eq!(r.outcome, TurnOutcome::Error, "{script:?}");
        let e = r.error.unwrap();
        assert_eq!(e.kind, expected, "{script:?}: {}", e.message);
        // Far under a turn's deadline; wide enough for Windows, where the
        // fake CLIs of the tests running beside this one start one at a
        // time and each start can take a second.
        assert!(started.elapsed() < Duration::from_secs(30), "fails fast");
        if expected == "cli-not-logged-in" {
            assert!(e.message.contains(kind.login_command()), "{}", e.message);
        }
    }
    // Claude offering a built-in tool is stopped at its first line.
    let d = fx.dir.path();
    let mut init = claude_init();
    init["tools"].as_array_mut().unwrap().push(json!("Bash"));
    let script = claude_script(d, "offered.jsonl", &[init, claude_result("never")]);
    let (_, emit) = sink();
    let r = run_delegated_turn(
        &fx.brain(CliKind::Claude, &script),
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut Conversation::new(),
        input("x", None),
        emit,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(r.error.unwrap().kind, "cli-unsafe");
    // A malformed line is skipped; a stream cut before its end is reported.
    let mut lines = vec![claude_init(), json!({"fake": "raw", "text": "{not json"})];
    lines.extend(claude_delta("m1", "Je commence"));
    lines.push(json!({"fake": "stderr", "text": "socket hang up"}));
    lines.push(json!({"fake": "exit", "code": 1}));
    let script = claude_script(d, "cut.jsonl", &lines);
    let (ev, emit) = sink();
    let mut conv = Conversation::new();
    let r = run_delegated_turn(
        &fx.brain(CliKind::Claude, &script),
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut conv,
        input("x", None),
        emit,
        &CancellationToken::new(),
    )
    .await;
    let e = r.error.unwrap();
    assert_eq!(e.kind, "interrupted", "{}", e.message);
    assert!(e.message.contains("socket hang up"));
    assert_eq!(deltas(&ev), "Je commence");
    assert_eq!(r.answer, "Je commence", "what was said is kept");
    // The session was announced before the cut: the next turn continues it.
    assert!(conv.delegated.is_some());
    // MCP not connected: no turn without the tools.
    let mut init = claude_init();
    init["mcp_servers"] = json!([{"name": "clone-studio", "status": "failed"}]);
    init["tools"] = json!([]);
    let script = claude_script(d, "nomcp.jsonl", &[init, claude_result("x")]);
    let (_, emit) = sink();
    let r = run_delegated_turn(
        &fx.brain(CliKind::Claude, &script),
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut Conversation::new(),
        input("x", None),
        emit,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(r.error.unwrap().kind, "local-model");
    // Not installed.
    let mut brain = fx.brain(CliKind::Claude, &script);
    brain.program = PathBuf::from("/nonexistent/claude");
    let (_, emit) = sink();
    let r = run_delegated_turn(
        &brain,
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut Conversation::new(),
        input("x", None),
        emit,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(r.error.unwrap().kind, "cli-not-found");
    // Codex with a model outside its catalog is refused before running.
    let mut brain = fx.brain(CliKind::Codex, &fixture("codex_tool.jsonl"));
    brain.model = Some("gpt-unknown".into());
    let (_, emit) = sink();
    let r = run_delegated_turn(
        &brain,
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut Conversation::new(),
        input("x", None),
        emit,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(r.error.unwrap().kind, "model-not-found");
    fx.stop().await;
}

#[tokio::test]
async fn speak_once_rule_holds_through_mcp() {
    if !can_fake() {
        return;
    }
    let fx = Fx::new().await;
    let mut lines = vec![claude_init()];
    lines.extend(claude_delta("m1", "Je vais le dire avec ta voix. "));
    lines.push(json!({"type": "stream_event", "event": {"type": "content_block_start",
        "content_block": {"type": "tool_use", "id": "t1", "name": "mcp__clone-studio__speak", "input": {}}}}));
    lines.push(json!({"fake": "mcp", "tool": "speak", "args": {"text": "Bonjour à tous", "voice_id": "demo-fr"}}));
    lines.extend(claude_delta("m2", "C'est fait, je l'ai dit."));
    lines.push(claude_result("C'est fait, je l'ai dit."));
    let script = claude_script(fx.dir.path(), "speak.jsonl", &lines);
    let speaker = Arc::new(FakeSpeaker::default());
    let (_, emit) = sink();
    let r = run_delegated_turn(
        &fx.brain(CliKind::Claude, &script),
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut Conversation::new(),
        input("Dis bonjour à tous avec la voix Démo", Some(&speaker)),
        emit,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(r.outcome, TurnOutcome::Complete, "{:?}", r.error);
    assert!(r.spoke_with_tool);
    assert_eq!(
        fx.studio.spoken.lock().unwrap().as_slice(),
        ["Bonjour à tous"]
    );
    let said = speaker.said.lock().unwrap().join(" ");
    assert!(
        said.contains("Je vais le dire"),
        "the preamble is read: {said}"
    );
    assert!(
        !said.contains("C'est fait"),
        "nothing read after speak: {said}"
    );
    fx.stop().await;
}

#[tokio::test]
async fn cancel_during_a_tool_stops_what_speak_started() {
    if !can_fake() {
        return;
    }
    let fx = Fx::new().await;
    fx.studio.slow_ms.store(5000, Ordering::SeqCst);
    let mut lines = vec![claude_init()];
    lines.push(json!({"fake": "mcp", "tool": "speak", "args": {"text": "Une longue phrase"}}));
    lines.push(claude_result("never"));
    let script = claude_script(fx.dir.path(), "slowtool.jsonl", &lines);
    let cancel = CancellationToken::new();
    let (ev, emit) = sink();
    let (c2, ev2) = (cancel.clone(), ev.clone());
    tokio::spawn(async move {
        for _ in 0..300 {
            let started = ev2
                .lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, AgentEvent::ToolStarted { .. }));
            if started {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        c2.cancel();
    });
    let r = run_delegated_turn(
        &fx.brain(CliKind::Claude, &script),
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut Conversation::new(),
        input("x", None),
        emit,
        &cancel,
    )
    .await;
    assert_eq!(r.outcome, TurnOutcome::Cancelled);
    // Give the bridge's cancelled call a moment to run `stop_speaking`.
    for _ in 0..100 {
        if fx.host.stops.load(Ordering::SeqCst) > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(fx.host.stops.load(Ordering::SeqCst), 1, "stop_speaking ran");
    fx.stop().await;
}

#[tokio::test]
async fn cancel_kills_the_cli_and_stops_speech() {
    if !can_fake() {
        return;
    }
    let fx = Fx::new().await;
    let mut lines = vec![claude_init()];
    lines.extend(claude_delta("m1", "Je commence"));
    lines.push(json!({"fake": "sleep", "secs": 60}));
    lines.push(claude_result("never"));
    let script = claude_script(fx.dir.path(), "hang.jsonl", &lines);
    let brain = fx.brain(CliKind::Claude, &script);
    let cancel = CancellationToken::new();
    let (ev, emit) = sink();
    let c2 = cancel.clone();
    let ev2 = ev.clone();
    // The bound below is on the cancel itself, from the moment it fires:
    // under the suite's load the fake CLI's start alone took seconds
    // (2026-11-27: 8.7 s from spawn to return, the cancel being instant).
    let cancelled_at = Arc::new(std::sync::Mutex::new(None::<Instant>));
    let at = cancelled_at.clone();
    tokio::spawn(async move {
        // Cancel once the first words arrived.
        for _ in 0..1500 {
            if !deltas(&ev2).is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        *at.lock().unwrap() = Some(Instant::now());
        c2.cancel();
    });
    let mut conv = Conversation::new();
    let r = run_delegated_turn(
        &brain,
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut conv,
        input("x", Some(&Arc::new(FakeSpeaker::default()))),
        emit,
        &cancel,
    )
    .await;
    assert_eq!(r.outcome, TurnOutcome::Cancelled);
    let since_cancel = cancelled_at.lock().unwrap().expect("cancelled").elapsed();
    assert!(since_cancel < Duration::from_secs(5), "{since_cancel:?}");
    // No python left behind holding the script.
    assert!(
        none_running(script.to_str().unwrap()),
        "the CLI's process group was killed"
    );
    assert!(!fx.bridge.in_turn());
    // "Je commence" was shown, never said aloud: the history says so, and
    // the CLI (whose own transcript has it) is told with the next request.
    match conv.messages.last() {
        Some(cs_agent::Message::Assistant { text, .. }) => {
            assert_eq!(text, cs_agent::agent::INTERRUPTED_SILENT)
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(conv.cut_answer.as_deref(), Some(""));
    let brain = fx.brain(CliKind::Claude, &fixture("claude_text.jsonl"));
    let (_, emit) = sink();
    run_delegated_turn(
        &brain,
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut conv,
        input("Et alors ?", None),
        emit,
        &CancellationToken::new(),
    )
    .await;
    let stdin = fx.record()["stdin"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(
        stdin.starts_with("(The user interrupted you before hearing")
            && stdin.ends_with("Et alors ?"),
        "{stdin}"
    );
    assert_eq!(conv.cut_answer, None, "said once");
    fx.stop().await;
}

#[tokio::test]
async fn timeouts_end_the_turn() {
    if !can_fake() {
        return;
    }
    let fx = Fx::new().await;
    let mut lines = vec![claude_init()];
    lines.push(json!({"fake": "sleep", "secs": 60}));
    let script = claude_script(fx.dir.path(), "slow.jsonl", &lines);
    let mut brain = fx.brain(CliKind::Claude, &script);
    brain.timeout = Duration::from_millis(800);
    let (_, emit) = sink();
    let r = run_delegated_turn(
        &brain,
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut Conversation::new(),
        input("x", None),
        emit,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(r.error.unwrap().kind, "timeout");
    fx.stop().await;
}

#[tokio::test]
async fn the_private_instance_needs_its_token_and_a_turn() {
    if !can_fake() {
        return;
    }
    let fx = Fx::new().await;
    let (status, body) = post_tool_call(&fx.mcp.url, Some(&fx.mcp.token), "list_voices").await;
    assert_eq!(status, 200);
    assert!(
        body.contains("not in a turn"),
        "no tool outside a turn: {body}"
    );
    let (_, body) = post_tool_call(&fx.mcp.url, Some(&fx.mcp.token), "approve_clone_request").await;
    assert!(body.contains("Unknown tool"), "{body}");
    assert_eq!(
        post_tool_call(&fx.mcp.url, Some("wrong"), "list_voices")
            .await
            .0,
        401
    );
    assert_eq!(
        post_tool_call(&fx.mcp.url, None, "list_voices").await.0,
        401
    );
    let url = fx.mcp.url.clone();
    let port: u16 = url
        .trim_start_matches("http://127.0.0.1:")
        .trim_end_matches("/mcp")
        .parse()
        .unwrap();
    fx.stop().await;
    // Stopped: nothing listens any more.
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
}

/// A minimal HTTP POST of a `tools/call` (no extra dependency): status and
/// body.
async fn post_tool_call(url: &str, token: Option<&str>, tool: &str) -> (u16, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let rest = url.trim_start_matches("http://");
    let (host, path) = rest.split_once('/').unwrap();
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                      "params": {"name": tool, "arguments": {}}})
    .to_string();
    let mut req = format!(
        "POST /{path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\n\
         Accept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2025-06-18\r\n\
         Content-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(t) = token {
        req.push_str(&format!("Authorization: Bearer {t}\r\n"));
    }
    req.push_str("\r\n");
    req.push_str(&body);
    let mut s = tokio::net::TcpStream::connect(host).await.unwrap();
    s.write_all(req.as_bytes()).await.unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    let status = out
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    (status, out)
}

#[tokio::test]
async fn what_is_shown_is_not_read_through_mcp() {
    if !can_fake() {
        return;
    }
    let fx = Fx::new().await;
    let mut lines = vec![claude_init()];
    lines.extend(claude_delta("m1", "Je les affiche. "));
    lines.push(json!({"type": "stream_event", "event": {"type": "content_block_start",
        "content_block": {"type": "tool_use", "id": "t1", "name": "mcp__clone-studio__show_view", "input": {}}}}));
    lines.push(json!({"fake": "mcp", "tool": "show_view", "args": {"view": "settings"}}));
    lines.extend(claude_delta(
        "m2",
        "Voilà les réglages. La voix est Démo, la langue le français, le nom Nova.",
    ));
    lines.push(claude_result(
        "Voilà les réglages. La voix est Démo, la langue le français, le nom Nova.",
    ));
    let script = claude_script(fx.dir.path(), "show.jsonl", &lines);
    let speaker = Arc::new(FakeSpeaker::default());
    let (_, emit) = sink();
    let r = run_delegated_turn(
        &fx.brain(CliKind::Claude, &script),
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut Conversation::new(),
        input("Affiche les réglages", Some(&speaker)),
        emit,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(r.outcome, TurnOutcome::Complete, "{:?}", r.error);
    let said = speaker.said.lock().unwrap().join(" ");
    assert!(said.contains("Je les affiche"), "{said}");
    assert!(said.contains("Voilà les réglages."), "{said}");
    assert!(!said.contains("Nova"), "the list is not read: {said}");
    assert!(r.answer.contains("Nova"), "kept: {}", r.answer);
    fx.stop().await;
}

/// The session of 2026-11-26: Codex 0.172.0 refused `request_voice_deletion`
/// ("MCP tool call requires approval, but approval policy is never"). The
/// fake Codex applies that rule (destructive or open-world annotations need
/// an approval, unless the server is pre-approved): with the command the
/// app builds the request reaches our server.
#[tokio::test]
async fn codex_lets_the_deletion_request_through() {
    if !can_fake() {
        return;
    }
    let fx = Fx::new().await;
    let brain = fx.brain(CliKind::Codex, &fixture("codex_delete.jsonl"));
    let mut conv = Conversation::new();
    let (_ev, emit) = sink();
    let r = run_delegated_turn(
        &brain,
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut conv,
        input("Efface la voix Demo", None),
        emit,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(r.outcome, TurnOutcome::Complete, "{:?}", r.error);
    let rec = fx.record();
    let call = &rec["mcp_calls"][0];
    assert!(call.get("refused").is_none(), "{call}");
    assert_eq!(call["result"]["status"], 200, "{call}");
    fx.stop().await;
}

// ------------------------------------------------- Antigravity CLI (ACP)

const AGY_SESSION: &str = "33333333-4444-4555-8666-777777777777";

/// A plan for the fake `agy acp` (tests/fake_acp.py).
fn agy_plan(dir: &Path, name: &str, plan: Value) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, plan.to_string()).unwrap();
    p
}

async fn agy_turn(
    fx: &Fx,
    plan: &Path,
    conv: &mut Conversation,
    text: &str,
) -> cs_agent::TurnReport {
    let brain = fx.brain(CliKind::Agy, plan);
    let (_, emit) = sink();
    run_delegated_turn(
        &brain,
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        conv,
        input(text, None),
        emit,
        &CancellationToken::new(),
    )
    .await
}

fn agy_requests(rec: &Value, method: &str) -> Vec<Value> {
    rec["requests"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["method"] == method)
        .map(|r| r["params"].clone())
        .collect()
}

#[tokio::test]
async fn agy_turn_end_to_end_restricted_and_resumed() {
    if !can_fake() {
        return;
    }
    let fx = Fx::new().await;
    let plan = agy_plan(
        fx.dir.path(),
        "agy_tool.json",
        json!({
            "session": AGY_SESSION,
            "turn": [
                {"thought": "The voices are asked for."},
                {"text": "Tu as "},
                {"mcp": "list_voices", "args": {}},
                {"raw": "not a message"},
                {"raw": "{\"jsonrpc\": \"2.0\", \"method\": \"other/notice\"}"},
                {"request": "fs/read_text_file"},
                {"text": "deux voix."},
            ],
            "usage": {"inputTokens": 900, "outputTokens": 12, "cachedReadTokens": 300,
                      "thoughtTokens": 4, "totalTokens": 1216},
        }),
    );
    let brain = fx.brain(CliKind::Agy, &plan);
    let mut conv = Conversation::new();
    let (ev, emit) = sink();
    let r = run_delegated_turn(
        &brain,
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut conv,
        input("Quelles voix ai-je ?", None),
        emit,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(r.outcome, TurnOutcome::Complete, "{:?}", r.error);
    assert_eq!(r.answer, "Tu as deux voix.");
    assert_eq!(deltas(&ev), r.answer);
    assert_eq!(r.tool_calls.len(), 1);
    assert_eq!(
        (r.tool_calls[0].name.as_str(), r.tool_calls[0].ok),
        ("list_voices", true)
    );
    let usage = r.usage.unwrap();
    assert_eq!((usage.input_tokens, usage.output_tokens), (1200, 12));
    assert_eq!(
        conv.delegated
            .as_ref()
            .map(|d| (d.kind, d.session.as_str())),
        Some((ProviderKind::AgyCli, AGY_SESSION))
    );

    let rec = fx.record();
    let args: Vec<String> = serde_json::from_value(rec["args"].clone()).unwrap();
    assert_eq!(args[..3], ["acp", "--agent", "clone-studio-brain"]);
    assert!(args.contains(&"--include-default-customizations=false".into()));
    assert!(!args.iter().any(|a| a == "--login" || a.contains("skip")));
    assert_eq!(
        rec["cwd"].as_str().unwrap(),
        plain(&fx.dir.path().join("cwd").canonicalize().unwrap())
    );
    // The agent of the session: restricted, the prompt as its body, no
    // address and no token in it.
    let agent = rec["agent_file"].as_str().unwrap();
    assert!(
        agent.starts_with("---\nname: clone-studio-brain\n"),
        "{agent}"
    );
    assert!(agent.contains("excludeDefaultComponents: true\n"));
    assert!(agent.contains("tools: []\nmcpServers:\n  - name: clone-studio\n---\n"));
    assert!(agent.contains(SYSTEM));
    assert!(!agent.contains(&fx.mcp.token) && !agent.contains("127.0.0.1"));
    // Removed with the turn.
    assert!(
        !fx.dir
            .path()
            .join("cwd/.agents/agents/clone-studio-brain.md")
            .exists()
    );
    // The token is not in the environment nor on the command line.
    let env: Vec<String> = serde_json::from_value(rec["env"].clone()).unwrap();
    assert!(!env.iter().any(|k| k == cs_agent::cli::TOKEN_ENV
        || k == "ANTHROPIC_API_KEY"
        || k == "OPENAI_API_KEY"));
    assert!(!args.iter().any(|a| a.contains(&fx.mcp.token)));
    // Nothing of the client's is offered.
    let init = &agy_requests(&rec, "initialize")[0];
    assert_eq!(init["clientCapabilities"]["terminal"], false);
    assert_eq!(init["clientCapabilities"]["fs"]["readTextFile"], false);
    assert_eq!(init["clientCapabilities"]["fs"]["writeTextFile"], false);
    // The session gets our server alone.
    let new = &agy_requests(&rec, "session/new")[0];
    let servers = new["mcpServers"].as_array().unwrap();
    assert_eq!(servers.len(), 1);
    assert_eq!(servers[0]["name"], "clone-studio");
    assert_eq!(servers[0]["url"], fx.mcp.url.as_str());
    assert_eq!(
        servers[0]["headers"][0]["value"],
        format!("Bearer {}", fx.mcp.token)
    );
    assert_eq!(
        agy_requests(&rec, "session/set_model")[0]["modelId"],
        "gemini-4-neon-low"
    );
    let prompt = &agy_requests(&rec, "session/prompt")[0];
    assert_eq!(prompt["prompt"][0]["text"], "Quelles voix ai-je ?");
    // Our tool was allowed once, and ran through the private instance.
    assert_eq!(
        rec["permissions"][0]["name"],
        "mcp_clone-studio_list_voices"
    );
    assert_eq!(rec["permissions"][0]["outcome"]["optionId"], "allow");
    assert_eq!(rec["mcp_calls"][0]["result"]["status"], 200);
    // A request for the client's files was refused.
    assert_eq!(agy_requests(&rec, "(answer)")[0]["code"], -32601);
    // It ended by itself, stdin closed: the session is saved.
    assert_eq!(rec["stdin_closed"], true);

    // The next turn continues the session; its tool goes through the
    // program's one tool for every MCP server.
    let plan = agy_plan(
        fx.dir.path(),
        "agy_generic.json",
        json!({
            "turn": [{"mcp": "list_voices", "generic": true}, {"text": "Deux."}],
            "usage": {"inputTokens": 5, "outputTokens": 2},
        }),
    );
    let r = agy_turn(&fx, &plan, &mut conv, "Et ensuite ?").await;
    assert_eq!(r.outcome, TurnOutcome::Complete, "{:?}", r.error);
    let rec = fx.record();
    assert!(agy_requests(&rec, "session/new").is_empty());
    assert_eq!(rec["permissions"][0]["name"], "call_mcp_tool");
    assert_eq!(rec["permissions"][0]["outcome"]["optionId"], "allow");
    assert_eq!(rec["mcp_calls"][0]["result"]["status"], 200);
    let resume = &agy_requests(&rec, "session/resume")[0];
    assert_eq!(resume["sessionId"], AGY_SESSION);
    assert_eq!(resume["mcpServers"][0]["name"], "clone-studio");
    assert_eq!(
        agy_requests(&rec, "session/prompt")[0]["sessionId"],
        AGY_SESSION
    );
    assert!(none_running(plan.to_str().unwrap()));
    fx.stop().await;
}

#[tokio::test]
async fn agy_session_that_is_not_restricted_never_gets_the_prompt() {
    if !can_fake() {
        return;
    }
    let fx = Fx::new().await;
    // The default agent's commands: the program fell back to it.
    let plan = agy_plan(
        fx.dir.path(),
        "agy_default.json",
        json!({
            "commands": ["goal", "compact", "schedule", "browser", "plan", "grill-me", "learn"],
            "turn": [{"text": "never"}],
        }),
    );
    let r = agy_turn(&fx, &plan, &mut Conversation::new(), "x").await;
    assert_eq!(r.error.unwrap().kind, "cli-unsafe");
    let rec = fx.record();
    assert!(agy_requests(&rec, "session/prompt").is_empty());
    assert!(none_running(plan.to_str().unwrap()));
    fx.stop().await;
}

#[tokio::test]
async fn agy_tools_of_its_own_end_the_run() {
    if !can_fake() {
        return;
    }
    let fx = Fx::new().await;
    // It asks for one of its tools: refused, and the run ends.
    let plan = agy_plan(
        fx.dir.path(),
        "agy_shell.json",
        json!({"turn": [{"permission": "run_command"}, {"sleep": 60}, {"text": "never"}]}),
    );
    let started = Instant::now();
    let r = agy_turn(&fx, &plan, &mut Conversation::new(), "x").await;
    assert_eq!(r.error.unwrap().kind, "cli-unsafe");
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(none_running(plan.to_str().unwrap()));
    let rec = fx.record();
    if let Some(p) = rec["permissions"].get(0) {
        assert_eq!(p["name"], "run_command");
        assert_eq!(p["outcome"]["optionId"], "deny", "{p}");
    }
    // One of its tools starts without asking: the run ends at once.
    let plan = agy_plan(
        fx.dir.path(),
        "agy_search.json",
        json!({"turn": [{"tool_call": "search_web"}, {"sleep": 60}, {"text": "never"}]}),
    );
    let started = Instant::now();
    let r = agy_turn(&fx, &plan, &mut Conversation::new(), "x").await;
    assert_eq!(r.error.unwrap().kind, "cli-unsafe");
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(none_running(plan.to_str().unwrap()));
    // A tool of another MCP server is not ours either.
    let plan = agy_plan(
        fx.dir.path(),
        "agy_other.json",
        json!({"turn": [{"permission": "mcp_other-server_list_voices"}, {"sleep": 60}]}),
    );
    let r = agy_turn(&fx, &plan, &mut Conversation::new(), "x").await;
    assert_eq!(r.error.unwrap().kind, "cli-unsafe");
    assert!(fx.record()["mcp_calls"].as_array().unwrap().is_empty());
    let plan = agy_plan(
        fx.dir.path(),
        "agy_other_generic.json",
        json!({"turn": [
            {"mcp": "list_voices", "generic": true, "server": "other-server"},
            {"sleep": 60},
        ]}),
    );
    let r = agy_turn(&fx, &plan, &mut Conversation::new(), "x").await;
    assert_eq!(r.error.unwrap().kind, "cli-unsafe");
    assert!(fx.record()["mcp_calls"].as_array().unwrap().is_empty());
    fx.stop().await;
}

#[tokio::test]
async fn agy_failures_are_typed() {
    if !can_fake() {
        return;
    }
    let fx = Fx::new().await;
    for (name, plan, kind) in [
        (
            "agy_signed_out.json",
            json!({"open_error": {"code": -32000, "message": "Authentication required"}}),
            "cli-not-logged-in",
        ),
        (
            "agy_model.json",
            json!({"model_error": {"code": -32602, "message": "Unknown model ID"}}),
            "model-not-found",
        ),
        (
            "agy_quota.json",
            json!({"turn": [{"text": "\n\u{26a0} You exceeded your current quota.\n"}]}),
            "quota-exceeded",
        ),
        (
            "agy_crash.json",
            json!({"turn": [{"stderr": "panic: boom"}, {"exit": 3}]}),
            "interrupted",
        ),
        ("agy_protocol.json", json!({"protocol": 2}), "protocol"),
    ] {
        let plan = agy_plan(fx.dir.path(), name, plan);
        let mut conv = Conversation::new();
        let r = agy_turn(&fx, &plan, &mut conv, "x").await;
        assert_eq!(r.error.expect(name).kind, kind, "{name}");
        assert!(none_running(plan.to_str().unwrap()), "{name}");
    }
    // A session that is gone is replaced by a new one.
    let plan = agy_plan(
        fx.dir.path(),
        "agy_gone.json",
        json!({
            "session": AGY_SESSION,
            "resume_error": {"code": -32603, "message": "Failed to read session"},
            "turn": [{"text": "D'accord."}],
            "usage": {"inputTokens": 5, "outputTokens": 2},
        }),
    );
    let mut conv = Conversation::new();
    conv.delegated = Some(cs_agent::delegated::DelegatedSession::resumed(
        ProviderKind::AgyCli,
        "99999999-4444-4555-8666-777777777777".into(),
        SYSTEM,
    ));
    let r = agy_turn(&fx, &plan, &mut conv, "x").await;
    assert_eq!(r.outcome, TurnOutcome::Complete, "{:?}", r.error);
    let rec = fx.record();
    assert_eq!(agy_requests(&rec, "session/resume").len(), 1);
    assert_eq!(agy_requests(&rec, "session/new").len(), 1);
    assert_eq!(conv.delegated.unwrap().session, AGY_SESSION);
    fx.stop().await;
}

#[tokio::test]
async fn agy_cancel_tells_the_session_and_leaves_no_process() {
    if !can_fake() {
        return;
    }
    let fx = Fx::new().await;
    let plan = agy_plan(
        fx.dir.path(),
        "agy_hang.json",
        json!({"turn": [{"text": "Je commence"}, {"sleep": 60}, {"text": "never"}]}),
    );
    let brain = fx.brain(CliKind::Agy, &plan);
    let cancel = CancellationToken::new();
    let (ev, emit) = sink();
    let c2 = cancel.clone();
    let ev2 = ev.clone();
    let cancelled_at = Arc::new(std::sync::Mutex::new(None::<Instant>));
    let at = cancelled_at.clone();
    tokio::spawn(async move {
        for _ in 0..1500 {
            if !deltas(&ev2).is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        *at.lock().unwrap() = Some(Instant::now());
        c2.cancel();
    });
    let mut conv = Conversation::new();
    let r = run_delegated_turn(
        &brain,
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut conv,
        input("x", None),
        emit,
        &cancel,
    )
    .await;
    assert_eq!(r.outcome, TurnOutcome::Cancelled);
    let since_cancel = cancelled_at.lock().unwrap().expect("cancelled").elapsed();
    assert!(since_cancel < Duration::from_secs(8), "{since_cancel:?}");
    assert!(none_running(plan.to_str().unwrap()));
    assert!(!fx.bridge.in_turn());
    // The session was told, so that it stops and saves what it has.
    assert_eq!(fx.record()["cancelled"], true);

    // A turn that outlasts its time ends too, and its process with it.
    let mut brain = fx.brain(CliKind::Agy, &plan);
    brain.timeout = Duration::from_millis(1500);
    let (_, emit) = sink();
    let r = run_delegated_turn(
        &brain,
        &fx.bridge,
        &fx.mcp,
        &AgentConfig::default(),
        &mut Conversation::new(),
        input("x", None),
        emit,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(r.error.unwrap().kind, "timeout");
    assert!(none_running(plan.to_str().unwrap()));
    fx.stop().await;
}

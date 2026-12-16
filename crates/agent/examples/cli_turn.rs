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

//! The assistant with a vendor CLI as its brain (Claude Code, Codex,
//! Antigravity CLI or opencode, on your own sign-in), in a terminal, with fake Clone Studio tools (two demo
//! voices; speech is printed, nothing is played). Each prompt is a real
//! turn and uses your subscription's quota.
//!
//! ```sh
//! cargo run -p cs-agent --example cli_turn --features cs-engine/metal -- \
//!   --cli claude|codex|agy|opencode [--program /path/to/cli] [--model sonnet] [--effort low] \
//!   [--lang fr|en] --prompt "Réponds juste: ok" [--prompt "Et ensuite ?"]...
//! ```
//!
//! `--web` allows the CLI's own web tools (setting `assistant.web`).
//! `--dry-run` runs nothing: it prints the command line a turn would use
//! (token hidden) and leaves its private files in the temporary folder, to
//! inspect them or point the CLI at a local fake API.
//!
//! opencode needs `--model provider/model` (one of `opencode models`); the
//! sessions its turns made are deleted at the end, as the app does.

use async_trait::async_trait;
use cs_agent::cli::brain::CliBrain;
use cs_agent::cli::{CliKind, command, discover, models};
use cs_agent::delegated::{TurnBridge, run_delegated_turn, start_private_mcp};
use cs_agent::speech::{Speaker, Utterance};
use cs_agent::{
    AgentConfig, AgentEvent, Conversation, PromptLanguage, SpeechPlan, ToolRegistry, TurnInput,
    VoiceBrief,
};
use cs_engine::stt::registry::STT_MODELS;
use cs_engine::{ModelId, ModelInfo, SttModelInfo, Transcription, VoiceMeta};
use cs_server::clone_queue::{CloneQueue, Notify};
use cs_server::{AgentCloneQueue, ApiResult, Generated, Studio, Tools};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

fn voice(id: &str, name: &str, language: &str, model: ModelId) -> VoiceMeta {
    VoiceMeta {
        id: id.into(),
        name: name.into(),
        language: language.into(),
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

fn voices() -> Vec<VoiceMeta> {
    vec![
        voice("b7d24e10", "John", "fr", ModelId::Zonos3Mini),
        voice("a1f3c9e2", "Alice", "fr", ModelId::Omnivoice),
    ]
}

struct DemoStudio {
    dir: PathBuf,
}

#[async_trait]
impl Studio for DemoStudio {
    async fn voices(&self) -> Vec<VoiceMeta> {
        voices()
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
        println!("\n  [speak tool] {voice_id}: {text}");
        Ok(Generated {
            clip_id: "demo".into(),
            wav_path: self.dir.join("demo.wav"),
            duration_secs: 1.0,
            voice_id: voice_id.into(),
            voice_name: "demo".into(),
            language: "fr".into(),
            model: ModelId::Zonos3Mini,
            generate_secs: 0.1,
        })
    }
    async fn transcribe(&self, _s: Vec<f32>, _l: Option<String>) -> ApiResult<Transcription> {
        Err(cs_server::ApiError::unavailable(
            "no speech-to-text in this demo",
        ))
    }
}

struct PrintSpeaker(Instant);

#[async_trait]
impl Speaker for PrintSpeaker {
    async fn synthesize(&self, _voice: &str, text: &str) -> Result<Utterance, String> {
        Ok(Utterance {
            wav: PathBuf::from("/dev/null"),
            text: text.into(),
            duration_secs: 0.0,
            generate_secs: 0.0,
        })
    }
    async fn play(&self, u: &Utterance) -> Result<(), String> {
        eprintln!(
            "  [{:5.2} s, said] {}",
            self.0.elapsed().as_secs_f64(),
            u.text
        );
        Ok(())
    }
    async fn stop(&self) {}
}

fn arg(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1).cloned())
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let kind = match arg(&args, "--cli").as_deref() {
        Some("codex") => CliKind::Codex,
        Some("claude") => CliKind::Claude,
        Some("agy") => CliKind::Agy,
        Some("opencode") => CliKind::Opencode,
        _ => {
            eprintln!("--cli claude|codex|agy|opencode is required");
            std::process::exit(2);
        }
    };
    let prompts: Vec<String> = args
        .iter()
        .enumerate()
        .filter(|(_, a)| *a == "--prompt")
        .filter_map(|(i, _)| args.get(i + 1).cloned())
        .collect();
    let lang = PromptLanguage::from_code(&arg(&args, "--lang").unwrap_or_else(|| "fr".into()));
    let home = cs_agent::cli::platform::user_home().expect("home folder");
    let tmp = tempfile::tempdir().expect("temp dir");
    let cwd = tmp.path().join("cwd");
    std::fs::create_dir_all(&cwd).unwrap();

    let status = discover::probe(kind, arg(&args, "--program").as_deref(), &home, &cwd).await;
    println!(
        "{} status: {}",
        kind.name(),
        serde_json::to_string(&status).unwrap()
    );
    let Some(program) = status.path.clone().map(PathBuf::from) else {
        std::process::exit(1);
    };
    let env: cs_agent::cli::brain::EnvFn = Arc::new(|k| std::env::var_os(k));
    let (catalog, model) = match kind {
        CliKind::Claude => (None, arg(&args, "--model").or(Some("sonnet".into()))),
        // Its default model unless one of `agy models` is named.
        CliKind::Agy => (None, arg(&args, "--model")),
        CliKind::Opencode => (None, arg(&args, "--model")),
        CliKind::Codex => {
            let t = Instant::now();
            let c = models::fetch_codex_catalog(&program, &home, &cwd, &|k| std::env::var_os(k))
                .await
                .expect("codex catalog");
            let listed = models::codex_models(&c);
            println!(
                "codex models ({:.2} s): {:?}",
                t.elapsed().as_secs_f64(),
                listed
                    .iter()
                    .map(|m| (&m.id, &m.efforts))
                    .collect::<Vec<_>>()
            );
            let m = arg(&args, "--model").or_else(|| listed.first().map(|m| m.id.clone()));
            (Some(c), m)
        }
    };

    let notify: Notify = Arc::new(|_| {});
    let queue = Arc::new(CloneQueue::new(tmp.path().join("clone-requests"), notify));
    let tools = Tools::new(
        Arc::new(DemoStudio {
            dir: tmp.path().to_path_buf(),
        }),
        None,
        AgentCloneQueue::new(queue),
    );
    let bridge = TurnBridge::new(ToolRegistry::studio(tools.clone()));
    let (server, mcp) = start_private_mcp(tools, bridge.clone()).await.expect("MCP");
    let brain = CliBrain {
        developer: false,
        kind,
        program,
        model,
        effort: arg(&args, "--effort").or(Some("low".into())),
        home,
        cwd,
        run_dir: tmp.path().join("run"),
        codex_catalog: catalog,
        registry: None,
        timeout: Duration::from_secs(300),
        env,
    };
    let briefs: Vec<VoiceBrief> = voices()
        .iter()
        .map(|v| VoiceBrief {
            id: v.id.clone(),
            name: v.name.clone(),
            language: v.language.clone(),
            model: v.model.display_name().to_string(),
            fast: true,
            available: true,
        })
        .collect();
    let system = cs_agent::system_prompt(lang, &briefs, Some("b7d24e10"));

    let web = args.iter().any(|a| a == "--web");
    if args.iter().any(|a| a == "--dry-run") {
        let files = command::RunFiles::in_dir(&brain.run_dir);
        std::fs::create_dir_all(&brain.run_dir).unwrap();
        command::write_private(&files.system_prompt, &system).unwrap();
        command::write_private(&files.mcp_config, &command::claude_mcp_config(&mcp.url)).unwrap();
        if let Some(c) = &brain.codex_catalog {
            let patched = command::codex_catalog(c, &system).unwrap();
            command::write_private(&files.codex_catalog, &patched.to_string()).unwrap();
        }
        let a = command::args(&command::TurnArgs {
            kind,
            model: brain.model.as_deref(),
            effort: brain.effort.as_deref(),
            resume: None,
            mcp_url: &mcp.url,
            files: &files,
            web,
            images: &[],
        })
        .unwrap();
        println!("program: {}", brain.program.display());
        println!(
            "args: {}",
            serde_json::to_string(&a.iter().map(|s| s.to_string_lossy()).collect::<Vec<_>>())
                .unwrap()
        );
        // This demo server's token, for running the command by hand.
        command::write_private(&brain.run_dir.join("token"), &mcp.token).unwrap();
        println!(
            "MCP: {} (token: run/token, to pass as ${})",
            mcp.url,
            cs_agent::cli::TOKEN_ENV
        );
        println!(
            "files kept in {}; press Enter to stop the MCP server",
            brain.run_dir.display()
        );
        let _ = std::io::stdin().read_line(&mut String::new());
        let _ = tmp.keep();
        server.stop().await;
        return;
    }
    let mut conv = Conversation::new();
    for p in prompts {
        let t0 = Instant::now();
        println!("\n> {p}");
        let emit: cs_agent::EventSink = Arc::new(move |e: AgentEvent| match e {
            AgentEvent::Delta { text } => {
                print!("{text}");
                let _ = std::io::stdout().flush();
            }
            AgentEvent::ToolStarted { summary, .. } => {
                println!("\n  [{:5.2} s, tool] {summary}", t0.elapsed().as_secs_f64())
            }
            AgentEvent::ToolFinished { ok, result, .. } => {
                println!(
                    "  [{:5.2} s, {}] {result}",
                    t0.elapsed().as_secs_f64(),
                    if ok { "ok" } else { "error" }
                )
            }
            AgentEvent::Provider(n) => println!("\n  [notice] {n:?}"),
            _ => {}
        });
        let r = run_delegated_turn(
            &brain,
            &bridge,
            &mcp,
            &AgentConfig::default(),
            &mut conv,
            TurnInput {
                user_text: p,
                system_prompt: system.clone(),
                web,
                images: Vec::new(),
                app_state: None,
                language: lang,
                speech: Some(SpeechPlan {
                    speaker: Arc::new(PrintSpeaker(t0)),
                    voice_id: "b7d24e10".into(),
                    stream_sentences: true,
                    display_mutes: true,
                }),
            },
            emit,
            &CancellationToken::new(),
        )
        .await;
        println!(
            "\n  outcome {:?}, first text {:?} s, total {:.2} s, usage {:?}, session {:?}, error {:?}",
            r.outcome,
            r.timings
                .first_token_secs
                .map(|s| (s * 100.0).round() / 100.0),
            r.timings.total_secs,
            r.usage,
            conv.delegated.as_ref().map(|d| d.session.clone()),
            r.error
        );
    }
    if kind == CliKind::Opencode
        && let Some(d) = &conv.delegated
    {
        let empty = tmp.path().join("opencode-empty");
        std::fs::create_dir_all(&empty).unwrap();
        let left = models::delete_opencode_sessions(
            &brain.program,
            &brain.home,
            &brain.cwd,
            &empty,
            std::slice::from_ref(&d.session),
            &|k| std::env::var_os(k),
        )
        .await;
        println!("opencode session deleted: {}", left.is_empty());
    }
    server.stop().await;
}

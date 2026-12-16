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

//! The assistant in a terminal, against a real `llama-server` and model,
//! with fake Clone Studio tools (three demo voices like the trial's; speech
//! and playback are printed, nothing is recorded or played).
//!
//! ```sh
//! cargo run -p cs-agent --example terminal --features cs-engine/metal -- \
//!   --server ~/Dev/llm-trial/downloads/llama-b12588/x/llama-b12588/llama-server \
//!   --model ~/Dev/llm-trial/downloads/gemma-4-12b-it-Q4_K_M/gemma-4-12b-it-Q4_K_M.gguf \
//!   [--model-id gemma-4-12b-it-q4_k_m] [--lang fr|en] [--thinking] \
//!   [--prompt "Dis bonjour avec la voix rapide."]...
//! ```
//!
//! The server is started by the engine's own process manager (same flags as
//! the app), on a free loopback port with a random key, and killed at exit.
//! Without `--prompt`, lines typed on stdin are the user's turns (`/new`
//! starts a new conversation, `/quit` ends). Gemma needs ~8-9.5 GB of memory.

use async_trait::async_trait;
use cs_agent::provider::local::{FixedServer, LocalProvider, sampling_json};
use cs_agent::speech::{Speaker, Utterance};
use cs_agent::{
    Agent, AgentEvent, Conversation, PromptLanguage, SpeechPlan, ToolRegistry, TurnInput,
    VoiceBrief,
};
use cs_engine::llm::{LlmServer, LlmServerConfig, llm_model};
use cs_engine::stt::registry::STT_MODELS;
use cs_engine::{ModelId, ModelInfo, SttModelInfo, Transcription, VoiceMeta};
use cs_server::clone_queue::{CloneEvent, CloneQueue, Notify};
use cs_server::{AgentCloneQueue, ApiResult, Generated, HostAudio, Recorded, Studio, Tools};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncBufReadExt;
use tokio_util::sync::CancellationToken;

const VOICES: [(&str, &str, &str, ModelId); 3] = [
    ("a1f3c9e2", "Alice", "fr", ModelId::Omnivoice),
    ("b7d24e10", "John", "fr", ModelId::Zonos3Mini),
    ("c90e5b77", "English me", "en", ModelId::Omnivoice),
];

fn voice_meta(i: usize) -> VoiceMeta {
    let (id, name, language, model) = VOICES[i];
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

struct DemoStudio {
    dir: PathBuf,
}

#[async_trait]
impl Studio for DemoStudio {
    async fn voices(&self) -> Vec<VoiceMeta> {
        (0..VOICES.len()).map(voice_meta).collect()
    }
    async fn models(&self) -> Vec<ModelInfo> {
        vec![
            ModelInfo::new(ModelId::Omnivoice, true),
            ModelInfo::new(ModelId::Zonos3Mini, true),
        ]
    }
    async fn stt_models(&self) -> Vec<SttModelInfo> {
        vec![SttModelInfo::new(&STT_MODELS[0], true, true)]
    }
    async fn last_voice_id(&self) -> Option<String> {
        Some(VOICES[0].0.into())
    }
    async fn generate(&self, voice_id: &str, text: &str) -> ApiResult<Generated> {
        let i = VOICES
            .iter()
            .position(|v| v.0 == voice_id)
            .ok_or_else(|| cs_server::ApiError::not_found("This voice does not exist any more."))?;
        println!(
            "    [speak tool] voice {voice_id} ({}): {text:?}",
            VOICES[i].1
        );
        Ok(Generated {
            clip_id: "1700000000000".into(),
            wav_path: self.dir.join("1700000000000.wav"),
            duration_secs: text.split_whitespace().count() as f64 * 0.4,
            voice_id: voice_id.into(),
            voice_name: VOICES[i].1.into(),
            language: VOICES[i].2.into(),
            model: VOICES[i].3,
            generate_secs: 0.5,
        })
    }
    async fn transcribe(
        &self,
        samples: Vec<f32>,
        _language: Option<String>,
    ) -> ApiResult<Transcription> {
        Ok(Transcription {
            model_id: "demo".into(),
            text: "Remember to call the garage before six.".into(),
            audio_secs: samples.len() as f64 / 16_000.0,
            load_secs: None,
            transcribe_secs: 0.2,
        })
    }
}

struct DemoHost;

#[async_trait]
impl HostAudio for DemoHost {
    async fn play(&self, _: &Generated) -> ApiResult<()> {
        Ok(())
    }
    async fn stop(&self) -> ApiResult<bool> {
        println!("    [stop_speaking]");
        Ok(true)
    }
    async fn record(&self, secs: f32) -> ApiResult<Recorded> {
        Ok(Recorded {
            samples: vec![0.0; (secs * 16_000.0) as usize],
            sample_rate: 16_000,
        })
    }
}

/// Prints the sentences the assistant would say.
struct PrintSpeaker;

#[async_trait]
impl Speaker for PrintSpeaker {
    async fn synthesize(&self, _voice: &str, text: &str) -> Result<Utterance, String> {
        Ok(Utterance {
            wav: PathBuf::new(),
            text: text.into(),
            duration_secs: 0.0,
            generate_secs: 0.0,
        })
    }
    async fn play(&self, u: &Utterance) -> Result<(), String> {
        println!("    [assistant voice] {}", u.text);
        Ok(())
    }
    async fn stop(&self) {}
}

async fn run(
    agent: &Agent,
    conv: &mut Conversation,
    text: String,
    system: &str,
    lang: PromptLanguage,
    sink: cs_agent::EventSink,
) {
    println!("> {text}");
    let r = agent
        .run_turn(
            conv,
            TurnInput {
                user_text: text,
                system_prompt: system.to_string(),
                web: false,
                images: Vec::new(),
                app_state: None,
                language: lang,
                speech: Some(SpeechPlan {
                    speaker: Arc::new(PrintSpeaker),
                    voice_id: "b7d24e10".into(),
                    stream_sentences: true,
                    display_mutes: true,
                }),
            },
            sink,
            &CancellationToken::new(),
        )
        .await;
    println!(
        "\n  = {:?}, {} step(s), first token {:.2} s, text {:.2} s, total {:.2} s{}\n",
        r.outcome,
        r.timings.steps,
        r.timings.first_token_secs.unwrap_or(0.0),
        r.timings.text_secs,
        r.timings.total_secs,
        r.error
            .map(|e| format!(", error {}: {}", e.kind, e.message))
            .unwrap_or_default()
    );
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn expand(p: &str) -> PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => cs_agent::cli::platform::user_home()
            .unwrap_or_default()
            .join(rest),
        None => PathBuf::from(p),
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (Some(server), Some(gguf)) = (arg(&args, "--server"), arg(&args, "--model")) else {
        eprintln!(
            "usage: terminal --server <llama-server> --model <gguf> [--model-id id] [--lang fr|en] [--thinking] [--prompt text]..."
        );
        std::process::exit(2);
    };
    let model_id = arg(&args, "--model-id").unwrap_or_else(|| "gemma-4-12b-it-q4_k_m".into());
    let Some(model) = llm_model(&model_id) else {
        eprintln!("unknown model id {model_id}");
        std::process::exit(2);
    };
    let lang = PromptLanguage::from_code(&arg(&args, "--lang").unwrap_or_else(|| "fr".into()));
    let thinking = args.iter().any(|a| a == "--thinking");
    let prompts: Vec<String> = args
        .windows(2)
        .filter(|w| w[0] == "--prompt")
        .map(|w| w[1].clone())
        .collect();

    let server = expand(&server);
    let lib_dir = server.parent().map(PathBuf::from).unwrap_or_default();
    let tmp = std::env::temp_dir().join(format!("cs-agent-terminal-{}", std::process::id()));
    // As in the app: the server is recorded and (on Windows) put in its Job
    // Object, so killing this example does not leave it running.
    let _ = std::fs::create_dir_all(&tmp);
    let registry = Arc::new(cs_engine::children::ChildRegistry::new(
        tmp.join("children.json"),
    ));
    let llm = LlmServer::new(LlmServerConfig {
        program: server.clone(),
        env: vec![("DYLD_LIBRARY_PATH".into(), lib_dir.into_os_string())],
        start_timeout: Duration::from_secs(300),
        log: Arc::new(|_| {}),
        registry: Some(registry),
    });
    println!("Starting llama-server with {} ...", model.name);
    let endpoint = match llm.start(model, &expand(&gguf)).await {
        Ok(e) => e,
        Err(e) => {
            eprintln!("could not start llama-server: {e}");
            std::process::exit(1);
        }
    };
    println!(
        "Ready in {:.1} s on {}.\n",
        endpoint.load_secs.unwrap_or(0.0),
        endpoint.base_url
    );

    let notify: Notify = Arc::new(|e| {
        if let CloneEvent::Added(r) = e {
            println!(
                "    [clone request {} queued: {:?}, waiting for the user's approval in the app]",
                r.id, r.name
            );
        }
    });
    let queue = Arc::new(CloneQueue::new(tmp.join("clone-requests"), notify));
    let tools = Tools::new(
        Arc::new(DemoStudio { dir: tmp.clone() }),
        Some(Arc::new(DemoHost)),
        AgentCloneQueue::new(queue),
    );
    let fixed = Arc::new(FixedServer {
        base_url: format!("{}/v1", endpoint.base_url),
        api_key: endpoint.api_key.clone(),
        model: endpoint.model_id.to_string(),
        context_tokens: endpoint.context_size,
        sampling: sampling_json(&endpoint.sampling),
    });
    let provider = Arc::new(LocalProvider::new(fixed, thinking));
    let agent = Agent::new(provider, ToolRegistry::studio(tools));
    let briefs: Vec<VoiceBrief> = VOICES
        .iter()
        .map(|(id, name, language, model)| VoiceBrief {
            id: (*id).into(),
            name: (*name).into(),
            language: (*language).into(),
            model: model.display_name().to_string(),
            fast: *model == ModelId::Zonos3Mini,
            available: true,
        })
        .collect();
    let assistant_voice = "b7d24e10";
    let system = cs_agent::system_prompt(lang, &briefs, Some(assistant_voice));

    let mut conv = Conversation::new();
    let sink: cs_agent::EventSink = Arc::new(|e| match e {
        AgentEvent::Delta { text } => {
            print!("{text}");
            let _ = std::io::stdout().flush();
        }
        AgentEvent::ToolStarted { summary, .. } => println!("\n  -> {summary}"),
        AgentEvent::ToolFinished { ok, result, .. } => {
            println!("  <- {} {result}", if ok { "ok" } else { "error" })
        }
        AgentEvent::Provider(n) => println!("  [{n:?}]"),
        _ => {}
    });
    if prompts.is_empty() {
        let mut lines = tokio::io::BufReader::new(tokio::io::stdin()).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            match line.trim() {
                "" => continue,
                "/quit" => break,
                "/new" => {
                    conv.clear();
                    println!("(new conversation)");
                }
                t => {
                    run(
                        &agent,
                        &mut conv,
                        t.to_string(),
                        &system,
                        lang,
                        sink.clone(),
                    )
                    .await
                }
            }
        }
    } else {
        for p in prompts {
            run(&agent, &mut conv, p, &system, lang, sink.clone()).await;
        }
    }
    llm.shutdown().await;
    let _ = std::fs::remove_dir_all(&tmp);
}

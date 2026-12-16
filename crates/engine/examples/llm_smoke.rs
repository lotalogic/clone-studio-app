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

//! The local model's server path on this machine, end to end, with any
//! small GGUF (the registry's models weigh 6 to 9 GB): the pinned llama.cpp
//! runtime installed by the engine into a test data root (downloaded, SHA-256
//! checked, extracted), `llama-server` started by the engine's own process
//! code (flags, key in the environment, `/health` wait, the child recorded
//! in `run/children.json` and, on Windows, put in its Job Object), one
//! chat request offering a tool, then shut down.
//!
//! ```sh
//! cargo run -p cs-engine --example llm_smoke -- --root <test root> --model <file.gguf>
//! cargo run -p cs-engine --example llm_smoke -- --root <test root> --model <file.gguf> --hold
//! ```
//!
//! `--hold` starts the server, prints `HOLDING pid <parent> server <child>`
//! and waits: kill this process from outside and check `llama-server` is
//! gone (the Job Object's kill-on-close). The server runs under the
//! registry entry `qwen3.5-9b-q4_k_m` (only its context size, alias and
//! sampling are used; the file is the one given). Never the real data
//! directory: `--root` must be a test folder.

use cs_engine::CancellationToken;
use cs_engine::children::ChildRegistry;
use cs_engine::llm::{LlamaRuntime, LlmServer, LlmServerConfig, llm_model};
use cs_engine::models::ModelStore;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (Some(root), Some(gguf)) = (arg(&args, "--root"), arg(&args, "--model")) else {
        eprintln!("usage: llm_smoke --root <test root> --model <file.gguf> [--hold]");
        std::process::exit(2);
    };
    let root = PathBuf::from(root);
    let hold = args.iter().any(|a| a == "--hold");

    let runtime = LlamaRuntime::new(root.join("runtimes").join("llama"));
    if !runtime.is_installed() {
        let store = ModelStore::new(root.join("models"));
        let t = Instant::now();
        let last = Mutex::new(0u64);
        let progress = |done: u64, total: u64, file: &str| {
            let mut l = last.lock().unwrap();
            if done >= *l + 10_000_000 || done == total {
                *l = done;
                println!("  {file}: {done}/{total}");
            }
        };
        if let Err(e) = runtime
            .install(&store, None, &progress, &CancellationToken::new())
            .await
        {
            eprintln!("runtime install failed: {e}");
            std::process::exit(1);
        }
        println!(
            "runtime {:?} installed in {:.1} s, {:?} bytes",
            runtime.build(),
            t.elapsed().as_secs_f64(),
            runtime.installed_bytes()
        );
    } else {
        println!("runtime {:?} already installed", runtime.build());
    }

    let registry = Arc::new(ChildRegistry::in_data_dir(&root));
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let kept = lines.clone();
    let mut config = LlmServerConfig::new(&runtime);
    config.registry = Some(registry.clone());
    config.start_timeout = Duration::from_secs(300);
    config.log = Arc::new(move |l| {
        let interesting = [
            "Vulkan",
            "vulkan",
            "offload",
            "CPU_REPACK",
            "model buffer",
            "ready",
            "exited",
            "error",
            "stopped",
        ];
        if interesting.iter().any(|k| l.contains(k)) {
            println!("  [llama] {l}");
        }
        kept.lock().unwrap().push(l.to_string());
    });
    let server = LlmServer::new(config);
    let model = llm_model("qwen3.5-9b-q4_k_m").expect("registry entry");
    let t = Instant::now();
    let ep = match server.start(model, std::path::Path::new(&gguf)).await {
        Ok(e) => e,
        Err(e) => {
            eprintln!("start failed: {e}");
            std::process::exit(1);
        }
    };
    let pid = server.pid().await;
    println!(
        "server ready in {:.2} s (load {:?}), pid {pid:?}, {}",
        t.elapsed().as_secs_f64(),
        ep.load_secs,
        ep.base_url
    );
    let tracked = std::fs::read_to_string(registry.path()).unwrap_or_default();
    println!("run/children.json: {}", tracked.trim());
    if hold {
        println!(
            "HOLDING pid {} server {}",
            std::process::id(),
            pid.unwrap_or(0)
        );
        tokio::time::sleep(Duration::from_secs(3600)).await;
        return;
    }

    let client = reqwest::Client::new();
    // Without the key: refused.
    let unauth = client
        .post(format!("{}/v1/chat/completions", ep.base_url))
        .json(&json!({"model": ep.model_id, "messages": [{"role": "user", "content": "hi"}]}))
        .send()
        .await
        .map(|r| r.status().as_u16());
    println!("request without the key: {unauth:?}");
    let tools = json!([{"type": "function", "function": {
        "name": "list_voices",
        "description": "Lists the user's cloned voices.",
        "parameters": {"type": "object", "properties": {}, "required": []}}}]);
    let mut messages = vec![
        json!({"role": "system", "content": "You are a voice studio's assistant. Use the tools."}),
        json!({"role": "user", "content": "Which voices do I have? /no_think"}),
    ];
    for step in 0..2 {
        let t = Instant::now();
        let r: Value = match client
            .post(format!("{}/v1/chat/completions", ep.base_url))
            .bearer_auth(&ep.api_key)
            .json(
                &json!({"model": ep.model_id, "messages": messages, "tools": tools,
                "temperature": 0.7, "top_p": 0.8, "top_k": 20,
                "chat_template_kwargs": {"enable_thinking": false}}),
            )
            .send()
            .await
        {
            Ok(r) => r.json().await.unwrap_or(Value::Null),
            Err(e) => {
                eprintln!("request failed: {e}");
                break;
            }
        };
        let msg = &r["choices"][0]["message"];
        let tm = &r["timings"];
        println!(
            "step {step}: {:.2} s, prompt {} tok at {:.0} tok/s, generated {} tok at {:.1} tok/s, finish {}",
            t.elapsed().as_secs_f64(),
            tm["prompt_n"],
            tm["prompt_per_second"].as_f64().unwrap_or(0.0),
            tm["predicted_n"],
            tm["predicted_per_second"].as_f64().unwrap_or(0.0),
            r["choices"][0]["finish_reason"],
        );
        if let Some(calls) = msg["tool_calls"].as_array().filter(|c| !c.is_empty()) {
            println!("  tool call: {}", calls[0]["function"]);
            messages.push(msg.clone());
            messages.push(json!({"role": "tool", "tool_call_id": calls[0]["id"],
                "content": "{\"voices\":[{\"name\":\"Alice\",\"language\":\"fr\"}]}"}));
        } else {
            println!("  answer: {}", msg["content"]);
            break;
        }
    }
    let t = Instant::now();
    server.shutdown().await;
    println!("shutdown in {:.2} s", t.elapsed().as_secs_f64());
    tokio::time::sleep(Duration::from_millis(300)).await;
    let left = std::fs::read_to_string(registry.path()).unwrap_or_default();
    println!("run/children.json after: {}", left.trim());
}

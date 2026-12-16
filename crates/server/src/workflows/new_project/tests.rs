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

use super::*;
use crate::brains::SwitchOrigin;
use crate::brains::tests::report;
use crate::quota::{QuotaSnapshot, QuotaWindow};
use crate::workflows::{IDLE_TIMEOUT, Origin, Workflows, fake::FakeHost};
use crate::{ApiResult, SwitchOutcome, stage::Stage};
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Default)]
struct Brains(Mutex<Vec<BrainChoice>>);

#[async_trait]
impl BrainsHost for Brains {
    async fn brains(&self) -> BrainsReport {
        report()
    }
    async fn switch(&self, c: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
        self.0.lock().unwrap().push(c.clone());
        let provider_name = match c.provider.as_str() {
            "claude-cli" => "Claude Code",
            "codex-cli" => "Codex",
            "agy-cli" => "Antigravity CLI",
            other => other,
        };
        Ok(SwitchOutcome {
            provider: c.provider.clone(),
            provider_name: provider_name.into(),
            model: c.model.clone().unwrap_or_default(),
            effort: None,
            status: "switched".into(),
            say_now: String::new(),
        })
    }
    fn open_settings(&self) {}
}

struct Host {
    store: ProjectStore,
    repo: Option<PathBuf>,
    opened: Mutex<Vec<Project>>,
    projects_opened: Mutex<u32>,
    quotas: Mutex<HashMap<String, QuotaSnapshot>>,
}

#[async_trait]
impl ProjectsHost for Host {
    fn store(&self) -> &ProjectStore {
        &self.store
    }
    async fn developer_repository(&self) -> Option<PathBuf> {
        self.repo.clone()
    }
    fn codes_with(&self, provider: &str) -> bool {
        matches!(provider, "codex-cli" | "claude-cli" | "agy-cli")
    }
    async fn opened(&self, p: &Project) {
        self.opened.lock().unwrap().push(p.clone());
    }
    fn open_projects(&self) {
        *self.projects_opened.lock().unwrap() += 1;
    }
    async fn quota(&self, provider: &str) -> Option<QuotaSnapshot> {
        self.quotas.lock().unwrap().get(provider).cloned()
    }
}

fn setup_lang(
    dir: &std::path::Path,
    repo: bool,
    lang: &str,
) -> (Arc<Workflows>, Arc<Brains>, Arc<Host>) {
    let brains = Arc::new(Brains::default());
    let host = Arc::new(Host {
        store: ProjectStore::new(dir),
        repo: repo.then(|| PathBuf::from("/repo")),
        opened: Mutex::new(Vec::new()),
        projects_opened: Mutex::new(0),
        quotas: Mutex::new(HashMap::new()),
    });
    let wf = Workflows::with(
        Stage::new(lang),
        Arc::new(FakeHost::default()),
        vec![
            Arc::new(Def {
                brains: brains.clone(),
                host: host.clone(),
            }),
            Arc::new(crate::workflows::start_dev_task::Def {
                projects: host.store.clone(),
                manager: Arc::new(crate::dev_tasks::DevTaskManager::new(dir, vec![], None)),
            }),
            Arc::new(crate::workflows::ask_brain::Def {
                brains: brains.clone(),
                host: Arc::new(crate::workflows::ask_brain::FakeAsk::default()),
            }),
        ],
        IDLE_TIMEOUT,
    );
    (wf, brains, host)
}

fn setup(dir: &std::path::Path, repo: bool) -> (Arc<Workflows>, Arc<Brains>, Arc<Host>) {
    setup_lang(dir, repo, "fr")
}

fn obj(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

fn options(view: &Value) -> Vec<Value> {
    view["step"]["expects"]["options"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

#[tokio::test]
async fn a_project_offers_the_active_coding_provider_without_switching_the_assistant() {
    let dir = tempfile::tempdir().unwrap();
    let (wf, brains, host) = setup(dir.path(), true);
    let start = wf
        .start(
            NAME,
            &obj(json!({"goal": "optimise ton code"})),
            Origin::Voice,
        )
        .await
        .unwrap();
    // Name step pre-filled from the goal, confirmed by saying "oui".
    assert_eq!(start.view["step"]["id"], "project-name", "{}", start.view);
    assert_eq!(
        start.view["step"]["expects"]["fields"][0]["value"],
        "Optimise ton code"
    );
    let brain_step = wf.spoken("oui").await.unwrap();
    assert_eq!(
        brain_step.view["step"]["id"], "project-brain",
        "{}",
        brain_step.view
    );
    let opts = options(&brain_step.view);
    assert_eq!(opts.len(), 4);
    assert!(opts.iter().all(|o| o["disabled"] != true));
    {
        let run = wf.run.lock().await;
        let step = &run.as_ref().unwrap().step;
        assert!(step.accordion);
        assert!(step.groups[0].current && step.groups[0].open);
        assert_eq!(step.groups[0].id, "claude-cli");
        assert!(step.inside.is_empty());
        assert_eq!(
            step.groups.iter().map(|g| g.id.clone()).collect::<Vec<_>>(),
            crate::workflows::choose_brain::arrange(&report().current_first())
                .into_iter()
                .map(|c| c.id)
                .collect::<Vec<_>>()
        );
    }
    use crate::stage::protocol::{ClientMsg, EventName};
    for (provider, disabled) in [("anthropic", true), ("codex-cli", false)] {
        wf.stage.on_client(ClientMsg::Event {
            rev: wf.stage.rev(),
            id: "answer".into(),
            name: EventName::Press,
            value: Some(json!({"group":provider,"open":true})),
        });
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                let run = wf.run.lock().await;
                if run
                    .as_ref()
                    .unwrap()
                    .step
                    .groups
                    .iter()
                    .any(|g| g.id == provider && g.open)
                {
                    break;
                }
                drop(run);
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let rows = options(&wf.status().await.unwrap());
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0]["disabled"] == true, disabled);
    }
    assert!(brains.0.lock().unwrap().is_empty());
    assert!(wf.stage.host_rejections().is_empty());
    // Named by voice.
    let done = wf.spoken("Codex").await.unwrap();
    assert_eq!(done.view["done"], true, "{}", done.view);
    assert!(done.say.unwrap().contains("Optimise ton code"));
    assert!(brains.0.lock().unwrap().is_empty());
    let list = host.store.list().await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].title, "Optimise ton code");
    assert_eq!(list[0].folder.as_deref(), Some("/repo"));
    assert_eq!(list[0].model.as_deref(), Some("gpt-6-luna"));
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            if wf
                .status()
                .await
                .is_some_and(|s| s["step"]["id"] == "dev-goal")
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(list[0].providers.len(), 1);
    assert_eq!(list[0].providers[0].program.as_deref(), Some("codex"));
    assert_eq!(host.store.current().await.unwrap().id, list[0].id);
    assert_eq!(host.opened.lock().unwrap()[0].id, list[0].id);
}

#[tokio::test]
async fn without_the_repository_the_step_says_so_and_opens_projects() {
    let dir = tempfile::tempdir().unwrap();
    let (wf, _, host) = setup(dir.path(), false);
    let start = wf.start(NAME, &Map::new(), Origin::Voice).await.unwrap();
    // Neither a name nor a goal: the name is asked first in a ConfirmField.
    assert_eq!(start.view["step"]["id"], "project-name", "{}", start.view);
    // Say the name -> pre-filled and waiting confirmation; say "oui" -> moves to goal.
    let name_filled = wf.spoken("Clone Studio").await.unwrap();
    assert_eq!(
        name_filled.view["step"]["id"], "project-name",
        "{}",
        name_filled.view
    );
    let goal_step = wf.spoken("oui").await.unwrap();
    assert_eq!(
        goal_step.view["step"]["id"], "project-goal",
        "{}",
        goal_step.view
    );
    // Say the goal -> pre-filled and waiting confirmation; say "oui" -> brain step.
    let goal_filled = wf.spoken("rendre ton code plus rapide").await.unwrap();
    assert_eq!(
        goal_filled.view["step"]["id"], "project-goal",
        "{}",
        goal_filled.view
    );
    let next = wf.spoken("oui").await.unwrap();
    assert_eq!(next.view["step"]["id"], "project-brain", "{}", next.view);
    let repo = wf.spoken("Codex").await.unwrap();
    assert_eq!(
        repo.view["step"]["id"], "project-repository",
        "{}",
        repo.view
    );
    let done = wf.spoken("ouvrir projets").await.unwrap();
    assert_eq!(done.view["done"], true, "{}", done.view);
    assert_eq!(*host.projects_opened.lock().unwrap(), 1);
    assert_eq!(host.store.list().await[0].folder, None);
}

#[tokio::test]
async fn working_on_a_named_project_resumes_it_with_its_brain() {
    let dir = tempfile::tempdir().unwrap();
    let (wf, brains, host) = setup(dir.path(), true);
    let p = host
        .store
        .create(NewProject {
            title: "Clone Studio".into(),
            provider: "codex-cli".into(),
            model: Some("gpt-6-luna".into()),
            folder: Some("/repo".into()),
            ..NewProject::default()
        })
        .await
        .unwrap();
    let done = wf
        .start(NAME, &obj(json!({"name": "clone studio"})), Origin::Voice)
        .await
        .unwrap();
    assert_eq!(done.view["done"], true, "{}", done.view);
    assert_eq!(done.view["result"]["status"], "resumed");
    assert!(brains.0.lock().unwrap().is_empty());
    assert_eq!(host.store.current().await.unwrap().id, p.id);
    assert_eq!(
        session_start(host.as_ref(), &p, true),
        Some(json!({
            "workflow": "start_dev_task",
            "args": { "project": p.id, "provider": "codex-cli", "resume": true }
        }))
    );
    // Another name: asks confirmation in a pre-filled field, then asks the brain;
    // not the app's code, so every ready brain may run it.
    let start = wf
        .start(NAME, &obj(json!({"name": "Garden planner"})), Origin::Voice)
        .await
        .unwrap();
    assert_eq!(start.view["step"]["id"], "project-name", "{}", start.view);
    assert_eq!(
        start.view["step"]["expects"]["fields"][0]["value"],
        "Garden planner"
    );
    let brain_step = wf.spoken("oui").await.unwrap();
    assert_eq!(
        brain_step.view["step"]["id"], "project-brain",
        "{}",
        brain_step.view
    );
    let rows = options(&brain_step.view);
    assert!(rows[0]["disabled"] != true);
    let id = rows[1]["id"].clone();
    assert_eq!(id, "claude-cli:haiku");
    wf.stage
        .on_client(crate::stage::protocol::ClientMsg::Event {
            rev: wf.stage.rev(),
            id: "answer".into(),
            name: crate::stage::protocol::EventName::Select,
            value: Some(id),
        });
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while wf.active().await {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let project = host.store.find_named("Garden planner").await.unwrap();
    assert_eq!(project.provider, "claude-cli");
    assert_eq!(project.model.as_deref(), Some("haiku"));
    assert!(wf.stage.host_rejections().is_empty());
}

#[tokio::test]
async fn end_to_end_real_estate_project_start_confirm_record_and_resume() {
    let dir = tempfile::tempdir().unwrap();
    let (wf, brains, host) = setup_lang(dir.path(), true, "en");

    // 1. User says: "Start a project: find me real-estate listings matching these criteria"
    let start_utterance = "Start a project: find me real-estate listings matching these criteria";
    let start = wf
        .start_with(
            NAME,
            &Map::new(),
            Origin::Voice,
            None,
            Some(start_utterance.into()),
            false,
        )
        .await
        .unwrap();
    // Name asked in a pre-filled field derived from the spoken goal.
    assert_eq!(start.view["step"]["id"], "project-name", "{}", start.view);
    let prefilled = start.view["step"]["expects"]["fields"][0]["value"]
        .as_str()
        .unwrap();
    assert!(
        prefilled.to_lowercase().contains("real-estate"),
        "expected prefilled name from goal, got {prefilled:?}"
    );

    // 2. User corrects the name by voice ("no, Real-estate") -> stays pre-filled for confirmation.
    let corrected = wf.spoken("no, Real-estate").await.unwrap();
    assert_eq!(
        corrected.view["step"]["id"], "project-name",
        "{}",
        corrected.view
    );
    assert_eq!(
        corrected.view["step"]["expects"]["fields"][0]["value"],
        "Real-estate"
    );

    // 3. User confirms ("yes") -> brain chooser with all ready brains enabled.
    let brain_step = wf.spoken("yes").await.unwrap();
    assert_eq!(
        brain_step.view["step"]["id"], "project-brain",
        "{}",
        brain_step.view
    );
    let opts = options(&brain_step.view);
    assert!(
        opts.iter().any(|o| {
            o["id"].as_str().unwrap().starts_with("claude-cli:") && o["disabled"] != true
        }),
        "non-app project should allow Claude Code: {opts:?}"
    );

    // 4. User chooses Claude Code -> created, handed over, provider recorded.
    let done = wf.spoken("Claude Code").await.unwrap();
    assert_eq!(done.view["done"], true, "{}", done.view);
    assert_eq!(done.view["result"]["status"], "created");
    assert_eq!(done.view["result"]["provider"], "claude-cli");
    assert_eq!(done.view["result"]["program"], "claude");

    let created = host.store.find_named("Real-estate").await.unwrap();
    assert_eq!(created.provider, "claude-cli");
    assert_eq!(created.providers.len(), 1);
    assert_eq!(created.providers[0].program.as_deref(), Some("claude"));

    // Simulate a CLI turn recording Claude's session id on the project.
    host.store
        .record_session(
            &created.id,
            "claude-cli",
            created.model.as_deref(),
            "11112222-3333-4444-5555-666677778888",
        )
        .await
        .unwrap();

    // 5. Later: "resume the real-estate project" -> resumes with Claude Code and its session id.
    let resumed = wf
        .start_with(
            NAME,
            &Map::new(),
            Origin::Voice,
            None,
            Some("resume the real-estate project".into()),
            false,
        )
        .await
        .unwrap();
    assert_eq!(resumed.view["done"], true, "{}", resumed.view);
    assert_eq!(resumed.view["result"]["status"], "resumed");
    assert_eq!(resumed.view["result"]["provider"], "claude-cli");
    assert_eq!(resumed.view["result"]["program"], "claude");
    assert_eq!(resumed.view["result"]["hasSession"], true);

    let opened = host.opened.lock().unwrap();
    let last_opened = opened.last().unwrap();
    assert_eq!(last_opened.id, created.id);
    assert_eq!(
        last_opened.active_resume(),
        Some((
            "claude",
            vec![
                "--resume".into(),
                "11112222-3333-4444-5555-666677778888".into(),
            ]
        ))
    );
    assert!(brains.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn low_quota_warns_on_brain_chooser_and_creation() {
    let dir = tempfile::tempdir().unwrap();
    let (wf, _, host) = setup_lang(dir.path(), true, "en");
    host.quotas.lock().unwrap().insert(
        "claude-cli".into(),
        QuotaSnapshot::from_windows(
            "claude-cli",
            vec![QuotaWindow {
                family: None,
                window: "five_hour".into(),
                remaining_pct: 6,
                resets_at: None,
            }],
            false,
            1000,
        ),
    );
    let start = wf
        .start(
            NAME,
            &obj(json!({"name": "House hunt", "goal": "find listings"})),
            Origin::Voice,
        )
        .await
        .unwrap();
    assert_eq!(start.view["step"]["id"], "project-name");
    let brain_step = wf.spoken("yes").await.unwrap();
    assert_eq!(brain_step.view["step"]["id"], "project-brain");
    let opts = options(&brain_step.view);
    assert!(
        opts[0]["description"]
            .as_str()
            .unwrap()
            .contains("6% quota left"),
        "{opts:?}"
    );
    // Picking the low-quota provider includes the low-quota warning & switch suggestion.
    let done = wf.spoken("Claude Code").await.unwrap();
    assert_eq!(done.view["done"], true, "{}", done.view);
    assert_eq!(done.view["result"]["quotaLow"], true);
    let say = done.say.unwrap();
    assert!(say.contains("6%"), "expected 6% in warning: {say}");
    assert!(
        say.to_lowercase().contains("switching"),
        "expected switch suggestion: {say}"
    );
}

#[tokio::test]
async fn chat_llm_project_opens_dedicated_ask_brain_session_without_switching_assistant() {
    let dir = tempfile::tempdir().unwrap();
    let (wf, brains, host) = setup_lang(dir.path(), false, "en");
    let start = wf
        .start(
            NAME,
            &obj(json!({"name": "Book summary", "goal": "summarise a novel"})),
            Origin::Voice,
        )
        .await
        .unwrap();
    assert_eq!(start.view["step"]["id"], "project-name");
    let brain_step = wf.spoken("yes").await.unwrap();
    assert_eq!(brain_step.view["step"]["id"], "project-brain");

    // Pick ChatGPT (OpenAI): a chat LLM with no Git repository.
    let done = wf.spoken("ChatGPT").await.unwrap();
    assert_eq!(done.view["done"], true, "{}", done.view);
    assert_eq!(done.view["result"]["provider"], "openai");
    assert!(
        brains.0.lock().unwrap().is_empty(),
        "assistant brain must never be switched"
    );

    // Hands over to ask_brain on the project's chosen model.
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            if wf
                .status()
                .await
                .is_some_and(|s| s["step"]["id"] == "ab-question")
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let p = host.store.find_named("Book summary").await.unwrap();
    assert_eq!(p.provider, "openai");
    assert_eq!(p.model.as_deref(), Some("gpt-5.4"));
    assert_eq!(
        session_start(host.as_ref(), &p, true),
        Some(json!({
            "workflow": "ask_brain",
            "args": { "brain": "openai", "model": "gpt-5.4" }
        }))
    );
}

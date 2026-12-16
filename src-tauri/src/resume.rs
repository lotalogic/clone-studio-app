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

//! What was under way when the app closed (`cs_server::workflows::resume_work`):
//! the engine hands the point of a resumable workflow over each time it
//! settles on a step; it is one small file under the data root, written
//! whole (a temporary file renamed), removed when the workflow ends. At
//! launch it is read and removed, then offered on the stage: taking it up
//! writes it again as the workflow runs.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::Duration;

use cs_server::workflows::Origin;
use cs_server::workflows::resume_work::{self, ResumePoint};
use tauri::{AppHandle, Manager};

const FILE: &str = "resume-point.json";
/// After the greeting has started, so the offer is not the first thing
/// said over it.
const OFFER_AFTER: Duration = Duration::from_secs(6);
/// How long a result made in the background waits for the stage.
const WAIT_FREE: Duration = Duration::from_secs(600);

fn path() -> Option<PathBuf> {
    crate::first_run::root().map(|r| r.dir.join(FILE))
}

/// Called by the engine (`WorkflowHost::keep_resume_point`), on its async
/// runtime: the file is written by one thread of its own, in order (a
/// keep then a removal must not land the other way round).
pub fn keep(point: Option<ResumePoint>) {
    static WRITER: OnceLock<Mutex<mpsc::Sender<Option<ResumePoint>>>> = OnceLock::new();
    let tx = WRITER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Option<ResumePoint>>();
        let spawned = std::thread::Builder::new()
            .name("resume-point".into())
            .spawn(move || {
                for p in rx {
                    write(p);
                }
            });
        if let Err(e) = spawned {
            log::warn!("resume point: no writer thread: {e}");
        }
        Mutex::new(tx)
    });
    let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(point);
}

fn write(point: Option<ResumePoint>) {
    let Some(path) = path() else {
        return;
    };
    let out = match point {
        Some(p) => serde_json::to_vec(&p)
            .map_err(std::io::Error::other)
            .and_then(|bytes| {
                let tmp = path.with_extension("json.tmp");
                std::fs::write(&tmp, bytes)?;
                std::fs::rename(&tmp, &path)
            }),
        None => match std::fs::remove_file(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            r => r,
        },
    };
    if let Err(e) = out {
        log::warn!("resume point: not written: {e}");
    }
}

/// Work sent to the background ended (`WorkflowHost::background_done`):
/// its workflow shows what it made once the stage is free (at most
/// [`WAIT_FREE`] later; otherwise the download memory still holds it), or
/// the reason it failed is said.
pub async fn background_done(
    app: &AppHandle,
    workflow: &'static str,
    out: Result<serde_json::Map<String, serde_json::Value>, String>,
) {
    keep(None);
    let args = match out {
        Ok(args) => args,
        Err(line) => {
            crate::assistant::say_alone(app, &line).await;
            return;
        }
    };
    let Some(host) = app.try_state::<crate::stage::StageHost>() else {
        return;
    };
    let wf = host.workflows.clone();
    let since = std::time::Instant::now();
    while wf.busy() {
        if since.elapsed() >= WAIT_FREE {
            log::info!("background work: {workflow} done, the stage stayed busy; not shown");
            return;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    match wf.start(workflow, &args, Origin::Click).await {
        Ok(_) => log::info!("background work: {workflow} done, shown"),
        Err(e) => log::warn!("background work: {workflow} done, not shown: {e}"),
    }
}

/// The point left by the last run, removed from disk.
fn take() -> Option<ResumePoint> {
    let path = path()?;
    let bytes = std::fs::read(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    match serde_json::from_slice(&bytes) {
        Ok(p) => Some(p),
        Err(e) => {
            log::warn!("resume point: unreadable, dropped: {e}");
            None
        }
    }
}

/// At launch, on a background task: offers what the last run left, unless
/// the user has already started something.
pub fn offer_at_launch(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Some(point) = tauri::async_runtime::spawn_blocking(take)
            .await
            .ok()
            .flatten()
        else {
            return;
        };
        tokio::time::sleep(OFFER_AFTER).await;
        let Some(host) = app.try_state::<crate::stage::StageHost>() else {
            return;
        };
        let wf = host.workflows.clone();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        if !point.offerable(now, &wf.names()) {
            log::info!("resume point: too old or unknown, not offered");
            return;
        }
        if wf.active().await {
            log::info!("resume point: a workflow already runs, not offered");
            return;
        }
        let mut args = serde_json::Map::new();
        args.insert("workflow".into(), point.workflow.clone().into());
        args.insert("args".into(), serde_json::Value::Object(point.args));
        match wf.start(resume_work::NAME, &args, Origin::Click).await {
            Ok(_) => log::info!("resume point: {} offered", point.workflow),
            Err(e) => log::warn!("resume point: not offered: {e}"),
        }
    });
}

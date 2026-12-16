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

//! The host side of `cs_server::late`: a spoken command's work that may
//! last does not hold its turn; its result is said by the workflow
//! engine's late path once the slot is free (`Workflows::say_line`).

use std::future::Future;
use std::sync::Arc;

use cs_server::late::Background;
use tauri::{AppHandle, Manager};

fn background(app: &AppHandle) -> Arc<Background> {
    app.state::<Arc<Background>>().inner().clone()
}

fn workflows(app: &AppHandle) -> Arc<cs_server::workflows::Workflows> {
    app.state::<crate::stage::StageHost>().workflows.clone()
}

/// A command works in the background (a cancel word then has an object).
pub fn working(app: &AppHandle) -> bool {
    background(app).working()
}

/// Says `line` now when the slot is free, else once it frees.
pub fn say_late(app: &AppHandle, line: String) {
    workflows(app).say_line(line);
}

/// `work` for a turn that must not wait for it: `Some` when it ended
/// within `cs_server::workflows::ANSWER_WAIT`; `None` when it goes on, its
/// result then given to `late`. The work is boxed before anything awaits:
/// the caller's future keeps a pointer, not the work's whole state.
pub fn briefly<T, L, F>(
    app: &AppHandle,
    work: impl Future<Output = T> + Send + 'static,
    failed: T,
    late: L,
) -> impl Future<Output = Option<T>> + Send + 'static
where
    T: Send + 'static,
    L: FnOnce(T) -> F + Send + 'static,
    F: Future<Output = ()> + Send + 'static,
{
    let (bg, work) = (background(app), Box::pin(work));
    async move {
        bg.held_briefly(cs_server::workflows::ANSWER_WAIT, None, work, failed, late)
            .await
    }
}

/// A spoken command whose result is one line (`Background::spoken`),
/// boxed as [`briefly`] is.
pub fn spoken(
    app: &AppHandle,
    lang: cs_lang::Lang,
    work: impl Future<Output = Option<String>> + Send + 'static,
) -> impl Future<Output = Option<String>> + Send + 'static {
    let (bg, wf, work) = (background(app), workflows(app), Box::pin(work));
    async move { bg.spoken(&wf, lang, work).await }
}

/// The user's cancel while a command works in the background: the line to
/// say. `None`: nothing works.
pub fn cancel_line(app: &AppHandle, lang: cs_lang::Lang) -> Option<String> {
    background(app).cancel_line(lang)
}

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

//! The install in progress, on the stage in place of the idle view: a
//! trusted host scene built from the shared install slot's status (any
//! kind of model). Shown only when nothing needs the user more: no
//! workflow step, no approval card, no model scene (the page's compact
//! strip shows the install then). Its buttons, Cancel while it runs and
//! Retry after a failure, are host nodes answered by the app
//! ([`InstallAction`]).

use super::protocol::Node;
use crate::model_install::{InstallationPhase, InstallationStatus};
use cs_lang::{Lang, tr};

/// The scene's root id.
pub const ROOT: &str = "host-install";
pub const CANCEL: &str = "host-install-cancel";
pub const RETRY: &str = "host-install-retry";
pub const PROGRESS: &str = "host-install-progress";

/// What the user asked of the install from the stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallAction {
    Cancel,
    /// Install this model again (its id in the install slot).
    Retry(String),
}

/// The scene for `s`, in `lang`.
pub fn scene(s: &InstallationStatus, lang: Lang) -> Node {
    use InstallationPhase as P;
    let title = match s.phase {
        P::Installed => tr!(lang, model_install::DONE_TITLE, name = s.name),
        P::Failed => tr!(lang, model_install::FAILED_TITLE, name = s.name),
        _ => tr!(lang, model_install::TITLE, name = s.name),
    };
    let mut progress = Node::trusted(PROGRESS, "progress");
    if let serde_json::Value::Object(m) = s.progress_props(lang) {
        for (k, v) in m {
            progress = progress.prop(&k, v);
        }
    }
    // The page hides its own strip for an install a scene shows.
    progress = progress.prop("install", s.model.clone());
    let mut root = Node::trusted(ROOT, "stack").prop("gap", "md").child(
        Node::trusted("host-install-title", "heading")
            .prop("text", title)
            .prop("level", 2),
    );
    if s.phase != P::Installed {
        root = root.child(progress);
    }
    if s.running() {
        root = root.child(
            Node::trusted(CANCEL, "button")
                .prop("label", tr!(lang, model_install::CANCEL))
                .prop("tone", "secondary")
                .prop("icon", "close"),
        );
    } else if s.phase == P::Failed {
        root = root.child(
            Node::trusted(RETRY, "button")
                .prop("label", tr!(lang, model_install::RETRY))
                .prop("tone", "primary")
                .prop("icon", "download"),
        );
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(phase: InstallationPhase) -> InstallationStatus {
        InstallationStatus {
            revision: 3,
            model: "pocket-tts".into(),
            name: "Pocket TTS".into(),
            phase,
            downloaded_bytes: Some(258_000_000),
            total_bytes: Some(384_000_000),
            detail: Some("fr/voices/cosette.safetensors".into()),
        }
    }

    #[test]
    fn the_scene_follows_the_phase() {
        let run = serde_json::to_string(&scene(
            &status(InstallationPhase::Downloading),
            Lang::French,
        ))
        .unwrap();
        assert!(run.contains("Installation de Pocket TTS"), "{run}");
        assert!(run.contains(CANCEL) && !run.contains(RETRY));
        assert!(run.contains("cosette.safetensors") && run.contains("\"install\":\"pocket-tts\""));
        let failed =
            serde_json::to_string(&scene(&status(InstallationPhase::Failed), Lang::French))
                .unwrap();
        assert!(
            failed.contains(RETRY) && !failed.contains(CANCEL),
            "{failed}"
        );
        let done =
            serde_json::to_string(&scene(&status(InstallationPhase::Installed), Lang::English))
                .unwrap();
        assert!(done.contains("Pocket TTS is installed") && !done.contains(PROGRESS));
    }
}

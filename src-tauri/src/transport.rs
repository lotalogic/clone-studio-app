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

//! "Stop", "pause", "reprends" said while a clip the user asked to hear
//! plays, in its echo tail, or is paused: they act on that playback only
//! (no request, no turn, nothing else changes), accepted leniently by
//! cs-agent `clip_guard::judge_transport` because they are harmless and
//! reversible. Everything else said over a clip keeps the strict guard.

use cs_agent::clip_guard::{TransportEvidence, TransportVerdict, judge_transport};
use cs_agent::owner_gate::VoiceScores;
use cs_agent::voice_commands::{NameMatcher, Transport, transport_command};
use tauri::{AppHandle, Manager};

use crate::state::AppState;

/// The clip a transport command would act on: the one the utterance
/// overlaps (playing, or in its tail), else the paused one.
pub fn target(app: &AppHandle, over: crate::clips::Overlaps) -> Option<u64> {
    over.clip
        .map(|c| c.id)
        .or_else(|| app.state::<AppState>().clips.paused_id())
}

/// True when `text` was a transport command over a clip and was acted on
/// (the caller drops the utterance: it was for the playback). False: not
/// one, or not accepted (the usual path and the clip guard go on).
/// `owner_gate_on`: the owner's gate runs (its score then counts).
pub async fn spoken(
    app: &AppHandle,
    text: &str,
    scores: &VoiceScores,
    voiced: f32,
    over: crate::clips::Overlaps,
    owner_gate_on: bool,
) -> bool {
    let Some(id) = target(app, over) else {
        return false;
    };
    let state = app.state::<AppState>();
    let name = {
        let s = state.settings.lock().await;
        NameMatcher::new(&s.assistant_name, &s.assistant_name_spellings).in_language(
            cs_agent::PromptLanguage::from_code(&crate::assistant::language_of(&s)),
        )
    };
    let Some(command) = transport_command(text, &name) else {
        return false;
    };
    // The trial's threshold for the utterance's length, at the default
    // strictness: a match with the clip's voice is the clip itself.
    let clip_voice = match (scores.clip, state.engine.speaker().spec()) {
        (Some(s), Some(spec)) => Some(
            s.is_finite()
                && s >= spec
                    .policy
                    .threshold(voiced, cs_engine::speaker::Strictness::Balanced),
        ),
        _ => None,
    };
    let evidence = TransportEvidence {
        owner: scores.owner.filter(|_| owner_gate_on),
        clip_voice,
        clip_owner_like: state.clips.owner_like(id) == Some(true),
    };
    let verdict = judge_transport(evidence);
    log::info!(
        "transport: {} over playback {id} ({voiced:.1} s voiced, owner score {}, clip voice {}, clip owner-like {}): {verdict}",
        command.as_str(),
        evidence.owner.map_or("-".into(), |s| format!("{s:.2}")),
        scores.clip.map_or("-".into(), |s| format!("{s:.2}")),
        evidence.clip_owner_like,
    );
    if verdict != TransportVerdict::Act {
        return false;
    }
    apply(app, id, command).await;
    true
}

/// Acts on clip `id`: what is playing or paused now (one clip at a time);
/// a command with nothing to act on (the clip already ended, nothing
/// paused) does nothing, and is still the user's word for the playback.
async fn apply(app: &AppHandle, id: u64, command: Transport) {
    let state = app.state::<AppState>();
    let current = state.clips.playing_id() == Some(id);
    let done = match command {
        Transport::Stop if current => crate::commands::stop_playback(app.state()).await.is_ok(),
        Transport::Pause if current => crate::commands::pause_playback(&state),
        Transport::Resume if current => crate::commands::resume_playback(&state),
        _ => false,
    };
    if !done {
        log::info!(
            "transport: {} for playback {id}: nothing to do (it ended, or is so already)",
            command.as_str()
        );
    }
}

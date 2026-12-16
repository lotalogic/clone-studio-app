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

//! A press on the voice animation: the one manual control of the voice
//! conversation, the same on the app's Conversation tab and on the stage
//! (`host-presence`, `docs/stage.md`). The rule lives here only.

use cs_server::stage::PressAction;
use tauri::{AppHandle, Manager};

use crate::assistant::{self, Phase};
use crate::error::Result;
use crate::handsfree::{self, HfState};

/// The hands-free request being said (cs-agent `continuation`), as the
/// rule sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// Nothing said waits to be sent.
    None,
    /// Pieces said and not sent yet, no turn gathering them (being
    /// transcribed, or waiting for the slot).
    Pending,
    /// The turn holding the slot gathers them (the hold for more speech),
    /// or its request was set aside to go again with more words: that turn
    /// is the request being said, not an answer.
    Gathering,
}

/// What a press does now, in priority order: an answer in progress (any
/// phase but idle: recording a voice turn, transcribing, thinking, a tool,
/// speaking, loading the model; not a turn still gathering what the user
/// says) is stopped; otherwise a blocked assistant tries again, an asleep
/// one wakes up, what the user is saying (speech heard now, or a request
/// held for more) is finished and answered now, and listening is paused if
/// it is on, resumed if it is off.
pub fn press_action(
    phase: Phase,
    blocked: bool,
    asleep: bool,
    hf: HfState,
    request: Request,
) -> PressAction {
    if phase != Phase::Idle && request != Request::Gathering {
        PressAction::Stop
    } else if blocked {
        PressAction::Retry
    } else if asleep {
        PressAction::Wake
    } else if hf == HfState::Hearing || request != Request::None {
        PressAction::Finish
    } else if hf != HfState::Off {
        PressAction::Pause
    } else {
        PressAction::Resume
    }
}

/// The request being said, from the assistant's pieces.
pub fn request_of(a: &assistant::Assistant) -> Request {
    if a.requests.held() {
        Request::Gathering
    } else if a.requests.unsent() {
        Request::Pending
    } else {
        Request::None
    }
}

/// The inputs of the rule, as the app has them now.
pub fn current(app: &AppHandle) -> Option<PressAction> {
    let a = app.try_state::<assistant::Assistant>()?;
    let (phase, _tool, blocked) = a.presence_inputs();
    let (hf, asleep, paused) = app
        .try_state::<handsfree::HandsFree>()
        .map(|h| {
            let s = h.status();
            (s.state, s.asleep, s.user_paused)
        })
        .unwrap_or((HfState::Off, false, false));
    Some(press_action(
        phase,
        blocked && !paused,
        asleep || a.is_asleep(),
        hf,
        request_of(&a),
    ))
}

/// Does what a press does now. With `expected` (the action the page or
/// screen showed), nothing happens if it no longer holds: a press meant to
/// stop an answer that just ended must not pause listening. Returns the
/// action done.
pub async fn press(app: &AppHandle, expected: Option<PressAction>) -> Result<Option<PressAction>> {
    // A voice take records: the press ends it, as its Stop button would.
    if let Some(h) = app.try_state::<crate::stage::StageHost>()
        && h.stage.stop_recording()
    {
        log::info!("press: the voice take stops");
        return Ok(Some(PressAction::Stop));
    }
    let Some(action) = current(app) else {
        return Ok(None);
    };
    if expected.is_some_and(|e| e != action) {
        log::info!("press: {expected:?} shown, {action:?} now; nothing done");
        crate::stage::refresh_presence(app);
        return Ok(None);
    }
    log::info!("press: {action:?}");
    match action {
        // The same cancellation as the app's Stop: the turn's token (model
        // request or CLI process), the queued sentences, the sound playing.
        PressAction::Stop => {
            assistant::cancel_assistant_turn(app.clone(), app.state(), app.state()).await?
        }
        PressAction::Retry => assistant::retry_block(app),
        PressAction::Wake => {
            assistant::set_assistant_asleep(app.clone(), false).await?;
        }
        // "I have finished: answer now". The utterance in progress ends
        // here (no trailing silence) and becomes a piece of the request,
        // which then goes without the hold. Listening goes on: this is no
        // pause.
        PressAction::Finish => {
            let handed = handsfree::finish_utterance(app).await;
            let sent = app.state::<assistant::Assistant>().requests.send_now();
            if !handed && !sent {
                // Too little voice to be speech (a cough, a click), and
                // nothing said before: the press means what it means when
                // nobody speaks.
                log::info!("press: nothing usable was heard; listening paused instead");
                handsfree::pause_by_user(app).await;
                return Ok(Some(PressAction::Pause));
            }
            crate::stage::refresh_presence(app);
        }
        PressAction::Pause => {
            handsfree::pause_by_user(app).await;
        }
        PressAction::Resume => {
            handsfree::start(app).await?;
        }
    }
    Ok(Some(action))
}

/// The Conversation tab's click on the voice animation.
#[tauri::command]
pub async fn press_assistant_presence(
    app: AppHandle,
    expected: Option<PressAction>,
) -> Result<Option<PressAction>> {
    press(&app, expected).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use HfState as H;
    use Phase as P;
    use PressAction as A;
    use Request as R;

    #[test]
    fn the_press_rule_in_priority_order() {
        // An answer in progress is stopped, whatever else holds, the user
        // speaking over it included (speakers, headphones) and pieces
        // waiting for the slot it holds.
        for phase in [
            P::LoadingModel,
            P::Listening,
            P::Transcribing,
            P::Thinking,
            P::CallingTool,
            P::Speaking,
        ] {
            assert_eq!(
                press_action(phase, true, true, H::Waiting, R::None),
                A::Stop
            );
            assert_eq!(press_action(phase, false, false, H::Off, R::None), A::Stop);
            assert_eq!(
                press_action(phase, false, false, H::Hearing, R::None),
                A::Stop
            );
            assert_eq!(
                press_action(phase, false, false, H::Hearing, R::Pending),
                A::Stop
            );
        }
        assert_eq!(
            press_action(P::Idle, true, true, H::Sleeping, R::None),
            A::Retry
        );
        assert_eq!(
            press_action(P::Idle, false, true, H::Sleeping, R::None),
            A::Wake
        );
        // The user speaking: finish and answer now.
        assert_eq!(
            press_action(P::Idle, false, false, H::Hearing, R::None),
            A::Finish
        );
        // A request held for more speech (its turn shows transcribing),
        // with or without speech heard now: finish too, not stop.
        for hf in [H::Waiting, H::Hearing] {
            assert_eq!(
                press_action(P::Transcribing, false, false, hf, R::Gathering),
                A::Finish
            );
            assert_eq!(
                press_action(P::Idle, false, false, hf, R::Pending),
                A::Finish
            );
        }
        // Blocked and asleep come first, even with a request held.
        assert_eq!(
            press_action(P::Transcribing, true, false, H::Waiting, R::Gathering),
            A::Retry
        );
        assert_eq!(
            press_action(P::Transcribing, false, true, H::Sleeping, R::Gathering),
            A::Wake
        );
        // Listening, nobody speaking, nothing waiting: pause.
        for hf in [H::Starting, H::Waiting, H::Busy, H::Paused] {
            assert_eq!(press_action(P::Idle, false, false, hf, R::None), A::Pause);
        }
        assert_eq!(
            press_action(P::Idle, false, false, H::Off, R::None),
            A::Resume
        );
    }
}

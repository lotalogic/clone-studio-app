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

//! `isolate_voices`: "isole les voix de cette vidéo", "enlève la musique et
//! garde les voix", then "clone la voix numéro 2". The voices of a range of
//! a video or audio link (YouTube or any public site yt-dlp reads) are
//! separated from the music, told apart and numbered
//! by first appearance (cs-engine `isolate`); the user listens and picks
//! one, which is handed to `clone_voice` at its transcript check with that
//! voice's reference (consent asked there, exactly as for any video
//! excerpt: this workflow never clones).
//!
//! | step | expects | then |
//! |---|---|---|
//! | `iso-link` | form: `url` (said, typed or pasted), `start`, `end` (optional: two minutes from the link's `t`) | `iso-known`, `iso-long`, `iso-offer` or `iso-working` |
//! | `iso-known` | choice: `reuse` (default), `again`: this video and range were isolated before (download memory), its facts shown | `iso-result` at once (stored result, nothing recomputed) / `iso-long`, `iso-offer` or `iso-working` (downloaded again, replaced when complete) |
//! | `iso-long` | choice: `continue`, `shorten` (over 3 minutes: the time estimate shown) | `iso-offer` or `iso-working` / `iso-link` |
//! | `iso-offer` | trusted confirm, click only (downloading accepts the licence): its box ticked and `confirm` installs; its cancel ends (a required model) or skips (Sortformer, optional); size and licence shown | `iso-installing` / done or the next step |
//! | `iso-installing` | none, cancellable: the install in the shared install slot, its block following the slot's status (phase, bytes, detail) | the next offer or `iso-working` |
//! | `iso-working` | none, cancellable: the isolation, with its fraction and time left | `iso-result`, `iso-none`, `iso-link` (cancelled, a link or range problem) or `iso-failed` |
//! | `iso-failed` | choice: `retry`, `anyway` (only after the memory rule's refusal), `excerpt`; why in the user's language, with the figures | `iso-working` / `iso-anyway` / done, `clone_voice` takes over at the link's range step |
//! | `iso-anyway` | trusted confirm, click only: runs the separation despite the memory rule | `iso-working` / `iso-failed` (Back) |
//! | `iso-result` | choice: `clone-N`, `again`, `done`; players of the original, the isolated mix and, per voice, one player of the clip that will be cloned with its length; "écoute la voix 1" plays it, "clone la voix numéro 2" / "la deuxième" picks it (code); edits of a voice's cloning reference, said ("enlève les 2 dernières secondes de la voix 2", "garde de 3 à 9 secondes", "annule", "rétablis l'original"; `edit_words`) given as values by the interpreter (`edit`, `seconds`, `from`, `to`, `voice_number`) or clicked (its range and buttons, `act-keep-N`…), for the voice named, else the one played or edited last: the card then plays the reference as edited, with its length, a "modifiée" mark and "too short to clone" when it is; "clone cette voix" clones that one | done, `clone_voice` takes over (refused, with the figures, under 3 s) |
//! | `iso-none` | choice: `again`, `done` | `iso-link` / done |

use async_trait::async_trait;
use cs_engine::downloads::VideoRecall;
use cs_engine::isolate::{IsolationProgress, IsolationResult, IsolationStage};
use cs_lang::mt;
use serde_json::{Map, Value, json};
use std::sync::Arc;

use super::clone_voice;
use super::edit_words::{self, EditWords, Said};
use super::{Ctx, Expect, Field, Input, ModelAnswer, Next, Opt, Step, Workflow, WorkflowDef};
use crate::isolation::{IsolationClip, IsolationHost, NeededModel};
use crate::stage::protocol::Node;
use cs_engine::WorkProblem;
use cs_engine::edit::EditOp;
use cs_engine::isolate::VoiceEdit;
use cs_lang::{Lang, tr, trn};

fn text(id: &str, s: impl Into<String>) -> Node {
    Node::trusted(id, "text").prop("text", s.into())
}

/// "1:02.5" from seconds.
fn clock(s: f64) -> String {
    let s = s.max(0.0);
    format!("{}:{:02}", (s / 60.0) as u64, (s % 60.0) as u64)
}

fn mb(bytes: u64, lang: Lang) -> String {
    let m = bytes as f64 / 1e6;
    if m >= 1000.0 {
        tr!(
            lang,
            isolate_voices::GIGABYTES,
            n = cs_lang::decimal(lang, m / 1000.0, 1)
        )
    } else {
        tr!(
            lang,
            isolate_voices::MEGABYTES,
            n = cs_lang::decimal(lang, m, 0)
        )
    }
}

/// Seconds from "47", "1:02", "1m2s".
fn parse_secs(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(n) = s.trim_end_matches('s').parse::<f64>() {
        return (n >= 0.0).then_some(n);
    }
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() >= 2 && parts.len() <= 3 {
        let mut total = 0.0;
        for p in &parts {
            total = total * 60.0 + p.parse::<f64>().ok()?;
        }
        return Some(total);
    }
    cs_engine::isolate::link_start(&format!("x?t={s}"))
}

/// What an utterance asks of the result: listen to or clone voice N.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceCommand {
    Listen(u32),
    Clone(u32),
}

/// Reads "clone la voix numéro 2", "écoute la voix 1", "la deuxième",
/// "prends la première" in code: a number (or ordinal) and, when a listen
/// verb is there, a listen; otherwise a pick. At most six words besides
/// the number, so a sentence about something else is not taken.
pub fn voice_command(lang: Lang, said: &str, count: u32) -> Option<VoiceCommand> {
    use cs_lang::lex::isolate_voices as w;
    let lex = cs_lang::lexicon(lang);
    let u = super::voice::normalise(said);
    let words: Vec<&str> = u.split(' ').filter(|w| !w.is_empty()).collect();
    if words.is_empty() || words.len() > 8 {
        return None;
    }
    // A number in one word: digits, a number word, an ordinal.
    let nums: Vec<u32> = words
        .iter()
        .filter_map(|x| {
            lex.ordinal(x)
                .or_else(|| lex.number_at(&[x], 0).map(|(v, _)| v))
                .and_then(|v| u32::try_from(v).ok())
        })
        .collect();
    // "une" in "une voix" is not a number when another one is there.
    let n = match nums.as_slice() {
        [n] => *n,
        [1, n] | [n, 1] if *n != 1 => *n,
        _ => return None,
    };
    if !(1..=count).contains(&n) {
        return None;
    }
    if words.iter().any(|x| lex.word(w::NEGATIONS, x)) {
        return None;
    }
    Some(if words.iter().any(|x| lex.word(w::LISTEN_WORDS, x)) {
        VoiceCommand::Listen(n)
    } else {
        VoiceCommand::Clone(n)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Link,
    Known,
    Long,
    Offer,
    Installing,
    Working,
    Result,
    None,
    /// The isolation failed for a reason a link or range does not explain
    /// (memory, a model, a process): why, and what can be done.
    Failed,
    /// "Try anyway" after a memory refusal: a trusted confirm, click only.
    Anyway,
}

struct IsolateVoices {
    /// What `clone_voice` gathered before handing the link over (name,
    /// language, models): given back with the voice chosen.
    carry: Map<String, Value>,
    host: Arc<dyn IsolationHost>,
    lang: Lang,
    language: String,
    at: At,
    history: Vec<At>,
    url: String,
    start: Option<f64>,
    end: Option<f64>,
    long_ok: bool,
    missing: Vec<NeededModel>,
    /// The optional models the user declined.
    skipped: Vec<String>,
    progress: Option<IsolationProgress>,
    result: Option<IsolationResult>,
    notice: Option<String>,
    /// What the download memory holds for the link and range asked, and
    /// for which (url, start, end).
    recall: Option<VideoRecall>,
    recall_key: Option<(String, f64, f64)>,
    /// The answer to `iso-known`: `Some(false)` downloads again.
    reuse: Option<bool>,
    /// The working step's one line: what was reused, or why it is
    /// downloaded again.
    detail: Option<String>,
    /// The voice whose editor is open on the result (its range, buttons).
    focus: Option<u32>,
    /// The voice last listened to, edited or opened: an edit that names no
    /// voice is for it.
    last: Option<u32>,
    /// Bumped by every edit: the range's id carries it, so a selection
    /// dragged on an older version is never applied to the new one.
    edits: u64,
    /// The last edit's few words ("C'est coupé : 9,4 secondes."), said in
    /// place of the step's prompt; shown nowhere.
    said_now: Option<String>,
    /// The stage's last started player when `focus` / `last` were last
    /// set: a player started since is newer than them.
    seen_player: Option<String>,
    /// The last failure's line for the user (`At::Failed`).
    failure: Option<String>,
    /// The last failure was the memory rule's refusal: "Try anyway" is
    /// offered.
    memory_short: bool,
    /// The next isolation runs despite the memory rule: set only by the
    /// trusted confirm's click, used once.
    despite_memory: bool,
}

pub struct Def;

/// The edits of a voice's clip the result step takes as a value (`edit`):
/// the first or last `seconds` cut, `from`–`to` kept or removed, the last
/// edit undone, the original restored.
pub const EDIT_OPS: &[&str] = &[
    "trim_start",
    "trim_end",
    "keep",
    "remove",
    "undo",
    "restore",
];

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        "isolate_voices"
    }
    /// A separation takes minutes on a CPU: the link and its range are
    /// not asked again after the app closed.
    fn resumable(&self) -> bool {
        true
    }
    fn description(&self) -> String {
        mt!(workflows::isolate_voices::DESCRIPTION)
    }
    fn params(&self) -> &'static [super::params::Param] {
        use super::params::{Param, Ty};
        const P: &[Param] = &[
            Param::new("url", Ty::Url, "iso-link").required(),
            Param::new("start", Ty::Text, "iso-link"),
            Param::new("end", Ty::Text, "iso-link"),
            // An edit of a voice's clip to clone, on the result: given by
            // the interpreter (typed and bounded in code), never at start.
            Param::new("edit", Ty::Choice, "iso-result")
                .options(EDIT_OPS)
                .from(&[]),
            Param::new("seconds", Ty::Seconds, "iso-result").from(&[]),
            Param::new("from", Ty::Seconds, "iso-result").from(&[]),
            Param::new("to", Ty::Seconds, "iso-result").from(&[]),
            Param::new("voice_number", Ty::Index, "iso-result").from(&[]),
            // "reuse": open the stored result of this link and range at
            // once (the app, once an isolation in the background is done).
            Param::new("reuse", Ty::Choice, "iso-known")
                .options(&["reuse"])
                .from(&[super::params::Source::Args]),
        ];
        P
    }
    fn args_help(&self) -> String {
        mt!(workflows::isolate_voices::ARGS)
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let host = ctx
            .host
            .isolation()
            .ok_or_else(|| mt!(workflows::isolate_voices::UNAVAILABLE))?;
        let s = |k: &str| {
            args.get(k)
                .map(|v| match v {
                    Value::String(s) => s.trim().to_string(),
                    Value::Number(n) => n.to_string(),
                    _ => String::new(),
                })
                .filter(|v| !v.is_empty())
        };
        let mut wf = IsolateVoices {
            carry: args
                .get("carry")
                .and_then(Value::as_object)
                .map(|c| {
                    c.iter()
                        .filter(|(k, _)| {
                            matches!(k.as_str(), "name" | "language" | "model" | "models")
                        })
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect()
                })
                .unwrap_or_default(),
            missing: host.missing_models(ctx.lang).await,
            host,
            lang: ctx.lang,
            language: ctx.host.default_language().await,
            at: At::Link,
            history: Vec::new(),
            url: s("url").unwrap_or_default(),
            start: s("start").and_then(|v| parse_secs(&v)),
            end: s("end").and_then(|v| parse_secs(&v)),
            long_ok: false,
            skipped: Vec::new(),
            progress: None,
            result: None,
            notice: None,
            recall: None,
            recall_key: None,
            reuse: None,
            detail: None,
            focus: None,
            last: None,
            edits: 0,
            said_now: None,
            seen_player: None,
            failure: None,
            memory_short: false,
            despite_memory: false,
        };
        let reuse = s("reuse").is_some_and(|v| v == "reuse");
        if !wf.url.is_empty()
            && let Some(why) = crate::range_text::link_refusal(ctx.lang, &wf.url)
        {
            wf.notice = Some(why);
            wf.url.clear();
        }
        wf.refresh_recall().await;
        wf.at = wf.next_step();
        if reuse && wf.at == At::Known && !wf.reuse_known().await {
            wf.at = wf.next_step();
        }
        Ok(Box::new(wf))
    }
}

impl IsolateVoices {
    /// Voice `v`'s card: its facts, its cloning reference as it is now
    /// (one player, its length, marks) and, opened, a range and the edit
    /// buttons.
    fn voice_card(&self, v: &cs_engine::isolate::IsolatedVoice, line: String) -> Node {
        let lang = self.lang;
        let n = v.number;
        let cur = v.current_reference();
        let focused = self.focus == Some(n);
        let title = if cur.edited {
            tr!(lang, isolate_voices::VOICE_EDITED, n = n)
        } else {
            tr!(lang, isolate_voices::VOICE_N, n = n)
        };
        let mut card = Node::trusted(format!("voice-{n}"), "card")
            .prop("title", title)
            .child(text(&format!("voice-{n}-facts"), line));
        let button = |id: String, label: String, icon: &str| {
            Node::trusted(id, "button")
                .prop("label", label)
                .prop("tone", "secondary")
                .prop("icon", icon)
        };
        // One player per voice: the clip that will be cloned, as edited,
        // with its length (the short listening excerpt is not shown: it
        // is not what is cloned).
        let len = edit_words::secs_text(cur.secs, lang);
        let speech = edit_words::secs_text(cur.speech_secs, lang);
        let mut facts = tr!(
            lang,
            isolate_voices::TO_CLONE,
            length = len,
            speech = speech
        );
        if cur.edited {
            let orig = edit_words::secs_text(f64::from(v.reference.secs), lang);
            facts.push_str(&tr!(lang, isolate_voices::ORIGINAL_LENGTH, length = orig));
        }
        card = card
            .child(
                text(&format!("voice-{n}-ref"), facts)
                    .prop("tone", "muted")
                    .prop("size", "sm"),
            )
            .child(
                Node::trusted(format!("voice-{n}-play"), "player")
                    .prop("clip", IsolationClip::Reference(n).name())
                    .prop("label", tr!(lang, isolate_voices::LISTEN_WHAT_CLONED))
                    .prop("durationSecs", cur.secs)
                    .prop("state", "idle"),
            );
        if cur.secs < crate::reference::MIN_SPEECH_SECS {
            card = card.child(
                text(
                    &format!("voice-{n}-short"),
                    edit_words::too_short_mark(cur.secs, lang),
                )
                .prop("tone", "muted")
                .prop("size", "sm"),
            );
        }
        if focused {
            card = card.child(
                Node::trusted(format!("voice-{n}-range-{}", self.edits), "range")
                    .prop("durationSecs", cur.secs)
                    .prop("start", 0.0)
                    .prop("end", cur.secs)
                    .prop("label", tr!(lang, isolate_voices::SELECTION)),
            );
            let mut row = Node::trusted(format!("voice-{n}-edit"), "stack")
                .prop("direction", "row")
                .prop("gap", "sm")
                .child(button(
                    format!("act-keep-{n}"),
                    tr!(lang, isolate_voices::KEEP_SELECTION),
                    "check",
                ))
                .child(button(
                    format!("act-remove-{n}"),
                    tr!(lang, isolate_voices::REMOVE_SELECTION),
                    "scissors",
                ));
            if cur.edited {
                row = row
                    .child(button(
                        format!("act-undo-{n}"),
                        tr!(lang, isolate_voices::UNDO),
                        "close",
                    ))
                    .child(button(
                        format!("act-restore-{n}"),
                        tr!(lang, isolate_voices::RESTORE_ORIGINAL),
                        "wave",
                    ));
            }
            card = card.child(row);
        } else {
            card = card.child(button(
                format!("act-edit-{n}"),
                tr!(lang, isolate_voices::EDIT),
                "pencil",
            ));
        }
        card
    }

    /// The voice an edit is for: the one named, else the one opened or
    /// last used, else the only one.
    fn target(&self, named: Option<u32>) -> Option<u32> {
        let count = self.result.as_ref().map_or(0, |r| r.voices.len()) as u32;
        named
            .or(self.focus)
            .or(self.last)
            .or((count == 1).then_some(1))
    }

    /// The voice "this one" is now: the one whose player was started
    /// last, when started after the editor was opened or an edit made,
    /// else [`Self::target`].
    fn target_now(&self, ctx: &Ctx<'_>) -> Option<u32> {
        let played = ctx.stage.last_player();
        let newer = played
            .as_deref()
            .filter(|_| played != self.seen_player)
            .and_then(|id| {
                id.strip_prefix("voice-")?
                    .strip_suffix("-play")?
                    .parse()
                    .ok()
            })
            .filter(|n| self.result.as_ref().is_some_and(|r| r.voice(*n).is_some()));
        newer.or_else(|| self.target(None))
    }

    /// `focus` and `last` set to `n`, the stage's player noted.
    fn chose(&mut self, ctx: &Ctx<'_>, n: u32, open: bool) {
        if open {
            self.focus = Some(n);
        }
        self.last = Some(n);
        self.seen_player = ctx.stage.last_player();
    }

    /// An edit given as values (the interpreter's `edit`, `seconds`,
    /// `from`, `to`, `voice_number`), checked here and run by the same
    /// path as the words and the buttons.
    async fn fill_edit(
        &mut self,
        ctx: &Ctx<'_>,
        values: &Map<String, Value>,
    ) -> Result<(), String> {
        use super::params::{index_value, seconds_value};
        let lang = self.lang;
        let named = match values.get("voice_number") {
            Some(v) => {
                let n =
                    index_value(v).ok_or_else(|| tr!(lang, isolate_voices::THERE_NO_SUCH_VOICE))?;
                if self.result.as_ref().and_then(|r| r.voice(n)).is_none() {
                    return Err(tr!(lang, isolate_voices::THERE_NO_SUCH_VOICE));
                }
                Some(n)
            }
            None => None,
        };
        let secs = |k: &str| values.get(k).and_then(seconds_value);
        let op = values.get("edit").and_then(Value::as_str).map(str::trim);
        let Some(op) = op else {
            // A voice named alone: its editor opens.
            let n = named.ok_or_else(|| tr!(lang, isolate_voices::HOW_MANY_SECONDS_SAY))?;
            self.chose(ctx, n, true);
            return Ok(());
        };
        let n = named
            .or_else(|| self.target_now(ctx))
            .ok_or_else(|| tr!(lang, isolate_voices::WHICH_VOICE_SAY_EXAMPLE))?;
        let how_much = || tr!(lang, isolate_voices::HOW_MANY_SECONDS_SAY);
        let range = || match (secs("from"), secs("to")) {
            (Some(a), Some(b)) => Ok((a, b)),
            _ => Err(tr!(lang, isolate_voices::DRAG_HANDLES_CHOOSE_SELECTION)),
        };
        let what = match op {
            "trim_start" => VoiceEdit::Apply(EditOp::TrimStart {
                secs: secs("seconds").ok_or_else(how_much)?,
            }),
            "trim_end" => VoiceEdit::Apply(EditOp::TrimEnd {
                secs: secs("seconds").ok_or_else(how_much)?,
            }),
            "keep" => {
                let (start, end) = range()?;
                VoiceEdit::Apply(EditOp::Keep { start, end })
            }
            "remove" => {
                let (start, end) = range()?;
                VoiceEdit::Apply(EditOp::Remove { start, end })
            }
            "undo" => VoiceEdit::Undo,
            "restore" => VoiceEdit::Restore,
            _ => return Err(how_much()),
        };
        self.edit(ctx, n, what).await.map(|_| ())
    }

    /// A spoken (or relayed) edit as the step's input; voice `0` when
    /// none is named, resolved by [`Self::target_now`] when applied.
    fn edit_input(&self, said: Said) -> Input {
        let n = said.voice.unwrap_or(0);
        Input::Action(match said.what {
            EditWords::Op(op) => {
                format!("op-{n}-{}", serde_json::to_string(&op).unwrap_or_default())
            }
            EditWords::CutEnd => format!("cut-end-{n}"),
            EditWords::CutStart => format!("cut-start-{n}"),
            EditWords::CutFrom(t) => format!(
                "op-{n}-{}",
                serde_json::to_string(&EditOp::Keep { start: 0.0, end: t }).unwrap_or_default()
            ),
            EditWords::Undo => format!("undo-{n}"),
            EditWords::Restore => format!("restore-{n}"),
            EditWords::Focus => format!("edit-{n}"),
        })
    }

    /// The selection of voice `n`'s range, as dragged on the version shown.
    fn selection(&self, ctx: &Ctx<'_>, n: u32) -> Option<(f64, f64)> {
        ctx.stage
            .range_value(&format!("voice-{n}-range-{}", self.edits))
    }

    /// Applies an edit to voice `n`'s reference (checked first: the reason
    /// in the user's language), and says it in a few words.
    async fn edit(&mut self, ctx: &Ctx<'_>, n: u32, what: VoiceEdit) -> Result<Next, String> {
        let lang = self.lang;
        let r = self.result.as_ref().ok_or("no result")?;
        let id = r.id.clone();
        let v = r
            .voice(n)
            .ok_or_else(|| tr!(lang, isolate_voices::THERE_NO_SUCH_VOICE))?;
        let cur = v.current_reference();
        match what {
            VoiceEdit::Apply(op) => cs_engine::edit::check(op, cur.secs)
                .map_err(|e| edit_words::edit_error(&e, lang))?,
            VoiceEdit::Undo if !cur.edited => {
                return Err(edit_words::edit_error(
                    &cs_engine::edit::EditError::NothingToUndo,
                    lang,
                ));
            }
            _ => {}
        }
        // The audio changes: what plays of it stops.
        ctx.stage.stop_player(&format!("voice-{n}-play")).await;
        let r = self
            .host
            .edit_voice(&id, n, what)
            .await
            .map_err(|e| e.shown(lang))?;
        let secs = r.voice(n).map_or(0.0, |v| v.current_reference().secs);
        self.result = Some(r);
        self.chose(ctx, n, true);
        self.edits += 1;
        let len = edit_words::secs_words(secs, lang);
        self.said_now = Some(match what {
            VoiceEdit::Apply(_) => tr!(lang, isolate_voices::EDIT_DONE, length = len),
            VoiceEdit::Undo => tr!(lang, isolate_voices::EDIT_UNDONE, length = len),
            VoiceEdit::Restore => tr!(lang, isolate_voices::EDIT_RESTORED, length = len),
        });
        Ok(Next::Show)
    }

    /// An action of the result step: a voice's listen, editor, edits.
    async fn result_action(&mut self, ctx: &Ctx<'_>, a: &str) -> Result<Next, String> {
        let lang = self.lang;
        // Voice 0: the one meant now (named nowhere in the words).
        let resolved;
        let a = match [
            "op-",
            "cut-end-",
            "cut-start-",
            "undo-",
            "restore-",
            "edit-",
        ]
        .iter()
        .find_map(|p| Some((*p, a.strip_prefix(p)?)))
        {
            Some((p, rest)) if rest == "0" || rest.starts_with("0-") => {
                let n = self
                    .target_now(ctx)
                    .ok_or_else(|| tr!(lang, isolate_voices::WHICH_VOICE_SAY_EXAMPLE))?;
                resolved = format!("{p}{n}{}", &rest[1..]);
                resolved.as_str()
            }
            _ => a,
        };
        let num = |p: &str| a.strip_prefix(p).and_then(|n| n.parse::<u32>().ok());
        let listen = if a == "listen" {
            Some(
                self.target_now(ctx)
                    .ok_or_else(|| tr!(lang, isolate_voices::WHICH_VOICE_WOULD_LIKE))?,
            )
        } else {
            num("listen-")
        };
        if let Some(n) = listen {
            self.chose(ctx, n, false);
            // Through the voice's own player: it shows playing until the
            // sound really ends.
            ctx.stage
                .play_player(&format!("voice-{n}-play"))
                .await
                .map_err(|e| e.shown(lang))?;
            return Ok(Next::Show);
        }
        if let Some(n) = num("edit-") {
            if self.result.as_ref().and_then(|r| r.voice(n)).is_none() {
                return Err(tr!(lang, isolate_voices::THERE_NO_SUCH_VOICE));
            }
            self.chose(ctx, n, true);
            return Ok(Next::Show);
        }
        if let Some(n) = num("undo-") {
            return self.edit(ctx, n, VoiceEdit::Undo).await;
        }
        if let Some(n) = num("restore-") {
            return self.edit(ctx, n, VoiceEdit::Restore).await;
        }
        let secs = |n: u32| {
            self.result
                .as_ref()
                .and_then(|r| r.voice(n))
                .map_or(0.0, |v| v.current_reference().secs)
        };
        let no_selection = || tr!(lang, isolate_voices::DRAG_HANDLES_CHOOSE_SELECTION);
        if let Some(n) = num("keep-").or(num("remove-")) {
            let (start, end) = self.selection(ctx, n).ok_or_else(no_selection)?;
            let op = if a.starts_with("keep-") {
                EditOp::Keep { start, end }
            } else {
                EditOp::Remove { start, end }
            };
            return self.edit(ctx, n, VoiceEdit::Apply(op)).await;
        }
        let how_much = || tr!(lang, isolate_voices::HOW_MANY_SECONDS_SAY);
        if let Some(n) = num("cut-end-") {
            let len = secs(n);
            let op = match self.selection(ctx, n) {
                Some((_, end)) if end < len - 0.05 => EditOp::TrimEnd { secs: len - end },
                _ => return Err(how_much()),
            };
            return self.edit(ctx, n, VoiceEdit::Apply(op)).await;
        }
        if let Some(n) = num("cut-start-") {
            let op = match self.selection(ctx, n) {
                Some((start, _)) if start > 0.05 => EditOp::TrimStart { secs: start },
                _ => return Err(how_much()),
            };
            return self.edit(ctx, n, VoiceEdit::Apply(op)).await;
        }
        if let Some(rest) = a.strip_prefix("op-")
            && let Some((n, op)) = rest.split_once('-')
            && let (Ok(n), Ok(op)) = (n.parse::<u32>(), serde_json::from_str::<EditOp>(op))
        {
            return self.edit(ctx, n, VoiceEdit::Apply(op)).await;
        }
        Err("unknown action".into())
    }

    fn range(&self) -> (f64, f64) {
        cs_engine::isolate::default_range(&self.url, self.start, self.end)
    }

    /// "Choose an excerpt instead": `clone_voice` at the link's range step,
    /// the link and what it had gathered (`carry`) kept; nothing isolated.
    fn to_excerpt(&self) -> Value {
        let mut args = self.carry.clone();
        args.insert("url".into(), self.url.clone().into());
        args.insert("mode".into(), "video".into());
        args.insert("link_use".into(), clone_voice::LINK_RANGE.into());
        log::info!("isolate_voices: hand-over to clone_voice for an excerpt instead");
        json!({
            "isolated": false,
            "say": tr!(self.lang, isolate_voices::CHOOSE_EXCERPT_SAID),
            "private": {"start": {"workflow": "clone_voice", "args": args}},
        })
    }

    /// Asks the download memory about the link and range, when they
    /// changed.
    async fn refresh_recall(&mut self) {
        if self.url.is_empty() {
            return;
        }
        let (a, b) = self.range();
        let key = (self.url.clone(), a, b);
        if self.recall_key.as_ref() == Some(&key) {
            return;
        }
        self.recall = self.host.recall(&self.url, a, b).await;
        self.recall_key = Some(key);
        self.reuse = None;
        self.detail = self
            .recall
            .as_ref()
            .filter(|r| r.done.is_none())
            .and_then(|r| super::known::video_detail(r, self.lang, true));
    }

    /// The first thing still needed.
    fn next_step(&self) -> At {
        if self.url.is_empty() {
            return At::Link;
        }
        if self.reuse.is_none() && self.recall.as_ref().is_some_and(|r| r.done.is_some()) {
            return At::Known;
        }
        let (a, b) = self.range();
        if b - a > cs_engine::isolate::ASK_OVER_SECS && !self.long_ok {
            return At::Long;
        }
        if self.offer().is_some() {
            return At::Offer;
        }
        At::Working
    }

    /// The model offered now: a required one first.
    fn offer(&self) -> Option<&NeededModel> {
        self.missing.iter().find(|m| !m.optional).or_else(|| {
            self.missing
                .iter()
                .find(|m| m.optional && !self.skipped.contains(&m.id))
        })
    }

    fn go(&mut self, to: At) {
        if !matches!(self.at, At::Installing | At::Working) {
            self.history.push(self.at);
        }
        self.at = to;
    }

    fn working_label(&self) -> String {
        match self.progress {
            Some(p) => Self::label_for(self.lang, p),
            None => tr!(self.lang, isolate_voices::GETTING_READY),
        }
    }

    fn result_step(&self, r: &IsolationResult) -> Step {
        let lang = self.lang;
        let n = r.voices.len();
        let say = trn!(lang, isolate_voices::FOUND_VOICES, n);
        let say = self.said_now.clone().unwrap_or(say);
        let mut options: Vec<Opt> = r
            .voices
            .iter()
            .map(|v| {
                Opt::new(
                    &format!("clone-{}", v.number),
                    tr!(lang, isolate_voices::CLONE_VOICE, n = v.number),
                )
                .icon("voice")
            })
            .collect();
        options.push(
            Opt::new("again", tr!(lang, isolate_voices::ANOTHER_PART))
                .said(lang, cs_lang::lex::isolate_voices::ANOTHER_PART),
        );
        options.push(
            Opt::new("done", tr!(lang, isolate_voices::DONE))
                .said(lang, cs_lang::lex::isolate_voices::DONE),
        );
        let mut s = Step::new(
            "iso-result",
            tr!(lang, isolate_voices::VOICES_VIDEO),
            say,
            Expect::Choice { options },
        );
        s.can_back = false;
        // Cancel leaves, as Terminer does; undoing an edit has its own
        // words (`edit_words` `undo`).
        s.body.push(
            Node::trusted("iso-honesty", "notice")
                .prop("tone", "info")
                .prop(
                    "text",
                    tr!(lang, isolate_voices::SEPARATION_AUTOMATIC_MAY_CONFUSE),
                ),
        );
        let mix = Node::trusted("iso-mix", "stack")
            .prop("direction", "row")
            .prop("gap", "md")
            .child(
                Node::trusted("play-original", "player")
                    .prop("clip", IsolationClip::Original.name())
                    .prop("label", tr!(lang, isolate_voices::ORIGINAL))
                    .prop("durationSecs", r.duration_secs)
                    .prop("state", "idle"),
            )
            .child(
                Node::trusted("play-vocals", "player")
                    .prop("clip", IsolationClip::Vocals.name())
                    .prop("label", tr!(lang, isolate_voices::ISOLATED_VOICES))
                    .prop("durationSecs", r.duration_secs)
                    .prop("state", "idle"),
            );
        s.body.push(mix);
        for v in &r.voices {
            let pitch = match v.pitch_hint.as_deref() {
                Some("low") => tr!(lang, isolate_voices::PITCH_LOW),
                Some("high") => tr!(lang, isolate_voices::PITCH_HIGH),
                Some("medium") => tr!(lang, isolate_voices::PITCH_MEDIUM),
                _ => String::new(),
            };
            let ranges: Vec<String> = v
                .ranges
                .iter()
                .take(6)
                .map(|(a, b)| format!("{}–{}", clock(*a), clock(*b)))
                .collect();
            let more = if v.ranges.len() > 6 { " …" } else { "" };
            let line = tr!(
                lang,
                isolate_voices::VOICE_LINE,
                secs = format!("{:.0}", v.speech_secs),
                pitch = pitch,
                ranges = ranges.join(", "),
                more = more
            );
            s.body.push(self.voice_card(v, line));
        }
        if !r.discarded.is_empty() {
            let secs: f32 = r.discarded.iter().map(|d| d.speech_secs).sum();
            let line = tr!(
                lang,
                isolate_voices::SET_ASIDE,
                groups = r.discarded.len(),
                secs = format!("{secs:.0}")
            );
            s.body.push(
                text("iso-discarded", line)
                    .prop("tone", "muted")
                    .prop("size", "sm")
                    .prop("clamp", 1),
            );
        }
        s
    }
}

#[async_trait]
impl Workflow for IsolateVoices {
    fn step(&self) -> Step {
        let lang = self.lang;
        let mut s = match self.at {
            At::Link => {
                let mut fields = vec![
                    Field::text("url", tr!(lang, isolate_voices::YOUTUBE_LINK))
                        .placeholder("https://youtu.be/…"),
                    Field::text("start", tr!(lang, isolate_voices::START_OPTIONAL))
                        .placeholder("0:47")
                        .help(tr!(lang, isolate_voices::DEFAULT_TWO_MINUTES_FROM)),
                    Field::text("end", tr!(lang, isolate_voices::END_OPTIONAL)).placeholder("2:47"),
                ];
                if !self.url.is_empty() {
                    fields[0] = fields[0].clone().value(self.url.clone());
                }
                if let Some(a) = self.start {
                    fields[1] = fields[1].clone().value(clock(a));
                }
                if let Some(b) = self.end {
                    fields[2] = fields[2].clone().value(clock(b));
                }
                let mut s = Step::new(
                    "iso-link",
                    tr!(lang, isolate_voices::ISOLATE_VOICES_VIDEO),
                    tr!(lang, isolate_voices::GIVE_ME_YOUTUBE_LINK),
                    Expect::Form {
                        fields,
                        submit: tr!(lang, isolate_voices::ISOLATE_VOICES),
                    },
                );
                s.paste = vec!["url"];
                s
            }
            At::Known => {
                let (a, b) = self.range();
                let r = self.recall.clone().unwrap_or_default();
                let mut s = Step::new(
                    "iso-known",
                    tr!(lang, isolate_voices::ALREADY_DONE),
                    super::known::video_question(&r, lang),
                    Expect::Choice {
                        options: super::known::options(lang),
                    },
                );
                s.body.extend(super::known::video_facts(&r, a, b, lang));
                s
            }
            At::Long => {
                let (a, b) = self.range();
                let est = self.host.estimate_secs(b - a);
                let mut s = Step::new(
                    "iso-long",
                    tr!(lang, isolate_voices::LONG_PART),
                    tr!(
                        lang,
                        isolate_voices::LONG_ASK,
                        length = clock(b - a),
                        minutes = (est / 60.0).ceil()
                    ),
                    Expect::Choice {
                        options: vec![
                            Opt::new("continue", tr!(lang, isolate_voices::CONTINUE))
                                .said(lang, cs_lang::lex::isolate_voices::CONTINUE),
                            Opt::new("shorten", tr!(lang, isolate_voices::CHOOSE_SHORTER_PART))
                                .said(lang, cs_lang::lex::isolate_voices::SHORTEN),
                        ],
                    },
                );
                s.body.push(text(
                    "iso-estimate",
                    tr!(
                        lang,
                        isolate_voices::ESTIMATE,
                        start = clock(a),
                        end = clock(b),
                        minutes = format!("{:.0}", (est / 60.0).ceil())
                    ),
                ));
                s
            }
            At::Offer => {
                let m = self.offer().cloned().unwrap_or(NeededModel {
                    id: String::new(),
                    name: String::new(),
                    what: String::new(),
                    bytes: 0,
                    licence: String::new(),
                    optional: true,
                });
                let size = mb(m.bytes, lang);
                let ask = if m.optional {
                    tr!(
                        lang,
                        isolate_voices::OPTIONAL_ASK,
                        model = m.name,
                        size = size
                    )
                } else {
                    tr!(
                        lang,
                        isolate_voices::REQUIRED_ASK,
                        model = m.name,
                        size = size
                    )
                };
                // Downloading accepts the model's licence: a trusted confirm,
                // its box ticked by a click, never a spoken word nor a
                // model's answer (`user_only`).
                let say = format!("{ask} {}", tr!(lang, approvals::install::LICENCE_CLICK));
                let mut s = Step::new(
                    "iso-offer",
                    tr!(lang, isolate_voices::MODEL_DOWNLOAD),
                    say,
                    Expect::Confirm {
                        title: tr!(lang, approvals::install::TITLE, name = m.name),
                        check: tr!(lang, approvals::install::LICENCE_CHECK, licence = m.licence),
                        confirm: tr!(
                            lang,
                            approvals::install::CONFIRM,
                            licence = m.licence,
                            size = size
                        ),
                        cancel: if m.optional {
                            tr!(lang, isolate_voices::GO_WITHOUT)
                        } else {
                            tr!(lang, isolate_voices::NOT_NOW)
                        },
                        decline: true,
                        alt: None,
                    },
                );
                s.body.push(text("iso-offer-what", m.what.clone()));
                s.body.push(text(
                    "iso-offer-facts",
                    tr!(
                        lang,
                        isolate_voices::OFFER_FACTS,
                        model = m.name,
                        size = size,
                        licence = m.licence
                    ),
                ));
                s
            }
            At::Installing => {
                let name = self.offer().map(|m| m.name.clone()).unwrap_or_default();
                let mut s = Step::new(
                    "iso-installing",
                    tr!(lang, isolate_voices::INSTALLING, model = name),
                    "",
                    Expect::Progress {
                        label: tr!(lang, isolate_voices::PREPARING),
                    },
                );
                // The block follows the shared install slot (phase, bytes,
                // detail, as the app's banner); its Cancel stops it.
                s.install = self.offer().map(|m| m.id.clone());
                s.cancellable = true;
                s
            }
            At::Working => {
                let mut s = Step::new(
                    "iso-working",
                    tr!(lang, isolate_voices::ISOLATING_VOICES),
                    tr!(lang, isolate_voices::AM_ISOLATING_VOICES_TAKES),
                    Expect::Progress {
                        label: self.working_label(),
                    },
                );
                s.fraction = self.progress.and_then(|p| p.fraction);
                s.cancellable = true;
                s.backgroundable = true;
                if let Some(d) = &self.detail {
                    s.body.push(
                        text("iso-detail", d.clone())
                            .prop("tone", "muted")
                            .prop("size", "sm"),
                    );
                }
                s
            }
            At::Result => match &self.result {
                Some(r) => self.result_step(r),
                None => Step::new("iso-none", "", "", Expect::Choice { options: vec![] }),
            },
            At::Failed => {
                use cs_lang::lex::isolate_voices as w;
                let line = self.failure.clone().unwrap_or_default();
                // Said once: one sentence with the cause; the figures and
                // what to do are on the step.
                let say = if self.memory_short {
                    tr!(lang, isolate_voices::FAILED_MEMORY_SAY)
                } else {
                    line.clone()
                };
                let mut options =
                    vec![Opt::new("retry", tr!(lang, isolate_voices::RETRY)).said(lang, w::RETRY)];
                if self.memory_short {
                    options.push(
                        Opt::new("anyway", tr!(lang, isolate_voices::TRY_ANYWAY))
                            .said(lang, w::ANYWAY),
                    );
                }
                options.push(
                    Opt::new("excerpt", tr!(lang, isolate_voices::CHOOSE_EXCERPT_INSTEAD))
                        .said(lang, w::EXCERPT),
                );
                let mut s = Step::new(
                    "iso-failed",
                    tr!(lang, isolate_voices::FAILED_TITLE),
                    say,
                    Expect::Choice { options },
                );
                s.body.push(
                    Node::trusted("iso-failed-why", "notice")
                        .prop("tone", "warning")
                        .prop("text", line),
                );
                s
            }
            At::Anyway => {
                let mut s = Step::new(
                    "iso-anyway",
                    tr!(lang, isolate_voices::ANYWAY_TITLE),
                    tr!(lang, isolate_voices::ANYWAY_SAY),
                    Expect::Confirm {
                        title: tr!(lang, isolate_voices::ANYWAY_CONFIRM_TITLE),
                        check: tr!(lang, isolate_voices::ANYWAY_CHECK),
                        confirm: tr!(lang, isolate_voices::ANYWAY_CONFIRM),
                        cancel: tr!(lang, isolate_voices::ANYWAY_BACK),
                        decline: true,
                        alt: None,
                    },
                );
                if let Some(l) = &self.failure {
                    s.body.push(text("iso-anyway-why", l.clone()));
                }
                s
            }
            At::None => Step::new(
                "iso-none",
                tr!(lang, isolate_voices::NO_VOICE),
                tr!(lang, isolate_voices::FOUND_NO_CLEAR_ENOUGH),
                Expect::Choice {
                    options: vec![
                        Opt::new("again", tr!(lang, isolate_voices::ANOTHER_PART))
                            .said(lang, cs_lang::lex::isolate_voices::TRY_AGAIN),
                        Opt::new("done", tr!(lang, isolate_voices::DONE))
                            .said(lang, cs_lang::lex::isolate_voices::NONE_DONE),
                    ],
                },
            ),
        };
        if s.notice.is_none() {
            s.notice = self.notice.clone();
        }
        if matches!(self.at, At::Link) && self.history.is_empty() {
            s.can_back = false;
        }
        s
    }

    async fn answer(&mut self, ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        self.notice = None;
        match (self.at, input) {
            (At::Link, Input::Form(f)) => {
                let get = |k: &str| {
                    f.get(k)
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string()
                };
                let url = get("url");
                if let Some(why) = crate::range_text::link_refusal(lang, &url) {
                    return Err(why);
                }
                let (sa, ea) = (get("start"), get("end"));
                let start = if sa.is_empty() {
                    None
                } else {
                    Some(
                        parse_secs(&sa)
                            .ok_or_else(|| tr!(lang, isolate_voices::START_NOT_TIME_EXAMPLE))?,
                    )
                };
                let end = if ea.is_empty() {
                    None
                } else {
                    Some(
                        parse_secs(&ea)
                            .ok_or_else(|| tr!(lang, isolate_voices::END_NOT_TIME_EXAMPLE))?,
                    )
                };
                let (a, b) = cs_engine::isolate::default_range(&url, start, end);
                cs_engine::media::validate_long_range(a, b).map_err(|e| e.to_string())?;
                self.url = url;
                self.start = start;
                self.end = end;
                self.long_ok = false;
                self.refresh_recall().await;
                let next = self.next_step();
                self.go(next);
                Ok(Next::Show)
            }
            (At::Known, Input::Choice(c)) => {
                if c == "reuse" {
                    if self.reuse_known().await {
                        return Ok(Next::Show);
                    }
                } else {
                    self.reuse = Some(false);
                    self.detail = None;
                }
                let next = self.next_step();
                self.go(next);
                Ok(Next::Show)
            }
            (At::Long, Input::Choice(c)) => {
                if c == "continue" {
                    self.long_ok = true;
                    let next = self.next_step();
                    self.go(next);
                } else {
                    self.go(At::Link);
                }
                Ok(Next::Show)
            }
            // Only the trusted confirm's click, its box ticked, accepts the
            // licence and starts the download.
            (At::Offer, Input::Confirm(Some(_))) => {
                if self.offer().is_some() {
                    self.go(At::Installing);
                } else {
                    let next = self.next_step();
                    self.go(next);
                }
                Ok(Next::Show)
            }
            (At::Offer, Input::Action(a)) if a == "decline" => {
                let Some(m) = self.offer().cloned() else {
                    let next = self.next_step();
                    self.go(next);
                    return Ok(Next::Show);
                };
                if m.optional {
                    self.skipped.push(m.id);
                    let next = self.next_step();
                    self.go(next);
                    Ok(Next::Show)
                } else {
                    Ok(Next::Done(json!({
                        "isolated": false,
                        "say": tr!(lang, isolate_voices::ALL_RIGHT_ANOTHER_TIME),
                    })))
                }
            }
            (At::Result, Input::Choice(c)) => {
                // "Clone this voice": the one meant now.
                let c = if c == "clone-0" {
                    let n = self
                        .target_now(ctx)
                        .ok_or_else(|| tr!(lang, isolate_voices::WHICH_VOICE_WOULD_LIKE))?;
                    format!("clone-{n}")
                } else {
                    c
                };
                if let Some(n) = c.strip_prefix("clone-").and_then(|n| n.parse::<u32>().ok()) {
                    let r = self.result.as_ref().ok_or("no result")?;
                    let Some(v) = r.voice(n) else {
                        return Err(tr!(lang, isolate_voices::THERE_NO_SUCH_VOICE));
                    };
                    // The length rule belongs to cloning: an edit made the
                    // reference too short; it is kept, cloning explains.
                    let secs = v.current_reference().secs;
                    if secs < crate::reference::MIN_SPEECH_SECS {
                        self.focus = Some(n);
                        self.last = Some(n);
                        return Err(edit_words::too_short_to_clone(secs, lang));
                    }
                    ctx.host.stop_playing().await;
                    return Ok(Next::Done(json!({
                        "isolated": true,
                        "handover": {
                            "isolation": r.id,
                            "voice": n,
                            "language": self.language,
                            "carry": self.carry,
                        },
                        "say": tr!(lang, isolate_voices::PREPARING_VOICE, n = n),
                    })));
                }
                match c.as_str() {
                    "again" => {
                        self.result = None;
                        self.recall_key = None;
                        self.focus = None;
                        self.last = None;
                        self.said_now = None;
                        self.go(At::Link);
                        Ok(Next::Show)
                    }
                    _ => Ok(Next::Done(json!({
                        "isolated": true,
                        "say": tr!(lang, isolate_voices::DONE_SAID),
                    }))),
                }
            }
            (At::Result, Input::Action(a)) => self.result_action(ctx, &a).await,
            (At::Failed, Input::Choice(c)) => match c.as_str() {
                "retry" => {
                    self.at = At::Working;
                    Ok(Next::Show)
                }
                "anyway" if self.memory_short => {
                    self.go(At::Anyway);
                    Ok(Next::Show)
                }
                "excerpt" => Ok(Next::Done(self.to_excerpt())),
                _ => Err(tr!(lang, isolate_voices::ANSWER_DOES_NOT_FIT)),
            },
            // Only the trusted confirm's click, its box ticked, gets here
            // with a consent: never a model's argument nor a spoken word.
            (At::Anyway, Input::Confirm(Some(_))) => {
                self.despite_memory = true;
                self.at = At::Working;
                Ok(Next::Show)
            }
            (At::Anyway, Input::Action(a)) if a == "decline" => {
                self.history.pop();
                self.at = At::Failed;
                Ok(Next::Show)
            }
            (At::None, Input::Choice(c)) => {
                if c == "again" {
                    self.go(At::Link);
                    Ok(Next::Show)
                } else {
                    Ok(Next::Done(json!({
                        "isolated": false,
                        "say": tr!(lang, isolate_voices::DONE_SAID),
                    })))
                }
            }
            _ => Err(tr!(lang, isolate_voices::ANSWER_DOES_NOT_FIT)),
        }
    }

    async fn progress(&mut self, ctx: &Ctx<'_>) -> Next {
        let lang = self.lang;
        match self.at {
            At::Installing => {
                let Some(m) = self.offer().cloned() else {
                    self.at = self.next_step();
                    return Next::Show;
                };
                // The block follows the slot's status (`Step::install`).
                let progress: crate::isolation::Fraction = Arc::new(|_: f32| {});
                match self.host.install_model(&m.id, progress).await {
                    Ok(()) => {
                        self.missing.retain(|x| x.id != m.id);
                        self.at = self.next_step();
                    }
                    Err(e) => {
                        self.notice = Some(tr!(
                            lang,
                            isolate_voices::DOWNLOAD_FAILED,
                            model = m.name,
                            error = e.shown(lang)
                        ));
                        self.at = At::Offer;
                    }
                }
                Next::Show
            }
            At::Working => {
                let (a, b) = self.range();
                let shown = self.step();
                let (stage, lang2) = (ctx.stage.clone(), ctx.lang);
                let me = Arc::new(std::sync::Mutex::new((
                    shown,
                    -1i32,
                    None::<IsolationStage>,
                )));
                let label_lang = lang;
                // Sent to the background: the stage shows other things.
                let detached = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let gone = detached.clone();
                let on: crate::isolation::OnProgress = Arc::new(move |p: IsolationProgress| {
                    if gone.load(std::sync::atomic::Ordering::SeqCst) {
                        // In the background: the stage's work strip only.
                        stage.set_work(
                            Some(tr!(
                                label_lang,
                                isolate_voices::BACKGROUND_STRIP,
                                label = IsolateVoices::label_for(label_lang, p)
                            )),
                            p.fraction,
                        );
                        return;
                    }
                    let mut g = me.lock().unwrap_or_else(|e| e.into_inner());
                    let pct = p.fraction.map_or(-1, |f| (f * 100.0) as i32);
                    if g.1 == pct && g.2 == Some(p.stage) {
                        return;
                    }
                    g.1 = pct;
                    g.2 = Some(p.stage);
                    let tmp = IsolateVoices::label_for(label_lang, p);
                    let mut s = g.0.clone();
                    s.fraction = p.fraction;
                    s.expects = Expect::Progress { label: tmp };
                    stage.show_host(super::render(&s, lang2), Some(s.title.clone()));
                });
                let again = self.reuse == Some(false);
                let despite = std::mem::take(&mut self.despite_memory);
                // On a task of its own: it may outlive this step (sent to
                // the background).
                let (host, url, language, stop) = (
                    self.host.clone(),
                    self.url.clone(),
                    self.language.clone(),
                    ctx.stop.clone(),
                );
                let mut work = tokio::spawn(async move {
                    if again {
                        host.isolate_again(&url, a, b, &language, on, stop, despite)
                            .await
                    } else {
                        host.isolate(&url, a, b, &language, on, stop, despite).await
                    }
                });
                let joined = tokio::select! {
                    r = &mut work => r,
                    () = ctx.detach.cancelled() => {
                        detached.store(true, std::sync::atomic::Ordering::SeqCst);
                        ctx.stage.set_work(
                            Some(tr!(
                                lang,
                                isolate_voices::BACKGROUND_STRIP,
                                label = self.step().title
                            )),
                            None,
                        );
                        self.go_on_in_background(ctx, work, a, b);
                        return Next::Done(json!({
                            "say": tr!(lang, isolate_voices::BACKGROUND_GOING),
                            "background": true,
                        }));
                    }
                };
                let r = joined.unwrap_or_else(|_| {
                    Err(crate::ApiError::failed(mt!(
                        workflows::isolate_voices::UNAVAILABLE
                    )))
                });
                self.progress = None;
                // The memory changed: asked again for the next request.
                self.recall_key = None;
                match r {
                    Ok(r) if r.voices.is_empty() => {
                        self.result = Some(r);
                        self.at = At::None;
                    }
                    Ok(r) => {
                        self.result = Some(r);
                        self.at = At::Result;
                    }
                    Err(_) if ctx.stop.is_cancelled() => {
                        self.notice = Some(tr!(lang, isolate_voices::ISOLATION_CANCELLED));
                        self.at = At::Link;
                    }
                    // A link or range problem: the link step, saying why.
                    Err(e) if e.media().is_some() || e.range().is_some() => {
                        self.notice = Some(if again {
                            tr!(lang, isolate_voices::PREVIOUS_KEPT, error = e.shown(lang))
                        } else {
                            e.shown(lang)
                        });
                        self.at = At::Link;
                    }
                    // Anything else: why, and the ways forward.
                    Err(e) => {
                        self.memory_short =
                            matches!(e.work(), Some(WorkProblem::SeparatorMemory { .. }));
                        self.failure = Some(if again {
                            tr!(lang, isolate_voices::PREVIOUS_KEPT, error = e.shown(lang))
                        } else {
                            e.shown(lang)
                        });
                        self.at = At::Failed;
                    }
                }
                Next::Show
            }
            _ => Next::Show,
        }
    }

    fn back(&mut self) -> bool {
        match self.history.pop() {
            Some(p) => {
                self.at = p;
                self.notice = None;
                true
            }
            None => false,
        }
    }

    async fn cleanup(&mut self, ctx: &Ctx<'_>) {
        ctx.host.stop_playing().await;
    }

    fn spoken_answer(
        &self,
        step: &Step,
        said: &str,
        lang: cs_lang::Lang,
    ) -> Option<super::voice::Spoken> {
        if self.at == At::Result
            && let Some(r) = &self.result
        {
            if let Some(e) = edit_words::parse(self.lang, said) {
                return Some(super::voice::Spoken::Input(self.edit_input(e)));
            }
            let lex = cs_lang::lexicon(lang);
            if lex.is(cs_lang::lex::isolate_voices::CLONE_THIS, said) {
                return Some(super::voice::Spoken::Input(Input::Choice("clone-0".into())));
            }
            if lex.is(cs_lang::lex::isolate_voices::LISTEN_ALONE, said)
                && self.target(None).is_some()
            {
                return Some(super::voice::Spoken::Input(Input::Action("listen".into())));
            }
            match voice_command(lang, said, r.voices.len() as u32) {
                Some(VoiceCommand::Listen(n)) => {
                    return Some(super::voice::Spoken::Input(Input::Action(format!(
                        "listen-{n}"
                    ))));
                }
                Some(VoiceCommand::Clone(n)) => {
                    return Some(super::voice::Spoken::Input(Input::Choice(format!(
                        "clone-{n}"
                    ))));
                }
                None => {}
            }
        }
        super::voice::match_spoken(step, said, lang)
    }

    fn model_answer(&self, answer: &Value) -> Option<ModelAnswer> {
        // What the user said, relayed: read with the same rules as speech.
        if self.at != At::Result {
            return None;
        }
        let said = answer.as_str()?;
        edit_words::parse(self.lang, said).map(|e| ModelAnswer::Input(self.edit_input(e)))
    }

    fn spoken_values(&self, said: &str) -> Option<Map<String, Value>> {
        // A link said or dictated at the link step.
        if self.at != At::Link {
            return None;
        }
        let url = cs_engine::media::find_link(said)?;
        let mut m = Map::new();
        m.insert("url".into(), url.into());
        Some(m)
    }

    async fn fill(
        &mut self,
        ctx: &Ctx<'_>,
        values: &Map<String, Value>,
    ) -> Result<Vec<String>, String> {
        let lang = self.lang;
        if self.at == At::Result
            && ["edit", "seconds", "from", "to", "voice_number"]
                .iter()
                .any(|k| values.contains_key(*k))
        {
            self.fill_edit(ctx, values).await?;
            return Ok(values.keys().cloned().collect());
        }
        let s = |k: &str| {
            values.get(k).map(|v| match v {
                Value::String(s) => s.trim().to_string(),
                Value::Number(n) => n.to_string(),
                _ => String::new(),
            })
        };
        let mut url = self.url.clone();
        if let Some(u) = s("url") {
            if let Some(why) = crate::range_text::link_refusal(lang, &u) {
                return Err(why);
            }
            url = u;
        }
        let start = match s("start") {
            Some(v) => {
                Some(parse_secs(&v).ok_or_else(|| mt!(workflows::isolate_voices::START_NOT_TIME))?)
            }
            None => self.start,
        };
        let end = match s("end") {
            Some(v) => {
                Some(parse_secs(&v).ok_or_else(|| mt!(workflows::isolate_voices::END_NOT_TIME))?)
            }
            None => self.end,
        };
        if !url.is_empty() {
            let (a, b) = cs_engine::isolate::default_range(&url, start, end);
            cs_engine::media::validate_long_range(a, b).map_err(|e| e.to_string())?;
        }
        if matches!(self.at, At::Working | At::Installing | At::Result) {
            return Err(tr!(lang, isolate_voices::ISOLATION_HAS_ALREADY_STARTED));
        }
        self.url = url;
        self.start = start;
        self.end = end;
        self.refresh_recall().await;
        let next = self.next_step();
        if next != self.at {
            self.go(next);
        }
        Ok(values.keys().cloned().collect())
    }

    fn slots(&self) -> Value {
        let (a, b) = self.range();
        json!({
            "url": (!self.url.is_empty()).then(|| self.url.clone()),
            "start": a, "end": b,
            "voices": self.result.as_ref().map(|r| r.voices.len()),
            "missing": if self.url.is_empty() { vec!["url"] } else { vec![] },
        })
    }
}

impl IsolateVoices {
    /// Opens the stored result the download memory found for this link
    /// and range; false (said in one line) when it is gone meanwhile.
    async fn reuse_known(&mut self) -> bool {
        let id = self
            .recall
            .as_ref()
            .and_then(|r| r.done.as_ref())
            .and_then(|d| d.result_id.clone())
            .unwrap_or_default();
        match self.host.reopen(&id).await {
            Ok(r) => {
                self.reuse = Some(true);
                self.at = if r.voices.is_empty() {
                    At::None
                } else {
                    At::Result
                };
                self.result = Some(r);
                true
            }
            Err(_) => {
                // Gone meanwhile: done again, said in one line.
                self.notice = Some(tr!(self.lang, isolate_voices::RESULT_GONE_AM_ISOLATING));
                self.reuse = Some(false);
                false
            }
        }
    }

    /// The isolation goes on without the workflow: when it ends, the host
    /// starts this workflow again on its stored result, or says why it
    /// failed.
    fn go_on_in_background(
        &self,
        ctx: &Ctx<'_>,
        work: tokio::task::JoinHandle<crate::ApiResult<IsolationResult>>,
        a: f64,
        b: f64,
    ) {
        let (host, stage, lang, stop, url) = (
            ctx.host.clone(),
            ctx.stage.clone(),
            self.lang,
            ctx.stop.clone(),
            self.url.clone(),
        );
        tokio::spawn(async move {
            let out = match work.await {
                Ok(Ok(_)) => {
                    let mut args = Map::new();
                    args.insert("url".into(), url.into());
                    args.insert("start".into(), a.to_string().into());
                    args.insert("end".into(), b.to_string().into());
                    args.insert("reuse".into(), "reuse".into());
                    Ok(args)
                }
                Ok(Err(_)) if stop.is_cancelled() => {
                    Err(tr!(lang, isolate_voices::ISOLATION_CANCELLED))
                }
                Ok(Err(e)) => Err(tr!(
                    lang,
                    isolate_voices::BACKGROUND_FAILED,
                    error = e.shown(lang)
                )),
                Err(_) => Err(tr!(
                    lang,
                    isolate_voices::BACKGROUND_FAILED,
                    error = mt!(workflows::isolate_voices::UNAVAILABLE)
                )),
            };
            log::info!(
                "isolation in the background: {}",
                if out.is_ok() { "done" } else { "not done" }
            );
            stage.set_work(None, None);
            host.background_done("isolate_voices", out);
        });
    }

    fn label_for(lang: Lang, p: IsolationProgress) -> String {
        let me = IsolateVoicesLabel { lang, p };
        me.label()
    }
}

struct IsolateVoicesLabel {
    lang: Lang,
    p: IsolationProgress,
}

impl IsolateVoicesLabel {
    fn label(&self) -> String {
        let lang = self.lang;
        let what = match self.p.stage {
            IsolationStage::Downloading => {
                tr!(lang, isolate_voices::DOWNLOADING_AUDIO)
            }
            IsolationStage::Separating => tr!(lang, isolate_voices::SEPARATING_VOICES_FROM_MUSIC),
            IsolationStage::Detecting => tr!(lang, isolate_voices::FINDING_SPEECH),
            IsolationStage::Recognising => {
                tr!(lang, isolate_voices::TELLING_VOICES_APART)
            }
            IsolationStage::Transcribing => tr!(lang, isolate_voices::TRANSCRIBING),
        };
        match self.p.remaining_secs {
            Some(s) if s >= 1.0 => {
                let left = if s >= 90.0 {
                    tr!(lang, isolate_voices::MINUTES_SHORT, n = (s / 60.0).round())
                } else {
                    tr!(lang, isolate_voices::SECONDS_SHORT, n = s.round())
                };
                tr!(lang, isolate_voices::TIME_LEFT, what = what, left = left)
            }
            _ => format!("{what}…"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_choices_are_read_in_code() {
        use VoiceCommand::*;
        assert_eq!(
            voice_command(Lang::French, "clone la voix numéro 2", 3),
            Some(Clone(2))
        );
        assert_eq!(
            voice_command(Lang::French, "Écoute la voix 1.", 3),
            Some(Listen(1))
        );
        assert_eq!(
            voice_command(Lang::French, "la deuxième", 3),
            Some(Clone(2))
        );
        assert_eq!(
            voice_command(Lang::French, "prends la première", 2),
            Some(Clone(1))
        );
        assert_eq!(
            voice_command(Lang::French, "fais-moi écouter la troisième", 3),
            Some(Listen(3))
        );
        assert_eq!(
            voice_command(Lang::French, "clone voice two", 2),
            Some(Clone(2))
        );
        // Out of range, negated, no number, or too long: not read.
        assert_eq!(voice_command(Lang::French, "la cinquième", 3), None);
        assert_eq!(voice_command(Lang::French, "pas la deuxième", 3), None);
        assert_eq!(
            voice_command(Lang::French, "clone une voix", 3),
            Some(Clone(1))
        );
        assert_eq!(
            voice_command(
                Lang::French,
                "je ne sais pas trop quoi faire avec la vidéo numéro deux ce soir",
                3
            ),
            None
        );
        assert_eq!(voice_command(Lang::French, "bonjour", 3), None);
    }

    #[test]
    fn times_parse() {
        assert_eq!(parse_secs("47"), Some(47.0));
        assert_eq!(parse_secs("0:47"), Some(47.0));
        assert_eq!(parse_secs("1:02:03"), Some(3723.0));
        assert_eq!(parse_secs("1m2s"), Some(62.0));
        assert_eq!(parse_secs("x"), None);
    }
}

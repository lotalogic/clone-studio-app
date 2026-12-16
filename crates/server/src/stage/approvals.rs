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

//! Approval cards: the pending clone, deletion, install and catalogue
//! entry requests, drawn
//! on the stage by the host's own code as trusted `confirm` cards, above
//! any scene, and answered there by a real click.
//!
//! What makes an answer count is checked here, not in the page and never by
//! a model:
//! - the event names a card node (`host-` ids, which no model node may
//!   have) that the host created;
//! - for a clone, the card's consent checkbox was ticked (a `change true`
//!   event on that same card) before its `confirm` press;
//! - spoken answers, `custom` messages and events on scene nodes never
//!   reach this module.
//!
//! A [`Decision::Approve`] carries a [`Consent`], which only this module can
//! make; the host's approval path takes it and calls the same approval
//! function as the app window's dialog.

use async_trait::async_trait;
use cs_lang::{Lang, tr, trn};

use super::protocol::Node;
use crate::studio::ApiResult;

/// One request waiting for the user, as the host describes it. Everything
/// in it is shown as text.
#[derive(Debug, Clone, PartialEq)]
pub enum Approval {
    Clone {
        request_id: String,
        name: String,
        language: String,
        model: String,
        duration_secs: f64,
        /// Filed by the in-app assistant (otherwise an outside agent).
        by_assistant: bool,
    },
    Deletion {
        request_id: String,
        voices: Vec<String>,
    },
    Install {
        request_id: String,
        name: String,
        /// "voice" or "speech-to-text".
        speech_to_text: bool,
        source_url: Option<String>,
        bytes: u64,
        licence: String,
        use_it: bool,
        /// Upstream's terms for gated files (shown verbatim, in English).
        gate_terms: Option<String>,
        /// Where those terms are accepted.
        gate_url: Option<String>,
        /// A model split by language: what this install takes (codes).
        languages: Vec<String>,
        /// Gated cloning parts: taken (`Some(true)`) or not, no token.
        cloning: Option<bool>,
        /// A runtime installed just before the model: its name and size.
        runtime: Option<(String, u64)>,
    },
    Removal {
        request_id: String,
        name: String,
        bytes: u64,
        /// The user's voices made with it (kept, silent until reinstalled).
        voices: Vec<String>,
    },
    /// A catalogue entry the assistant proposed (`propose_model_entry`),
    /// resolved by the engine: accepting saves it, then the install is
    /// offered.
    Entry {
        request_id: String,
        name: String,
        /// The shipped adapter's model name.
        adapter: String,
        /// "owner/name" of each repository.
        sources: Vec<String>,
        /// The first repository's model card at the pinned commit.
        page: String,
        code_licence: String,
        /// From the model card(s).
        weights_licence: String,
        /// What the assistant claimed, when the card says otherwise.
        claimed_licence: Option<String>,
        commercial_use: bool,
        bytes: u64,
        languages: Vec<String>,
    },
    /// The page asks to sign in on a site whose session is not kept:
    /// keep it on this computer? (asked once per site; yes, not this
    /// time, never for this site).
    StaySignedIn { request_id: String, host: String },
}

impl Approval {
    pub fn request_id(&self) -> &str {
        match self {
            Self::Clone { request_id, .. }
            | Self::Deletion { request_id, .. }
            | Self::Install { request_id, .. }
            | Self::Removal { request_id, .. }
            | Self::Entry { request_id, .. }
            | Self::StaySignedIn { request_id, .. } => request_id,
        }
    }

    pub fn needs_consent(&self) -> bool {
        matches!(self, Self::Clone { .. })
    }
}

/// Proof that the user ticked the consent box of a trusted card and then
/// pressed its confirm button. Only this module creates one.
#[derive(Debug)]
pub struct Consent(());

impl Consent {
    pub(crate) fn from_card_gesture() -> Self {
        Self(())
    }

    /// One click on a card that listed several voices to make from one
    /// recording (one per model) covers each of them: the proof each
    /// voice's creation takes, made from this one. Only the workflow that
    /// showed that list calls it, for the models it listed.
    pub(crate) fn for_each_listed(&self) -> Self {
        Self(())
    }
}

#[derive(Debug)]
pub enum Decision {
    /// For a deletion or an install, the consent is `None` (no checkbox).
    Approve(Option<Consent>),
    Reject,
}

/// The host side: the same functions the app window's dialogs call.
#[async_trait]
pub trait ApprovalHost: Send + Sync + 'static {
    async fn answer(&self, approval: &Approval, decision: Decision) -> ApiResult<()>;
    /// Opens the model card referenced by a host-generated install request.
    async fn open_model_card(&self, _url: &str) -> ApiResult<()> {
        Err(crate::ApiError::unavailable("No browser is available."))
    }
    /// Plays a clone request's recording.
    async fn listen(&self, approval: &Approval) -> ApiResult<()>;
    /// "Install cloning too (token needed)" on an install without its
    /// gated cloning parts: the request is set aside, the settings open at
    /// the Hugging Face token, and the install is offered again, with
    /// cloning, once a token is saved. Nothing downloads.
    /// "Never for this site" on the stay-signed-in question.
    async fn never(&self, _approval: &Approval) -> ApiResult<()> {
        Ok(())
    }
    /// A message from the waiting list the user pressed "show" on: its
    /// `reply_draft` start arguments, as the watch made them.
    async fn show_pending(
        &self,
        _args: serde_json::Map<String, serde_json::Value>,
    ) -> ApiResult<()> {
        Err(crate::studio::ApiError::unavailable(String::new()))
    }
    async fn want_cloning(&self, _approval: &Approval) -> ApiResult<()> {
        Err(crate::ApiError::unavailable(cs_lang::mt!(
            approvals::NO_SETTINGS
        )))
    }
}

/// The ids of card `n`'s nodes.
pub(super) fn card_id(n: u64) -> String {
    format!("{}card-{n}", super::scene::HOST_ID_PREFIX)
}

pub(super) fn confirm_id(n: u64) -> String {
    format!("{}-confirm", card_id(n))
}

pub(super) fn listen_id(n: u64) -> String {
    format!("{}-listen", card_id(n))
}

fn size(bytes: u64) -> String {
    let mb = bytes as f64 / 1_000_000.0;
    if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1000.0)
    } else {
        format!("{mb:.0} MB")
    }
}

/// The card for `a`, in `lang`. Wording from the app's dialogs.
pub(super) fn card(n: u64, a: &Approval, lang: Lang) -> Node {
    let quoted = |v: &str| tr!(lang, approvals::QUOTED, name = v);
    let (title, body, check, confirm, cancel, danger, listen) = match a {
        Approval::Clone {
            name,
            language,
            model,
            duration_secs,
            by_assistant,
            ..
        } => {
            let who = if *by_assistant {
                tr!(lang, approvals::clone::BY_ASSISTANT)
            } else {
                tr!(lang, approvals::clone::BY_AGENT)
            };
            (
                tr!(lang, approvals::clone::TITLE, who = who, name = name),
                tr!(
                    lang,
                    approvals::clone::FACTS,
                    language = language,
                    model = model,
                    secs = format!("{duration_secs:.1}")
                ),
                Some(tr!(lang, approvals::clone::CONSENT)),
                tr!(lang, approvals::clone::CONFIRM),
                tr!(lang, approvals::clone::CANCEL),
                false,
                true,
            )
        }
        Approval::Deletion { voices, .. } => {
            let k = voices.len();
            (
                trn!(lang, approvals::deletion::TITLE, k),
                format!(
                    "{} {}",
                    tr!(lang, approvals::deletion::FACTS),
                    voices
                        .iter()
                        .map(|v| quoted(v))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                None,
                trn!(lang, approvals::deletion::CONFIRM, k),
                tr!(lang, approvals::deletion::CANCEL),
                true,
                false,
            )
        }
        Approval::Install {
            name,
            speech_to_text,
            bytes,
            licence,
            use_it,
            gate_terms,
            gate_url,
            languages,
            cloning,
            runtime,
            ..
        } => {
            use cs_lang::texts::approvals::install as t;
            let kind = cs_lang::text(
                lang,
                if *speech_to_text {
                    t::KIND_SPEECH_TO_TEXT
                } else {
                    t::KIND_VOICE
                },
                &[],
            );
            let installed = *bytes == 0;
            let mut body = if installed {
                cs_lang::text(
                    lang,
                    if *speech_to_text {
                        t::INSTALLED_SPEECH_TO_TEXT
                    } else {
                        t::INSTALLED_VOICE
                    },
                    &[],
                )
            } else {
                tr!(
                    lang,
                    approvals::install::FACTS,
                    kind = kind,
                    licence = licence
                )
            };
            if !languages.is_empty() {
                let list = languages
                    .iter()
                    .map(|c| {
                        crate::workflows::language_name_mid(lang, c).unwrap_or_else(|| c.clone())
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                body.push(' ');
                body.push_str(&tr!(lang, approvals::install::LANGUAGES, list = list));
            }
            match cloning {
                Some(true) => {
                    body.push(' ');
                    body.push_str(&tr!(lang, approvals::install::WITH_CLONING));
                }
                Some(false) => {
                    body.push(' ');
                    body.push_str(&tr!(lang, approvals::install::PRESETS_ONLY));
                }
                None => {}
            }
            if let Some((rt, rt_bytes)) = runtime.as_ref().filter(|_| !installed) {
                body.push(' ');
                body.push_str(&tr!(
                    lang,
                    approvals::install::RUNTIME,
                    runtime = rt,
                    size = size(*rt_bytes)
                ));
            }
            if let Some(url) = gate_url {
                body.push(' ');
                body.push_str(&tr!(lang, approvals::install::GATE_PAGE, url = url));
            }
            if let Some(terms) = gate_terms {
                body.push_str("\n\n");
                body.push_str(&tr!(lang, approvals::install::GATE, terms = terms));
            }
            if *use_it && !installed {
                body.push(' ');
                body.push_str(&tr!(lang, approvals::install::AFTER));
            }
            (
                if installed {
                    tr!(lang, approvals::install::TITLE_USE, name = name)
                } else {
                    tr!(lang, approvals::install::TITLE, name = name)
                },
                body.trim().to_string(),
                None,
                if installed {
                    tr!(lang, approvals::install::CONFIRM_USE)
                } else if *cloning == Some(false) && gate_url.is_some() {
                    tr!(
                        lang,
                        approvals::install::CONFIRM_PRESETS_ONLY,
                        size = size(*bytes)
                    )
                } else {
                    tr!(
                        lang,
                        approvals::install::CONFIRM,
                        licence = licence,
                        size = size(*bytes)
                    )
                },
                tr!(lang, approvals::install::CANCEL),
                false,
                false,
            )
        }
        Approval::Entry {
            name,
            adapter,
            sources,
            code_licence,
            weights_licence,
            claimed_licence,
            commercial_use,
            bytes,
            languages,
            ..
        } => {
            let list = languages
                .iter()
                .map(|c| crate::workflows::language_name_mid(lang, c).unwrap_or_else(|| c.clone()))
                .collect::<Vec<_>>()
                .join(", ");
            let mut body = tr!(lang, approvals::entry::UNVERIFIED);
            body.push(' ');
            body.push_str(&tr!(
                lang,
                approvals::entry::FACTS,
                adapter = adapter,
                sources = sources.join(", "),
                licence = weights_licence,
                code = code_licence,
                size = size(*bytes),
                languages = list
            ));
            if let Some(claimed) = claimed_licence {
                body.push(' ');
                body.push_str(&tr!(lang, approvals::entry::CLAIMED, claimed = claimed));
            }
            if !commercial_use {
                body.push(' ');
                body.push_str(&tr!(lang, approvals::entry::NON_COMMERCIAL));
            }
            body.push(' ');
            body.push_str(&tr!(lang, approvals::entry::AFTER));
            (
                tr!(lang, approvals::entry::TITLE, name = name),
                body,
                None,
                tr!(lang, approvals::entry::CONFIRM),
                tr!(lang, approvals::entry::CANCEL),
                false,
                false,
            )
        }
        Approval::StaySignedIn { host, .. } => (
            tr!(lang, approvals::stay::TITLE, host = host),
            format!(
                "{} {} {}",
                tr!(lang, approvals::stay::LATER),
                tr!(lang, approvals::stay::RELOAD),
                tr!(lang, approvals::stay::KEPT)
            ),
            None,
            tr!(lang, approvals::stay::CONFIRM),
            tr!(lang, approvals::stay::CANCEL),
            false,
            false,
        ),
        Approval::Removal {
            name,
            bytes,
            voices,
            ..
        } => {
            let mut body = tr!(lang, approvals::removal::FACTS, size = size(*bytes));
            if !voices.is_empty() {
                let list = voices
                    .iter()
                    .map(|v| quoted(v))
                    .collect::<Vec<_>>()
                    .join(", ");
                body.push(' ');
                body.push_str(&tr!(lang, approvals::removal::VOICES_STAY, list = list));
            }
            (
                tr!(lang, approvals::removal::TITLE, name = name),
                body,
                None,
                tr!(lang, approvals::removal::CONFIRM),
                tr!(lang, approvals::removal::CANCEL),
                true,
                false,
            )
        }
    };
    // Question, facts, listen, then the consent and the buttons.
    let mut confirm_node = Node::trusted(confirm_id(n), "confirm")
        .prop("title", tr!(lang, approvals::YOUR_ANSWER))
        .prop("confirmLabel", confirm)
        .prop("cancelLabel", cancel)
        .prop("danger", danger);
    if let Some(label) = check {
        confirm_node = confirm_node.prop("check", serde_json::json!({ "label": label }));
    }
    let mut card = Node::trusted(card_id(n), "card")
        .prop("title", title)
        .prop("tone", if danger { "danger" } else { "warning" });
    if !body.is_empty() {
        card =
            card.child(Node::trusted(format!("{}-facts", card_id(n)), "text").prop("text", body));
    }
    let has_page = match a {
        Approval::Install {
            source_url: Some(_),
            bytes,
            ..
        } => *bytes > 0,
        Approval::Entry { .. } => true,
        _ => false,
    };
    if has_page {
        card = card.child(
            Node::trusted(format!("{}-source", card_id(n)), "button")
                .prop("label", tr!(lang, approvals::READ_CARD))
                .prop("tone", "secondary"),
        );
    }
    // Without a token: the ready-made voices only (the confirm), or cloning
    // too, which first needs the token in the settings.
    if let Approval::Install {
        cloning: Some(false),
        gate_url: Some(_),
        bytes,
        ..
    } = a
        && *bytes > 0
    {
        card = card.child(
            Node::trusted(format!("{}-cloning", card_id(n)), "button")
                .prop("label", tr!(lang, approvals::install::ALSO_CLONING))
                .prop("tone", "secondary")
                .prop("icon", "settings"),
        );
    }
    if let Approval::StaySignedIn { .. } = a {
        card = card.child(
            Node::trusted(format!("{}-never", card_id(n)), "button")
                .prop("label", tr!(lang, approvals::stay::NEVER))
                .prop("tone", "secondary"),
        );
    }
    if listen {
        card = card.child(
            Node::trusted(listen_id(n), "button")
                .prop("label", tr!(lang, approvals::LISTEN))
                .prop("tone", "secondary")
                .prop("icon", "play"),
        );
    }
    card.child(confirm_node)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(n: &Node) -> String {
        serde_json::to_string(n).unwrap_or_default()
    }

    #[test]
    fn a_missing_runtime_is_named_as_a_prerequisite() {
        let mut a = Approval::Install {
            request_id: "inst-1".into(),
            name: "Qwen3-TTS".into(),
            speech_to_text: false,
            source_url: None,
            bytes: 1_400_000_000,
            licence: "Apache-2.0".into(),
            use_it: false,
            gate_terms: None,
            gate_url: None,
            languages: vec![],
            cloning: None,
            runtime: Some(("audio.cpp".into(), 42_000_000)),
        };
        let t = text(&card(1, &a, Lang::French));
        assert!(t.contains("Il nécessite le moteur audio.cpp"), "{t}");
        // Already installed: only its use is asked, nothing downloads.
        if let Approval::Install { bytes, .. } = &mut a {
            *bytes = 0;
        }
        let t = text(&card(1, &a, Lang::French));
        assert!(!t.contains("audio.cpp"), "{t}");
    }

    #[test]
    fn a_gated_install_shows_the_terms_the_page_and_what_is_installed() {
        let a = Approval::Install {
            request_id: "inst-1".into(),
            name: "Pocket TTS".into(),
            speech_to_text: false,
            source_url: Some("https://huggingface.co/kyutai/pocket-tts".into()),
            bytes: 1_085_000_000,
            licence: "CC-BY-4.0".into(),
            use_it: false,
            gate_terms: Some("Prohibited use: voice impersonation or cloning without explicit and lawful consent.".into()),
            gate_url: Some("https://huggingface.co/kyutai/pocket-tts".into()),
            languages: vec!["fr".into()],
            cloning: Some(false),
            runtime: None,
        };
        let t = text(&card(1, &a, Lang::French));
        assert!(t.contains("Installer Pocket TTS ?"), "{t}");
        assert!(t.contains("Langues : français"), "{t}");
        assert!(t.contains("Sans jeton Hugging Face"), "{t}");
        assert!(
            t.contains("https://huggingface.co/kyutai/pocket-tts"),
            "{t}"
        );
        assert!(t.contains("without explicit and lawful consent"), "{t}");
        assert!(t.contains("CC-BY-4.0"), "{t}");
        // The model's page opens from the card.
        assert!(t.contains("card-1-source"), "{t}");
        // Two ways: the ready-made voices only (the confirm), or cloning
        // too (the token first).
        assert!(
            t.contains("Installer les voix toutes prêtes seulement (1.1 GB)"),
            "{t}"
        );
        assert!(t.contains("card-1-cloning"), "{t}");
        assert!(
            t.contains("Installer aussi le clonage (jeton requis)"),
            "{t}"
        );
        let mut with = a.clone();
        if let Approval::Install { cloning, .. } = &mut with {
            *cloning = Some(true);
        }
        assert!(text(&card(1, &with, Lang::English)).contains("Your Hugging Face token is used"));
        let w = text(&card(1, &with, Lang::English));
        assert!(!w.contains("card-1-cloning"), "{w}");
        assert!(w.contains("Accept CC-BY-4.0 and download"), "{w}");
    }

    #[test]
    fn an_entry_card_says_who_made_it_and_what_the_engine_read() {
        let a = Approval::Entry {
            request_id: "entry-1".into(),
            name: "Pocket TTS French (community)".into(),
            adapter: "Pocket TTS".into(),
            sources: vec!["someone/pocket-tts-fr".into()],
            page: "https://huggingface.co/someone/pocket-tts-fr/blob/0123/README.md".into(),
            code_licence: "MIT".into(),
            weights_licence: "cc-by-nc-4.0".into(),
            claimed_licence: Some("mit".into()),
            commercial_use: false,
            bytes: 219_000_000,
            languages: vec!["fr".into()],
        };
        let t = text(&card(3, &a, Lang::French));
        assert!(
            t.contains("Créée par l’assistant, non vérifiée par Clone Studio"),
            "{t}"
        );
        assert!(
            t.contains("someone/pocket-tts-fr") && t.contains("cc-by-nc-4.0"),
            "{t}"
        );
        assert!(t.contains("219 MB") && t.contains("français"), "{t}");
        assert!(t.contains("card-3-source"), "{t}");
        let e = text(&card(3, &a, Lang::English));
        assert!(
            e.contains("Created by the assistant, not verified by Clone Studio"),
            "{e}"
        );
        assert!(e.contains("mit") && e.contains("commercial"), "{e}");
    }

    /// The question at sign-in: three answers, the reload said, what is
    /// kept said; no consent box.
    #[test]
    fn the_stay_signed_in_card_offers_three_answers() {
        let a = Approval::StaySignedIn {
            request_id: "stay-web.whatsapp.com".into(),
            host: "web.whatsapp.com".into(),
        };
        let c = text(&card(4, &a, Lang::French));
        assert!(c.contains("Rester connecté à web.whatsapp.com"), "{c}");
        assert!(
            c.contains("Oui, rester connecté") && c.contains("Non, pas cette fois"),
            "{c}"
        );
        assert!(
            c.contains("host-card-4-never") && c.contains("Jamais pour ce site"),
            "{c}"
        );
        assert!(c.contains("recharger") && c.contains("cookies"), "{c}");
        assert!(!a.needs_consent());
        crate::stage::scene::check_host_tree(&card(4, &a, Lang::French), &Default::default())
            .unwrap();
    }
}

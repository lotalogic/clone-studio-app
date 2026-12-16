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

//! What a request asks for, read in code (`lex::route`), so a model cannot
//! turn one request into another workflow: "envoie ce fichier audio à Alice
//! avec ma voix clonée" is a send, never a clone. Each workflow declares
//! the intents it serves ([`super::WorkflowDef::intents`]); one started by
//! a model for a request whose intent it does not serve is refused with
//! the workflow that does.

use cs_lang::Lang;
use cs_lang::lex::route as w;

use super::voice;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Clone,
    Send,
    Play,
    Edit,
    Transcribe,
    Install,
    /// Delete the user's own message sent into a web discussion.
    DeleteSent,
}

impl Intent {
    /// Its name as declared to a reader of the catalogue (the interpreter).
    pub fn key(self) -> &'static str {
        match self {
            Intent::Clone => "clone",
            Intent::Send => "send",
            Intent::Play => "play",
            Intent::Edit => "edit",
            Intent::Transcribe => "transcribe",
            Intent::Install => "install",
            Intent::DeleteSent => "delete_sent",
        }
    }

    /// The words the model's refusal uses ("send a voice message").
    pub fn asked(self) -> String {
        use cs_lang::mt;
        match self {
            Intent::Clone => mt!(workflows::intent::CLONE),
            Intent::Send => mt!(workflows::intent::SEND),
            Intent::Play => mt!(workflows::intent::PLAY),
            Intent::Edit => mt!(workflows::intent::EDIT),
            Intent::Transcribe => mt!(workflows::intent::TRANSCRIBE),
            Intent::Install => mt!(workflows::intent::INSTALL),
            Intent::DeleteSent => mt!(workflows::intent::DELETE_SENT),
        }
    }
}

/// The request's intent, or `None` when its words name none. The clone
/// verb wins when it is said as a verb ("clone la voix de ce fichier et
/// envoie-la"); a send wins over a clone word that only describes a voice
/// ("ma voix clonée", "my cloned voice").
pub fn classify(lang: Lang, text: &str) -> Option<Intent> {
    let lex = cs_lang::lexicon(lang);
    let n = voice::normalise(text);
    let has = |c| lex.has(c, &n);
    if lex.has(w::CLONE, &voice::normalise(&without_names(text))) {
        return Some(Intent::Clone);
    }
    // Deleting a message sent ("delete the last voice message") before the
    // verbs below: its words may hold one of theirs ("text", "audio").
    if super::delete_message::read_request(lang, text).is_some() {
        return Some(Intent::DeleteSent);
    }
    [
        (w::SEND, Intent::Send),
        (w::TRANSCRIBE, Intent::Transcribe),
        (w::INSTALL, Intent::Install),
        (w::EDIT, Intent::Edit),
        (w::PLAY, Intent::Play),
    ]
    .into_iter()
    .find(|(c, _)| has(*c))
    .map(|(_, i)| i)
}

/// A request to clone said as one: [`classify`] reads it so (the clone
/// verb, not a word of a name such as a product's, "a test of Clone
/// Studio"). A dictation field takes everything else as the message.
pub fn is_clone_order(lang: Lang, text: &str) -> bool {
    classify(lang, text) == Some(Intent::Clone)
}

/// `text` without the words written as a name: a word with a capital
/// letter that does not open a sentence (speech to text capitalises names,
/// "Clone Studio", and the start of a sentence). The request's verbs are
/// never written so; scripts without case keep every word.
pub fn without_names(text: &str) -> String {
    let mut out = Vec::new();
    let mut opens = true;
    for word in text.split_whitespace() {
        let first = word.chars().find(|c| c.is_alphabetic());
        let named = !opens && first.is_some_and(char::is_uppercase);
        if !named {
            out.push(word);
        }
        opens = word.ends_with(['.', '!', '?', ':', ';', '\u{3002}', '\u{ff01}', '\u{ff1f}'])
            || (opens && first.is_none());
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_read_as_what_they_ask() {
        let fr = Lang::French;
        let en = Lang::English;
        let cases = [
            (
                fr,
                "envoie ce fichier audio à Alice comme message vocal",
                Some(Intent::Send),
            ),
            (
                fr,
                "envoie un message vocal à Alice avec ma voix clonée",
                Some(Intent::Send),
            ),
            (fr, "clone la voix de ce fichier", Some(Intent::Clone)),
            (
                fr,
                "clone la voix de ce fichier et envoie-la à Bob",
                Some(Intent::Clone),
            ),
            (fr, "je veux cloner une voix", Some(Intent::Clone)),
            (fr, "transcris ce fichier", Some(Intent::Transcribe)),
            (fr, "installe Kokoro", Some(Intent::Install)),
            (fr, "joue le dernier audio", Some(Intent::Play)),
            (fr, "supprime le dernier vocal", Some(Intent::DeleteSent)),
            (en, "delete the last text I sent", Some(Intent::DeleteSent)),
            (fr, "quelle heure est-il", None),
            (
                en,
                "send this audio file to Alice as a voice message",
                Some(Intent::Send),
            ),
            (en, "send it with my cloned voice", Some(Intent::Send)),
            (en, "clone the voice in this file", Some(Intent::Clone)),
            (en, "transcribe this file", Some(Intent::Transcribe)),
            (
                Lang::from_code("de"),
                "schick die Datei an Alice",
                Some(Intent::Send),
            ),
            (
                Lang::from_code("zh"),
                "把这个文件发送给Alice",
                Some(Intent::Send),
            ),
            (Lang::from_code("zh"), "克隆这个声音", Some(Intent::Clone)),
        ];
        // A clone word in a name is no order; the verb is.
        let more = [
            (fr, "Ceci est un test de Clone Studio", None),
            (fr, "ceci est un test de Clone Studio.", None),
            (en, "This is a test of Clone Studio", None),
            (fr, "clone la voix d'Alice", Some(Intent::Clone)),
            (fr, "Clone la voix d'Alice", Some(Intent::Clone)),
            (fr, "Nova. Clone la voix d'Alice", Some(Intent::Clone)),
            (en, "Clone Alice's voice", Some(Intent::Clone)),
        ];
        for (lang, said, want) in cases.into_iter().chain(more) {
            assert_eq!(classify(lang, said), want, "{lang:?} {said:?}");
        }
    }
}

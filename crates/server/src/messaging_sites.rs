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

//! The messaging sites a message can go to, as data: one descriptor per
//! site (`crates/server/messaging-sites/<id>.toml`, compiled in), replaced
//! or extended by the user's own under `<data root>/messaging-sites/`
//! ([`load_user`]). A descriptor says how the site is named and said, where
//! it opens, and the send forms it takes per content kind; code keeps only
//! the generic gestures that realise a form ([`SendForm`]). No site name is
//! ever a branch in code.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::RwLock;

/// How content goes into a conversation: a generic gesture each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendForm {
    /// Recorded through the page's own recorder, the app's virtual
    /// microphone playing the audio: a voice note.
    VoiceMessage,
    /// Attached as a file: dropped on the composer, pasted, or set on the
    /// page's file input, then the preview's send pressed.
    Document,
}

impl SendForm {
    /// Its name in the descriptors and the workflows' values.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::VoiceMessage => "voice_message",
            Self::Document => "document",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "voice_message" => Some(Self::VoiceMessage),
            "document" => Some(Self::Document),
            _ => None,
        }
    }
}

/// What is sent, as far as the forms go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Content {
    Audio,
    Other,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Send {
    audio: Vec<SendForm>,
    other: Vec<SendForm>,
}

/// How the user's own message is deleted for everyone on the site: the
/// labels of the controls of each gesture, as the site names them, in
/// every interface language the site was seen in. Code keeps the generic
/// gestures (hover the message, press the control so named, choose the
/// item so named, confirm); a site without it does not delete.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeleteGestures {
    /// The control that opens a message's menu, revealed by hovering it.
    pub menu: Vec<String>,
    /// The menu's item that deletes.
    pub item: Vec<String>,
    /// The confirmation's button that deletes for everyone (never the one
    /// that deletes for the user alone).
    pub everyone: Vec<String>,
    /// The confirmation's button that closes it without deleting.
    pub cancel: Vec<String>,
}

impl DeleteGestures {
    fn normalised(self) -> Self {
        let n = |v: Vec<String>| -> Vec<String> {
            v.iter()
                .map(|s| label_key(s))
                .filter(|s| !s.is_empty())
                .collect()
        };
        Self {
            menu: n(self.menu),
            item: n(self.item),
            everyone: n(self.everyone),
            cancel: n(self.cancel),
        }
    }
}

/// How the user's own messages are told from the others' on a site whose
/// page draws every message on the same side (no `left`/`right`): hovering
/// one of the user's own messages reveals a control only they get (to
/// edit it), named as in `revealed`. Code keeps the generic gesture (hover,
/// read what appeared, no press) and learns the user's author name from a
/// message so recognised (`crate::own_messages`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnMarker {
    /// The control hovering the user's own message reveals, and no other.
    pub revealed: Vec<String>,
    /// The message kinds (`text`, `audio`) the site reveals it on: its
    /// absence after a hover tells another's message only on these. All
    /// kinds when not given.
    #[serde(default)]
    pub kinds: Vec<String>,
}

impl OwnMarker {
    /// Whether a hover's answer tells a message of `kind` (`text`, `audio`).
    pub fn shown_on(&self, kind: &str) -> bool {
        self.kinds.is_empty() || self.kinds.iter().any(|k| k == kind)
    }
}

/// Whose a message is, read from the icons it carries (an icon's
/// `data-icon` or its SVG `<title>`, as the page script reports them in
/// `marks`): names, never words of a language, so one list serves every
/// interface language. Read before the geometry of the page, which
/// misses a wide bubble in a narrow pane.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SideMarks {
    /// Icons only the user's own messages carry (a delivery status).
    #[serde(default)]
    pub mine: Vec<String>,
    /// Icons the first message of a run of the user's carries (its
    /// bubble's tail); the run's next messages, which carry none, are the
    /// user's too.
    #[serde(default)]
    pub run_mine: Vec<String>,
    /// The same for a run of the other person's messages.
    #[serde(default)]
    pub run_other: Vec<String>,
}

/// A control's label as the descriptors' lists are compared with it:
/// folded (case, accents) and its spaces collapsed.
pub fn label_key(s: &str) -> String {
    cs_lang::fold(s)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    id: String,
    name: String,
    hosts: Vec<String>,
    open: String,
    #[serde(default)]
    keep_session: bool,
    said: Vec<String>,
    #[serde(default)]
    said_in: BTreeMap<String, Vec<String>>,
    send: Send,
    #[serde(default)]
    delete: Option<DeleteGestures>,
    #[serde(default)]
    own: Option<OwnMarker>,
    #[serde(default)]
    sides: Option<SideMarks>,
    #[serde(default)]
    ignore_rows: Vec<String>,
}

/// One messaging site.
#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    pub id: String,
    /// As the site calls itself.
    pub name: String,
    /// The page's host when it is this site; the first is its own.
    pub hosts: Vec<String>,
    /// Where it opens.
    pub open: String,
    keep_session: bool,
    /// How it is said (normalised), any language, then per language.
    said: Vec<String>,
    said_in: BTreeMap<String, Vec<String>>,
    audio: Vec<SendForm>,
    other: Vec<SendForm>,
    delete: Option<DeleteGestures>,
    own: Option<OwnMarker>,
    /// Whose a message is, from the icons it carries.
    sides: Option<SideMarks>,
    /// Official/system chat-list row titles (normalised by [`label_key`])
    /// excluded from offered discussion lists.
    ignore_rows: Vec<String>,
}

impl Site {
    /// Whether a chat-list row title is an official/system entry that must not
    /// be offered as a user discussion.
    pub fn ignores_row(&self, title: &str) -> bool {
        let key = label_key(title);
        !key.is_empty() && self.ignore_rows.iter().any(|r| r == &key)
    }
    /// How the user's own messages are recognised when the page draws no
    /// sides (labels normalised by [`label_key`]); `None`: by sides only.
    pub fn own(&self) -> Option<&OwnMarker> {
        self.own.as_ref()
    }

    /// The icons that tell whose a message is; `None`: by the page's
    /// geometry (and [`Self::own`]) only.
    pub fn sides(&self) -> Option<&SideMarks> {
        self.sides.as_ref()
    }

    /// How a message of the user's is deleted here (labels normalised by
    /// [`label_key`]); `None`: the site does not delete.
    pub fn delete(&self) -> Option<&DeleteGestures> {
        self.delete.as_ref()
    }

    /// The host the app opens and records (its first).
    pub fn host(&self) -> &str {
        &self.hosts[0]
    }

    /// The forms a send of `content` may take here, the first offered
    /// first.
    pub fn forms(&self, content: Content) -> &[SendForm] {
        match content {
            Content::Audio => &self.audio,
            Content::Other => &self.other,
        }
    }

    fn says(&self, lang: cs_lang::Lang, n: &str) -> bool {
        let own = self.said_in.get(lang.code()).into_iter().flatten();
        let padded = format!(" {n} ");
        self.said
            .iter()
            .chain(own)
            .chain(std::iter::once(&norm(&self.name)))
            .any(|s| !s.is_empty() && padded.contains(&format!(" {s} ")))
    }
}

fn norm(s: &str) -> String {
    crate::workflows::voice::normalise(s)
}

/// The user's descriptors, under the data root: they replace or extend the
/// shipped ones ([`load_user`]).
pub const USER_FOLDER: &str = "messaging-sites";

/// Shipped descriptors use the same host gestures. Live verification limits
/// belong to the messaging decision record, not site-specific branches.
const SHIPPED: &[(&str, &str)] = &[
    (
        "whatsapp.toml",
        include_str!("../messaging-sites/whatsapp.toml"),
    ),
    (
        "discord.toml",
        include_str!("../messaging-sites/discord.toml"),
    ),
];

/// A descriptor read and checked: an id of lower-case letters, digits and
/// dashes, a name, at least one host (lower case, dotted, no scheme), an
/// https address on one of its hosts, at least one spoken form, and a
/// form for each content kind.
pub fn parse(text: &str) -> Result<Site, String> {
    let r: Raw = toml::from_str(text).map_err(|e| e.to_string())?;
    let id_ok = !r.id.is_empty()
        && r.id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !id_ok {
        return Err(format!("bad id {:?}", r.id));
    }
    if r.name.trim().is_empty() {
        return Err("no name".into());
    }
    let host_ok = |h: &String| {
        h.contains('.')
            && h.split('.').all(|l| {
                !l.is_empty()
                    && l.chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            })
    };
    if r.hosts.is_empty() || !r.hosts.iter().all(host_ok) {
        return Err("hosts must be lower-case host names".into());
    }
    let open_host = r
        .open
        .strip_prefix("https://")
        .map(|rest| rest.split(['/', '?', '#']).next().unwrap_or(""));
    if !open_host.is_some_and(|h| r.hosts.iter().any(|x| x == h)) {
        return Err("open must be an https address on one of its hosts".into());
    }
    let said: Vec<String> = r
        .said
        .iter()
        .map(|s| norm(s))
        .filter(|s| !s.is_empty())
        .collect();
    if said.is_empty() {
        return Err("no spoken form".into());
    }
    if r.send.audio.is_empty() || r.send.other.is_empty() {
        return Err("every content kind needs a send form".into());
    }
    let delete = r.delete.map(DeleteGestures::normalised);
    if delete.as_ref().is_some_and(|d| {
        d.menu.is_empty() || d.item.is_empty() || d.everyone.is_empty() || d.cancel.is_empty()
    }) {
        return Err("every delete gesture needs a label".into());
    }
    let own = r.own.map(|o| OwnMarker {
        revealed: o
            .revealed
            .iter()
            .map(|s| label_key(s))
            .filter(|s| !s.is_empty())
            .collect(),
        kinds: o.kinds,
    });
    if let Some(o) = &own {
        if o.revealed.is_empty() {
            return Err("the own marker needs a label".into());
        }
        if !o.kinds.iter().all(|k| k == "text" || k == "audio") {
            return Err("own kinds are text or audio".into());
        }
    }
    Ok(Site {
        id: r.id,
        name: r.name.trim().to_string(),
        hosts: r.hosts,
        open: r.open,
        keep_session: r.keep_session,
        said,
        said_in: r
            .said_in
            .into_iter()
            .map(|(k, v)| (k, v.iter().map(|s| norm(s)).collect()))
            .collect(),
        audio: r.send.audio,
        other: r.send.other,
        delete,
        own,
        sides: r.sides,
        ignore_rows: r
            .ignore_rows
            .iter()
            .map(|s| label_key(s))
            .filter(|s| !s.is_empty())
            .collect(),
    })
}

fn shipped() -> Vec<Site> {
    SHIPPED
        .iter()
        .filter_map(|(name, text)| match parse(text) {
            Ok(s) => Some(s),
            Err(e) => {
                log::warn!("messaging sites: the shipped {name} is invalid: {e}");
                None
            }
        })
        .collect()
}

static USER: RwLock<Vec<Site>> = RwLock::new(Vec::new());

/// Reads the user's descriptors in `dir` (`*.toml`): each valid one
/// replaces the shipped site of its id or adds one; an invalid one is
/// ignored with one log line. Called at launch; a missing folder is none.
pub fn load_user(dir: &std::path::Path) {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut paths: Vec<_> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "toml"))
            .collect();
        paths.sort();
        for p in paths {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            match std::fs::read_to_string(&p)
                .map_err(|e| e.to_string())
                .and_then(|t| parse(&t))
            {
                Ok(s) => {
                    log::info!("messaging sites: {name} in use ({})", s.id);
                    out.push(s);
                }
                Err(e) => log::warn!("messaging sites: {name} ignored: {e}"),
            }
        }
    }
    set_user(out);
}

/// The user's descriptors, as [`load_user`] read them (tests set them
/// directly).
pub fn set_user(sites: Vec<Site>) {
    *USER.write().unwrap_or_else(|e| e.into_inner()) = sites;
}

/// Every site: the shipped ones in their order (a user's of the same id in
/// its place), then the user's new ones.
pub fn all() -> Vec<Site> {
    let user = USER.read().unwrap_or_else(|e| e.into_inner()).clone();
    let mut out: Vec<Site> = shipped()
        .into_iter()
        .map(|s| user.iter().find(|u| u.id == s.id).cloned().unwrap_or(s))
        .collect();
    for u in user {
        if !out.iter().any(|s| s.id == u.id) {
            out.push(u);
        }
    }
    out
}

/// Only shipped canonical hosts can opt into persistent storage by default.
/// User descriptors can change navigation but cannot extend this permission.
pub fn keeps_session_by_default(host: &str) -> bool {
    static HOSTS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    HOSTS
        .get_or_init(|| {
            shipped()
                .into_iter()
                .filter(|s| s.keep_session)
                .map(|s| s.host().to_owned())
                .collect()
        })
        .iter()
        .any(|h| h == host)
}

/// The site whose page is at `host`.
pub fn by_host(host: &str) -> Option<Site> {
    let h = host.trim().to_ascii_lowercase();
    all().into_iter().find(|s| s.hosts.contains(&h))
}

/// Whether `title` is an ignored system row on `host`'s messaging site.
pub fn ignores_row_for_host(host: &str, title: &str) -> bool {
    by_host(host).is_some_and(|s| s.ignores_row(title))
}

/// Honor the descriptor's entry point; arbitrary public hosts keep their
/// root URL and still pass through the page host's network checks.
pub fn open_url(host: &str) -> String {
    by_host(host).map_or_else(|| format!("https://{host}/"), |site| site.open)
}

/// The site named in `said` ("par WhatsApp", "on Telegram"), as a whole
/// word or words; or a host given as such.
pub fn by_said(lang: cs_lang::Lang, said: &str) -> Option<Site> {
    if let Some(s) = by_host(said) {
        return Some(s);
    }
    let n = norm(said);
    all().into_iter().find(|s| s.says(lang, &n))
}

/// The host of a site named in `said`, or given as a host.
pub fn host_of(lang: cs_lang::Lang, said: &str) -> Option<String> {
    by_said(lang, said).map(|s| s.host().to_string())
}

/// A messaging or social service named in `said` (the language files'
/// service names, `clone_voice` `sites`) that no descriptor describes: a
/// service sending was never tried on, so it is refused rather than
/// replaced by another. Its word as said, capitalised; `None` when
/// nothing such is named or a descriptor (shipped or the user's) fits.
pub fn unsupported_named(lang: cs_lang::Lang, said: &str) -> Option<String> {
    if by_said(lang, said).is_some() {
        return None;
    }
    let lex = cs_lang::lexicon(lang);
    let (from, to) = lex.find(cs_lang::lex::clone_voice::source::SITES, said)?;
    let folded = cs_lang::fold(said);
    let words: Vec<&str> = folded.split_whitespace().collect();
    let word = words.get(from..to)?.join(" ");
    let mut c = word.chars();
    let first = c.next()?;
    Some(first.to_uppercase().chain(c).collect())
}

/// The site's name as shown ("WhatsApp"), else the host itself.
pub fn label(host: &str) -> String {
    by_host(host).map_or_else(|| host.to_string(), |s| s.name)
}

/// The host of the only site there is (none said, none shown: it is not
/// asked), or `None` when there are several or none.
pub fn only_host() -> Option<String> {
    let all = all();
    (all.len() == 1).then(|| all[0].host().to_string())
}

/// The site a send goes to when none was said nor is shown: the first.
pub fn first_host() -> Option<String> {
    all().first().map(|s| s.host().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_lang::Lang;

    #[test]
    fn the_shipped_descriptors_are_valid() {
        assert_eq!(shipped().len(), SHIPPED.len());
        for s in shipped() {
            assert!(!s.forms(Content::Audio).is_empty(), "{}", s.id);
            assert!(by_host(s.host()).is_some_and(|x| x.id == s.id));
        }
    }

    #[test]
    fn sites_are_found_by_what_is_said() {
        let fr = Lang::French;
        assert_eq!(
            host_of(fr, "par WhatsApp").as_deref(),
            Some("web.whatsapp.com")
        );
        assert_eq!(
            host_of(fr, "sur what's app").as_deref(),
            Some("web.whatsapp.com")
        );
        // Not shipped (never tried): not a site, refused by name.
        assert_eq!(host_of(Lang::English, "on Telegram"), None);
        assert_eq!(host_of(fr, "web.telegram.org"), None);
        assert_eq!(
            unsupported_named(Lang::English, "send it to Bob on Telegram").as_deref(),
            Some("Telegram")
        );
        assert_eq!(unsupported_named(fr, "envoie-le à Bob sur WhatsApp"), None);
        assert_eq!(unsupported_named(fr, "envoie-le à Bob"), None);
        assert_eq!(host_of(fr, "par courrier"), None);
        assert_eq!(label("www.messenger.com"), "www.messenger.com");
        assert_eq!(label("example.org"), "example.org");
    }

    #[test]
    fn delete_gestures_are_data_of_the_descriptor() {
        let wa = by_host("web.whatsapp.com").unwrap();
        let d = wa.delete().expect("whatsapp deletes");
        assert!(d.everyone.iter().all(|l| l == &label_key(l)));
        assert!(!d.menu.is_empty() && !d.item.is_empty() && !d.cancel.is_empty());
        // WhatsApp draws sides: no own-message marker. Discord does not.
        assert!(wa.own().is_none());
        assert!(wa.ignores_row("WhatsApp"));
        assert!(wa.ignores_row("WhatsApp Business"));
        assert!(wa.ignores_row("  whatsapp   business "));
        assert!(!wa.ignores_row("Alice"));
        assert!(ignores_row_for_host(
            "web.whatsapp.com",
            "WhatsApp Business"
        ));
        assert!(!ignores_row_for_host("web.whatsapp.com", "Alice"));
        let dc = by_host("discord.com").unwrap();
        assert!(dc.delete().is_some());
        let own = dc.own().expect("discord tells the user's own by hovering");
        assert!(own.revealed.contains(&label_key("Edit")));
        assert!(own.shown_on("text") && !own.shown_on("audio"));
        let base = "id = \"example\"
name = \"Example\"
hosts = [\"chat.example.org\"]
open = \"https://chat.example.org/\"
said = [\"example\"]
[send]
audio = [\"document\"]
other = [\"document\"]
";
        let full = format!(
            "{base}[delete]
menu = [\"Menu\"]
item = [\"Remove\"]
everyone = [\"Remove  for EVERYONE\"]
cancel = [\"Cancel\"]
"
        );
        let s = parse(&full).unwrap();
        assert_eq!(s.delete().unwrap().everyone, ["remove for everyone"]);
        assert!(parse(&full.replace("item = [\"Remove\"]", "item = []")).is_err());
        assert!(parse(&full.replace("cancel", "close")).is_err());
        let own = format!(
            "{base}[own]
revealed = [\"  EDIT \"]
"
        );
        let o = parse(&own).unwrap();
        let m = o.own().unwrap();
        assert_eq!(m.revealed, ["edit"]);
        assert!(
            m.shown_on("text") && m.shown_on("audio"),
            "all kinds by default"
        );
        assert!(parse(&own.replace("[\"  EDIT \"]", "[]")).is_err());
        assert!(
            parse(&format!(
                "{own}kinds = [\"video\"]
"
            ))
            .is_err()
        );
    }

    #[test]
    fn a_descriptor_is_checked() {
        let ok = r#"id = "example"
name = "Example Chat"
hosts = ["chat.example.org"]
open = "https://chat.example.org/"
said = ["example chat"]
[send]
audio = ["document"]
other = ["document"]
"#;
        let s = parse(ok).unwrap();
        assert_eq!(s.forms(Content::Audio), [SendForm::Document]);
        for (from, to) in [
            ("https://chat.example.org/", "http://chat.example.org/"),
            (
                "https://chat.example.org/",
                "https://elsewhere.example.org/",
            ),
            ("id = \"example\"", "id = \"Ex ample\""),
            ("audio = [\"document\"]", "audio = []"),
            ("audio = [\"document\"]", "audio = [\"script\"]"),
            ("[send]", "script = \"x\"\n[send]"),
        ] {
            assert!(parse(&ok.replace(from, to)).is_err(), "{to}");
        }
    }
}

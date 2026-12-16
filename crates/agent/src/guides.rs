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

//! Task guides: how to do a task on a given site, in plain text the user can
//! edit without rebuilding.
//!
//! The page actions themselves (inspect, find, open_item, type, click,
//! download), the page's state and every safety rule stay in code; a guide
//! only tells the model the order of steps on a site. Plain text rather than
//! a step language replayed by code: a replayed script breaks at each change
//! of the site and needs its own interpreter, while a model reading a guide
//! adapts to what the page shows.
//!
//! Two sources: guides shipped with the app (`prompts/guides/*.md`, compiled
//! in) and the user's (`<data root>/guides/*.md`); a user guide with the
//! same `id` replaces the shipped one. Each file is TOML front matter
//! between `+++` lines, then the body:
//!
//! ```text
//! +++
//! id = "messaging-voice-note"
//! title = "Voice messages on a messaging site"
//! hosts = ["web.whatsapp.com", "*.telegram.org"]
//! when = ["vocal", "voice message"]
//! tools = ["open_page", "control_page"]   # informational
//! enabled = true
//! +++
//! 1. open_page the site…
//! ```
//!
//! A guide reaches the system prompt only when relevant: the page shown is
//! on one of its `hosts` (exact, or `*.` for any subdomain), or the user's
//! words contain one of its `when` phrases (accents, case and punctuation
//! aside). User files are read at each turn, cached by modification time,
//! so an edit applies to the next request. A file that does not parse is
//! skipped with one log line and reported as invalid.
//!
//! Guides only steer the model: what is enforced in code stays enforced
//! (consent clicks, user-only settings, confirmations, credential fields,
//! address checks, one move per request). No tool reads or writes this
//! folder; nothing from the web becomes a guide.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use serde::Deserialize;

/// Longest body kept per guide, and in all per turn (characters).
pub const GUIDE_MAX_CHARS: usize = 1500;
pub const GUIDES_TOTAL_MAX_CHARS: usize = 3000;

/// The user's folder under the data root.
pub const USER_FOLDER: &str = "guides";

const BUILT_IN: &[(&str, &str)] = &[
    (
        "messaging-voice-note.md",
        include_str!("../prompts/guides/messaging-voice-note.md"),
    ),
    (
        "youtube-music.md",
        include_str!("../prompts/guides/youtube-music.md"),
    ),
];

/// Written in the user's folder when it is first made.
pub const README: &str = include_str!("../prompts/guides/README.txt");

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Front {
    id: String,
    title: String,
    #[serde(default)]
    hosts: Vec<String>,
    #[serde(default)]
    when: Vec<String>,
    #[serde(default)]
    tools: Vec<String>,
    #[serde(default = "yes")]
    enabled: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    BuiltIn,
    User(PathBuf),
}

#[derive(Debug, Clone)]
pub struct Guide {
    pub id: String,
    pub title: String,
    pub hosts: Vec<String>,
    pub when: Vec<String>,
    pub tools: Vec<String>,
    pub enabled: bool,
    pub body: String,
    /// The body was longer than [`GUIDE_MAX_CHARS`] and was cut.
    pub truncated: bool,
    pub source: Source,
}

/// A guide as the settings list it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideStatus {
    pub id: String,
    pub title: String,
    pub hosts: Vec<String>,
    pub enabled: bool,
    pub built_in: bool,
    /// A user guide replaces this built-in one.
    pub overridden: bool,
    pub truncated: bool,
    pub path: Option<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct GuideSet {
    pub guides: Vec<Guide>,
    /// User files that did not parse: path and why.
    pub invalid: Vec<(PathBuf, String)>,
    /// Built-in ids a user guide replaces.
    pub overridden: Vec<String>,
}

/// Parses one guide file.
pub fn parse(text: &str, source: Source) -> Result<Guide, String> {
    // Windows line ends: a guide written in Notepad, or the built-in ones
    // checked out by git with `core.autocrlf`.
    let text = text.replace("\r\n", "\n");
    let text = text.trim_start_matches('\u{feff}');
    let rest = text
        .strip_prefix("+++")
        .ok_or("the file must start with a +++ line (TOML front matter)")?;
    let (front, body) = rest
        .split_once("\n+++")
        .ok_or("the front matter has no closing +++ line")?;
    let f: Front = toml::from_str(front).map_err(|e| format!("front matter: {e}"))?;
    if f.id.trim().is_empty()
        || !f
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("id: letters, digits, - and _ only".into());
    }
    if f.title.trim().is_empty() {
        return Err("title is empty".into());
    }
    if f.hosts.is_empty() && f.when.is_empty() {
        return Err("give hosts or when (or both): otherwise it is never used".into());
    }
    for h in &f.hosts {
        let bare = h.strip_prefix("*.").unwrap_or(h);
        if bare.is_empty() || bare.contains(['*', '/', ':', ' ']) {
            return Err(format!(
                "host {h:?}: a name such as web.whatsapp.com or *.example.org"
            ));
        }
    }
    let body = body.trim_start_matches(['\r', '\n']).trim().to_string();
    if body.is_empty() {
        return Err("the guide has no text".into());
    }
    let truncated = body.chars().count() > GUIDE_MAX_CHARS;
    let body = if truncated {
        body.chars().take(GUIDE_MAX_CHARS).collect()
    } else {
        body
    };
    Ok(Guide {
        id: f.id,
        title: f.title.split_whitespace().collect::<Vec<_>>().join(" "),
        hosts: f.hosts.iter().map(|h| h.to_lowercase()).collect(),
        when: f.when,
        tools: f.tools,
        enabled: f.enabled,
        body,
        truncated,
        source,
    })
}

type Cached = (SystemTime, Result<Guide, String>);

static CACHE: Mutex<Option<HashMap<PathBuf, Cached>>> = Mutex::new(None);

/// The built-in guides and the user's (`dir`, if given), a user guide
/// replacing the built-in one of the same id. User files are cached by
/// modification time.
pub fn load(dir: Option<&Path>) -> GuideSet {
    let mut set = GuideSet::default();
    for (name, text) in BUILT_IN {
        match parse(text, Source::BuiltIn) {
            Ok(g) => set.guides.push(g),
            // Tested: never at run time.
            Err(e) => log::warn!("guides: built-in {name} is invalid: {e}"),
        }
    }
    let Some(dir) = dir else { return set };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return set;
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "md") && p.is_file())
        .collect();
    files.sort();
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_with(HashMap::new);
    for path in files {
        let Ok(modified) = std::fs::metadata(&path).and_then(|m| m.modified()) else {
            continue;
        };
        let fresh = match cache.get(&path) {
            Some((at, parsed)) if *at == modified => parsed.clone(),
            _ => {
                let parsed = std::fs::read_to_string(&path)
                    .map_err(|e| e.to_string())
                    .and_then(|t| parse(&t, Source::User(path.clone())));
                if let Err(e) = &parsed {
                    log::warn!(
                        "guides: {} skipped: {e}",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    );
                }
                cache.insert(path.clone(), (modified, parsed.clone()));
                parsed
            }
        };
        match fresh {
            Ok(g) => {
                if let Some(i) = set.guides.iter().position(|x| x.id == g.id) {
                    if set.guides[i].source == Source::BuiltIn {
                        set.overridden.push(g.id.clone());
                    }
                    set.guides[i] = g;
                } else {
                    set.guides.push(g);
                }
            }
            Err(e) => set.invalid.push((path, e)),
        }
    }
    set
}

/// Makes the user's folder with its README, once.
pub fn ensure_folder(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let readme = dir.join("README.txt");
    if !readme.exists() {
        std::fs::write(readme, README)?;
    }
    Ok(())
}

fn norm(s: &str) -> String {
    cs_engine::stt::junk::normalise(s)
}

/// `host` is one of `patterns` (exact, or `*.` for the domain and any
/// subdomain).
pub fn host_matches(patterns: &[String], host: &str) -> bool {
    let host = host.trim_end_matches('.').to_lowercase();
    patterns.iter().any(|p| match p.strip_prefix("*.") {
        Some(domain) => host == domain || host.ends_with(&format!(".{domain}")),
        None => *p == host,
    })
}

/// The user's words contain one of `phrases` as whole words.
pub fn words_match(phrases: &[String], said: &str) -> bool {
    let said = format!(" {} ", norm(said));
    phrases.iter().any(|p| {
        let p = norm(p);
        !p.is_empty() && said.contains(&format!(" {p} "))
    })
}

/// The enabled guides that apply now: the page's host first, then the
/// words; within [`GUIDES_TOTAL_MAX_CHARS`].
pub fn relevant<'a>(set: &'a GuideSet, host: Option<&str>, said: &str) -> Vec<&'a Guide> {
    let mut out: Vec<&Guide> = Vec::new();
    let on_host = |g: &&Guide| host.is_some_and(|h| host_matches(&g.hosts, h));
    for g in set.guides.iter().filter(|g| g.enabled).filter(on_host) {
        out.push(g);
    }
    for g in set.guides.iter().filter(|g| g.enabled) {
        if !out.iter().any(|x| x.id == g.id) && words_match(&g.when, said) {
            out.push(g);
        }
    }
    let mut total = 0;
    out.retain(|g| {
        let n = g.body.chars().count();
        if total + n > GUIDES_TOTAL_MAX_CHARS {
            log::warn!("guides: {} left out (over the total size)", g.id);
            return false;
        }
        total += n;
        true
    });
    out
}

/// The guides' section of the system prompt (empty when none applies).
pub fn prompt(guides: &[&Guide]) -> String {
    let mut out = String::new();
    for g in guides {
        let from = match g.source {
            Source::BuiltIn => "built-in guide",
            Source::User(_) => "guide from the user's guides folder",
        };
        out.push_str(&format!(
            "\n\n--- Task guide ({from}): {} ---\n{}\n--- End of guide ---",
            g.title, g.body
        ));
    }
    out
}

/// What the settings list.
pub fn statuses(set: &GuideSet) -> Vec<GuideStatus> {
    let mut out: Vec<GuideStatus> = set
        .guides
        .iter()
        .map(|g| GuideStatus {
            id: g.id.clone(),
            title: g.title.clone(),
            hosts: g.hosts.clone(),
            enabled: g.enabled,
            built_in: g.source == Source::BuiltIn,
            overridden: false,
            truncated: g.truncated,
            path: match &g.source {
                Source::User(p) => Some(p.clone()),
                Source::BuiltIn => None,
            },
        })
        .collect();
    for id in &set.overridden {
        out.push(GuideStatus {
            id: id.clone(),
            title: String::new(),
            hosts: vec![],
            enabled: false,
            built_in: true,
            overridden: true,
            truncated: false,
            path: None,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "+++\nid = \"shop\"\ntitle = \"Shop\"\nhosts = [\"*.example.org\"]\nwhen = [\"panier\"]\n+++\nAdd to the cart, then stop.\n";

    #[test]
    fn the_built_in_guides_parse_and_fit() {
        let set = load(None);
        assert_eq!(set.guides.len(), BUILT_IN.len());
        for g in &set.guides {
            assert!(!g.truncated, "{} over {GUIDE_MAX_CHARS}", g.id);
        }
        let voice = set
            .guides
            .iter()
            .find(|g| g.id == "messaging-voice-note")
            .unwrap();
        assert!(voice.body.contains(r#""site""#));
        assert!(voice.body.contains(r#""person""#));
        assert!(voice.body.contains("Never ask about authorisation"));
    }

    #[test]
    fn parsing_refuses_what_would_never_work() {
        assert!(parse(ONE, Source::BuiltIn).is_ok());
        for (bad, why) in [
            ("id = \"x\"\n", "+++"),
            (
                "+++\nid = \"x\"\ntitle = \"T\"\nhosts = [\"a.org\"]\n",
                "closing",
            ),
            (
                "+++\nid = \"x y\"\ntitle = \"T\"\nhosts = [\"a.org\"]\n+++\nx",
                "id",
            ),
            ("+++\nid = \"x\"\ntitle = \"T\"\n+++\nbody", "never used"),
            (
                "+++\nid = \"x\"\ntitle = \"T\"\nhosts = [\"https://a.org/\"]\n+++\nx",
                "host",
            ),
            (
                "+++\nid = \"x\"\ntitle = \"T\"\nhosts = [\"a.org\"]\nsteps = 1\n+++\nx",
                "front matter",
            ),
            (
                "+++\nid = \"x\"\ntitle = \"T\"\nhosts = [\"a.org\"]\n+++\n  \n",
                "no text",
            ),
        ] {
            let e = parse(bad, Source::BuiltIn).unwrap_err();
            assert!(e.contains(why), "{bad:?}: {e}");
        }
        let long = format!(
            "+++\nid = \"x\"\ntitle = \"T\"\nwhen = [\"x\"]\n+++\n{}",
            "a".repeat(GUIDE_MAX_CHARS + 10)
        );
        let g = parse(&long, Source::BuiltIn).unwrap();
        assert!(g.truncated && g.body.chars().count() == GUIDE_MAX_CHARS);
    }

    #[test]
    fn hosts_and_words_choose_the_guides() {
        let p = vec!["web.whatsapp.com".to_string(), "*.example.org".to_string()];
        assert!(host_matches(&p, "web.whatsapp.com"));
        assert!(host_matches(&p, "WEB.WhatsApp.com."));
        assert!(!host_matches(&p, "whatsapp.com"));
        assert!(host_matches(&p, "example.org") && host_matches(&p, "a.b.example.org"));
        assert!(!host_matches(&p, "badexample.org"));
        let w = vec!["message vocal".to_string(), "WhatsApp".to_string()];
        assert!(words_match(&w, "Clone la voix d'Alice depuis WhatsApp."));
        assert!(words_match(&w, "le Message  Vocal d'hier"));
        assert!(!words_match(&w, "whatsappish"));
        let set = load(None);
        let ids = |h: Option<&str>, s: &str| {
            relevant(&set, h, s)
                .iter()
                .map(|g| g.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(Some("web.whatsapp.com"), "bonjour"),
            ["messaging-voice-note"]
        );
        assert_eq!(
            ids(None, "clone la voix d'Alice depuis WhatsApp"),
            ["messaging-voice-note"]
        );
        assert!(ids(Some("www.lemonde.fr"), "quel temps fait-il ?").is_empty());
        assert!(prompt(&relevant(&set, None, "whatsapp")).contains("Task guide (built-in guide)"));
        assert!(prompt(&[]).is_empty());
    }

    #[test]
    fn user_guides_override_and_edits_apply_without_restart() {
        let dir = tempfile::tempdir().unwrap();
        ensure_folder(dir.path()).unwrap();
        assert!(dir.path().join("README.txt").exists());
        let path = dir.path().join("mine.md");
        std::fs::write(
            &path,
            "+++\nid = \"messaging-voice-note\"\ntitle = \"Mine\"\nhosts = [\"web.whatsapp.com\"]\n+++\nMy own steps.\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("broken.md"), "no front matter").unwrap();
        let set = load(Some(dir.path()));
        let g = &relevant(&set, Some("web.whatsapp.com"), "")[0];
        assert_eq!(g.body, "My own steps.");
        assert_eq!(set.overridden, ["messaging-voice-note"]);
        assert_eq!(set.invalid.len(), 1);
        let st = statuses(&set);
        assert!(st.iter().any(|s| s.overridden && s.built_in));
        // An edit (a new modification time) is read at the next load.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(
            &path,
            "+++\nid = \"messaging-voice-note\"\ntitle = \"Mine\"\nhosts = [\"web.whatsapp.com\"]\nenabled = false\n+++\nOff.\n",
        )
        .unwrap();
        let later = SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(later)
            .unwrap();
        let set = load(Some(dir.path()));
        assert!(relevant(&set, Some("web.whatsapp.com"), "").is_empty());
        // A guide of the user's for another site.
        std::fs::write(dir.path().join("shop.md"), ONE).unwrap();
        let set = load(Some(dir.path()));
        assert_eq!(relevant(&set, Some("shop.example.org"), "")[0].id, "shop");
        assert_eq!(relevant(&set, None, "mon panier")[0].id, "shop");
    }

    #[test]
    fn the_total_is_capped() {
        let big = |id: &str| {
            parse(
                &format!(
                    "+++\nid = \"{id}\"\ntitle = \"T\"\nwhen = [\"go\"]\n+++\n{}",
                    "a".repeat(GUIDE_MAX_CHARS)
                ),
                Source::BuiltIn,
            )
            .unwrap()
        };
        let set = GuideSet {
            guides: vec![big("a"), big("b"), big("c")],
            ..Default::default()
        };
        assert_eq!(relevant(&set, None, "go").len(), 2);
    }
}

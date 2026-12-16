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

//! Which provider to talk to and how: the settings, their validation (keys
//! only to pinned hosts, custom URLs https unless loopback), and what each
//! provider gets to see (the privacy notice the settings show, as
//! information: the user owns the app and nothing has to be accepted).

use serde::Serialize;
use std::sync::Arc;

use super::anthropic::AnthropicProvider;
use super::local::{LocalLlm, LocalProvider};
use super::openai_responses::OpenAiProvider;
use super::{ChatProvider, ProviderError, ProviderKind};

/// Effort levels each hosted API accepts at all (per model support is in
/// `catalog::effort_options`).
pub const ANTHROPIC_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
pub const OPENAI_EFFORTS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];
/// Gemini's `thinkingLevel`s (lower case here; the request upper-cases).
pub const GOOGLE_EFFORTS: [&str; 5] = ["minimal", "low", "medium", "high", "xhigh"];
/// The local model's "effort": its thinking mode.
pub const LOCAL_EFFORTS: [&str; 2] = ["off", "on"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderConfig {
    pub kind: ProviderKind,
    /// Empty for `local` (the selected local model is used).
    pub model: String,
    /// `None`: the provider's default (not sent).
    pub effort: Option<String>,
    pub api_key: Option<String>,
    /// `custom` only; ignored for the others, whose hosts are pinned.
    pub base_url: Option<String>,
    /// `custom` only: the user declared that the endpoint's model reads
    /// images (off by default: an image is then left out with a note).
    pub vision: bool,
}

/// Whether `url` points at this machine.
pub fn is_loopback_url(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else {
        return false;
    };
    match u.host() {
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// A custom base URL, normalised (no trailing slash), e.g.
/// `https://example.com/v1`. https is required unless the host is this
/// machine: the key and the conversation must not cross a network in clear.
pub fn validate_custom_base_url(raw: &str) -> Result<String, ProviderError> {
    let s = raw.trim();
    let bad = |why: &str| ProviderError::NotConfigured(format!("Invalid endpoint URL: {why}."));
    let u = url::Url::parse(s).map_err(|e| bad(&e.to_string()))?;
    if u.host().is_none() {
        return Err(bad("no host"));
    }
    if !u.username().is_empty() || u.password().is_some() {
        return Err(bad(
            "credentials in the URL are not allowed; use the API key field",
        ));
    }
    if u.query().is_some() || u.fragment().is_some() {
        return Err(bad("no query or fragment"));
    }
    match u.scheme() {
        "https" => {}
        "http" if is_loopback_url(s) => {}
        "http" => {
            return Err(bad(
                "http is only allowed on this machine (localhost); use https",
            ));
        }
        other => return Err(bad(&format!("unsupported scheme {other}"))),
    }
    Ok(s.trim_end_matches('/').to_string())
}

/// Whether using this configuration sends the conversation off the machine.
pub fn leaves_machine(kind: ProviderKind, base_url: Option<&str>) -> bool {
    match kind {
        ProviderKind::Local => false,
        ProviderKind::Anthropic
        | ProviderKind::Openai
        | ProviderKind::Google
        | ProviderKind::ClaudeCli
        | ProviderKind::CodexCli
        | ProviderKind::AgyCli
        | ProviderKind::OpencodeCli => true,
        ProviderKind::Custom => !base_url.is_some_and(is_loopback_url),
    }
}

/// `PrivacyNotice` in api.ts: what leaves the machine with this provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivacyNotice {
    pub leaves_machine: bool,
    /// Where it goes: a host name; `None` when nothing leaves.
    pub destination: Option<String>,
    /// What is sent, as stable ids the UI words: `conversation` (what the
    /// user types and the assistant answers), `transcriptions` (the text of
    /// what the user says, and of audio files the assistant transcribes),
    /// `voice-list` (names, ids and languages of the voices; no audio, no
    /// paths), `tool-results` (what the tools return: voice and model lists,
    /// transcripts, clone request states, file paths the user named, and
    /// the install paths of voice models: `describe_models` in-app),
    /// `instructions` (the system prompt), `pasted` (text and images the
    /// user pastes or drops on the assistant's view).
    pub sent: Vec<&'static str>,
    /// What never leaves: `audio` (recordings, voices, generated speech:
    /// transcription and speech run locally), `api-keys-of-other-providers`.
    pub never_sent: Vec<&'static str>,
    /// The vendor's coding agent that receives it, run on the user's own
    /// subscription and restricted to Clone Studio's tools: `claude-code`,
    /// `codex`; `None` for an API.
    pub delegated_agent: Option<&'static str>,
    /// A note on the vendor's terms the UI words: `google-free-tier` (on
    /// Gemini's free tier Google may use the content to improve its
    /// products, and people may read it).
    pub terms_note: Option<&'static str>,
}

pub fn privacy_notice(kind: ProviderKind, base_url: Option<&str>) -> PrivacyNotice {
    let leaves = leaves_machine(kind, base_url);
    let destination = match kind {
        ProviderKind::Local => None,
        ProviderKind::Anthropic => Some("api.anthropic.com".to_string()),
        ProviderKind::Openai => Some("api.openai.com".to_string()),
        ProviderKind::Google => Some(super::google::HOST.to_string()),
        // Where the CLI sends it is the CLI's business; the vendor is sure.
        ProviderKind::ClaudeCli => Some("Anthropic".to_string()),
        ProviderKind::CodexCli => Some("OpenAI".to_string()),
        ProviderKind::AgyCli => Some("Google".to_string()),
        // The provider the user connected in opencode: unknown to the app.
        ProviderKind::OpencodeCli => None,
        ProviderKind::Custom => base_url
            .and_then(|u| url::Url::parse(u).ok())
            .and_then(|u| u.host_str().map(String::from)),
    };
    PrivacyNotice {
        leaves_machine: leaves,
        destination: if leaves { destination } else { None },
        sent: if leaves {
            vec![
                "conversation",
                "transcriptions",
                "voice-list",
                "tool-results",
                "instructions",
                "pasted",
                "guides",
            ]
        } else {
            vec![]
        },
        never_sent: vec!["audio", "api-keys-of-other-providers"],
        delegated_agent: match kind {
            ProviderKind::ClaudeCli => Some("claude-code"),
            ProviderKind::CodexCli => Some("codex"),
            ProviderKind::AgyCli => Some("antigravity"),
            ProviderKind::OpencodeCli => Some("opencode"),
            _ => None,
        },
        terms_note: (kind == ProviderKind::Google).then_some("google-free-tier"),
    }
}

fn require_key(cfg: &ProviderConfig) -> Result<String, ProviderError> {
    cfg.api_key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(String::from)
        .ok_or_else(|| {
            ProviderError::NotConfigured(format!(
                "No API key is set for {}.",
                cfg.kind.display_name()
            ))
        })
}

fn require_model(cfg: &ProviderConfig) -> Result<String, ProviderError> {
    let m = cfg.model.trim();
    if m.is_empty() || m.len() > 200 || m.chars().any(char::is_control) {
        return Err(ProviderError::NotConfigured(format!(
            "Choose a model for {}.",
            cfg.kind.display_name()
        )));
    }
    Ok(m.to_string())
}

fn checked_effort(cfg: &ProviderConfig, allowed: &[&str]) -> Result<Option<String>, ProviderError> {
    match cfg.effort.as_deref().map(str::trim) {
        None | Some("") | Some("default") => Ok(None),
        Some(e) if allowed.contains(&e) => Ok(Some(e.to_string())),
        Some(e) => Err(ProviderError::UnsupportedEffort {
            effort: e.to_string(),
            model: cfg.model.clone(),
            detail: format!(
                "{} accepts: {}",
                cfg.kind.display_name(),
                allowed.join(", ")
            ),
        }),
    }
}

/// Builds the provider of `cfg`. `local`: the host's local server, needed
/// for [`ProviderKind::Local`]. A hosted provider is ready as soon as its
/// key, model (and URL) are there: no agreement is asked.
pub fn build_provider(
    cfg: &ProviderConfig,
    local: Option<Arc<dyn LocalLlm>>,
) -> Result<Arc<dyn ChatProvider>, ProviderError> {
    match cfg.kind {
        ProviderKind::Local => {
            let llm = local.ok_or_else(|| {
                ProviderError::Local("The local model is not available in this app.".into())
            })?;
            let thinking = checked_effort(cfg, &LOCAL_EFFORTS)?.as_deref() == Some("on");
            Ok(Arc::new(LocalProvider::new(llm, thinking)))
        }
        ProviderKind::Anthropic => Ok(Arc::new(AnthropicProvider::new(
            require_key(cfg)?,
            require_model(cfg)?,
            checked_effort(cfg, &ANTHROPIC_EFFORTS)?,
        ))),
        ProviderKind::Openai => Ok(Arc::new(OpenAiProvider::new(
            require_key(cfg)?,
            require_model(cfg)?,
            checked_effort(cfg, &OPENAI_EFFORTS)?,
        ))),
        ProviderKind::Google => Ok(Arc::new(super::google::GoogleProvider::new(
            require_key(cfg)?,
            require_model(cfg)?,
            checked_effort(cfg, &GOOGLE_EFFORTS)?,
        ))),
        ProviderKind::Custom => {
            let base = validate_custom_base_url(cfg.base_url.as_deref().ok_or_else(|| {
                ProviderError::NotConfigured("Enter the endpoint's base URL.".into())
            })?)?;
            Ok(Arc::new(
                super::catalog::CustomProvider::new(
                    base,
                    cfg.api_key.clone().filter(|k| !k.trim().is_empty()),
                    require_model(cfg)?,
                )
                .with_vision(cfg.vision),
            ))
        }
        // Not chat providers: see `crate::cli` and `crate::delegated`.
        ProviderKind::ClaudeCli
        | ProviderKind::CodexCli
        | ProviderKind::AgyCli
        | ProviderKind::OpencodeCli => Err(ProviderError::NotConfigured(format!(
            "{} runs as a delegated agent.",
            cfg.kind.display_name()
        ))),
    }
}

/// A key for display: `sk-ant-…a1b2`. Never more than the first 7 and last
/// 4 characters, and nothing of a short key.
pub fn mask_key(key: &str) -> String {
    let k: Vec<char> = key.trim().chars().collect();
    if k.len() < 16 {
        return "••••".into();
    }
    let head: String = k[..7.min(k.len())].iter().collect();
    let tail: String = k[k.len() - 4..].iter().collect();
    format!("{head}…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(kind: ProviderKind) -> ProviderConfig {
        ProviderConfig {
            kind,
            model: "m".into(),
            effort: None,
            api_key: Some("sk-test-0123456789abcdef".into()),
            base_url: None,
            vision: false,
        }
    }

    #[test]
    fn custom_urls() {
        assert_eq!(
            validate_custom_base_url("https://example.com/v1/").unwrap(),
            "https://example.com/v1"
        );
        for ok in [
            "http://127.0.0.1:8080/v1",
            "http://localhost:11434/v1",
            "http://[::1]:8000/v1",
        ] {
            assert!(validate_custom_base_url(ok).is_ok(), "{ok}");
            assert!(!leaves_machine(ProviderKind::Custom, Some(ok)));
        }
        for bad in [
            "http://192.168.1.10:8000/v1",
            "http://example.com/v1",
            "ftp://example.com",
            "https://user:pw@example.com/v1",
            "https://example.com/v1?key=x",
            "not a url",
            "http://localhost.evil.example/v1",
        ] {
            assert_eq!(
                validate_custom_base_url(bad).unwrap_err().kind(),
                "not-configured",
                "{bad}"
            );
        }
        assert!(leaves_machine(
            ProviderKind::Custom,
            Some("https://example.com/v1")
        ));
    }

    #[test]
    fn cli_providers_leave_the_machine_and_name_the_agent() {
        for (kind, agent, vendor) in [
            (ProviderKind::ClaudeCli, "claude-code", "Anthropic"),
            (ProviderKind::CodexCli, "codex", "OpenAI"),
            (ProviderKind::AgyCli, "antigravity", "Google"),
        ] {
            let n = privacy_notice(kind, None);
            assert!(n.leaves_machine && n.sent.contains(&"tool-results"));
            assert_eq!(
                (n.delegated_agent, n.destination.as_deref()),
                (Some(agent), Some(vendor))
            );
            assert!(n.never_sent.contains(&"audio"));
        }
        assert_eq!(
            privacy_notice(ProviderKind::Anthropic, None).delegated_agent,
            None
        );
    }

    /// Readiness never depends on an agreement: the privacy notice is
    /// information only.
    #[test]
    fn no_agreement_is_needed() {
        for kind in [ProviderKind::Anthropic, ProviderKind::Openai] {
            assert!(build_provider(&cfg(kind), None).is_ok());
        }
        let mut c = cfg(ProviderKind::Custom);
        for url in ["https://example.com/v1", "http://127.0.0.1:8080/v1"] {
            c.base_url = Some(url.into());
            assert!(build_provider(&c, None).is_ok(), "{url}");
        }
    }

    #[test]
    fn hosted_providers_need_key_model_and_a_known_effort() {
        let mut c = cfg(ProviderKind::Anthropic);
        c.api_key = Some("  ".into());
        assert_eq!(
            build_provider(&c, None).err().unwrap().kind(),
            "not-configured"
        );
        let mut c = cfg(ProviderKind::Openai);
        c.model = String::new();
        assert_eq!(
            build_provider(&c, None).err().unwrap().kind(),
            "not-configured"
        );
        let mut c = cfg(ProviderKind::Anthropic);
        c.effort = Some("none".into());
        assert_eq!(
            build_provider(&c, None).err().unwrap().kind(),
            "unsupported-effort"
        );
        c.effort = Some("xhigh".into());
        let p = build_provider(&c, None).unwrap();
        assert_eq!((p.kind(), p.model()), (ProviderKind::Anthropic, "m"));
        let mut c = cfg(ProviderKind::Openai);
        c.effort = Some("minimal".into());
        assert!(build_provider(&c, None).is_ok());
        assert_eq!(
            build_provider(&cfg(ProviderKind::Local), None)
                .err()
                .unwrap()
                .kind(),
            "local-model"
        );
    }

    #[test]
    fn keys_are_masked() {
        assert_eq!(
            mask_key("sk-ant-api03-abcdefghijklmnop-a1b2"),
            "sk-ant-…a1b2"
        );
        assert_eq!(mask_key("short"), "••••");
        let k = "sk-proj-0123456789ABCDEFGHIJ";
        let m = mask_key(k);
        assert!(!m.contains("0123456789"));
    }

    #[test]
    fn privacy_notices() {
        let n = privacy_notice(ProviderKind::Anthropic, None);
        assert!(n.leaves_machine);
        assert_eq!(n.destination.as_deref(), Some("api.anthropic.com"));
        assert!(n.sent.contains(&"transcriptions") && n.never_sent.contains(&"audio"));
        let n = privacy_notice(ProviderKind::Local, None);
        assert!(!n.leaves_machine && n.sent.is_empty() && n.destination.is_none());
        let n = privacy_notice(ProviderKind::Custom, Some("https://llm.example.org/v1"));
        assert_eq!(n.destination.as_deref(), Some("llm.example.org"));
        assert_eq!(
            serde_json::to_value(privacy_notice(ProviderKind::Openai, None)).unwrap()["destination"],
            "api.openai.com"
        );
    }
}

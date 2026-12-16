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

//! The greeting at launch: the assistant loads the voice model of its own
//! voice and says its greeting (`Say::Greeting`) with it, once
//! per launch, so the first answer does not pay the model's load time.
//!
//! What to do is decided here, from facts the host gathers ([`decide`]);
//! the order of loading, checking and speaking is [`run`]. The host (the
//! desktop app) says the phrase through the same path as the sleep and wake
//! acknowledgements: the turn slot held, so hands-free does not hear it and
//! the user's speech or a press cuts it like any answer.

use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;

use crate::PromptLanguage;

/// The greeting, from the assistant language's file (`greeting`).
pub fn text(lang: PromptLanguage) -> String {
    crate::lang::say(lang, crate::lang::Say::Greeting, &[])
}

/// The assistant's voice, as far as the greeting cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceFacts {
    /// Its model is installed.
    pub installed: bool,
    /// Its model may not stay next to the local language model
    /// (OmniVoice, `like-omnivoice` manifest models).
    pub heavy: bool,
}

/// What the host knows at launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    /// `assistant.greeting`.
    pub enabled: bool,
    /// `assistant.speak` (read aloud).
    pub speak: bool,
    /// The active provider can answer (no first-run setup showing).
    pub brain_ready: bool,
    /// The brain is the local language model.
    pub local_brain: bool,
    pub asleep: bool,
    pub language: PromptLanguage,
    /// The voice the assistant speaks with, if any voice exists.
    pub voice: Option<VoiceFacts>,
}

/// Why the greeting is not said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Disabled,
    ReadAloudOff,
    NoBrain,
    Asleep,
    NoVoice,
    NotInstalled,
}

/// What to do at launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    /// Load the voice's model.
    pub preload: bool,
    /// Then say the greeting.
    pub greet: bool,
    /// Why it is not said (`None` when it is).
    pub reason: Option<Reason>,
}

/// The plan for these facts. Without the greeting, the model is still
/// loaded silently, except a heavy one next to the local language model:
/// the first request would unload it again (residency), so loading it would
/// cost memory and time for nothing. With the greeting, the model is loaded
/// because saying it needs it, exactly as a first spoken answer would; the
/// local language model is not loaded for it.
pub fn decide(f: &Facts) -> Plan {
    let Some(voice) = f.voice else {
        return Plan {
            preload: false,
            greet: false,
            reason: Some(Reason::NoVoice),
        };
    };
    if !voice.installed {
        return Plan {
            preload: false,
            greet: false,
            reason: Some(Reason::NotInstalled),
        };
    }
    let reason = if !f.enabled {
        Some(Reason::Disabled)
    } else if !f.speak {
        Some(Reason::ReadAloudOff)
    } else if !f.brain_ready {
        Some(Reason::NoBrain)
    } else if f.asleep {
        Some(Reason::Asleep)
    } else {
        None
    };
    let greet = reason.is_none();
    Plan {
        preload: greet || !(voice.heavy && f.local_brain),
        greet,
        reason,
    }
}

/// What happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Said (or cut by the user while said).
    Said,
    /// The model was loaded, the greeting not said.
    Preloaded(Reason),
    /// Nothing loaded, nothing said.
    Skipped(Reason),
    /// A heavy voice next to the local language model, greeting off:
    /// nothing loaded (see [`decide`]).
    KeptForTheLanguageModel(Reason),
    /// The user spoke, pressed or started a turn first: the greeting
    /// gives way (nothing more is loaded for it).
    Yielded,
    /// The model could not be loaded (memory rule, missing files...):
    /// nothing said.
    PreloadFailed(String),
    /// Already done in this launch.
    AlreadyDone,
}

/// The app around the greeting.
#[async_trait]
pub trait GreetingHost: Send + Sync {
    /// Read again before speaking: settings may change while the model
    /// loads.
    async fn facts(&self) -> Facts;
    /// Loads the assistant voice's model.
    async fn preload(&self) -> Result<(), String>;
    /// The user came first: speech heard or on its way to a turn, a turn
    /// holding the slot, or listening paused by a press.
    fn user_first(&self) -> bool;
    /// Says `text` holding the turn slot. False, saying nothing, when the
    /// slot was not free.
    async fn say(&self, text: &str) -> bool;
}

/// Loads the voice's model and says the greeting, once per `done`. Never
/// fails: every problem is an [`Outcome`] the host logs once.
pub async fn run(host: &dyn GreetingHost, done: &AtomicBool) -> Outcome {
    if done.swap(true, Ordering::SeqCst) {
        return Outcome::AlreadyDone;
    }
    let plan = decide(&host.facts().await);
    if !plan.preload {
        let reason = plan.reason.unwrap_or(Reason::NoVoice);
        return match reason {
            Reason::NoVoice | Reason::NotInstalled => Outcome::Skipped(reason),
            _ => Outcome::KeptForTheLanguageModel(reason),
        };
    }
    if host.user_first() {
        return Outcome::Yielded;
    }
    if let Err(e) = host.preload().await {
        return Outcome::PreloadFailed(e);
    }
    let facts = host.facts().await;
    let now = decide(&facts);
    if !now.greet {
        return Outcome::Preloaded(now.reason.or(plan.reason).unwrap_or(Reason::Disabled));
    }
    if host.user_first() {
        return Outcome::Yielded;
    }
    if host.say(&text(facts.language)).await {
        Outcome::Said
    } else {
        Outcome::Yielded
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn ready() -> Facts {
        Facts {
            enabled: true,
            speak: true,
            brain_ready: true,
            local_brain: false,
            asleep: false,
            language: PromptLanguage::French,
            voice: Some(VoiceFacts {
                installed: true,
                heavy: false,
            }),
        }
    }

    #[derive(Default)]
    struct Fake {
        facts: Mutex<Vec<Facts>>,
        preload_error: Option<String>,
        /// `user_first` answers, in order (then false).
        user: Mutex<Vec<bool>>,
        slot_free: bool,
        log: Mutex<Vec<String>>,
    }

    impl Fake {
        fn new(f: Facts) -> Self {
            Self {
                facts: Mutex::new(vec![f]),
                slot_free: true,
                ..Default::default()
            }
        }
        fn log(&self) -> Vec<String> {
            self.log.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl GreetingHost for Fake {
        async fn facts(&self) -> Facts {
            let mut f = self.facts.lock().unwrap();
            if f.len() > 1 { f.remove(0) } else { f[0] }
        }
        async fn preload(&self) -> Result<(), String> {
            self.log.lock().unwrap().push("preload".into());
            match &self.preload_error {
                Some(e) => Err(e.clone()),
                None => Ok(()),
            }
        }
        fn user_first(&self) -> bool {
            let mut u = self.user.lock().unwrap();
            if u.is_empty() { false } else { u.remove(0) }
        }
        async fn say(&self, text: &str) -> bool {
            if self.slot_free {
                self.log.lock().unwrap().push(format!("say {text}"));
            }
            self.slot_free
        }
    }

    #[test]
    fn the_greeting_follows_the_assistant_language() {
        assert_eq!(
            text(PromptLanguage::French),
            "Bonjour ! Comment puis-je vous aider ?"
        );
        assert_eq!(text(PromptLanguage::English), "Hello! How can I help you?");
    }

    #[tokio::test]
    async fn loads_then_greets_once_per_launch() {
        let done = AtomicBool::new(false);
        let host = Fake::new(ready());
        assert_eq!(run(&host, &done).await, Outcome::Said);
        assert_eq!(run(&host, &done).await, Outcome::AlreadyDone);
        assert_eq!(
            host.log(),
            ["preload", "say Bonjour ! Comment puis-je vous aider ?"]
        );
        let en = Fake::new(Facts {
            language: PromptLanguage::English,
            ..ready()
        });
        assert_eq!(run(&en, &AtomicBool::new(false)).await, Outcome::Said);
        assert_eq!(en.log()[1], "say Hello! How can I help you?");
    }

    #[test]
    fn each_skip_condition() {
        let plan = |f: Facts| decide(&f);
        let silent = |r| Plan {
            preload: true,
            greet: false,
            reason: Some(r),
        };
        assert_eq!(
            plan(Facts {
                enabled: false,
                ..ready()
            }),
            silent(Reason::Disabled)
        );
        assert_eq!(
            plan(Facts {
                speak: false,
                ..ready()
            }),
            silent(Reason::ReadAloudOff)
        );
        assert_eq!(
            plan(Facts {
                brain_ready: false,
                ..ready()
            }),
            silent(Reason::NoBrain)
        );
        assert_eq!(
            plan(Facts {
                asleep: true,
                ..ready()
            }),
            silent(Reason::Asleep)
        );
        let nothing = |r| Plan {
            preload: false,
            greet: false,
            reason: Some(r),
        };
        assert_eq!(
            plan(Facts {
                voice: None,
                ..ready()
            }),
            nothing(Reason::NoVoice)
        );
        assert_eq!(
            plan(Facts {
                voice: Some(VoiceFacts {
                    installed: false,
                    heavy: false
                }),
                ..ready()
            }),
            nothing(Reason::NotInstalled)
        );
    }

    #[test]
    fn a_heavy_voice_next_to_the_local_model() {
        let heavy_local = Facts {
            local_brain: true,
            voice: Some(VoiceFacts {
                installed: true,
                heavy: true,
            }),
            ..ready()
        };
        // Greeting on: loaded because speaking needs it, as an answer would.
        assert_eq!(
            decide(&heavy_local),
            Plan {
                preload: true,
                greet: true,
                reason: None
            }
        );
        // Greeting off: not loaded, the first request would unload it.
        assert!(
            !decide(&Facts {
                enabled: false,
                ..heavy_local
            })
            .preload
        );
        // A hosted brain keeps it next to nothing heavy: loaded silently.
        assert!(
            decide(&Facts {
                enabled: false,
                local_brain: false,
                ..heavy_local
            })
            .preload
        );
    }

    #[tokio::test]
    async fn setting_off_loads_silently() {
        let host = Fake::new(Facts {
            enabled: false,
            ..ready()
        });
        assert_eq!(
            run(&host, &AtomicBool::new(false)).await,
            Outcome::Preloaded(Reason::Disabled)
        );
        assert_eq!(host.log(), ["preload"]);
    }

    #[tokio::test]
    async fn turned_off_while_loading_is_not_said() {
        let host = Fake::new(ready());
        host.facts.lock().unwrap().push(Facts {
            asleep: true,
            ..ready()
        });
        assert_eq!(
            run(&host, &AtomicBool::new(false)).await,
            Outcome::Preloaded(Reason::Asleep)
        );
        assert_eq!(host.log(), ["preload"]);
    }

    #[tokio::test]
    async fn the_user_speaking_first_wins() {
        // Before anything is loaded.
        let host = Fake::new(ready());
        host.user.lock().unwrap().push(true);
        assert_eq!(run(&host, &AtomicBool::new(false)).await, Outcome::Yielded);
        assert!(host.log().is_empty());
        // While the model loads.
        let host = Fake::new(ready());
        host.user.lock().unwrap().extend([false, true]);
        assert_eq!(run(&host, &AtomicBool::new(false)).await, Outcome::Yielded);
        assert_eq!(host.log(), ["preload"]);
        // The slot taken between the check and the phrase.
        let host = Fake {
            slot_free: false,
            ..Fake::new(ready())
        };
        assert_eq!(run(&host, &AtomicBool::new(false)).await, Outcome::Yielded);
        assert_eq!(host.log(), ["preload"]);
    }

    #[tokio::test]
    async fn a_failed_load_says_nothing_and_does_not_fail() {
        let done = AtomicBool::new(false);
        let host = Fake {
            preload_error: Some("not enough memory".into()),
            ..Fake::new(ready())
        };
        assert_eq!(
            run(&host, &done).await,
            Outcome::PreloadFailed("not enough memory".into())
        );
        assert_eq!(host.log(), ["preload"]);
        // Once per launch, even after a failure.
        assert_eq!(run(&host, &done).await, Outcome::AlreadyDone);
    }

    #[tokio::test]
    async fn without_a_voice_nothing_happens() {
        let host = Fake::new(Facts {
            voice: None,
            ..ready()
        });
        assert_eq!(
            run(&host, &AtomicBool::new(false)).await,
            Outcome::Skipped(Reason::NoVoice)
        );
        assert!(host.log().is_empty());
    }
}

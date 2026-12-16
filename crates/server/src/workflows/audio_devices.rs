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

//! `audio_devices`: the inputs and outputs on the stage ("montre les
//! périphériques audio"), a trusted scene: one choice with the microphones
//! then the outputs, the one in use marked, a click switching through the
//! same path and safety net as `set_audio_device`, a "test the output"
//! button (the app's test sound) and "done". The live input level is the
//! presence's own: the hands-free listener moves to a new microphone and
//! the animation reacts to it.

use super::{Ctx, Expect, Input, Next, Opt, Step, Workflow, WorkflowDef};
use crate::audio_devices::{
    AudioDeviceList, AudioDevicesHost, DeviceKind, Match, SwitchFor, Target, kind_hint,
    match_device,
};
use async_trait::async_trait;
use cs_lang::mt;
use cs_lang::{Lang, tr};
use serde_json::{Map, Value, json};
use std::sync::Arc;

pub struct Def {
    pub host: Arc<dyn AudioDevicesHost>,
}

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        "audio_devices"
    }
    fn description(&self) -> String {
        mt!(workflows::audio_devices::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::audio_devices::ARGS)
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        _args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let list = self.host.list().await.map_err(|e| e.message)?;
        // Shown, not read: a few words, never the list (the screen says it).
        Ok(Box::new(Devices {
            host: self.host.clone(),
            lang: ctx.lang,
            say: tr!(ctx.lang, audio_devices::workflow::SAY),
            list,
            notice: None,
        }))
    }
}

struct Devices {
    host: Arc<dyn AudioDevicesHost>,
    lang: Lang,
    list: AudioDeviceList,
    say: String,
    notice: Option<String>,
}

/// The options of the scene: `in<i>`, `out<i>`, `test`, `done`.
pub fn options(list: &AudioDeviceList, lang: Lang) -> Vec<Opt> {
    let mut o = Vec::new();
    for (kind, prefix, icon) in [
        (DeviceKind::Input, "in", "mic"),
        (DeviceKind::Output, "out", "wave"),
    ] {
        for (i, d) in list.of(kind).iter().enumerate() {
            let mut desc = match kind {
                DeviceKind::Input => tr!(lang, audio_devices::workflow::MICROPHONE),
                DeviceKind::Output => tr!(lang, audio_devices::workflow::OUTPUT),
            };
            if d.selected {
                desc.push_str(&tr!(lang, audio_devices::workflow::IN_USE));
            }
            if d.is_default {
                desc.push_str(&tr!(lang, audio_devices::workflow::SYSTEM_DEFAULT));
            }
            o.push(
                Opt::new(&format!("{prefix}{i}"), d.name.clone())
                    .describe(desc)
                    .icon(if d.selected { "check" } else { icon }),
            );
        }
    }
    o.push(Opt::new("test", tr!(lang, audio_devices::workflow::TEST)).icon("play"));
    o.push(
        Opt::new("done", tr!(lang, audio_devices::workflow::DONE))
            .icon("close")
            .said(lang, cs_lang::lex::audio_devices::workflow::DONE),
    );
    o
}

impl Devices {
    async fn switch(&mut self, kind: DeviceKind, i: usize) -> Result<Next, String> {
        let d = self
            .list
            .of(kind)
            .get(i)
            .ok_or_else(|| tr!(self.lang, audio_devices::workflow::UNKNOWN))?
            .clone();
        let r = self
            .host
            .switch(kind, Target::Device(d.id), SwitchFor::Conversation)
            .await;
        self.list = self.host.list().await.map_err(|e| e.message)?;
        match r {
            Ok(s) => {
                // Said by the engine when the step is shown again: on the
                // new output, for an output.
                self.say = s.say;
                self.notice = None;
            }
            Err(e) => {
                self.say = e.message.clone();
                self.notice = Some(e.message);
            }
        }
        Ok(Next::Show)
    }
}

#[async_trait]
impl Workflow for Devices {
    fn step(&self) -> Step {
        let mut s = Step::new(
            "devices",
            tr!(self.lang, audio_devices::workflow::TITLE),
            self.say.clone(),
            Expect::Choice {
                options: options(&self.list, self.lang),
            },
        );
        s.notice = self.notice.clone();
        s.can_back = false;
        s
    }

    async fn answer(&mut self, _: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let Input::Choice(id) = input else {
            return Err(tr!(self.lang, audio_devices::workflow::CHOOSE));
        };
        if id == "done" {
            return Ok(Next::Done(json!({"status": "done"})));
        }
        if id == "test" {
            if let Err(e) = self.host.test_output().await {
                self.notice = Some(e.message);
            }
            self.say = String::new();
            return Ok(Next::Show);
        }
        let (kind, i) = if let Some(n) = id.strip_prefix("out") {
            (DeviceKind::Output, n)
        } else if let Some(n) = id.strip_prefix("in") {
            (DeviceKind::Input, n)
        } else {
            return Err(tr!(self.lang, audio_devices::workflow::UNKNOWN));
        };
        let i = i
            .parse::<usize>()
            .map_err(|_| tr!(self.lang, audio_devices::workflow::UNKNOWN))?;
        self.switch(kind, i).await
    }

    async fn progress(&mut self, _: &Ctx<'_>) -> Next {
        Next::Show
    }

    fn back(&mut self) -> bool {
        false
    }

    async fn cleanup(&mut self, _: &Ctx<'_>) {}

    /// A device named by voice ("les AirPods"): the one listed device of
    /// either kind that fits; several: the model asks.
    fn spoken_answer(&self, step: &Step, text: &str, lang: Lang) -> Option<super::voice::Spoken> {
        if let Some(s) = super::voice::match_spoken(step, text, lang) {
            return Some(s);
        }
        let hint = kind_hint(lang, text);
        let hit = |kind, prefix: &str| {
            if hint.is_some_and(|h| h != kind) {
                return None;
            }
            match match_device(lang, text, self.list.of(kind)) {
                Match::One(i) => Some(format!("{prefix}{i}")),
                _ => None,
            }
        };
        match (hit(DeviceKind::Input, "in"), hit(DeviceKind::Output, "out")) {
            (Some(id), None) | (None, Some(id)) => {
                Some(super::voice::Spoken::Input(Input::Choice(id)))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_devices::{SwitchFor, Switched, build, summary};
    use crate::studio::ApiResult;
    use std::sync::Mutex;

    struct Fake {
        chosen: Mutex<(Option<String>, Option<String>)>,
        calls: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl AudioDevicesHost for Fake {
        async fn list(&self) -> ApiResult<AudioDeviceList> {
            let c = self.chosen.lock().unwrap().clone();
            Ok(build(
                &[
                    ("mbp".into(), "Microphone MacBook Pro".into(), true),
                    ("pods-in".into(), "AirPods".into(), false),
                ],
                &[
                    ("spk".into(), "Haut-parleurs MacBook Pro".into(), true),
                    ("pods".into(), "AirPods".into(), false),
                ],
                c.0.as_deref(),
                c.1.as_deref(),
            ))
        }
        async fn switch(
            &self,
            kind: DeviceKind,
            to: Target,
            why: SwitchFor,
        ) -> ApiResult<Switched> {
            let Target::Device(id) = to else { panic!() };
            self.calls
                .lock()
                .unwrap()
                .push(format!("{} {id} {why:?}", kind.as_str()));
            let mut c = self.chosen.lock().unwrap();
            match kind {
                DeviceKind::Input => c.0 = Some(id.clone()),
                DeviceKind::Output => c.1 = Some(id.clone()),
            }
            Ok(Switched {
                kind,
                device: id.clone(),
                follows_default: false,
                previous: None,
                unchanged: false,
                say: format!("Vous m'entendez sur {id} ?"),
            })
        }
        async fn test_output(&self) -> ApiResult<()> {
            self.calls.lock().unwrap().push("test".into());
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_click_switches_through_the_host_and_marks_the_device() {
        let host = Arc::new(Fake {
            chosen: Mutex::new((None, None)),
            calls: Mutex::new(Vec::new()),
        });
        let list = host.list().await.unwrap();
        let mut wf = Devices {
            host: host.clone(),
            lang: cs_lang::Lang::French,
            say: summary(&list, cs_lang::Lang::French),
            list,
            notice: None,
        };
        let opts = |wf: &Devices| match wf.step().expects {
            Expect::Choice { options } => options,
            _ => panic!(),
        };
        let o = opts(&wf);
        let ids: Vec<&str> = o.iter().map(|o| o.id.as_str()).collect();
        assert_eq!(ids, ["in0", "in1", "out0", "out1", "test", "done"]);
        assert!(o[2].description.as_deref().unwrap().contains("utilisé"));
        let stage = crate::stage::Stage::new("fr");
        let wh: Arc<dyn super::super::WorkflowHost> =
            Arc::new(super::super::fake::FakeHost::default());
        let ctx = Ctx {
            host: &wh,
            stage: &stage,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
            detach: Default::default(),
        };
        assert_eq!(
            wf.answer(&ctx, Input::Choice("out1".into())).await,
            Ok(Next::Show)
        );
        assert_eq!(wf.step().say, "Vous m'entendez sur pods ?");
        // The output in use now comes first.
        let o = opts(&wf);
        assert_eq!(o[2].label, "AirPods");
        assert!(o[2].description.as_deref().unwrap().contains("utilisé"));
        assert!(!o[3].description.as_deref().unwrap().contains("utilisé"));
        wf.answer(&ctx, Input::Choice("test".into())).await.unwrap();
        // A spoken name: the one device of either kind that fits.
        assert!(matches!(
            wf.spoken_answer(&wf.step(), "le micro du MacBook", cs_lang::Lang::French),
            Some(super::super::voice::Spoken::Input(Input::Choice(id))) if id == "in0"
        ));
        // "AirPods" is an input and an output: the model asks.
        assert!(
            wf.spoken_answer(&wf.step(), "les écouteurs", cs_lang::Lang::French)
                .is_none()
        );
        assert_eq!(
            *host.calls.lock().unwrap(),
            ["output pods Conversation", "test"]
        );
        assert!(matches!(
            wf.answer(&ctx, Input::Choice("done".into())).await,
            Ok(Next::Done(_))
        ));
    }
}

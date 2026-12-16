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

//! Work a spoken command starts and does not wait for.
//!
//! A command the user said runs inside a turn, which holds the turn slot:
//! while it lasts every later utterance is dropped as busy and the app's
//! own notices cannot be said. A command whose work may last (a lock held
//! by a model being loaded, a settings change that follows one) therefore
//! runs through [`Background::held_briefly`]: its caller waits
//! [`crate::workflows::ANSWER_WAIT`] at most, then answers "under way" and
//! the work goes on. Its result is said by the workflow engine's late
//! path ([`Workflows::say_line`]): at once when the slot is free, else
//! when it frees, the same path as a step's prompt deferred after a click
//! (`Workflows::held_briefly` is that engine's own version for a step at
//! work: its results are step prompts and follow the step shown; a
//! command's result is a plain line and follows nothing).
//!
//! A cancel said meanwhile is answered in code ([`Background::cancel`]):
//! the work is cancelled when it gave a token, else the user is told that
//! it ends by itself.

use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cs_lang::tr;
use tokio_util::sync::CancellationToken;

use crate::workflows::{ANSWER_WAIT, Workflows};

/// What a cancel said while commands work in the background did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cancelled {
    /// Nothing works in the background.
    Nothing,
    /// Everything at work was told to stop.
    Stopped,
    /// Some work cannot be stopped: it ends by itself.
    Uninterruptible,
}

/// The commands at work in the background.
#[derive(Default)]
pub struct Background {
    next: AtomicU64,
    ops: Mutex<Vec<(u64, Option<CancellationToken>)>>,
}

/// One command at work: listed until dropped (its task ended or failed).
struct Op(Arc<Background>, u64);

impl Drop for Op {
    fn drop(&mut self) {
        self.0.lock().retain(|(id, _)| *id != self.1);
    }
}

impl Background {
    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<(u64, Option<CancellationToken>)>> {
        self.ops.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A command works in the background (never waits).
    pub fn working(&self) -> bool {
        !self.lock().is_empty()
    }

    /// The user's cancel: stops what can be stopped and says whether some
    /// work goes on regardless.
    pub fn cancel(&self) -> Cancelled {
        let ops = self.lock();
        if ops.is_empty() {
            return Cancelled::Nothing;
        }
        let mut all = true;
        for (_, stop) in ops.iter() {
            match stop {
                Some(s) => s.cancel(),
                None => all = false,
            }
        }
        if all {
            Cancelled::Stopped
        } else {
            Cancelled::Uninterruptible
        }
    }

    /// The line answering the user's cancel ([`Self::cancel`]); `None`:
    /// nothing works in the background.
    pub fn cancel_line(&self, lang: cs_lang::Lang) -> Option<String> {
        match self.cancel() {
            Cancelled::Nothing => None,
            Cancelled::Stopped => Some(tr!(lang, workflow::CANCELLED)),
            Cancelled::Uninterruptible => Some(tr!(lang, workflow::ENDS_BY_ITSELF)),
        }
    }

    /// Runs `call` on a task of its own and waits for it `wait` at most.
    /// `Some`: it ended in time, with its result. `None`: it goes on; its
    /// result goes to `late` when it ends. `stop`: what cancels the work,
    /// when it can be ([`Self::cancel`]). `failed`: the result of a task
    /// that panicked.
    pub async fn held_briefly<T, L, F>(
        self: &Arc<Self>,
        wait: Duration,
        stop: Option<CancellationToken>,
        call: impl Future<Output = T> + Send + 'static,
        failed: T,
        late: L,
    ) -> Option<T>
    where
        T: Send + 'static,
        L: FnOnce(T) -> F + Send + 'static,
        F: Future<Output = ()> + Send + 'static,
    {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        self.lock().push((id, stop));
        let op = Op(self.clone(), id);
        let mut h = tokio::spawn(async move {
            let _op = op;
            call.await
        });
        let joined = |r: Result<T, tokio::task::JoinError>, failed: T| match r {
            Ok(v) => v,
            Err(e) => {
                log::warn!("a command's task failed: {e}");
                failed
            }
        };
        tokio::select! {
            r = &mut h => Some(joined(r, failed)),
            _ = tokio::time::sleep(wait) => {
                log::info!("a command goes on in the background; its caller is not held");
                tokio::spawn(async move { late(joined(h.await, failed)).await });
                None
            }
        }
    }

    /// A spoken command whose result is one line to say (`None`: not
    /// carried out, the request goes on). Ended within [`ANSWER_WAIT`]:
    /// its line, said by the caller. Still at work: the caller says that
    /// it is under way, and the line (a failure's reason included) is said
    /// by `wf` when the work ends ([`Workflows::say_line`]).
    pub async fn spoken(
        self: &Arc<Self>,
        wf: &Arc<Workflows>,
        lang: cs_lang::Lang,
        work: impl Future<Output = Option<String>> + Send + 'static,
    ) -> Option<String> {
        self.spoken_within(wf, lang, ANSWER_WAIT, work).await
    }

    async fn spoken_within(
        self: &Arc<Self>,
        wf: &Arc<Workflows>,
        lang: cs_lang::Lang,
        wait: Duration,
        work: impl Future<Output = Option<String>> + Send + 'static,
    ) -> Option<String> {
        let wf = wf.clone();
        let failed = Some(tr!(lang, workflow::NOT_DONE));
        let late = move |line: Option<String>| async move {
            if let Some(l) = line {
                wf.say_line(l);
            }
        };
        match self.held_briefly(wait, None, work, failed, late).await {
            Some(line) => line,
            None => Some(tr!(lang, workflow::UNDER_WAY)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage::Stage;
    use crate::workflows::fake::FakeHost;

    const WAIT: Duration = Duration::from_millis(50);
    const PAUSE: Duration = Duration::from_millis(5);

    struct Env {
        bg: Arc<Background>,
        wf: Arc<Workflows>,
        host: Arc<FakeHost>,
        lang: cs_lang::Lang,
    }

    fn env() -> Env {
        let host = Arc::new(FakeHost::speaking("en"));
        let wf = Workflows::with(
            Stage::new("en"),
            host.clone(),
            Vec::new(),
            Duration::from_secs(600),
        );
        Env {
            bg: Arc::new(Background::default()),
            wf,
            host,
            lang: cs_lang::Lang::from_code("en"),
        }
    }

    impl Env {
        fn said(&self) -> Vec<String> {
            self.host.said.lock().unwrap().clone()
        }

        /// A fake load that ends when told, with a line or a failure's
        /// reason; cancelled through `stop` when given.
        fn load(
            &self,
        ) -> (
            tokio::sync::oneshot::Sender<Result<&'static str, &'static str>>,
            impl Future<Output = Option<String>> + use<>,
        ) {
            let (tx, rx) = tokio::sync::oneshot::channel::<Result<&'static str, &'static str>>();
            let (bg, wf, lang) = (self.bg.clone(), self.wf.clone(), self.lang);
            let fut = async move {
                bg.spoken_within(&wf, lang, WAIT, async move {
                    rx.await.ok().map(|r| match r {
                        Ok(l) => l.to_string(),
                        Err(why) => format!("failed: {why}"),
                    })
                })
                .await
            };
            (tx, fut)
        }
    }

    async fn until(f: impl Fn() -> bool) {
        for _ in 0..400 {
            if f() {
                return;
            }
            tokio::time::sleep(PAUSE).await;
        }
        panic!("the condition never held");
    }

    #[tokio::test]
    async fn a_short_command_answers_itself() {
        let e = env();
        let (tx, call) = e.load();
        tx.send(Ok("done")).unwrap();
        assert_eq!(call.await.as_deref(), Some("done"));
        assert!(!e.bg.working());
        tokio::time::sleep(WAIT).await;
        assert!(e.said().is_empty(), "its caller says it");
    }

    #[tokio::test]
    async fn a_long_load_does_not_hold_its_caller_and_its_end_is_said() {
        let e = env();
        let (tx, call) = e.load();
        let started = std::time::Instant::now();
        assert_eq!(call.await, Some(tr!(e.lang, workflow::UNDER_WAY)));
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(e.bg.working());
        // Another command heard meanwhile is served.
        let (tx2, other) = e.load();
        tx2.send(Ok("other")).unwrap();
        assert_eq!(other.await.as_deref(), Some("other"));
        assert!(e.said().is_empty(), "nothing is said before the end");
        tx.send(Ok("the model is in use")).unwrap();
        until(|| e.said() == ["the model is in use"]).await;
        assert!(!e.bg.working());
    }

    #[tokio::test]
    async fn a_late_line_waits_for_the_slot() {
        let e = env();
        e.host.busy.store(true, Ordering::SeqCst);
        let (tx, call) = e.load();
        assert!(call.await.is_some());
        tx.send(Ok("done")).unwrap();
        until(|| e.wf.has_deferred()).await;
        assert!(e.said().is_empty(), "the slot is busy");
        // The slot frees: the host calls the deferred path.
        e.host.busy.store(false, Ordering::SeqCst);
        e.wf.say_deferred().await;
        assert_eq!(e.said(), ["done"]);
        assert!(!e.wf.has_deferred());
    }

    #[tokio::test]
    async fn a_late_failure_is_said_with_its_reason() {
        let e = env();
        let (tx, call) = e.load();
        assert!(call.await.is_some());
        tx.send(Err("not installed")).unwrap();
        until(|| e.said() == ["failed: not installed"]).await;
    }

    #[tokio::test]
    async fn a_cancel_stops_what_can_be_stopped() {
        let bg = Arc::new(Background::default());
        assert_eq!(bg.cancel(), Cancelled::Nothing);
        let stop = CancellationToken::new();
        let s = stop.clone();
        let out = bg
            .held_briefly(
                WAIT,
                Some(stop.clone()),
                async move { s.cancelled().await },
                (),
                |_| async {},
            )
            .await;
        assert!(out.is_none());
        assert_eq!(bg.cancel(), Cancelled::Stopped);
        assert!(stop.is_cancelled());
        until(|| !bg.working()).await;
    }

    #[tokio::test]
    async fn a_cancel_says_when_work_ends_by_itself() {
        let e = env();
        let (tx, call) = e.load();
        assert!(call.await.is_some());
        assert_eq!(
            e.bg.cancel_line(e.lang),
            Some(tr!(e.lang, workflow::ENDS_BY_ITSELF))
        );
        assert!(e.bg.working(), "it goes on");
        tx.send(Ok("done")).unwrap();
        until(|| e.said() == ["done"]).await;
        assert_eq!(e.bg.cancel_line(e.lang), None);
    }
}

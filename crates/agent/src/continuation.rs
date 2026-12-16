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

//! A spoken request in several breaths. The detector ends an utterance at a
//! pause (0.7 s by default); people often say a request in two or three
//! sentences with longer pauses between them. Each piece must not become a
//! request of its own that the next piece cancels: the assistant would never
//! answer, every piece but the last would be lost, and with a CLI brain each
//! one starts a process and spends quota.
//!
//! The rule, the same in the three interruption modes:
//!
//! - Every utterance is a *piece* of the request in progress, transcribed at
//!   once (local and cheap), in order.
//! - A request is sent to the model only after a *hold*: [`GRACE`] after its
//!   last piece ended (the transcription runs meanwhile, so the hold costs
//!   only what it lasts beyond the transcription), and not while voice is
//!   being heard. Speech confirmed during the hold makes the request wait
//!   for that piece too: one request with every piece.
//! - Speech confirmed while the request runs but has said nothing aloud and
//!   called no tool (thinking) continues it: the running request is
//!   cancelled quietly (its connection closed, its CLI process killed), it
//!   leaves no trace in the history (the caller rolls the conversation
//!   back), and it is sent again with the new piece added.
//! - Speech while the turn speaks or acts is an interruption
//!   (`crate::handsfree`): the pieces it answered are done, the new
//!   utterance starts a new request.
//! - Against thrash (someone else talking nearby, a very hesitant speaker):
//!   after [`THRASH_RESTARTS`] restarts within [`THRASH_WINDOW`] the hold
//!   becomes [`PATIENT_HOLD`] and a request already sent is no longer
//!   cancelled; the next pieces wait for it and go in the next request.
//!   Back to normal once a request is answered.
//! - Only the owner's speech continues a request (with the owner's voice
//!   gate on): speech the early look at its first half second
//!   ([`Requests::take_look`], [`Requests::speech_judged`]) or the piece's
//!   own verdict says is someone else's neither holds a request being
//!   gathered nor sets aside a silent one sent; with the gate on, a silent
//!   request is set aside only once the speech is known to be (or may be)
//!   the owner's ([`Requests::speech_started_gated`]). And whoever speaks,
//!   a request goes at most [`OWNER_BOUND`] after the owner's last words
//!   (a usable piece, the owner's speech heard, a newer piece that may be
//!   theirs; with the gate off anyone's), even while another voice is
//!   heard, and at most [`HARD_BOUND`] after its last usable piece.
//! - The user can say they have finished (a press on the voice animation
//!   while they speak, [`Requests::send_now`]): the request then goes as
//!   soon as its pieces are transcribed, without the hold and without
//!   waiting for more speech.
//!
//! Time is tokio's, so tests run on a paused clock.

use std::collections::VecDeque;
use std::future::Future;
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// How long after an utterance ends the request waits for more speech
/// before it goes to the model. Counted from the end of the utterance, when
/// its transcription also starts, so the latency it adds is `GRACE` minus
/// the transcription time when positive: about nothing with Whisper (its
/// 30 s window makes even a short clip cost about as much), about 0.45 s
/// with Parakeet. With the detector's trailing silence (0.7 s balanced) and
/// voice onset noticed within a frame, a pause of up to about 1.3 s between
/// two sentences joins them.
pub const GRACE: Duration = Duration::from_millis(600);
/// The hold once restarts thrashed: the "patient" trailing silence.
pub const PATIENT_HOLD: Duration = Duration::from_millis(1100);
/// This many restarts within [`THRASH_WINDOW`] trip the thrash guard.
pub const THRASH_RESTARTS: usize = 3;
pub const THRASH_WINDOW: Duration = Duration::from_secs(15);
/// Speech was confirmed during the hold but no utterance followed (the
/// microphone was closed or suspended): after this much quiet, send what
/// there is.
const LOST_SPEECH_WAIT: Duration = Duration::from_millis(1500);
/// A request is sent at most this long after the owner's last words (its
/// last usable piece, the owner's speech heard since, a newer piece that
/// may be theirs), even while a voice not known to be theirs is heard:
/// other voices in the room must never hold it.
pub const OWNER_BOUND: Duration = Duration::from_millis(2500);
/// The bound in every case, the owner speaking on included (one request
/// said over this long without a pause is not a request in breaths).
pub const HARD_BOUND: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(20);

/// A piece's transcription: its usable text and what the caller keeps with
/// it, or `None` (junk, nothing heard, failed: the caller said why).
pub type Heard<T> = Option<(String, T)>;

struct Piece<T> {
    seq: u64,
    ended: Instant,
    /// `State::epoch` when it was announced: its own speech counted.
    epoch: u64,
    /// Its speech was known to be someone else's when it was announced
    /// (the early look): it can neither hold nor continue a request.
    foreign: bool,
    heard: watch::Receiver<Option<Heard<T>>>,
}

impl<T: Clone> Piece<T> {
    /// `None`: not transcribed yet; `Some(true)`: usable words.
    fn usable(&self) -> Option<bool> {
        self.heard.borrow().as_ref().map(Option::is_some)
    }
}

/// A piece announced by the listener, to be filled with its transcription
/// ([`Piece::finish`]). Dropped unfilled, the piece counts as nothing heard.
pub struct NewPiece<T> {
    pub seq: u64,
    tx: watch::Sender<Option<Heard<T>>>,
}

impl<T> NewPiece<T> {
    pub fn finish(self, heard: Heard<T>) {
        self.tx.send_replace(Some(heard));
    }
}

impl<T> Drop for NewPiece<T> {
    fn drop(&mut self) {
        self.tx.send_if_modified(|v| {
            if v.is_none() {
                *v = Some(None);
                true
            } else {
                false
            }
        });
    }
}

struct Sent {
    upto: u64,
    cancel: CancellationToken,
    /// Cancelled to be sent again with more words.
    continued: bool,
}

struct State<T> {
    pieces: Vec<Piece<T>>,
    next: u64,
    /// Bumped at every confirmed speech start.
    epoch: u64,
    restarts: VecDeque<Instant>,
    tripped: bool,
    sent: Option<Sent>,
    /// Pieces taken by a request being gathered or sent (for the gate).
    gathering: bool,
    /// The user asked for the answer now ([`Requests::send_now`]): the next
    /// gathering skips the hold. Cleared by a gathering that ends other
    /// than by yielding, or when no piece is left.
    hurry: bool,
    /// The speech being heard now (since the last start) was judged not
    /// the owner's by the early look.
    foreign: bool,
    /// ... judged the owner's.
    owner_now: bool,
    /// The speech being heard now started with the owner's voice gate on
    /// (its voice is unknown until the early look).
    gated: bool,
    /// The speech epoch the early look was taken for.
    looked: u64,
    /// With the gate on, the speech of this epoch would set aside the
    /// silent request sent, once it is known to be (or may be) the owner's.
    pending_continue: Option<u64>,
}

/// The request being said, shared by the listener (speech starts) and the
/// turns (pieces, gathering, sending).
pub struct Requests<T> {
    st: Mutex<State<T>>,
}

/// What [`Requests::gather`] gives back.
#[derive(Debug, PartialEq)]
pub enum Gathered<T> {
    /// Send this: the usable pieces in order (text, and the caller's data),
    /// up to piece `upto`. Call [`Requests::done`] after.
    Request { pieces: Vec<(String, T)>, upto: u64 },
    /// Every piece was junk: nothing to send (they are dropped).
    Nothing,
    /// Newer speech came: give the slot back; the newer piece's turn sends
    /// everything.
    Yielded,
    /// The turn was cancelled while gathering.
    Cancelled,
}

impl<T> Default for Requests<T> {
    fn default() -> Self {
        Self {
            st: Mutex::new(State {
                pieces: Vec::new(),
                next: 1,
                epoch: 0,
                restarts: VecDeque::new(),
                tripped: false,
                sent: None,
                gathering: false,
                hurry: false,
                foreign: false,
                owner_now: false,
                gated: false,
                looked: 0,
                pending_continue: None,
            }),
        }
    }
}

impl<T: Clone + Send + Sync + 'static> Requests<T> {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State<T>> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The detector confirmed speech. With `continuing` (the turn-taking
    /// rule said [`crate::handsfree::OnSpeech::Continue`]), a request sent
    /// and still silent is cancelled to be sent again, unless the thrash
    /// guard holds it. Returns whether a running request was cancelled.
    pub fn speech_started(&self, continuing: bool) -> bool {
        let mut st = self.lock();
        st.epoch += 1;
        st.foreign = false;
        st.owner_now = false;
        st.gated = false;
        st.pending_continue = None;
        if !continuing || st.tripped {
            return false;
        }
        Self::set_aside(&mut st)
    }

    /// [`Self::speech_started`] with the owner's voice gate on: the silent
    /// request sent is set aside only once this speech is known to be (or
    /// may be) the owner's ([`Self::speech_judged`], or its piece's
    /// verdict, [`Self::finish`]); someone else's leaves it running.
    pub fn speech_started_gated(&self, continuing: bool) {
        let mut st = self.lock();
        st.epoch += 1;
        st.foreign = false;
        st.owner_now = false;
        st.gated = true;
        st.pending_continue = None;
        if continuing && !st.tripped && st.sent.as_ref().is_some_and(|s| !s.continued) {
            st.pending_continue = Some(st.epoch);
        }
    }

    fn set_aside(st: &mut State<T>) -> bool {
        match st.sent.as_mut() {
            Some(s) if !s.continued => {
                s.continued = true;
                s.cancel.cancel();
                true
            }
            _ => false,
        }
    }

    /// The early look at the speech being heard should be taken now: a
    /// request is on its way (`ready`: enough voice for it), once per
    /// speech. Returns the speech's epoch, to give back with the verdict.
    pub fn take_look(&self, ready: bool) -> Option<u64> {
        let mut st = self.lock();
        let on_its_way = !st.pieces.is_empty() || st.gathering || st.sent.is_some();
        if !ready || !on_its_way || st.looked == st.epoch {
            return None;
        }
        st.looked = st.epoch;
        Some(st.epoch)
    }

    /// The early look's verdict on the speech of `epoch`: `Some(false)`,
    /// clearly someone else (it holds nothing and continues nothing);
    /// `Some(true)` the owner, `None` unknown (it may be: a silent request
    /// waiting for it is set aside). Returns whether a request was set
    /// aside. A verdict for an older speech is ignored.
    pub fn speech_judged(&self, epoch: u64, owner: Option<bool>) -> bool {
        let mut st = self.lock();
        if st.epoch != epoch {
            return false;
        }
        if owner == Some(false) {
            st.foreign = true;
            st.pending_continue = None;
            return false;
        }
        st.owner_now = owner == Some(true);
        if st.pending_continue.take() == Some(epoch) {
            return Self::set_aside(&mut st);
        }
        false
    }

    /// The piece's transcription, then what it means for a silent request
    /// waiting for this speech's verdict: usable words (the gate let them
    /// through) set it aside, nothing (another voice, junk) leaves it.
    /// Returns whether a request was set aside.
    pub fn finish(&self, piece: NewPiece<T>, heard: Heard<T>) -> bool {
        let usable = heard.is_some();
        let seq = piece.seq;
        piece.finish(heard);
        let mut st = self.lock();
        let epoch = st.pieces.iter().find(|p| p.seq == seq).map(|p| p.epoch);
        if epoch.is_none() || st.pending_continue != epoch {
            return false;
        }
        st.pending_continue = None;
        usable && Self::set_aside(&mut st)
    }

    /// Pieces waiting or a request held or sent: a turn is on its way.
    pub fn busy(&self) -> bool {
        let st = self.lock();
        !st.pieces.is_empty() || st.gathering || st.sent.is_some()
    }

    /// The request being said has not gone to the model yet (or what went
    /// was set aside to go again with more words): pieces being transcribed
    /// or held, a turn gathering them, a request continued.
    pub fn unsent(&self) -> bool {
        Self::unsent_in(&self.lock())
    }

    fn unsent_in(st: &State<T>) -> bool {
        st.gathering
            || st.sent.as_ref().is_some_and(|s| s.continued)
            || st
                .pieces
                .iter()
                .any(|p| st.sent.as_ref().is_none_or(|s| p.seq > s.upto))
    }

    /// The turn holding the slot is the request being said, not an answer:
    /// it gathers the pieces (the hold), or its request was set aside to go
    /// again with more words.
    pub fn held(&self) -> bool {
        let st = self.lock();
        st.gathering || st.sent.as_ref().is_some_and(|s| s.continued)
    }

    /// The user said they have finished (a press while they speak): the
    /// request being said goes as soon as its pieces are transcribed,
    /// without the hold and without waiting for voice being heard. The
    /// caller first hands over the utterance in progress, if any, as a
    /// piece. Returns whether there was a request to send.
    pub fn send_now(&self) -> bool {
        let mut st = self.lock();
        let unsent = Self::unsent_in(&st);
        st.hurry = unsent;
        unsent
    }

    /// The thrash guard holds: requests are not restarted.
    pub fn tripped(&self) -> bool {
        self.lock().tripped
    }

    /// A new piece, ended at `ended`: called by the listener as the
    /// detector gives the utterance, synchronously, so a request being held
    /// sees it at once. Its transcription is given later with
    /// [`NewPiece::finish`], by a task no turn can cancel (a restart never
    /// loses it).
    pub fn announce(&self, ended: Instant) -> NewPiece<T> {
        let (tx, rx) = watch::channel(None);
        let mut st = self.lock();
        let seq = st.next;
        st.next += 1;
        let epoch = st.epoch;
        let foreign = std::mem::take(&mut st.foreign);
        st.pieces.push(Piece {
            seq,
            ended,
            epoch,
            foreign,
            heard: rx,
        });
        NewPiece { seq, tx }
    }

    /// [`announce`](Self::announce) and transcribe on a task of its own.
    pub fn add<F>(&self, ended: Instant, transcribe: F) -> u64
    where
        F: Future<Output = Heard<T>> + Send + 'static,
    {
        let piece = self.announce(ended);
        let seq = piece.seq;
        tokio::spawn(async move { piece.finish(transcribe.await) });
        seq
    }

    /// Forgets one piece (it went elsewhere: the answer to a question on
    /// the stage).
    pub fn forget(&self, seq: u64) {
        let mut st = self.lock();
        st.pieces.retain(|p| p.seq != seq);
        Self::calm_if_empty(&mut st);
    }

    /// Forgets the pieces up to `upto` (a turn could not take the slot, or
    /// a stop command ended them).
    pub fn drop_upto(&self, upto: u64) {
        let mut st = self.lock();
        st.pieces.retain(|p| p.seq > upto);
        Self::calm_if_empty(&mut st);
    }

    /// No piece left: a hurry has nothing to apply to (it must not rush the
    /// next request).
    fn calm_if_empty(st: &mut State<T>) {
        if st.pieces.is_empty() {
            st.hurry = false;
        }
    }

    fn hold(&self) -> Duration {
        if self.tripped() { PATIENT_HOLD } else { GRACE }
    }

    /// Waits for the pieces' transcriptions and the hold, then registers
    /// the request as sent (its `cancel` is what a continuation cancels).
    /// `voice` says whether the detector hears voice now (even before it
    /// confirms speech).
    pub async fn gather(
        &self,
        cancel: &CancellationToken,
        voice: &(dyn Fn() -> bool + Sync),
    ) -> Gathered<T> {
        self.lock().gathering = true;
        let out = self.gather_inner(cancel, voice).await;
        let mut st = self.lock();
        st.gathering = false;
        // A yielding turn hands the hurry to the newer piece's turn.
        if !matches!(out, Gathered::Yielded) {
            st.hurry = false;
        }
        out
    }

    async fn gather_inner(
        &self,
        cancel: &CancellationToken,
        voice: &(dyn Fn() -> bool + Sync),
    ) -> Gathered<T> {
        // This request's own pieces: those announced so far. A turn that
        // cannot take the slot may forget pieces in the shared list, so
        // what is sent is read from this snapshot.
        let (ours, last_seq, last_end, mut epoch_seen) = {
            let st = self.lock();
            let Some(last) = st.pieces.last() else {
                return Gathered::Nothing;
            };
            (
                st.pieces
                    .iter()
                    .map(|p| (p.seq, p.ended, p.heard.clone()))
                    .collect::<Vec<_>>(),
                last.seq,
                last.ended,
                last.epoch,
            )
        };
        for (_, _, w) in &ours {
            let mut w = w.clone();
            tokio::select! {
                _ = cancel.cancelled() => return Gathered::Cancelled,
                r = w.wait_for(Option::is_some) => { let _ = r; }
            }
        }
        let usable_end = ours
            .iter()
            .filter(|(_, _, w)| matches!(*w.borrow(), Some(Some(_))))
            .map(|(_, e, _)| *e)
            .max();
        let Some(usable_end) = usable_end else {
            // Nothing usable of its own (junk, another voice): nothing to
            // send; newer pieces are left to their own turns.
            let mut st = self.lock();
            st.pieces.retain(|p| p.seq > last_seq);
            return Gathered::Nothing;
        };
        // The hold, unless the user asked for the answer now.
        let deadline = last_end + self.hold();
        loop {
            let now = Instant::now();
            if now >= deadline || self.lock().hurry {
                break;
            }
            tokio::select! {
                _ = cancel.cancelled() => return Gathered::Cancelled,
                _ = tokio::time::sleep((deadline - now).min(POLL)) => {}
            }
        }
        // Voice being heard may be the next piece: wait for it to end or be
        // confirmed, unless it is someone else's; never past the bound,
        // counted from the owner's last words (a usable piece, the owner's
        // speech being heard, a newer piece that may be theirs).
        let mut quiet_since: Option<Instant> = None;
        let mut owner_at = usable_end;
        loop {
            if cancel.is_cancelled() {
                return Gathered::Cancelled;
            }
            let speaking_raw = voice();
            let (newer_usable, newer_maybe, foreign_now, owner_known, newer_speech, hurry) = {
                let st = self.lock();
                let mut usable = false;
                let mut maybe = false;
                for p in st.pieces.iter().filter(|p| p.seq > last_seq) {
                    epoch_seen = epoch_seen.max(p.epoch);
                    match p.usable() {
                        Some(true) => usable = true,
                        None if !p.foreign => {
                            maybe = true;
                            owner_at = owner_at.max(p.ended);
                        }
                        _ => {}
                    }
                }
                (
                    usable,
                    maybe,
                    st.foreign,
                    // Someone the gate cannot tell (it is off) counts as the
                    // owner; with it on, only a voice the early look said is.
                    st.owner_now || !st.gated,
                    st.epoch != epoch_seen,
                    st.hurry,
                )
            };
            if newer_usable {
                // The request went on: its turn gathers everything, this
                // one's included.
                return Gathered::Yielded;
            }
            // A hurry sends once what may belong to the request is
            // transcribed (a piece of the owner's yields to its turn).
            if hurry && !newer_maybe {
                break;
            }
            // Someone else's voice holds nothing.
            let speaking = speaking_raw && !foreign_now;
            let newer_speech = newer_speech && !foreign_now;
            if speaking && owner_known {
                owner_at = Instant::now();
            }
            if !speaking && !newer_speech && !newer_maybe {
                break;
            }
            let since = owner_at.elapsed();
            if since >= OWNER_BOUND || usable_end.elapsed() >= HARD_BOUND {
                log::info!(
                    "hands-free: the request goes {:.1} s after the owner's last words although {} (bound)",
                    since.as_secs_f64(),
                    if newer_maybe {
                        "a newer piece is not transcribed yet"
                    } else if speaking {
                        "a voice not known to be the owner's is heard"
                    } else {
                        "speech started"
                    }
                );
                break;
            }
            if newer_speech && !speaking && !newer_maybe {
                // Confirmed speech whose utterance never came (the
                // microphone closed): send what there is.
                let q = *quiet_since.get_or_insert_with(Instant::now);
                if q.elapsed() >= LOST_SPEECH_WAIT {
                    log::info!(
                        "hands-free: speech started but no utterance came; sending what was said"
                    );
                    break;
                }
            } else {
                quiet_since = None;
            }
            tokio::time::sleep(POLL).await;
        }
        let ignored = {
            let st = self.lock();
            st.pieces.iter().filter(|p| p.seq > last_seq).count()
        };
        if ignored > 0 {
            log::info!(
                "hands-free: {ignored} newer piece(s) not the owner's (or not transcribed in time) left out of the request"
            );
        }
        let mut pieces = Vec::new();
        for (_, _, w) in &ours {
            if let Some(Some((text, data))) = w.borrow().clone() {
                pieces.push((text, data));
            }
        }
        let mut st = self.lock();
        st.sent = Some(Sent {
            upto: last_seq,
            cancel: cancel.clone(),
            continued: false,
        });
        Gathered::Request {
            pieces,
            upto: last_seq,
        }
    }

    /// The request sent with [`Gathered::Request`] ended. Returns whether it
    /// was cancelled to go on (then its pieces stay for the next request,
    /// and the caller must leave no trace of it in the history).
    pub fn done(&self, upto: u64, answered: bool) -> bool {
        let mut st = self.lock();
        let continued = st
            .sent
            .take()
            .is_some_and(|s| s.continued && s.upto == upto);
        if continued {
            Self::restarted(&mut st);
        } else {
            st.pieces.retain(|p| p.seq > upto);
            Self::calm_if_empty(&mut st);
            if answered && st.tripped {
                log::info!("hands-free: a request was answered; restarts allowed again");
                st.tripped = false;
                st.restarts.clear();
            }
        }
        continued
    }

    /// A turn gave its slot back to newer speech before sending.
    pub fn yielded(&self) {
        Self::restarted(&mut self.lock());
    }

    fn restarted(st: &mut State<T>) {
        let now = Instant::now();
        st.restarts.push_back(now);
        while st
            .restarts
            .front()
            .is_some_and(|t| now.duration_since(*t) > THRASH_WINDOW)
        {
            st.restarts.pop_front();
        }
        if !st.tripped && st.restarts.len() >= THRASH_RESTARTS {
            st.tripped = true;
            log::info!(
                "hands-free: {} restarts within {} s; waiting for a longer silence and not cancelling sent requests until one is answered",
                st.restarts.len(),
                THRASH_WINDOW.as_secs()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    //! The rule end to end on a paused clock: a listener that says when
    //! speech starts and ends, turns that take one slot, gather and send a
    //! fake model request (which counts what was started, finished and
    //! closed by cancellation), like `assistant::hands_free_turn` does.
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    /// The detector's trailing silence (balanced).
    const TRAILING: Duration = Duration::from_millis(700);
    /// Voice before the detector confirms speech.
    const CONFIRM: Duration = Duration::from_millis(250);

    #[derive(Default)]
    struct Model {
        started: AtomicUsize,
        completed: AtomicUsize,
        /// Requests whose connection was closed by a cancellation.
        closed: AtomicUsize,
        answered: Mutex<Vec<String>>,
    }

    struct Rig {
        r: Arc<Requests<()>>,
        slot: Arc<tokio::sync::Mutex<()>>,
        voice: Arc<AtomicBool>,
        model: Arc<Model>,
        /// How long the model thinks before answering, silently.
        think: Duration,
        /// How long transcribing a piece takes.
        transcribe: Duration,
        /// The turn holding the slot speaks aloud from this point on.
        audible: Arc<AtomicBool>,
        running: Arc<Mutex<Option<CancellationToken>>>,
        turns: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    }

    impl Rig {
        fn new(think_ms: u64, transcribe_ms: u64) -> Arc<Self> {
            Arc::new(Self {
                r: Arc::new(Requests::new()),
                slot: Arc::new(tokio::sync::Mutex::new(())),
                voice: Arc::new(AtomicBool::new(false)),
                model: Arc::new(Model::default()),
                think: Duration::from_millis(think_ms),
                transcribe: Duration::from_millis(transcribe_ms),
                audible: Arc::new(AtomicBool::new(false)),
                running: Arc::new(Mutex::new(None)),
                turns: Mutex::new(Vec::new()),
            })
        }

        /// The user says `text` for `secs`: confirmed after `CONFIRM`,
        /// the utterance given after the trailing silence.
        async fn say(self: &Arc<Self>, text: &str, ms: u64) {
            self.voice.store(true, Ordering::SeqCst);
            tokio::time::sleep(CONFIRM).await;
            // The turn-taking rule (crate::handsfree): continue a silent
            // turn, interrupt an audible one.
            let audible = self.audible.load(Ordering::SeqCst);
            let busy = self.r.busy();
            self.r.speech_started(busy && !audible);
            if audible && let Some(c) = self.running.lock().unwrap().as_ref() {
                c.cancel();
            }
            tokio::time::sleep(Duration::from_millis(ms) - CONFIRM).await;
            // Trailing silence: the detector still holds the utterance.
            tokio::time::sleep(TRAILING).await;
            self.voice.store(false, Ordering::SeqCst);
            let ended = Instant::now();
            let t = self.transcribe;
            let text = text.to_string();
            self.r.add(ended, async move {
                tokio::time::sleep(t).await;
                Some((text, ()))
            });
            let me = self.clone();
            let h = tokio::spawn(async move { me.turn().await });
            self.turns.lock().unwrap().push(h);
        }

        /// The user says `text` for `ms` and presses the voice animation
        /// before the trailing silence: the listener hands the utterance
        /// over at once (the detector's flush), then asks for the answer
        /// now. Returns what `send_now` said.
        async fn say_then_press(self: &Arc<Self>, text: &str, ms: u64) -> bool {
            self.voice.store(true, Ordering::SeqCst);
            tokio::time::sleep(CONFIRM).await;
            let audible = self.audible.load(Ordering::SeqCst);
            let busy = self.r.busy();
            self.r.speech_started(busy && !audible);
            tokio::time::sleep(Duration::from_millis(ms) - CONFIRM).await;
            self.voice.store(false, Ordering::SeqCst);
            let t = self.transcribe;
            let text = text.to_string();
            self.r.add(Instant::now(), async move {
                tokio::time::sleep(t).await;
                Some((text, ()))
            });
            let me = self.clone();
            let h = tokio::spawn(async move { me.turn().await });
            self.turns.lock().unwrap().push(h);
            self.r.send_now()
        }

        /// Speech with the owner's voice gate on: `owner` says whose it
        /// is (someone else's is dropped by its verdict, no words), and
        /// `look` whether the early look at its first half second comes.
        async fn say_gated(self: &Arc<Self>, text: &str, ms: u64, owner: bool, look: bool) {
            self.voice.store(true, Ordering::SeqCst);
            tokio::time::sleep(CONFIRM).await;
            let audible = self.audible.load(Ordering::SeqCst);
            let busy = self.r.busy();
            self.r.speech_started_gated(busy && !audible);
            if audible && let Some(c) = self.running.lock().unwrap().as_ref() {
                c.cancel();
            }
            // Half a second of voice, then about 0.15 s of scoring.
            let rest = Duration::from_millis(ms) - CONFIRM;
            let look_at = Duration::from_millis(400).min(rest);
            tokio::time::sleep(look_at).await;
            if look && let Some(epoch) = self.r.take_look(true) {
                self.r.speech_judged(epoch, Some(owner));
            }
            tokio::time::sleep(rest - look_at).await;
            tokio::time::sleep(TRAILING).await;
            self.voice.store(false, Ordering::SeqCst);
            let piece = self.r.announce(Instant::now());
            let (t, text, r) = (self.transcribe, text.to_string(), self.r.clone());
            tokio::spawn(async move {
                tokio::time::sleep(t).await;
                r.finish(piece, owner.then_some((text, ())));
            });
            let me = self.clone();
            let h = tokio::spawn(async move { me.turn().await });
            self.turns.lock().unwrap().push(h);
        }

        async fn until_started(&self, n: usize) {
            while self.model.started.load(Ordering::SeqCst) < n {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }

        async fn turn(self: Arc<Self>) {
            let _slot = self.slot.clone().lock_owned().await;
            self.audible.store(false, Ordering::SeqCst);
            let cancel = CancellationToken::new();
            *self.running.lock().unwrap() = Some(cancel.clone());
            let voice = self.voice.clone();
            let heard = move || voice.load(Ordering::SeqCst);
            match self.r.gather(&cancel, &heard).await {
                Gathered::Request { pieces, upto } => {
                    let text: Vec<String> = pieces.into_iter().map(|p| p.0).collect();
                    let text = text.join(" ");
                    self.model.started.fetch_add(1, Ordering::SeqCst);
                    let answered = tokio::select! {
                        _ = cancel.cancelled() => {
                            self.model.closed.fetch_add(1, Ordering::SeqCst);
                            false
                        }
                        _ = tokio::time::sleep(self.think) => {
                            self.model.completed.fetch_add(1, Ordering::SeqCst);
                            // Then it speaks: from now on speech interrupts.
                            self.audible.store(true, Ordering::SeqCst);
                            self.model.answered.lock().unwrap().push(text);
                            true
                        }
                    };
                    let continued = self.r.done(upto, answered);
                    assert!(!(answered && continued));
                    if answered {
                        // Speaking for a while (an interruption cancels it).
                        tokio::select! {
                            _ = cancel.cancelled() => {}
                            _ = tokio::time::sleep(Duration::from_secs(3)) => {}
                        }
                        self.audible.store(false, Ordering::SeqCst);
                    }
                }
                Gathered::Yielded => self.r.yielded(),
                Gathered::Nothing | Gathered::Cancelled => {}
            }
            *self.running.lock().unwrap() = None;
        }

        async fn settle(&self) {
            tokio::time::sleep(Duration::from_secs(30)).await;
            let hs: Vec<_> = self.turns.lock().unwrap().drain(..).collect();
            for h in hs {
                h.await.unwrap();
            }
        }

        fn counts(&self) -> (usize, usize, usize) {
            (
                self.model.started.load(Ordering::SeqCst),
                self.model.completed.load(Ordering::SeqCst),
                self.model.closed.load(Ordering::SeqCst),
            )
        }

        fn answered(&self) -> Vec<String> {
            self.model.answered.lock().unwrap().clone()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn one_sentence_waits_only_the_grace() {
        let rig = Rig::new(1000, 300);
        rig.say("Quelle heure est-il ?", 1500).await;
        let ended = Instant::now();
        // Sent at the end of the grace: the transcription (0.3 s) runs
        // inside it, so it adds GRACE - 0.3 s.
        while rig.model.started.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let waited = ended.elapsed();
        assert!(
            waited >= GRACE && waited < GRACE + Duration::from_millis(30),
            "{waited:?}"
        );
        rig.settle().await;
        assert_eq!(rig.answered(), ["Quelle heure est-il ?"]);
        assert_eq!(rig.counts(), (1, 1, 0));
    }

    #[tokio::test(start_paused = true)]
    async fn two_pieces_within_the_grace_are_one_request() {
        let rig = Rig::new(2000, 300);
        rig.say("Crée une voix", 1200).await;
        // The next sentence starts 0.3 s after the utterance was given
        // (1 s of pause with the trailing silence).
        tokio::time::sleep(Duration::from_millis(300)).await;
        rig.say("à partir de la vidéo d'hier.", 2000).await;
        rig.settle().await;
        assert_eq!(
            rig.answered(),
            ["Crée une voix à partir de la vidéo d'hier."]
        );
        // Nothing reached the model before the whole request.
        assert_eq!(rig.counts(), (1, 1, 0));
    }

    #[tokio::test(start_paused = true)]
    async fn a_piece_while_thinking_restarts_the_request_with_every_piece() {
        let rig = Rig::new(3000, 300);
        rig.say("Un", 1000).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        rig.say("deux", 1000).await;
        // Sent after the grace; the third piece comes while it thinks.
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(rig.counts(), (1, 0, 0));
        rig.say("trois.", 1000).await;
        rig.settle().await;
        assert_eq!(rig.answered(), ["Un deux trois."]);
        // The first request was closed, not left running; one answer.
        assert_eq!(rig.counts(), (2, 1, 1));
    }

    #[tokio::test(start_paused = true)]
    async fn a_restart_during_transcription_loses_nothing() {
        // A slow transcription: the second piece comes before the first is
        // written.
        let rig = Rig::new(1000, 2500);
        rig.say("Lis-moi", 800).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        rig.say("le dernier message", 1500).await;
        rig.settle().await;
        assert_eq!(rig.answered(), ["Lis-moi le dernier message"]);
        assert_eq!(rig.counts(), (1, 1, 0));
    }

    #[tokio::test(start_paused = true)]
    async fn speech_over_the_answer_interrupts_it_and_starts_anew() {
        let rig = Rig::new(500, 200);
        rig.say("Raconte une histoire.", 1000).await;
        // Answered after grace + 0.5 s, then it speaks for 3 s.
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert!(rig.audible.load(Ordering::SeqCst));
        rig.say("Stop, autre chose.", 1000).await;
        rig.settle().await;
        // The pieces of the first were answered: the second goes alone.
        assert_eq!(
            rig.answered(),
            ["Raconte une histoire.", "Stop, autre chose."]
        );
        assert_eq!(rig.counts(), (2, 2, 0));
    }

    #[tokio::test(start_paused = true)]
    async fn thrash_stops_restarting_and_waits_longer() {
        // Long thinking: each piece lands while the previous request thinks.
        let rig = Rig::new(4000, 100);
        let mut words = Vec::new();
        for i in 0..6 {
            let w = format!("p{i}");
            words.push(w.clone());
            rig.say(&w, 800).await;
            // 1.2 s of silence: past the grace, so each one is sent.
            tokio::time::sleep(Duration::from_millis(1200)).await;
        }
        rig.settle().await;
        let (started, completed, closed) = rig.counts();
        // Three restarts tripped the guard: then no request was cancelled,
        // the rest waited for the one running and went together.
        assert_eq!(closed, THRASH_RESTARTS, "{:?}", rig.answered());
        assert_eq!(started, completed + closed);
        // Nothing lost: every word answered once, in order.
        let all = rig.answered().join(" ");
        assert_eq!(all, words.join(" "));
        // Answered: restarts are allowed again.
        assert!(!rig.r.tripped());
    }

    #[tokio::test(start_paused = true)]
    async fn a_press_in_the_grace_sends_at_once() {
        let rig = Rig::new(1000, 300);
        rig.say("Quelle heure est-il ?", 1500).await;
        assert!(rig.r.unsent());
        // Someone still talks nearby (voice heard, not confirmed): the hold
        // would wait for it. The press does not.
        rig.voice.store(true, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(100)).await;
        let pressed = Instant::now();
        assert!(rig.r.send_now());
        rig.until_started(1).await;
        // Once transcribed (0.3 s from the utterance's end), within a poll.
        let waited = pressed.elapsed();
        assert!(waited <= Duration::from_millis(240), "{waited:?}");
        rig.voice.store(false, Ordering::SeqCst);
        rig.settle().await;
        assert_eq!(rig.answered(), ["Quelle heure est-il ?"]);
        assert_eq!(rig.counts(), (1, 1, 0));
        // Nothing left to hurry, and the next request waits the grace again.
        assert!(!rig.r.unsent());
        assert!(!rig.r.send_now());
        rig.say("Et demain ?", 1000).await;
        let ended = Instant::now();
        rig.until_started(2).await;
        assert!(ended.elapsed() >= GRACE, "{:?}", ended.elapsed());
        rig.settle().await;
        assert_eq!(rig.counts(), (2, 2, 0));
    }

    #[tokio::test(start_paused = true)]
    async fn a_press_while_speaking_sends_every_piece_in_one_request() {
        let rig = Rig::new(2000, 300);
        rig.say("Crée une voix", 1200).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        // The second piece is cut by the press, before its trailing silence.
        assert!(
            rig.say_then_press("à partir de la vidéo d'hier.", 2000)
                .await
        );
        let pressed = Instant::now();
        rig.until_started(1).await;
        // Its transcription (0.3 s), not the grace nor the trailing silence.
        let waited = pressed.elapsed();
        assert!(
            waited >= Duration::from_millis(300) && waited < GRACE,
            "{waited:?}"
        );
        rig.settle().await;
        assert_eq!(
            rig.answered(),
            ["Crée une voix à partir de la vidéo d'hier."]
        );
        // Exactly one request.
        assert_eq!(rig.counts(), (1, 1, 0));
        assert!(!rig.r.unsent());
    }

    /// Someone else talks on and on in the room, the owner's voice gate
    /// on: their speech, known by its early look, holds nothing; the
    /// owner's request goes after the grace.
    #[tokio::test(start_paused = true)]
    async fn another_voice_heard_does_not_hold_the_request() {
        let rig = Rig::new(1000, 300);
        rig.say_gated("Quelle heure est-il ?", 1200, true, true)
            .await;
        let ended = Instant::now();
        // Another voice starts 0.2 s later and goes on for 8 s.
        tokio::time::sleep(Duration::from_millis(200)).await;
        let me = rig.clone();
        let other = tokio::spawn(async move { me.say_gated("blabla", 8000, false, true).await });
        rig.until_started(1).await;
        // Sent once the other voice was known (its look, 0.65 s into it),
        // not after its 8 s.
        let waited = ended.elapsed();
        assert!(waited < Duration::from_millis(1200), "{waited:?}");
        other.await.unwrap();
        rig.settle().await;
        assert_eq!(rig.answered(), ["Quelle heure est-il ?"]);
        assert_eq!(rig.counts(), (1, 1, 0));
    }

    /// The same chatter whose voice is never judged (the verifier busy):
    /// the request still goes within the bound after the owner's words.
    #[tokio::test(start_paused = true)]
    async fn an_unjudged_voice_holds_the_request_only_up_to_the_bound() {
        let rig = Rig::new(1000, 300);
        rig.say_gated("Quelle heure est-il ?", 1200, true, true)
            .await;
        let ended = Instant::now();
        tokio::time::sleep(Duration::from_millis(200)).await;
        let me = rig.clone();
        let other = tokio::spawn(async move {
            for _ in 0..4 {
                me.say_gated("blabla", 6000, false, false).await;
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
        });
        rig.until_started(1).await;
        let waited = ended.elapsed();
        assert!(
            waited >= OWNER_BOUND && waited < OWNER_BOUND + Duration::from_millis(100),
            "{waited:?}"
        );
        other.await.unwrap();
        rig.settle().await;
        // One request, never restarted by the chatter's pieces.
        assert_eq!(rig.answered(), ["Quelle heure est-il ?"]);
        assert_eq!(rig.counts(), (1, 1, 0));
        assert!(!rig.r.tripped());
    }

    /// The owner going on with a long second sentence still joins it.
    #[tokio::test(start_paused = true)]
    async fn the_owner_going_on_still_joins_the_request() {
        let rig = Rig::new(2000, 300);
        rig.say_gated("Crée une voix", 1200, true, true).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        rig.say_gated(
            "à partir de la vidéo d'hier, celle de la conférence.",
            4000,
            true,
            true,
        )
        .await;
        rig.settle().await;
        assert_eq!(
            rig.answered(),
            ["Crée une voix à partir de la vidéo d'hier, celle de la conférence."]
        );
        assert_eq!(rig.counts(), (1, 1, 0));
    }

    /// A request sent and thinking: another voice does not set it aside;
    /// the owner going on does, once their voice is known.
    #[tokio::test(start_paused = true)]
    async fn only_the_owner_sets_a_silent_request_aside() {
        let rig = Rig::new(4000, 300);
        rig.say_gated("Un", 1000, true, true).await;
        tokio::time::sleep(Duration::from_millis(1000)).await;
        assert_eq!(rig.counts(), (1, 0, 0));
        rig.say_gated("blabla", 1500, false, true).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(rig.counts(), (1, 0, 0), "not set aside by another voice");
        rig.say_gated("deux.", 1000, true, true).await;
        rig.settle().await;
        assert_eq!(rig.answered(), ["Un deux."]);
        assert_eq!(rig.counts(), (2, 1, 1));
    }

    #[test]
    fn nothing_to_send_now_when_nothing_was_said() {
        let r: Requests<()> = Requests::new();
        assert!(!r.unsent() && !r.held());
        assert!(!r.send_now());
    }

    #[test]
    fn an_unfilled_piece_counts_as_nothing_heard() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap();
        rt.block_on(async {
            let r: Requests<()> = Requests::new();
            let p = r.announce(Instant::now());
            drop(p);
            let cancel = CancellationToken::new();
            assert_eq!(r.gather(&cancel, &|| false).await, Gathered::Nothing);
            assert!(!r.busy());
        });
    }
}

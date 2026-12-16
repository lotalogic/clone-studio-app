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

//! Speaking the assistant's answers.
//!
//! The text streams in; [`SentenceSplitter`] cuts it into sentences, and
//! [`SpeechQueue`] speaks them in order with the assistant's voice through
//! a [`Speaker`] (the app: the engine and the speakers). It generates the
//! next sentence while the previous one plays, so with a fast voice (ZONOS3
//! generates 10 s of speech in under a second) speech starts after the
//! first sentence instead of after the whole answer. With a slow voice
//! (OmniVoice while the local LLM is loaded, which swaps models) the agent
//! queues the whole answer at the end instead (`stream_sentences: false`).
//!
//! The speak-once rule lives in the agent loop: see `agent.rs`.

use async_trait::async_trait;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

/// One generated sentence, ready to play.
#[derive(Debug, Clone, PartialEq)]
pub struct Utterance {
    pub wav: PathBuf,
    pub text: String,
    pub duration_secs: f64,
    pub generate_secs: f64,
}

/// The assistant's mouth.
#[async_trait]
pub trait Speaker: Send + Sync {
    /// Generates `text` with `voice_id` (not added to the user's generated
    /// list: these are the assistant's own words).
    async fn synthesize(&self, voice_id: &str, text: &str) -> Result<Utterance, String>;
    /// Plays it; resolves when playback has ended or was stopped.
    async fn play(&self, u: &Utterance) -> Result<(), String>;
    /// Stops what the assistant is saying, at once.
    async fn stop(&self);
}

/// Cuts streamed text into sentences worth speaking on their own.
#[derive(Debug, Default)]
pub struct SentenceSplitter {
    buf: String,
    /// A piece was given already: only the first one may end at a clause.
    gave: bool,
}

/// A first sentence shorter than this waits for the next one ("Oui." alone
/// would cost a generation for little).
const MIN_SENTENCE_CHARS: usize = 12;

/// The first piece of an answer may end at a clause (a comma, a colon, a
/// dash) once it is this long: speech then starts after a short generation
/// instead of a whole long first sentence (a non-streaming voice generates
/// the full piece before its first sound, about 4 s per 100 characters
/// with Qwen3-TTS on audio.cpp, Vulkan, RX 5700 XT), and the rest is
/// generated while it plays.
const FIRST_CLAUSE_MIN_CHARS: usize = 24;

/// A first sentence this short or shorter is not cut at a clause: the gain
/// would be small and the cut audible.
const FIRST_CLAUSE_IF_LONGER_THAN: usize = 60;

impl SentenceSplitter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds streamed text; returns the sentences it completed.
    pub fn push(&mut self, delta: &str) -> Vec<String> {
        self.buf.push_str(delta);
        let mut out = Vec::new();
        while let Some(end) = self.boundary() {
            let sentence: String = self.buf[..end].trim().to_string();
            self.buf = self.buf[end..].to_string();
            if !sentence.is_empty() {
                self.gave = true;
                out.push(sentence);
            }
        }
        out
    }

    /// The rest, at the end of the text.
    pub fn finish(&mut self) -> Option<String> {
        let rest = std::mem::take(&mut self.buf).trim().to_string();
        (!rest.is_empty()).then_some(rest)
    }

    /// Byte index just past a sentence end followed by whitespace (so "3.5"
    /// and "M." inside a word do not cut), or a line break.
    fn boundary(&self) -> Option<usize> {
        let sentence = self.sentence_end();
        if self.gave {
            return sentence;
        }
        // The first piece: a clause end when the sentence is long, or not
        // ended yet and already long.
        let upto = sentence.unwrap_or(self.buf.len());
        if self.buf[..upto].trim().chars().count() > FIRST_CLAUSE_IF_LONGER_THAN
            && let Some(c) = self.clause_end(upto)
        {
            return Some(c);
        }
        sentence
    }

    /// Byte index just past the first sentence end of the buffer.
    fn sentence_end(&self) -> Option<usize> {
        let mut chars = self.buf.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            let next = chars.peek().map(|(_, n)| *n);
            let end = match c {
                '\n' => Some(i + 1),
                '.' | '!' | '?' | '…' | ';' => match next {
                    Some(n) if n.is_whitespace() => Some(i + c.len_utf8()),
                    _ => None,
                },
                // Full-width ends need no space after them.
                '。' | '！' | '？' | '；' => Some(i + c.len_utf8()),
                _ => None,
            };
            if let Some(e) = end
                && self.buf[..e].trim().chars().count() >= MIN_SENTENCE_CHARS
            {
                return Some(e);
            }
        }
        None
    }

    /// Byte index just past the first clause end before `limit` that leaves
    /// at least [`FIRST_CLAUSE_MIN_CHARS`] before it and a tail worth its
    /// own piece after it.
    fn clause_end(&self, limit: usize) -> Option<usize> {
        let mut chars = self.buf[..limit].char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            let next = chars.peek().map(|(_, n)| *n);
            let end = match c {
                ',' | ':' | '—' | '–' => match next {
                    Some(n) if n.is_whitespace() => Some(i + c.len_utf8()),
                    _ => None,
                },
                '，' | '、' | '：' => Some(i + c.len_utf8()),
                _ => None,
            };
            if let Some(e) = end
                && self.buf[..e].trim().chars().count() >= FIRST_CLAUSE_MIN_CHARS
                && self.buf[e..limit].trim().chars().count() >= MIN_SENTENCE_CHARS
            {
                return Some(e);
            }
        }
        None
    }
}

/// What a TTS should read: markdown marks and emojis removed (the prompt
/// asks for plain text; models slip). `None` when nothing speakable is left.
pub fn speakable(text: &str) -> Option<String> {
    let cleaned: String = text
        .chars()
        .filter(|c| !matches!(c, '*' | '#' | '`' | '_' | '~' | '>' | '|'))
        .filter(|c| !is_emoji(*c))
        .collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    cleaned
        .chars()
        .any(char::is_alphanumeric)
        .then_some(cleaned)
}

fn is_emoji(c: char) -> bool {
    matches!(c as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0xFE0F | 0x200D)
}

/// Totals of one turn's speech. `SpeechTimings` in api.ts.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechStats {
    pub sentences: u32,
    /// Generation time, summed.
    pub generate_secs: f64,
    /// Audio played, summed.
    pub audio_secs: f64,
    /// From the first sentence queued to its playback start.
    pub first_audio_secs: Option<f64>,
    /// Sentences that could not be generated (skipped; the rest still
    /// plays).
    pub errors: Vec<String>,
    /// The first sentence that was generated but could not be played (the
    /// audio output failed to start...): the answer was not heard. The next
    /// sentences are still tried.
    pub playback_error: Option<String>,
    /// What was actually said aloud, in order: for the history of a turn
    /// cut short (the rest was never heard). Not part of api.ts.
    #[serde(skip)]
    pub heard: Vec<Heard>,
}

/// A sentence that started playing.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    /// The caller's tag (see [`SpeechQueue::say_tagged`]).
    pub tag: u64,
    /// The words heard: all of them, or those before the cut followed by
    /// "…" when playback was stopped mid-sentence.
    pub text: String,
    pub complete: bool,
}

/// The words of `text` heard when playback stopped after `played` of
/// `duration` seconds: rounded down, so a word is never claimed said that
/// was not (speech has no fixed pace; this errs on the side of less).
pub fn heard_part(text: &str, played: f64, duration: f64) -> Heard {
    let words: Vec<&str> = text.split_whitespace().collect();
    let fraction = if duration > 0.0 {
        (played / duration).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let keep = (words.len() as f64 * fraction).floor() as usize;
    let mut cut = words[..keep].join(" ");
    if keep < words.len() {
        cut.push('…');
    }
    Heard {
        tag: 0,
        text: cut,
        complete: keep == words.len(),
    }
}

/// Time playback takes to start that is not speech (device start-up): not
/// counted as heard.
const PLAY_START_SECS: f64 = 0.05;

enum Cmd {
    Say(String, u64),
    /// Resolves once everything queued before it has played.
    Drain(oneshot::Sender<()>),
}

/// Speaks queued sentences in order, generating the next while one plays.
pub struct SpeechQueue {
    tx: mpsc::UnboundedSender<Cmd>,
    task: tokio::task::JoinHandle<SpeechStats>,
    stop: CancellationToken,
}

/// A second way to queue and wait on a [`SpeechQueue`], for code that runs
/// beside the turn (the MCP hook of a delegated agent). It does not keep the
/// queue alive: once [`SpeechQueue::finish`] ran, it does nothing.
#[derive(Clone)]
pub struct SpeechHandle {
    tx: mpsc::WeakUnboundedSender<Cmd>,
}

impl SpeechHandle {
    /// As [`SpeechQueue::say`].
    pub fn say(&self, text: &str) {
        if let (Some(t), Some(tx)) = (speakable(text), self.tx.upgrade()) {
            let _ = tx.send(Cmd::Say(t, 0));
        }
    }

    /// As [`SpeechQueue::drain`]; returns at once once the queue is gone.
    pub async fn drain(&self) {
        let (tx, rx) = oneshot::channel();
        let sent = self
            .tx
            .upgrade()
            .is_some_and(|s| s.send(Cmd::Drain(tx)).is_ok());
        if sent {
            let _ = rx.await;
        }
    }
}

/// Called when the queue starts and stops speaking (for the status).
pub type SpeakingFn = Arc<dyn Fn(bool) + Send + Sync>;

impl SpeechQueue {
    pub fn start(speaker: Arc<dyn Speaker>, voice_id: String, on_speaking: SpeakingFn) -> Self {
        Self::start_with_stop(speaker, voice_id, on_speaking, CancellationToken::new())
    }

    /// [`start`](Self::start), stopped by `stop` too: give it the turn's
    /// token (a child of it), so a cancelled turn stops the queue at the very
    /// moment it is cancelled, before the next sentence can start playing.
    pub fn start_with_stop(
        speaker: Arc<dyn Speaker>,
        voice_id: String,
        on_speaking: SpeakingFn,
        stop: CancellationToken,
    ) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let task = tokio::spawn(run(speaker, voice_id, rx, stop.clone(), on_speaking));
        Self { tx, task, stop }
    }

    /// Queues a sentence (ignored if nothing speakable is in it).
    pub fn say(&self, text: &str) {
        self.say_tagged(text, 0);
    }

    /// Queues a sentence with a tag that comes back in
    /// [`SpeechStats::heard`] (the agent tags each sentence with the
    /// message it belongs to).
    pub fn say_tagged(&self, text: &str, tag: u64) {
        if let Some(t) = speakable(text) {
            let _ = self.tx.send(Cmd::Say(t, tag));
        }
    }

    /// Waits until everything queued so far has been spoken.
    pub async fn drain(&self) {
        let (tx, rx) = oneshot::channel();
        if self.tx.send(Cmd::Drain(tx)).is_ok() {
            let _ = rx.await;
        }
    }

    /// A handle that queues and waits without owning the queue.
    pub fn handle(&self) -> SpeechHandle {
        SpeechHandle {
            tx: self.tx.downgrade(),
        }
    }

    /// A handle that stops the queue, usable after [`SpeechQueue::finish`]
    /// took it.
    pub fn stopper(&self) -> CancellationToken {
        self.stop.clone()
    }

    /// Stops at once: the current sentence is cut, the rest dropped.
    pub fn stop(&self) {
        self.stop.cancel();
    }

    /// Lets the queue finish what it has, then returns the totals.
    pub async fn finish(self) -> SpeechStats {
        drop(self.tx);
        self.task.await.unwrap_or_default()
    }
}

async fn synth(
    speaker: Arc<dyn Speaker>,
    voice: String,
    text: String,
    tag: u64,
) -> (u64, Result<Utterance, String>) {
    (tag, speaker.synthesize(&voice, &text).await)
}

async fn run(
    speaker: Arc<dyn Speaker>,
    voice: String,
    mut rx: mpsc::UnboundedReceiver<Cmd>,
    stop: CancellationToken,
    on_speaking: SpeakingFn,
) -> SpeechStats {
    let mut stats = SpeechStats::default();
    let mut first_queued: Option<Instant> = None;
    // The next sentence's generation, started while the current one plays.
    type Synth = (u64, Result<Utterance, String>);
    let mut pending: Option<tokio::task::JoinHandle<Synth>> = None;
    let mut drains: Vec<oneshot::Sender<()>> = Vec::new();
    let mut closed = false;
    let mut speaking = false;
    loop {
        if stop.is_cancelled() {
            break;
        }
        let next = match pending.take() {
            Some(h) => Some(h),
            None if closed => None,
            None => {
                // Idle: everything queued has played.
                for d in drains.drain(..) {
                    let _ = d.send(());
                }
                if speaking {
                    speaking = false;
                    on_speaking(false);
                }
                let cmd = tokio::select! {
                    _ = stop.cancelled() => break,
                    c = rx.recv() => c,
                };
                match cmd {
                    None => {
                        closed = true;
                        None
                    }
                    Some(Cmd::Drain(d)) => {
                        let _ = d.send(());
                        continue;
                    }
                    Some(Cmd::Say(t, tag)) => {
                        first_queued.get_or_insert_with(Instant::now);
                        Some(tokio::spawn(synth(speaker.clone(), voice.clone(), t, tag)))
                    }
                }
            }
        };
        let Some(mut handle) = next else { break };
        let (tag, utterance) = tokio::select! {
            _ = stop.cancelled() => { handle.abort(); break }
            r = &mut handle => r.unwrap_or_else(|e| (0, Err(e.to_string()))),
        };
        let u = match utterance {
            Ok(u) => u,
            Err(e) => {
                log::warn!("assistant speech: a sentence could not be generated: {e}");
                stats.errors.push(e);
                continue;
            }
        };
        stats.sentences += 1;
        stats.generate_secs += u.generate_secs;
        stats.audio_secs += u.duration_secs;
        if let Some(t) = first_queued
            && stats.first_audio_secs.is_none()
        {
            stats.first_audio_secs = Some(t.elapsed().as_secs_f64());
        }
        if !speaking {
            speaking = true;
            on_speaking(true);
        }
        let play_started = Instant::now();
        let play = speaker.play(&u);
        tokio::pin!(play);
        // While it plays: take the next commands, start the next generation.
        let played = loop {
            tokio::select! {
                _ = stop.cancelled() => break Err("stopped".to_string()),
                r = &mut play => break r,
                c = rx.recv(), if pending.is_none() && !closed => match c {
                    None => closed = true,
                    Some(Cmd::Drain(d)) => drains.push(d),
                    Some(Cmd::Say(t, tag)) => {
                        pending = Some(tokio::spawn(synth(speaker.clone(), voice.clone(), t, tag)));
                    }
                },
            }
        };
        // Heard: all of it if it played to its end, else the part before
        // the cut (stopped by the queue, or by the speaker itself).
        let elapsed = (play_started.elapsed().as_secs_f64() - PLAY_START_SECS).max(0.0);
        // A playback that returned well before its end was stopped too (the
        // app's own stop may win the race against the queue's).
        let stopped = stop.is_cancelled();
        if played.is_ok() || stopped {
            let mut h = if !stopped && elapsed + 0.1 >= u.duration_secs {
                Heard {
                    tag,
                    text: u.text.clone(),
                    complete: true,
                }
            } else {
                heard_part(&u.text, elapsed, u.duration_secs)
            };
            h.tag = tag;
            if !h.text.is_empty() && h.text != "…" {
                stats.heard.push(h);
            }
        }
        if let Err(e) = played {
            if stop.is_cancelled() {
                break;
            }
            log::warn!("assistant speech: a sentence could not be played: {e}");
            stats.playback_error.get_or_insert(e);
        }
        // Drains queued while playing wait for the sentences before them;
        // with nothing pending they are released at the top of the loop.
    }
    if let Some(h) = pending {
        h.abort();
    }
    if stop.is_cancelled() {
        speaker.stop().await;
    }
    for d in drains {
        let _ = d.send(());
    }
    if speaking {
        on_speaking(false);
    }
    stats
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    #[test]
    fn splits_sentences() {
        let mut s = SentenceSplitter::new();
        let mut out = Vec::new();
        for d in [
            "Bonjour",
            " ! Il est 3.5",
            " fois plus rapide. Voi",
            "là",
            ".",
        ] {
            out.extend(s.push(d));
        }
        // "Bonjour !" is too short alone: it waits for the next sentence.
        assert_eq!(out, ["Bonjour ! Il est 3.5 fois plus rapide."]);
        assert_eq!(s.finish().as_deref(), Some("Voilà."));
        let mut s = SentenceSplitter::new();
        assert_eq!(
            s.push("Première ligne assez longue\nSuite"),
            ["Première ligne assez longue"]
        );
        assert_eq!(s.finish().as_deref(), Some("Suite"));
    }

    #[test]
    fn a_long_first_sentence_is_cut_at_a_clause() {
        let mut s = SentenceSplitter::new();
        let mut out = Vec::new();
        for d in [
            "Le modèle de reconnaissance vocale en cours, ",
            "c'est Whisper large-v3 French distil dec16. ",
            "Il est installé, il marche bien sur cette machine. Fin",
        ] {
            out.extend(s.push(d));
        }
        // Only the first piece ends at a clause; the next ones at sentences.
        assert_eq!(
            out,
            [
                "Le modèle de reconnaissance vocale en cours,",
                "c'est Whisper large-v3 French distil dec16.",
                "Il est installé, il marche bien sur cette machine.",
            ]
        );
        assert_eq!(s.finish().as_deref(), Some("Fin"));
        // A short first sentence is not cut.
        let mut s = SentenceSplitter::new();
        assert_eq!(
            s.push("Oui, c'est fait, Whisper est actif. "),
            ["Oui, c'est fait, Whisper est actif."]
        );
        // Full-width punctuation needs no space.
        let mut s = SentenceSplitter::new();
        assert_eq!(
            s.push("现在使用的语音识别模型是专门为法语优化的版本。好"),
            ["现在使用的语音识别模型是专门为法语优化的版本。"]
        );
    }

    #[test]
    fn speakable_text() {
        assert_eq!(speakable("**Bonjour** 👋 !").as_deref(), Some("Bonjour !"));
        assert_eq!(speakable("# Titre\n- point"), Some("Titre - point".into()));
        assert_eq!(speakable(" ... "), None);
    }

    #[derive(Default)]
    struct FakeSpeaker {
        log: Mutex<Vec<String>>,
        stopped: Mutex<bool>,
    }

    #[async_trait]
    impl Speaker for FakeSpeaker {
        async fn synthesize(&self, voice: &str, text: &str) -> Result<Utterance, String> {
            self.log.lock().unwrap().push(format!("gen {text}"));
            tokio::time::sleep(Duration::from_millis(20)).await;
            if text.contains("FAIL") {
                return Err("boom".into());
            }
            Ok(Utterance {
                wav: PathBuf::from(format!("/{voice}")),
                text: text.into(),
                duration_secs: 1.0,
                generate_secs: 0.02,
            })
        }

        async fn play(&self, u: &Utterance) -> Result<(), String> {
            if u.text.contains("MUTE") {
                return Err("audio output failed to start".into());
            }
            self.log.lock().unwrap().push(format!("play {}", u.text));
            tokio::time::sleep(Duration::from_millis(60)).await;
            self.log.lock().unwrap().push(format!("end {}", u.text));
            Ok(())
        }

        async fn stop(&self) {
            *self.stopped.lock().unwrap() = true;
        }
    }

    #[tokio::test]
    async fn speaks_in_order_and_pipelines_generation() {
        let sp = Arc::new(FakeSpeaker::default());
        let flags = Arc::new(Mutex::new(Vec::new()));
        let f2 = flags.clone();
        let q = SpeechQueue::start(
            sp.clone(),
            "v".into(),
            Arc::new(move |b| f2.lock().unwrap().push(b)),
        );
        q.say("One sentence.");
        q.say("FAIL here.");
        q.say("Two sentence.");
        q.drain().await;
        let stats = q.finish().await;
        let log = sp.log.lock().unwrap().clone();
        let pos = |s: &str| log.iter().position(|l| l == s).unwrap();
        assert!(
            pos("gen Two sentence.") < pos("end One sentence.")
                || pos("gen FAIL here.") < pos("end One sentence."),
            "the next sentence is generated while one plays: {log:?}"
        );
        assert!(pos("end One sentence.") < pos("play Two sentence."));
        assert_eq!(stats.sentences, 2);
        assert_eq!(stats.errors, ["boom"]);
        assert_eq!(stats.playback_error, None);
        assert!(stats.first_audio_secs.is_some());
        assert_eq!(flags.lock().unwrap().first(), Some(&true));
        assert_eq!(flags.lock().unwrap().last(), Some(&false));
    }

    #[tokio::test]
    async fn a_failed_playback_is_reported_apart() {
        let sp = Arc::new(FakeSpeaker::default());
        let q = SpeechQueue::start(sp.clone(), "v".into(), Arc::new(|_| {}));
        q.say("MUTE one sentence.");
        q.say("Then another one.");
        let stats = q.finish().await;
        assert_eq!(
            stats.playback_error.as_deref(),
            Some("audio output failed to start")
        );
        assert!(stats.errors.is_empty(), "generation did not fail");
        assert_eq!(stats.sentences, 2);
        let v = serde_json::to_value(&stats).unwrap();
        assert_eq!(v["playbackError"], "audio output failed to start");
    }

    #[tokio::test]
    async fn stop_cuts_speech() {
        let sp = Arc::new(FakeSpeaker::default());
        let q = SpeechQueue::start(sp.clone(), "v".into(), Arc::new(|_| {}));
        q.say("First sentence.");
        q.say("Second sentence.");
        tokio::time::sleep(Duration::from_millis(40)).await;
        q.stop();
        let stats = q.finish().await;
        assert!(*sp.stopped.lock().unwrap());
        assert!(stats.sentences <= 1);
        assert!(
            !sp.log
                .lock()
                .unwrap()
                .iter()
                .any(|l| l == "play Second sentence.")
        );
    }
}

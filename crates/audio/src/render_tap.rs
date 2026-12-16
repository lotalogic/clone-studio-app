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

//! A copy of what the app plays, for the echo canceller: the output
//! callback writes each block it sends to the device (mono, at the device
//! rate) with the time its first sample reaches the speaker; the hands-free
//! listener reads them on its own thread.
//!
//! Single producer (the one output stream: a new playback drops the old
//! stream before building its own), single consumer (the listener). The
//! producer side never blocks, locks or allocates: fixed rings of atomics,
//! and a block that does not fit is dropped and counted. Nothing is written
//! while no consumer has enabled the tap, so it costs one atomic load per
//! callback when hands-free is off.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Samples the ring holds: about 2.7 s at 48 kHz, far more than the
/// listener lets pile up (it drains every 20 ms).
const SAMPLE_CAPACITY: usize = 1 << 17;
/// Blocks the ring holds (an output callback is one block, ~10 ms).
const BLOCK_CAPACITY: usize = 512;

/// One output callback's worth of what was played.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderBlock {
    /// Mono, at `sample_rate`.
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    /// When `samples[0]` is expected to reach the speaker.
    pub at: Instant,
    /// The playback it belongs to: blocks of one stream follow each other
    /// without a gap; a new stream starts anywhere.
    pub stream: u64,
}

/// See the module documentation. Shared behind an `Arc`.
pub struct RenderTap {
    enabled: AtomicBool,
    epoch: Instant,
    samples: Box<[AtomicU32]>,
    /// Per block: start (sample counter), `len << 32 | rate`, nanoseconds
    /// since `epoch`, stream.
    blocks: Box<[[AtomicU64; 4]]>,
    /// Counters, never wrapped back: index = counter % capacity.
    s_write: AtomicUsize,
    s_read: AtomicUsize,
    b_write: AtomicUsize,
    b_read: AtomicUsize,
    dropped: AtomicU64,
}

impl std::fmt::Debug for RenderTap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderTap")
            .field("enabled", &self.enabled.load(Ordering::Relaxed))
            .field("dropped", &self.dropped.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl Default for RenderTap {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderTap {
    pub fn new() -> Self {
        Self::with_capacity(SAMPLE_CAPACITY, BLOCK_CAPACITY)
    }

    fn with_capacity(samples: usize, blocks: usize) -> Self {
        Self {
            enabled: AtomicBool::new(false),
            epoch: Instant::now(),
            samples: (0..samples).map(|_| AtomicU32::new(0)).collect(),
            blocks: (0..blocks)
                .map(|_| std::array::from_fn(|_| AtomicU64::new(0)))
                .collect(),
            s_write: AtomicUsize::new(0),
            s_read: AtomicUsize::new(0),
            b_write: AtomicUsize::new(0),
            b_read: AtomicUsize::new(0),
            dropped: AtomicU64::new(0),
        }
    }

    /// Consumer: start or stop receiving. Enabling drops whatever was left
    /// from before.
    pub fn set_enabled(&self, on: bool) {
        if on {
            self.s_read
                .store(self.s_write.load(Ordering::Acquire), Ordering::Release);
            self.b_read
                .store(self.b_write.load(Ordering::Acquire), Ordering::Release);
        }
        self.enabled.store(on, Ordering::Release);
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    /// Blocks dropped because the consumer fell behind.
    pub fn dropped_blocks(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Producer: a writer for one block of at most `frames` samples, or
    /// `None` when disabled. Never blocks.
    pub(crate) fn writer(&self, frames: usize) -> Option<TapWriter<'_>> {
        if !self.is_enabled() {
            return None;
        }
        let w = self.s_write.load(Ordering::Relaxed);
        let free = self.samples.len() - (w - self.s_read.load(Ordering::Acquire));
        let blocks_free = self.blocks.len()
            - (self.b_write.load(Ordering::Relaxed) - self.b_read.load(Ordering::Acquire));
        let fits = frames <= free && blocks_free > 0;
        if !fits {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        Some(TapWriter {
            tap: self,
            start: w,
            len: 0,
            max: if fits { frames } else { 0 },
        })
    }

    /// Consumer: appends the blocks written since the last call.
    pub fn drain(&self, out: &mut Vec<RenderBlock>) {
        let end = self.b_write.load(Ordering::Acquire);
        let mut b = self.b_read.load(Ordering::Relaxed);
        let mut s_read = self.s_read.load(Ordering::Relaxed);
        while b < end {
            let slot = &self.blocks[b % self.blocks.len()];
            let start = slot[0].load(Ordering::Relaxed) as usize;
            let len_rate = slot[1].load(Ordering::Relaxed);
            let nanos = slot[2].load(Ordering::Relaxed);
            let stream = slot[3].load(Ordering::Relaxed);
            let len = (len_rate >> 32) as usize;
            let samples = (start..start + len)
                .map(|i| {
                    f32::from_bits(self.samples[i % self.samples.len()].load(Ordering::Relaxed))
                })
                .collect();
            out.push(RenderBlock {
                samples,
                sample_rate: len_rate as u32,
                at: self.epoch + Duration::from_nanos(nanos),
                stream,
            });
            s_read = start + len;
            b += 1;
        }
        self.s_read.store(
            s_read.max(self.s_read.load(Ordering::Relaxed)),
            Ordering::Release,
        );
        self.b_read.store(b, Ordering::Release);
    }
}

/// One block being written by the output callback.
pub(crate) struct TapWriter<'a> {
    tap: &'a RenderTap,
    start: usize,
    len: usize,
    /// 0 when the block does not fit: everything is dropped.
    max: usize,
}

impl TapWriter<'_> {
    #[inline]
    pub(crate) fn push(&mut self, v: f32) {
        if self.len < self.max {
            let i = (self.start + self.len) % self.tap.samples.len();
            self.tap.samples[i].store(v.to_bits(), Ordering::Relaxed);
            self.len += 1;
        }
    }

    /// Publishes the block: `at` is when its first sample plays, `stream`
    /// the playback it belongs to.
    pub(crate) fn commit(self, sample_rate: u32, at: Instant, stream: u64) {
        if self.len == 0 {
            return;
        }
        let tap = self.tap;
        let b = tap.b_write.load(Ordering::Relaxed);
        let slot = &tap.blocks[b % tap.blocks.len()];
        let nanos = at.saturating_duration_since(tap.epoch).as_nanos() as u64;
        slot[0].store(self.start as u64, Ordering::Relaxed);
        slot[1].store(
            ((self.len as u64) << 32) | u64::from(sample_rate),
            Ordering::Relaxed,
        );
        slot[2].store(nanos, Ordering::Relaxed);
        slot[3].store(stream, Ordering::Relaxed);
        tap.s_write.store(self.start + self.len, Ordering::Release);
        tap.b_write.store(b + 1, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn write(tap: &RenderTap, values: &[f32], rate: u32, at: Instant) -> bool {
        match tap.writer(values.len()) {
            None => false,
            Some(mut w) => {
                for &v in values {
                    w.push(v);
                }
                w.commit(rate, at, 7);
                true
            }
        }
    }

    #[test]
    fn disabled_writes_nothing_and_enabling_drops_the_past() {
        let tap = RenderTap::new();
        let t0 = Instant::now();
        assert!(!write(&tap, &[1.0; 10], 48_000, t0));
        tap.set_enabled(true);
        assert!(write(&tap, &[1.0, 2.0], 48_000, t0));
        assert!(write(&tap, &[3.0], 44_100, t0 + Duration::from_millis(5)));
        let mut out = Vec::new();
        tap.drain(&mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].samples, [1.0, 2.0]);
        assert_eq!(out[0].sample_rate, 48_000);
        assert_eq!(out[1].samples, [3.0]);
        assert_eq!(out[1].sample_rate, 44_100);
        assert_eq!(out[1].stream, 7);
        let dt = out[1].at.duration_since(out[0].at);
        assert!((dt.as_secs_f64() - 0.005).abs() < 1e-6, "{dt:?}");
        // Written, then disabled and enabled again: dropped.
        assert!(write(&tap, &[4.0], 48_000, t0));
        tap.set_enabled(false);
        tap.set_enabled(true);
        out.clear();
        tap.drain(&mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn a_full_ring_drops_blocks_instead_of_blocking() {
        let tap = RenderTap::with_capacity(16, 4);
        tap.set_enabled(true);
        let t = Instant::now();
        for i in 0..10 {
            write(&tap, &[i as f32; 5], 48_000, t);
        }
        // Three blocks of 5 fit in 16 samples.
        assert_eq!(tap.dropped_blocks(), 7);
        let mut out = Vec::new();
        tap.drain(&mut out);
        let firsts: Vec<f32> = out.iter().map(|b| b.samples[0]).collect();
        assert_eq!(firsts, [0.0, 1.0, 2.0]);
        // Room again after the drain, and the ring wraps.
        for i in 0..6 {
            assert!(write(&tap, &[10.0 + i as f32; 5], 48_000, t));
            out.clear();
            tap.drain(&mut out);
            assert_eq!(out[0].samples, [10.0 + i as f32; 5]);
        }
    }

    #[test]
    fn concurrent_producer_and_consumer_keep_order() {
        let tap = Arc::new(RenderTap::with_capacity(1024, 64));
        tap.set_enabled(true);
        let p = tap.clone();
        let t = Instant::now();
        let producer = std::thread::spawn(move || {
            let mut n = 0u32;
            for _ in 0..2000 {
                if let Some(mut w) = p.writer(37) {
                    for _ in 0..37 {
                        w.push(n as f32);
                        n += 1;
                    }
                    w.commit(48_000, t, 1);
                }
            }
        });
        let mut got = Vec::new();
        let mut out = Vec::new();
        while !producer.is_finished() || !out.is_empty() {
            out.clear();
            tap.drain(&mut out);
            for b in &out {
                got.extend_from_slice(&b.samples);
            }
        }
        producer.join().unwrap();
        out.clear();
        tap.drain(&mut out);
        for b in &out {
            got.extend_from_slice(&b.samples);
        }
        // Dropped blocks leave gaps, never reorder or tear a block.
        assert!(got.windows(2).all(|w| w[1] > w[0]));
        assert_eq!(got.len() % 37, 0);
        assert_eq!(
            got.len() as u64 / 37 + tap.dropped_blocks(),
            2000,
            "every block is delivered or counted"
        );
    }
}

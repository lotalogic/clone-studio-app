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

//! Platform check of what the engine relies on, without saving anything:
//! device names, ids and the default flag (listed twice, to see they are
//! stable), each device's native format, every input opened by its id, one
//! second of the default microphone with its capture timestamps, every input
//! probed as the device fallback probes a chosen microphone, and a quiet
//! 0.5 s tone with the host's playback timestamps and when the engine says
//! it ended.
//!
//! `cargo run -p cs-audio --example device_probe [-- --no-sound]`

use std::sync::mpsc;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cs_audio::{AudioEngine, Clip, ListenEvent, PlaybackEnd};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let no_sound = std::env::args().any(|a| a == "--no-sound");
    let host = cpal::default_host();
    println!("Host: {:?}", host.id());

    let inputs = cs_audio::list_input_devices()?;
    let outputs = cs_audio::list_output_devices()?;
    for (label, list) in [("Inputs", &inputs), ("Outputs", &outputs)] {
        println!("{label}:");
        for d in list {
            println!(
                "  {} {:50} {}",
                if d.is_default { "*" } else { " " },
                d.name,
                d.id
            );
        }
    }
    // Every playback resolves its device by listing (one per sentence).
    let t = Instant::now();
    let again = (
        cs_audio::list_input_devices()?,
        cs_audio::list_output_devices()?,
    );
    println!(
        "Second listing identical: {} (both lists in {:.1} ms)",
        again.0 == inputs && again.1 == outputs,
        t.elapsed().as_secs_f64() * 1e3
    );
    for (label, list) in [("input", &inputs), ("output", &outputs)] {
        let n = list.iter().filter(|d| d.is_default).count();
        println!("Defaults flagged among {label}s: {n}");
    }

    println!("\nNative formats (default configs):");
    for d in host.input_devices()? {
        let name = d.description().map(|x| x.name().to_string());
        match d.default_input_config() {
            Ok(c) => println!(
                "  in  {:50} {:?} {} Hz x{}",
                name.unwrap_or_default(),
                c.sample_format(),
                c.sample_rate(),
                c.channels()
            ),
            Err(e) => println!("  in  {:50} error: {e}", name.unwrap_or_default()),
        }
    }
    for d in host.output_devices()? {
        let name = d.description().map(|x| x.name().to_string());
        match d.default_output_config() {
            Ok(c) => println!(
                "  out {:50} {:?} {} Hz x{}",
                name.unwrap_or_default(),
                c.sample_format(),
                c.sample_rate(),
                c.channels()
            ),
            Err(e) => println!("  out {:50} error: {e}", name.unwrap_or_default()),
        }
    }

    let engine = AudioEngine::new()?;
    println!("\nOpening every input by its id:");
    for d in &inputs {
        let r = engine.start_monitor(Some(&d.id), |_| {});
        println!(
            "  {:50} {}",
            d.name,
            match &r {
                Ok(()) => "ok".to_string(),
                Err(e) => format!("error: {e}"),
            }
        );
        let _ = engine.stop_monitor();
    }

    // What the fallback's return check (`cs_audio::probe_input`) sees on
    // each input: a working microphone is called back with audio above
    // digital silence; a headset switched off or gone idle is not.
    println!(
        "\nProbing every input ({} s each, as the fallback does):",
        cs_audio::PROBE_SECS
    );
    for d in &inputs {
        match cs_audio::probe_input(&d.id, cs_audio::PROBE_SECS) {
            Ok(p) => println!(
                "  {:50} {} callbacks, {} frames, peak {:.1} dBFS: {}",
                d.name,
                p.callbacks,
                p.frames,
                20.0 * p.peak.max(1e-12).log10(),
                if p.alive() { "alive" } else { "silent" }
            ),
            Err(e) => println!("  {:50} error: {e}", d.name),
        }
    }

    println!("\nListening 1 s on the default input:");
    let (tx, rx) = mpsc::channel();
    engine.start_listening(None, |_| {}, tx)?;
    let t0 = Instant::now();
    let mut rate = 0;
    let mut chunks: Vec<(usize, Instant, Instant)> = Vec::new();
    let mut peak = 0.0f32;
    while t0.elapsed() < Duration::from_secs(1) {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(ListenEvent::Started { sample_rate, .. }) => rate = sample_rate,
            Ok(ListenEvent::Samples { samples, captured }) => {
                peak = samples.iter().fold(peak, |m, s| m.max(s.abs()));
                chunks.push((samples.len(), captured, Instant::now()));
            }
            Ok(other) => println!("  event {other:?}"),
            Err(_) => {}
        }
    }
    engine.stop_listening()?;
    let total: usize = chunks.iter().map(|c| c.0).sum();
    println!(
        "  rate {rate} Hz, {} chunks, {total} samples, peak {peak:e} ({:.1} dBFS)",
        chunks.len(),
        cs_audio::amplitude_to_db(peak)
    );
    if peak == 0.0 {
        println!(
            "  WARNING: digital silence. On Windows this usually means microphone access \
             is off for desktop apps (Settings > Privacy & security > Microphone)."
        );
    }
    if chunks.len() > 2 {
        let ages: Vec<f64> = chunks
            .iter()
            .map(|(_, cap, got)| got.duration_since(*cap).as_secs_f64() * 1e3)
            .collect();
        let monotonic = chunks.windows(2).all(|w| w[1].1 >= w[0].1);
        // Capture-clock drift against the sample count over the second.
        let (first, last) = (chunks[0].1, chunks[chunks.len() - 1].1);
        let by_clock = last.duration_since(first).as_secs_f64();
        let by_samples = (total - chunks[chunks.len() - 1].0) as f64 / f64::from(rate.max(1));
        println!(
            "  capture stamp age at delivery: min {:.1} ms, max {:.1} ms; monotonic {monotonic}; \
             stamps span {:.4} s for {:.4} s of samples",
            ages.iter().cloned().fold(f64::MAX, f64::min),
            ages.iter().cloned().fold(0.0, f64::max),
            by_clock,
            by_samples
        );
    }

    if no_sound {
        return Ok(());
    }

    println!("\nRaw host output timestamps (0.3 s of silence on the default output):");
    if let Some(dev) = host.default_output_device() {
        let cfg = dev.default_output_config()?;
        let (ttx, trx) = mpsc::channel();
        let stream = dev.build_output_stream::<f32, _, _>(
            cfg.config(),
            move |out: &mut [f32], info: &cpal::OutputCallbackInfo| {
                out.fill(0.0);
                let ts = info.timestamp();
                let _ = ttx.send((
                    out.len(),
                    ts.playback.duration_since(ts.callback),
                    Instant::now(),
                ));
            },
            |e| eprintln!("stream error: {e}"),
            None,
        );
        match stream {
            Ok(s) => {
                s.play()?;
                std::thread::sleep(Duration::from_millis(300));
                drop(s);
                let calls: Vec<_> = trx.try_iter().collect();
                let lat: Vec<f64> = calls.iter().map(|c| c.1.as_secs_f64() * 1e3).collect();
                println!(
                    "  {} callbacks, buffers {:?} samples, playback-callback {:.1} to {:.1} ms",
                    calls.len(),
                    calls.iter().map(|c| c.0).take(4).collect::<Vec<_>>(),
                    lat.iter().cloned().fold(f64::MAX, f64::min),
                    lat.iter().cloned().fold(0.0, f64::max)
                );
                println!(
                    "  first callbacks' latency: {:?} ms",
                    lat.iter()
                        .take(6)
                        .map(|l| (l * 10.0).round() / 10.0)
                        .collect::<Vec<_>>()
                );
            }
            Err(e) => println!("  f32 stream refused ({e}); the engine converts formats"),
        }
    }

    println!("\nA quiet 440 Hz tone, 0.5 s at -30 dBFS, through the engine:");
    let rate = 48_000u32;
    let tone: Vec<f32> = (0..rate / 2)
        .map(|i| 0.03 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / rate as f32).sin())
        .collect();
    let (stx, srx) = mpsc::channel();
    let (dtx, drx) = mpsc::channel();
    let called = Instant::now();
    engine.play_tracked(
        None,
        Clip::new(tone, rate),
        move |at| {
            let _ = stx.send(at);
        },
        move |end: PlaybackEnd| {
            let _ = dtx.send((end, Instant::now()));
        },
    )?;
    let starts = srx.recv_timeout(Duration::from_secs(3))?;
    let (end, ended) = drx.recv_timeout(Duration::from_secs(5))?;
    println!(
        "  first sample expected at the speaker {:.1} ms after play(); ended {end:?} \
         {:.1} ms after play() ({:.1} ms after the expected last sample)",
        starts.saturating_duration_since(called).as_secs_f64() * 1e3,
        ended.duration_since(called).as_secs_f64() * 1e3,
        ended
            .saturating_duration_since(starts + Duration::from_millis(500))
            .as_secs_f64()
            * 1e3
    );

    println!("\nLoopback: the tone at -20 dBFS while listening (needs speakers the mic hears):");
    let (ltx, lrx) = mpsc::channel();
    engine.start_listening(None, |_| {}, ltx)?;
    std::thread::sleep(Duration::from_millis(300));
    let tone: Vec<f32> = (0..rate / 2)
        .map(|i| 0.1 * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / rate as f32).sin())
        .collect();
    let (stx, srx) = mpsc::channel();
    let (dtx, drx) = mpsc::channel();
    engine.play_tracked(
        None,
        Clip::new(tone, rate),
        move |at| {
            let _ = stx.send(at);
        },
        move |_| {
            let _ = dtx.send(());
        },
    )?;
    let plays_at = srx.recv_timeout(Duration::from_secs(3))?;
    drx.recv_timeout(Duration::from_secs(5))?;
    std::thread::sleep(Duration::from_millis(200));
    engine.stop_listening()?;
    let mut mic_rate = 48_000u32;
    let mut blocks: Vec<(Instant, Vec<f32>)> = Vec::new();
    for ev in lrx.try_iter() {
        match ev {
            ListenEvent::Started { sample_rate, .. } => mic_rate = sample_rate,
            ListenEvent::Samples { samples, captured } => blocks.push((captured, samples)),
            _ => {}
        }
    }
    // 1 kHz power per 5 ms window, by Goertzel, with each window's time.
    let win = (mic_rate / 200) as usize;
    let mut power: Vec<(Instant, f64)> = Vec::new();
    for (cap, s) in &blocks {
        for (k, w) in s.chunks_exact(win).enumerate() {
            let coeff = 2.0 * (2.0 * std::f64::consts::PI * 1000.0 / f64::from(mic_rate)).cos();
            let (mut s1, mut s2) = (0.0f64, 0.0f64);
            for &x in w {
                let s0 = f64::from(x) + coeff * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let p = s1 * s1 + s2 * s2 - coeff * s1 * s2;
            let t = *cap + Duration::from_secs_f64((k * win) as f64 / f64::from(mic_rate));
            power.push((t, p));
        }
    }
    let before: Vec<f64> = power
        .iter()
        .filter(|(t, _)| *t < plays_at)
        .map(|(_, p)| *p)
        .collect();
    let floor = before.iter().cloned().fold(0.0, f64::max).max(1e-12);
    match power
        .iter()
        .find(|(t, p)| *t >= plays_at && *p > floor * 100.0)
    {
        Some((t, p)) => println!(
            "  tone heard {:.1} ms after the expected first sample ({:.0} dB over the floor)",
            t.duration_since(plays_at).as_secs_f64() * 1e3,
            10.0 * (p / floor).log10()
        ),
        None => println!("  the microphone did not hear the tone"),
    }
    Ok(())
}

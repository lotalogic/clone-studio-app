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

//! Hardware check: lists devices, shows a VU meter for 3 s, records 3 s,
//! plays the recording back, then plays the test tone.
//!
//! `cargo run -p cs-audio --example audio_check [-- <input-id> [<output-id>]]`

use std::io::Write;
use std::sync::mpsc;
use std::time::Duration;

use cs_audio::{AudioEngine, Level, MIN_DB};

fn meter(prefix: &str, l: Level) {
    let width = 40usize;
    let fill = (((l.rms_db - MIN_DB) / -MIN_DB) * width as f32).round() as usize;
    let peak = (((l.peak_db - MIN_DB) / -MIN_DB) * width as f32).round() as usize;
    let bar: String = (0..width)
        .map(|i| {
            if i < fill {
                '#'
            } else if i + 1 == peak.max(1) {
                '|'
            } else {
                ' '
            }
        })
        .collect();
    print!(
        "\r{prefix} [{bar}] rms {:6.1} dB  peak {:6.1} dB {}",
        l.rms_db,
        l.peak_db,
        if l.clipped { "CLIP" } else { "    " }
    );
    let _ = std::io::stdout().flush();
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let input = args.next();
    let output = args.next();

    println!("Input devices:");
    for d in cs_audio::list_input_devices()? {
        println!(
            "  {} {:40} id={}",
            if d.is_default { "*" } else { " " },
            d.name,
            d.id
        );
    }
    println!("Output devices:");
    for d in cs_audio::list_output_devices()? {
        println!(
            "  {} {:40} id={}",
            if d.is_default { "*" } else { " " },
            d.name,
            d.id
        );
    }

    let engine = AudioEngine::new()?;

    println!("\nMonitoring the microphone for 3 s...");
    let (ltx, lrx) = mpsc::channel();
    engine.start_monitor(input.as_deref(), move |l| {
        meter("monitor", l);
        let _ = ltx.send(l);
    })?;
    std::thread::sleep(Duration::from_secs(3));
    engine.stop_monitor()?;
    let levels: Vec<Level> = lrx.try_iter().collect();
    let loudest = levels.iter().map(|l| l.peak_db).fold(MIN_DB, f32::max);
    println!(
        "\n{} levels received ({:.1}/s), loudest peak {loudest:.1} dBFS",
        levels.len(),
        levels.len() as f32 / 3.0
    );

    println!("\nRecording 3 s: say something...");
    let (ctx, crx) = mpsc::channel();
    engine.start_recording(
        input.as_deref(),
        3.0,
        |l| meter("record ", l),
        move |clip| {
            let _ = ctx.send(clip);
        },
    )?;
    let clip = crx.recv_timeout(Duration::from_secs(10))?;
    let peak = clip.samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    println!(
        "\nRecorded {:.2} s at {} Hz, peak {:.1} dBFS",
        clip.duration_secs(),
        clip.sample_rate,
        cs_audio::amplitude_to_db(peak)
    );
    if peak < 1e-4 {
        println!(
            "WARNING: the recording is silent. On macOS this usually means the terminal \
             has no microphone permission (System Settings > Privacy & Security > Microphone)."
        );
    }
    let path = std::env::temp_dir().join("cs-audio-check.wav");
    clip.save_wav(&path)?;
    println!("Saved to {}", path.display());

    let play = |label: &str, clip: cs_audio::Clip| -> Result<(), Box<dyn std::error::Error>> {
        println!("Playing {label} ({:.2} s)...", clip.duration_secs());
        let (dtx, drx) = mpsc::channel();
        let started = std::time::Instant::now();
        engine.play(output.as_deref(), clip, move || {
            let _ = dtx.send(());
        })?;
        drx.recv_timeout(Duration::from_secs(15))?;
        println!("  done after {:.2} s", started.elapsed().as_secs_f32());
        Ok(())
    };
    play("the recording", clip)?;
    play("the test tone", cs_audio::test_tone())?;
    Ok(())
}

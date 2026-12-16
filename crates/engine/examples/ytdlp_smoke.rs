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

//! yt-dlp through the engine's own path, on a data root of your choice
//! (never the app's): found on the machine, or the pinned release
//! downloaded into `<root>/bin` (checksum verified), its version, then one
//! short range of a YouTube video imported (probe, one audio format, the
//! range decoded to mono). Nothing is played.
//!
//! ```sh
//! cargo run -p cs-engine --example ytdlp_smoke -- <data root> [<url> [<start> <end>]]
//! ```
//!
//! Default video: Big Buck Bunny (Blender Foundation, CC BY 3.0), 10 to 14 s.

use cs_engine::{CancellationToken, MediaImporter, MediaOptions};
use std::path::PathBuf;
use std::time::Instant;

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let Some(root) = a.first().map(PathBuf::from) else {
        eprintln!("usage: ytdlp_smoke <data root> [<url> [<start> <end>]]");
        std::process::exit(2);
    };
    let url = a
        .get(1)
        .cloned()
        .unwrap_or_else(|| "https://www.youtube.com/watch?v=aqz-KE-bpKQ".into());
    let start: f64 = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(10.0);
    let end: f64 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(14.0);
    let media = MediaImporter::new(&root, MediaOptions::default());
    let cancel = CancellationToken::new();
    let t = Instant::now();
    let yt = media
        .find_or_install_yt_dlp(&|p| println!("  {p:?}"), &cancel)
        .await
        .expect("yt-dlp");
    println!(
        "yt-dlp at {} in {:.1} s",
        yt.display(),
        t.elapsed().as_secs_f64()
    );
    let mut cmd = std::process::Command::new(&yt);
    cmd.arg("--version");
    let out = cmd.output().expect("run yt-dlp --version");
    println!(
        "--version: {} (exit {})",
        String::from_utf8_lossy(&out.stdout).trim(),
        out.status
    );
    let t = Instant::now();
    let got = media
        .import_range(
            &url,
            start,
            end,
            &|p| println!("  {:?} {:?}", p.stage, p.message),
            &cancel,
        )
        .await
        .expect("import");
    let peak = got.samples.iter().fold(0f32, |m, v| m.max(v.abs()));
    println!(
        "imported {:.2} s at {} Hz of {:?} ({}, video {:.0} s, format {}, file {} bytes, downloaded {}) in {:.1} s, peak {peak:.2}",
        got.samples.len() as f64 / f64::from(got.sample_rate),
        got.sample_rate,
        got.title,
        got.key,
        got.video_duration_secs,
        got.format,
        got.file_bytes,
        got.downloaded,
        t.elapsed().as_secs_f64(),
    );
}

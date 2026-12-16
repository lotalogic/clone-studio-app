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

//! Probes, decodes and measures audio files as `clone_voice`'s voice-note
//! choice does (`probe_media`, `decode_range`, `note_quality::measure`).
//! Read-only. `cargo run -p cs-engine --example note_check -- a.ogg b.ogg`

fn main() {
    for p in std::env::args().skip(1) {
        let path = std::path::Path::new(&p);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match cs_engine::media::probe_audio_file(path) {
            Ok(i) => println!("{name}: probe_audio_file ok {:.1} s", i.duration_secs),
            Err(e) => println!("{name}: probe_audio_file FAILED {e}"),
        }
        match cs_engine::media::probe_media(path) {
            Ok(i) => println!("{name}: probe ok {i:?}"),
            Err(e) => println!("{name}: probe FAILED {e}"),
        }
        match cs_engine::media::decode_range(path, 0.0, 60.0) {
            Ok(d) => println!(
                "{name}: decode ok {:.1} s at {} Hz; {:?}",
                d.duration_secs(),
                d.sample_rate,
                cs_engine::note_quality::measure(&d.samples, d.sample_rate)
            ),
            Err(e) => println!("{name}: decode FAILED {e}"),
        }
    }
}

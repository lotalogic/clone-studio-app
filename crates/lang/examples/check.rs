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

//! Checks a folder of language files without rebuilding the app:
//! `cargo run -p cs-lang --example check -- crates/lang/files [code…]`
//! prints the errors (and, for the codes given, the warnings; with
//! `LIST_MISSING=1`, every key they lack).

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().unwrap_or_else(|| "crates/lang/files".into());
    let codes: Vec<String> = args.collect();
    let r = cs_lang::check_dir(std::path::Path::new(&dir));
    for w in &r.warnings {
        if codes.iter().any(|c| w.starts_with(&format!("{c} "))) {
            println!("warning: {w}");
        }
    }
    if std::env::var_os("LIST_MISSING").is_some() {
        for (c, k) in &r.missing {
            if codes.contains(c) {
                println!("missing: {c} {k}");
            }
        }
    }
    for e in &r.errors {
        println!("error: {e}");
    }
    println!("{} error(s)", r.errors.len());
    if !r.errors.is_empty() {
        std::process::exit(1);
    }
}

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

//! Prints what the engine reads of this machine (memory, graphics adapter),
//! its fingerprint and the local language model that suits it. Read-only.
//!
//! ```sh
//! cargo run -p cs-engine --example hardware_probe
//! ```

use cs_engine::hardware::{Hardware, recommended_llm};

fn main() {
    let hw = Hardware::probe();
    println!("{hw:#?}");
    println!("fingerprint: {}", hw.fingerprint());
    println!("local model suited: {}", recommended_llm(&hw).id);
}

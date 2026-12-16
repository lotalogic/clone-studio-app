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

//! The speaker models this build offers: CAM++, the model chosen by the
//! speaker trial (`~/Dev/speaker-trial/RESULTS.md`, see [`campplus`]).
//! Without it installed, the "owner's voice only" gate is inactive and
//! everything else works (enrolment records and keeps the phrases; their
//! embeddings are computed once the model is installed).
//!
//! To add another model, add one file here, `<id>.rs`, with:
//! - `pub static SPEC: SpeakerModelSpec` (id, name, a pinned `revision`,
//!   `dim`, its files as [`SpeakerFile`](super::SpeakerFile)s: HTTPS URL at
//!   a pinned commit or release, size, SHA-256; licence; memory with its
//!   source, as in `facts.rs`; the decision [`Policy`](super::decide::Policy)
//!   its own trial measured);
//! - a type implementing [`SpeakerVerifier`](super::SpeakerVerifier)
//!   (mono 16 kHz samples in, `dim` floats out, CPU, blocking), made by
//!   `SPEC.load(dir)` from its files under `models/speaker/<id>/`;
//!
//! then add `pub mod <id>;` and `&<id>::SPEC` to [`ALL`] below. A profile
//! enrolled with another model is re-embedded from the kept phrases.

pub mod campplus;

use super::SpeakerModelSpec;

/// In order of preference: the first one is used.
pub static ALL: &[&SpeakerModelSpec] = &[&campplus::SPEC];

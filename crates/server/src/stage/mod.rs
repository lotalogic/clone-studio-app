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

//! The stage: the assistant's interface in a browser page the host drives
//! (`docs/stage.md`). The host pushes scenes built from a fixed catalogue
//! of blocks and receives the user's events over a WebSocket on 127.0.0.1.
//!
//! - [`protocol`]: the messages and nodes, as on the wire.
//! - [`scene`]: the catalogue and the checks of a model's scene, events and
//!   patches.
//! - [`session`]: the current scene and `rev`, presence (and the press on
//!   it, `host-presence`), pages, the pending `ui_ask`, approval cards,
//!   host-bound blocks.
//! - [`approvals`]: the trusted approval cards and what an answer needs.
//! - [`server`]: HTTP and WebSocket, with their checks.
//! - [`files`]: the page's files.
//! - [`browser`]: opening the page in an app-mode browser window.
//! - [`StageWindow`]: what the tools need to open and close that window.
//!
//! **Trust.** Model scenes are untrusted, always: [`scene::parse_scene`]
//! never marks a node trusted and refuses the marker, `host-` ids and
//! unknown props. Trusted nodes exist only in approval cards, built by the
//! host's code, outside the scene. Consent and approvals are decided in
//! [`approvals`] from events on those cards; nothing from a model, a spoken
//! answer or a `custom` iframe reaches them.

pub mod approvals;
pub mod browser;
#[cfg(debug_assertions)]
pub mod dev;
pub mod files;
pub mod install_scene;
pub mod paste;
pub mod protocol;
pub mod scene;
pub mod server;
pub mod session;

pub use approvals::{Approval, ApprovalHost, Consent, Decision};
pub use files::StaticFiles;
pub use protocol::{
    Activity, AudioSource, BrainBadge, IGNORED_ACTION_ID, IgnoredOffer, MODELS_ACTION_ID,
    ModelCard, ModelCardKind, Node, PresenceState, PresenceStyle, PressAction, Role, ServerMsg,
    Tone,
};
pub use server::{BadAncestor, Framing, StageServer, StageStartError, page_url, start};
pub use session::{
    Answer, Ask, AskError, INSTALL_UPDATE_EVERY, IgnoredHost, LinkHost, ModelsHandler, PasteHost,
    PresenceHost, Stage,
};

/// The browser window of the stage, as the host drives it ("affiche-toi",
/// "cache-toi").
#[async_trait::async_trait]
pub trait StageWindow: Send + Sync + 'static {
    /// Opens the stage, or brings it to the front if it is open. Returns
    /// what happened, in plain words.
    async fn open(&self) -> crate::ApiResult<String>;
    async fn close(&self) -> crate::ApiResult<String>;
}

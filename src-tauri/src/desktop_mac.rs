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

//! macOS side of `desktop.rs`: Finder windows through AppleScript, running
//! applications through AppKit in JXA. No input is interpreted as code: the
//! scripts are constants and every value is an argument.
use super::{Kind, Opened, Row};
use cs_lang::mt;
use cs_server::{ApiError, ApiResult};
use std::path::Path;
use std::process::Command;

pub const FILE_MANAGER: &str = "Finder";
pub fn description() -> String {
    mt!(desktop::mac::DESCRIPTION)
}

const FINDER: &str = include_str!("finder.applescript");
const DESKTOP: &str = include_str!("desktop.js");

fn script(language: &str, source: &str, args: &[&str]) -> ApiResult<String> {
    let out = Command::new("/usr/bin/osascript")
        .args(["-l", language, "-e", source, "--"])
        .args(args)
        .output()
        .map_err(|_| ApiError::failed(mt!(desktop::mac::NO_AUTOMATION)))?;
    if !out.status.success() {
        return Err(ApiError::failed(if source == FINDER {
            mt!(desktop::mac::FINDER_FAILED)
        } else {
            mt!(desktop::mac::DESKTOP_FAILED)
        }));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

pub fn open_folder(path: &Path) -> ApiResult<Opened> {
    let handle = script(
        "AppleScript",
        FINDER,
        &[
            "open",
            path.to_str()
                .ok_or_else(|| ApiError::invalid("Invalid folder path."))?,
        ],
    )?;
    let (instance, id) = handle
        .rsplit_once('/')
        .and_then(|(i, n)| Some((i, n.parse().ok()?)))
        .filter(|(i, _)| !i.is_empty())
        .ok_or_else(|| ApiError::failed(mt!(desktop::mac::NO_WINDOW_ID)))?;
    Ok(Opened {
        instance: instance.into(),
        id,
    })
}

pub fn close_folder(instance: &str, id: u64, _path: &Path) -> ApiResult<String> {
    script("AppleScript", FINDER, &["close", instance, &id.to_string()])
}

pub fn list(kind: Kind) -> ApiResult<Vec<Row>> {
    let kind = match kind {
        Kind::Apps => "apps",
        Kind::Windows => "windows",
    };
    let text = script("JavaScript", DESKTOP, &[kind])?;
    serde_json::from_str(&text).map_err(|_| ApiError::failed(mt!(desktop::mac::LIST_FAILED)))
}

pub fn focus(key: &str) -> ApiResult<()> {
    script("JavaScript", DESKTOP, &["focus", key]).map(drop)
}

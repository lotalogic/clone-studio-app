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

//! The clipboard's text, read natively for a workflow step's Paste button
//! when the stage page could not read it itself (its web clipboard API
//! refused or unavailable in the frame). Called only on that click; the
//! text is never logged nor sent to a model.

/// The general pasteboard's plain text (`None`: none, or not readable on
/// this platform).
#[cfg(target_os = "macos")]
pub fn text() -> Option<String> {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
    let board = NSPasteboard::generalPasteboard();
    // SAFETY: an AppKit constant, initialised by the framework before any
    // code of the app runs.
    let kind = unsafe { NSPasteboardTypeString };
    board.stringForType(kind).map(|s| s.to_string())
}

/// No native read is wired on this platform: the page's own clipboard API
/// is the only path (or the keyboard's paste).
#[cfg(not(target_os = "macos"))]
pub fn text() -> Option<String> {
    None
}

/// `readClipboardText` in api.ts: the New voice link field's Paste button
/// when the webview's own clipboard API is refused.
#[tauri::command]
pub async fn read_clipboard_text() -> Option<String> {
    tauri::async_runtime::spawn_blocking(text)
        .await
        .ok()
        .flatten()
}

/// The system clipboard as the sign-in step's code watch reads it
/// (`cs_agent::cli::code_watch`): a change counter that does not touch the
/// content, and the text of a change unless the system marks it as not to
/// be monitored. Windows and macOS; elsewhere there is no counter and
/// nothing is ever read (X11 has no counter without a selection-owner
/// event loop, and a Wayland compositor gives the clipboard to the
/// focused window only).
pub struct SystemClipboard;

#[cfg(windows)]
impl cs_agent::cli::code_watch::ClipboardSource for SystemClipboard {
    fn change(&self) -> Option<u64> {
        // SAFETY: no argument, no state of ours; zero when the window
        // station gives no access.
        let n = unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() };
        (n != 0).then_some(u64::from(n))
    }

    fn read(&self) -> cs_agent::cli::code_watch::Clip {
        use cs_agent::cli::code_watch::{Clip, MAX_CLIP_CHARS};
        use windows::Win32::Foundation::{HANDLE, HGLOBAL};
        use windows::Win32::System::DataExchange::{
            CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
            RegisterClipboardFormatW,
        };
        use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
        use windows::core::w;
        /// `CF_UNICODETEXT`.
        const UNICODE_TEXT: u32 = 13;
        // SAFETY: the clipboard is opened for this thread and closed on
        // every path below; a handle it returns is owned by the system
        // and only read, inside its locked size, while it is open.
        unsafe {
            if OpenClipboard(None).is_err() {
                return Clip::Other;
            }
            // The formats password managers and the system set on what
            // must not be monitored or kept in the clipboard's history.
            let excluded =
                RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
            let history = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
            let dword = |format: u32| -> Option<u32> {
                let h: HANDLE = GetClipboardData(format).ok()?;
                let mem = HGLOBAL(h.0);
                if GlobalSize(mem) < 4 {
                    return None;
                }
                let p = GlobalLock(mem).cast::<u32>();
                if p.is_null() {
                    return None;
                }
                let v = p.read_unaligned();
                let _ = GlobalUnlock(mem);
                Some(v)
            };
            let concealed = (excluded != 0 && IsClipboardFormatAvailable(excluded).is_ok())
                || (history != 0
                    && IsClipboardFormatAvailable(history).is_ok()
                    && dword(history) == Some(0));
            let clip = if concealed {
                Clip::Concealed
            } else {
                match GetClipboardData(UNICODE_TEXT) {
                    Ok(h) => {
                        let mem = HGLOBAL(h.0);
                        let units = GlobalSize(mem) / 2;
                        let p = GlobalLock(mem).cast::<u16>();
                        if p.is_null() {
                            Clip::Other
                        } else {
                            let all = std::slice::from_raw_parts(p, units);
                            let end = all.iter().position(|u| *u == 0).unwrap_or(units);
                            // A longer text is no code: not copied out.
                            let clip = if end > MAX_CLIP_CHARS {
                                Clip::Other
                            } else {
                                String::from_utf16(&all[..end]).map_or(Clip::Other, Clip::Text)
                            };
                            let _ = GlobalUnlock(mem);
                            clip
                        }
                    }
                    Err(_) => Clip::Other,
                }
            };
            let _ = CloseClipboard();
            clip
        }
    }
}

#[cfg(target_os = "macos")]
impl cs_agent::cli::code_watch::ClipboardSource for SystemClipboard {
    fn change(&self) -> Option<u64> {
        let n = objc2_app_kit::NSPasteboard::generalPasteboard().changeCount();
        u64::try_from(n).ok()
    }

    fn read(&self) -> cs_agent::cli::code_watch::Clip {
        use cs_agent::cli::code_watch::{Clip, MAX_CLIP_CHARS};
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
        use objc2_foundation::NSString;
        let board = NSPasteboard::generalPasteboard();
        // The types password managers declare on what must not be
        // monitored (nspasteboard.org).
        for marker in [
            "org.nspasteboard.ConcealedType",
            "org.nspasteboard.TransientType",
        ] {
            if board.dataForType(&NSString::from_str(marker)).is_some() {
                return Clip::Concealed;
            }
        }
        // SAFETY: an AppKit constant, initialised by the framework before
        // any code of the app runs.
        let kind = unsafe { NSPasteboardTypeString };
        match board.stringForType(kind).map(|s| s.to_string()) {
            Some(text) if text.chars().count() <= MAX_CLIP_CHARS => Clip::Text(text),
            _ => Clip::Other,
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
impl cs_agent::cli::code_watch::ClipboardSource for SystemClipboard {
    fn change(&self) -> Option<u64> {
        None
    }

    fn read(&self) -> cs_agent::cli::code_watch::Clip {
        cs_agent::cli::code_watch::Clip::Other
    }
}

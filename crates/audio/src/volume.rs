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

//! Master level of the OS default output. Always read back the actual level.
use std::io::{Error, Result};

pub fn output(percent: Option<u8>) -> Result<u8> {
    if percent.is_some_and(|p| p > 100) {
        return Err(Error::other("Volume must be between 0 and 100%."));
    }
    platform(percent)
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn run(cmd: &str, args: &[&str]) -> Result<String> {
    let out = std::process::Command::new(cmd).args(args).output()?;
    if !out.status.success() {
        return Err(Error::other(format!(
            "{cmd}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().into())
}

#[cfg(target_os = "macos")]
fn platform(percent: Option<u8>) -> Result<u8> {
    let mut args = Vec::new();
    let set;
    if let Some(n) = percent {
        set = format!("set volume output volume {n}");
        args.extend(["-e", &set]);
    }
    args.extend(["-e", "output volume of (get volume settings)"]);
    run("/usr/bin/osascript", &args)?
        .parse::<u8>()
        .ok()
        .filter(|v| *v <= 100)
        .ok_or_else(|| Error::other("This output does not expose a system volume control."))
}

#[cfg(target_os = "linux")]
fn platform(percent: Option<u8>) -> Result<u8> {
    const SINK: &str = "@DEFAULT_AUDIO_SINK@";
    let current = run("wpctl", &["get-volume", SINK]);
    if matches!(&current,Err(e) if e.kind()==std::io::ErrorKind::NotFound) {
        if let Some(n) = percent {
            run(
                "pactl",
                &["set-sink-volume", "@DEFAULT_SINK@", &format!("{n}%")],
            )?;
        }
        let raw = run("pactl", &["get-sink-volume", "@DEFAULT_SINK@"])?;
        return raw
            .split_whitespace()
            .find_map(|s| s.strip_suffix('%')?.parse::<u8>().ok())
            .filter(|p| *p <= 100)
            .ok_or_else(|| Error::other("System volume is outside the supported 0–100% range."));
    }
    let mut raw = current?;
    if let Some(n) = percent {
        run("wpctl", &["set-volume", SINK, &format!("{n}%")])?;
        raw = run("wpctl", &["get-volume", SINK])?;
    }
    raw.split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<f32>().ok())
        .filter(|n| (0.0..=1.0).contains(n))
        .map(|n| (n * 100.).round() as u8)
        .ok_or_else(|| Error::other("System volume is outside the supported 0–100% range."))
}

/// Windows: the default render endpoint's `IAudioEndpointVolume`.
///
/// Mute: the level read is the slider's, muted or not, as macOS's
/// `output volume of (get volume settings)` reports it. Setting a level
/// above 0 also unmutes, as dragging the Windows volume slider does: someone
/// who asks for 40 % expects to hear 40 %. Setting 0 leaves the mute alone.
#[cfg(windows)]
fn platform(percent: Option<u8>) -> Result<u8> {
    use windows::Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        Media::Audio::{
            Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia,
            eRender,
        },
        System::Com::{
            CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
        },
    };
    // SAFETY: plain COM calls on this thread. CoInitializeEx's S_OK and
    // S_FALSE both take a reference that CoUninitialize must release, so
    // exactly those are balanced. RPC_E_CHANGED_MODE means the thread already
    // lives in a single-threaded apartment (a UI thread, say): COM is usable
    // there, nothing was taken, nothing is released. The interfaces are
    // dropped (released) inside the closure, before CoUninitialize.
    unsafe {
        let init = CoInitializeEx(None, COINIT_MULTITHREADED);
        let balance = if init == RPC_E_CHANGED_MODE {
            false
        } else {
            init.ok().map_err(Error::other)?;
            true
        };
        let result = (|| -> windows::core::Result<u8> {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            if let Some(n) = percent {
                volume.SetMasterVolumeLevelScalar(f32::from(n) / 100., std::ptr::null())?;
                if n > 0 && volume.GetMute()?.as_bool() {
                    volume.SetMute(false, std::ptr::null())?;
                }
            }
            let scalar = volume.GetMasterVolumeLevelScalar()?;
            Ok((scalar.clamp(0.0, 1.0) * 100.).round() as u8)
        })();
        if balance {
            CoUninitialize();
        }
        result.map_err(Error::other)
    }
}

#[cfg(all(test, windows))]
mod tests {
    /// Changes the real system volume for a moment, then restores it:
    /// `cargo test -p cs-audio volume -- --ignored`.
    #[test]
    #[ignore]
    fn windows_volume_round_trip() {
        let original = super::output(None).unwrap();
        let other = if original >= 50 {
            original - 7
        } else {
            original + 7
        };
        let set = super::output(Some(other)).unwrap();
        let read = super::output(None).unwrap();
        let restored = super::output(Some(original)).unwrap();
        assert_eq!((set, read, restored), (other, other, original));
        assert!(super::output(Some(101)).is_err());
    }

    /// A thread already in a single-threaded apartment (the UI thread's
    /// mode) still reads the volume, and stays in that apartment.
    #[test]
    #[ignore]
    fn works_from_a_single_threaded_apartment() {
        use windows::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
        };
        std::thread::spawn(|| {
            // SAFETY: balanced below on this thread.
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
            let first = super::output(None).unwrap();
            assert_eq!(super::output(None).unwrap(), first);
            // Still STA: initialising again in that mode is S_FALSE.
            // SAFETY: balanced right after, then the outer init.
            unsafe {
                let again = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                assert_eq!(again, windows::Win32::Foundation::S_FALSE);
                CoUninitialize();
                CoUninitialize();
            }
        })
        .join()
        .unwrap();
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn platform(_: Option<u8>) -> Result<u8> {
    Err(Error::other("System volume is unavailable."))
}

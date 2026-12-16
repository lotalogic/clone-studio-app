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

use std::collections::HashMap;

use cpal::traits::{DeviceTrait, HostTrait};
use serde::Serialize;

use crate::error::{AudioError, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    /// Stable id, safe to persist. See [`assign_ids`] for how it is built.
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Input,
    Output,
}

impl Direction {
    fn label(self) -> &'static str {
        match self {
            Direction::Input => "input",
            Direction::Output => "output",
        }
    }
}

/// Prefix of ids built from the device name, used when the host gives no
/// native id (or two devices share one).
const NAME_PREFIX: &str = "name:";

/// Builds a persistable id for each device from `(native_id, name)`, in
/// enumeration order.
///
/// The host's native id (CoreAudio UID, WASAPI endpoint id, ALSA PCM name)
/// is preferred because it survives renames and reboots. When it is missing
/// or not unique, the id is `name:<name>`, and duplicate names get `#2`,
/// `#3`, ... in enumeration order.
pub(crate) fn assign_ids(entries: &[(Option<String>, String)]) -> Vec<String> {
    let mut native_count: HashMap<&str, usize> = HashMap::new();
    for (native, _) in entries {
        if let Some(n) = native {
            *native_count.entry(n.as_str()).or_default() += 1;
        }
    }
    let mut name_seen: HashMap<&str, usize> = HashMap::new();
    let mut ids = Vec::with_capacity(entries.len());
    for (native, name) in entries {
        if let Some(n) = native
            && !n.is_empty()
            && native_count.get(n.as_str()) == Some(&1)
        {
            ids.push(n.clone());
            continue;
        }
        let seen = name_seen.entry(name.as_str()).or_default();
        *seen += 1;
        if *seen == 1 {
            ids.push(format!("{NAME_PREFIX}{name}"));
        } else {
            ids.push(format!("{NAME_PREFIX}{name}#{seen}"));
        }
    }
    ids
}

fn device_name(device: &cpal::Device) -> String {
    match device.description() {
        Ok(d) => d.name().to_string(),
        Err(_) => device.to_string(),
    }
}

/// Enumerates the devices of one direction with their ids.
fn enumerate(direction: Direction) -> Result<Vec<(cpal::Device, DeviceInfo)>> {
    let host = cpal::default_host();
    let devices: Vec<cpal::Device> = match direction {
        Direction::Input => host.input_devices()?.collect(),
        Direction::Output => host.output_devices()?.collect(),
    };
    let default = match direction {
        Direction::Input => host.default_input_device(),
        Direction::Output => host.default_output_device(),
    };
    let entries: Vec<(Option<String>, String)> = devices
        .iter()
        .map(|d| (d.id().ok().map(|id| id.to_string()), device_name(d)))
        .collect();
    let ids = assign_ids(&entries);
    // WASAPI's default is a virtual device that follows the system default
    // and never compares equal to an enumerated endpoint; its id resolves to
    // the current endpoint's, so ids are compared first.
    let default_native = default
        .as_ref()
        .and_then(|d| d.id().ok())
        .map(|id| id.to_string());
    Ok(devices
        .into_iter()
        .zip(entries)
        .zip(ids)
        .map(|((device, (native, name)), id)| {
            let is_default = match (&default_native, &native) {
                (Some(d), Some(n)) => d == n,
                _ => default.as_ref() == Some(&device),
            };
            (
                device,
                DeviceInfo {
                    id,
                    name,
                    is_default,
                },
            )
        })
        .collect())
}

pub fn list_input_devices() -> Result<Vec<DeviceInfo>> {
    Ok(enumerate(Direction::Input)?
        .into_iter()
        .map(|(_, i)| i)
        .collect())
}

pub fn list_output_devices() -> Result<Vec<DeviceInfo>> {
    Ok(enumerate(Direction::Output)?
        .into_iter()
        .map(|(_, i)| i)
        .collect())
}

/// Finds a device by id (`None` = system default). Also returns the id, so
/// the engine can tell whether two requests target the same device.
pub(crate) fn resolve(direction: Direction, id: Option<&str>) -> Result<(cpal::Device, String)> {
    let list = enumerate(direction)?;
    match id {
        Some(id) => list
            .into_iter()
            .find(|(_, info)| info.id == id)
            .map(|(d, info)| (d, info.id))
            .ok_or_else(|| AudioError::DeviceNotFound(id.to_string())),
        None => {
            if let Some((d, info)) = list.iter().find(|(_, info)| info.is_default) {
                return Ok((d.clone(), info.id.clone()));
            }
            // Some hosts return a default device that is not in the list
            // (e.g. ALSA's "default" PCM); still usable.
            let host = cpal::default_host();
            let device = match direction {
                Direction::Input => host.default_input_device(),
                Direction::Output => host.default_output_device(),
            }
            .ok_or(AudioError::NoDefaultDevice(direction.label()))?;
            let id = device
                .id()
                .map(|i| i.to_string())
                .unwrap_or_else(|_| format!("{NAME_PREFIX}{}", device_name(&device)));
            Ok((device, id))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(native: Option<&str>, name: &str) -> (Option<String>, String) {
        (native.map(str::to_string), name.to_string())
    }

    #[test]
    fn native_ids_are_used_when_unique() {
        let ids = assign_ids(&[
            e(Some("coreaudio:BuiltInMic"), "MacBook Pro Microphone"),
            e(Some("coreaudio:USB-1"), "USB Mic"),
        ]);
        assert_eq!(ids, ["coreaudio:BuiltInMic", "coreaudio:USB-1"]);
    }

    #[test]
    fn missing_native_ids_fall_back_to_names() {
        let ids = assign_ids(&[e(None, "Mic"), e(Some(""), "Other")]);
        assert_eq!(ids, ["name:Mic", "name:Other"]);
    }

    #[test]
    fn duplicate_names_are_disambiguated_in_order() {
        let ids = assign_ids(&[
            e(None, "USB Audio"),
            e(None, "Built-in"),
            e(None, "USB Audio"),
            e(None, "USB Audio"),
        ]);
        assert_eq!(
            ids,
            [
                "name:USB Audio",
                "name:Built-in",
                "name:USB Audio#2",
                "name:USB Audio#3"
            ]
        );
    }

    #[test]
    fn duplicate_native_ids_fall_back_to_names() {
        let ids = assign_ids(&[e(Some("x"), "A"), e(Some("x"), "A"), e(Some("y"), "B")]);
        assert_eq!(ids, ["name:A", "name:A#2", "y"]);
    }

    #[test]
    fn ids_are_unique_with_mixed_entries() {
        let ids = assign_ids(&[
            e(None, "A"),
            e(Some("coreaudio:1"), "A"),
            e(None, "A"),
            e(None, "B"),
        ]);
        assert_eq!(ids, ["name:A", "coreaudio:1", "name:A#2", "name:B"]);
    }

    #[test]
    fn device_info_serializes_camel_case() {
        let json = serde_json::to_string(&DeviceInfo {
            id: "a".into(),
            name: "b".into(),
            is_default: true,
        })
        .unwrap();
        assert_eq!(json, r#"{"id":"a","name":"b","isDefault":true}"#);
    }
}

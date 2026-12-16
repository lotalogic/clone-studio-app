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

//! How many of the model's layers `llama-server` may put on the GPU
//! (`-ngl`). Windows only: elsewhere every layer goes there (`-ngl 999`).
//!
//! Why (measured 2026-11-27, RX 5700 XT 8 GB, Vulkan, b12588, Qwen3.5 9B
//! Q4_K_M): the model alone needs about 6.0 GB of device memory at a 16k
//! context (4.9 GB of weights, 0.56 GB of KV and recurrent state, 0.6 GB of
//! compute buffer). Loaded after ZONOS3-Mini (1.3 GB) and the speech-to-text
//! model (0.85 GB), all on that GPU, Windows pages about 1.9 GB of it to
//! system memory and every step crosses the bus: an 11k-token prompt read at
//! 40 tokens/s instead of 465, the app's first turn took 6.5 min. llama.cpp's
//! own fitting (`--fit`, on by default for unset arguments) cannot help: the
//! AMD Vulkan driver reports the same free memory (7,382 of 8,176 MiB) with
//! 2 GB taken by another process. With 24 layers of 33 on the GPU in that
//! state the prompt read at 353 tokens/s.
//!
//! So the engine reads the adapter's real dedicated memory in use (the GPU
//! performance counters, all processes) and its size (the display driver's
//! registry entry), and offloads the layers that fit, keeping a margin.
//! Heuristics, stated: one discrete GPU is assumed (the largest adapter's
//! size, the busiest adapter's usage); a layer weighs the file's size over
//! (block count + 1); the context's buffers weigh [`context_overhead`] of
//! the GGUF's architecture.

use std::path::Path;

/// KV cache, recurrent state and compute buffer at a 16k context, as
/// llama-server reported them for Qwen3.5 9B (0.56 + 0.6 GB), rounded up.
/// Also used for an architecture not measured.
pub const CONTEXT_OVERHEAD: u64 = 1_250_000_000;
/// The same for Gemma 4 12B (`gemma4`), measured 2026-11-27 (b12588, Vulkan,
/// `-fa off`, 16k): llama-server's dedicated GPU memory exceeded its layers'
/// weights by 1.60 GB with 40 layers on the GPU, 1.57 with 26 and 1.49 with
/// 21 (KV for all 48 layers 1,120 MiB: 640 for the 8 global ones, whose V
/// cache llama.cpp pads to 2,048 without flash attention, 480 for the 40
/// sliding-window ones' 1,536 cells; a 622 MiB compute buffer; the KV of
/// layers left on the CPU stays there; about 0.3 GB more for the driver),
/// rounded up. With 1.25 GB the card was left 0.3 GB free, not the margin.
pub const CONTEXT_OVERHEAD_GEMMA4: u64 = 1_650_000_000;

/// The context's device buffers for a GGUF architecture.
pub fn context_overhead(arch: &str) -> u64 {
    match arch {
        "gemma4" => CONTEXT_OVERHEAD_GEMMA4,
        _ => CONTEXT_OVERHEAD,
    }
}
/// Left free for the display, the other apps and allocations as they come.
pub const MARGIN: u64 = 600_000_000;

/// What to pass as `-ngl`, and why (for the log).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offload {
    pub layers: u32,
    pub note: String,
}

/// All layers, as on macOS and Linux.
pub const ALL: u32 = 999;

/// The pure rule: `free` device bytes now, the GGUF's size and block count,
/// the context's buffers (`overhead`, from [`context_overhead`]).
pub fn layers_that_fit(free: u64, file_bytes: u64, blocks: u32, overhead: u64) -> u32 {
    let budget = free.saturating_sub(MARGIN);
    if budget >= file_bytes + overhead {
        return ALL;
    }
    let per_layer = file_bytes / (u64::from(blocks) + 1).max(1);
    let room = budget.saturating_sub(overhead);
    u32::try_from(room / per_layer.max(1))
        .unwrap_or(blocks)
        .min(blocks)
}

/// The decision for this model file now.
pub fn offload_for(gguf: &Path) -> Offload {
    #[cfg(windows)]
    {
        let file_bytes = std::fs::metadata(gguf).map(|m| m.len()).unwrap_or(0);
        let (Some((total, used)), Some((arch, blocks))) =
            (windows::adapter_memory(), architecture(gguf))
        else {
            return Offload {
                layers: ALL,
                note: "GPU memory or the model's layer count unknown: all layers".into(),
            };
        };
        let free = total.saturating_sub(used);
        let overhead = context_overhead(&arch);
        let layers = layers_that_fit(free, file_bytes, blocks, overhead);
        Offload {
            layers,
            note: format!(
                "GPU {:.2} GB, {:.2} GB in use by all processes, {:.2} GB free; model {:.2} GB in {} \
                 layers ({arch}, context buffers {:.2} GB): {}",
                total as f64 / 1e9,
                used as f64 / 1e9,
                free as f64 / 1e9,
                file_bytes as f64 / 1e9,
                blocks,
                overhead as f64 / 1e9,
                if layers == ALL {
                    "all on the GPU".to_string()
                } else {
                    format!("{layers} on the GPU")
                }
            ),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = gguf;
        Offload {
            layers: ALL,
            note: "all layers".into(),
        }
    }
}

/// The machine's discrete graphics adapter: its driver's name and its
/// dedicated memory. Windows only; `None` elsewhere (unified memory on
/// Apple silicon, no portable figure on Linux).
pub fn adapter() -> Option<(String, u64)> {
    #[cfg(windows)]
    {
        windows::largest_adapter_named()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Dedicated GPU memory currently in use across all processes, when the OS
/// reports it (Windows PDH counter; `None` elsewhere).
pub(crate) fn dedicated_memory_in_use_bytes() -> Option<u64> {
    #[cfg(windows)]
    {
        windows::adapter_memory().map(|(_, used)| used)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// `general.architecture` and `<architecture>.block_count` from a GGUF
/// file's metadata.
pub fn architecture(path: &Path) -> Option<(String, u32)> {
    let f = std::fs::File::open(path).ok()?;
    read_architecture(&mut std::io::BufReader::new(f))
}

fn read_architecture(r: &mut impl std::io::Read) -> Option<(String, u32)> {
    let mut magic = [0u8; 4];
    r.read_exact(&mut magic).ok()?;
    if &magic != b"GGUF" {
        return None;
    }
    let version = u32_of(r)?;
    if version < 2 {
        return None;
    }
    let _tensors = u64_of(r)?;
    let kvs = u64_of(r)?;
    let mut arch: Option<String> = None;
    let mut counts: Vec<(String, u32)> = Vec::new();
    for _ in 0..kvs.min(100_000) {
        let key = string_of(r)?;
        let ty = u32_of(r)?;
        match (key.as_str(), ty) {
            ("general.architecture", 8) => arch = Some(string_of(r)?),
            (k, 4) if k.ends_with(".block_count") => counts.push((k.to_string(), u32_of(r)?)),
            _ => skip_value(r, ty)?,
        }
        if let Some(a) = &arch
            && let Some((_, n)) = counts
                .iter()
                .find(|(k, _)| *k == format!("{a}.block_count"))
        {
            return Some((a.clone(), *n));
        }
    }
    None
}

fn u32_of(r: &mut impl std::io::Read) -> Option<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b).ok()?;
    Some(u32::from_le_bytes(b))
}

fn u64_of(r: &mut impl std::io::Read) -> Option<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b).ok()?;
    Some(u64::from_le_bytes(b))
}

fn string_of(r: &mut impl std::io::Read) -> Option<String> {
    let n = u64_of(r)?;
    if n > 1 << 20 {
        return None;
    }
    let mut b = vec![0u8; n as usize];
    r.read_exact(&mut b).ok()?;
    String::from_utf8(b).ok()
}

fn skip(r: &mut impl std::io::Read, n: u64) -> Option<()> {
    let mut buf = [0u8; 8192];
    let mut left = n;
    while left > 0 {
        let k = left.min(buf.len() as u64) as usize;
        r.read_exact(&mut buf[..k]).ok()?;
        left -= k as u64;
    }
    Some(())
}

fn skip_value(r: &mut impl std::io::Read, ty: u32) -> Option<()> {
    match ty {
        0 | 1 | 7 => skip(r, 1),
        2 | 3 => skip(r, 2),
        4..=6 => skip(r, 4),
        10..=12 => skip(r, 8),
        8 => {
            let n = u64_of(r)?;
            skip(r, n)
        }
        9 => {
            let inner = u32_of(r)?;
            let n = u64_of(r)?;
            for _ in 0..n {
                skip_value(r, inner)?;
            }
            Some(())
        }
        _ => None,
    }
}

#[cfg(windows)]
mod windows {
    use windows_sys::Win32::System::Performance::{
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_LARGE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
        PdhOpenQueryW,
    };
    use windows_sys::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, RRF_RT_ANY, RRF_RT_REG_SZ, RegGetValueW,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    /// (size of the largest adapter, dedicated bytes in use on the busiest).
    pub fn adapter_memory() -> Option<(u64, u64)> {
        Some((largest_adapter()?, dedicated_in_use()?))
    }

    /// The display drivers' own figure (`HardwareInformation.qwMemorySize`;
    /// DXGI would need COM).
    fn largest_adapter() -> Option<u64> {
        (0..16).filter_map(adapter_size).max()
    }

    /// The largest adapter's name as its driver gives it (`DriverDesc`) and
    /// its size: what tells one graphics card from another.
    pub fn largest_adapter_named() -> Option<(String, u64)> {
        let size = largest_adapter()?;
        let name = (0..16)
            .find(|i| adapter_size(*i) == Some(size))
            .and_then(adapter_name)
            .unwrap_or_default();
        Some((name, size))
    }

    fn adapter_name(i: u32) -> Option<String> {
        let key = wide(&format!(
            "SYSTEM\\CurrentControlSet\\Control\\Class\\\
             {{4d36e968-e325-11ce-bfc1-08002be10318}}\\{i:04}"
        ));
        let value = wide("DriverDesc");
        let mut data = [0u16; 256];
        let mut len = (data.len() * 2) as u32;
        // SAFETY: the strings are NUL-terminated and live through the call;
        // the call writes at most `len` bytes into `data`.
        let r = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                data.as_mut_ptr().cast(),
                &mut len,
            )
        };
        if r != 0 {
            return None;
        }
        let chars = (len as usize / 2).min(data.len());
        let text = String::from_utf16_lossy(&data[..chars]);
        Some(text.trim_end_matches('\0').trim().to_string())
    }

    fn adapter_size(i: u32) -> Option<u64> {
        let value = wide("HardwareInformation.qwMemorySize");
        Some(i).and_then(|i| {
            let key = wide(&format!(
                "SYSTEM\\CurrentControlSet\\Control\\Class\\\
                     {{4d36e968-e325-11ce-bfc1-08002be10318}}\\{i:04}"
            ));
            let mut data = [0u8; 8];
            let mut len = data.len() as u32;
            // SAFETY: the strings are NUL-terminated and live through the
            // call; the call writes at most `len` bytes into `data`.
            let r = unsafe {
                RegGetValueW(
                    HKEY_LOCAL_MACHINE,
                    key.as_ptr(),
                    value.as_ptr(),
                    RRF_RT_ANY,
                    std::ptr::null_mut(),
                    data.as_mut_ptr().cast(),
                    &mut len,
                )
            };
            (r == 0 && len == 8).then(|| u64::from_le_bytes(data))
        })
    }

    /// `\GPU Adapter Memory(*)\Dedicated Usage`: every process's use, per
    /// adapter (English counter names, whatever the system's language).
    fn dedicated_in_use() -> Option<u64> {
        let path = wide("\\GPU Adapter Memory(*)\\Dedicated Usage");
        let mut query: PDH_HQUERY = std::ptr::null_mut();
        // SAFETY: out-pointers to locals; the query is closed on every path
        // after it opened; the item buffer is sized as the first call says
        // and only read within the count the second call returns.
        unsafe {
            if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 {
                return None;
            }
            let result = (|| {
                let mut counter: PDH_HCOUNTER = std::ptr::null_mut();
                if PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) != 0
                    || PdhCollectQueryData(query) != 0
                {
                    return None;
                }
                let (mut bytes, mut count) = (0u32, 0u32);
                let r = PdhGetFormattedCounterArrayW(
                    counter,
                    PDH_FMT_LARGE,
                    &mut bytes,
                    &mut count,
                    std::ptr::null_mut(),
                );
                if r != PDH_MORE_DATA || bytes == 0 {
                    return None;
                }
                let n = (bytes as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>());
                let mut items: Vec<PDH_FMT_COUNTERVALUE_ITEM_W> = vec![Default::default(); n];
                if PdhGetFormattedCounterArrayW(
                    counter,
                    PDH_FMT_LARGE,
                    &mut bytes,
                    &mut count,
                    items.as_mut_ptr(),
                ) != 0
                {
                    return None;
                }
                items
                    .iter()
                    .take(count as usize)
                    .map(|i| u64::try_from(i.FmtValue.Anonymous.largeValue).unwrap_or(0))
                    .max()
            })();
            PdhCloseQuery(query);
            result
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_layers_when_there_is_room() {
        let gb = 1_000_000_000;
        let qwen = context_overhead("qwen35");
        assert_eq!(qwen, CONTEXT_OVERHEAD);
        assert_eq!(layers_that_fit(8 * gb, 5_680_522_464, 32, qwen), ALL);
        // Measured state: 8.57 GB, 2.9 GB in use: 5.67 GB free.
        let n = layers_that_fit(5_670_000_000, 5_680_522_464, 32, qwen);
        assert!((18..=24).contains(&n), "{n}");
        assert_eq!(layers_that_fit(gb, 5_680_522_464, 32, qwen), 0);
        assert_eq!(layers_that_fit(0, 5_680_522_464, 0, qwen), 0);
    }

    #[test]
    fn gemma_keeps_its_larger_context_buffers_on_the_card() {
        // Gemma 4 12B Q4_K_M, 48 blocks, on the RX 5700 XT alone (7.78 GB
        // free) and next to ZONOS3-Mini and Qwen3-ASR (5.66 GB free): what
        // llama-server then holds (a layer's weights about 0.146 GB, 1.60 GB
        // more at most) stays within the budget, which Qwen's figure did not
        // ensure (26 layers there left 0.3 GB of the card free).
        let (file, blocks) = (7_121_861_440, 48);
        for (free, at_least) in [(7_780_000_000, 34), (5_660_000_000, 20)] {
            let n = layers_that_fit(free, file, blocks, context_overhead("gemma4"));
            let device = u64::from(n) * 146_000_000 + 1_600_000_000;
            assert!(device <= free - MARGIN, "{n} layers: {device}");
            assert!(n >= at_least, "{n}");
            assert!(n < layers_that_fit(free, file, blocks, CONTEXT_OVERHEAD));
        }
    }

    fn gguf(kvs: &[(&str, u32, Vec<u8>)]) -> Vec<u8> {
        let mut v = b"GGUF".to_vec();
        v.extend(3u32.to_le_bytes());
        v.extend(0u64.to_le_bytes());
        v.extend((kvs.len() as u64).to_le_bytes());
        for (k, ty, val) in kvs {
            v.extend((k.len() as u64).to_le_bytes());
            v.extend(k.as_bytes());
            v.extend(ty.to_le_bytes());
            v.extend(val);
        }
        v
    }

    fn s(x: &str) -> Vec<u8> {
        let mut v = (x.len() as u64).to_le_bytes().to_vec();
        v.extend(x.as_bytes());
        v
    }

    #[test]
    fn reads_the_block_count_past_arrays() {
        let mut tokens = 8u32.to_le_bytes().to_vec();
        tokens.extend(2u64.to_le_bytes());
        tokens.extend(s("a"));
        tokens.extend(s("bc"));
        let file = gguf(&[
            ("general.architecture", 8, s("qwen35")),
            ("tokenizer.ggml.tokens", 9, tokens),
            ("general.file_type", 4, 15u32.to_le_bytes().to_vec()),
            ("other.block_count", 4, 7u32.to_le_bytes().to_vec()),
            ("qwen35.block_count", 4, 32u32.to_le_bytes().to_vec()),
        ]);
        assert_eq!(
            read_architecture(&mut file.as_slice()),
            Some(("qwen35".into(), 32))
        );
        assert_eq!(read_architecture(&mut &b"GGML...."[..]), None);
        let no_count = gguf(&[("general.architecture", 8, s("x"))]);
        assert_eq!(read_architecture(&mut no_count.as_slice()), None);
    }
}

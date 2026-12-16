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

//! Ogg Opus files (RFC 7845) from Opus packets encoded elsewhere (the web
//! engine's `AudioEncoder`, which hands out bare packets): an `OpusHead`
//! page, an `OpusTags` page, then the audio pages, the last one marked
//! end-of-stream with its granule position trimmed to the source's length.
//! No encoder here: the project has no Opus encoder that is pure Rust, and
//! a C build for one codec is what the media rules keep out.

/// Packets per audio page at most (one second of 20 ms frames): a reader
/// seeks by page, and a page stays small.
const PACKETS_PER_PAGE: usize = 50;
/// Lacing values of one page, at most (the format's limit).
const MAX_SEGMENTS: usize = 255;
/// Opus decodes at 48 kHz whatever the input rate (granules count these).
pub const OPUS_RATE: u32 = 48_000;
/// The usual libopus look-ahead at 48 kHz, when the encoder gave no head.
const DEFAULT_PRE_SKIP: u16 = 312;

/// The samples per channel at 48 kHz one Opus packet decodes to, read from
/// its table-of-contents byte (RFC 6716, 3.1); `None` for a packet that is
/// empty or malformed.
pub fn packet_samples(packet: &[u8]) -> Option<u32> {
    let toc = *packet.first()?;
    let config = toc >> 3;
    // Frame lengths in units of 2.5 ms (120 samples at 48 kHz).
    let units: u32 = match config {
        0..=11 => [4, 8, 16, 24][usize::from(config % 4)],
        12..=15 => [4, 8][usize::from(config % 2)],
        _ => [1, 2, 4, 8][usize::from(config % 4)],
    };
    let frames: u32 = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => u32::from(*packet.get(1)? & 0x3f),
    };
    let samples = units * 120 * frames;
    // At most 120 ms per packet.
    (frames > 0 && samples <= 5760).then_some(samples)
}

/// The `OpusHead` of a mono or stereo stream with family 0 mapping.
pub fn opus_head(channels: u8, pre_skip: u16, input_rate: u32) -> Vec<u8> {
    let mut h = b"OpusHead".to_vec();
    h.push(1);
    h.push(channels);
    h.extend_from_slice(&pre_skip.to_le_bytes());
    h.extend_from_slice(&input_rate.to_le_bytes());
    h.extend_from_slice(&0i16.to_le_bytes());
    h.push(0);
    h
}

/// The pre-skip a head declares; `None` when it is not an `OpusHead`.
fn head_pre_skip(head: &[u8]) -> Option<u16> {
    (head.len() >= 19 && head.starts_with(b"OpusHead") && head[8] == 1)
        .then(|| u16::from_le_bytes([head[10], head[11]]))
}

/// An Ogg Opus file of `packets` (in order). `head`: the encoder's own
/// `OpusHead` when it gave one (its pre-skip is kept), else one is written
/// for `channels` and `input_rate`. `source_samples`: the source's length
/// at 48 kHz, so the decoder drops the last frame's padding. `serial`: the
/// stream's serial number. `None` when a packet is malformed.
pub fn mux(
    head: Option<&[u8]>,
    channels: u8,
    input_rate: u32,
    packets: &[Vec<u8>],
    source_samples: u64,
    serial: u32,
    vendor: &str,
) -> Option<Vec<u8>> {
    let head = match head.filter(|h| head_pre_skip(h).is_some()) {
        Some(h) => h[..19].to_vec(),
        None => opus_head(channels, DEFAULT_PRE_SKIP, input_rate),
    };
    let pre_skip = u64::from(head_pre_skip(&head)?);
    let mut tags = b"OpusTags".to_vec();
    tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    tags.extend_from_slice(vendor.as_bytes());
    tags.extend_from_slice(&0u32.to_le_bytes());

    let mut out = Vec::new();
    let mut seq = 0u32;
    page(&mut out, 0x02, 0, serial, &mut seq, &[&head]);
    page(&mut out, 0x00, 0, serial, &mut seq, &[&tags]);
    let end = pre_skip + source_samples;
    let mut granule = pre_skip;
    let mut batch: Vec<&[u8]> = Vec::new();
    let mut segments = 0usize;
    for (i, p) in packets.iter().enumerate() {
        let n = packet_samples(p)?;
        let lacing = p.len() / 255 + 1;
        if lacing > MAX_SEGMENTS {
            return None;
        }
        if segments + lacing > MAX_SEGMENTS || batch.len() >= PACKETS_PER_PAGE {
            page(&mut out, 0, granule.min(end), serial, &mut seq, &batch);
            batch.clear();
            segments = 0;
        }
        batch.push(p);
        segments += lacing;
        granule += u64::from(n);
        if i + 1 == packets.len() {
            page(&mut out, 0x04, granule.min(end), serial, &mut seq, &batch);
            batch.clear();
        }
    }
    if packets.is_empty() {
        page(&mut out, 0x04, pre_skip, serial, &mut seq, &[]);
    }
    Some(out)
}

/// One page holding whole `packets`.
fn page(out: &mut Vec<u8>, flags: u8, granule: u64, serial: u32, seq: &mut u32, packets: &[&[u8]]) {
    let start = out.len();
    out.extend_from_slice(b"OggS");
    out.push(0);
    out.push(flags);
    out.extend_from_slice(&granule.to_le_bytes());
    out.extend_from_slice(&serial.to_le_bytes());
    out.extend_from_slice(&seq.to_le_bytes());
    *seq += 1;
    out.extend_from_slice(&[0; 4]);
    let lacing: Vec<u8> = packets
        .iter()
        .flat_map(|p| {
            let full = p.len() / 255;
            std::iter::repeat_n(255u8, full).chain(std::iter::once((p.len() % 255) as u8))
        })
        .collect();
    out.push(lacing.len() as u8);
    out.extend_from_slice(&lacing);
    for p in packets {
        out.extend_from_slice(p);
    }
    let crc = crc32(&out[start..]);
    out[start + 22..start + 26].copy_from_slice(&crc.to_le_bytes());
}

/// Ogg's CRC-32: polynomial 0x04c11db7, not reflected, no final xor.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in data {
        crc ^= u32::from(b) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04c1_1db7
            } else {
                crc << 1
            };
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Packets the web engine's `AudioEncoder` made (WebKit, macOS):
    /// `examples/audio_encode_probe.rs --write-fixture` wrote them from
    /// 1.5 s of a 440 Hz tone at half scale, 48 kHz mono, 32 kbit/s. Each:
    /// a 16-bit little-endian length, then the packet.
    const FIXTURE: &[u8] = include_bytes!("../../testdata/opus/packets-440hz.bin");
    const FIXTURE_SECS: f64 = 1.5;

    fn fixture_packets() -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let mut at = 0;
        while at + 2 <= FIXTURE.len() {
            let n = usize::from(u16::from_le_bytes([FIXTURE[at], FIXTURE[at + 1]]));
            out.push(FIXTURE[at + 2..at + 2 + n].to_vec());
            at += 2 + n;
        }
        out
    }

    #[test]
    fn the_crc_is_ogg_s() {
        // The standard check input: CRC-32/POSIX's 0x765e7680 without its
        // final xor (Ogg has none).
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0x89a1_897f);
    }

    #[test]
    fn a_packet_s_length_comes_from_its_toc() {
        // CELT 20 ms, one frame: config 31.
        assert_eq!(packet_samples(&[31 << 3]), Some(960));
        // SILK 60 ms, two frames.
        assert_eq!(packet_samples(&[(3 << 3) | 1]), Some(5760));
        // Code 3 with 3 frames of 20 ms.
        assert_eq!(packet_samples(&[(31 << 3) | 3, 3]), Some(2880));
        assert_eq!(packet_samples(&[]), None);
        assert_eq!(packet_samples(&[(31 << 3) | 3, 0]), None);
    }

    #[test]
    fn pages_hold_whole_packets_and_the_last_is_trimmed() {
        let packets: Vec<Vec<u8>> = (0..120).map(|i| vec![31 << 3; 10 + i % 300]).collect();
        let samples = 120 * 960 - 500;
        let f = mux(None, 1, 24_000, &packets, samples, 7, "test").unwrap();
        // Walk the pages: their CRCs hold, flags and granules in order.
        let mut at = 0;
        let mut pages = Vec::new();
        while at < f.len() {
            assert_eq!(&f[at..at + 4], b"OggS");
            let n = usize::from(f[at + 26]);
            let body: usize = f[at + 27..at + 27 + n]
                .iter()
                .map(|&x| usize::from(x))
                .sum();
            let len = 27 + n + body;
            let mut copy = f[at..at + len].to_vec();
            let crc = u32::from_le_bytes(copy[22..26].try_into().unwrap());
            copy[22..26].fill(0);
            assert_eq!(crc32(&copy), crc);
            let granule = u64::from_le_bytes(f[at + 6..at + 14].try_into().unwrap());
            pages.push((f[at + 5], granule));
            at += len;
        }
        assert_eq!(pages[0], (0x02, 0));
        assert_eq!(pages[1], (0x00, 0));
        let last = pages.last().unwrap();
        assert_eq!(last.0, 0x04);
        assert_eq!(last.1, u64::from(DEFAULT_PRE_SKIP) + samples);
        assert!(pages.windows(2).all(|w| w[0].1 <= w[1].1));
        // A malformed packet: nothing.
        assert!(mux(None, 1, 48_000, &[vec![]], 0, 1, "t").is_none());
    }

    /// The web engine's packets, muxed, decode with the engine's own
    /// decoder to the source: its length and its tone.
    #[test]
    fn the_web_engine_s_packets_decode_back_to_the_source() {
        let packets = fixture_packets();
        assert!(packets.len() >= 70, "{}", packets.len());
        let samples = (FIXTURE_SECS * f64::from(OPUS_RATE)) as u64;
        let head = opus_head(1, 312, 48_000);
        let f = mux(Some(&head), 1, 48_000, &packets, samples, 1, "test").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.ogg");
        std::fs::write(&path, &f).unwrap();
        let d = crate::media::decode_range(&path, 0.0, 10.0).unwrap();
        let secs = d.samples.len() as f64 / f64::from(d.sample_rate);
        assert!((secs - FIXTURE_SECS).abs() < 0.03, "{secs}");
        // The tone: its frequency by zero crossings and its level, away
        // from the edges.
        let rate = f64::from(d.sample_rate);
        let mid = &d.samples[(0.2 * rate) as usize..(1.3 * rate) as usize];
        let crossings = mid
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count() as f64;
        let hz = crossings / 2.0 / (mid.len() as f64 / rate);
        assert!((hz - 440.0).abs() < 5.0, "{hz}");
        let rms =
            (mid.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / mid.len() as f64).sqrt();
        let want = 0.5 / 2f64.sqrt();
        assert!((20.0 * (rms / want).log10()).abs() < 1.5, "{rms}");
    }
}

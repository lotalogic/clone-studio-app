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

//! Audio sent as a file into a web conversation: the speech the app made
//! (WAV in the app) encoded as Ogg/Opus, the form a voice note takes, by
//! the web engine's own encoder in the app's own webview
//! (`audio_encode.js`, WebCodecs `AudioEncoder`), then muxed here
//! (cs-engine `media::ogg_opus`). WAV when the engine has no Opus encoder
//! (larger; a site may show it as a document). The site's page never runs
//! any of this: it receives only the finished file.
//!
//! Measured in a real WKWebView (`examples/audio_encode_probe.rs`, macOS
//! 27.2): `AudioEncoder` takes Opus (and AAC) at 48 and 24 kHz mono, one
//! second in about 50 ms; `MediaRecorder` has WebM/Opus and MP4 but no
//! Ogg, and records in real time. An M4A path is therefore not built: an
//! engine with AAC but no Opus has not been met (WebView2 has Opus too).

use async_trait::async_trait;
use base64::Engine as _;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// The encoder's script, evaluated in the app's own webview.
pub const SCRIPT: &str = include_str!("audio_encode.js");
/// Opus at a voice note's rate, mono.
const BITRATE: u32 = 32_000;
/// Samples per evaluation (16-bit, before base64).
const CHUNK_SAMPLES: usize = 96_000;
/// Packet bytes per reply (base64 keeps it under the reply limit).
const TAKE_BYTES: usize = 60_000;
/// An encoding takes about 1/20 of the audio; this bounds a stuck one.
const ENCODE_WAIT: Duration = Duration::from_secs(30);

/// A fixed script evaluated in a page of the app's; its JSON result.
#[async_trait]
pub trait Eval: Send + Sync {
    async fn eval(&self, script: String) -> Result<Value, String>;
}

/// What the engine can encode (`MediaRecorder` types, `AudioEncoder`
/// codecs), as the script reports it.
pub async fn caps(ev: &dyn Eval) -> Result<Value, String> {
    let by = Instant::now() + Duration::from_secs(5);
    loop {
        let c = call(ev, json!({"op": "caps"})).await?;
        if c["pending"] == false {
            return Ok(c);
        }
        if Instant::now() > by {
            return Err("caps-pending".into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn call(ev: &dyn Eval, req: Value) -> Result<Value, String> {
    ev.eval(format!("({SCRIPT})({req})")).await
}

/// A file to attach: its bytes, its media type and its extension.
#[derive(Debug, Clone, PartialEq)]
pub struct Encoded {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    pub ext: &'static str,
}

/// `samples` (mono, any rate) as Ogg/Opus by the engine's encoder, else
/// as WAV ([`wav`]): the caller says which on its step beforehand
/// ([`opus_available`]).
pub async fn encode(ev: &dyn Eval, samples: &[f32], rate: u32) -> Result<Encoded, String> {
    if !opus_available(ev).await {
        return Ok(wav(samples, rate));
    }
    let (head, packets, source) = packets(ev, samples, rate).await?;
    let bytes = cs_engine::media::ogg_opus::mux(
        head.as_deref(),
        1,
        rate,
        &packets,
        source,
        serial(),
        "Clone Studio",
    )
    .ok_or_else(|| "packet-malformed".to_string())?;
    Ok(Encoded {
        bytes,
        mime: "audio/ogg",
        ext: "ogg",
    })
}

/// The engine's Opus packets for `samples`: the encoder's `OpusHead` when it
/// gave one, the packets in order, and the source's length at 48 kHz.
pub async fn packets(
    ev: &dyn Eval,
    samples: &[f32],
    rate: u32,
) -> Result<(Option<Vec<u8>>, Vec<Vec<u8>>, u64), String> {
    let clip = cs_audio::Clip::new(samples.to_vec(), rate);
    let clip = clip
        .resample(cs_engine::media::ogg_opus::OPUS_RATE)
        .map_err(|e| e.to_string())?;
    let x = &clip.samples;
    let r = cs_engine::media::ogg_opus::OPUS_RATE;
    let begun = call(
        ev,
        json!({"op": "begin", "rate": r, "frames": x.len(), "bitrate": BITRATE}),
    )
    .await?;
    if begun["ok"] != true {
        return Err("encode-begin".into());
    }
    let out = async {
        for (i, c) in x.chunks(CHUNK_SAMPLES).enumerate() {
            let bytes: Vec<u8> = c
                .iter()
                .flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes())
                .collect();
            let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
            let ok = call(
                ev,
                json!({"op": "chunk", "at": i * CHUNK_SAMPLES, "b64": b64}),
            )
            .await?;
            if ok["ok"] != true {
                return Err("encode-chunk".to_string());
            }
        }
        if call(ev, json!({"op": "run"})).await?["ok"] != true {
            return Err("encode-run".into());
        }
        let by = Instant::now() + ENCODE_WAIT;
        let head = loop {
            let s = call(ev, json!({"op": "status"})).await?;
            match s["state"].as_str() {
                Some("done") => break s["head"].as_str().map(String::from),
                Some("encoding") if Instant::now() < by => {}
                _ => return Err(format!("encode-state {}", s["error"])),
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        let mut packets = Vec::new();
        let mut from = 0u64;
        loop {
            let t = call(ev, json!({"op": "take", "from": from, "max": TAKE_BYTES})).await?;
            if t["ok"] != true {
                return Err("encode-take".into());
            }
            let all = base64::engine::general_purpose::STANDARD
                .decode(t["b64"].as_str().unwrap_or(""))
                .map_err(|e| e.to_string())?;
            let mut at = 0usize;
            for n in t["lens"].as_array().into_iter().flatten() {
                let n = n.as_u64().unwrap_or(0) as usize;
                let p = all.get(at..at + n).ok_or("packet-cut")?;
                packets.push(p.to_vec());
                at += n;
            }
            from = t["next"].as_u64().unwrap_or(0);
            if from >= t["total"].as_u64().unwrap_or(0) {
                break;
            }
        }
        let head = head.and_then(|h| base64::engine::general_purpose::STANDARD.decode(h).ok());
        Ok((head, packets, (x.len() as u64).max(1)))
    }
    .await;
    let _ = call(ev, json!({"op": "end"})).await;
    out
}

/// Whether the engine encodes Opus (else the file goes as WAV).
pub async fn opus_available(ev: &dyn Eval) -> bool {
    caps(ev).await.is_ok_and(|c| c["encoder"]["opus"] == true)
}

/// `samples` as a 16-bit WAV file.
pub fn wav(samples: &[f32], rate: u32) -> Encoded {
    let mut bytes = Vec::with_capacity(44 + samples.len() * 2);
    let data = (samples.len() * 2) as u32;
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        bytes.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    Encoded {
        bytes,
        mime: "audio/wav",
        ext: "wav",
    }
}

/// A stream serial number (any value; random per file). Errors here are
/// short technical codes, shown inside the user's sentence as its reason.
fn serial() -> u32 {
    cs_server::token::random_hex(4)
        .ok()
        .and_then(|h| u32::from_str_radix(&h[..8.min(h.len())], 16).ok())
        .unwrap_or(1)
}

/// The app's own webview as the encoder's page.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub struct MainView(pub tauri::AppHandle);

#[cfg(any(target_os = "macos", target_os = "windows"))]
#[async_trait]
impl Eval for MainView {
    async fn eval(&self, script: String) -> Result<Value, String> {
        use tauri::Manager;
        let view = self
            .0
            .get_webview(crate::page::MAIN_LABEL)
            .ok_or("no-app-view")?;
        let (tx, rx) = tokio::sync::oneshot::channel();
        let sender = std::sync::Mutex::new(Some(tx));
        view.eval_with_callback(script, move |result| {
            if let Some(tx) = sender.lock().unwrap_or_else(|e| e.into_inner()).take() {
                let _ = tx.send(result);
            }
        })
        .map_err(|e| e.to_string())?;
        let raw = tokio::time::timeout(Duration::from_secs(5), rx)
            .await
            .map_err(|_| "app-view-timeout".to_string())?
            .map_err(|_| "app-view-closed".to_string())?;
        serde_json::from_str(&raw).map_err(|e| e.to_string())
    }
}

/// Without an embedded page there is nothing to attach to; WAV if asked.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub struct MainView(pub tauri::AppHandle);

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[async_trait]
impl Eval for MainView {
    async fn eval(&self, _: String) -> Result<Value, String> {
        Err("no-embedded-page".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_is_16_bit_mono() {
        let w = wav(&[0.0, 0.5, -1.0], 8000);
        assert_eq!(w.bytes.len(), 44 + 6);
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.wav");
        std::fs::write(&p, &w.bytes).unwrap();
        let c = cs_audio::Clip::load_wav(&p).unwrap();
        assert_eq!((c.samples.len(), c.sample_rate), (3, 8000));
        assert!((c.samples[1] - 0.5).abs() < 1e-3);
    }
}

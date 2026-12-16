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

//! Decodes one time range of a media file's first decodable audio track to
//! mono `f32`, in pure Rust: symphonia's readers and decoders (see
//! [`SUPPORTED_FORMATS`]) plus `symphonia-opus` for Opus. Also reads a file's
//! duration and audio format without decoding it ([`probe_media`]).
//! Blocking: call it from a blocking thread.

use crate::error::{EngineError, Result};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::LazyLock;
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::well_known as codec;
use symphonia::core::codecs::audio::{AudioCodecId, AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Time;
use symphonia::default::formats::IsoMp4Reader;
use tokio_util::sync::CancellationToken;

/// Decoding starts this long before the range: an AAC frame needs the one
/// before it to decode cleanly, and the seek lands on a packet boundary.
const PREROLL_SECS: f64 = 0.5;

/// symphonia's decoders for the enabled features, and Opus from
/// `symphonia-opus` (pure Rust, MPL-2.0) at the fallback tier, so that a
/// first-party symphonia Opus decoder would take over if one is enabled.
static CODECS: LazyLock<CodecRegistry> = LazyLock::new(|| {
    let mut r = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut r);
    r.register_audio_decoder_at_tier::<symphonia_opus::OpusDecoder>(Tier::Fallback);
    r
});

/// What can be read, in words, for messages and tool descriptions.
pub const SUPPORTED_FORMATS: &str = "MP3, AAC (M4A, MP4, MOV, 3GP), FLAC, Ogg Vorbis, Opus \
     (OGG, OPUS, WebM: WhatsApp and Telegram voice notes), WAV, AIFF, CAF, ALAC, and the audio \
     of MP4, MOV, MKV and WebM videos";

/// File extensions the decoder is expected to read (lowercase). Not a
/// promise: the codec inside decides (an MP4 with AC-3 audio is refused).
pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "mp3", "m4a", "m4b", "mp4", "m4v", "mov", "3gp", "3g2", "aac", "flac", "ogg", "oga", "opus",
    "wav", "wave", "aif", "aiff", "aifc", "caf", "mkv", "mka", "webm",
];

/// The codec's usual name, for messages and the file step.
pub(crate) fn codec_name(id: AudioCodecId) -> String {
    let known = [
        (codec::CODEC_ID_MP3, "MP3"),
        (codec::CODEC_ID_MP2, "MP2"),
        (codec::CODEC_ID_MP1, "MP1"),
        (codec::CODEC_ID_AAC, "AAC"),
        (codec::CODEC_ID_FLAC, "FLAC"),
        (codec::CODEC_ID_ALAC, "ALAC"),
        (codec::CODEC_ID_VORBIS, "Vorbis"),
        (codec::CODEC_ID_OPUS, "Opus"),
        (codec::CODEC_ID_SPEEX, "Speex"),
        (codec::CODEC_ID_AC3, "AC-3"),
        (codec::CODEC_ID_EAC3, "E-AC-3"),
        (codec::CODEC_ID_DCA, "DTS"),
        (codec::CODEC_ID_WMA, "WMA"),
        (codec::CODEC_ID_WAVPACK, "WavPack"),
        (codec::CODEC_ID_MONKEYS_AUDIO, "Monkey's Audio"),
        (codec::CODEC_ID_TRUEHD, "TrueHD"),
        (codec::CODEC_ID_PCM_ALAW, "A-law PCM"),
        (codec::CODEC_ID_PCM_MULAW, "µ-law PCM"),
    ];
    if let Some((_, n)) = known.iter().find(|(c, _)| *c == id) {
        return (*n).to_string();
    }
    // The id's value is private; its Display is "{:#x}".
    let raw = u32::from_str_radix(id.to_string().trim_start_matches("0x"), 16).unwrap_or(0);
    match raw {
        0x100..=0x1ff => "PCM".into(),
        0x200..=0x2ff => "ADPCM".into(),
        // A FourCC the container named (top bit set): "samr" is AMR-NB.
        r if r & 0x8000_0000 != 0 => {
            let cc = (r & 0x7fff_ffff).to_be_bytes();
            match &cc {
                b"samr" => "AMR-NB".into(),
                b"sawb" => "AMR-WB".into(),
                _ if cc.iter().all(|b| b.is_ascii_graphic() || *b == b' ') => {
                    format!("“{}”", String::from_utf8_lossy(&cc).trim())
                }
                _ => format!("codec {id}"),
            }
        }
        _ => format!("codec {id}"),
    }
}

/// A media file's audio, as far as it can be known without decoding it.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaProbe {
    pub duration_secs: f64,
    pub sample_rate: u32,
    pub channels: usize,
    /// "MP3", "Opus"...
    pub codec: String,
    /// symphonia's short name for the container: "mp3", "ogg", "isomp4"...
    pub container: String,
    /// The file also has a video track (a video file: only its audio is used).
    pub has_video: bool,
    /// The duration was found by reading every packet (no header said it).
    pub duration_scanned: bool,
}

/// Mono audio of one range.
#[derive(Debug, Clone)]
pub struct DecodedRange {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    /// Channels in the file, before the down-mix.
    pub channels: usize,
    /// Encoder delay found in the MP4 edit list and compensated, in seconds.
    pub priming_secs: f64,
    /// Whether the decoder could seek (otherwise it decoded from the start).
    pub seeked: bool,
}

impl DecodedRange {
    pub fn duration_secs(&self) -> f64 {
        self.samples.len() as f64 / self.sample_rate as f64
    }
}

fn decode_err(e: impl std::fmt::Display) -> EngineError {
    EngineError::MediaDecode(e.to_string())
}

/// Decodes `[start, end)` seconds of `path` (presentation time, i.e. what a
/// player shows) and down-mixes it to mono at the file's sample rate. The
/// result is shorter when the file ends first.
pub fn decode_range(path: &Path, start: f64, end: f64) -> Result<DecodedRange> {
    decode_range_cancellable(path, start, end, &CancellationToken::new())
}

/// [`decode_range`] that stops with `Cancelled` when `cancel` is set (a
/// file without a seek index is read from its start, which can take a while
/// for a range near the end of a long file).
pub fn decode_range_cancellable(
    path: &Path,
    start: f64,
    end: f64,
    cancel: &CancellationToken,
) -> Result<DecodedRange> {
    let priming_secs = File::open(path)
        .ok()
        .and_then(|mut f| mp4_priming_secs(&mut f))
        .unwrap_or(0.0);
    match decode_inner(path, start, end, priming_secs, true, false, cancel) {
        // Some files cannot seek (no index): read from the start instead.
        Err(EngineError::MediaDecode(reason)) if reason.starts_with("seek:") => {
            log::info!("seek failed ({reason}); decoding from the start");
            decode_inner(path, start, end, priming_secs, false, false, cancel)
        }
        r => r,
    }
}

/// [`decode_range_cancellable`] keeping two channels: `samples` interleaved
/// left/right (a mono file is duplicated; channels past the second are
/// left out), float as decoded (never clipped: an AAC decode can exceed
/// full scale). For the voice separator, which takes stereo.
pub fn decode_range_stereo(
    path: &Path,
    start: f64,
    end: f64,
    cancel: &CancellationToken,
) -> Result<DecodedRange> {
    let priming_secs = File::open(path)
        .ok()
        .and_then(|mut f| mp4_priming_secs(&mut f))
        .unwrap_or(0.0);
    match decode_inner(path, start, end, priming_secs, true, true, cancel) {
        Err(EngineError::MediaDecode(reason)) if reason.starts_with("seek:") => {
            decode_inner(path, start, end, priming_secs, false, true, cancel)
        }
        r => r,
    }
}

fn open(path: &Path) -> Result<Box<dyn FormatReader>> {
    let mut file = File::open(path).map_err(|e| EngineError::io(path, e))?;
    let mp4 = starts_with_ftyp(&mut file);
    file.seek(SeekFrom::Start(0))
        .map_err(|e| EngineError::io(path, e))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let reader = if mp4 {
        // symphonia's probe ignores the hint and scans for the MP4 marker
        // `ftyp`, which sits after the first box's 4-byte size field, so it
        // logs "skipped 4 bytes of junk at 0" for every MP4 it opens. Those
        // bytes are the `ftyp` box size and the MP4 reader steps back over
        // them (`seek_buffered_rel(-4)`, clamped to 0 here). Opening it
        // directly reads the same box from the same offset, without the
        // warning or the probe's scan for trailing ID3/APE tags.
        IsoMp4Reader::try_new(mss, FormatOptions::default())
            .map(|r| Box::new(r) as Box<dyn FormatReader>)
    } else {
        // Not an MP4 that starts with `ftyp`: let the probe find out.
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        symphonia::default::get_probe().probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
    };
    reader.map_err(|e| match e {
        SymError::Unsupported(_) => {
            EngineError::UnsupportedMedia("it is in a format Clone Studio cannot read".into())
        }
        e => decode_err(e),
    })
}

/// An ISO BMFF file (MP4, M4A, YouTube's DASH audio) begins with an `ftyp`
/// box: a 4-byte size, then the type.
fn starts_with_ftyp<R: Read>(r: &mut R) -> bool {
    let mut head = [0u8; 8];
    r.read_exact(&mut head).is_ok() && &head[4..] == b"ftyp"
}

/// The first audio track we can decode, with its decoder.
fn audio_track(format: &dyn FormatReader) -> Result<(u32, Box<dyn AudioDecoder>)> {
    let mut refused: Option<String> = None;
    for track in format.tracks() {
        let Some(params) = track.codec_params.as_ref().and_then(|p| p.audio()) else {
            continue;
        };
        match CODECS.make_audio_decoder(params, &AudioDecoderOptions::default()) {
            Ok(dec) => return Ok((track.id, dec)),
            Err(e) => {
                log::debug!("track {}: no decoder ({e})", track.id);
                refused.get_or_insert_with(|| codec_name(params.codec));
            }
        }
    }
    Err(EngineError::UnsupportedMedia(match refused {
        Some(name) => format!("its audio is in {name}, which Clone Studio cannot decode"),
        None => "it has no audio track".into(),
    }))
}

/// Duration, rate, channels and codec of the first decodable audio track,
/// from the headers; when they do not say the duration (some MP3 and Ogg
/// files), from the packets' timestamps, read without decoding.
pub fn probe_media(path: &Path) -> Result<MediaProbe> {
    let priming_secs = File::open(path)
        .ok()
        .and_then(|mut f| mp4_priming_secs(&mut f))
        .unwrap_or(0.0);
    let mut format = open(path)?;
    let (track_id, decoder) = audio_track(format.as_ref())?;
    let container = format.format_info().short_name.to_string();
    let has_video = format
        .tracks()
        .iter()
        .any(|t| matches!(t.codec_params, Some(CodecParameters::Video(_))));
    let track = format
        .tracks()
        .iter()
        .find(|t| t.id == track_id)
        .cloned()
        .ok_or_else(|| decode_err("the audio track vanished"))?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .cloned()
        .ok_or_else(|| decode_err("the audio track has no parameters"))?;
    let codec = codec_name(params.codec);
    drop(decoder);
    let channels = params.channels.as_ref().map(|c| c.count()).unwrap_or(0);
    let mut sample_rate = params.sample_rate.unwrap_or(0);
    let from_header = track
        .time_base
        .zip(track.duration)
        .and_then(|(tb, d)| tb.calc_duration(d))
        .map(|t| t.as_secs_f64())
        .or_else(|| {
            let rate = params.sample_rate.filter(|r| *r > 0)?;
            track.num_frames.map(|n| n as f64 / f64::from(rate))
        })
        .filter(|d| d.is_finite() && *d > 0.0);
    let (duration_secs, duration_scanned) = match from_header {
        Some(d) => ((d - priming_secs).max(0.0), false),
        None => {
            let tb = track
                .time_base
                .ok_or_else(|| decode_err("the audio track has no time base"))?;
            let mut end = 0.0f64;
            loop {
                let packet = match format.next_packet() {
                    Ok(Some(p)) => p,
                    Ok(None) => break,
                    Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                        break;
                    }
                    Err(e) => return Err(decode_err(e)),
                };
                if packet.track_id != track_id {
                    continue;
                }
                let start = tb.calc_time(packet.pts).map(|t| t.as_secs_f64());
                let dur = tb.calc_duration(packet.dur).map(|t| t.as_secs_f64());
                if let (Some(s), Some(d)) = (start, dur) {
                    end = end.max(s + d);
                }
            }
            ((end - priming_secs).max(0.0), true)
        }
    };
    if sample_rate == 0 {
        // Some readers leave the rate to the decoder: decode one packet.
        let r = decode_with(path, 0.0, 0.05, priming_secs, false)?;
        sample_rate = r.sample_rate;
    }
    Ok(MediaProbe {
        duration_secs,
        sample_rate,
        channels,
        codec,
        container,
        has_video,
        duration_scanned,
    })
}

pub(crate) fn decode_with(
    path: &Path,
    start: f64,
    end: f64,
    priming_secs: f64,
    seek: bool,
) -> Result<DecodedRange> {
    decode_inner(
        path,
        start,
        end,
        priming_secs,
        seek,
        false,
        &CancellationToken::new(),
    )
}

fn decode_inner(
    path: &Path,
    start: f64,
    end: f64,
    priming_secs: f64,
    seek: bool,
    stereo: bool,
    cancel: &CancellationToken,
) -> Result<DecodedRange> {
    let width = if stereo { 2 } else { 1 };
    let mut format = open(path)?;
    let (track_id, mut decoder) = audio_track(format.as_ref())?;
    let time_base = format
        .tracks()
        .iter()
        .find(|t| t.id == track_id)
        .and_then(|t| t.time_base)
        .ok_or_else(|| decode_err("the audio track has no time base"))?;
    let default_track = format.default_track(TrackType::Audio).map(|t| t.id);
    log::debug!(
        "decoding track {track_id} (default {default_track:?}), priming {priming_secs:.4} s"
    );

    // File (media) time = presentation time + priming.
    if seek {
        let target = (start + priming_secs - PREROLL_SECS).max(0.0);
        let time = Time::try_from_secs_f64(target).ok_or_else(|| decode_err("bad seek time"))?;
        format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(track_id),
                },
            )
            .map_err(|e| EngineError::MediaDecode(format!("seek: {e}")))?;
        decoder.reset();
    }

    let mut rate = 0u32;
    let mut channels = 0usize;
    let mut out: Vec<f32> = Vec::new();
    // Presentation frame index of out[0], once the rate is known.
    let mut first_frame: Option<i64> = None;
    let mut interleaved: Vec<f32> = Vec::new();
    let mut packets = 0u64;
    loop {
        packets += 1;
        if packets.is_multiple_of(256) && cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            // A truncated tail: keep what was decoded.
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(decode_err(e)),
        };
        if packet.track_id != track_id {
            continue;
        }
        let pts_secs = time_base
            .calc_time(packet.pts)
            .map(|t| t.as_secs_f64())
            .unwrap_or(0.0);
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            // A damaged packet: skip it, the next one has its own timestamp.
            Err(SymError::DecodeError(e)) => {
                log::debug!("skipping a damaged packet: {e}");
                continue;
            }
            Err(e) => return Err(decode_err(e)),
        };
        if rate == 0 {
            rate = decoded.spec().rate();
            channels = decoded.spec().channels().count().max(1);
            if rate == 0 {
                return Err(decode_err("sample rate 0"));
            }
        }
        let frames = decoded.frames();
        if frames == 0 {
            continue;
        }
        interleaved.clear();
        decoded.copy_to_vec_interleaved(&mut interleaved);
        let ch = channels.min(interleaved.len() / frames).max(1);

        let r = rate as f64;
        let start_frame = (start * r).round() as i64;
        let end_frame = (end * r).round() as i64;
        let pkt_frame = ((pts_secs - priming_secs) * r).round() as i64;
        if pkt_frame >= end_frame {
            break;
        }
        for (i, frame) in interleaved.chunks_exact(ch).enumerate() {
            let f = pkt_frame + i as i64;
            if f < start_frame || f >= end_frame {
                continue;
            }
            let first = *first_frame.get_or_insert(f);
            // A packet skipped above leaves a hole; keep the timeline
            // straight by filling it with silence.
            let at = (f - first) as usize * width;
            if at > out.len() {
                out.resize(at, 0.0);
            }
            if at == out.len() {
                if stereo {
                    out.push(frame[0]);
                    out.push(frame[1.min(ch - 1)]);
                } else {
                    out.push(frame.iter().sum::<f32>() / ch as f32);
                }
            }
        }
    }
    if rate == 0 {
        return Err(decode_err("no audio could be decoded"));
    }
    Ok(DecodedRange {
        samples: out,
        sample_rate: rate,
        channels,
        priming_secs,
        seeked: seek,
    })
}

// ------------------------------------------------------------ MP4 edit list

/// Encoder delay of the first audio track of an MP4, from its edit list
/// (`moov/trak/edts/elst`, media time of the first non-empty edit, in the
/// track's `mdhd` timescale). symphonia 0.6 does not apply edit lists, so
/// without this every cut would come 1024 to 2112 samples (23 to 48 ms) early.
pub(crate) fn mp4_priming_secs<R: Read + Seek>(r: &mut R) -> Option<f64> {
    let len = r.seek(SeekFrom::End(0)).ok()?;
    r.seek(SeekFrom::Start(0)).ok()?;
    // Find moov among the top-level boxes without reading the media data.
    let mut pos = 0u64;
    while pos + 8 <= len {
        r.seek(SeekFrom::Start(pos)).ok()?;
        let (kind, header, size) = box_header(r, len - pos)?;
        if &kind == b"moov" {
            // A moov is a few hundred kB at most; refuse absurd sizes.
            let body = size.checked_sub(header)?;
            if body > 64 << 20 {
                return None;
            }
            let mut moov = vec![0u8; body as usize];
            r.read_exact(&mut moov).ok()?;
            return priming_in_moov(&moov);
        }
        pos += size;
    }
    None
}

/// Reads a box header at the current position: (type, header length, size).
fn box_header<R: Read>(r: &mut R, remaining: u64) -> Option<([u8; 4], u64, u64)> {
    let mut h = [0u8; 8];
    r.read_exact(&mut h).ok()?;
    let kind = [h[4], h[5], h[6], h[7]];
    let size32 = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
    let (header, size) = match size32 {
        0 => (8, remaining),
        1 => {
            let mut b = [0u8; 8];
            r.read_exact(&mut b).ok()?;
            (16, u64::from_be_bytes(b))
        }
        s => (8, s),
    };
    (size >= header && size <= remaining).then_some((kind, header, size))
}

/// Child boxes of a box body.
fn children(mut body: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    while body.len() >= 8 {
        let mut cur = std::io::Cursor::new(body);
        let Some((kind, header, size)) = box_header(&mut cur, body.len() as u64) else {
            break;
        };
        out.push((kind, &body[header as usize..size as usize]));
        body = &body[size as usize..];
    }
    out
}

fn child<'a>(body: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    children(body)
        .into_iter()
        .find(|(k, _)| k == kind)
        .map(|(_, b)| b)
}

fn be_u32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn be_u64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

fn priming_in_moov(moov: &[u8]) -> Option<f64> {
    let (timescale, edit) = children(moov)
        .into_iter()
        .filter(|(k, _)| k == b"trak")
        .find_map(|(_, trak)| audio_track_edit(trak))?;
    // Apple's encoders write no edit list but an iTunSMPB tag; its count is
    // in samples, and an audio track's timescale is its sample rate.
    let frames = edit.or_else(|| itunes_smpb_priming(moov)).unwrap_or(0);
    Some(frames as f64 / timescale as f64)
}

/// For an audio `trak`: its timescale and the media time of its first
/// non-empty edit, if it has an edit list.
fn audio_track_edit(trak: &[u8]) -> Option<(u32, Option<i64>)> {
    let mdia = child(trak, b"mdia")?;
    // hdlr: version/flags (4), pre_defined (4), handler_type (4).
    let hdlr = child(mdia, b"hdlr")?;
    if hdlr.get(8..12) != Some(b"soun") {
        return None;
    }
    // mdhd v0: vf(4) ctime(4) mtime(4) timescale(4); v1: vf(4) ctime(8) mtime(8) timescale(4).
    let mdhd = child(mdia, b"mdhd")?;
    let timescale = match mdhd.first()? {
        0 => be_u32(mdhd, 12)?,
        _ => be_u32(mdhd, 20)?,
    };
    if timescale == 0 {
        return None;
    }
    let Some(elst) = child(trak, b"edts").and_then(|e| child(e, b"elst")) else {
        return Some((timescale, None));
    };
    let version = *elst.first()?;
    let count = be_u32(elst, 4)? as usize;
    let entry = if version == 1 { 20 } else { 12 };
    for i in 0..count.min(16) {
        let at = 8 + i * entry;
        let media_time = if version == 1 {
            be_u64(elst, at + 8)? as i64
        } else {
            be_u32(elst, at + 4)? as i32 as i64
        };
        // -1 marks an empty edit (a delay before the track starts).
        if media_time >= 0 {
            return Some((timescale, Some(media_time)));
        }
    }
    Some((timescale, None))
}

/// The encoder delay in an iTunes `iTunSMPB` tag
/// (`moov/udta/meta/ilst/----`, value " 00000000 00000840 ..."): the second
/// hex field.
fn itunes_smpb_priming(moov: &[u8]) -> Option<i64> {
    let meta = child(child(moov, b"udta")?, b"meta")?;
    // ISO `meta` is a full box (4 bytes of version and flags), QuickTime's is not.
    let meta = if meta.get(4..8) == Some(b"hdlr") {
        meta
    } else {
        meta.get(4..)?
    };
    for (kind, item) in children(child(meta, b"ilst")?) {
        if &kind != b"----" {
            continue;
        }
        let parts = children(item);
        let name = parts.iter().find(|(k, _)| k == b"name")?.1;
        if name.get(4..) != Some(b"iTunSMPB") {
            continue;
        }
        // data: type (4), locale (4), then the text.
        let data = parts.iter().find(|(k, _)| k == b"data")?.1;
        let text = std::str::from_utf8(data.get(8..)?).ok()?;
        let priming = text.split_whitespace().nth(1)?;
        return i64::from_str_radix(priming, 16).ok().filter(|p| *p >= 0);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(body);
        v
    }

    fn trak(handler: &[u8; 4], timescale: u32, elst: Option<Vec<u8>>) -> Vec<u8> {
        let mut hdlr = vec![0u8; 8];
        hdlr.extend_from_slice(handler);
        hdlr.extend_from_slice(&[0u8; 12]);
        let mut mdhd = vec![0u8; 12];
        mdhd.extend_from_slice(&timescale.to_be_bytes());
        mdhd.extend_from_slice(&[0u8; 8]);
        let mdia = bx(b"mdia", &[bx(b"mdhd", &mdhd), bx(b"hdlr", &hdlr)].concat());
        let mut body = Vec::new();
        if let Some(e) = elst {
            body.extend(bx(b"edts", &bx(b"elst", &e)));
        }
        body.extend(mdia);
        bx(b"trak", &body)
    }

    fn elst_v0(entries: &[(u32, i32)]) -> Vec<u8> {
        let mut e = vec![0u8; 4];
        e.extend_from_slice(&(entries.len() as u32).to_be_bytes());
        for (dur, mt) in entries {
            e.extend_from_slice(&dur.to_be_bytes());
            e.extend_from_slice(&mt.to_be_bytes());
            e.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        }
        e
    }

    fn file(traks: Vec<Vec<u8>>) -> Cursor<Vec<u8>> {
        let mut f = bx(b"ftyp", b"M4A \0\0\0\0");
        f.extend(bx(b"free", &[0u8; 100]));
        f.extend(bx(b"moov", &traks.concat()));
        f.extend(bx(b"mdat", &[0u8; 1000]));
        Cursor::new(f)
    }

    #[test]
    fn reads_the_audio_edit_list() {
        let video = trak(b"vide", 90_000, Some(elst_v0(&[(1000, 3000)])));
        let audio = trak(b"soun", 44_100, Some(elst_v0(&[(500, -1), (90_000, 2112)])));
        let p = mp4_priming_secs(&mut file(vec![video, audio])).unwrap();
        assert!((p - 2112.0 / 44_100.0).abs() < 1e-12, "{p}");
        // Version 1 entries.
        let mut e = vec![1u8, 0, 0, 0];
        e.extend_from_slice(&1u32.to_be_bytes());
        e.extend_from_slice(&5000u64.to_be_bytes());
        e.extend_from_slice(&1024i64.to_be_bytes());
        e.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        let p = mp4_priming_secs(&mut file(vec![trak(b"soun", 48_000, Some(e))])).unwrap();
        assert!((p - 1024.0 / 48_000.0).abs() < 1e-12);
    }

    #[test]
    fn reads_the_itunes_priming_tag() {
        let mut data = vec![0u8, 0, 0, 1, 0, 0, 0, 0];
        data.extend_from_slice(b" 00000000 00000840 000002C0 0000000000020F00");
        let mut name = vec![0u8; 4];
        name.extend_from_slice(b"iTunSMPB");
        let mut mean = vec![0u8; 4];
        mean.extend_from_slice(b"com.apple.iTunes");
        let free = bx(
            b"----",
            &[bx(b"mean", &mean), bx(b"name", &name), bx(b"data", &data)].concat(),
        );
        let ilst = bx(b"ilst", &free);
        let hdlr = bx(b"hdlr", &[0u8; 25]);
        for full_box in [true, false] {
            let mut meta = if full_box { vec![0u8; 4] } else { vec![] };
            meta.extend(hdlr.clone());
            meta.extend(ilst.clone());
            let udta = bx(b"udta", &bx(b"meta", &meta));
            let moov = [trak(b"soun", 44_100, None), udta].concat();
            let mut f = bx(b"ftyp", b"M4A \0\0\0\0");
            f.extend(bx(b"moov", &moov));
            let p = mp4_priming_secs(&mut Cursor::new(f)).unwrap();
            assert!((p - 2112.0 / 44_100.0).abs() < 1e-12, "{p}");
        }
    }

    #[test]
    fn no_edit_list_means_no_priming() {
        assert_eq!(
            mp4_priming_secs(&mut file(vec![trak(b"soun", 44_100, None)])),
            Some(0.0)
        );
        assert_eq!(mp4_priming_secs(&mut file(vec![])), None);
        assert_eq!(
            mp4_priming_secs(&mut Cursor::new(b"garbage".to_vec())),
            None
        );
        // A box claiming more than the file holds.
        let mut bad = file(vec![trak(b"soun", 44_100, None)]).into_inner();
        bad[3] = 0xff;
        bad[2] = 0xff;
        assert_eq!(mp4_priming_secs(&mut Cursor::new(bad)), None);
    }

    #[test]
    fn unreadable_files_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.m4a");
        std::fs::write(&p, b"definitely not an mp4 file at all").unwrap();
        assert!(decode_range(&p, 0.0, 3.0).is_err());
        assert!(decode_range(&dir.path().join("missing.m4a"), 0.0, 3.0).is_err());
    }

    #[test]
    fn mp4_signature() {
        // The first bytes of a YouTube format-140 download and of afconvert's M4A.
        let dash = b"\x00\x00\x00\x18ftypdash\x00\x00\x00\x00iso6mp41";
        let apple = b"\x00\x00\x00\x1cftypM4A \x00\x00\x00\x00";
        assert!(starts_with_ftyp(&mut Cursor::new(&dash[..])));
        assert!(starts_with_ftyp(&mut Cursor::new(&apple[..])));
        assert!(!starts_with_ftyp(&mut Cursor::new(
            &b"\x1aE\xdf\xa3 webm"[..]
        )));
        assert!(!starts_with_ftyp(&mut Cursor::new(&b"ftyp"[..])));
        // Same result as the probe for a file that is not MP4 at all.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.m4a");
        std::fs::write(&p, b"\x00\x00\x00\x10ftypbroken").unwrap();
        assert!(decode_range(&p, 0.0, 3.0).is_err());
    }
}

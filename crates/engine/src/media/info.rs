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

//! Pure functions over what yt-dlp prints: the probe JSON, the format to
//! download, progress lines and error messages. No process, no network.

use crate::error::{EngineError, RangeOf, RangeProblem, Result, ms};
use serde::Deserialize;

/// Shortest and longest range accepted, as in api.ts. The reference rules
/// downstream (3 s minimum after trimming, first 20 s used) still apply.
pub const MIN_RANGE_SECS: f64 = 3.0;
pub const MAX_RANGE_SECS: f64 = 20.0;
/// Longest video accepted (4 hours).
pub const MAX_VIDEO_SECS: f64 = 4.0 * 3600.0;
/// Float noise from the UI (e.g. 20.000000001 s) is not a reason to refuse.
const RANGE_SLACK: f64 = 1e-3;
/// YouTube reports whole seconds while players report the exact length, so
/// an end marked in the last second may lie past `duration`. The decoder
/// stops at the real end.
const END_SLACK: f64 = 1.0;

/// The part of `yt-dlp --dump-single-json` we use.
#[derive(Debug, Clone, Deserialize)]
pub struct VideoInfo {
    pub id: String,
    /// `video` (or absent) for one item; `playlist`, `multi_video` for
    /// several.
    #[serde(default, rename = "_type")]
    pub kind: Option<String>,
    /// The extractor's class name ("Youtube", "Vimeo"), then its short name.
    #[serde(default)]
    pub extractor_key: Option<String>,
    #[serde(default)]
    pub extractor: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(default)]
    pub is_live: Option<bool>,
    /// `not_live`, `is_live`, `is_upcoming`, `was_live`, `post_live`.
    #[serde(default)]
    pub live_status: Option<String>,
    #[serde(default)]
    pub formats: Vec<FormatInfo>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FormatInfo {
    pub format_id: String,
    #[serde(default)]
    pub ext: Option<String>,
    #[serde(default)]
    pub acodec: Option<String>,
    #[serde(default)]
    pub vcodec: Option<String>,
    #[serde(default)]
    pub protocol: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub filesize: Option<f64>,
    #[serde(default)]
    pub filesize_approx: Option<f64>,
    #[serde(default)]
    pub abr: Option<f64>,
    #[serde(default)]
    pub height: Option<f64>,
    #[serde(default)]
    pub has_drm: Option<serde_json::Value>,
}

impl FormatInfo {
    fn acodec(&self) -> &str {
        self.acodec.as_deref().unwrap_or("none")
    }

    fn has_video(&self) -> bool {
        !matches!(self.vcodec.as_deref(), None | Some("none"))
    }

    fn has_audio(&self) -> bool {
        !matches!(self.acodec.as_deref(), None | Some("none"))
    }

    fn is_aac(&self) -> bool {
        self.acodec().starts_with("mp4a")
    }

    /// Audio only in a container and codec the decoder reads, other than
    /// AAC in MP4.
    fn other_decodable(&self) -> bool {
        if !self.has_audio() {
            return false;
        }
        let codec = self.acodec().split('.').next().unwrap_or("");
        let ext = self.ext.as_deref().unwrap_or("");
        matches!(
            (ext, codec),
            ("mp3", "mp3")
                | ("webm" | "ogg" | "oga" | "opus", "opus" | "vorbis")
                | ("flac", "flac")
                | ("wav", _)
        )
    }

    fn is_mp4(&self) -> bool {
        matches!(self.ext.as_deref(), Some("m4a" | "mp4"))
    }

    /// A single file over plain HTTP(S): not HLS/DASH manifests, not DRM.
    fn is_plain_download(&self) -> bool {
        let proto_ok = matches!(self.protocol.as_deref(), Some("https" | "http"));
        let drm = match &self.has_drm {
            None | Some(serde_json::Value::Null) | Some(serde_json::Value::Bool(false)) => false,
            Some(_) => true,
        };
        proto_ok && self.url.is_some() && !drm
    }

    /// Dynamic-range-compressed variant YouTube offers next to the original.
    fn is_drc(&self) -> bool {
        self.format_id.ends_with("-drc")
    }

    /// Size in bytes, exact or estimated.
    pub fn size(&self) -> Option<u64> {
        self.filesize
            .or(self.filesize_approx)
            .filter(|s| s.is_finite() && *s > 0.0)
            .map(|s| s as u64)
    }

    pub fn ext(&self) -> &str {
        self.ext.as_deref().unwrap_or("m4a")
    }

    /// For logs: "140 m4a mp4a.40.2 129 kbps".
    pub fn describe(&self) -> String {
        let mut s = format!("{} {} {}", self.format_id, self.ext(), self.acodec());
        if let Some(abr) = self.abr {
            s.push_str(&format!(" {abr:.0} kbps"));
        }
        if self.has_video() {
            s.push_str(" (with video)");
        }
        s
    }
}

impl VideoInfo {
    pub fn parse(json: &str) -> Result<Self> {
        serde_json::from_str(json)
            .map_err(|e| EngineError::YtDlp(format!("yt-dlp printed unexpected data ({e})")))
    }

    /// What the item is known by: its extractor and id. A playlist or a
    /// list of items is refused; an extractor or id that cannot be a key
    /// is yt-dlp printing something unexpected.
    pub fn key(&self) -> Result<super::MediaKey> {
        if matches!(self.kind.as_deref(), Some("playlist" | "multi_video")) {
            return Err(EngineError::PlaylistLink);
        }
        let extractor = self
            .extractor_key
            .as_deref()
            .or(self.extractor.as_deref())
            .unwrap_or("");
        // The generic extractor's key is "Generic"; its ids are the page's
        // own and may repeat across sites: keyed with the extractor all the
        // same, as yt-dlp's archive does.
        super::MediaKey::new(extractor, &self.id).ok_or_else(|| {
            EngineError::YtDlp(format!(
                "yt-dlp named the item with an unusable extractor or id ({extractor:?})"
            ))
        })
    }

    /// Refuses live streams and videos over [`MAX_VIDEO_SECS`].
    pub fn check_usable(&self) -> Result<f64> {
        let live = self.is_live == Some(true)
            || matches!(
                self.live_status.as_deref(),
                Some("is_live" | "is_upcoming" | "post_live")
            );
        if live {
            return Err(EngineError::LiveVideo);
        }
        let duration = self
            .duration
            .filter(|d| d.is_finite() && *d > 0.0)
            .ok_or_else(|| {
                EngineError::VideoUnavailable("the site does not give its length".into())
            })?;
        if duration > MAX_VIDEO_SECS {
            return Err(EngineError::VideoTooLong(duration));
        }
        Ok(duration)
    }

    /// The format to download, in yt-dlp's order (worst first, so the last
    /// match is yt-dlp's best by its own sort, which already prefers the
    /// original language track):
    /// 1. audio only, AAC in MP4/M4A, not the DRC variant;
    /// 2. the same, DRC allowed;
    /// 3. a muxed MP4 with AAC audio, lowest resolution (larger download,
    ///    same decoder).
    ///
    /// 4. an audio-only single file the decoder reads otherwise (MP3,
    ///    Opus or Vorbis in WebM or Ogg, FLAC, WAV): other sites often
    ///    offer only these.
    ///
    /// Streamed segments (HLS, DASH) are refused: without ffmpeg they
    /// would not be one file the decoder reads.
    pub fn choose_format(&self) -> Result<&FormatInfo> {
        let usable = |f: &&FormatInfo| f.is_plain_download() && f.is_mp4() && f.is_aac();
        let audio_only = |f: &&FormatInfo| usable(f) && !f.has_video();
        if let Some(f) = self
            .formats
            .iter()
            .rfind(|f| audio_only(f) && !f.is_drc())
            .or_else(|| self.formats.iter().rfind(audio_only))
        {
            return Ok(f);
        }
        if let Some(f) = self
            .formats
            .iter()
            .filter(|f| usable(f) && f.has_video())
            .min_by(|a, b| {
                let h = |f: &FormatInfo| f.height.unwrap_or(f64::MAX);
                h(a).total_cmp(&h(b))
            })
        {
            return Ok(f);
        }
        if let Some(f) = self
            .formats
            .iter()
            .rfind(|f| f.is_plain_download() && !f.has_video() && f.other_decodable())
        {
            return Ok(f);
        }
        let codecs: Vec<&str> = self
            .formats
            .iter()
            .filter(|f| f.has_audio() && f.is_plain_download())
            .map(|f| f.acodec().split('.').next().unwrap_or(""))
            .collect();
        let detail = if codecs.is_empty() {
            "it offers no audio that can be downloaded".to_string()
        } else {
            let mut c = codecs.clone();
            c.sort_unstable();
            c.dedup();
            format!("its audio is only offered as {}", c.join(", "))
        };
        Err(EngineError::UnsupportedMedia(detail))
    }
}

/// Checks a range before anything is downloaded (`duration: None`) and again
/// once the duration is known.
pub fn validate_range(start: f64, end: f64, duration: Option<f64>) -> Result<()> {
    validate_range_in(start, end, duration, RangeOf::Video)
}

/// [`validate_range`] for a range of `what` ("video", "file"), as the
/// message names it.
pub fn validate_range_in(start: f64, end: f64, duration: Option<f64>, what: RangeOf) -> Result<()> {
    if !(start.is_finite() && end.is_finite()) || start < 0.0 {
        return Err(EngineError::Range(RangeProblem::NotPositive));
    }
    let len = end - start;
    if !(MIN_RANGE_SECS - RANGE_SLACK..=MAX_RANGE_SECS + RANGE_SLACK).contains(&len) {
        return Err(EngineError::Range(RangeProblem::Length {
            len_ms: ms(len),
            min_secs: MIN_RANGE_SECS as u32,
            max_secs: MAX_RANGE_SECS as u32,
        }));
    }
    if let Some(d) = duration
        && end > d + END_SLACK
    {
        return Err(EngineError::Range(RangeProblem::EndsAfter {
            end_ms: ms(end),
            duration_ms: ms(d),
            what,
        }));
    }
    Ok(())
}

/// 75.4 -> "1:15", 3725 -> "1:02:05".
pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Marker of our `--progress-template` lines.
pub const PROGRESS_TAG: &str = "cs-progress";

/// The `--progress-template` argument: one machine-readable line per update,
/// `cs-progress <downloaded> <total> <estimate>` with `NA` for unknowns.
pub fn progress_template() -> String {
    format!(
        "download:{PROGRESS_TAG} %(progress.downloaded_bytes)s %(progress.total_bytes)s \
         %(progress.total_bytes_estimate)s"
    )
}

/// Byte counters from one of our progress lines: `(downloaded, total)`.
/// Anything else (yt-dlp's own messages, warnings) gives `None`.
pub fn parse_progress_line(line: &str) -> Option<(u64, Option<u64>)> {
    let rest = &line[line.find(PROGRESS_TAG)? + PROGRESS_TAG.len()..];
    let mut fields = rest.split_whitespace();
    let num = |s: Option<&str>| -> Option<u64> {
        let v: f64 = s?.parse().ok()?;
        (v.is_finite() && v >= 0.0).then_some(v as u64)
    };
    let downloaded = num(fields.next())?;
    let total = fields.next();
    let estimate = fields.next();
    Some((downloaded, num(total).or(num(estimate))))
}

/// What a failed yt-dlp run means for the user.
pub fn classify_failure(stderr: &str) -> EngineError {
    let line = stderr
        .lines()
        .rev()
        .find(|l| l.contains("ERROR:"))
        .or_else(|| stderr.lines().rev().find(|l| !l.trim().is_empty()))
        .unwrap_or("yt-dlp failed without a message");
    let reason = concise_reason(line);
    let lower = reason.to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| lower.contains(n));

    // Network first: "Unable to download webpage: <urlopen error ...>" is a
    // network failure, not an extractor bug.
    if has(&[
        "nodename nor servname",
        "name or service not known",
        "temporary failure in name resolution",
        "getaddrinfo failed",
        "failed to resolve",
        "network is unreachable",
        "no route to host",
        "connection refused",
        "connection reset",
        "timed out",
        "urlopen error",
        "connection aborted",
        "remote end closed connection",
        "no address associated",
    ]) {
        return EngineError::MediaNetwork(reason);
    }
    if has(&["unsupported url"]) {
        return EngineError::UnsupportedSite(reason);
    }
    // Removed, blocked, age or bot checks first: their messages also say
    // "sign in", but no account of the user's would be the answer.
    if has(&[
        "video unavailable",
        "sign in to confirm your age",
        "age-restricted",
        "age restricted",
        "inappropriate for some users",
        "not available in your country",
        "blocked it in your country",
        "not made this video available in your country",
        "geo restrict",
        "has been removed",
        "account associated with this video has been terminated",
        "premieres in",
        "live event will begin",
        "copyright",
        "not a bot",
        "this video is not available",
        "video is no longer available",
        "requires payment",
        "unavailable video",
    ]) {
        return EngineError::VideoUnavailable(reason);
    }
    if has(&[
        "private video",
        "this video is private",
        "members-only",
        "join this channel",
        "login required",
        "logged-in",
        "logged in",
        "requires authentication",
        "authentication is required",
        "use --username",
        "use --cookies",
        "subscriber",
        "sign in",
        "log in",
    ]) {
        return EngineError::LoginRequired(reason);
    }
    EngineError::YtDlp(reason)
}

/// "ERROR: [youtube] aqz-KE-bpKQ: Private video. Sign in..." ->
/// "Private video. Sign in...", at most 200 characters.
fn concise_reason(line: &str) -> String {
    let mut s = line.trim();
    if let Some(i) = s.find("ERROR:") {
        s = s[i + "ERROR:".len()..].trim_start();
    }
    if s.starts_with('[')
        && let Some(i) = s.find("] ")
    {
        s = &s[i + 2..];
        // "<video id>: " after the extractor name.
        if let Some((head, tail)) = s.split_once(": ")
            && !head.contains(' ')
        {
            s = tail;
        }
    }
    let s = s.trim().trim_end_matches('.');
    if s.chars().count() > 200 {
        let cut: String = s.chars().take(200).collect();
        format!("{cut}...")
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(id: &str, ext: &str, acodec: &str, vcodec: &str) -> serde_json::Value {
        serde_json::json!({
            "format_id": id, "ext": ext, "acodec": acodec, "vcodec": vcodec,
            "protocol": "https", "url": "https://example.invalid/x", "filesize": 1000,
        })
    }

    fn info(formats: Vec<serde_json::Value>) -> VideoInfo {
        serde_json::from_value(serde_json::json!({
            "id": "aqz-KE-bpKQ", "title": "t", "duration": 120, "live_status": "not_live",
            "formats": formats,
        }))
        .unwrap()
    }

    #[test]
    fn picks_aac_audio_only_and_skips_drc() {
        let i = info(vec![
            fmt("sb0", "mhtml", "none", "none"),
            fmt("139", "m4a", "mp4a.40.5", "none"),
            fmt("249", "webm", "opus", "none"),
            fmt("140-drc", "m4a", "mp4a.40.2", "none"),
            fmt("140", "m4a", "mp4a.40.2", "none"),
            fmt("251", "webm", "opus", "none"),
            fmt("18", "mp4", "mp4a.40.2", "avc1.42001E"),
            fmt("137", "mp4", "none", "avc1.640028"),
        ]);
        assert_eq!(i.choose_format().unwrap().format_id, "140");
        // DRC is still better than nothing.
        let i = info(vec![fmt("140-drc", "m4a", "mp4a.40.2", "none")]);
        assert_eq!(i.choose_format().unwrap().format_id, "140-drc");
    }

    #[test]
    fn falls_back_to_the_smallest_muxed_mp4() {
        let mut big = fmt("22", "mp4", "mp4a.40.2", "avc1");
        big["height"] = 720.into();
        let mut small = fmt("18", "mp4", "mp4a.40.2", "avc1");
        small["height"] = 360.into();
        let i = info(vec![small, big, fmt("251", "webm", "opus", "none")]);
        assert_eq!(i.choose_format().unwrap().format_id, "18");
    }

    #[test]
    fn skips_manifests_drm_and_missing_urls() {
        let mut hls = fmt("233", "mp4", "mp4a.40.2", "none");
        hls["protocol"] = "m3u8_native".into();
        let mut drm = fmt("140", "m4a", "mp4a.40.2", "none");
        drm["has_drm"] = true.into();
        let mut no_url = fmt("141", "m4a", "mp4a.40.2", "none");
        no_url.as_object_mut().unwrap().remove("url");
        let mut hls_opus = fmt("250", "webm", "opus", "none");
        hls_opus["protocol"] = "m3u8_native".into();
        let i = info(vec![
            hls,
            drm,
            no_url,
            hls_opus,
            fmt("x", "mka", "ac-3", "none"),
        ]);
        let e = i.choose_format().unwrap_err();
        assert!(e.to_string().contains("ac-3"), "{e}");
    }

    #[test]
    fn other_decodable_audio_comes_after_aac_and_the_rest_is_explained() {
        // Opus in WebM, MP3: taken when no AAC is offered (other sites).
        let i = info(vec![fmt("251", "webm", "opus", "none")]);
        assert_eq!(i.choose_format().unwrap().format_id, "251");
        let i = info(vec![
            fmt("mp3", "mp3", "mp3", "none"),
            fmt("140", "m4a", "mp4a.40.2", "none"),
        ]);
        assert_eq!(i.choose_format().unwrap().format_id, "140");
        let i = info(vec![fmt("x", "mka", "ac-3", "none")]);
        let e = i.choose_format().unwrap_err();
        assert!(matches!(e, EngineError::UnsupportedMedia(_)));
        assert!(e.to_string().contains("only offered as ac-3"), "{e}");
        let i = info(vec![]);
        assert!(
            i.choose_format()
                .unwrap_err()
                .to_string()
                .contains("no audio")
        );
        let i = info(vec![fmt("x", "webm", "vorbis", "avc1")]);
        assert!(
            i.choose_format()
                .unwrap_err()
                .to_string()
                .contains("vorbis")
        );
    }

    #[test]
    fn live_and_long_videos_are_refused() {
        let mut i = info(vec![]);
        assert_eq!(i.check_usable().unwrap(), 120.0);
        i.live_status = Some("is_live".into());
        assert!(matches!(i.check_usable(), Err(EngineError::LiveVideo)));
        i.live_status = Some("was_live".into());
        assert!(
            i.check_usable().is_ok(),
            "a finished stream is a normal video"
        );
        i.is_live = Some(true);
        assert!(matches!(i.check_usable(), Err(EngineError::LiveVideo)));
        i.is_live = None;
        i.live_status = Some("is_upcoming".into());
        assert!(matches!(i.check_usable(), Err(EngineError::LiveVideo)));
        i.live_status = None;
        i.duration = Some(4.0 * 3600.0);
        assert!(i.check_usable().is_ok());
        i.duration = Some(4.0 * 3600.0 + 1.0);
        let e = i.check_usable().unwrap_err();
        assert!(e.to_string().contains("4 hours"), "{e}");
        i.duration = None;
        assert!(i.check_usable().is_err());
    }

    #[test]
    fn parses_real_shaped_probe_json() {
        let json = r#"{"id":"aqz-KE-bpKQ","title":"Big Buck Bunny","duration":634,
            "is_live":false,"live_status":"not_live","extra":{"nested":[1,2]},
            "formats":[{"format_id":"140","ext":"m4a","acodec":"mp4a.40.2","vcodec":"none",
            "protocol":"https","url":"https://x","filesize":10264950,"abr":129.475,
            "has_drm":false,"fragments":null}]}"#;
        let i = VideoInfo::parse(json).unwrap();
        assert_eq!(i.check_usable().unwrap(), 634.0);
        let f = i.choose_format().unwrap();
        assert_eq!(f.size(), Some(10_264_950));
        assert_eq!(f.describe(), "140 m4a mp4a.40.2 129 kbps");
        assert!(VideoInfo::parse("not json").is_err());
    }

    #[test]
    fn range_rules() {
        assert!(validate_range(0.0, 3.0, None).is_ok());
        assert!(validate_range(10.0, 30.0, None).is_ok());
        assert!(validate_range(10.0, 30.000_000_1, None).is_ok());
        assert!(validate_range(10.0, 12.999_9, None).is_ok());
        for (s, e) in [
            (0.0, 2.9),
            (10.0, 30.1),
            (5.0, 5.0),
            (6.0, 5.0),
            (-1.0, 4.0),
            (f64::NAN, 10.0),
            (0.0, f64::INFINITY),
        ] {
            let err = validate_range(s, e, None).unwrap_err();
            assert!(matches!(err, EngineError::Range(_)), "{s}..{e}");
        }
        let err = validate_range(0.0, 2.0, None).unwrap_err().to_string();
        assert!(
            err.contains("2.0 s long") && err.contains("3 to 20"),
            "{err}"
        );
        // Duration known: the end must lie in the video (one second of slack
        // for YouTube's whole-second durations).
        assert!(validate_range(100.0, 115.0, Some(120.0)).is_ok());
        assert!(validate_range(105.5, 120.9, Some(120.0)).is_ok());
        let err = validate_range(110.0, 125.0, Some(120.0))
            .unwrap_err()
            .to_string();
        assert_eq!(
            err,
            "The selection ends at 2:05 but the video is 2:00 long."
        );
        assert!(validate_range(200.0, 210.0, Some(120.0)).is_err());
    }

    #[test]
    fn clock_format() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(75.4), "1:15");
        assert_eq!(clock(3725.0), "1:02:05");
    }

    #[test]
    fn progress_lines() {
        assert_eq!(
            parse_progress_line("cs-progress 1024 4096 NA"),
            Some((1024, Some(4096)))
        );
        assert_eq!(
            parse_progress_line("cs-progress 1024 NA 5000.75"),
            Some((1024, Some(5000)))
        );
        assert_eq!(parse_progress_line("cs-progress 0 NA NA"), Some((0, None)));
        assert_eq!(
            parse_progress_line("[download] cs-progress 77 88 99\r"),
            Some((77, Some(88)))
        );
        assert_eq!(parse_progress_line("cs-progress NA NA NA"), None);
        assert_eq!(parse_progress_line("cs-progress"), None);
        assert_eq!(parse_progress_line("cs-progress -5 10 NA"), None);
        assert_eq!(parse_progress_line("[download]  12.5% of 10.00MiB"), None);
        assert_eq!(parse_progress_line(""), None);
        assert!(progress_template().starts_with("download:cs-progress %(progress."));
    }

    #[test]
    fn failures_are_classified() {
        let cases: &[(&str, &str, &str)] = &[
            (
                "WARNING: x\nERROR: [youtube] aqz-KE-bpKQ: Private video. Sign in if you've been granted access to this video",
                "login",
                "Private video. Sign in",
            ),
            (
                "ERROR: [youtube] aqz-KE-bpKQ: Video unavailable. This video has been removed by the uploader",
                "unavailable",
                "Video unavailable.",
            ),
            (
                "ERROR: [youtube] aqz-KE-bpKQ: Sign in to confirm your age. This video may be inappropriate for some users.",
                "unavailable",
                "Sign in to confirm your age.",
            ),
            (
                "ERROR: [youtube] aqz-KE-bpKQ: The uploader has not made this video available in your country",
                "unavailable",
                "available in your country",
            ),
            (
                "ERROR: [youtube] aqz-KE-bpKQ: Sign in to confirm you\u{2019}re not a bot. Use --cookies-from-browser",
                "unavailable",
                "not a bot",
            ),
            (
                "ERROR: [youtube] aqz-KE-bpKQ: Unable to download API page: <urlopen error [Errno 8] nodename nor servname provided, or not known> (caused by TransportError(...))",
                "network",
                "Unable to download API page",
            ),
            (
                "ERROR: [youtube] aqz-KE-bpKQ: Unable to download webpage: The read operation timed out",
                "network",
                "timed out",
            ),
            (
                "ERROR: [youtube] aqz-KE-bpKQ: Unable to extract yt initial data; please report this issue on https://github.com/yt-dlp/yt-dlp/issues",
                "yt-dlp",
                "Unable to extract",
            ),
            (
                "ERROR: unable to download video data: HTTP Error 403: Forbidden",
                "yt-dlp",
                "HTTP Error 403",
            ),
            (
                "ERROR: Unsupported URL: https://media.example.org/page",
                "unsupported",
                "Unsupported URL",
            ),
            (
                "ERROR: [vimeo] 123: This video requires authentication. Use --username and --password",
                "login",
                "requires authentication",
            ),
            ("Traceback...\nKeyError: 'x'", "yt-dlp", "KeyError"),
            ("", "yt-dlp", "without a message"),
        ];
        for (stderr, kind, needle) in cases {
            let e = classify_failure(stderr);
            let got = match &e {
                EngineError::VideoUnavailable(_) => "unavailable",
                EngineError::MediaNetwork(_) => "network",
                EngineError::YtDlp(_) => "yt-dlp",
                EngineError::LoginRequired(_) => "login",
                EngineError::UnsupportedSite(_) => "unsupported",
                _ => "other",
            };
            assert_eq!(got, *kind, "{stderr}");
            let msg = e.to_string();
            assert!(msg.contains(needle), "{msg}");
            assert!(
                !msg.contains("ERROR:") && !msg.contains("[youtube]"),
                "{msg}"
            );
        }
        // yt-dlp failures suggest an update.
        assert!(
            classify_failure("ERROR: boom")
                .to_string()
                .contains("Updating yt-dlp")
        );
        let long = format!("ERROR: {}", "x".repeat(500));
        assert!(classify_failure(&long).to_string().len() < 400);
    }
}

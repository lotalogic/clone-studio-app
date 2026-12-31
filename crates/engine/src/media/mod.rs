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

//! Reference audio from a video or audio link (any site yt-dlp reads,
//! `url.rs`): yt-dlp downloads the audio track (probe first, then one
//! format the decoder reads, kept in the download memory), symphonia
//! decodes the requested range to mono `f32`. Or from one of the user's own
//! files (`file.rs`), decoded by the same code. No ffmpeg, no Tauri, no
//! cs-audio: the caller turns the samples into a clip.
//!
//! Entry points: [`MediaImporter::import_range`] (also
//! `Engine::import_video_audio`), [`probe_audio_file`] and
//! [`import_file_range`] (also `Engine::import_file_audio`).

mod cache;
mod decode;
mod file;
mod info;
pub mod ogg_opus;
mod url;
mod ytdlp;

pub use cache::CachedVideo;
pub use decode::{
    DecodedRange, MediaProbe, SUPPORTED_EXTENSIONS, SUPPORTED_FORMATS, decode_range,
    decode_range_cancellable, decode_range_stereo, probe_media,
};
pub use file::{
    AudioFileInfo, FileStamp, ImportedFile, ListenCache, MAX_AUDIO_FILE_BYTES, MAX_FILE_SECS,
    MAX_WHOLE_LISTEN_SECS, file_stamp, import_file_range, listen_whole_file,
    listen_whole_file_cached, preview_file_range, probe_audio_file,
};
pub use info::{
    MAX_RANGE_SECS, MAX_VIDEO_SECS, MIN_RANGE_SECS, VideoInfo, classify_failure, clock,
    parse_progress_line, validate_range, validate_range_in,
};
pub use url::{MediaKey, MediaLink, VideoId, find_link, parse_media_link, parse_youtube_url};

/// The extractor YouTube's items belong to.
pub fn url_youtube() -> &'static str {
    url::YOUTUBE
}
pub use ytdlp::{YT_DLP_DOWNLOAD_VERSION, YT_DLP_MIN_VERSION};

use crate::error::{EngineError, Result};
use crate::progress::{ImportProgress, ImportStage, Throttle};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
use ytdlp::RunError;

pub type ImportProgressFn<'a> = &'a (dyn Fn(ImportProgress) + Send + Sync);

#[derive(Debug, Clone)]
pub struct MediaOptions {
    /// Use this yt-dlp instead of searching for one.
    pub yt_dlp_path: Option<PathBuf>,
    /// A download that receives nothing for this long is killed.
    pub stall_timeout: Duration,
    /// The probe (reading the video's information) is killed after this
    /// long without output.
    pub probe_timeout: Duration,
    /// Complete videos kept in the cache.
    pub max_cached_videos: usize,
    /// Where yt-dlp releases are downloaded from (tests point it elsewhere).
    pub yt_dlp_release_base: String,
    /// How a link's host name is checked before yt-dlp runs (tests: fixed
    /// addresses, no network).
    pub name_check: crate::net_guard::NameCheck,
}

impl Default for MediaOptions {
    fn default() -> Self {
        Self {
            yt_dlp_path: None,
            stall_timeout: Duration::from_secs(60),
            probe_timeout: Duration::from_secs(90),
            // The download memory bounds the videos by size
            // (`downloads.maxGb`); this only bounds a bare importer.
            max_cached_videos: usize::MAX,
            yt_dlp_release_base: ytdlp::YT_DLP_RELEASES.to_string(),
            name_check: crate::net_guard::NameCheck::System,
        }
    }
}

/// The audio of one range, mono at the file's sample rate.
#[derive(Debug, Clone)]
pub struct ImportedAudio {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    /// The item: yt-dlp's extractor and its id on the site.
    pub key: MediaKey,
    /// The link as handed to yt-dlp (canonical for YouTube, normalised
    /// otherwise).
    pub link: String,
    pub title: Option<String>,
    pub video_duration_secs: f64,
    /// The yt-dlp format used, e.g. "140 m4a mp4a.40.2 129 kbps".
    pub format: String,
    /// False when the audio came from the cache.
    pub downloaded: bool,
    /// Size of the cached audio file.
    pub file_bytes: u64,
    /// Time spent probing and downloading (0 from the cache).
    pub download_secs: f64,
    pub decode_secs: f64,
    /// The audio file's name in the cache (`<id>.m4a`).
    pub media_file: String,
}

impl ImportedAudio {
    pub fn duration_secs(&self) -> f64 {
        self.samples.len() as f64 / self.sample_rate as f64
    }
}

/// The longest range the voices of a video are isolated from at once.
pub const MAX_ISOLATION_SECS: f64 = 600.0;

/// [`MediaImporter::import_stereo_range`]'s result: interleaved stereo.
#[derive(Debug, Clone)]
pub struct ImportedStereo {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    /// The range decoded (the end clamped to the video).
    pub start_secs: f64,
    pub end_secs: f64,
    pub key: MediaKey,
    pub link: String,
    pub title: Option<String>,
    pub video_duration_secs: f64,
    /// False when the audio came from the cache.
    pub downloaded: bool,
    /// The audio file's name in the cache, its size and yt-dlp's format.
    pub media_file: String,
    pub file_bytes: u64,
    pub format: String,
}

/// A long range: positive times, 3 s to [`MAX_ISOLATION_SECS`].
pub fn validate_long_range(start: f64, end: f64) -> Result<()> {
    if !(start.is_finite() && end.is_finite()) || start < 0.0 || end - start < MIN_RANGE_SECS {
        return Err(EngineError::InvalidRange(
            "The range must start at a positive time and last at least 3 seconds.".into(),
        ));
    }
    if end - start > MAX_ISOLATION_SECS + 0.5 {
        return Err(EngineError::InvalidRange(format!(
            "The range is {}; choose at most {}.",
            clock(end - start),
            clock(MAX_ISOLATION_SECS)
        )));
    }
    Ok(())
}

/// Downloads with yt-dlp into `<root>/downloads/media` and decodes ranges.
/// Imports run one at a time.
pub struct MediaImporter {
    root: PathBuf,
    options: MediaOptions,
    yt_dlp: Mutex<Option<PathBuf>>,
    busy: tokio::sync::Mutex<()>,
}

fn emit(
    progress: ImportProgressFn<'_>,
    stage: ImportStage,
    bytes: Option<(u64, Option<u64>)>,
    message: impl Into<Option<String>>,
) {
    progress(ImportProgress {
        stage,
        downloaded_bytes: bytes.map(|b| b.0),
        total_bytes: bytes.and_then(|b| b.1),
        message: message.into(),
    });
}

/// yt-dlp output templates treat `%` as a field marker.
fn escape_template(path: &Path) -> String {
    path.to_string_lossy().replace('%', "%%")
}

impl MediaImporter {
    pub fn new(root: impl Into<PathBuf>, options: MediaOptions) -> Self {
        Self {
            root: root.into(),
            options,
            yt_dlp: Mutex::new(None),
            busy: tokio::sync::Mutex::new(()),
        }
    }

    /// The videos' audio, in the download memory (`downloads/media`).
    pub fn cache_dir(&self) -> PathBuf {
        self.root
            .join(crate::downloads::DIR)
            .join(crate::downloads::MEDIA_DIR)
    }

    /// Where yt-dlp goes when it has to be downloaded (`<root>/bin`).
    pub fn bundled_yt_dlp_path(&self) -> PathBuf {
        ytdlp::bundled_path(&self.root)
    }

    /// yt-dlp's own cache (player code it has analysed), kept under the root.
    fn yt_dlp_cache_dir(&self) -> PathBuf {
        self.root.join("cache").join("yt-dlp")
    }

    /// Deletes every cached video. Blocking; meant for app start, when no
    /// import runs.
    pub fn clear_cache(&self) -> std::io::Result<()> {
        cache::clear(&self.cache_dir())
    }

    fn remembered_yt_dlp(&self) -> Option<PathBuf> {
        self.yt_dlp
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn remember_yt_dlp(&self, p: Option<PathBuf>) {
        *self.yt_dlp.lock().unwrap_or_else(|e| e.into_inner()) = p;
    }

    /// The explicit path, else a recent enough yt-dlp on PATH or in the usual
    /// install locations, else one downloaded earlier into `<root>/bin`, else
    /// a fresh download of the pinned release (checksum verified).
    pub async fn find_or_install_yt_dlp(
        &self,
        progress: ImportProgressFn<'_>,
        cancel: &CancellationToken,
    ) -> Result<PathBuf> {
        if let Some(p) = self.remembered_yt_dlp().filter(|p| p.is_file()) {
            return Ok(p);
        }
        let min = ytdlp::fmt_version(YT_DLP_MIN_VERSION);
        if let Some(p) = &self.options.yt_dlp_path {
            return match ytdlp::version(p).await {
                Some(v) if v >= YT_DLP_MIN_VERSION => {
                    self.remember_yt_dlp(Some(p.clone()));
                    Ok(p.clone())
                }
                Some(v) => Err(EngineError::YtDlpUnavailable(format!(
                    "{} is version {}; {min} or newer is needed",
                    p.display(),
                    ytdlp::fmt_version(v)
                ))),
                None => Err(EngineError::YtDlpUnavailable(format!(
                    "{} does not run",
                    p.display()
                ))),
            };
        }
        for candidate in ytdlp::candidates(&self.root) {
            match ytdlp::version(&candidate).await {
                Some(v) if v >= YT_DLP_MIN_VERSION => {
                    log::info!(
                        "using yt-dlp {} at {}",
                        ytdlp::fmt_version(v),
                        candidate.display()
                    );
                    self.remember_yt_dlp(Some(candidate.clone()));
                    return Ok(candidate);
                }
                Some(v) => log::info!(
                    "ignoring yt-dlp {} at {} (older than {min})",
                    ytdlp::fmt_version(v),
                    candidate.display()
                ),
                None => log::info!("ignoring {} (does not run)", candidate.display()),
            }
        }
        let message = format!("Downloading yt-dlp {YT_DLP_DOWNLOAD_VERSION}");
        log::info!("{message}");
        emit(progress, ImportStage::Preparing, None, message.clone());
        let on_bytes = |done: u64, total: Option<u64>| {
            emit(
                progress,
                ImportStage::Preparing,
                Some((done, total)),
                message.clone(),
            )
        };
        let p = ytdlp::download(
            &self.root,
            &self.options.yt_dlp_release_base,
            &on_bytes,
            cancel,
        )
        .await?;
        self.remember_yt_dlp(Some(p.clone()));
        Ok(p)
    }

    /// Arguments every run gets: no user configuration, no plugins, no
    /// cookies (from a file or a browser) and no `.netrc` (never the user's
    /// accounts), no command run after a download, caches under the root,
    /// one item only, no ffmpeg post-processing.
    fn base_args(&self) -> Vec<String> {
        vec![
            "--ignore-config".into(),
            "--no-plugin-dirs".into(),
            "--no-cookies".into(),
            "--no-cookies-from-browser".into(),
            "--no-exec".into(),
            "--no-playlist".into(),
            "--cache-dir".into(),
            self.yt_dlp_cache_dir().to_string_lossy().into_owned(),
            "--socket-timeout".into(),
            "30".into(),
            "--retries".into(),
            "3".into(),
            "--fixup".into(),
            "never".into(),
            "--no-mtime".into(),
        ]
    }

    /// Downloads (or takes from the cache) the audio of the YouTube video at
    /// `url` and decodes `[start, end]` seconds of it to mono. See
    /// `importReferenceFromVideo` in api.ts for the rules.
    pub async fn import_range(
        &self,
        url: &str,
        start: f64,
        end: f64,
        progress: ImportProgressFn<'_>,
        cancel: &CancellationToken,
    ) -> Result<ImportedAudio> {
        self.import_range_with(url, start, end, false, progress, cancel)
            .await
    }

    /// [`MediaImporter::import_range`]; `fresh`: downloads again even when
    /// the audio is cached (the new file replaces the old one only once it
    /// is complete: a failed download keeps it).
    pub async fn import_range_with(
        &self,
        url: &str,
        start: f64,
        end: f64,
        fresh: bool,
        progress: ImportProgressFn<'_>,
        cancel: &CancellationToken,
    ) -> Result<ImportedAudio> {
        let link = parse_media_link(url)?;
        validate_range(start, end, None)?;
        let _busy = tokio::select! {
            _ = cancel.cancelled() => return Err(EngineError::Cancelled),
            g = self.busy.lock() => g,
        };
        emit(progress, ImportStage::Preparing, None, None);
        let t0 = Instant::now();
        let got = self
            .obtain(&link, fresh, (start, end, false), progress, cancel)
            .await?;
        let (media, meta, downloaded, key) = (got.media, got.meta, got.downloaded, got.key);
        if !downloaded {
            log::info!("media {key}: using the cached audio ({})", meta.format);
            emit(
                progress,
                ImportStage::Preparing,
                None,
                "Using the audio downloaded earlier".to_string(),
            );
        }
        let download_secs = if downloaded {
            t0.elapsed().as_secs_f64()
        } else {
            0.0
        };
        validate_range(start, end, Some(meta.duration_secs))?;
        if cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }

        emit(
            progress,
            ImportStage::Extracting,
            None,
            format!("Extracting {} to {}", clock(start), clock(end)),
        );
        let t1 = Instant::now();
        let path = media.clone();
        let decoded = blocking(move || decode_range(&path, start, end)).await??;
        let decode_secs = t1.elapsed().as_secs_f64();
        if cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
        if decoded.duration_secs() < MIN_RANGE_SECS - 0.05 {
            return Err(EngineError::Range(
                crate::error::RangeProblem::TooLittleAudio {
                    found_ms: crate::error::ms(decoded.duration_secs()),
                    start_ms: crate::error::ms(start),
                    end_ms: crate::error::ms(end),
                    what: crate::error::RangeOf::Video,
                },
            ));
        }
        let file_bytes = tokio::fs::metadata(&media)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        log::info!(
            "media {key}: {:.2} s extracted at {} Hz from {} ch (priming {:.1} ms, seek {}) in {:.2} s",
            decoded.duration_secs(),
            decoded.sample_rate,
            decoded.channels,
            decoded.priming_secs * 1000.0,
            decoded.seeked,
            decode_secs
        );
        Ok(ImportedAudio {
            samples: decoded.samples,
            sample_rate: decoded.sample_rate,
            key,
            link: link.for_yt_dlp(),
            title: meta.title,
            video_duration_secs: meta.duration_secs,
            format: meta.format,
            downloaded,
            file_bytes,
            download_secs,
            decode_secs,
            media_file: file_name(&media),
        })
    }

    /// The video's audio in stereo, `[start, end]` clamped to the video,
    /// float as decoded (an AAC decode can exceed full scale: kept, never
    /// clipped), for the voice separator. A long range: up to
    /// [`MAX_ISOLATION_SECS`]. Downloads (or takes from the cache) the whole
    /// audio track like [`MediaImporter::import_range`].
    pub async fn import_stereo_range(
        &self,
        url: &str,
        start: f64,
        end: f64,
        progress: ImportProgressFn<'_>,
        cancel: &CancellationToken,
    ) -> Result<ImportedStereo> {
        self.import_stereo_range_with(url, start, end, false, progress, cancel)
            .await
    }

    /// [`MediaImporter::import_stereo_range`]; `fresh` as in
    /// [`MediaImporter::import_range_with`].
    pub async fn import_stereo_range_with(
        &self,
        url: &str,
        start: f64,
        end: f64,
        fresh: bool,
        progress: ImportProgressFn<'_>,
        cancel: &CancellationToken,
    ) -> Result<ImportedStereo> {
        let link = parse_media_link(url)?;
        validate_long_range(start, end)?;
        let _busy = tokio::select! {
            _ = cancel.cancelled() => return Err(EngineError::Cancelled),
            g = self.busy.lock() => g,
        };
        emit(progress, ImportStage::Preparing, None, None);
        let got = self
            .obtain(&link, fresh, (start, end, true), progress, cancel)
            .await?;
        let (media, meta, downloaded, key) = (got.media, got.meta, got.downloaded, got.key);
        let file_bytes = tokio::fs::metadata(&media)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        let end = end.min(meta.duration_secs);
        if end - start < MIN_RANGE_SECS {
            return Err(EngineError::InvalidRange(format!(
                "The video is {} long: there is not enough of it after {}.",
                clock(meta.duration_secs),
                clock(start)
            )));
        }
        emit(
            progress,
            ImportStage::Extracting,
            None,
            format!("Extracting {} to {}", clock(start), clock(end)),
        );
        let (path, c2) = (media.clone(), cancel.clone());
        let decoded = blocking(move || decode_range_stereo(&path, start, end, &c2)).await??;
        Ok(ImportedStereo {
            samples: decoded.samples,
            sample_rate: decoded.sample_rate,
            start_secs: start,
            end_secs: end,
            key,
            link: link.for_yt_dlp(),
            title: meta.title,
            video_duration_secs: meta.duration_secs,
            downloaded,
            media_file: file_name(&media),
            file_bytes,
            format: meta.format,
        })
    }

    /// The item's audio from the cache, else downloaded. `range`: the
    /// range asked and whether it is a long one (isolation). A link that
    /// is not YouTube has its host checked first (public addresses only).
    async fn obtain(
        &self,
        link: &MediaLink,
        fresh: bool,
        range: (f64, f64, bool),
        progress: ImportProgressFn<'_>,
        cancel: &CancellationToken,
    ) -> Result<Obtained> {
        let dir = self.cache_dir();
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| EngineError::io(&dir, e))?;
        if let MediaLink::Other(u) = link {
            check_host(u, &self.options.name_check).await?;
        }
        let remembered = link.remembered();
        let (dir2, known, l2) = (dir.clone(), link.known_key(), remembered.clone());
        let cached = blocking(move || match known {
            Some(k) => cache::lookup(&dir2, &k),
            None => cache::lookup_link(&dir2, &l2),
        })
        .await?;
        let replaced = cached.as_ref().filter(|_| fresh).map(|c| c.0.clone());
        if let Some((media, meta)) = cached.filter(|_| !fresh)
            && let Some(key) = meta.media_key()
        {
            return Ok(Obtained {
                media,
                meta,
                downloaded: false,
                key,
            });
        }
        let got = self
            .download(link, fresh, range, &dir, progress, cancel)
            .await?;
        if got.downloaded {
            drop_replaced(replaced, &got.media).await;
        }
        Ok(got)
    }

    /// Probes the link, then downloads one format of it (or, when the
    /// probe names an item already cached by another link and `fresh` is
    /// not set, takes that one and remembers this link for it).
    async fn download(
        &self,
        link: &MediaLink,
        fresh: bool,
        (start, end, long): (f64, f64, bool),
        dir: &Path,
        progress: ImportProgressFn<'_>,
        cancel: &CancellationToken,
    ) -> Result<Obtained> {
        let yt_dlp = self.find_or_install_yt_dlp(progress, cancel).await?;
        let target = link.for_yt_dlp();

        // Probe: identity, duration, live status and formats, before any
        // download.
        emit(
            progress,
            ImportStage::Preparing,
            None,
            "Reading the video information".to_string(),
        );
        let mut cmd = ytdlp::command(&yt_dlp);
        cmd.args(self.base_args())
            .args(["--dump-single-json", "--skip-download", "--"])
            .arg(&target);
        let out = self
            .run(
                cmd,
                true,
                self.options.probe_timeout,
                false,
                &mut |_, _| false,
                cancel,
                &yt_dlp,
            )
            .await?;
        if !out.status.success() {
            return Err(classify_failure(&out.stderr_tail));
        }
        let json = out
            .stdout
            .iter()
            .rev()
            .find(|l| l.trim_start().starts_with('{'))
            .ok_or_else(|| classify_failure(&out.stderr_tail))?
            .clone();
        let info = VideoInfo::parse(&json)?;
        let key = info.key()?;
        if let Some(known) = link.known_key()
            && known != key
        {
            return Err(EngineError::YtDlp(format!("asked for {known}, got {key}")));
        }
        let stem = key.stem();
        let remembered = link.remembered();
        if !fresh {
            let (dir2, k2) = (dir.to_path_buf(), key.clone());
            if let Some((media, mut meta)) = blocking(move || cache::lookup(&dir2, &k2)).await? {
                meta.add_link(&remembered);
                let (dir2, m2) = (dir.to_path_buf(), meta.clone());
                blocking(move || cache::store(&dir2, &m2))
                    .await?
                    .map_err(|e| EngineError::io(dir, e))?;
                return Ok(Obtained {
                    media,
                    meta,
                    downloaded: false,
                    key,
                });
            }
        }
        let duration = info.check_usable()?;
        if long {
            if start >= duration {
                return Err(EngineError::InvalidRange(format!(
                    "The video is {} long: it ends before {}.",
                    clock(duration),
                    clock(start)
                )));
            }
        } else {
            validate_range(start, end, Some(duration))?;
        }
        let format = info.choose_format()?;
        let title = info.title.clone();
        log::info!(
            "media {key}: {}, format {}",
            clock(duration),
            format.describe()
        );
        emit(
            progress,
            ImportStage::Preparing,
            None,
            format!(
                "{} ({})",
                title.as_deref().unwrap_or("Video"),
                clock(duration)
            ),
        );

        // Download that one format from the probe's data (no second
        // extraction), into a .part name renamed once complete.
        let ext = format.ext().to_string();
        let info_file = dir.join(format!(".{stem}.info.json"));
        tokio::fs::write(&info_file, json.as_bytes())
            .await
            .map_err(|e| EngineError::io(&info_file, e))?;
        let final_path = cache::media_path(dir, &stem, &ext);
        let part = dir.join(format!("{stem}.{ext}.part"));

        let mut cmd = ytdlp::command(&yt_dlp);
        cmd.args(self.base_args())
            .args([
                "--continue",
                "--newline",
                "--progress",
                "--progress-template",
            ])
            .arg(info::progress_template())
            .args(["-f", &format.format_id, "-o"])
            .arg(escape_template(&part))
            .arg("--load-info-json")
            .arg(&info_file);
        let total = format.size();
        emit(
            progress,
            ImportStage::Downloading,
            Some((0, total)),
            format!("Downloading the audio ({})", format.describe()),
        );
        let mut throttle = Throttle::new(Duration::from_millis(150));
        let mut last = (0u64, total);
        let mut on_line = |line: &str, is_err: bool| -> bool {
            if let Some((done, t)) = info::parse_progress_line(line) {
                let progressed = done > last.0;
                last = (done, t.or(last.1));
                if throttle.ready() {
                    emit(progress, ImportStage::Downloading, Some(last), None);
                }
                return progressed;
            }
            if is_err {
                log::info!(target: "cs_engine::yt_dlp", "{line}");
            } else {
                log::debug!(target: "cs_engine::yt_dlp", "{line}");
            }
            false
        };
        let result = self
            .run(
                cmd,
                false,
                self.options.stall_timeout,
                true,
                &mut on_line,
                cancel,
                &yt_dlp,
            )
            .await;
        let _ = tokio::fs::remove_file(&info_file).await;
        let out = result?;
        if !out.status.success() {
            return Err(classify_failure(&out.stderr_tail));
        }
        if !tokio::fs::try_exists(&part).await.unwrap_or(false) {
            return Err(EngineError::YtDlp(format!(
                "it reported success but {} is missing",
                part.display()
            )));
        }
        tokio::fs::rename(&part, &final_path)
            .await
            .map_err(|e| EngineError::io(&final_path, e))?;
        let size = tokio::fs::metadata(&final_path)
            .await
            .map(|m| m.len())
            .unwrap_or(last.0);
        emit(
            progress,
            ImportStage::Downloading,
            Some((size, Some(size))),
            None,
        );
        let mut meta = CachedVideo {
            id: stem.clone(),
            key: Some(key.as_key()),
            links: Vec::new(),
            title,
            duration_secs: duration,
            ext,
            format: format.describe(),
        };
        meta.add_link(&remembered);
        let (dir2, meta2, keep, stem2) = (
            dir.to_path_buf(),
            meta.clone(),
            self.options.max_cached_videos,
            stem.clone(),
        );
        blocking(move || {
            cache::store(&dir2, &meta2).map_err(|e| EngineError::io(&dir2, e))?;
            cache::bound(&dir2, keep.max(1), Some(&stem2));
            Ok::<_, EngineError>(())
        })
        .await??;
        Ok(Obtained {
            media: final_path,
            meta,
            downloaded: true,
            key,
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn run(
        &self,
        cmd: tokio::process::Command,
        keep_stdout: bool,
        idle: Duration,
        progress_only: bool,
        on_line: &mut (dyn FnMut(&str, bool) -> bool + Send),
        cancel: &CancellationToken,
        yt_dlp: &Path,
    ) -> Result<ytdlp::RunOutput> {
        ytdlp::run(cmd, keep_stdout, idle, progress_only, on_line, cancel)
            .await
            .map_err(|e| match e {
                RunError::Cancelled => EngineError::Cancelled,
                RunError::Stalled(d) => {
                    EngineError::MediaNetwork(format!("nothing was received for {} s", d.as_secs()))
                }
                RunError::Spawn(e) => {
                    self.remember_yt_dlp(None);
                    EngineError::YtDlpUnavailable(format!(
                        "could not run {}: {e}",
                        yt_dlp.display()
                    ))
                }
                RunError::Wait(e) => EngineError::Internal(format!("waiting for yt-dlp: {e}")),
            })
    }
}

/// What [`MediaImporter::obtain`] found or downloaded.
struct Obtained {
    media: PathBuf,
    meta: CachedVideo,
    downloaded: bool,
    key: MediaKey,
}

/// The link's host resolved: public addresses only, else refused before
/// yt-dlp runs. yt-dlp resolves the name again itself and follows
/// redirects on its own (see AGENTS.md): this check stops a link typed or
/// pasted to the local network, not a server that redirects there.
async fn check_host(u: &::url::Url, how: &crate::net_guard::NameCheck) -> Result<()> {
    use crate::net_guard::{LookupRefused, UrlRefused, resolve_public};
    match resolve_public(u, how).await {
        Ok(()) => Ok(()),
        Err(LookupRefused::Refused(UrlRefused::Private)) => Err(EngineError::LinkNotPublic),
        Err(LookupRefused::Refused(_)) => Err(EngineError::InvalidVideoUrl),
        Err(LookupRefused::Unresolved(why)) => Err(EngineError::MediaNetwork(why)),
    }
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A fresh download under another extension (m4a then mp4): the file it
/// replaced goes.
async fn drop_replaced(old: Option<PathBuf>, new: &Path) {
    if let Some(old) = old.filter(|o| o != new) {
        let _ = tokio::fs::remove_file(old).await;
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| EngineError::Internal(format!("background task failed: {e}")))
}

#[cfg(test)]
mod tests;

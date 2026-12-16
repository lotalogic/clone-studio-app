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

use std::path::PathBuf;

/// Every error the engine reports. Messages are written for the end user;
/// the Tauri layer can forward `to_string()` as is.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("Cancelled.")]
    Cancelled,

    #[error("Network error while {context}: {source}")]
    Network {
        context: String,
        #[source]
        source: reqwest::Error,
    },

    #[error("Download of {file} failed: {reason}")]
    Download { file: String, reason: String },

    #[error("Could not read or write {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("The {0} model is not downloaded yet. Run setup first.")]
    ModelMissing(&'static str),

    /// A voice model (weights or runtime) is not installed. `ModelId` names it.
    #[error("The {} model is not installed. Install it from the model list first.", .0.display_name())]
    ModelNotInstalled(crate::registry::ModelId),

    #[error("{} cannot speak this language (\"{language}\").", .model.display_name())]
    LanguageUnsupported {
        model: crate::registry::ModelId,
        language: String,
    },

    #[error("{} does not clone voices: it speaks with its preset voices only.", .0.display_name())]
    CloningUnsupported(crate::registry::ModelId),

    #[error("{} is not a model that can be installed or removed this way.", .0.display_name())]
    NotRemovable(crate::registry::ModelId),

    #[error("{} has no preset voice {:?}.", .0.display_name(), .1)]
    UnknownPreset(crate::registry::ModelId, String),

    /// A gated Hugging Face file could not be fetched: no token, a token
    /// the Hub refused, or an account that has not accepted the terms.
    #[error("{file}: {reason}")]
    HfAccess {
        file: String,
        reason: HfAccessReason,
    },

    /// The model clones, but its cloning parts (gated) are not installed.
    #[error("{} is installed for its ready-made voices only: cloning needs its gated files, which need a Hugging Face token whose account accepted the model's terms. Add the token in Settings, then install the model again.", .0.display_name())]
    CloningNotInstalled(crate::registry::ModelId),

    /// The voice's language has no installed component of its model.
    #[error("{} is not installed for {:?}: add that language from the Models screen or ask the assistant.", .0.display_name(), .1)]
    LanguageNotInstalled(crate::registry::ModelId, String),

    /// A model that would not fit in memory now; nothing was unloaded.
    #[error(
        "Not enough memory to load {}: it needs about {}, and {} is available now (counting what loading it would free). Close other applications or use a lighter model.",
        .model.display_name(), crate::facts::gb(*.needed_bytes), crate::facts::gb(*.available_bytes)
    )]
    TtsInsufficientMemory {
        model: crate::registry::ModelId,
        needed_bytes: u64,
        available_bytes: u64,
    },

    #[error("The {} model needs the text of the reference recording.", .0.display_name())]
    TranscriptRequired(crate::registry::ModelId),

    /// Installing a model's native runtime failed (development stopgap: the
    /// runtime is copied from a local build).
    #[error("Installing the {model} runtime failed: {reason}")]
    RuntimeInstall { model: &'static str, reason: String },

    /// This build of the app holds no runtime for the model and none can
    /// be fetched for this platform. `detail` is for a developer (the
    /// variable to set, how to build it): the log's, never the user's.
    #[error(
        "Installing the {model} runtime failed: this build of the app has no {model} runtime. {detail}"
    )]
    RuntimeNotInBuild { model: &'static str, detail: String },

    /// A downloaded or copied file does not match its pinned SHA-256.
    #[error("Download of {file} failed: the file is corrupt (checksum mismatch); try again")]
    Corrupt { file: String },

    #[error("The reference recording cannot be used: {0}")]
    InvalidReference(String),

    #[error("Could not find or install uv: {0}")]
    UvUnavailable(String),

    #[error("Installing the Python environment failed: {0}")]
    PythonEnv(String),

    #[error("The Python environment is not installed yet. Run setup first.")]
    PythonEnvMissing,

    #[error("The voice engine could not start: {0}")]
    SidecarStart(String),

    /// A start abandoned because the engine is shutting down (app exit, or
    /// the model unloaded meanwhile): expected, not a failure to report.
    #[error("The voice engine was stopped while it started.")]
    StoppedWhileStarting,

    #[error("The voice engine stopped unexpectedly{}", fmt_detail(.0))]
    SidecarCrashed(String),

    #[error("The voice engine sent an invalid message: {0}")]
    Protocol(String),

    /// An error raised by the sidecar while running a request.
    #[error("{message}")]
    Sidecar { kind: String, message: String },

    #[error("No cloned voice exists for language \"{0}\". Record a reference first.")]
    VoiceMissing(String),

    #[error("This voice does not exist any more.")]
    VoiceNotFound(String),

    /// The voice keeps no original audio (cloned before it was kept, or
    /// made without a recording): it cannot be made again from it.
    #[error("This voice keeps no original recording to clone it again from.")]
    NoOriginal(String),

    #[error("Invalid voice name: {0}.")]
    InvalidVoiceName(String),

    /// A voice of this name already exists with this model: a new one is
    /// made only by overwriting it (the user's explicit choice) or under
    /// another name.
    #[error(
        "A voice named \"{name}\" already exists with {}: choose another name.",
        .model.display_name()
    )]
    VoiceNameTaken {
        name: String,
        model: crate::registry::ModelId,
    },

    /// An overwrite named a voice that does not have the new voice's name
    /// and model: nothing is replaced.
    #[error("This voice cannot be overwritten by a voice of another name or model.")]
    NotOverwritable(String),

    /// A per-voice setting out of its range, unknown, or not for this
    /// voice's model (`tuning.rs`).
    #[error("Invalid voice setting: {0}.")]
    InvalidTuning(String),

    /// Speech-to-text runtime failure (load or inference).
    #[error("Transcription failed: {0}")]
    Stt(String),

    #[error("Unknown speech-to-text model: {0:?}.")]
    UnknownSttModel(String),

    /// The file of this speech-to-text model (its name) is not on disk.
    #[error("The {0} speech-to-text model is not installed. Install it from the Models tab first.")]
    SttModelNotInstalled(String),

    #[error("{0} is the speech-to-text model in use. Select another one before removing it.")]
    SttModelActive(String),

    #[error("{0} is the only speech-to-text model installed, so it cannot be removed.")]
    LastSttModel(String),

    #[error(
        "This is not a video or audio link Clone Studio can use. Paste an https link to a video or audio page, such as https://www.youtube.com/watch?v=..."
    )]
    InvalidVideoUrl,

    /// The link's host is on the user's machine or local network (or a
    /// name resolving there): never handed to yt-dlp.
    #[error(
        "This link points to this computer or the local network, which Clone Studio does not download from."
    )]
    LinkNotPublic,

    /// A playlist, a channel or a page listing several items.
    #[error("This link is a playlist or a list of videos; paste the link of one video or audio.")]
    PlaylistLink,

    /// The site wants a signed-in account (yt-dlp's reason).
    #[error(
        "This video needs a signed-in account, and Clone Studio does not use your accounts: {0}"
    )]
    LoginRequired(String),

    /// yt-dlp has no extractor for the link (its reason).
    #[error("No video or audio could be found at this link: {0}")]
    UnsupportedSite(String),

    /// A full sentence, e.g. "The range is 12:00; choose at most 10:00."
    /// (Not in the language files yet: see [`EngineError::Range`].)
    #[error("{0}")]
    InvalidRange(String),

    /// A selection or listening range the user chose that cannot be used,
    /// typed so that the layer showing it says it in the user's language
    /// (cs-server `ApiError::shown`); the English text is for the model
    /// and the logs.
    #[error("{0}")]
    Range(RangeProblem),

    #[error("This video is {} long; only videos up to 4 hours can be used.", crate::media::clock(*.0))]
    VideoTooLong(f64),

    #[error(
        "Live streams cannot be used. Wait until the stream has ended and the site has processed it."
    )]
    LiveVideo,

    /// yt-dlp's reason, e.g. "Private video. Sign in if you've been granted access".
    #[error("This video cannot be downloaded: {0}")]
    VideoUnavailable(String),

    #[error("Could not reach the site. Check your internet connection. ({0})")]
    MediaNetwork(String),

    /// yt-dlp failed for a reason that usually means it is out of date.
    #[error(
        "yt-dlp failed: {0}. Updating yt-dlp usually fixes this (`yt-dlp -U`, or your package manager if you installed it with one)."
    )]
    YtDlp(String),

    #[error("yt-dlp is needed to download videos and could not be found or installed: {0}")]
    YtDlpUnavailable(String),

    #[error("This video cannot be used: {0}.")]
    UnsupportedMedia(String),

    #[error("Could not decode the audio: {0}")]
    MediaDecode(String),

    /// The user's file (its path) is not there any more.
    #[error("The file {} cannot be found: it may have been moved, renamed or deleted.", .0.display())]
    AudioFileMissing(PathBuf),

    #[error(
        "This file is {} GB; files up to {} GB can be used.",
        .0 / 1_000_000_000,
        crate::media::MAX_AUDIO_FILE_BYTES / 1_000_000_000
    )]
    AudioFileTooLarge(u64),

    /// `name` is the file's name, `reason` a clause such as "its audio is in
    /// AMR, which Clone Studio cannot decode".
    #[error(
        "{name} cannot be used: {reason}. Clone Studio reads {}.",
        crate::media::SUPPORTED_FORMATS
    )]
    UnsupportedAudioFile { name: String, reason: String },

    #[error("This file is {} long; only files up to 4 hours can be used.", crate::media::clock(*.0))]
    AudioFileTooLong(f64),

    #[error("No cleaning model is installed yet.")]
    NoCleaner,

    #[error("Unknown cleaning model: {0:?}.")]
    UnknownCleaner(String),

    #[error("Cleaning the audio failed: {0}")]
    CleanerFailed(String),

    /// No preview the engine generated has this id (expired cache, or not
    /// a preview at all).
    #[error(
        "This ready-made voice's sample is not available any more. Listen to the voice again, then add it."
    )]
    DesignedPreviewNotFound(String),

    #[error("Unknown ready-made voice: {0:?}.")]
    UnknownDesignCard(String),

    #[error("Unknown language model: {0:?}.")]
    UnknownLlmModel(String),

    /// The file of this language model (its name) is not on disk.
    #[error(
        "The {0} language model is not installed. Install it from the Assistant settings first."
    )]
    LlmModelNotInstalled(&'static str),

    #[error(
        "The local language model runtime (llama.cpp) is not installed. Install a language model first."
    )]
    LlmRuntimeMissing,

    #[error("No prebuilt llama.cpp runtime is available for this platform yet.")]
    LlmRuntimeUnsupported,

    #[error("The local language model could not start: {0}")]
    LlmStart(String),

    /// Refused before loading: the model would not fit in memory now.
    #[error(
        "Not enough free memory to load the local language model ({}). Close some apps, or use a hosted model.",
        .0.describe()
    )]
    LlmInsufficientMemory(crate::llm::MemoryShortfall),

    /// No speaker verification model is registered or installed: the
    /// "owner's voice only" filter cannot run (everything else does).
    #[error("No speaker recognition model is installed yet.")]
    NoSpeakerModel,

    #[error("Speaker recognition failed: {0}")]
    Speaker(String),

    /// The voice separator (or its environment) is not installed.
    #[error("The voice separator {0} is not installed.")]
    SeparatorNotInstalled(String),

    #[error(
        "Not enough free memory to separate the voices: it needs about {}, {} is available. Close other applications and try again.",
        crate::facts::gb(*.needed_bytes), crate::facts::gb(*.available_bytes)
    )]
    SeparatorInsufficientMemory {
        needed_bytes: u64,
        available_bytes: u64,
    },

    /// Isolating the voices of a video failed (a tool's own failure).
    #[error("{0}")]
    Isolation(String),

    #[error("No speech was found in this part of the video.")]
    IsolationNoSpeech,

    #[error("No voice could be told apart in this part of the video.")]
    IsolationNoVoices,

    /// An edit that cannot be made (`crate::edit`).
    #[error(transparent)]
    Edit(#[from] crate::edit::EditError),

    #[error("Internal error: {0}")]
    Internal(String),
}

fn fmt_detail(detail: &str) -> String {
    if detail.is_empty() {
        ".".to_string()
    } else {
        format!(": {detail}")
    }
}

impl EngineError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    pub(crate) fn network(context: impl Into<String>, source: reqwest::Error) -> Self {
        Self::Network {
            context: context.into(),
            source,
        }
    }
}

pub type Result<T, E = EngineError> = std::result::Result<T, E>;

/// What is wrong with a range of a file or a video, in numbers (whole
/// milliseconds, so that it compares exactly). Its `Display` is English;
/// cs-server renders it from the language files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeProblem {
    /// A start or end that is negative or not a number.
    NotPositive,
    /// A selection of `len_ms`, outside `min_secs` to `max_secs`.
    Length {
        len_ms: u64,
        min_secs: u32,
        max_secs: u32,
    },
    /// The selection ends at `end_ms` after the end of the file or video.
    EndsAfter {
        end_ms: u64,
        duration_ms: u64,
        what: RangeOf,
    },
    /// Only `found_ms` of audio between `start_ms` and `end_ms`.
    TooLittleAudio {
        found_ms: u64,
        start_ms: u64,
        end_ms: u64,
        what: RangeOf,
    },
    /// No audio at all between `start_ms` and `end_ms`.
    NoAudio { start_ms: u64, end_ms: u64 },
    /// A listen of a selection longer than `max_secs`.
    ListenTooLong { max_secs: u32 },
}

/// What is wrong with a video or audio link, typed so that the layer
/// showing it says it in the user's language (cs-server
/// `ApiError::shown`, `media_range.toml` `[texts.link]`); yt-dlp's own
/// English stays in the logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaProblem {
    /// Not an https link to a page (or not a link at all).
    NotALink,
    /// A link to this computer or the local network.
    NotPublic,
    /// A playlist or a channel, not one item.
    Playlist,
    /// A live stream (or one not started).
    Live,
    /// The site wants a signed-in account.
    LoginRequired,
    /// Nothing yt-dlp can read at that link.
    UnsupportedSite,
    /// Private, removed, blocked in the country, age-restricted...
    Unavailable,
    /// Longer than the longest accepted (`max_secs`).
    TooLong { secs: u64, max_secs: u64 },
    /// The site could not be reached.
    Network,
    /// No audio in a form the decoder reads.
    NoUsableAudio,
    /// yt-dlp failed, or is missing.
    Tool,
}

impl EngineError {
    /// The link problem this failure is, when it is one.
    pub fn media_problem(&self) -> Option<MediaProblem> {
        Some(match self {
            Self::InvalidVideoUrl => MediaProblem::NotALink,
            Self::LinkNotPublic => MediaProblem::NotPublic,
            Self::PlaylistLink => MediaProblem::Playlist,
            Self::LiveVideo => MediaProblem::Live,
            Self::LoginRequired(_) => MediaProblem::LoginRequired,
            Self::UnsupportedSite(_) => MediaProblem::UnsupportedSite,
            Self::VideoUnavailable(_) => MediaProblem::Unavailable,
            Self::VideoTooLong(s) => MediaProblem::TooLong {
                secs: s.max(0.0).round() as u64,
                max_secs: crate::media::MAX_VIDEO_SECS as u64,
            },
            Self::MediaNetwork(_) => MediaProblem::Network,
            Self::UnsupportedMedia(_) => MediaProblem::NoUsableAudio,
            Self::YtDlp(_) | Self::YtDlpUnavailable(_) => MediaProblem::Tool,
            _ => return None,
        })
    }
}

/// A failure of the engine's work that is neither a range nor a link,
/// typed so that the layer showing it says it in the user's language
/// (cs-server `ApiError::shown`, `media_range.toml` `work_*`); the English
/// `Display` of the error stays for the model and the logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkProblem {
    /// The voice separator would not fit in memory now.
    SeparatorMemory {
        needed_bytes: u64,
        available_bytes: u64,
    },
    /// A model would not fit in memory now (a voice model, the local
    /// language model).
    ModelMemory,
    /// The voice separator is not installed.
    SeparatorMissing,
    /// The speaker model (CAM++) is not installed.
    SpeakerModelMissing,
    /// No speech in the part asked.
    NoSpeech,
    /// Speech, but no voice told apart.
    NoVoices,
    Cancelled,
    /// A model or file download failed (network).
    Network,
    /// A file of the app could not be read or written.
    Disk,
    /// The audio could not be decoded.
    Decode,
    /// The speech-to-text model failed or is missing.
    Transcription,
    /// A model's process failed (start, crash, environment).
    ProcessFailed,
    /// The user's file is not there any more.
    FileMissing,
    /// The user's file is not in a format the decoder reads.
    FileUnsupported,
    /// The user's file is over the size or length limit.
    FileTooBig,
}

impl EngineError {
    /// The work problem this failure is, when it is one.
    pub fn work_problem(&self) -> Option<WorkProblem> {
        Some(match self {
            Self::SeparatorInsufficientMemory {
                needed_bytes,
                available_bytes,
            } => WorkProblem::SeparatorMemory {
                needed_bytes: *needed_bytes,
                available_bytes: *available_bytes,
            },
            Self::TtsInsufficientMemory { .. } | Self::LlmInsufficientMemory(_) => {
                WorkProblem::ModelMemory
            }
            Self::SeparatorNotInstalled(_) => WorkProblem::SeparatorMissing,
            Self::NoSpeakerModel => WorkProblem::SpeakerModelMissing,
            Self::IsolationNoSpeech => WorkProblem::NoSpeech,
            Self::IsolationNoVoices => WorkProblem::NoVoices,
            Self::Cancelled => WorkProblem::Cancelled,
            Self::Network { .. } | Self::Download { .. } | Self::Corrupt { .. } => {
                WorkProblem::Network
            }
            Self::Io { .. } => WorkProblem::Disk,
            Self::MediaDecode(_) => WorkProblem::Decode,
            Self::Stt(_) | Self::SttModelNotInstalled(_) => WorkProblem::Transcription,
            Self::SidecarStart(_)
            | Self::SidecarCrashed(_)
            | Self::Protocol(_)
            | Self::Sidecar { .. }
            | Self::PythonEnv(_)
            | Self::PythonEnvMissing
            | Self::UvUnavailable(_)
            | Self::Isolation(_)
            | Self::Speaker(_) => WorkProblem::ProcessFailed,
            Self::AudioFileMissing(_) => WorkProblem::FileMissing,
            Self::UnsupportedAudioFile { .. } => WorkProblem::FileUnsupported,
            Self::AudioFileTooLarge(_) | Self::AudioFileTooLong(_) => WorkProblem::FileTooBig,
            _ => return None,
        })
    }
}

/// Why an install failed, for the failures a user can do something about:
/// each has a text of its own in the language files, so the English
/// `Display` (written for the log) is not what the user reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallProblem {
    /// This build of the app holds no runtime for the model.
    RuntimeNotInBuild,
    /// A download did not complete.
    Network,
    /// The disk is full.
    DiskFull,
    /// A file of the app could not be read or written.
    Disk,
    /// A file does not match its pinned checksum.
    Checksum,
}

impl EngineError {
    /// The install problem this failure is, when it is one. The others
    /// (a Hugging Face refusal, which has its own reasons; a runtime's
    /// build or archive problems; the Python environment; an internal
    /// error) have no text of their own yet.
    pub fn install_problem(&self) -> Option<InstallProblem> {
        Some(match self {
            Self::RuntimeNotInBuild { .. } => InstallProblem::RuntimeNotInBuild,
            Self::Network { .. } | Self::Download { .. } => InstallProblem::Network,
            Self::Io { source, .. } if source.kind() == std::io::ErrorKind::StorageFull => {
                InstallProblem::DiskFull
            }
            Self::Io { .. } => InstallProblem::Disk,
            Self::Corrupt { .. } => InstallProblem::Checksum,
            _ => return None,
        })
    }
}

/// What a range is cut from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeOf {
    File,
    Video,
}

/// Seconds to whole milliseconds (negative and NaN: 0).
pub fn ms(secs: f64) -> u64 {
    if secs.is_finite() && secs > 0.0 {
        (secs * 1000.0).round() as u64
    } else {
        0
    }
}

impl std::fmt::Display for RangeProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use crate::media::clock;
        let s = |ms: u64| ms as f64 / 1000.0;
        let what = |w: RangeOf| match w {
            RangeOf::File => "file",
            RangeOf::Video => "video",
        };
        match *self {
            Self::NotPositive => write!(
                f,
                "The start and end of the selection must be positive times."
            ),
            Self::Length {
                len_ms,
                min_secs,
                max_secs,
            } => write!(
                f,
                "The selection is {:.1} s long; choose {min_secs} to {max_secs} seconds.",
                s(len_ms)
            ),
            Self::EndsAfter {
                end_ms,
                duration_ms,
                what: w,
            } => write!(
                f,
                "The selection ends at {} but the {} is {} long.",
                clock(s(end_ms)),
                what(w),
                clock(s(duration_ms))
            ),
            Self::TooLittleAudio {
                found_ms,
                start_ms,
                end_ms,
                what: w,
            } => write!(
                f,
                "Only {:.1} s of audio was found between {} and {}; choose a range inside the {}.",
                s(found_ms),
                clock(s(start_ms)),
                clock(s(end_ms)),
                what(w)
            ),
            Self::NoAudio { start_ms, end_ms } => write!(
                f,
                "No audio was found between {} and {}.",
                clock(s(start_ms)),
                clock(s(end_ms))
            ),
            Self::ListenTooLong { max_secs } => {
                write!(f, "Choose up to {max_secs} seconds to listen to.")
            }
        }
    }
}

/// Why a gated Hugging Face download was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HfAccessReason {
    /// No Hugging Face token is set.
    TokenMissing,
    /// The Hub refused the token (401).
    TokenInvalid,
    /// The token's account has not accepted the model's terms (403, or
    /// the Hub's `GatedRepo` answer).
    TermsNotAccepted,
}

impl std::fmt::Display for HfAccessReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::TokenMissing => {
                "this file needs a Hugging Face token: add yours in Settings (Hugging Face) after accepting the model's terms on its page"
            }
            Self::TokenInvalid => {
                "Hugging Face refused the token: check it in Settings (Hugging Face)"
            }
            Self::TermsNotAccepted => {
                "the Hugging Face account of this token has not accepted the model's terms: accept them on the model's page, then try again"
            }
        })
    }
}

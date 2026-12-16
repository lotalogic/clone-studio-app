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

//! The engine's range and link failures (`cs_engine::RangeProblem`,
//! `cs_engine::MediaProblem`) in the user's language, from the language
//! files (`media_range.toml`).

use cs_engine::{MediaProblem, RangeOf, RangeProblem, WorkProblem};
use cs_lang::{Lang, tr};

fn secs(ms: u64) -> f64 {
    ms as f64 / 1000.0
}

fn clock(ms: u64) -> String {
    cs_engine::media::clock(secs(ms))
}

/// `r` said in `lang`.
pub fn range_text(lang: Lang, r: RangeProblem) -> String {
    let one = |ms: u64| cs_lang::decimal(lang, secs(ms), 1);
    match r {
        RangeProblem::NotPositive => tr!(lang, media_range::NOT_POSITIVE),
        RangeProblem::Length {
            len_ms,
            min_secs,
            max_secs,
        } => tr!(
            lang,
            media_range::LENGTH,
            secs = one(len_ms),
            min = min_secs,
            max = max_secs
        ),
        RangeProblem::EndsAfter {
            end_ms,
            duration_ms,
            what,
        } => match what {
            RangeOf::File => tr!(
                lang,
                media_range::ENDS_AFTER_FILE,
                end = clock(end_ms),
                length = clock(duration_ms)
            ),
            RangeOf::Video => tr!(
                lang,
                media_range::ENDS_AFTER_VIDEO,
                end = clock(end_ms),
                length = clock(duration_ms)
            ),
        },
        RangeProblem::TooLittleAudio {
            found_ms,
            start_ms,
            end_ms,
            what,
        } => match what {
            RangeOf::File => tr!(
                lang,
                media_range::TOO_LITTLE_FILE,
                secs = one(found_ms),
                start = clock(start_ms),
                end = clock(end_ms)
            ),
            RangeOf::Video => tr!(
                lang,
                media_range::TOO_LITTLE_VIDEO,
                secs = one(found_ms),
                start = clock(start_ms),
                end = clock(end_ms)
            ),
        },
        RangeProblem::NoAudio { start_ms, end_ms } => tr!(
            lang,
            media_range::NO_AUDIO,
            start = clock(start_ms),
            end = clock(end_ms)
        ),
        RangeProblem::ListenTooLong { max_secs } => {
            tr!(lang, media_range::LISTEN_TOO_LONG, max = max_secs)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_failures_are_said_in_the_users_language() {
        let r = RangeProblem::ListenTooLong { max_secs: 20 };
        assert_eq!(
            range_text(Lang::French, r),
            "Choisissez au plus 20 secondes à écouter."
        );
        assert_eq!(
            range_text(Lang::English, r),
            "Choose up to 20 seconds to listen to."
        );
        let l = RangeProblem::Length {
            len_ms: 25_400,
            min_secs: 3,
            max_secs: 20,
        };
        assert!(
            range_text(Lang::French, l).contains("25,4"),
            "{}",
            range_text(Lang::French, l)
        );
        // Every case has its text in every language (none empty).
        let all = [
            RangeProblem::NotPositive,
            l,
            RangeProblem::EndsAfter {
                end_ms: 9_000,
                duration_ms: 4_000,
                what: RangeOf::File,
            },
            RangeProblem::EndsAfter {
                end_ms: 9_000,
                duration_ms: 4_000,
                what: RangeOf::Video,
            },
            RangeProblem::TooLittleAudio {
                found_ms: 1_000,
                start_ms: 0,
                end_ms: 5_000,
                what: RangeOf::File,
            },
            RangeProblem::TooLittleAudio {
                found_ms: 1_000,
                start_ms: 0,
                end_ms: 5_000,
                what: RangeOf::Video,
            },
            RangeProblem::NoAudio {
                start_ms: 0,
                end_ms: 5_000,
            },
            r,
        ];
        for lang in Lang::all() {
            for p in all {
                let t = range_text(lang, p);
                assert!(!t.is_empty() && !t.contains("{{"), "{lang:?} {p:?}: {t}");
            }
        }
        // The engine's English (for the model) says the same thing.
        assert_eq!(r.to_string(), range_text(Lang::English, r));
    }
}

/// Why `url` is not a link the importer takes, in `lang` (`None`: it is).
pub fn link_refusal(lang: Lang, url: &str) -> Option<String> {
    let e = cs_engine::media::parse_media_link(url).err()?;
    Some(media_text(
        lang,
        e.media_problem().unwrap_or(MediaProblem::NotALink),
    ))
}

/// `m` said in `lang`.
pub fn media_text(lang: Lang, m: MediaProblem) -> String {
    match m {
        MediaProblem::NotALink => tr!(lang, media_range::LINK_NOT_A_LINK),
        MediaProblem::NotPublic => tr!(lang, media_range::LINK_NOT_PUBLIC),
        MediaProblem::Playlist => tr!(lang, media_range::LINK_PLAYLIST),
        MediaProblem::Live => tr!(lang, media_range::LINK_LIVE),
        MediaProblem::LoginRequired => tr!(lang, media_range::LINK_LOGIN),
        MediaProblem::UnsupportedSite => tr!(lang, media_range::LINK_UNSUPPORTED),
        MediaProblem::Unavailable => tr!(lang, media_range::LINK_UNAVAILABLE),
        MediaProblem::TooLong { secs, max_secs } => tr!(
            lang,
            media_range::LINK_TOO_LONG,
            length = clock(secs * 1000),
            max = clock(max_secs * 1000)
        ),
        MediaProblem::Network => tr!(lang, media_range::LINK_NETWORK),
        MediaProblem::NoUsableAudio => tr!(lang, media_range::LINK_NO_AUDIO),
        MediaProblem::Tool => tr!(lang, media_range::LINK_TOOL),
    }
}

#[cfg(test)]
mod media_tests {
    use super::*;

    #[test]
    fn every_link_problem_has_its_own_text_in_english_and_french() {
        let all = [
            MediaProblem::NotALink,
            MediaProblem::NotPublic,
            MediaProblem::Playlist,
            MediaProblem::Live,
            MediaProblem::LoginRequired,
            MediaProblem::UnsupportedSite,
            MediaProblem::Unavailable,
            MediaProblem::TooLong {
                secs: 4 * 3600,
                max_secs: 3 * 3600,
            },
            MediaProblem::Network,
            MediaProblem::NoUsableAudio,
            MediaProblem::Tool,
        ];
        for lang in [Lang::English, Lang::French] {
            let texts: Vec<String> = all.iter().map(|m| media_text(lang, *m)).collect();
            let mut unique = texts.clone();
            unique.sort();
            unique.dedup();
            assert_eq!(unique.len(), texts.len(), "{texts:?}");
            assert!(texts.iter().all(|t| !t.contains("{{")), "{texts:?}");
        }
        let en = media_text(
            Lang::English,
            MediaProblem::TooLong {
                secs: 4 * 3600,
                max_secs: 3 * 3600,
            },
        );
        assert!(en.contains("4:00:00") && en.contains("3:00:00"), "{en}");
        let e = crate::ApiError::failed("yt-dlp said: Unsupported URL")
            .with_media(MediaProblem::UnsupportedSite);
        assert!(!e.shown(Lang::French).contains("yt-dlp"));
    }
}

/// `w` said in `lang`. Memory figures are gigabytes with one decimal, in
/// the language's own decimal form.
pub fn work_text(lang: Lang, w: WorkProblem) -> String {
    let gb = |b: u64| cs_lang::decimal(lang, b as f64 / 1e9, 1);
    match w {
        WorkProblem::SeparatorMemory {
            needed_bytes,
            available_bytes,
        } => tr!(
            lang,
            media_range::WORK_SEPARATOR_MEMORY,
            needed = gb(needed_bytes),
            available = gb(available_bytes)
        ),
        WorkProblem::ModelMemory => tr!(lang, media_range::WORK_MODEL_MEMORY),
        WorkProblem::SeparatorMissing => tr!(lang, media_range::WORK_SEPARATOR_MISSING),
        WorkProblem::SpeakerModelMissing => tr!(lang, media_range::WORK_SPEAKER_MISSING),
        WorkProblem::NoSpeech => tr!(lang, media_range::WORK_NO_SPEECH),
        WorkProblem::NoVoices => tr!(lang, media_range::WORK_NO_VOICES),
        WorkProblem::Cancelled => tr!(lang, media_range::WORK_CANCELLED),
        WorkProblem::Network => tr!(lang, media_range::WORK_NETWORK),
        WorkProblem::Disk => tr!(lang, media_range::WORK_DISK),
        WorkProblem::Decode => tr!(lang, media_range::WORK_DECODE),
        WorkProblem::Transcription => tr!(lang, media_range::WORK_TRANSCRIPTION),
        WorkProblem::ProcessFailed => tr!(lang, media_range::WORK_PROCESS),
        WorkProblem::FileMissing => tr!(lang, media_range::WORK_FILE_MISSING),
        WorkProblem::FileUnsupported => tr!(lang, media_range::WORK_FILE_UNSUPPORTED),
        WorkProblem::FileTooBig => tr!(lang, media_range::WORK_FILE_TOO_BIG),
    }
}

#[cfg(test)]
mod work_tests {
    use super::*;
    use cs_engine::EngineError;
    use std::path::PathBuf;

    /// Every engine failure the isolation, the link and the range steps
    /// can meet, with what it must become for the user: typed (its own
    /// text) or deliberately generic (the workflow's generic line).
    fn met() -> Vec<(EngineError, bool)> {
        let io = || std::io::Error::other("x");
        vec![
            (
                EngineError::SeparatorInsufficientMemory {
                    needed_bytes: 3_800_000_000,
                    available_bytes: 2_313_994_240,
                },
                true,
            ),
            (EngineError::SeparatorNotInstalled("s".into()), true),
            (EngineError::NoSpeakerModel, true),
            (EngineError::IsolationNoSpeech, true),
            (EngineError::IsolationNoVoices, true),
            (EngineError::Isolation("tool".into()), true),
            (EngineError::Cancelled, true),
            (
                EngineError::Download {
                    file: "f".into(),
                    reason: "r".into(),
                },
                true,
            ),
            (
                EngineError::Io {
                    path: PathBuf::from("p"),
                    source: io(),
                },
                true,
            ),
            (EngineError::MediaDecode("d".into()), true),
            (EngineError::Stt("s".into()), true),
            (EngineError::SttModelNotInstalled("s".into()), true),
            (EngineError::SidecarStart("s".into()), true),
            (EngineError::SidecarCrashed(String::new()), true),
            (EngineError::PythonEnv("p".into()), true),
            (EngineError::PythonEnvMissing, true),
            (EngineError::UvUnavailable("u".into()), true),
            (EngineError::Speaker("s".into()), true),
            (EngineError::AudioFileMissing(PathBuf::from("p")), true),
            (
                EngineError::UnsupportedAudioFile {
                    name: "n".into(),
                    reason: "r".into(),
                },
                true,
            ),
            (EngineError::AudioFileTooLarge(5_000_000_000), true),
            (EngineError::AudioFileTooLong(5.0 * 3600.0), true),
            (EngineError::InvalidVideoUrl, true),
            (EngineError::LinkNotPublic, true),
            (EngineError::PlaylistLink, true),
            (EngineError::LiveVideo, true),
            (EngineError::LoginRequired("l".into()), true),
            (EngineError::UnsupportedSite("u".into()), true),
            (EngineError::VideoUnavailable("v".into()), true),
            (EngineError::VideoTooLong(5.0 * 3600.0), true),
            (EngineError::MediaNetwork("n".into()), true),
            (EngineError::UnsupportedMedia("u".into()), true),
            (EngineError::YtDlp("y".into()), true),
            (EngineError::YtDlpUnavailable("y".into()), true),
            (
                EngineError::Range(RangeProblem::NoAudio {
                    start_ms: 0,
                    end_ms: 1000,
                }),
                true,
            ),
            // Free English sentences from older code paths, and internal
            // failures: the generic line, the English kept in the log.
            (EngineError::InvalidRange("r".into()), false),
            (EngineError::Internal("i".into()), false),
        ]
    }

    #[test]
    fn every_engine_failure_of_these_steps_has_a_users_text_or_is_listed_generic() {
        for lang in [Lang::English, Lang::French] {
            for (e, typed) in met() {
                let a = crate::ApiError::from_engine(crate::ErrorCode::Failed, &e);
                let t = a.for_user_in(lang);
                assert_eq!(t.is_some(), typed, "{lang:?} {e:?}");
                if let Some(t) = t {
                    assert!(!t.is_empty() && !t.contains("{{"), "{lang:?} {e:?}: {t}");
                }
            }
        }
    }

    #[test]
    fn the_memory_refusal_says_its_figures_in_the_users_language() {
        let e = EngineError::SeparatorInsufficientMemory {
            needed_bytes: 3_800_000_000,
            available_bytes: 2_313_994_240,
        };
        let a = crate::ApiError::from_engine(crate::ErrorCode::Failed, &e);
        let en = a.shown(Lang::English);
        assert!(en.contains("3.8") && en.contains("2.3"), "{en}");
        let fr = a.shown(Lang::French);
        assert!(fr.contains("3,8") && fr.contains("2,3"), "{fr}");
        assert_ne!(fr, en);
    }
}

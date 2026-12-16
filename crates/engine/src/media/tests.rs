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

//! The importer against a fake yt-dlp (a shell script), the decoder against
//! files made with macOS `afconvert`, and the yt-dlp download against a local
//! HTTP server. One `#[ignore]` test talks to YouTube for real.
// Most of these need a Unix shell (the fake yt-dlp) or macOS `afconvert`:
// elsewhere their helpers go unused.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use super::*;
use crate::testutil::FileServer;
use std::sync::Arc;

const ID: &str = "aqz-KE-bpKQ";
const URL: &str = "https://youtu.be/aqz-KE-bpKQ?si=x&list=PL1";

// ------------------------------------------------------------ test signals

/// Silence-ish noise with a 4 ms burst at `click_secs`, left channel only
/// when stereo. 16-bit WAV.
fn click_wav(path: &Path, rate: u32, channels: u16, secs: f64, click_secs: f64) {
    let spec = hound::WavSpec {
        channels,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    let n = (secs * rate as f64) as usize;
    let click = (click_secs * rate as f64) as usize;
    let burst = (0.004 * rate as f64) as usize;
    let mut seed = 7u32;
    for i in 0..n {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = ((seed >> 16) as i32 - 32_768) / 2000;
        let s = if (click..click + burst).contains(&i) {
            let t = (i - click) as f64 / rate as f64;
            (20_000.0 * (2.0 * std::f64::consts::PI * 2000.0 * t).sin()) as i32
        } else {
            noise
        };
        w.write_sample(s as i16).unwrap();
        for _ in 1..channels {
            w.write_sample(noise as i16).unwrap();
        }
    }
    w.finalize().unwrap();
}

/// Encodes a WAV to AAC with macOS `afconvert`; `None` if it is missing.
fn afconvert(wav: &Path, out: &Path, container: &str) -> Option<()> {
    let status = std::process::Command::new("/usr/bin/afconvert")
        .args(["-f", container, "-d", "aac", "-b", "128000"])
        .arg(wav)
        .arg(out)
        .status()
        .ok()?;
    status.success().then_some(())
}

/// Position of the loudest sample, in seconds.
fn peak_secs(samples: &[f32], rate: u32) -> f64 {
    let (i, _) = samples
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .unwrap();
    i as f64 / rate as f64
}

/// The cut must land within 20 ms of where a player would put it.
const CUT_TOLERANCE_SECS: f64 = 0.020;

#[cfg(target_os = "macos")]
#[test]
fn aac_cut_is_sample_accurate() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("click.wav");
    let click = 7.25;
    click_wav(&wav, 44_100, 2, 12.0, click);
    for (container, ext) in [("m4af", "m4a"), ("mp4f", "mp4")] {
        let m4a = dir.path().join(format!("click.{ext}"));
        if afconvert(&wav, &m4a, container).is_none() {
            eprintln!("afconvert unavailable, skipped");
            return;
        }
        for (start, end) in [(5.0, 10.0), (0.0, 9.0), (6.9, 9.9), (7.2, 10.3)] {
            let r = decode_range(&m4a, start, end).unwrap();
            assert_eq!(r.sample_rate, 44_100);
            assert_eq!(r.channels, 2);
            let expected_len = ((end - start) * 44_100.0).round() as usize;
            assert!(
                r.samples.len().abs_diff(expected_len) <= 1,
                "{} vs {expected_len}",
                r.samples.len()
            );
            let err = peak_secs(&r.samples, r.sample_rate) - (click - start);
            eprintln!(
                "{ext} {start}..{end}: click off by {:+.2} ms (priming {:.1} ms, seeked {})",
                err * 1000.0,
                r.priming_secs * 1000.0,
                r.seeked
            );
            assert!(
                err.abs() < CUT_TOLERANCE_SECS,
                "{ext} {start}..{end}: {err}"
            );
            // Left-only click: the down-mix halves it.
            let peak = r.samples.iter().fold(0f32, |m, s| m.max(s.abs()));
            assert!((0.2..0.45).contains(&peak), "peak {peak}");
        }
        // The click is not in this range.
        let r = decode_range(&m4a, 8.0, 11.0).unwrap();
        let peak = r.samples.iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!(peak < 0.05, "{peak}");
        // Past the end of the file: shorter.
        let r = decode_range(&m4a, 10.0, 15.0).unwrap();
        assert!(
            (r.duration_secs() - 2.0).abs() < 0.05,
            "{}",
            r.duration_secs()
        );
    }
}

/// symphonia's probe used to log "skipped 4 bytes of junk at 0" (the `ftyp`
/// box size) for every MP4; opening the MP4 reader directly logs nothing.
#[cfg(target_os = "macos")]
#[test]
fn opening_an_mp4_logs_no_warning() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static WARNINGS: AtomicUsize = AtomicUsize::new(0);
    // Other tests decode other formats on other threads at the same time:
    // count only this one's warnings.
    static THREAD: std::sync::OnceLock<std::thread::ThreadId> = std::sync::OnceLock::new();
    THREAD.get_or_init(|| std::thread::current().id());
    struct Count;
    impl log::Log for Count {
        fn enabled(&self, m: &log::Metadata) -> bool {
            m.level() <= log::Level::Warn
        }
        fn log(&self, r: &log::Record) {
            if r.level() <= log::Level::Warn
                && r.target().starts_with("symphonia")
                && THREAD.get() == Some(&std::thread::current().id())
            {
                eprintln!("[{}] {}", r.target(), r.args());
                WARNINGS.fetch_add(1, Ordering::SeqCst);
            }
        }
        fn flush(&self) {}
    }
    static LOGGER: Count = Count;
    if log::set_logger(&LOGGER).is_err() {
        eprintln!("another logger is installed, skipped");
        return;
    }
    log::set_max_level(log::LevelFilter::Warn);
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("click.wav");
    click_wav(&wav, 44_100, 2, 4.0, 1.0);
    for (container, ext) in [("m4af", "m4a"), ("mp4f", "mp4")] {
        let m4a = dir.path().join(format!("click.{ext}"));
        if afconvert(&wav, &m4a, container).is_none() {
            eprintln!("afconvert unavailable, skipped");
            return;
        }
        let r = decode_range(&m4a, 0.5, 3.0).unwrap();
        assert!(!r.samples.is_empty());
    }
    assert_eq!(WARNINGS.load(Ordering::SeqCst), 0);
}

// ------------------------------------------------------------ fake yt-dlp

#[cfg(unix)]
mod fake {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    pub const SCRIPT: &str = r#"#!/bin/sh
D="$(dirname "$0")"
MODE="$(cat "$D/mode" 2>/dev/null)"
for a in "$@"; do
  if [ "$a" = "--version" ]; then cat "$D/version"; exit 0; fi
done
printf '%s\n' "$*" >> "$D/calls.log"
case " $* " in
  *" --dump-single-json "*)
    if [ "$MODE" = private ]; then
      echo "WARNING: something" >&2
      echo "ERROR: [youtube] aqz-KE-bpKQ: Private video. Sign in if you've been granted access to this video" >&2
      exit 1
    fi
    if [ "$MODE" = hang-probe ]; then
      sleep 300 & echo $! > "$D/grandchild.pid"; echo $$ > "$D/child.pid"; wait
    fi
    cat "$D/info.json"; exit 0;;
esac
OUT=""; prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then OUT="$a"; fi
  prev="$a"
done
OUT="$(printf '%s' "$OUT" | sed 's/%%/%/g')"
SIZE=$(wc -c < "$D/media" | tr -d ' ')
echo "[download] Destination: $OUT"
echo "cs-progress 0 NA $SIZE"
if [ "$MODE" = stall ]; then sleep 300; fi
if [ "$MODE" = hang ]; then
  sleep 300 & echo $! > "$D/grandchild.pid"; echo $$ > "$D/child.pid"
  echo "cs-progress 10 $SIZE NA"; wait
fi
echo "cs-progress $((SIZE / 2)) $SIZE NA"
echo "cs-progress $SIZE $SIZE NA"
cp "$D/media" "$OUT"
"#;

    pub struct Fake {
        pub dir: tempfile::TempDir,
        pub root: PathBuf,
        pub bin: PathBuf,
    }

    impl Fake {
        /// A root whose path contains `%`, to check output-template escaping.
        pub fn new(media: Option<&Path>, duration: f64) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let bin_dir = dir.path().join("bin");
            std::fs::create_dir_all(&bin_dir).unwrap();
            let bin = bin_dir.join("yt-dlp");
            std::fs::write(&bin, SCRIPT).unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::write(bin_dir.join("version"), "2026.08.19\n").unwrap();
            match media {
                Some(m) => std::fs::copy(m, bin_dir.join("media")).map(|_| ()).unwrap(),
                None => std::fs::write(bin_dir.join("media"), vec![0u8; 4096]).unwrap(),
            }
            let f = Self {
                root: dir.path().join("app 100% data"),
                dir,
                bin,
            };
            f.info(serde_json::json!({
                "id": ID, "extractor_key": "Youtube", "title": "Test clip", "duration": duration,
                "live_status": "not_live", "is_live": false,
                "formats": [
                    {"format_id": "251", "ext": "webm", "acodec": "opus", "vcodec": "none",
                     "protocol": "https", "url": "https://x.invalid/251"},
                    {"format_id": "140", "ext": "m4a", "acodec": "mp4a.40.2", "vcodec": "none",
                     "protocol": "https", "url": "https://x.invalid/140", "abr": 128.0},
                ],
            }));
            f
        }

        pub fn info(&self, v: serde_json::Value) {
            std::fs::write(self.file("info.json"), v.to_string()).unwrap();
        }

        pub fn mode(&self, m: &str) {
            std::fs::write(self.file("mode"), m).unwrap();
        }

        pub fn file(&self, name: &str) -> PathBuf {
            self.bin.parent().unwrap().join(name)
        }

        pub fn calls(&self) -> Vec<String> {
            std::fs::read_to_string(self.file("calls.log"))
                .unwrap_or_default()
                .lines()
                .map(str::to_string)
                .collect()
        }

        pub fn importer(&self, options: MediaOptions) -> MediaImporter {
            MediaImporter::new(
                &self.root,
                MediaOptions {
                    yt_dlp_path: Some(self.bin.clone()),
                    ..options
                },
            )
        }

        pub fn pid(&self, name: &str) -> Option<i32> {
            std::fs::read_to_string(self.file(name))
                .ok()?
                .trim()
                .parse()
                .ok()
        }
    }

    pub fn alive(pid: i32) -> bool {
        // SAFETY: signal 0 only checks that the process exists.
        unsafe { libc::kill(pid, 0) == 0 }
    }

    /// Waits until the fake wrote both pids, i.e. it is in its `wait`.
    pub async fn wait_for_pids(f: &Fake) -> (i32, i32) {
        for _ in 0..200 {
            if let (Some(c), Some(g)) = (f.pid("child.pid"), f.pid("grandchild.pid")) {
                return (c, g);
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the fake yt-dlp did not start");
    }

    pub async fn assert_dead(pids: &[i32]) {
        for _ in 0..100 {
            if pids.iter().all(|p| !alive(*p)) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("processes still alive: {pids:?}");
    }
}

#[cfg(unix)]
type Events = Arc<std::sync::Mutex<Vec<ImportProgress>>>;

#[cfg(unix)]
fn recorder() -> (Events, impl Fn(ImportProgress) + Send + Sync) {
    let events: Events = Default::default();
    let e = events.clone();
    (events, move |p| e.lock().unwrap().push(p))
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn fake_yt_dlp_happy_path_and_cache() {
    let src = tempfile::tempdir().unwrap();
    let wav = src.path().join("c.wav");
    click_wav(&wav, 48_000, 1, 30.0, 12.0);
    let m4a = src.path().join("c.m4a");
    if afconvert(&wav, &m4a, "m4af").is_none() {
        eprintln!("afconvert unavailable, skipped");
        return;
    }
    let f = fake::Fake::new(Some(&m4a), 30.0);
    let importer = f.importer(MediaOptions::default());
    let (events, cb) = recorder();
    let cancel = CancellationToken::new();

    let a = importer
        .import_range(URL, 10.0, 25.0, &cb, &cancel)
        .await
        .unwrap();
    assert!(a.downloaded);
    assert_eq!(a.sample_rate, 48_000);
    assert_eq!(a.key.as_key(), format!("youtube:{ID}"));
    assert_eq!(a.title.as_deref(), Some("Test clip"));
    assert_eq!(a.format, "140 m4a mp4a.40.2 128 kbps");
    assert!((a.duration_secs() - 15.0).abs() < 1e-3);
    let err = peak_secs(&a.samples, a.sample_rate) - 2.0;
    assert!(err.abs() < CUT_TOLERANCE_SECS, "{err}");

    // yt-dlp saw the canonical URL after `--`, never the pasted one.
    let calls = f.calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(calls[0].contains("--dump-single-json"));
    assert!(
        calls[0].ends_with(" -- https://www.youtube.com/watch?v=aqz-KE-bpKQ"),
        "{}",
        calls[0]
    );
    assert!(
        !calls
            .iter()
            .any(|c| c.contains("youtu.be") || c.contains("si=x"))
    );
    assert!(calls[1].contains("-f 140 "), "{}", calls[1]);
    assert!(calls[1].contains("--load-info-json"));

    // Progress: preparing, downloading with byte counters, extracting.
    let ev = events.lock().unwrap().clone();
    assert_eq!(ev.first().unwrap().stage, ImportStage::Preparing);
    assert_eq!(ev.last().unwrap().stage, ImportStage::Extracting);
    let size = std::fs::metadata(&m4a).unwrap().len();
    let last_dl = ev
        .iter()
        .rev()
        .find(|p| p.stage == ImportStage::Downloading)
        .unwrap();
    assert_eq!(last_dl.downloaded_bytes, Some(size));
    assert_eq!(last_dl.total_bytes, Some(size));
    let stages: Vec<ImportStage> = ev.iter().map(|p| p.stage).collect();
    let first_extract = stages
        .iter()
        .position(|s| *s == ImportStage::Extracting)
        .unwrap();
    assert!(stages[..first_extract].contains(&ImportStage::Downloading));

    // Cache: media and meta only, no leftovers.
    let mut names: Vec<String> = std::fs::read_dir(importer.cache_dir())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["aqz-KE-bpKQ.json", "aqz-KE-bpKQ.m4a"]);

    // A second range of the same video: no yt-dlp call at all.
    events.lock().unwrap().clear();
    let b = importer
        .import_range(
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
            0.0,
            13.0,
            &cb,
            &cancel,
        )
        .await
        .unwrap();
    assert!(!b.downloaded);
    assert_eq!(f.calls().len(), 2);
    let err = peak_secs(&b.samples, b.sample_rate) - 12.0;
    assert!(err.abs() < CUT_TOLERANCE_SECS, "{err}");
    assert!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|p| p.stage == ImportStage::Downloading)
    );

    // The cached duration still bounds the range.
    let e = importer
        .import_range(URL, 25.0, 40.0, &cb, &cancel)
        .await
        .unwrap_err();
    assert!(matches!(e, EngineError::Range(_)), "{e}");

    importer.clear_cache().unwrap();
    assert!(!importer.cache_dir().exists());
}

#[cfg(unix)]
#[tokio::test]
async fn refusals_before_any_download() {
    let f = fake::Fake::new(None, 60.0);
    let importer = f.importer(MediaOptions::default());
    let cancel = CancellationToken::new();
    let cb = |_| {};

    let e = importer
        .import_range(
            "https://youtube.com@evil.example/watch?v=aqz-KE-bpKQ",
            0.0,
            10.0,
            &cb,
            &cancel,
        )
        .await
        .unwrap_err();
    assert!(matches!(e, EngineError::InvalidVideoUrl));
    let e = importer
        .import_range(URL, 0.0, 25.0, &cb, &cancel)
        .await
        .unwrap_err();
    assert!(matches!(e, EngineError::Range(_)));
    assert!(f.calls().is_empty(), "yt-dlp must not run");

    // Range past the end: probed, never downloaded.
    let e = importer
        .import_range(URL, 55.0, 70.0, &cb, &cancel)
        .await
        .unwrap_err();
    assert!(
        e.to_string()
            .contains("ends at 1:10 but the video is 1:00 long."),
        "{e}"
    );
    assert_eq!(f.calls().len(), 1);

    // Live stream, too long, Opus only.
    let mut info = serde_json::json!({"id": ID, "extractor_key": "Youtube", "duration": 60,
        "live_status": "is_live", "formats": []});
    f.info(info.clone());
    let e = importer
        .import_range(URL, 0.0, 10.0, &cb, &cancel)
        .await
        .unwrap_err();
    assert!(matches!(e, EngineError::LiveVideo), "{e}");
    info["live_status"] = "not_live".into();
    info["duration"] = (5 * 3600).into();
    f.info(info.clone());
    let e = importer
        .import_range(URL, 0.0, 10.0, &cb, &cancel)
        .await
        .unwrap_err();
    assert!(matches!(e, EngineError::VideoTooLong(_)), "{e}");
    assert!(e.to_string().contains("5:00:00"), "{e}");
    info["duration"] = 60.into();
    info["formats"] = serde_json::json!([{"format_id": "x", "ext": "mka", "acodec": "ac-3",
        "vcodec": "none", "protocol": "https", "url": "https://x.invalid"}]);
    f.info(info.clone());
    let e = importer
        .import_range(URL, 0.0, 10.0, &cb, &cancel)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("ac-3"), "{e}");
    // yt-dlp returned another video than asked.
    info["id"] = "xxxxxxxxxxx".into();
    f.info(info);
    assert!(
        importer
            .import_range(URL, 0.0, 10.0, &cb, &cancel)
            .await
            .is_err()
    );
    assert!(
        !f.calls().iter().any(|c| c.contains("--load-info-json")),
        "nothing downloaded"
    );

    // yt-dlp's own error, surfaced concisely.
    f.mode("private");
    let e = importer
        .import_range(URL, 0.0, 10.0, &cb, &cancel)
        .await
        .unwrap_err();
    assert!(matches!(e, EngineError::LoginRequired(_)), "{e}");
    assert!(
        e.to_string()
            .ends_with("Private video. Sign in if you've been granted access to this video"),
        "{e}"
    );
}

/// Another site's link: its host checked first (fixed addresses, no
/// network), yt-dlp given the normalised link after `--` with no cookies,
/// no plugins and no command, the item keyed by yt-dlp's extractor and id,
/// and the same link (or another link of the same item) never downloaded
/// twice.
#[cfg(unix)]
#[tokio::test]
async fn another_sites_link_is_checked_keyed_and_cached() {
    let src = tempfile::tempdir().unwrap();
    let wav = src.path().join("c.wav");
    click_wav(&wav, 16_000, 1, 20.0, 6.0);
    let f = fake::Fake::new(Some(&wav), 20.0);
    f.info(serde_json::json!({
        "id": "12345", "extractor_key": "Vimeo", "title": "A talk", "duration": 20,
        "live_status": "not_live",
        "formats": [{"format_id": "a", "ext": "wav", "acodec": "pcm_s16le", "vcodec": "none",
            "protocol": "https", "url": "https://x.invalid/a"}],
    }));
    let public: std::net::IpAddr = "93.184.215.14".parse().unwrap();
    let importer = f.importer(MediaOptions {
        name_check: crate::net_guard::NameCheck::Fixed(vec![public]),
        ..MediaOptions::default()
    });
    let cancel = CancellationToken::new();
    let cb = |_| {};
    let link = "https://media.example.org/v/12345?utm_source=x#t=3";
    let a = importer
        .import_range(link, 4.0, 10.0, &cb, &cancel)
        .await
        .unwrap();
    assert!(a.downloaded);
    assert_eq!(a.key.as_key(), "vimeo:12345");
    assert_eq!(a.link, "https://media.example.org/v/12345");
    let peak = peak_secs(&a.samples, a.sample_rate) - 2.0;
    assert!(peak.abs() < CUT_TOLERANCE_SECS, "{peak}");
    let calls = f.calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    for c in &calls {
        for flag in [
            "--ignore-config",
            "--no-cookies ",
            "--no-cookies-from-browser",
            "--no-exec",
            "--no-plugin-dirs",
            "--no-playlist",
        ] {
            assert!(c.contains(flag), "{flag} missing: {c}");
        }
        assert!(!c.contains("utm_source") && !c.contains("#t="), "{c}");
    }
    assert!(calls[0].ends_with(" -- https://media.example.org/v/12345"));
    // Files named by the key's hash, never by the site's id.
    let stem = a.key.stem();
    assert!(importer.cache_dir().join(format!("{stem}.wav")).is_file());
    // The same link again: no yt-dlp call.
    let b = importer
        .import_range(link, 0.0, 8.0, &cb, &cancel)
        .await
        .unwrap();
    assert!(!b.downloaded);
    assert_eq!(f.calls().len(), 2);
    // Another link of the same item: probed, not downloaded again.
    let c = importer
        .import_range("https://media.example.org/12345", 0.0, 8.0, &cb, &cancel)
        .await
        .unwrap();
    assert!(!c.downloaded);
    assert_eq!(f.calls().len(), 3);
    // A playlist is refused after the probe.
    f.info(
        serde_json::json!({"_type": "playlist", "id": "p1", "extractor_key": "VimeoAlbum",
        "entries": []}),
    );
    let e = importer
        .import_range("https://media.example.org/album/1", 0.0, 8.0, &cb, &cancel)
        .await
        .unwrap_err();
    assert!(matches!(e, EngineError::PlaylistLink), "{e}");
    let n = f.calls().len();
    // The local network, by address or by a name resolving there: refused
    // before yt-dlp runs.
    let e = importer
        .import_range("https://192.168.1.20/a.wav", 0.0, 8.0, &cb, &cancel)
        .await
        .unwrap_err();
    assert!(matches!(e, EngineError::LinkNotPublic), "{e}");
    let private: std::net::IpAddr = "10.0.0.7".parse().unwrap();
    let local = f.importer(MediaOptions {
        name_check: crate::net_guard::NameCheck::Fixed(vec![public, private]),
        ..MediaOptions::default()
    });
    let e = local
        .import_range("https://nas.example.org/a.wav", 0.0, 8.0, &cb, &cancel)
        .await
        .unwrap_err();
    assert!(matches!(e, EngineError::LinkNotPublic), "{e}");
    assert_eq!(f.calls().len(), n, "yt-dlp must not run");
}

#[cfg(unix)]
#[tokio::test]
async fn old_or_broken_yt_dlp_is_refused() {
    let f = fake::Fake::new(None, 60.0);
    std::fs::write(f.file("version"), "2024.01.01\n").unwrap();
    let importer = f.importer(MediaOptions::default());
    let e = importer
        .import_range(URL, 0.0, 10.0, &|_| {}, &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(matches!(e, EngineError::YtDlpUnavailable(_)), "{e}");
    assert!(e.to_string().contains("2024.01.01"), "{e}");

    let importer = MediaImporter::new(
        f.root.clone(),
        MediaOptions {
            yt_dlp_path: Some(f.dir.path().join("missing")),
            ..MediaOptions::default()
        },
    );
    let e = importer
        .import_range(URL, 0.0, 10.0, &|_| {}, &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(e.to_string().contains("does not run"), "{e}");
}

#[cfg(unix)]
#[tokio::test]
async fn cancel_kills_yt_dlp_and_its_children() {
    for mode in ["hang", "hang-probe"] {
        let f = fake::Fake::new(None, 60.0);
        f.mode(mode);
        let importer = Arc::new(f.importer(MediaOptions::default()));
        let cancel = CancellationToken::new();
        let (events, cb) = recorder();
        let task = {
            let importer = importer.clone();
            let cancel = cancel.clone();
            tokio::spawn(async move { importer.import_range(URL, 0.0, 10.0, &cb, &cancel).await })
        };
        let (child, grandchild) = fake::wait_for_pids(&f).await;
        assert!(fake::alive(child) && fake::alive(grandchild));
        cancel.cancel();
        let e = task.await.unwrap().unwrap_err();
        assert!(matches!(e, EngineError::Cancelled), "{mode}: {e}");
        fake::assert_dead(&[child, grandchild]).await;
        if mode == "hang" {
            let ev = events.lock().unwrap();
            assert!(
                ev.iter()
                    .any(|p| p.stage == ImportStage::Downloading && p.total_bytes == Some(4096)),
                "{ev:?}"
            );
        }
        // Nothing complete was cached.
        assert!(!importer.cache_dir().join("aqz-KE-bpKQ.json").exists());
    }
}

#[cfg(unix)]
#[tokio::test]
async fn dropping_the_import_kills_yt_dlp() {
    let f = fake::Fake::new(None, 60.0);
    f.mode("hang");
    let importer = f.importer(MediaOptions::default());
    let cancel = CancellationToken::new();
    let mut fut = Box::pin(importer.import_range(URL, 0.0, 10.0, &|_| {}, &cancel));
    let pids = tokio::select! {
        _ = fut.as_mut() => panic!("import finished"),
        p = fake::wait_for_pids(&f) => p,
    };
    drop(fut);
    fake::assert_dead(&[pids.0, pids.1]).await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_stalled_download_is_killed() {
    let f = fake::Fake::new(None, 60.0);
    f.mode("stall");
    let importer = f.importer(MediaOptions {
        stall_timeout: Duration::from_millis(400),
        ..MediaOptions::default()
    });
    let t = Instant::now();
    let e = importer
        .import_range(URL, 0.0, 10.0, &|_| {}, &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(matches!(e, EngineError::MediaNetwork(_)), "{e}");
    assert!(e.to_string().contains("nothing was received"), "{e}");
    assert!(t.elapsed() < Duration::from_secs(10));
}

// ------------------------------------------------------------ yt-dlp download

fn sums_for(asset: &str, body: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let hash: String = Sha256::digest(body)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{}  yt-dlp\n{hash}  {asset}\n", "0".repeat(64)).into_bytes()
}

#[cfg(unix)]
#[tokio::test]
async fn downloads_and_verifies_the_pinned_release() {
    let asset = ytdlp::release_asset(std::env::consts::OS, std::env::consts::ARCH).unwrap();
    let body = b"#!/bin/sh\necho 2026.08.19\n".to_vec();
    let v = YT_DLP_DOWNLOAD_VERSION;
    let server = FileServer::start(vec![
        (format!("/{v}/{asset}"), body.clone()),
        (format!("/{v}/SHA2-256SUMS"), sums_for(asset, &body)),
    ]);
    let root = tempfile::tempdir().unwrap();
    let seen = std::sync::Mutex::new(Vec::new());
    let p = ytdlp::download(
        root.path(),
        &server.url(),
        &|d, t| seen.lock().unwrap().push((d, t)),
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(p, root.path().join("bin").join("yt-dlp"));
    assert_eq!(ytdlp::version(&p).await, Some((2026, 8, 19)));
    assert_eq!(
        seen.lock().unwrap().last(),
        Some(&(body.len() as u64, Some(body.len() as u64)))
    );
    // Found again later, without a download.
    assert!(ytdlp::candidates(root.path()).contains(&p));
}

#[cfg(unix)]
#[tokio::test]
async fn a_tampered_release_is_rejected() {
    let asset = ytdlp::release_asset(std::env::consts::OS, std::env::consts::ARCH).unwrap();
    let v = YT_DLP_DOWNLOAD_VERSION;
    let server = FileServer::start(vec![
        (format!("/{v}/{asset}"), b"#!/bin/sh\necho evil\n".to_vec()),
        (
            format!("/{v}/SHA2-256SUMS"),
            sums_for(asset, b"the real one"),
        ),
    ]);
    let root = tempfile::tempdir().unwrap();
    let e = ytdlp::download(
        root.path(),
        &server.url(),
        &|_, _| {},
        &CancellationToken::new(),
    )
    .await
    .unwrap_err();
    assert!(e.to_string().contains("checksum mismatch"), "{e}");
    let bin = root.path().join("bin");
    assert_eq!(
        std::fs::read_dir(&bin).unwrap().count(),
        0,
        "nothing left behind"
    );

    // No checksum published for this asset.
    let server = FileServer::start(vec![(format!("/{v}/SHA2-256SUMS"), b"".to_vec())]);
    let e = ytdlp::download(
        root.path(),
        &server.url(),
        &|_, _| {},
        &CancellationToken::new(),
    )
    .await
    .unwrap_err();
    assert!(e.to_string().contains("no checksum"), "{e}");
}

// ------------------------------------------------------------ the real thing

/// Downloads the audio of Big Buck Bunny (Blender Foundation, CC BY 3.0) with
/// the installed yt-dlp, extracts two 15 s ranges and writes the first as a
/// WAV. `CS_MEDIA_OUT=<dir>` keeps the WAV and the cache there.
///
/// ```sh
/// cargo test -p cs-engine --release media::tests::real_youtube_import -- --ignored --nocapture
/// ```
#[tokio::test]
#[ignore = "network: downloads ~10 MB from YouTube"]
async fn real_youtube_import() {
    let _ = env_logger_init();
    let out = std::env::var_os("CS_MEDIA_OUT").map(PathBuf::from);
    let tmp = tempfile::tempdir().unwrap();
    let root = out.clone().unwrap_or_else(|| tmp.path().to_path_buf());
    let importer = MediaImporter::new(&root, MediaOptions::default());
    let cancel = CancellationToken::new();
    let last_print = std::sync::Mutex::new(Instant::now() - Duration::from_secs(5));
    let cb = |p: ImportProgress| {
        let mut lp = last_print.lock().unwrap();
        if p.message.is_some() || lp.elapsed() > Duration::from_secs(1) {
            *lp = Instant::now();
            eprintln!("  {p:?}");
        }
    };
    let url = "https://www.youtube.com/watch?v=aqz-KE-bpKQ";
    let a = importer
        .import_range(url, 120.0, 135.0, &cb, &cancel)
        .await
        .unwrap();
    eprintln!(
        "first: {:?}, format {}, file {} bytes, download {:.1} s, decode {:.3} s, {:.2} s at {} Hz, downloaded {}",
        a.title,
        a.format,
        a.file_bytes,
        a.download_secs,
        a.decode_secs,
        a.duration_secs(),
        a.sample_rate,
        a.downloaded
    );
    assert!(a.downloaded);
    assert!((a.duration_secs() - 15.0).abs() < 0.01);
    let rms = (a.samples.iter().map(|s| s * s).sum::<f32>() / a.samples.len() as f32).sqrt();
    assert!(rms > 0.001, "silent: {rms}");

    let wav = root.join("bbb-120-135.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: a.sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(&wav, spec).unwrap();
    for s in &a.samples {
        w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)
            .unwrap();
    }
    w.finalize().unwrap();
    eprintln!("wrote {}", wav.display());

    let b = importer
        .import_range("https://youtu.be/aqz-KE-bpKQ", 400.0, 415.0, &cb, &cancel)
        .await
        .unwrap();
    eprintln!(
        "second: downloaded {}, decode {:.3} s, {:.2} s",
        b.downloaded,
        b.decode_secs,
        b.duration_secs()
    );
    assert!(!b.downloaded);
}

/// Seeking in a real (fragmented) YouTube file lands on the same samples as
/// decoding from the start. `CS_MEDIA_FILE=<m4a>`; no network.
#[test]
#[ignore = "needs CS_MEDIA_FILE, e.g. the file real_youtube_import cached"]
fn seek_matches_linear_decode() {
    let path = PathBuf::from(std::env::var_os("CS_MEDIA_FILE").expect("CS_MEDIA_FILE"));
    for (start, end) in [(120.0, 135.0), (400.0, 415.0), (3.0, 8.0)] {
        let t = Instant::now();
        let seeked = decode_range(&path, start, end).unwrap();
        let ts = t.elapsed();
        let t = Instant::now();
        let linear = decode::decode_with(&path, start, end, seeked.priming_secs, false).unwrap();
        let tl = t.elapsed();
        assert!(seeked.seeked && !linear.seeked);
        assert_eq!(seeked.samples.len(), linear.samples.len());
        let (a, b) = (&seeked.samples, &linear.samples);
        // Residual energy relative to the signal, at each lag: the best lag
        // must be 0, and there the two decodes must be near identical.
        let energy: f64 = b.iter().map(|x| (*x as f64).powi(2)).sum();
        let residual = |lag: i64| -> f64 {
            let n = a.len().saturating_sub(2048);
            let e: f64 = (2048..n)
                .map(|i| (a[i] as f64 - b[(i as i64 + lag) as usize] as f64).powi(2))
                .sum();
            e / energy
        };
        let best = (-1500i64..=1500)
            .min_by(|x, y| residual(*x).total_cmp(&residual(*y)))
            .unwrap();
        let at0 = residual(0);
        let (worst_i, worst) = a
            .iter()
            .zip(b)
            .map(|(x, y)| (x - y).abs())
            .enumerate()
            .fold((0, 0f32), |m, (i, d)| if d > m.1 { (i, d) } else { m });
        eprintln!(
            "{start}..{end}: best lag {best}, residual at 0 {:.1} dB, worst diff {worst:.2e} at sample {worst_i}, \
             seek {:.1} ms, linear {:.1} ms",
            10.0 * at0.log10(),
            ts.as_secs_f64() * 1e3,
            tl.as_secs_f64() * 1e3
        );
        assert_eq!(best, 0);
        assert!(at0 < 1e-4, "residual {at0}");
    }
}

fn env_logger_init() -> Option<()> {
    struct L;
    impl log::Log for L {
        fn enabled(&self, m: &log::Metadata) -> bool {
            m.level() <= log::Level::Info
        }
        fn log(&self, r: &log::Record) {
            if r.target().starts_with("cs_engine") {
                eprintln!("  [{}] {}", r.target(), r.args());
            }
        }
        fn flush(&self) {}
    }
    static LOGGER: L = L;
    log::set_logger(&LOGGER).ok()?;
    log::set_max_level(log::LevelFilter::Info);
    Some(())
}

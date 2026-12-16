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

use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

#[test]
fn shipped_separators_are_valid_and_locked() {
    assert_eq!(
        manifests().count(),
        SHIPPED.len(),
        "a manifest failed to parse"
    );
    for (s, m) in SHIPPED.iter().zip(manifests()) {
        assert!(
            s.pyproject
                .contains(&format!("requires-python = \"{}\"", m.python.range)),
            "{}: python.range must equal requires-python",
            m.id
        );
        assert!(
            s.lock
                .contains(&format!("requires-python = \"{}\"", m.python.range))
                && s.lock.starts_with("version = 1\nrevision = 3"),
            "{}: uv.lock out of date",
            m.id
        );
        assert!(s.adapter.contains("def separate("), "{}", m.id);
        assert!(m.memory_need().planning_bytes().unwrap_or(0) > 1_000_000_000);
    }
    let m = manifest("melband-roformer-vocals").unwrap();
    assert_eq!(m.download_bytes(), 913_106_900);
    assert_eq!(m.revision(), "ac9b0614ab3cd7f77219e18ba494dfd93956c348");
    assert!(crate::tts_models::HOST_PY.contains("\"separate\": host.separate"));
}

#[test]
fn a_manifest_without_licence_or_measured_memory_is_refused() {
    let base = SHIPPED[0].manifest;
    let no_weights: String = base
        .lines()
        .filter(|l| !l.starts_with("weights_url"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(SeparatorManifest::parse(&no_weights).is_err());
    let estimated = base.replace("source = \"measured\"", "source = \"estimated\"");
    assert!(SeparatorManifest::parse(&estimated).is_err());
    let mps = base.replace("devices = [\"cpu\"]", "devices = [\"mps\"]");
    assert!(SeparatorManifest::parse(&mps).is_err());
}

fn parts(root: &Path) -> crate::tts_models::PythonTtsParts {
    crate::tts_models::PythonTtsParts {
        root: root.to_path_buf(),
        uv_path: None,
        device: crate::sidecar::DevicePreference::Cpu,
        log: Arc::new(|_| {}),
        registry: None,
        env: Vec::new(),
    }
}

fn fake(root: &Path, env: &[(&str, &str)]) -> Separator {
    let host = root.join("host.py");
    std::fs::write(&host, crate::tts_models::HOST_PY).unwrap();
    let adapter = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fake_separator_adapter.py");
    let mut p = parts(root);
    p.env = env
        .iter()
        .map(|(k, v)| ((*k).into(), (*v).into()))
        .collect();
    let s = Separator::with_program(
        manifest("melband-roformer-vocals").unwrap(),
        &p,
        crate::testutil::PYTHON.into(),
        vec!["-I".into(), "-B".into(), host.into(), adapter.into()],
    )
    .unwrap();
    std::fs::create_dir_all(s.model_dir()).unwrap();
    s
}

use crate::testutil::alive;

/// The protocol through the real host.py: stereo float in at 48 kHz (so it
/// is resampled to 44.1 kHz and back), the stem out at the input's rate and
/// length, progress, and the process killed after the call.
#[tokio::test]
async fn separate_through_the_host_and_kill_after_use() {
    let tmp = tempfile::tempdir().unwrap();
    let s = fake(tmp.path(), &[]);
    let rate = 48_000;
    let n = rate as usize; // 1 s
    let tone = |f: f32| -> Vec<f32> {
        (0..n)
            .map(|i| 0.4 * (std::f32::consts::TAU * f * i as f32 / rate as f32).sin())
            .collect()
    };
    let input = Stereo {
        left: tone(300.0),
        right: tone(500.0),
        rate,
    };
    let seen = Arc::new(AtomicU32::new(0));
    let s2 = seen.clone();
    let work = tmp.path().join("work");
    let (out, _info) = s
        .separate(
            &input,
            &work,
            &move |f| {
                s2.store((f * 100.0) as u32, Ordering::SeqCst);
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(out.rate, rate);
    assert_eq!(out.frames(), n);
    // Half level, channels kept apart (away from the resampler's edges).
    let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
    let mid = n / 4..3 * n / 4;
    assert!((rms(&out.left[mid.clone()]) / rms(&input.left[mid.clone()]) - 0.5).abs() < 0.02);
    assert!((rms(&out.right[mid.clone()]) / rms(&input.right[mid]) - 0.5).abs() < 0.02);
    assert_eq!(seen.load(Ordering::SeqCst), 100, "progress reached the end");
    // Killed after use; the temporary files are gone.
    assert!(s.pid().await.is_none());
    let pid: u32 = std::fs::read_to_string(work.join("fake-pid"))
        .unwrap()
        .parse()
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(!alive(pid), "the separator process outlived its use");
    assert!(!work.join("separator-in.f32").exists());
    assert!(!work.join("separator-out.f32").exists());
}

#[tokio::test]
async fn a_cancel_stops_the_separation_and_the_process() {
    let tmp = tempfile::tempdir().unwrap();
    let s = fake(tmp.path(), &[("CS_FAKE_SLOW", "2")]);
    let input = Stereo {
        left: vec![0.1; 44_100],
        right: vec![0.1; 44_100],
        rate: 44_100,
    };
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    // Timed from the cancel: the host's spawn alone took up to 5 s under
    // the suite's load on Windows (std serialises spawns behind one lock;
    // see pyenv's `streams_output_and_cancels_windows`), and it blocks
    // this current-thread runtime, so the cancel fires after it.
    let fired = Arc::new(std::sync::Mutex::new(None));
    let f2 = fired.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        *f2.lock().unwrap() = Some(std::time::Instant::now());
        c2.cancel();
    });
    let r = s
        .separate(&input, &tmp.path().join("w"), &|_| {}, &cancel)
        .await;
    assert!(matches!(r, Err(EngineError::Cancelled)), "{r:?}");
    let after = fired.lock().unwrap().unwrap().elapsed();
    // Under the sidecar's 5 s kill-after-shutdown fallback, so a cancel
    // that left the process running would show.
    assert!(after.as_secs_f32() < 3.0, "{after:?} after the cancel");
    assert!(s.pid().await.is_none());
}

#[test]
fn stereo_helpers_keep_float_samples() {
    let s = Stereo::from_interleaved(&[1.5, -0.5, 0.25, 0.75], 44_100);
    assert_eq!(s.left, vec![1.5, 0.25], "no clipping above full scale");
    assert_eq!(s.right, vec![-0.5, 0.75]);
    assert_eq!(s.interleaved(), vec![1.5, -0.5, 0.25, 0.75]);
    assert_eq!(s.mono(), vec![0.5, 0.5]);
}

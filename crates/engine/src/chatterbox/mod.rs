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

//! Chatterbox Multilingual (Resemble AI) run by `chatterbox-server`, the
//! resident HTTP server of our ggml port (`vricosti/chatterbox.cpp`), on
//! 127.0.0.1. One process holds both models (T3 and S3Gen); a voice is one
//! profile file the server bakes from a reference recording.
//!
//! - the native binaries live under `<root>/runtimes/chatterbox/`, installed
//!   by the shared runtime installer ([`crate::zonos::runtime`]) from a
//!   local build ([`BUILD_DIR_VAR`]), the app's bundle, or the archive of
//!   the fork's release pinned for this platform ([`RELEASE`]);
//! - [`server`]: the [`TtsEngine`](crate::tts::TtsEngine) implementation.

pub mod server;

pub use server::{ChatterboxConfig, ChatterboxServer};

use crate::zonos::runtime::{Release, ReleaseAsset, RuntimeSpec};

pub const SERVER_BIN: &str = "chatterbox-server";
/// Environment variable naming a local CMake build directory of
/// chatterbox.cpp, or the folder its packaging script writes (development).
pub const BUILD_DIR_VAR: &str = "CLONE_STUDIO_CHATTERBOX_BUILD";
/// The dictionary the server reads Japanese kanji with, from beside itself;
/// without it Japanese is accepted in kana only (`/v1/capabilities`,
/// `japanese_kanji`).
pub const JAPANESE_DICT: &str = "chatterbox-ja.dict";

/// The release of github.com/vricosti/chatterbox.cpp the app installs: one
/// archive per platform, written by the fork's `scripts/package-runtime`
/// (the server, the dictionary, the licences, `manifest.json`; on Windows
/// the ggml and Visual C++ libraries too, on macOS ggml is linked in).
/// Sizes and SHA-256 read from the release's API on 2026-12-05 and equal
/// to the downloaded files' (the Windows one to the file its build wrote);
/// `installed_bytes` is the sum of each archive's manifest. No Linux
/// archive is published: a local build is the only way there.
pub const RELEASE: Release = Release {
    version: "v0.1.0",
    commit: "355eadfecde99410418e454d15c53d6bb64ded15",
    assets: &[
        ReleaseAsset {
            target: "windows-x86_64",
            backend: "vulkan",
            url: "https://github.com/vricosti/chatterbox.cpp/releases/download/v0.1.0/chatterbox-runtime-windows-x64-vulkan-355eadf.zip",
            file_name: "chatterbox-runtime-windows-x64-vulkan-355eadf.zip",
            size: 24_786_296,
            sha256: "85e40d95519840b22bdd2597c6866089e648c96567fa53d21165cbba7abca21f",
            installed_bytes: 79_507_985,
        },
        ReleaseAsset {
            target: "macos-aarch64",
            backend: "metal",
            url: "https://github.com/vricosti/chatterbox.cpp/releases/download/v0.1.0/chatterbox-runtime-macos-arm64-metal-355eadf.zip",
            file_name: "chatterbox-runtime-macos-arm64-metal-355eadf.zip",
            size: 7_175_879,
            sha256: "e61033310c7ee977e3a3bf2b54997a1441d075020db5298b13b0b8353de9ce4c",
            installed_bytes: 20_946_107,
        },
        ReleaseAsset {
            target: "macos-x86_64",
            backend: "cpu",
            url: "https://github.com/vricosti/chatterbox.cpp/releases/download/v0.1.0/chatterbox-runtime-macos-x64-cpu-355eadf.zip",
            file_name: "chatterbox-runtime-macos-x64-cpu-355eadf.zip",
            size: 7_206_470,
            sha256: "08033d03749173fec28311844312ddb8a00e67933b948c0abd1fe3f55432c7b8",
            installed_bytes: 20_732_395,
        },
    ],
};

/// Bytes of the runtime to download, for display before anything is
/// installed: this platform's archive; the largest one (Windows) where none
/// is published and the runtime comes from a local build of unknown size.
pub fn runtime_bytes() -> u64 {
    RELEASE
        .current_asset()
        .map(|a| a.size)
        .or_else(|| RELEASE.assets.iter().map(|a| a.size).max())
        .unwrap_or(0)
}

/// The runtime of this kind.
pub const RUNTIME: RuntimeSpec = RuntimeSpec {
    model: "Chatterbox Multilingual",
    dir: "chatterbox",
    bins: &[SERVER_BIN],
    build_var: BUILD_DIR_VAR,
    build_hint: "the chatterbox-server target of github.com/vricosti/chatterbox.cpp, with CMake",
    extras: &[JAPANESE_DICT],
    release: Some(&RELEASE),
};

/// The entry this kind runs.
pub(crate) fn model() -> crate::ModelId {
    crate::ModelId::of_kind(crate::tts_models::EngineKind::ChatterboxServer).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_archive_is_pinned_to_the_release() {
        assert_eq!(RELEASE.commit.len(), 40);
        let short = &RELEASE.commit[..7];
        let base = format!(
            "https://github.com/vricosti/chatterbox.cpp/releases/download/{}/",
            RELEASE.version
        );
        for a in RELEASE.assets {
            assert_eq!(a.url, format!("{base}{}", a.file_name), "{}", a.target);
            assert!(
                a.file_name.ends_with(&format!("-{short}.zip")),
                "{}",
                a.target
            );
            assert!(a.file_name.contains(a.backend), "{}", a.target);
            assert_eq!(a.sha256.len(), 64);
            assert!(
                a.sha256
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            );
            // The dictionary alone is 16.7 MB: an archive is smaller than
            // what it installs, and never empty.
            assert!(
                a.size > 1_000_000 && a.installed_bytes > a.size,
                "{}",
                a.target
            );
        }
        let mut targets: Vec<_> = RELEASE.assets.iter().map(|a| a.target).collect();
        targets.sort();
        targets.dedup();
        assert_eq!(targets.len(), RELEASE.assets.len());
    }

    #[test]
    fn each_platform_gets_its_own_archive() {
        let of = |t: &str| RELEASE.asset_for(t).map(|a| (a.backend, a.file_name));
        assert_eq!(
            of("windows-x86_64"),
            Some((
                "vulkan",
                "chatterbox-runtime-windows-x64-vulkan-355eadf.zip"
            ))
        );
        assert_eq!(
            of("macos-aarch64"),
            Some(("metal", "chatterbox-runtime-macos-arm64-metal-355eadf.zip"))
        );
        // Intel Macs: the processor only.
        assert_eq!(
            of("macos-x86_64"),
            Some(("cpu", "chatterbox-runtime-macos-x64-cpu-355eadf.zip"))
        );
        for none in ["linux-x86_64", "linux-aarch64", "windows-aarch64"] {
            assert_eq!(of(none), None, "{none}");
        }
        assert!(runtime_bytes() > 0);
        assert_eq!(RUNTIME.extras, [JAPANESE_DICT]);
    }

    /// What an installed release must be: complete, the pinned commit, the
    /// dictionary beside the server, the size the row states.
    fn assert_installed(rt: &crate::zonos::Runtime, asset: &ReleaseAsset) {
        assert!(rt.is_installed() && !rt.release_differs(None));
        assert!(rt.server_path().is_file());
        assert!(rt.dir().join(JAPANESE_DICT).is_file());
        assert!(rt.dir().join("LICENSE-chatterbox.cpp.txt").is_file());
        assert!(rt.dir().join("THIRD-PARTY-NOTICES.txt").is_file());
        assert_eq!(rt.installed_bytes(), Some(asset.installed_bytes));
        assert_eq!(rt.backend().as_deref(), Some(asset.backend));
    }

    /// This platform's published archive, from a copy of the file
    /// (`CLONE_STUDIO_CHATTERBOX_RUNTIME_ZIP=<zip>`): it is the pinned one
    /// and installs, every file matching the manifest inside it.
    #[tokio::test]
    #[ignore = "needs the published archive"]
    async fn the_published_archive_installs() {
        let zip = std::path::PathBuf::from(
            std::env::var_os("CLONE_STUDIO_CHATTERBOX_RUNTIME_ZIP").unwrap(),
        );
        let asset = RELEASE.current_asset().unwrap();
        assert_eq!(std::fs::metadata(&zip).unwrap().len(), asset.size);
        assert_eq!(crate::models::sha256_file(&zip).unwrap(), asset.sha256);
        let tmp = tempfile::tempdir().unwrap();
        let rt = crate::zonos::Runtime::for_spec(&RUNTIME, tmp.path(), None);
        let archive = tmp.path().join("runtimes/.downloads").join(asset.file_name);
        std::fs::create_dir_all(archive.parent().unwrap()).unwrap();
        std::fs::copy(&zip, &archive).unwrap();
        let store = crate::models::ModelStore::new(tmp.path().join("models"));
        rt.install_release(
            asset,
            &store,
            &|_, _, _| {},
            &tokio_util::sync::CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_installed(&rt, asset);
    }

    /// The real download, by the app's downloader, of this platform's
    /// runtime and of the default voices, into the folder named by
    /// `CLONE_STUDIO_CHATTERBOX_DOWNLOAD_ROOT` (network; about 27 MB on
    /// Windows).
    #[tokio::test]
    #[ignore = "downloads the release from GitHub"]
    async fn the_release_downloads_and_installs() {
        let root = std::path::PathBuf::from(
            std::env::var_os("CLONE_STUDIO_CHATTERBOX_DOWNLOAD_ROOT").unwrap(),
        );
        let asset = RELEASE.current_asset().unwrap();
        let rt = crate::zonos::Runtime::for_spec(&RUNTIME, &root, None);
        let store = crate::models::ModelStore::new(root.join("models"));
        let cancel = tokio_util::sync::CancellationToken::new();
        rt.install_release(asset, &store, &|_, _, _| {}, &cancel)
            .await
            .unwrap();
        assert_installed(&rt, asset);
        let m = model().entry().unwrap();
        let dir = store
            .dir(&crate::models::CHATTERBOX)
            .join(crate::voice_pack::DIR);
        std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
        crate::voice_pack::install(m, &store, &dir, &|_| {}, &cancel)
            .await
            .unwrap();
        assert!(crate::voice_pack::is_installed(m, &dir));
    }
}

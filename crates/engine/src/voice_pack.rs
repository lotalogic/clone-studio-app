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

//! Ready-made voice profiles published as one archive: an entry's
//! `[voice_pack]` (`tts_models::VoicePack`) and its presets that name a
//! `profile` in it. The archive is downloaded with the model by the
//! resumable downloader (pinned URL, size and SHA-256), only the files the
//! entry declares are taken out of it (with its credits file), each checked
//! against the size and SHA-256 its preset states, into
//! `<model folder>/voices/`. Adopting such a voice copies its profile:
//! nothing is computed and nobody is cloned.

use crate::error::{EngineError, Result};
use crate::models::{DownloadProgress, ModelStore};
use crate::tts_models::{Manifest, Preset, PresetProfile};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

/// The folder of the profiles inside the model's own.
pub const DIR: &str = "voices";

/// The presets of `m` that are profiles of its archive.
fn profiles(m: &Manifest) -> impl Iterator<Item = (&Preset, &PresetProfile)> {
    m.presets
        .iter()
        .filter_map(|p| p.profile.as_ref().map(|f| (p, f)))
}

/// Bytes of the archive to download for `m` (0 without one).
pub fn download_bytes(m: &Manifest) -> u64 {
    m.voice_pack.as_ref().map_or(0, |v| v.size)
}

/// Every declared profile is in `dir` with its size (an entry without an
/// archive has nothing to install). Cheap and offline; blocking.
pub fn is_installed(m: &Manifest, dir: &Path) -> bool {
    m.voice_pack.is_none()
        || profiles(m).all(|(_, f)| {
            std::fs::metadata(dir.join(&f.file)).is_ok_and(|md| md.is_file() && md.len() == f.size)
        })
}

fn corrupt(file: &str) -> EngineError {
    EngineError::Corrupt {
        file: file.to_string(),
    }
}

/// Takes the declared profiles and the credits file out of `archive` into
/// `dir`, through a staging folder: a missing profile or one that does not
/// match its declared size and SHA-256 fails the whole install and leaves
/// what was there. Blocking.
pub fn install_from_archive(m: &Manifest, archive: &Path, dir: &Path) -> Result<()> {
    let Some(pack) = &m.voice_pack else {
        return Ok(());
    };
    let parent = dir
        .parent()
        .ok_or_else(|| EngineError::Internal("voices folder has no parent".into()))?;
    let staging = parent.join(format!(".{DIR}.staging"));
    match std::fs::remove_dir_all(&staging) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(EngineError::io(&staging, e)),
    }
    std::fs::create_dir_all(&staging).map_err(|e| EngineError::io(&staging, e))?;
    let result = (|| {
        let f = std::fs::File::open(archive).map_err(|e| EngineError::io(archive, e))?;
        // Whole names of declared files only: nothing else is read, and
        // nothing is written outside the folder.
        let wanted = |name: &str| {
            (name == pack.attribution || profiles(m).any(|(_, f)| f.file == name))
                .then(|| PathBuf::from(name))
        };
        // The entry's name is not at hand as a constant: the runtime
        // error names the kind of thing that failed.
        crate::zonos::runtime::extract_zip(f, &staging, "voice profiles", &wanted, &|_| false)?;
        for (_, f) in profiles(m) {
            let path = staging.join(&f.file);
            let size = std::fs::metadata(&path).map(|md| md.len()).unwrap_or(0);
            if size != f.size
                || crate::models::sha256_file(&path).map_err(|e| EngineError::io(&path, e))?
                    != f.sha256
            {
                return Err(corrupt(&f.file));
            }
        }
        if !staging.join(&pack.attribution).is_file() {
            return Err(corrupt(&pack.attribution));
        }
        match std::fs::remove_dir_all(dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(EngineError::io(dir, e)),
        }
        std::fs::rename(&staging, dir).map_err(|e| EngineError::io(dir, e))
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result
}

/// Downloads the archive of `m` with `store` unless its profiles are
/// already in `dir`, and installs them ([`install_from_archive`]).
pub async fn install(
    m: &'static Manifest,
    store: &ModelStore,
    dir: &Path,
    progress: &(dyn Fn(DownloadProgress) + Send + Sync),
    cancel: &CancellationToken,
) -> Result<()> {
    let Some(pack) = &m.voice_pack else {
        return Ok(());
    };
    let d = dir.to_path_buf();
    let done = tokio::task::spawn_blocking(move || is_installed(m, &d))
        .await
        .map_err(|e| EngineError::Internal(e.to_string()))?;
    if done {
        return Ok(());
    }
    let parent = dir
        .parent()
        .ok_or_else(|| EngineError::Internal("voices folder has no parent".into()))?;
    let archive = parent.join(".downloads").join(pack.file_name());
    store
        .ensure_url(
            &pack.url,
            pack.file_name(),
            pack.size,
            Some(&pack.sha256),
            &archive,
            progress,
            cancel,
        )
        .await?;
    let (a, d) = (archive.clone(), dir.to_path_buf());
    let result = tokio::task::spawn_blocking(move || install_from_archive(m, &a, &d))
        .await
        .map_err(|e| EngineError::Internal(e.to_string()))?;
    // The archive is only needed once.
    let _ = tokio::fs::remove_file(&archive).await;
    result
}

/// Copies the profile of preset `p` from `dir` to `dest`, checked again
/// against its declared SHA-256 (the installed file may have been damaged
/// or replaced since). Blocking.
pub fn copy_profile(p: &Preset, dir: &Path, dest: &Path) -> Result<()> {
    let Some(f) = &p.profile else {
        return Err(EngineError::Internal(format!(
            "preset {} has no profile",
            p.id
        )));
    };
    let src = dir.join(&f.file);
    if crate::models::sha256_file(&src).map_err(|e| EngineError::io(&src, e))? != f.sha256 {
        return Err(corrupt(&f.file));
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| EngineError::io(parent, e))?;
    }
    std::fs::copy(&src, dest).map_err(|e| EngineError::io(dest, e))?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    /// The archive's own `manifest.json`, kept as it was published.
    const PUBLISHED: &str =
        include_str!("../tests/fixtures/chatterbox-default-voices-v0.1.0.manifest.json");

    fn entry() -> &'static Manifest {
        crate::tts_models::entry("chatterbox-mtl").unwrap()
    }

    /// An archive laid out as the published one, with `body(file)` as each
    /// profile's bytes, plus entries that must be left alone.
    pub(crate) fn archive(path: &Path, files: &[(&str, Vec<u8>)]) {
        let mut w = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        for (name, body) in files {
            w.start_file(*name, o).unwrap();
            w.write_all(body).unwrap();
        }
        w.finish().unwrap();
    }

    /// An entry like Chatterbox's with two small profiles, and the files
    /// of its archive.
    pub(crate) fn small_entry() -> (&'static Manifest, Vec<(&'static str, Vec<u8>)>) {
        let mut m = entry().clone();
        let bodies = [
            ("a.cbv", b"CBXVOICE1\nwoman".to_vec()),
            ("b.cbv", b"CBXVOICE1\nman".to_vec()),
        ];
        m.presets
            .retain(|p| ["default-fr-f", "default-fr-m", "default"].contains(&p.id.as_str()));
        for (p, (file, body)) in m.presets.iter_mut().zip(&bodies) {
            use sha2::Digest;
            p.profile = Some(PresetProfile {
                file: file.to_string(),
                size: body.len() as u64,
                sha256: sha2::Sha256::digest(body)
                    .iter()
                    .map(|x| format!("{x:02x}"))
                    .collect(),
            });
        }
        m.validate().unwrap();
        let mut files = bodies.to_vec();
        files.push(("ATTRIBUTION.md", b"credits".to_vec()));
        (Box::leak(Box::new(m)), files)
    }

    /// The entry declares the archive and repeats, voice by voice, what the
    /// archive's own manifest says: file, size, SHA-256, language, gender,
    /// name, licence, credit and the recording's address.
    #[test]
    fn the_declaration_is_the_published_manifest() {
        let published: serde_json::Value = serde_json::from_str(PUBLISHED).unwrap();
        let m = entry();
        let pack = m.voice_pack.as_ref().unwrap();
        assert_eq!(
            pack.url,
            "https://github.com/vricosti/chatterbox.cpp/releases/download/v0.1.0/chatterbox-cpp-default-voices-v0.1.0.zip"
        );
        assert_eq!((pack.size, pack.sha256.len()), (2_756_882, 64));
        // Made by the pinned release's server from the weights this entry
        // pins, so the profiles fit the model the app installs.
        let made = &published["madeWith"];
        assert_eq!(made["commit"], crate::chatterbox::RELEASE.commit);
        assert_eq!(made["tag"], crate::chatterbox::RELEASE.version);
        for (i, f) in m.files.iter().enumerate() {
            assert_eq!(made["weights"]["repo"], f.repo.as_deref().unwrap());
            assert_eq!(made["weights"]["revision"], f.revision.as_deref().unwrap());
            assert_eq!(made["weights"]["files"][i], f.path.as_str());
        }
        let voices = published["voices"].as_array().unwrap();
        assert_eq!(voices.len(), 20);
        assert_eq!(profiles(m).count(), voices.len());
        for v in voices {
            let id = v["id"].as_str().unwrap();
            let p = m
                .preset(id)
                .unwrap_or_else(|| panic!("{id} is not declared"));
            let f = p.profile.as_ref().unwrap();
            assert_eq!(v["file"], f.file.as_str(), "{id}");
            assert_eq!(v["size"], f.size, "{id}");
            assert_eq!(v["sha256"], f.sha256.as_str(), "{id}");
            assert_eq!(v["name"], p.name.as_str(), "{id}");
            assert_eq!(v["language"], p.language.as_str(), "{id}");
            assert_eq!(v["gender"], p.gender.as_deref().unwrap(), "{id}");
            let s = &v["source"];
            assert_eq!(s["attribution"], p.credit.as_deref().unwrap(), "{id}");
            // The archive words the licence, the catalogue gives its SPDX id.
            let (spdx, page) = match p.licence.as_deref().unwrap() {
                "CC-BY-4.0" => ("CC BY 4.0", "https://creativecommons.org/licenses/by/4.0/"),
                "CC0-1.0" => (
                    "CC0 1.0",
                    "https://creativecommons.org/publicdomain/zero/1.0/",
                ),
                other => panic!("{id}: licence {other}"),
            };
            assert!(s["licence"].as_str().unwrap().starts_with(spdx), "{id}");
            assert_eq!(s["licenceUrl"], page, "{id}");
            // The archive's `url` is an address followed by where in it the
            // recording is: the catalogue keeps the address.
            let url = s["url"].as_str().unwrap();
            assert_eq!(url.split(' ').next(), p.source.as_deref(), "{id}");
            // CC BY: the credit names the licence and what was changed.
            if spdx == "CC BY 4.0" {
                let c = p.credit.as_deref().unwrap();
                assert!(c.contains("CC BY 4.0") && c.contains("Changes:"), "{id}");
            }
        }
        // A woman and a man for each of the ten languages, all spoken by
        // the model; the woman is the one preselected.
        for lang in ["fr", "en", "de", "es", "it", "pt", "nl", "zh", "ja", "ko"] {
            assert!(m.speaks(lang), "{lang}");
            for g in ["female", "male"] {
                let n = profiles(m)
                    .filter(|(p, _)| p.language == lang && p.gender.as_deref() == Some(g))
                    .count();
                assert_eq!(n, 1, "{lang} {g}");
            }
        }
        // Upstream's undocumented voice stays last and says what it is.
        let last = m.presets.last().unwrap();
        assert_eq!(
            (last.id.as_str(), last.licence.as_deref()),
            ("default", Some("unknown"))
        );
        assert!(last.profile.is_none() && !last.language_default);
    }

    #[test]
    fn a_profile_needs_its_archive_and_its_credit() {
        let (m, _) = small_entry();
        let with = |f: &dyn Fn(&mut Manifest)| {
            let mut x = m.clone();
            f(&mut x);
            x.validate()
        };
        assert!(
            with(&|x| x.voice_pack = None)
                .unwrap_err()
                .contains("voice_pack")
        );
        assert!(
            with(&|x| x.presets[0].credit = None)
                .unwrap_err()
                .contains("credit")
        );
        assert!(
            with(&|x| x.presets[0].licence = None)
                .unwrap_err()
                .contains("licence")
        );
        assert!(
            with(&|x| x.presets[0].source = None)
                .unwrap_err()
                .contains("source")
        );
        assert!(
            with(&|x| x.presets[0].gender = None)
                .unwrap_err()
                .contains("gender")
        );
        for bad in ["../a.cbv", "v/a.cbv", ""] {
            let e = with(&|x| x.presets[0].profile.as_mut().unwrap().file = bad.into());
            assert!(e.unwrap_err().contains("plain file name"), "{bad}");
        }
        assert!(with(&|x| x.presets[0].profile.as_mut().unwrap().sha256 = "ABC".into()).is_err());
        assert!(
            with(&|x| x.presets[1].profile = x.presets[0].profile.clone())
                .unwrap_err()
                .contains("share a file")
        );
        assert!(with(&|x| x.voice_pack.as_mut().unwrap().url = "http://x/y.zip".into()).is_err());
        assert!(with(&|x| x.voice_pack.as_mut().unwrap().sha256 = String::new()).is_err());
        assert!(with(&|x| x.voice_pack.as_mut().unwrap().size = 0).is_err());
    }

    #[test]
    fn only_declared_files_are_installed_and_each_is_checked() {
        let (m, mut files) = small_entry();
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("pack.zip");
        let dir = tmp.path().join("model").join(DIR);
        std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
        assert!(!is_installed(m, &dir));

        files.push(("manifest.json", b"{}".to_vec()));
        files.push(("../escape.cbv", b"no".to_vec()));
        files.push(("extra.cbv", b"not declared".to_vec()));
        archive(&zip, &files);
        install_from_archive(m, &zip, &dir).unwrap();
        assert!(is_installed(m, &dir));
        let mut names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["ATTRIBUTION.md", "a.cbv", "b.cbv"]);
        assert!(!tmp.path().join("escape.cbv").exists());

        // Adopting copies the profile, checked again.
        let p = &m.presets[0];
        let dest = tmp.path().join("voice").join("voice.cbv");
        copy_profile(p, &dir, &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"CBXVOICE1\nwoman");
        std::fs::write(dir.join("a.cbv"), b"CBXVOICE1\nwomaN").unwrap();
        assert!(matches!(
            copy_profile(p, &dir, &dest),
            Err(EngineError::Corrupt { .. })
        ));

        // An archive whose profile is not the declared one (same size) is
        // refused, and what was installed stays.
        std::fs::write(dir.join("a.cbv"), b"CBXVOICE1\nwoman").unwrap();
        files[1].1 = b"CBXVOICE1\nmaN".to_vec();
        archive(&zip, &files);
        let err = install_from_archive(m, &zip, &dir).unwrap_err();
        assert!(
            matches!(err, EngineError::Corrupt { ref file } if file == "b.cbv"),
            "{err}"
        );
        assert!(is_installed(m, &dir));
        // So is one without a declared profile, or without the credits.
        archive(&zip, &files[..1]);
        assert!(install_from_archive(m, &zip, &dir).is_err());
        archive(&zip, &small_entry().1[..2]);
        let err = install_from_archive(m, &zip, &dir).unwrap_err();
        assert!(matches!(err, EngineError::Corrupt { ref file } if file == "ATTRIBUTION.md"));
        assert!(
            !dir.parent()
                .unwrap()
                .join(format!(".{DIR}.staging"))
                .exists()
        );
    }

    /// The published archive itself, when a copy is at hand
    /// (`CLONE_STUDIO_CHATTERBOX_VOICES=<zip>`): every declared profile is
    /// in it with its size and SHA-256, and starts with the profile magic.
    #[test]
    #[ignore = "needs the published archive"]
    fn the_published_archive_installs() {
        let zip = PathBuf::from(std::env::var_os("CLONE_STUDIO_CHATTERBOX_VOICES").unwrap());
        let m = entry();
        let pack = m.voice_pack.as_ref().unwrap();
        assert_eq!(std::fs::metadata(&zip).unwrap().len(), pack.size);
        assert_eq!(crate::models::sha256_file(&zip).unwrap(), pack.sha256);
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("model").join(DIR);
        std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
        install_from_archive(m, &zip, &dir).unwrap();
        assert!(is_installed(m, &dir));
        for (_, f) in profiles(m) {
            assert!(
                std::fs::read(dir.join(&f.file))
                    .unwrap()
                    .starts_with(b"CBXVOICE1\n")
            );
        }
        // The manifest inside is the copy the declaration is tested against.
        let inside = {
            let mut z = zip::ZipArchive::new(std::fs::File::open(&zip).unwrap()).unwrap();
            let mut s = String::new();
            std::io::Read::read_to_string(&mut z.by_name("manifest.json").unwrap(), &mut s)
                .unwrap();
            s
        };
        assert_eq!(
            inside.replace("\r\n", "\n"),
            PUBLISHED.replace("\r\n", "\n")
        );
    }
}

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

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

fn is_shared_lib(name: &str) -> bool {
    name.ends_with(".dll")
        || name.ends_with(".dylib")
        || name.ends_with(".so")
        || name.contains(".so.")
}

fn collect_libs(src: &Path, desired: &mut BTreeMap<OsString, PathBuf>) -> usize {
    let mut n = 0;
    for entry in fs::read_dir(src).unwrap_or_else(|e| panic!("read {}: {e}", src.display())) {
        let path = entry.unwrap().path();
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if is_shared_lib(name) {
            desired.insert(OsString::from(name), path);
            n += 1;
        }
    }
    n
}

fn copy_if_changed(src: &Path, dst: &Path) {
    if let (Ok(sm), Ok(dm)) = (fs::metadata(src), fs::metadata(dst))
        && sm.len() == dm.len()
        && let (Ok(st), Ok(dt)) = (sm.modified(), dm.modified())
        && dt >= st
    {
        return;
    }
    fs::copy(src, dst)
        .unwrap_or_else(|e| panic!("copy {} -> {}: {e}", src.display(), dst.display()));
}

/// Stages transcribe.cpp's shared libraries and dynamic backend modules into
/// `resources/transcribe-libs/` for Tauri bundles, and removes stale ones when
/// building statically (CPU-only or macOS Metal).
fn stage_transcribe_libs() {
    for var in [
        "DEP_CS_ENGINE_TRANSCRIBE_RUNTIME_DIR",
        "DEP_CS_ENGINE_TRANSCRIBE_MODULE_DIR",
        "DEP_CS_ENGINE_TRANSCRIBE_LIB_DIR",
    ] {
        println!("cargo:rerun-if-env-changed={var}");
    }

    let dest = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("transcribe-libs");
    fs::create_dir_all(&dest).unwrap_or_else(|e| panic!("create {}: {e}", dest.display()));

    let mut desired = BTreeMap::new();
    if let Some(runtime_dir) = env::var_os("DEP_CS_ENGINE_TRANSCRIBE_RUNTIME_DIR") {
        let runtime_dir = PathBuf::from(runtime_dir);
        let runtime_count = collect_libs(&runtime_dir, &mut desired);
        assert!(
            runtime_count > 0,
            "no transcribe runtime libraries in {}",
            runtime_dir.display()
        );

        if let Some(module_dir) = env::var_os("DEP_CS_ENGINE_TRANSCRIBE_MODULE_DIR") {
            let module_dir = PathBuf::from(module_dir);
            let module_count = collect_libs(&module_dir, &mut desired);
            assert!(
                module_count > 0,
                "no transcribe backend modules in {}",
                module_dir.display()
            );
        }

        // Linux: let the app binary find libtranscribe.so and its sibling ggml
        // modules in Tauri's installed resource directory (`../lib/<app>`),
        // beside the exe (`$ORIGIN`), or in Cargo's build tree during dev/tests.
        if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
            println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN");
            println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN/../lib/Clone Studio");
            println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN/../lib/clone-studio");
            if let Some(lib_dir) = env::var_os("DEP_CS_ENGINE_TRANSCRIBE_LIB_DIR") {
                println!(
                    "cargo:rustc-link-arg=-Wl,-rpath,{}",
                    Path::new(&lib_dir).display()
                );
            }
        }
    }

    // Remove stale libraries no longer in this build posture without touching
    // unchanged files (avoids triggering unnecessary Cargo rebuilds).
    for entry in fs::read_dir(&dest).unwrap_or_else(|e| panic!("read {}: {e}", dest.display())) {
        let path = entry.unwrap().path();
        if let Some(name) = path.file_name()
            && !desired.contains_key(name)
            && path.is_file()
        {
            fs::remove_file(&path)
                .unwrap_or_else(|e| panic!("remove stale {}: {e}", path.display()));
        }
    }

    for (name, src) in desired {
        copy_if_changed(&src, &dest.join(name));
    }
}

/// Links Apple's compiler runtime (`libclang_rt.osx.a`) for macOS Metal builds.
///
/// `transcribe-cpp-sys` compiles Objective-C Metal checks with `@available(...)`,
/// which emits calls to `___isPlatformVersionAtLeast`. Release LTO links with
/// `-nodefaultlibs`, omitting `clang_rt.osx` unless linked explicitly.
fn link_macos_clang_rt() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos")
        || env::var_os("CARGO_FEATURE_METAL").is_none()
    {
        return;
    }
    let Ok(out) = std::process::Command::new("clang")
        .arg("--print-resource-dir")
        .output()
    else {
        return;
    };
    if !out.status.success() {
        return;
    }
    let dir = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim())
        .join("lib")
        .join("darwin");
    if dir.join("libclang_rt.osx.a").is_file() {
        println!("cargo:rustc-link-search=native={}", dir.display());
        println!("cargo:rustc-link-lib=static=clang_rt.osx");
    }
}

fn main() {
    stage_transcribe_libs();
    link_macos_clang_rt();
    tauri_build::build()
}

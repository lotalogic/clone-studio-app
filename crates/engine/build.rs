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

//! Build script for `cs-engine`.
//!
//! 1. Forwards `transcribe-cpp`'s runtime and dynamic-backend module paths
//!    (`DEP_TRANSCRIBE_CPP_*`) as `DEP_CS_ENGINE_TRANSCRIBE_*` so `src-tauri`
//!    can bundle the shared libraries in `dynamic-backends` builds (Vulkan /
//!    CUDA on Windows and Linux). In static builds (CPU-only, macOS Metal) the
//!    runtime keys are unset and nothing is bundled.
//! 2. On Unix shared builds, adds `DEP_TRANSCRIBE_CPP_LIB_DIR` to the rpath
//!    for `cs-engine`'s own tests and examples (`rustc-link-arg` does not
//!    propagate from `transcribe-cpp`).
//! 3. On Windows with the `vulkan` feature, adds `%VULKAN_SDK%\Lib` to the
//!    linker search path in case a static Vulkan link asks for `vulkan-1.lib`.

use std::env;
use std::path::Path;

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();

    for (src, dst) in [
        ("DEP_TRANSCRIBE_CPP_RUNTIME_DIR", "transcribe_runtime_dir"),
        ("DEP_TRANSCRIBE_CPP_MODULE_DIR", "transcribe_module_dir"),
        ("DEP_TRANSCRIBE_CPP_LIB_DIR", "transcribe_lib_dir"),
    ] {
        println!("cargo:rerun-if-env-changed={src}");
        if let Some(val) = env::var_os(src) {
            println!("cargo:{dst}={}", Path::new(&val).display());
        }
    }

    if target_os != "windows"
        && env::var_os("DEP_TRANSCRIBE_CPP_RUNTIME_DIR").is_some()
        && let Some(lib_dir) = env::var_os("DEP_TRANSCRIBE_CPP_LIB_DIR")
    {
        println!(
            "cargo:rustc-link-arg=-Wl,-rpath,{}",
            Path::new(&lib_dir).display()
        );
    }

    println!("cargo:rerun-if-env-changed=VULKAN_SDK");
    if target_os == "windows" && env::var_os("CARGO_FEATURE_VULKAN").is_some() {
        match env::var_os("VULKAN_SDK") {
            Some(sdk) => {
                let lib = Path::new(&sdk).join("Lib");
                println!("cargo:rustc-link-search=native={}", lib.display());
            }
            None => println!(
                "cargo:warning=feature vulkan without VULKAN_SDK: vulkan-1.lib will not be found"
            ),
        }
    }
}

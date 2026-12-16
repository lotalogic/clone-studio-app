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
use serde_json::json;

const SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

/// A community French checkpoint for the shipped Pocket TTS adapter, as a
/// model would write it: with a size and a hash of its own, both wrong.
fn raw() -> serde_json::Value {
    json!({
        "id": "pocket-tts-fr-community",
        "name": "Pocket TTS French (community)",
        "description": "A community fine-tune of Pocket TTS's French model.",
        "upstream": ["https://huggingface.co/someone/pocket-tts-fr", "javascript:alert(1)"],
        "engine": "python-host",
        "adapter": "pocket-tts",
        "licence": {"weights": "mit"},
        "languages": ["fr"],
        "clones": false,
        "presets": [{"id": "fr-a", "name": "A", "language": "fr", "gender": "female"}],
        "files": [
            {"repo": "someone/pocket-tts-fr", "revision": "main",
             "repo_path": "fr/model.safetensors", "language": "fr",
             "size": 3, "sha256": "0000000000000000000000000000000000000000000000000000000000000000"},
            {"repo": "someone/pocket-tts-fr", "repo_path": "fr/tokenizer.json", "language": "fr"}
        ]
    })
}

fn proposal(v: serde_json::Value) -> Proposal {
    serde_json::from_value(v).unwrap()
}

fn hub() -> FakeResolver {
    let r = FakeResolver::default().with_repo(
        "someone/pocket-tts-fr",
        "cc-by-4.0",
        &[
            ("fr/model.safetensors", 219_000_000, Some(SHA)),
            ("fr/tokenizer.json", 12, None),
            ("fr/model.bin", 219_000_000, Some(SHA)),
        ],
    );
    r.small.lock().unwrap().push((
        "someone/pocket-tts-fr".into(),
        "fr/tokenizer.json".into(),
        b"{\"vocab\": 1}".to_vec(),
    ));
    r
}

#[tokio::test]
async fn the_hubs_numbers_are_used_never_the_models() {
    let r = hub();
    let e = resolve(&proposal(raw()), &r).await.unwrap();
    assert_eq!(e.download_bytes, 219_000_012);
    assert_eq!(e.weights_licence, "cc-by-4.0");
    assert_eq!(e.claimed_licence.as_deref(), Some("mit"));
    assert!(e.commercial_use);
    assert_eq!(e.code_licence, "MIT");
    assert_eq!(
        (e.adapter.as_str(), e.adapter_name.as_str()),
        ("pocket-tts", "Pocket TTS")
    );
    assert_eq!(e.file_count, 2);
    assert_eq!(e.preset_count, 1);
    let m = catalogue::parse_user_entry(&e.text, &e.id).unwrap();
    let model = &m.files[0];
    assert_eq!(model.size, 219_000_000);
    assert_eq!(model.sha256, SHA);
    // The revision asked ("main") is pinned to the commit the Hub gave.
    let commit = &e.sources[0].commit;
    assert_eq!(commit.len(), 40);
    assert_eq!(model.revision.as_deref(), Some(commit.as_str()));
    assert_eq!(m.files[1].revision.as_deref(), Some(commit.as_str()));
    // The small file without a published hash was hashed by the engine.
    assert_eq!(
        m.files[1].sha256,
        format!("{:x}", Sha256::digest(b"{\"vocab\": 1}"))
    );
    // The adapter's environment and runtime facts, never the model's.
    assert_eq!(m.adapter.as_deref(), Some("pocket-tts"));
    assert_eq!(m.shipped().map(|s| s.dir), Some("pocket-tts"));
    assert_eq!(m.license.weights_url, e.sources[0].page);
    assert!(m.upstream.iter().all(|u| u.starts_with("https://")));
    assert!(!e.text.contains("javascript"));
    assert_eq!(*r.asked.lock().unwrap(), ["someone/pocket-tts-fr@main"]);
}

#[tokio::test]
async fn only_shipped_adapters_and_data_files() {
    let r = hub();
    let with = |f: &dyn Fn(&mut serde_json::Value)| {
        let mut v = raw();
        f(&mut v);
        proposal(v)
    };
    type Case = (Proposal, fn(&ProposalError) -> bool);
    let cases: Vec<Case> = vec![
        (with(&|v| v["engine"] = json!("zonos-server")), |e| {
            matches!(e, ProposalError::UnknownEngine(_))
        }),
        (with(&|v| v["engine"] = json!("vllm")), |e| {
            matches!(e, ProposalError::UnknownEngine(_))
        }),
        (with(&|v| v["adapter"] = json!("my-new-arch")), |e| {
            matches!(e, ProposalError::UnknownAdapter(_))
        }),
        (with(&|v| v["adapter"] = json!("omnivoice")), |e| {
            matches!(e, ProposalError::UnknownAdapter(_))
        }),
        (
            with(&|v| v["files"][0]["repo_path"] = json!("fr/adapter.py")),
            |e| matches!(e, ProposalError::FileType(_)),
        ),
        (
            with(&|v| v["files"][0]["repo_path"] = json!("fr/model.bin")),
            |e| matches!(e, ProposalError::FileType(_)),
        ),
        (
            with(&|v| v["files"][0]["path"] = json!("../../bin/x.json")),
            |e| matches!(e, ProposalError::BadSource(_)),
        ),
        (with(&|v| v["id"] = json!("kokoro")), |e| {
            matches!(e, ProposalError::IdTaken(_))
        }),
        (with(&|v| v["id"] = json!("Bad Id")), |e| {
            matches!(e, ProposalError::BadId(_))
        }),
        (
            with(&|v| v["files"][0]["repo"] = json!("https://evil.example/x")),
            |e| matches!(e, ProposalError::BadSource(_)),
        ),
        (
            with(&|v| v["files"][0]["repo_path"] = json!("fr/missing.safetensors")),
            |e| matches!(e, ProposalError::NotFound { .. }),
        ),
    ];
    for (p, ok) in cases {
        let e = resolve(&p, &r).await.unwrap_err();
        assert!(ok(&e), "{e}");
    }
    // Refused before the Hub is asked, except the missing file.
    assert_eq!(r.asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn gated_or_unlicensed_repositories_are_refused() {
    let r = hub();
    r.repos.lock().unwrap()[0].1.gated = true;
    let e = resolve(&proposal(raw()), &r).await.unwrap_err();
    assert_eq!(e, ProposalError::Gated("someone/pocket-tts-fr".into()));
    let r = hub();
    r.repos.lock().unwrap()[0].1.licence = None;
    let e = resolve(&proposal(raw()), &r).await.unwrap_err();
    assert_eq!(e, ProposalError::NoLicence("someone/pocket-tts-fr".into()));
}

#[test]
fn code_anywhere_in_a_proposal_is_found() {
    assert_eq!(code_key(&raw()), None);
    let mut v = raw();
    v["requirements"] = json!(["torch"]);
    assert_eq!(code_key(&v).as_deref(), Some("requirements"));
    let mut v = raw();
    v["files"][1]["url"] = json!("https://evil.example/run.sh");
    assert_eq!(code_key(&v).as_deref(), Some("url"));
    let mut v = raw();
    v["adapter_code"] = json!("import os");
    assert_eq!(code_key(&v).as_deref(), Some("adapter_code"));
    // Unknown fields do not parse at all.
    let mut v = raw();
    v["anything"] = json!(1);
    assert!(serde_json::from_value::<Proposal>(v).is_err());
}

#[tokio::test]
async fn saved_once_and_only_its_entry() {
    let r = hub();
    let mut v = raw();
    v["id"] = json!("pocket-tts-fr-saved");
    let e = resolve(&proposal(v), &r).await.unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let m = save(tmp.path(), &e).unwrap();
    assert_eq!(m.id, "pocket-tts-fr-saved");
    let folder = tmp.path().join("catalogue/pocket-tts-fr-saved");
    let names: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["entry.toml"]);
    let (valid, listing) = catalogue::load(tmp.path());
    assert_eq!(valid.len(), 1);
    assert!(listing[0].valid);
    assert!(save(tmp.path(), &e).unwrap_err().contains("exists"));
    // A tampered text does not save.
    let mut bad = e.clone();
    bad.id = "other".into();
    assert!(save(tmp.path(), &bad).is_err());
}

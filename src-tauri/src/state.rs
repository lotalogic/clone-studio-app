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

use cs_audio::AudioEngine;
use cs_engine::{CancellationToken, Engine, EngineOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::clips::ClipStore;
use crate::error::Result;
use crate::generated::GeneratedStore;
use crate::settings::{self, Settings};

pub struct AppState {
    pub audio: Arc<AudioEngine>,
    pub engine: Arc<Engine>,
    pub speech_timings: Arc<cs_server::speech_latency::SpeechTimings>,
    /// What the app did in web discussions this session (bounded, in
    /// memory): `action_history`, and the acts the delete workflow names.
    pub action_history: Arc<cs_server::action_history::ActionHistory>,
    /// The session's pseudonyms of known names (never sent to a model).
    pub pseudonyms: Arc<cs_server::pseudonyms::Pseudonyms>,
    /// Bounded in-memory ring of the last 5 assistant turns' timings (no text).
    pub turn_history: Arc<cs_server::TurnHistory>,
    /// Held across the file write so concurrent updates are saved in order.
    pub settings: tokio::sync::Mutex<Settings>,
    /// `SettingsDocument.revision`: bumped by every saved change.
    pub settings_revision: AtomicU64,
    pub settings_path: PathBuf,
    pub clips: Arc<ClipStore>,
    /// Token of the running setup; `None` when no setup runs.
    pub setup: Mutex<Option<CancellationToken>>,
    /// Token of the running `install_model`; `None` when none runs.
    pub model_install: Mutex<Option<CancellationToken>>,
    pub installation: crate::installation::Installation,
    /// Token of the running video import; `None` when none runs.
    pub import: Mutex<Option<CancellationToken>>,
    /// Token of the running `clean_reference`; `None` when none runs.
    pub clean: Mutex<Option<CancellationToken>>,
    /// The UI asked for the level monitor (cs-audio does not expose it).
    pub monitor_on: AtomicBool,
    /// Generated audios of every voice, on disk.
    pub generated: Arc<GeneratedStore>,
    /// A chosen audio device that stopped working: the default meanwhile.
    pub device_fallback: crate::device_fallback::DeviceFallback,
    /// Cloned voice selected as active for voice messages ("je veux utiliser la voix de John").
    pub active_voice: crate::active_voice::ActiveVoiceStore,
    /// Reference WAVs handed to OmniVoice, one per voice creation in progress.
    recordings_dir: PathBuf,
    next_reference: AtomicU64,
}

impl AppState {
    /// `data_dir`: the Tauri app data directory. Reads the settings file and
    /// clears stale reference WAVs and checks the download memory, so call it
    /// outside the async runtime (the setup hook). `zonos3_runtime`: the
    /// ZONOS3-Mini runtime of the app's resources, if any.
    pub fn new(
        data_dir: &Path,
        zonos3_runtime: Option<std::path::PathBuf>,
        seed_models_dir: Option<std::path::PathBuf>,
    ) -> Result<Self> {
        let settings_path = data_dir.join(settings::FILE_NAME);
        let recordings_dir = data_dir.join("recordings");
        clear_stale_references(&recordings_dir);
        let engine = Engine::new(
            data_dir,
            EngineOptions {
                zonos3_runtime_dir: zonos3_runtime,
                seed_models_dir,
                ..EngineOptions::default()
            },
        );
        let mut settings = settings::load(&settings_path);
        // `--first-run=keep`: the kept installation shows its first run again.
        if crate::first_run::root().is_some_and(|r| r.replay) {
            crate::owner::replay_flags(&mut settings);
            if let Err(e) = settings::save(&settings_path, &settings) {
                log::warn!("first run: the replay flags were not saved: {e}");
            }
            log::info!("first run: replayed on the kept test data (the setup wizard comes first)");
        }
        // The download memory: checked against the disk, bounded by its cap.
        engine.start_download_memory(settings::download_cap_bytes(&settings));
        let stt = engine.restore_stt_model(settings.stt_model_id.as_deref());
        log::info!("speech-to-text model: {}", stt.id);
        let llm = engine.restore_llm_model(settings.llm_model_id.as_deref());
        // The models' parameters (`model_params`), as the user set them.
        sync_engine(&engine, &settings);
        log::info!("local language model: {}", llm.id);
        let pseudonyms: Arc<cs_server::pseudonyms::Pseudonyms> = Default::default();
        Ok(Self {
            audio: Arc::new(AudioEngine::new()?),
            engine: Arc::new(engine),
            speech_timings: Default::default(),
            action_history: Arc::new(cs_server::action_history::ActionHistory::with_names(
                pseudonyms.clone(),
            )),
            pseudonyms,
            turn_history: Default::default(),
            settings: tokio::sync::Mutex::new(settings),
            settings_revision: AtomicU64::new(1),
            settings_path,
            clips: Arc::new(ClipStore::default()),
            setup: Mutex::new(None),
            model_install: Mutex::new(None),
            installation: Default::default(),
            import: Mutex::new(None),
            clean: Mutex::new(None),
            monitor_on: AtomicBool::new(false),
            generated: Arc::new(GeneratedStore::new(data_dir.join("generated"))),
            device_fallback: Default::default(),
            active_voice: Default::default(),
            recordings_dir,
            next_reference: AtomicU64::new(0),
        })
    }

    /// Where reference WAVs wait while a voice is being created.
    pub fn recordings_dir(&self) -> &Path {
        &self.recordings_dir
    }

    /// A fresh path for the reference WAV of one voice creation. OmniVoice
    /// only reads it while cloning (the profile holds what it needs), so the
    /// caller deletes it right after; a crash in between is cleaned up at the
    /// next start.
    pub fn new_reference_wav(&self) -> PathBuf {
        let n = self.next_reference.fetch_add(1, Ordering::Relaxed);
        self.recordings_dir
            .join(format!("reference-{}-{n}.wav", std::process::id()))
    }
}

/// The recordings directory only ever holds reference WAVs of creations in
/// progress (and, from earlier versions, one `reference-<lang>.wav` per
/// language). None of them is still needed at startup.
fn clear_stale_references(dir: &Path) {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => log::debug!("removed stale reference recordings in {}", dir.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => log::warn!("could not clear {}: {e}", dir.display()),
    }
}

/// What the engine reads from the settings: the models' parameters, the
/// languages an install takes (the assistant's and the interface's) and
/// the Hugging Face token.
pub fn sync_engine(engine: &Engine, s: &settings::Settings) {
    engine.set_model_values(s.model_params.clone().into_iter().collect());
    let mut langs = vec![crate::assistant::language_of(s)];
    if let Some(ui) = crate::ui_language::explicit(s) {
        langs.push(ui);
    }
    engine.set_install_preferences(langs, s.huggingface_token.clone());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_references_are_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let rec = dir.path().join("recordings");
        std::fs::create_dir_all(&rec).unwrap();
        std::fs::write(rec.join("reference-fr.wav"), b"RIFF").unwrap();
        std::fs::write(rec.join("reference-123-0.wav"), b"RIFF").unwrap();
        clear_stale_references(&rec);
        assert!(!rec.exists());
        clear_stale_references(&rec); // nothing there: no error
    }
}

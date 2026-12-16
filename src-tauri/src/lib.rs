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

//! Tauri shell of Clone Studio: app state, settings, and the commands and
//! events of `src/lib/api.ts`, wired over `cs-audio` and `cs-engine`.

mod active_voice;
mod artifacts;
mod ask_brain;
mod assistant;
mod audio_devices;
mod audio_encode;
mod brains;
mod cli_brain;
mod cli_install;
mod clipboard;
mod clips;
mod commands;
mod data_home;
mod designed;
#[cfg(any(target_os = "macos", windows))]
mod desktop;
mod dev_driver;
mod dev_tasks;
mod developer;
mod device_fallback;
mod echo_hold;
#[cfg(test)]
mod echo_sim;
mod editing;
mod error;
mod first_run;
mod generated;
mod generated_audio;
mod greeting;
mod guides;
mod handsfree;
mod hardware;
mod ignored;
mod installation;
mod interpreter;
mod isolation;
mod languages;
mod late;
mod llm_warm;
mod local_api;
mod log_file;
mod media_gate;
mod model_entries;
mod model_requests;
mod models_folder;
mod outreach;
mod owner;
mod page;
#[cfg(target_os = "macos")]
mod page_webcrypto;
mod privacy;
// Kept site sessions are macOS-only (`page::sessions_supported`); the code
// they share with the other platforms only needs the key size.
#[cfg(not(target_os = "macos"))]
mod page_webcrypto {
    pub const KEY_BYTES: usize = 16;
}
mod page_session;
mod paste;
mod presence;
mod press;
mod process;
mod projects;
mod provider_models;
mod resume;
#[cfg(debug_assertions)]
mod selftest;
#[cfg(all(debug_assertions, windows))]
mod selftest_turn;
mod settings;
mod settings_api;
mod settings_doc;
mod stage;
mod state;
mod transport;
mod ui_language;
mod voice_deletion;
mod voice_language;
mod voice_message;
mod watch_discussion;

/// The voice message's host sequence, for the real-WebView probe
/// (`examples/page_mic_probe.rs`): the app's own code, not a copy.
#[doc(hidden)]
pub mod page_session_probe {
    pub use crate::page_session::{
        Kept, SessionHost, WebSession, answer, forget, keep, session_key_in,
    };
}

#[doc(hidden)]
pub mod audio_encode_probe {
    pub use crate::audio_encode::{Encoded, Eval, caps, encode, packets};
}

#[doc(hidden)]
pub mod voice_message_probe {
    pub use crate::voice_message::{AudioFile, PageOps, run, run_file};
}
mod voice_model;
mod voice_print;
mod voices;
mod volume;

use std::time::Duration;
use tauri::{Manager, RunEvent};

use state::AppState;

/// Upper bound on a clean sidecar stop at exit. Past it the process exits
/// anyway and the sidecar follows when its stdin closes.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

/// Stack of every thread of the async runtime (its workers and its blocking
/// pool). Tokio's default is 2 MiB; a hands-free turn sent to the Claude
/// Code brain overflowed it twice in a debug build (2026-11-25): debug
/// frames give every `.await` its own copy of the awaited future, and the
/// turn's frames added up. The futures were shrunk (`turn_futures_stay_small`
/// in `assistant.rs`, the clippy thresholds in `clippy.toml`); this is the
/// margin. The memory is reserved, not used: pages are committed only when
/// touched, so the cost is address space (8 MiB per thread: about 100 MiB
/// for the workers of a 12-core machine, more only while the blocking pool
/// grows), not RAM.
const RUNTIME_STACK_BYTES: usize = 8 * 1024 * 1024;

/// Hands Tauri a runtime like its own (multi-threaded, IO and time,
/// `tokio-rt-worker` threads) but with [`RUNTIME_STACK_BYTES`] stacks.
/// Before anything uses `tauri::async_runtime`. On failure Tauri's default
/// runtime is used.
fn install_runtime() {
    match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("tokio-rt-worker")
        .thread_stack_size(RUNTIME_STACK_BYTES)
        .build()
    {
        Ok(rt) => {
            tauri::async_runtime::set(rt.handle().clone());
            // The runtime lives as long as the process: Tauri keeps only a
            // handle, and dropping the runtime would stop every task.
            std::mem::forget(rt);
        }
        Err(e) => log::warn!("async runtime with larger stacks not built ({e}); default used"),
    }
}

fn init_logging() {
    // transcribe.cpp and ggml log every model load at info level; keep their
    // warnings only.
    let env = env_logger::Env::default().default_filter_or("info,transcribe_cpp=warn");
    let mut b = env_logger::Builder::from_env(env);
    if log_file::TO_FILE {
        // No console to write to (`log_file.rs`).
        b.target(env_logger::Target::Pipe(Box::new(log_file::LateFile)));
    }
    let _ = b.try_init();
}

// `tauri::generate_context!()` expands to a closure with a large frame (the
// app's context and embedded assets); it runs once, on the main thread, at
// launch, not on a runtime worker.
#[allow(clippy::large_stack_frames)]
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    init_logging();
    install_runtime();
    // Read (and logged) once, before any window asks for it.
    let _ = ui_language::launch_override();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        // The UI opens a video's YouTube page when the embedded player is
        // unavailable; the capability limits it to YouTube URLs. Revealing
        // files goes through `reveal_path`, which calls the plugin from Rust
        // and needs no capability.
        // Its link script is injected into every webview, the page view
        // included: it took `target=_blank` clicks (Google News articles),
        // cancelled them and asked IPC to open them, which a remote page may
        // not do, so nothing opened (seen with examples/webview_probe.rs).
        // The app's own links call `openInBrowser` themselves.
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .setup(|app| {
            // The one data root every path of the app derives from: the
            // real data directory, or a test one with `--first-run`
            // (`first_run.rs`), in which case the real one is never touched.
            // The real data directory: the local application data, the
            // roaming one moved there once (`data_home.rs`); a first-run
            // launch moves nothing.
            let (roaming, local) = (app.path().app_data_dir()?, app.path().app_local_data_dir()?);
            let (real, migration) = if first_run::launch_mode() == first_run::Mode::Off {
                data_home::choose(&roaming, &local)
            } else {
                (
                    data_home::peek(&roaming, &local),
                    data_home::Migration::Nothing,
                )
            };
            let root = first_run::init(&real)?;
            languages::init(&root.dir);
            // The user's messaging-site descriptors, beside the shipped ones.
            cs_server::messaging_sites::load_user(
                &root.dir.join(cs_server::messaging_sites::USER_FOLDER),
            );
            let data_dir = root.dir.clone();
            log_file::attach(&data_dir);
            log::info!("app data: {}", data_dir.display());
            data_home::log(&real, &roaming, &migration);
            // Before the engine: no model file is open, no model process
            // runs, so the heavy data can move (`models_folder.rs`).
            models_folder::apply_at_launch(root);
            // In first-run mode the window's title says so too: the UI sets
            // it (`setWindowTitle`), in the interface language.
            // Windows: the dark theme whatever the system's app mode. The
            // webviews then report `prefers-color-scheme: dark`, which the
            // window's and the stage's styles follow.
            #[cfg(windows)]
            app.set_theme(Some(tauri::Theme::Dark));
            #[cfg(windows)]
            if let Some(why) = audio_devices::microphone_blocked() {
                log::warn!("microphone: {why}; every input will be silent");
            }
            // The ZONOS3-Mini runtime shipped with the app (Windows:
            // `tauri.windows.conf.json` maps the built runtime there); a
            // folder without its manifest (a checkout without the build,
            // other systems) falls back to the development build.
            let zonos3_runtime = app
                .path()
                .resolve("zonos3-mini", tauri::path::BaseDirectory::Resource)
                .ok();
            log::info!(
                "bundled ZONOS3-Mini runtime: {}",
                zonos3_runtime
                    .as_deref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "(no resource directory)".into())
            );
            let state = AppState::new(&data_dir, zonos3_runtime, root.seed_models_dir.clone())?;
            // Model servers a crashed or killed previous run left alive. In
            // the background: it may wait a little for them to exit, and it
            // never touches what this run starts (their parent is alive).
            let engine = state.engine.clone();
            let _ = std::thread::Builder::new()
                .name("cs-orphan-sweep".into())
                .spawn(move || {
                    let r = engine.sweep_orphans();
                    if !r.killed.is_empty() {
                        log::warn!(
                            "killed {} leftover model process(es): {:?}",
                            r.killed.len(),
                            r.killed
                        );
                    }
                });
            // Off by default; started here only if the user turned it on.
            // Nothing else holds the settings yet: try_lock cannot fail here
            // (and, unlike blocking_lock, cannot panic on a runtime thread).
            let api_settings = state
                .settings
                .try_lock()
                .map(|s| s.clone())
                .unwrap_or_default();
            app.manage(state);
            app.manage(voice_deletion::VoiceDeletions::default());
            app.manage(std::sync::Arc::new(cs_server::late::Background::default()));
            app.manage(model_requests::ModelRequests::default());
            app.manage(page::PageViews::new(&api_settings));
            app.manage(model_requests::ModelRemovals::default());
            app.manage(model_entries::ModelEntries::default());
            // Before the assistant: its tools include the stage's.
            app.manage(volume::Volume::default());
            app.manage(audio_devices::DeviceMemory::default());
            app.manage(brains::GuidedSetup::default());
            app.manage(cli_install::SignIns::default());
            app.manage(owner::Owner::default());
            // Before the stage: the project and dev-task workflows reach their stores.
            let project_store = cs_server::projects::ProjectStore::new(&data_dir);
            app.manage(projects::Projects(project_store.clone()));
            let registry = app.state::<state::AppState>().engine.child_registry();
            app.manage(dev_tasks::DevTasks::new(
                app.handle(),
                &data_dir,
                registry.clone(),
            ));
            app.manage(watch_discussion::DiscussionWatch::default());
            app.manage(outreach::OutreachBatch::default());
            app.manage(stage::StageHost::new(
                app.handle(),
                &data_dir,
                &api_settings,
            ));
            let api = local_api::LocalApi::new(app.handle(), &data_dir, &api_settings);
            let assistant = assistant::Assistant::new(app.handle(), &data_dir, &api.queue);
            // The CLI providers' own tools instance (its `stop_speaking`
            // stops only what a CLI's `speak` started), same clone queue.
            app.manage(
                cli_brain::CliBrains::new(
                    local_api::app_tools(app.handle(), &api.queue, true),
                    &data_dir,
                    registry,
                    project_store,
                )
                .with_guard(privacy::guard(app.handle())),
            );
            app.manage(api);
            app.manage(assistant);
            app.manage(llm_warm::LlmWarm::default());
            app.manage(interpreter::Interpreter::default());
            app.manage(handsfree::HandsFree::new(&api_settings));
            app.manage(media_gate::MediaGate::default());
            #[cfg(target_os = "macos")]
            page::follow_media(app.handle().clone());
            app.manage(voice_print::VoicePrints::default());
            app.manage(isolation::Isolations::default());
            assistant::install_memory_listener(app.handle());
            if api_settings.local_api_enabled {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    local_api::apply_settings(&handle).await;
                });
            }
            if api_settings.telegram_enabled {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    dev_tasks::apply_telegram_settings(&handle).await;
                });
            }
            if api_settings.discord_enabled {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    dev_tasks::apply_discord_settings(&handle).await;
                });
            }
            // The assistant voice's model, and the greeting with it (or
            // the studio's last voice when the assistant has none).
            owner::refresh(app.handle());
            owner::log_at_launch(app.handle());
            greeting::at_launch(app.handle());
            handsfree::start_at_launch(app.handle(), &api_settings);
            device_fallback::spawn_watcher(app.handle());
            hardware::at_launch(app.handle());
            hardware::install_audiocpp(app.handle(), hardware::RUNTIME_DELAY);
            stage::start_at_launch(app.handle());
            resume::offer_at_launch(app.handle());
            #[cfg(debug_assertions)]
            selftest::start_if_requested(app.handle());
            Ok(())
        })
        // Only the app's own webview runs commands (the web page shown in
        // place of the assistant view runs in another one).
        .invoke_handler(page::only_main(tauri::generate_handler![
            volume::get_output_volume,
            volume::set_output_volume,
            developer::developer_workspace,
            projects::list_projects,
            projects::create_project,
            projects::get_provider_quotas,
            projects::resume_project,
            projects::remove_project,
            projects::choose_project_repository,
            dev_tasks::list_dev_tasks,
            dev_tasks::start_dev_task,
            dev_tasks::reply_dev_task,
            dev_tasks::answer_dev_task_permission,
            dev_tasks::cancel_dev_task,
            dev_tasks::settle_dev_task,
            dev_tasks::test_telegram_channel,
            dev_tasks::test_discord_channel,
            developer::choose_developer_repository,
            developer::close_developer_workspace,
            developer::launch_developer_preview,
            commands::get_app_state,
            first_run::get_launch_mode,
            commands::run_setup,
            commands::list_setup_stt_choices,
            commands::get_family_models,
            commands::cancel_setup,
            commands::list_models,
            commands::list_user_catalogue,
            commands::install_model,
            commands::cancel_model_install,
            commands::set_default_tts_model,
            commands::list_stt_models,
            commands::install_stt_model,
            commands::remove_stt_model,
            commands::select_stt_model,
            commands::list_audio_devices,
            device_fallback::get_device_fallbacks,
            device_fallback::retry_chosen_device,
            commands::set_audio_devices,
            commands::start_monitor,
            commands::stop_monitor,
            commands::play_test_sound,
            commands::start_recording,
            commands::stop_recording,
            commands::play_clip,
            commands::stop_playback,
            commands::import_reference_from_video,
            commands::cancel_import,
            commands::probe_audio_file,
            commands::import_reference_from_file,
            commands::play_audio_file_range,
            commands::get_file_source_status,
            commands::get_cleaning_capability,
            commands::install_cleaner,
            isolation::get_speaker_model,
            isolation::install_speaker_model,
            isolation::remove_speaker_model,
            isolation::list_isolation_models,
            isolation::install_isolation_model,
            isolation::remove_isolation_model,
            isolation::start_isolate_voices,
            clipboard::read_clipboard_text,
            commands::remove_cleaner,
            voice_deletion::get_voice_deletion_request,
            voice_deletion::answer_voice_deletion_request,
            installation::get_installation_status,
            model_requests::get_model_install_request,
            model_requests::answer_model_install_request,
            model_requests::get_model_removal_request,
            model_requests::answer_model_removal_request,
            model_entries::get_model_entry_request,
            model_entries::answer_model_entry_request,
            commands::remove_model,
            commands::get_model_details,
            commands::add_preset_voice,
            commands::preview_preset_voice,
            commands::clean_reference,
            commands::cancel_clean,
            commands::choose_reference_version,
            commands::play_reference_version,
            commands::list_voices,
            commands::transcribe_reference,
            commands::create_voice,
            commands::reclone_voice,
            commands::clone_voice_from_original,
            commands::transcribe_voice_original,
            designed::list_designed_voices,
            designed::preview_designed_voice,
            designed::play_designed_preview,
            designed::add_designed_voice,
            commands::rename_voice,
            commands::rename_voices,
            commands::voice_name_conflicts,
            commands::delete_voice_original,
            commands::update_voice_tuning,
            commands::delete_voice,
            commands::transcribe_dictation,
            commands::generate_speech,
            commands::list_generated,
            commands::play_generated,
            commands::preview_cloned_voice,
            commands::export_generated,
            commands::delete_generated,
            commands::list_artifacts,
            commands::list_runtimes,
            commands::reveal_path,
            local_api::get_local_api_status,
            local_api::set_local_api_enabled,
            local_api::set_local_api_port,
            local_api::regenerate_local_api_token,
            local_api::list_clone_requests,
            local_api::play_clone_request,
            local_api::approve_clone_request,
            local_api::reject_clone_request,
            assistant::list_llm_models,
            assistant::say_assistant_intro,
            assistant::prepare_assistant_intro,
            assistant::hush_assistant_intro,
            assistant::get_llm_runtime,
            assistant::install_llm_model,
            assistant::remove_llm_model,
            assistant::select_llm_model,
            assistant::unload_llm,
            assistant::get_assistant_providers,
            assistant::set_active_provider,
            assistant::update_provider,
            assistant::set_provider_api_key,
            assistant::clear_provider_api_key,
            assistant::list_provider_models,
            assistant::get_effort_options,
            assistant::test_provider_connection,
            assistant::get_assistant_settings,
            assistant::set_assistant_settings,
            assistant::list_assistant_voices,
            active_voice::get_active_voice,
            active_voice::clear_active_voice,
            assistant::get_assistant_status,
            assistant::send_assistant_text,
            assistant::start_assistant_listening,
            assistant::stop_assistant_listening,
            assistant::cancel_assistant_turn,
            assistant::get_assistant_conversation,
            assistant::new_assistant_conversation,
            assistant::set_assistant_asleep,
            assistant::clear_assistant_block,
            press::press_assistant_presence,
            brains::start_assistant_setup,
            owner::continue_initialisation,
            owner::finish_setup_wizard,
            owner::mark_wizard_voice_chosen,
            owner::list_ready_voices,
            owner::preview_ready_voice,
            settings_api::show_settings_section,
            model_requests::install_cloning_too,
            owner::adopt_ready_voice_command,
            owner::default_voice_credits,
            owner::set_assistant_declined,
            owner::turn_off_voice_filter,
            brains::pending_assistant_setup,
            brains::list_brain_cards,
            brains::choose_brain,
            brains::resume_assistant_setup,
            stage::get_stage_embed,
            stage::get_stage_install_shown,
            stage::retry_stage,
            handsfree::get_hands_free,
            handsfree::set_hands_free,
            assistant::pause_assistant,
            settings_api::get_assistant_ready,
            settings_api::get_settings_document,
            settings_api::update_settings_document,
            settings_api::run_setting_action,
            ui_language::get_ui_language,
            page::get_page_view,
            page::set_page_frame,
            page::page_go,
            page::close_page_view,
            page::show_page_tab,
            page::close_page_tab,
            page::set_page_in_front,
            page::set_page_side,
            page::set_site_session,
            page::open_page_in_browser,
            page::open_messaging_site,
        ]))
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(e) => {
            log::error!("Clone Studio could not start: {e}");
            eprintln!("Clone Studio could not start: {e}");
            std::process::exit(1);
        }
    };
    app.run(|handle, event| {
        // A closed window must not leave the microphone open.
        if let RunEvent::WindowEvent {
            event: tauri::WindowEvent::Destroyed,
            ..
        } = &event
        {
            let handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                watch_discussion::stop(&handle);
                outreach::stop(&handle);
                handsfree::stop(&handle).await;
                assistant::set_asleep(&handle, false);
            });
        }
        if let RunEvent::Exit = event {
            // Leave no Python process behind, and free Whisper before exit():
            // whisper.cpp's Metal backend asserts in its static destructor
            // when a model is still loaded. `shutdown` does both.
            watch_discussion::stop(handle);
            outreach::stop(handle);
            let Some(state) = handle.try_state::<AppState>() else {
                return;
            };
            let engine = state.engine.clone();
            tauri::async_runtime::block_on(handsfree::stop(handle));
            tauri::async_runtime::block_on(stage::shutdown(handle));
            if let Some(a) = handle.try_state::<assistant::Assistant>() {
                assistant::shutdown(&a);
            }
            // opencode keeps sessions in the user's own database: the app's
            // are deleted (`cli_brain`), within a bound.
            if let Some(c) = handle.try_state::<cli_brain::CliBrains>() {
                tauri::async_runtime::block_on(
                    c.close_opencode_sessions(std::time::Duration::from_secs(15)),
                );
            }
            if let Some(api) = handle.try_state::<local_api::LocalApi>() {
                // Agents' calls in flight end before the engine stops.
                tauri::async_runtime::block_on(api.shutdown());
            }
            tauri::async_runtime::block_on(async move {
                if tokio::time::timeout(SHUTDOWN_TIMEOUT, engine.shutdown())
                    .await
                    .is_err()
                {
                    log::warn!("the voice engine did not stop in time");
                }
            });
        }
    });
}

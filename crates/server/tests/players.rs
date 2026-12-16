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

//! The stage's players follow the host's playbacks (docs/stage.md, change
//! 31): playing from the real start to the real end, never reset by a step
//! shown again, one playback per press, the other player idle exactly when
//! its playback is cut.

use cs_server::reference::PlayEnd;
use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName, Node};
use cs_server::workflows::fake::FakeHost;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

fn step() -> Node {
    Node::trusted("root", "stack")
        .child(
            Node::trusted("a", "player")
                .prop("clip", "reference")
                .prop("durationSecs", 6.0)
                .prop("state", "idle"),
        )
        .child(
            Node::trusted("b", "player")
                .prop("clip", "reference-original")
                .prop("durationSecs", 4.0)
                .prop("state", "idle"),
        )
}

fn env() -> (Arc<Stage>, Arc<FakeHost>) {
    let stage = Stage::new("fr");
    let host = Arc::new(FakeHost::default());
    // Long clips: they end when the test says so.
    *host.play_secs.lock().unwrap() = 1000.0;
    stage.set_reference_host(host.clone());
    stage.show_host(step(), Some("t".into()));
    (stage, host)
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(60)).await;
}

fn press(stage: &Arc<Stage>, id: &str, what: &str) {
    stage.on_client(ClientMsg::Event {
        rev: stage.rev(),
        id: id.into(),
        name: EventName::Play,
        value: Some(json!(what)),
    });
}

fn state(stage: &Stage, id: &str) -> Value {
    stage.scene().unwrap().find(id).unwrap().props["state"].clone()
}

fn plays(host: &FakeHost) -> usize {
    host.calls()
        .iter()
        .filter(|c| c.starts_with("play "))
        .count()
}

#[tokio::test]
async fn a_player_plays_until_its_playback_ends_and_not_before() {
    let (stage, host) = env();
    press(&stage, "a", "start");
    settle().await;
    assert_eq!(state(&stage, "a"), "playing");
    let a = stage.scene().unwrap().find("a").unwrap().clone();
    assert_eq!(
        a.props["durationSecs"],
        json!(1000.0),
        "the playback's own length"
    );
    assert!(a.props.contains_key("elapsed"));
    // Time passes: nothing but the end makes it idle.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(state(&stage, "a"), "playing");
    host.end_playback(PlayEnd::Finished);
    settle().await;
    assert_eq!(state(&stage, "a"), "idle");
}

#[tokio::test]
async fn a_step_shown_again_keeps_its_player_playing() {
    let (stage, host) = env();
    press(&stage, "a", "start");
    settle().await;
    tokio::time::sleep(Duration::from_millis(120)).await;
    // The workflow re-renders its step (an answer, a spoken "écoute"),
    // every player drawn idle.
    stage.show_host(step(), Some("t".into()));
    assert_eq!(state(&stage, "a"), "playing");
    let elapsed = stage.scene().unwrap().find("a").unwrap().props["elapsed"]
        .as_f64()
        .unwrap();
    assert!(elapsed >= 0.1, "anchored on the host's start: {elapsed}");
    assert_eq!(state(&stage, "b"), "idle");
    // A new scene with the same player, too.
    stage.end_workflow(true);
    stage.show_host(step(), Some("other".into()));
    assert_eq!(state(&stage, "a"), "playing");
    host.end_playback(PlayEnd::Finished);
    settle().await;
    assert_eq!(state(&stage, "a"), "idle");
}

#[tokio::test]
async fn starting_b_cuts_a_and_a_goes_idle_then() {
    let (stage, host) = env();
    press(&stage, "a", "start");
    settle().await;
    press(&stage, "b", "start");
    settle().await;
    assert_eq!(state(&stage, "a"), "idle");
    assert_eq!(state(&stage, "b"), "playing");
    assert_eq!(plays(&host), 2);
    // A stop ends B: idle on its end.
    press(&stage, "b", "stop");
    settle().await;
    assert_eq!(state(&stage, "b"), "idle");
    assert!(host.playing_id().is_none());
}

#[tokio::test]
async fn a_double_press_is_one_playback() {
    let (stage, host) = env();
    press(&stage, "a", "start");
    press(&stage, "a", "start");
    settle().await;
    press(&stage, "a", "start");
    settle().await;
    assert_eq!(plays(&host), 1, "{:?}", host.calls());
    assert_eq!(state(&stage, "a"), "playing");
    // A stop for a player that is not the one playing stops nothing.
    press(&stage, "b", "stop");
    settle().await;
    assert_eq!(state(&stage, "a"), "playing");
    assert!(!host.calls().iter().any(|c| c == "stop_playing"));
}

#[tokio::test]
async fn the_spoken_listen_and_a_press_share_the_player() {
    let (stage, host) = env();
    stage.play_player("b").await.unwrap();
    assert_eq!(state(&stage, "b"), "playing");
    press(&stage, "b", "start");
    settle().await;
    assert_eq!(plays(&host), 1);
    host.end_playback(PlayEnd::Cut);
    settle().await;
    assert_eq!(state(&stage, "b"), "idle");
    assert!(stage.play_player("nope").await.is_err());
}

fn elapsed(stage: &Stage, id: &str) -> f64 {
    stage.scene().unwrap().find(id).unwrap().props["elapsed"]
        .as_f64()
        .unwrap_or(0.0)
}

/// Pause keeps the place (the bar frozen, the state `paused`), resume goes
/// on from there, stop resets; starting another player while one is paused
/// stops it (one clip at a time), it does not stay paused.
#[tokio::test]
async fn a_player_pauses_resumes_and_stops() {
    let (stage, host) = env();
    press(&stage, "a", "start");
    settle().await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    press(&stage, "a", "pause");
    settle().await;
    assert_eq!(state(&stage, "a"), "paused");
    assert!(host.is_paused());
    let at = elapsed(&stage, "a");
    assert!(at >= 0.15, "{at}");
    // Paused: time passes, the place does not move, a re-shown step keeps it.
    tokio::time::sleep(Duration::from_millis(250)).await;
    stage.show_host(step(), Some("t".into()));
    assert_eq!(state(&stage, "a"), "paused");
    assert!((elapsed(&stage, "a") - at).abs() < 0.02);
    assert_eq!(stage.current_player(), Some(("a".into(), true)));
    // A press on Play of the paused player resumes it (no new playback).
    press(&stage, "a", "start");
    settle().await;
    assert_eq!(state(&stage, "a"), "playing");
    assert_eq!(plays(&host), 1, "{:?}", host.calls());
    assert!(!host.is_paused());
    let resumed = elapsed(&stage, "a");
    assert!(resumed >= at && resumed < at + 0.2, "{resumed} after {at}");
    // Pause then resume by its own value.
    press(&stage, "a", "pause");
    settle().await;
    press(&stage, "a", "resume");
    settle().await;
    assert_eq!(state(&stage, "a"), "playing");
    // Stop: back to the start.
    press(&stage, "a", "stop");
    settle().await;
    assert_eq!(state(&stage, "a"), "idle");
    assert_eq!(stage.player_end("a"), Some(PlayEnd::Stopped));
    // Paused, then another player: the first is stopped, idle.
    press(&stage, "a", "start");
    settle().await;
    press(&stage, "a", "pause");
    settle().await;
    press(&stage, "b", "start");
    settle().await;
    assert_eq!(state(&stage, "a"), "idle");
    assert_eq!(state(&stage, "b"), "playing");
    assert!(!host.is_paused());
    // A pause for a player that is not the one playing pauses nothing.
    press(&stage, "a", "pause");
    settle().await;
    assert_eq!(state(&stage, "b"), "playing");
}

/// A paused clip ends as late as it paused (the fake host counts only the
/// time it sounds, as cs-audio does).
#[tokio::test]
async fn a_paused_clip_ends_after_the_rest_of_it() {
    let (stage, host) = env();
    *host.play_secs.lock().unwrap() = 0.4;
    press(&stage, "a", "start");
    settle().await;
    press(&stage, "a", "pause");
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(state(&stage, "a"), "paused", "not over while paused");
    press(&stage, "a", "resume");
    settle().await;
    assert_eq!(state(&stage, "a"), "playing");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(state(&stage, "a"), "idle");
    assert_eq!(stage.player_end("a"), Some(PlayEnd::Finished));
}

fn seek(stage: &Arc<Stage>, id: &str, secs: Value) {
    stage.on_client(ClientMsg::Event {
        rev: stage.rev(),
        id: id.into(),
        name: EventName::Seek,
        value: Some(secs),
    });
}

fn seeks(host: &FakeHost) -> Vec<String> {
    host.calls()
        .into_iter()
        .filter(|c| c.starts_with("seek "))
        .collect()
}

/// A seek moves the playback in progress (playing: it goes on from there;
/// paused: it stays paused there), and the player's `elapsed` is the new
/// place, the host's clock re-anchored (docs/stage.md, change 46).
#[tokio::test]
async fn a_seek_moves_the_player_and_its_elapsed() {
    let (stage, host) = env();
    press(&stage, "a", "start");
    settle().await;
    seek(&stage, "a", json!(400.0));
    settle().await;
    assert_eq!(seeks(&host), ["seek 400"]);
    assert_eq!(state(&stage, "a"), "playing");
    let at = elapsed(&stage, "a");
    assert!((400.0..400.2).contains(&at), "{at}");
    // Re-shown: the place is the new one.
    tokio::time::sleep(Duration::from_millis(150)).await;
    stage.show_host(step(), Some("t".into()));
    let at = elapsed(&stage, "a");
    assert!((400.1..400.4).contains(&at), "{at}");
    // Paused, then moved back: still paused, frozen there.
    press(&stage, "a", "pause");
    settle().await;
    seek(&stage, "a", json!(12.5));
    settle().await;
    assert_eq!(state(&stage, "a"), "paused");
    assert!(host.is_paused());
    assert!((elapsed(&stage, "a") - 12.5).abs() < 0.01);
    tokio::time::sleep(Duration::from_millis(150)).await;
    stage.show_host(step(), Some("t".into()));
    assert!(
        (elapsed(&stage, "a") - 12.5).abs() < 0.01,
        "frozen while paused"
    );
    // Clamped to the playback's length.
    seek(&stage, "a", json!(5000.0));
    settle().await;
    assert_eq!(seeks(&host).last().unwrap(), "seek 1000");
    assert_eq!(plays(&host), 1, "a seek never starts another playback");
}

/// A seek on an idle player starts it from there (the clip its Play plays,
/// one playback); out-of-range values, other kinds of node, nodes that are
/// gone and other events' shapes are refused before the host hears them.
#[tokio::test]
async fn a_seek_on_an_idle_player_starts_it_there_and_bad_seeks_are_refused() {
    let (stage, host) = env();
    seek(&stage, "b", json!(2.5));
    settle().await;
    assert!(
        host.calls()
            .iter()
            .any(|c| c == "play ReferenceOriginal at 2.5"),
        "{:?}",
        host.calls()
    );
    assert_eq!(state(&stage, "b"), "playing");
    assert!((elapsed(&stage, "b") - 2.5).abs() < 0.01);
    // A player's own length bounds an idle start.
    host.end_playback(PlayEnd::Stopped);
    settle().await;
    seek(&stage, "a", json!(99.0));
    settle().await;
    assert!(host.calls().iter().any(|c| c == "play Reference at 6"));
    let before = host.calls().len();
    for bad in [
        json!(-1.0),
        json!("12"),
        json!(null),
        json!(1e9),
        json!({"secs": 1}),
    ] {
        seek(&stage, "a", bad);
    }
    // Not a player, not in the scene.
    stage.show_host(
        Node::trusted("root", "stack")
            .child(Node::trusted("t", "text").prop("text", "x"))
            .child(
                Node::trusted("a", "player")
                    .prop("clip", "reference")
                    .prop("durationSecs", 6.0),
            ),
        Some("t".into()),
    );
    seek(&stage, "t", json!(1.0));
    seek(&stage, "zz", json!(1.0));
    // An older scene's event.
    stage.on_client(ClientMsg::Event {
        rev: 0,
        id: "a".into(),
        name: EventName::Seek,
        value: Some(json!(1.0)),
    });
    settle().await;
    assert_eq!(host.calls().len(), before, "{:?}", &host.calls()[before..]);
}

/// A seek changes when a clip ends: what is left from the new place.
#[tokio::test]
async fn a_clip_moved_near_its_end_ends_soon_after() {
    let (stage, host) = env();
    *host.play_secs.lock().unwrap() = 30.0;
    press(&stage, "a", "start");
    settle().await;
    seek(&stage, "a", json!(29.8));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(state(&stage, "a"), "idle");
    assert_eq!(stage.player_end("a"), Some(PlayEnd::Finished));
}

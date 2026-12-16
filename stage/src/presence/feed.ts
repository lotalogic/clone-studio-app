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

/**
 * The sound the stage's presence follows: `audio` messages (microphone or
 * the assistant's speech, ~30 frames a second) sampled once per animation
 * frame. The app's `PresenceAudio` plays whole speech tracks against a
 * clock; here frames arrive live, so the newest frame is the truth and a
 * short smoothing bridges 30 to 60 fps.
 */
import type {PresenceAudioSource} from './engine/engine';
import type {AudioSample, PresenceMode} from './engine/simulate';
import {VOICE_SYNTH, synthFrame} from './spectrumSynth';
import {BANDS, decodeBands, levelTo01, levelToDb} from '../bands';
import type {AudioMsg} from '../protocol';

const FEED = {
  /** No frame for this long: that source is silent. */
  staleMs: 250,
  attack: 0.03,
  release: 0.16,
};

interface SourceState {
  bands: Float32Array;
  level: number;
  /** performance.now() of the last frame. */
  at: number;
  seen: boolean;
}

const newSource = (): SourceState => ({bands: new Float32Array(BANDS), level: 0, at: -1e9, seen: false});

export type AudioListener = (m: AudioMsg) => void;

export class StageAudio implements PresenceAudioSource {
  private mic = newSource();
  private speech = newSource();
  private smoothed = new Float32Array(BANDS);
  private target = new Float32Array(BANDS);
  private lvl = 0;
  private sample: AudioSample = {bands: this.smoothed, level: 0, mouth: 0, live: false};
  private listeners = new Set<AudioListener>();
  /** The presence says `speaking` but no speech frame comes (demo, older host): a made-up voice. */
  synthWhenSilent = true;

  onAudio(m: AudioMsg) {
    const bytes = decodeBands(m.bands);
    if (!bytes) return;
    const s = m.source === 'mic' ? this.mic : this.speech;
    for (let i = 0; i < BANDS; i++) s.bands[i] = bytes[i] / 255;
    s.level = levelTo01(m.level);
    s.at = performance.now();
    s.seen = true;
    for (const l of this.listeners) l(m);
  }

  /** Raw frames, for the recorder's meter and the `custom` frames. */
  listen(l: AudioListener): () => void {
    this.listeners.add(l);
    return () => this.listeners.delete(l);
  }

  /** The latest level of a source, 0..1, or 0 when stale. */
  levelOf(source: 'mic' | 'speech', now = performance.now()) {
    const s = source === 'mic' ? this.mic : this.speech;
    return now - s.at < FEED.staleMs ? s.level : 0;
  }

  speakingAt(now: number) {
    return now - this.speech.at < FEED.staleMs && this.speech.level > 0.02;
  }

  micLiveAt(now: number, minDb = -Infinity) {
    return now - this.mic.at < FEED.staleMs && levelToDb(this.mic.level * 255) >= minDb;
  }

  sampleAt(now: number, t: number, dt: number, mode: PresenceMode): AudioSample {
    const target = this.target;
    target.fill(0);
    let env = 0;
    let live = false;
    const src = mode === 'listening' ? this.mic : mode === 'speaking' ? this.speech : null;
    if (src && now - src.at < FEED.staleMs) {
      target.set(src.bands);
      env = src.level;
      live = true;
    } else if (mode === 'speaking' && this.synthWhenSilent && !this.speech.seen) {
      const e = synthFrame(t, target, VOICE_SYNTH);
      env = Math.min(1, e * 0.9);
      live = true;
    }
    const ka = 1 - Math.exp(-dt / FEED.attack);
    const kr = 1 - Math.exp(-dt / FEED.release);
    for (let i = 0; i < BANDS; i++) {
      const d = target[i] - this.smoothed[i];
      this.smoothed[i] += d * (d > 0 ? ka : kr);
    }
    this.lvl += (env - this.lvl) * (env > this.lvl ? ka : kr);
    this.sample.level = this.lvl;
    this.sample.mouth = this.lvl;
    this.sample.live = live;
    return this.sample;
  }
}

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

import type {
  AudioFileInfo,
  CleaningRecord,
  LanguageId,
  ReferenceSource,
  ReferenceVersion,
} from '../../lib/api';

/**
 * Reading the suggested script, speaking freely, a moment of a YouTube
 * video, or a range of one of the user's files (neither needs the
 * microphone; both are transcribed like free speech), or a ready-made
 * synthetic voice (no take at all: `GalleryStep`).
 */
export type Mode = 'script' | 'free' | 'video' | 'file' | 'designed';

/** Modes whose take is usually someone else's voice, from a recording. */
export const isImport = (mode: Mode) => mode === 'video' || mode === 'file';

/** The reference take kept by the backend, as the flow knows it. */
export interface Take {
  /** Seconds kept, after trimming. */
  duration: number;
  /** Seconds of silence the backend removed at the start and the end. */
  trimmed: number;
  /**
   * Seconds of speech dropped after the kept part: a voice is cloned from at
   * most 10 s. 0 when nothing was cut.
   */
  cut: number;
  /** Hit the 30 s cap (recording only). */
  capped: boolean;
  quiet: boolean;
  clipped: boolean;
  /** What the take was recorded for: changing either makes it unusable. */
  language: LanguageId;
  mode: Mode;
  /**
   * Video and file modes: the video or file and range it was cut from, as
   * the backend returned it; the voice keeps it.
   */
  source: ReferenceSource | null;
  /** How it was cleaned (`cleanReference`); null when it was not. */
  cleaning: CleaningRecord | null;
  /** The version in the reference slot, once cleaned; null otherwise. */
  version: ReferenceVersion | null;
  /** True when measured background noise (`note_quality`) warrants proposing cleaning. */
  noisy?: boolean;
  /** Estimated speech-to-noise ratio (dB) when measured. */
  snrDb?: number | null;
}

export interface VideoRange {
  start: number;
  end: number;
}

/**
 * The video mode's link and selection. It lives in the flow so that going
 * back to choose another moment, or to another step, keeps them.
 */
export interface VideoDraft {
  /** What is in the link field, as typed. */
  input: string;
  /** The item the range belongs to (`MediaLink.key`); null before a valid link. */
  videoId: string | null;
  range: VideoRange;
}

/**
 * The file mode's file and selection, kept in the flow like the video
 * draft. `path` is set as soon as a file is picked; `info` once read.
 */
export interface FileDraft {
  path: string | null;
  info: AudioFileInfo | null;
  range: VideoRange;
  /**
   * Editing a voice whose file changed since it was cloned: say so above
   * the selection. null otherwise.
   */
  changedSince: boolean;
  /**
   * The range came from a saved voice: keep it when its file is read or
   * picked again, rather than proposing the first 10 s.
   */
  keepRange: boolean;
}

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

import {useCallback, useEffect, useRef, useState} from 'react';
import {
  getHandsFree,
  onHandsFree,
  onHandsFreeNote,
  pauseAssistant,
  setHandsFree,
  type HandsFreeNote,
  type HandsFreeStatus,
} from '../../lib/api';
import {errorMessage} from '../../lib/format';
import {useBackendEvent} from '../../lib/hooks';

/** A note stays this long, then goes: notes are not part of the conversation. */
const NOTE_MS = 6000;

const OFF: HandsFreeStatus = {
  state: 'off',
  micOpen: false,
  asleep: false,
  interruption: 'speakers',
  userPaused: false,
  error: null,
  download: null,
};

/**
 * Hands-free conversation, app-wide: the rail shows when it holds the
 * microphone from any destination, and the conversation tab drives it.
 */
export function useHandsFree() {
  const [status, setStatus] = useState<HandsFreeStatus>(OFF);
  const revision = useRef(0);
  const [pending, setPending] = useState(false);
  const [changingPause, setChangingPause] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<HandsFreeNote | null>(null);
  /** The status error the user closed (it stays in the status until a start). */
  const [dismissed, setDismissed] = useState<string | null>(null);
  const noteTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    const version = revision.current;
    getHandsFree()
      .then(s => { if (revision.current === version) setStatus(s); })
      .catch((e) => console.error('getHandsFree failed', e));
  }, []);
  useEffect(
    () => () => {
      if (noteTimer.current) clearTimeout(noteTimer.current);
    },
    [],
  );

  useBackendEvent(onHandsFree, s => {
    revision.current++;
    setStatus(s);
  });
  useBackendEvent(onHandsFreeNote, (n) => {
    setNote(n);
    if (noteTimer.current) clearTimeout(noteTimer.current);
    noteTimer.current = setTimeout(() => setNote(null), NOTE_MS);
  });

  const setOn = useCallback((on: boolean, automatic = false) => {
    setPending(true);
    setError(null);
    const version = revision.current;
    setHandsFree(on, automatic)
      .then(s => { if (revision.current === version) setStatus(s); })
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setPending(false));
  }, []);

  const setPaused = async (paused: boolean) => {
    setChangingPause(true);
    setError(null);
    try {
      const version = revision.current;
      const s = await (paused ? pauseAssistant() : setHandsFree(true));
      if (revision.current === version) setStatus(s);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setChangingPause(false);
    }
  };

  return {
    changingPause, setPaused,
    status,
    /** Anything but off: the switch shows on. */
    on: status.state !== 'off',
    pending,
    /** Why the last start failed, or why it turned itself off. */
    error: error ?? (status.error !== dismissed ? status.error : null),
    dismissError: () => {
      setError(null);
      setDismissed(status.error);
    },
    note,
    setOn,
  };
}

export type HandsFree = ReturnType<typeof useHandsFree>;

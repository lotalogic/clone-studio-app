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

import {useCallback, useEffect, useLayoutEffect, useRef, useState} from 'react';
import {
  approveCloneRequest,
  listCloneRequests,
  onCloneRequestAdded,
  onCloneRequestResolved,
  onVoiceProgress,
  rejectCloneRequest,
  type CloneRequest,
  type VoiceStage,
} from '../../lib/api';
import {errorMessage} from '../../lib/format';
import {useBackendEvent} from '../../lib/hooks';

/** The approval in progress or just ended, until the user has seen it. */
export type Approval =
  | {id: string; phase: 'cloning'; stage: VoiceStage | null; message: string | null}
  | {id: string; phase: 'done'; voiceId: string | null}
  | {id: string; phase: 'failed'; error: string};

const FINAL: ReadonlySet<CloneRequest['state']> = new Set([
  'approved',
  'rejected',
  'failed',
  'expired',
]);

/**
 * Of two copies of a request, the more advanced one: a listing and the events
 * can arrive in any order, and a request only ever moves forward.
 */
const later = (a: CloneRequest, b: CloneRequest) => {
  if (FINAL.has(a.state)) return a;
  if (FINAL.has(b.state)) return b;
  return b.state === 'cloning' ? b : a;
};

/**
 * Agents' clone requests for the whole app: the list, which one the approval
 * dialog shows, and the approval itself. Held by App so the dialog and the
 * banner work over every screen, and so an approval survives the dialog
 * being closed while the voice is cloned.
 */
export function useCloneRequests() {
  /** Newest first, as `listCloneRequests` gives them. */
  const [requests, setRequests] = useState<CloneRequest[]>([]);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  /** The request the user chose to review; else the oldest pending one. */
  const [chosenId, setChosenId] = useState<string | null>(null);
  const [approval, setApproval] = useState<Approval | null>(null);
  /** A request the user was looking at expired: the name, for a notice. */
  const [expired, setExpired] = useState<string | null>(null);
  const [rejecting, setRejecting] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);

  const upsert = useCallback((r: CloneRequest) => {
    setRequests((prev) => {
      const old = prev.find((p) => p.id === r.id);
      if (!old) return [r, ...prev];
      return prev.map((p) => (p.id === r.id ? later(p, r) : p));
    });
  }, []);

  const reload = useCallback(() => {
    listCloneRequests()
      .then((list) => {
        setLoadError(null);
        setRequests((prev) => {
          // Keep what events added meanwhile, in its most advanced state.
          const merged = list.map((r) => {
            const known = prev.find((p) => p.id === r.id);
            return known ? later(known, r) : r;
          });
          const extra = prev.filter((p) => !list.some((r) => r.id === p.id));
          return [...extra, ...merged];
        });
      })
      .catch((e) => setLoadError(errorMessage(e)));
  }, []);

  // Pending requests made before the window opened are shown at once too.
  useEffect(reload, [reload]);

  // Oldest first: requests are answered in the order they came.
  const pending = requests
    .filter((r) => r.state === 'pending')
    .sort((a, b) => a.createdAt - b.createdAt);

  const chosen = pending.find((r) => r.id === chosenId) ?? null;
  /** The request the dialog shows. */
  const current: CloneRequest | null = approval
    ? (requests.find((r) => r.id === approval.id) ?? null)
    : (chosen ?? pending[0] ?? null);

  const shownRef = useRef<{approving: string | null}>({approving: null});
  useLayoutEffect(() => {
    shownRef.current = {approving: approval?.phase === 'cloning' ? approval.id : null};
  });

  useBackendEvent(onCloneRequestAdded, (r) => {
    upsert(r);
  });

  useBackendEvent(onCloneRequestResolved, (r) => {
    upsert(r);
    // Approvals and rejections come from the user; only expiry ends a
    // request behind their back, so it is the one to say.
    if (r.state === 'expired' && shownRef.current.approving !== r.id) {
      setExpired(r.name);
      setActionError(null);
    }
  });

  useBackendEvent(onVoiceProgress, (p) => {
    // Other work (a generation, a clone in Voices) reports here too; the
    // engine runs one at a time, so while an approval clones it is ours.
    setApproval((a) =>
      a?.phase === 'cloning' ? {...a, stage: p.stage, message: p.message} : a,
    );
  });

  // Nothing left to show: the dialog closes itself (an expiry notice stays
  // in the banner).
  useEffect(() => {
    if (open && current === null) setOpen(false);
  }, [open, current]);

  const review = useCallback((id: string | null) => {
    // Another request chosen: an ended approval's result gives way to it.
    if (id !== null) setApproval((a) => (a?.phase === 'cloning' || a?.id === id ? a : null));
    setChosenId(id);
    setExpired(null);
    setActionError(null);
    setOpen(true);
  }, []);

  const close = useCallback(() => {
    setOpen(false);
    setChosenId(null);
    setActionError(null);
    // A result the user has seen is done with; a clone in progress goes on.
    setApproval((a) => (a?.phase === 'cloning' ? a : null));
  }, []);

  /** After a result: on to the next pending request, if any. */
  const next = useCallback(() => {
    setApproval((a) => (a?.phase === 'cloning' ? a : null));
    setChosenId(null);
    setExpired(null);
    setActionError(null);
  }, []);

  const approve = useCallback(
    (r: CloneRequest, opts: {name: string | null; replace: string | null} = {name: null, replace: null}) => {
      if (approval?.phase === 'cloning') return;
      setActionError(null);
      setExpired(null);
      setApproval({id: r.id, phase: 'cloning', stage: null, message: null});
      upsert({...r, state: 'cloning'});
      // The consent flag is the checkbox the dialog requires before calling.
      approveCloneRequest(r.id, true, opts.name, opts.replace)
        .then((done) => {
          upsert(done);
          setApproval({id: r.id, phase: 'done', voiceId: done.voiceId});
        })
        .catch((e) => {
          setApproval({id: r.id, phase: 'failed', error: errorMessage(e)});
          // The request ended failed, or was not pending any more.
          reload();
        });
    },
    [approval, upsert, reload],
  );

  const reject = useCallback(
    (r: CloneRequest) => {
      setRejecting(true);
      setActionError(null);
      rejectCloneRequest(r.id)
        .then((done) => {
          upsert(done);
          setChosenId(null);
        })
        .catch((e) => {
          setActionError(errorMessage(e));
          reload();
        })
        .finally(() => setRejecting(false));
    },
    [upsert, reload],
  );

  const position = current ? pending.findIndex((r) => r.id === current.id) : -1;

  return {
    requests,
    pending,
    loadError,
    reload,
    open,
    current,
    /** 1-based place of `current` among the pending ones; 0 if not pending. */
    position: position + 1,
    approval,
    expired,
    dismissExpired: useCallback(() => setExpired(null), []),
    rejecting,
    actionError,
    review,
    close,
    next,
    approve,
    reject,
  };
}

export type CloneRequests = ReturnType<typeof useCloneRequests>;

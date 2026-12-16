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

import {useEffect, useState} from 'react';
import {
  answerModelInstallRequest,
  installCloningToo,
  cancelModelInstall,
  getModelInstallRequest,
  onModelInstallRequest,
  type ModelInstallOutcome,
  type ModelInstallRequest,
} from '../../lib/api';
import {errorMessage, formatBytes} from '../../lib/format';
import {useBackendEvent} from '../../lib/hooks';
import {Icon, Spinner} from '../../components/Icon';
import {InstallationBanner, InstallationProgress, isInstalling, useInstallationStatus} from '../../components/InstallationProgress';
import {stageShowsInstall} from '../../lib/installation';
import {openInBrowser} from '../../lib/opener';
import {Modal} from '../../components/Modal';
import {Notice} from '../../components/Notice';
import {languageName, strings} from '../../i18n';

const t = strings.assistant;

/**
 * The assistant's request to install a model, answered from any screen.
 * `onDone` reloads the model lists once it is installed (and used).
 */
export function useModelInstallRequest(onDone: () => void) {
  const [request, setRequest] = useState<ModelInstallRequest | null>(null);
  /** The request being installed, once confirmed. */
  const [running, setRunning] = useState<ModelInstallRequest | null>(null);
  const [open, setOpen] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const activity = useInstallationStatus();
  const [outcome, setOutcome] = useState<{name: string; o: ModelInstallOutcome} | null>(null);
  const [failure, setFailure] = useState<{name: string; error: string} | null>(null);

  useEffect(() => {
    let live = true;
    getModelInstallRequest()
      .then((r) => live && setRequest(r))
      .catch((e) => console.error('getModelInstallRequest failed', e));
    return () => {
      live = false;
    };
  }, []);

  useBackendEvent(onModelInstallRequest, (r) => {
    setRequest(r);
    if (r) setOutcome(null);
  });
  const phase = activity.status?.phase;
  useEffect(() => {
    if (phase === 'preparing') {
      setOutcome(null);
      setFailure(null);
    }
  }, [phase]);

  const answer = (confirm: boolean) => {
    const r = request;
    if (!r) return;
    setError(null);
    setFailure(null);
    if (confirm) {
      setRunning(r);
    }
    answerModelInstallRequest(r.id, confirm)
      .then((o) => {
        setRequest((prev) => prev?.id === r.id ? null : prev);
        setOpen(false);
        if (confirm) {
          setOutcome({name: r.name, o});
          onDone();
        }
      })
      .catch((e) => {
        // The request is consumed either way: a cancelled or failed download
        // resumes from the Models screen.
        setRequest((prev) => prev?.id === r.id ? null : prev);
        setOpen(false);
        if (e !== 'cancelled') setFailure({name: r.name, error: errorMessage(e)});
      })
      .finally(() => setRunning(null));
  };

  return {
    request,
    running,
    open,
    error,
    activity,
    outcome,
    failure,
    review: () => {
      setError(null);
      setOpen(true);
    },
    close: () => {
      setOpen(false);
      setError(null);
    },
    answer,
    cancel: () => {
      cancelModelInstall().catch((e) => console.error('cancelModelInstall failed', e));
    },
    dismissOutcome: () => {
      activity.dismiss();
      setOutcome(null);
      setFailure(null);
    },
  };
}

export type ModelInstallRequests = ReturnType<typeof useModelInstallRequest>;

const kindLabel = (r: ModelInstallRequest) =>
  r.kind === 'voice' ? t.installKindVoice : t.installKindStt;

/** A strip above every screen while the request waits, runs, or has a result. */
export function ModelInstallBanner({
  installs,
  recording,
  stageShowsRequests = false,
  stageInstall = null,
}: {
  installs: ModelInstallRequests;
  recording: boolean;
  /**
   * The stage is on screen with its own trusted card for the same request:
   * the pending strip steps aside (one place to answer); progress and
   * outcomes still show here.
   */
  stageShowsRequests?: boolean;
  /**
   * The model whose install the stage shows now, when the stage is on
   * screen (else null): its progress is not repeated here.
   */
  stageInstall?: string | null;
}) {
  const {request, running, outcome, failure, open} = installs;
  const activity = installs.activity.status;
  if (open && (running || request)) return null;
  if (stageShowsInstall(activity, stageInstall ?? null)) return null;
  if (activity && isInstalling(activity)) {
    return <InstallationBanner status={activity} dismiss={installs.activity.dismiss}
      review={running?.modelId === activity.model ? installs.review : undefined} />;
  }
  if (running) {
    return (
      <div className="request-banners">
        <div className="request-banner" role="status">
          <Spinner size={16} />
          <span className="request-banner-text">{t.installRunning(running.name)}</span>
          <button type="button" className="button button-small" onClick={installs.review}>
            {t.show}
          </button>
        </div>
      </div>
    );
  }
  if (request && !stageShowsRequests) {
    return (
      <div className="request-banners">
        <div className="request-banner is-attention" role="status">
          <Icon name="download" size={18} />
          <span className="request-banner-text">
            <strong className="request-banner-name">
              {request.downloadBytes > 0
                ? t.installBanner(request.name, formatBytes(request.downloadBytes, 1))
                : t.useBanner(request.name)}
            </strong>
            {recording && <span className="muted small"> {t.bannerRecording}</span>}
          </span>
          <button
            type="button"
            className="button button-primary button-small"
            onClick={installs.review}
            disabled={recording}>
            {t.review}
          </button>
        </div>
      </div>
    );
  }
  // The install slot's failure carries the reason in the user's language;
  // the rejected command's own text is the fallback (a failure before the
  // install started).
  if (failure && activity?.phase !== 'failed') {
    return (
      <div className="request-banners">
        <div className="request-banner is-error" role="alert">
          <Icon name="alert" size={16} />
          <span className="request-banner-text">{t.installFailed(failure.name, failure.error)}</span>
          <button
            type="button"
            className="button button-ghost button-icon"
            onClick={installs.dismissOutcome}
            aria-label={t.dismiss}
            title={t.dismiss}>
            <Icon name="close" />
          </button>
        </div>
      </div>
    );
  }
  if (outcome) {
    return (
      <div className="request-banners">
        <div className="request-banner is-quiet" role="status">
          <Icon name="check" size={16} />
          <span className="request-banner-text">
            {outcome.o.used ? t.installDoneUsed(outcome.name) : t.installDone(outcome.name)}
          </span>
          <button
            type="button"
            className="button button-ghost button-icon"
            onClick={installs.dismissOutcome}
            aria-label={t.dismiss}
            title={t.dismiss}>
            <Icon name="close" />
          </button>
        </div>
      </div>
    );
  }
  return activity ? <InstallationBanner status={activity} dismiss={installs.activity.dismiss} /> : null;
}

/**
 * The confirmation, opened from the banner: what the model is, its size and
 * licence, and what using it changes; then the download's progress.
 */
export function ModelInstallDialog({installs}: {installs: ModelInstallRequests}) {
  const {request, running, open, activity, error} = installs;
  const r = running ?? request;
  if (!open || !r) return null;
  const busy = running !== null;

  return (
    <Modal
      title={r.downloadBytes > 0 ? t.installTitle(r.name) : t.useTitle(r.name)}
      onClose={() => (busy ? installs.close() : installs.answer(false))}
      actions={
        busy ? (
          <>
            <button type="button" className="button" onClick={installs.close}>
              {t.installHide}
            </button>
            <button type="button" className="button" onClick={installs.cancel}>
              {strings.common.cancel}
            </button>
          </>
        ) : (
          <>
            <button type="button" className="button" onClick={() => installs.answer(false)} autoFocus>
              {t.installRefuse}
            </button>
            {/* Without a token: cloning too needs it first (the settings open). */}
            {r.cloning === false && r.gateUrl && r.downloadBytes > 0 && (
              <button
                type="button"
                className="button"
                onClick={() => void installCloningToo(r.id).catch(console.error)}>
                {t.installCloningToo}
              </button>
            )}
            <button
              type="button"
              className="button button-primary"
              onClick={() => installs.answer(true)}>
              {r.downloadBytes === 0
                ? t.useConfirm
                : r.cloning === false && r.gateUrl
                  ? t.installPresetsOnlyConfirm(formatBytes(r.downloadBytes, 1))
                  : t.acceptDownload(r.licence, formatBytes(r.downloadBytes, 1))}
            </button>
          </>
        )
      }>
      <p>
        {t.installBody(kindLabel(r), r.licence)}{' '}
        {r.useIt && r.downloadBytes > 0 && t.offerAfterInstall}
      </p>
      {r.languages && r.languages.length > 0 && (
        <p>{t.installLanguages(r.languages.map((l) => languageName(l) ?? l).join(', '))}</p>
      )}
      {r.cloning === false && <p>{t.installPresetsOnly}</p>}
      {r.cloning === true && <p>{t.installWithCloning}</p>}
      {r.runtime && r.downloadBytes > 0 && <p>{t.installRuntime(r.runtime[0], formatBytes(r.runtime[1], 1))}</p>}
      {r.gateTerms && (
        <>
          <p className="small">{t.installGatePage}</p>
          <p className="small muted">{t.installGateTerms}</p>
          <blockquote className="small" lang="en" dir="ltr">{r.gateTerms}</blockquote>
        </>
      )}
      {r.sourceUrl && <p><a href={r.sourceUrl} onClick={(e) => {
        e.preventDefault(); void openInBrowser(r.sourceUrl!).catch(console.error);
      }}>{r.sourceUrl}</a></p>}
      {busy && activity.status?.model === r.modelId && <InstallationProgress status={activity.status} />}
      {error && (
        <Notice tone="error" title={strings.common.errorTitle}>
          {error}
        </Notice>
      )}
    </Modal>
  );
}

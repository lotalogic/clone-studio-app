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

import {useEffect, useRef, useState, type ReactNode} from 'react';
import {
  cancelSetup,
  getLaunchMode,
  getModelDetails,
  listModels,
  onSetupProgress,
  runSetup,
  type SetupModel,
  type SetupProgress,
  type SetupStatus,
  type SetupStep,
  type StepStatus,
  type RuntimeInfo,
  type SttModelInfo,
} from '../lib/api';
import {approxSize, errorMessage, formatBytes, formatPercent, formatRate} from '../lib/format';
import {supportNotes, supportTag} from '../lib/support';
import {tooLargeLine, tooLargeShort} from '../lib/tooLarge';
import {useBackendEvent} from '../lib/hooks';
import {ordered} from '../lib/current';
import {openInBrowser} from '../lib/opener';
import {Icon, Spinner, type IconName} from '../components/Icon';
import {Notice} from '../components/Notice';
import {LowSpaceNotice, useModelsLocation} from './LowSpaceNotice';
import {
  DependencyLine,
  RuntimesPanel,
  dependencyOf,
  downloadBytes,
  runtimeTag,
  useRuntimes,
} from '../components/RuntimesPanel';
import {Screen} from '../components/Screen';
import {locale, strings} from '../i18n';
import {SttChoice, useSttChoice} from './SttChoice';

const t = strings.setup;
// In the order `run_setup` installs them (cs-engine `SetupStatus::plan`):
// the voice model first, then speech-to-text, the speaker model, Sortformer.
const ALL_STEPS: SetupStep[] = ['voice-model', 'whisper-model', 'speaker-model', 'diarizer-model'];

/** Steps whose failure does not stop setup: an error and Retry on their line. */
const OPTIONAL: SetupStep[] = ['speaker-model', 'diarizer-model'];

type SectionKey = 'hearing' | 'speaking' | 'recognition' | 'tools';

// The sub-sections of the page's Audio section.
// "Audio tools" holds the optional helpers of the audio pipeline: Sortformer
// today; the reference cleaner and the voice separator stay on demand (their
// own screens), and would join this section if setup ever installed them.
const SECTIONS: {key: SectionKey; icon: IconName}[] = [
  {key: 'speaking', icon: 'mouth'},
  {key: 'hearing', icon: 'ear'},
  {key: 'recognition', icon: 'voicePrint'},
  {key: 'tools', icon: 'audioTools'},
];

/** Grouped in the UI only; a step the backend adds later shows under speech synthesis. */
const sectionOf = (step: SetupStep): SectionKey =>
  step === 'whisper-model'
    ? 'hearing'
    : step === 'speaker-model'
      ? 'recognition'
      : step === 'diarizer-model'
        ? 'tools'
        : 'speaking';

/** A licence line from the setup status's model facts. */
const licenceOf = (m: SetupModel): LicenceFacts => ({
  spdx: m.licence,
  url: m.licenceUrl,
  notes: [],
  inline: m.codeLicence ? t.codeLicence(m.codeLicence) : undefined,
});

interface StepView {
  status: StepStatus;
  downloaded: number | null;
  total: number | null;
  message: string | null;
  /** Bytes per second, smoothed. */
  rate: number | null;
  /** Installed before this screen opened. */
  preinstalled: boolean;
}

type Phase = 'idle' | 'running' | 'cancelling' | 'cancelled' | 'error' | 'done';

const initialSteps = (s: SetupStatus): Record<SetupStep, StepView> => {
  const ready: Record<SetupStep, boolean> = {
    'voice-model': s.voiceModelReady,
    'whisper-model': s.whisperModelReady,
    // A backend without the step: nothing to install.
    'speaker-model': s.speakerModelReady ?? true,
    'diarizer-model': s.diarizerModelReady ?? true,
  };
  const view = (step: SetupStep): StepView => ({
    status: ready[step] ? 'done' : 'pending',
    downloaded: null,
    total: null,
    message: null,
    rate: null,
    preinstalled: ready[step],
  });
  return {
    'voice-model': view('voice-model'),
    'whisper-model': view('whisper-model'),
    'speaker-model': view('speaker-model'),
    'diarizer-model': view('diarizer-model'),
  };
};

function StatusIcon({status}: {status: StepStatus}) {
  if (status === 'running') return <Spinner size={16} />;
  if (status === 'done') return <Icon name="check" size={16} />;
  if (status === 'error') return <Icon name="alert" size={16} />;
  return null;
}

/**
 * A model's licence as information (nothing to accept), with the page that
 * holds it. The facts come from the backend: the speech-to-text registry
 * (`SttModelInfo`) and the voice model's manifest (`getModelDetails`).
 */
interface LicenceFacts {
  spdx: string;
  url: string | null;
  /** Extra lines: a credit the licence asks for. */
  notes: string[];
  /** After the licence: the code's licence when it differs. */
  inline?: string;
}

/** The whole licence text, for the tooltip: the line shows only its id. */
const licenceTitle = (facts: LicenceFacts) => {
  // A licence whose name already says so ("NVIDIA Open Model License") is
  // shown as is, not as "License NVIDIA Open Model License".
  const label = /licen[cs]e/i.test(facts.spdx) ? facts.spdx : t.licence(facts.spdx);
  return [
    facts.inline ? `${label} · ${facts.inline}` : label,
    ...facts.notes,
    ...(facts.url ? [t.licenceTitle] : []),
  ].join('\n');
};

function LicenceTag({facts}: {facts: LicenceFacts}) {
  const title = licenceTitle(facts);
  return facts.url ? (
    <button
      type="button"
      className="link-button setup-row-licence"
      title={title}
      onClick={() =>
        openInBrowser(facts.url!).catch((e) => console.error('openInBrowser failed', e))
      }>
      {facts.spdx}
    </button>
  ) : (
    <span className="setup-row-licence" title={title}>
      {facts.spdx}
    </span>
  );
}

/** `name · licence · size`, the parts that exist, on one line. */
function RowFacts({
  name,
  what,
  licence,
  size,
}: {
  name: string;
  what?: string | null;
  licence: ReactNode;
  size: string;
}) {
  return (
    <span className="setup-row-facts">
      <span className="setup-row-name" title={what ?? undefined}>
        {name}
      </span>
      {licence && (
        <>
          <span className="setup-row-sep" aria-hidden="true">
            ·
          </span>
          {licence}
        </>
      )}
      <span className="setup-row-sep" aria-hidden="true">
        ·
      </span>
      <span className="setup-row-size">{size}</span>
    </span>
  );
}

/**
 * What a voice model can do on this computer, as tags: no cloning, the
 * graphics backend or the processor only, no runtime here, too large. Facts
 * from its catalogue entry; the choice stays open.
 */
function modelTags(c: SetupModel): {key: string; label: string; title: string}[] {
  const tags: {key: string; label: string; title: string}[] = [];
  const engine = runtimeTag(c.runtime);
  if (engine) tags.push({key: 'engine', ...engine});
  if (c.clones === false) tags.push({key: 'clone', label: t.noCloning, title: t.noCloningTitle});
  if (c.cloningNeedsToken) {
    tags.push({
      key: 'token',
      label: strings.models.needsTokenToClone,
      title: strings.models.needsTokenToClone,
    });
  }
  const support = supportTag(c.support);
  if (support) tags.push({key: 'support', ...support});
  if (c.tooLarge) {
    tags.push({key: 'large', label: tooLargeShort(), title: tooLargeLine(c.tooLarge) ?? ''});
  }
  return tags;
}

/** What the user must know about the model chosen, in full. */
function modelNotes(c: SetupModel): string[] {
  return [
    c.clones === false ? t.noCloningTitle : null,
    ...supportNotes(c.support),
    tooLargeLine(c.tooLarge),
  ].filter((x): x is string => !!x);
}

/**
 * What installing a voice model downloads: its own files, and of its
 * runtime what is not in place yet (its row, in "Common" or as the model's
 * dependency), instead of the runtime's estimate inside `bytes`.
 */
const downloadOf = (c: SetupModel, runtimes: RuntimeInfo[] | null): number =>
  downloadBytes(
    c.bytes,
    c.runtimeBytes,
    runtimes?.find((x) => x.id === c.runtime),
  );

/** A model's size, as its row says it. */
const sizeOf = (c: SetupModel, runtimes: RuntimeInfo[] | null): string =>
  c.bytesPerLanguage
    ? strings.models.perLanguage(formatBytes(c.bytesPerLanguage, 1))
    : formatBytes(downloadOf(c, runtimes), 1);

function StepRow({
  label,
  detail,
  bytes,
  view,
  waiting,
  licence,
  optional,
  note,
  action,
  dest,
}: {
  label: string;
  /** What it is, in a few words: the name's tooltip. */
  detail?: string | null;
  bytes: number;
  view: StepView;
  /** Setup runs: a pending step says it waits. */
  waiting: boolean;
  licence: LicenceFacts | null;
  /** Optional, with what that means (the tag's tooltip). */
  optional?: string | null;
  /** A muted line under the error (what failing means here). */
  note?: string | null;
  /** A button of the row's own (retry this step, install another model). */
  action?: ReactNode;
  /** The folder it is installed in (shown to the user only). */
  dest?: string | null;
}) {
  const hasBytes = view.total !== null && view.total > 0;
  const fraction = hasBytes ? Math.min(1, (view.downloaded ?? 0) / view.total!) : 0;
  const running = view.status === 'running';
  const status = view.preinstalled
    ? t.alreadyInstalled
    : running
      ? hasBytes
        ? [
            formatPercent(Math.floor(fraction * 100) / 100),
            view.rate !== null ? formatRate(view.rate) : null,
          ]
            .filter(Boolean)
            .join(' · ')
        : t.status.running
      : view.status === 'pending'
        ? waiting
          ? t.status.pending
          : ''
        : t.status[view.status];
  return (
    <li className={`setup-row setup-row-${view.status}`}>
      <div className="setup-row-line">
        <RowFacts
          name={label}
          what={detail}
          licence={licence && <LicenceTag facts={licence} />}
          size={formatBytes(bytes, 1)}
        />
        {optional && (
          <span className="tag setup-row-tag" title={optional}>
            {t.optional}
          </span>
        )}
        <span
          className="setup-row-status"
          title={
            running && hasBytes
              ? t.bytes(formatBytes(view.downloaded ?? 0), formatBytes(view.total!))
              : undefined
          }>
          {status}
          <StatusIcon status={view.status} />
        </span>
      </div>
      {running && hasBytes && (
        <progress className="bar setup-row-bar" max={1} value={fraction} aria-label={label} />
      )}
      {view.message && (running || view.status === 'error') && (
        <div className={view.status === 'error' ? 'setup-step-error' : 'setup-step-log'}>
          {view.message}
        </div>
      )}
      {note && <div className="setup-row-note">{note}</div>}
      {dest && !view.preinstalled && (
        <div className="setup-row-dest" title={dest}>
          {strings.storage.installedIn(dest)}
        </div>
      )}
      {action && <div className="setup-step-actions">{action}</div>}
    </li>
  );
}

/** A titled group of rows inside a section ("Speech synthesis"). */
function SubSection({
  id,
  icon,
  title,
  hint,
  children,
}: {
  id: string;
  icon: IconName;
  title: string;
  /** More about it, as the title's tooltip. */
  hint?: string;
  children: ReactNode;
}) {
  return (
    <div className="setup-sub" role="group" aria-labelledby={id}>
      <h3 id={id} className="setup-sub-title" title={hint}>
        <Icon name={icon} size={16} />
        {title}
      </h3>
      {children}
    </div>
  );
}

export function SetupScreen({
  setup,
  sttModel,
  onDone,
}: {
  setup: SetupStatus;
  sttModel?: SttModelInfo;
  onDone: () => void;
}) {
  // The speaker model's and Sortformer's steps only when the backend has them.
  const STEPS = ALL_STEPS.filter(
    (s) =>
      (s !== 'speaker-model' || !!setup.speakerModel) &&
      (s !== 'diarizer-model' || !!setup.diarizerModel),
  );
  const [steps, setSteps] = useState(() => initialSteps(setup));
  const [phase, setPhase] = useState<Phase>(() =>
    STEPS.every((s) => steps[s].status === 'done') ? 'done' : 'idle',
  );
  // The voice model to install: the policy's for this machine and the
  // wizard's language, or its fallback (Kokoro) once the user chose it
  // after a failure.
  const [fallback, setFallback] = useState(false);
  // Another first-run candidate the user chose (Pocket TTS, Kokoro): null
  // keeps the policy's model.
  // Those of the main list are lines of their own; the others sit in the
  // "Others" select, and only where they speak the wizard's language.
  const wizardLanguage = locale.split('-')[0];
  const candidates = (setup.voiceModelCandidates ?? []).filter(
    (c) => !c.others || !c.languages || c.languages.includes(wizardLanguage),
  );
  // The default for the wizard's language on this machine
  // (`first_voice::policy_for`, which `runSetup` applies too).
  const byLanguage = setup.voiceModelByLanguage?.[wizardLanguage];
  const defaultModel =
    (byLanguage ? candidates.find((c) => c.id === byLanguage) : undefined) ?? setup.voiceModel;
  // The default first (the rule of every list, `current.ts`).
  const mainCandidates = ordered(
    candidates.filter((c) => !c.others),
    [['default', (c) => c.id === defaultModel?.id]],
  );
  const otherCandidates = candidates.filter((c) => c.others);
  const [chosen, setChosen] = useState<string | null>(null);
  // An installed candidate is the one shown, with its voices: the policy's
  // model may not be the one a previous run installed.
  const voiceModel: SetupModel | null =
    (setup.voiceModelReady ? setup.installedVoiceModel : null) ??
    (fallback
      ? setup.fallbackVoiceModel
      : (candidates.find((c) => c.id === chosen) ?? defaultModel)) ??
    null;
  // The speech-to-text model, chosen while none is installed: the three
  // recommended for the wizard's language, then the others.
  const stt = useSttChoice(!setup.whisperModelReady);
  const [error, setError] = useState<string | null>(null);
  // Where the downloads go, shown on each row.
  const location = useModelsLocation();
  const [voiceLicence, setVoiceLicence] = useState<LicenceFacts | null>(null);
  // In `--first-run` mode, already-downloaded models are reused by default
  // unless the user ticks this option to re-download from the network.
  const [hasLocalModels, setHasLocalModels] = useState(false);
  const [forceDownload, setForceDownload] = useState(false);
  const cancelling = useRef(false);

  useEffect(() => {
    let live = true;
    getLaunchMode()
      .then((m) => {
        if (live) setHasLocalModels(m.firstRun && m.hasLocalModels);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, []);

  // Read-only lookups for a backend that does not give the voice model's
  // licence: the model, then its manifest's licence page. Without them the
  // line simply shows no licence.
  useEffect(() => {
    if (setup.voiceModel) return;
    let live = true;
    listModels()
      .then(async (models) => {
        const model = models.find((m) => m.name === setup.voiceModelName);
        if (!model) return;
        const details = await getModelDetails(model.id).catch(() => null);
        const facts = details?.facts;
        if (live) {
          setVoiceLicence({
            spdx: model.license,
            url: facts?.licence_weights_url ?? facts?.licence_code_url ?? null,
            notes: [],
          });
        }
      })
      .catch((e) => console.error('voice model licence lookup failed', e));
    return () => {
      live = false;
    };
  }, [setup.voiceModelName, setup.voiceModel]);
  const rates = useRef<
    Partial<Record<SetupStep, {bytes: number; at: number; rate: number | null}>>
  >({});

  useBackendEvent(onSetupProgress, (p: SetupProgress) => {
    const rate = updateRate(p);
    setSteps((prev) => {
      const old = prev[p.step];
      return {
        ...prev,
        [p.step]: {
          ...old,
          status: p.status,
          downloaded: p.downloadedBytes ?? old.downloaded,
          total: p.totalBytes ?? old.total,
          // Keep the last log line visible until a new one arrives.
          message: p.message ?? (p.status === old.status ? old.message : null),
          rate,
        },
      };
    });
  });

  /** Smoothed download speed, sampled at most every 400 ms. */
  const updateRate = (p: SetupProgress): number | null => {
    const r = rates.current;
    if (p.status !== 'running' || p.downloadedBytes === null) {
      delete r[p.step];
      return null;
    }
    const now = performance.now();
    const last = r[p.step];
    if (!last) {
      r[p.step] = {bytes: p.downloadedBytes, at: now, rate: null};
    } else if (now - last.at > 400) {
      const inst = ((p.downloadedBytes - last.bytes) * 1000) / (now - last.at);
      const rate = last.rate === null ? inst : last.rate * 0.7 + inst * 0.3;
      r[p.step] = {bytes: p.downloadedBytes, at: now, rate};
    }
    return r[p.step]!.rate;
  };

  const start = (useFallback = fallback) => {
    cancelling.current = false;
    rates.current = {};
    setError(null);
    setPhase('running');
    setFallback(useFallback);
    // The first voice speaks the language the wizard is shown in.
    runSetup(
      locale,
      useFallback ? setup.fallbackVoiceModel?.id : (chosen ?? undefined),
      stt.choices ? stt.picked?.id : undefined,
      hasLocalModels ? forceDownload : undefined,
    )
      .then(() => setPhase('done'))
      .catch((e) => {
        // The backend rejects a cancelled run with exactly 'cancelled'; the
        // local flag covers a cancel that surfaced as another error.
        if (e === 'cancelled' || cancelling.current) {
          setPhase('cancelled');
          // A cancelled step is not an error from the user's point of view.
          setSteps((prev) => {
            const next = {...prev};
            for (const s of STEPS) {
              if (next[s].status !== 'done') {
                next[s] = {...next[s], status: 'pending', message: null, rate: null};
              }
            }
            return next;
          });
        } else {
          setPhase('error');
          setError(errorMessage(e));
        }
      });
  };

  const cancel = () => {
    cancelling.current = true;
    setPhase('cancelling');
    cancelSetup().catch((e) => console.error('cancelSetup failed', e));
  };

  const sttPicked = stt.choices ? stt.picked : null;
  const sttBytes = sttPicked?.bytes ?? sttModel?.bytes ?? 751_094_240;
  // The shared runtimes ("Common"): the voice model's counts by its row,
  // what it still downloads, instead of the estimate inside the model's size.
  const runtimes = useRuntimes();
  // A model with one component per language downloads only the interface's.
  const voiceBytes =
    voiceModel?.bytesPerLanguage ??
    (voiceModel ? downloadOf(voiceModel, runtimes.runtimes) : setup.voiceModelBytes);
  const speakerBytes = setup.speakerModel?.bytes ?? 0;
  const diarizerBytes = setup.diarizerModel?.bytes ?? 0;
  // The voice model failed and another can be installed instead (the
  // ZONOS3-Mini runtime missing outside a development machine).
  const offerFallback =
    !fallback &&
    !!setup.fallbackVoiceModel &&
    phase === 'error' &&
    steps['voice-model'].status === 'error';
  // An optional step that failed while the rest finished: its line says so
  // and offers Retry; Continue stays available.
  const optionalFailed = (s: SetupStep) =>
    OPTIONAL.includes(s) && steps[s].status === 'error' && phase === 'done';
  const anyOptionalFailed = STEPS.some(optionalFailed);
  const sttLicence: LicenceFacts | null = sttPicked
    ? {
        spdx: sttPicked.licence,
        url: sttPicked.licenceUrl,
        notes: sttPicked.attribution ? [sttPicked.attribution] : [],
      }
    : sttModel
    ? {
        spdx: sttModel.license,
        url: sttModel.repo ? `https://huggingface.co/${sttModel.repo}` : null,
        notes: sttModel.attribution ? [sttModel.attribution] : [],
      }
    : null;
  const busy = phase === 'running' || phase === 'cancelling';
  // The models can be chosen while nothing runs and theirs is not installed
  // yet: before the first install, and again after a cancel, so a cancelled
  // install can be started over with other models.
  const choosing = phase === 'idle' || phase === 'cancelled';
  const canChooseModel =
    candidates.length > 1 && choosing && steps['voice-model'].status !== 'done';
  const canChooseStt = !!stt.choices && choosing && steps['whisper-model'].status !== 'done';
  // A step shown as a choice instead of its line.
  const asChoice = (s: SetupStep) =>
    (s === 'voice-model' && canChooseModel) || (s === 'whisper-model' && canChooseStt);
  // The assistant's voice is chosen on the wizard's Assistant page, with its
  // name: it serves the assistant only.
  const finish = () => onDone();

  const bytesOf = (s: SetupStep) =>
    s === 'whisper-model'
      ? sttBytes
      : s === 'speaker-model'
        ? speakerBytes
        : s === 'diarizer-model'
          ? diarizerBytes
          : voiceBytes;
  // What is left to download, next to the install button.
  const remaining = STEPS.filter((s) => steps[s].status !== 'done').reduce(
    (sum, s) => sum + bytesOf(s),
    0,
  );
  const total = remaining > 0 && (
    <span className="setup-total" title={t.totalTitle}>
      {approxSize(remaining)}
    </span>
  );

  const row = (s: SetupStep) => (
    <StepRow
      key={s}
      label={
        s === 'whisper-model'
          ? (sttPicked?.name ?? sttModel?.name ?? 'Nemotron 3.5 ASR Streaming 0.6B Q8_0')
          : s === 'speaker-model'
            ? (setup.speakerModel?.name ?? t.stepNames[s])
            : s === 'diarizer-model'
              ? (setup.diarizerModel?.name ?? t.stepNames[s])
              : (voiceModel?.name ?? setup.voiceModelName) || t.stepNames[s]
      }
      detail={s === 'diarizer-model' ? t.diarizerWhat : null}
      bytes={bytesOf(s)}
      view={steps[s]}
      waiting={busy}
      dest={location?.now}
      licence={
        s === 'whisper-model'
          ? sttLicence
          : s === 'speaker-model'
            ? setup.speakerModel
              ? licenceOf(setup.speakerModel)
              : null
            : s === 'diarizer-model'
              ? setup.diarizerModel
                ? licenceOf(setup.diarizerModel)
                : null
              : voiceModel
                ? licenceOf(voiceModel)
                : voiceLicence
      }
      optional={
        OPTIONAL.includes(s) ? (s === 'diarizer-model' ? t.diarizerLater : t.speakerLater) : null
      }
      note={optionalFailed(s) ? (s === 'diarizer-model' ? t.diarizerLater : t.speakerLater) : null}
      action={
        optionalFailed(s) ? (
          <button type="button" className="button" onClick={() => start()}>
            <Icon name="refresh" />
            {t.retry}
          </button>
        ) : s === 'voice-model' && offerFallback && setup.fallbackVoiceModel ? (
          <button type="button" className="button" onClick={() => start(true)}>
            <Icon name="download" />
            {t.installInstead(
              setup.fallbackVoiceModel.name,
              formatBytes(setup.fallbackVoiceModel.bytes, 1),
            )}
          </button>
        ) : null
      }
    />
  );

  const pickModel = (id: string) => {
    // A choice made after a cancelled fallback install replaces it.
    setFallback(false);
    setChosen(id === defaultModel?.id ? null : id);
  };
  const othersOpen = !!voiceModel && otherCandidates.some((c) => c.id === voiceModel.id);
  const tagsOf = (c: SetupModel) =>
    modelTags(c).map((tag) => (
      <span key={tag.key} className="tag setup-row-tag" title={tag.title}>
        {tag.label}
      </span>
    ));
  // The first voice model, while it can still be chosen: one radio line
  // per candidate of the main list, then "Others", which opens a select of
  // the other models, in place of the step's line.
  const modelChoice = (
    <ul
      className="setup-rows"
      role="radiogroup"
      aria-label={strings.models.candidatesTitle}
      title={strings.models.candidatesHelp}>
      {mainCandidates.map((c) => (
        <li key={c.id} className="setup-row">
          <label className="setup-row-line setup-row-choice">
            <input
              type="radio"
              name="setup-voice-model"
              value={c.id}
              checked={voiceModel?.id === c.id}
              onChange={() => pickModel(c.id)}
            />
            <RowFacts
              name={c.name}
              licence={
                <span className="setup-row-licence" title={licenceTitle(licenceOf(c))}>
                  {c.licence}
                </span>
              }
              size={sizeOf(c, runtimes.runtimes)}
            />
            {tagsOf(c)}
          </label>
          {dependencyOf(runtimes.runtimes, c.runtime) && (
            <DependencyLine runtime={dependencyOf(runtimes.runtimes, c.runtime)!} />
          )}
          {/* Said in full for the model chosen: a warning, the install stays possible. */}
          {voiceModel?.id === c.id &&
            modelNotes(c).map((note) => (
              <div key={note} className="setup-row-note" role="alert">
                {note}
              </div>
            ))}
        </li>
      ))}
      {otherCandidates.length > 0 && (
        <li className="setup-row">
          <label className="setup-row-line setup-row-choice">
            <input
              type="radio"
              name="setup-voice-model"
              value="others"
              checked={othersOpen}
              onChange={() => pickModel(otherCandidates[0]!.id)}
            />
            <span className="setup-row-name">{t.sttOthers}</span>
          </label>
          {othersOpen && voiceModel && (
            <>
              <div className="setup-row-line">
                <select
                  aria-label={t.voiceOthersLabel}
                  value={voiceModel.id}
                  onChange={(e) => pickModel(e.target.value)}>
                  {otherCandidates.map((c) => (
                    <option key={c.id} value={c.id}>
                      {[c.name, sizeOf(c, runtimes.runtimes), ...modelTags(c).map((tag) => tag.label)].join(' · ')}
                    </option>
                  ))}
                </select>
              </div>
              <div className="setup-row-line">
                <span className="setup-row-facts">
                  <span className="setup-row-licence" title={licenceTitle(licenceOf(voiceModel))}>
                    {voiceModel.licence}
                  </span>
                  {voiceModel.memoryBytes !== undefined && (
                    <>
                      <span className="setup-row-sep" aria-hidden="true">
                        ·
                      </span>
                      <span className="setup-row-size">
                        {t.memoryNeed(formatBytes(voiceModel.memoryBytes, 1))}
                      </span>
                    </>
                  )}
                </span>
                {tagsOf(voiceModel)}
              </div>
              {dependencyOf(runtimes.runtimes, voiceModel.runtime) && (
                <DependencyLine runtime={dependencyOf(runtimes.runtimes, voiceModel.runtime)!} />
              )}
              {modelNotes(voiceModel).map((note) => (
                <div key={note} className="setup-row-note" role="alert">
                  {note}
                </div>
              ))}
            </>
          )}
        </li>
      )}
    </ul>
  );

  return (
    <Screen
      title={t.title}
      actions={
        <>
          {hasLocalModels && phase !== 'done' && (
            <label className="setup-row-choice" title={t.forceDownloadTitle}>
              <input
                type="checkbox"
                checked={forceDownload}
                disabled={busy}
                onChange={(e) => setForceDownload(e.target.checked)}
              />
              <span>{t.forceDownload}</span>
            </label>
          )}
          <span className="spacer" />
          {phase === 'idle' && (
            <>
              {total}
              <button
                type="button"
                className="button button-primary"
                onClick={() => start()}
                autoFocus>
                <Icon name="download" />
                {t.start}
              </button>
            </>
          )}
          {busy && (
            <button
              type="button"
              className="button"
              onClick={cancel}
              disabled={phase === 'cancelling'}>
              {phase === 'cancelling' ? t.cancelling : t.cancel}
            </button>
          )}
          {(phase === 'error' || phase === 'cancelled') && (
            <>
              {total}
              <button
                type="button"
                className="button button-primary"
                onClick={() => start()}
                autoFocus>
                <Icon name={phase === 'cancelled' ? 'download' : 'refresh'} />
                {phase === 'cancelled' ? t.start : t.retry}
              </button>
            </>
          )}
          {phase === 'done' && (
            <button type="button" className="button button-primary" onClick={finish} autoFocus>
              {t.continue}
            </button>
          )}
        </>
      }>
      {runtimes.runtimes && runtimes.runtimes.some((r) => !r.dependency) && (
        <section className="setup-section" aria-labelledby="setup-common">
          <div className="setup-section-head">
            <span className="setup-section-icon" aria-hidden="true">
              <Icon name="models" size={18} />
            </span>
            <h2 id="setup-common" className="setup-section-title" title={strings.runtimes.hint}>
              {strings.runtimes.title}
            </h2>
          </div>
          <RuntimesPanel
            runtimes={runtimes.runtimes}
            names={runtimes.names}
            highlight={voiceModel?.runtime}
            onChanged={runtimes.reload}
          />
        </section>
      )}
      <section className="setup-section" aria-labelledby="setup-audio">
        <div className="setup-section-head">
          <span className="setup-section-icon" aria-hidden="true">
            <Icon name="speaker" size={18} />
          </span>
          <h2 id="setup-audio" className="setup-section-title">
            {t.audio}
          </h2>
        </div>
        {SECTIONS.map((section) => {
          const sectionSteps = STEPS.filter((s) => sectionOf(s) === section.key);
          if (sectionSteps.length === 0) return null;
          return (
            <SubSection
              key={section.key}
              id={`setup-${section.key}`}
              icon={section.icon}
              title={t.sections[section.key].title}
              hint={section.key === 'hearing' && canChooseStt ? t.sttHint : undefined}>
              {section.key === 'speaking' && canChooseModel && modelChoice}
              {section.key === 'hearing' && canChooseStt && <SttChoice state={stt} />}
              {sectionSteps.some((s) => !asChoice(s)) && (
                <ol className="setup-rows" aria-busy={busy}>
                  {sectionSteps.filter((s) => !asChoice(s)).map(row)}
                </ol>
              )}
            </SubSection>
          );
        })}
      </section>
      <section className="setup-section" aria-labelledby="setup-video">
        <div className="setup-section-head">
          <span className="setup-section-icon" aria-hidden="true">
            <Icon name="video" size={18} />
          </span>
          <h2 id="setup-video" className="setup-section-title">
            {t.video}
          </h2>
        </div>
        <ul className="setup-rows">
          <li className="setup-row setup-row-soon" aria-disabled="true">
            <div className="setup-row-line">{t.comingSoon}</div>
          </li>
        </ul>
      </section>
      {phase === 'error' && (
        <Notice tone="error" title={strings.common.errorTitle}>
          {error}
          <div className="muted">
            {offerFallback && setup.fallbackVoiceModel
              ? t.fallbackHint(voiceModel?.name ?? setup.voiceModelName, setup.fallbackVoiceModel.name)
              : t.retryHint}
          </div>
        </Notice>
      )}
      {choosing && <LowSpaceNotice needed={remaining} />}
      {phase === 'cancelled' && <Notice tone="info">{t.cancelled}</Notice>}
      {phase === 'done' && !anyOptionalFailed && <Notice tone="success">{t.allDone}</Notice>}
    </Screen>
  );
}

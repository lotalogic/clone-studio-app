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

import {useEffect, useLayoutEffect, useRef, useState} from 'react';
import {parseMediaUrl} from '../../lib/youtube';
import {
  previewClonedVoice,
  type FileStatus,
  type LanguageId,
  type ModelId,
  type ModelInfo,
  type ReferenceSource,
  type ReferenceText,
  type VoiceSource,
  type SttModelInfo,
  type Voice,
} from '../../lib/api';
import type {BusyReason} from '../../lib/hooks';
import {findLanguage, LANGUAGES} from '../../lib/scripts';
import {ConfirmModal} from '../../components/ConfirmModal';
import {NameConflictDialog} from '../../components/NameConflict';
import {nameConflicts, sameVoiceName, voiceNameKey} from '../../lib/voiceGroups';
import {Icon, Spinner} from '../../components/Icon';
import {LanguagePicker} from '../../components/LanguagePicker';
import {Notice} from '../../components/Notice';
import {Screen} from '../../components/Screen';
import {cleanName, VoiceNameField} from '../../components/VoiceNameField';
import {languageName, locale, strings} from '../../i18n';
import {readCleanDefault, useCleaning} from './Cleaning';
import {CloningStep} from './CloningStep';
import {FileStep} from './FileStep';
import {GalleryStep} from './GalleryStep';
import {DesignAvailable} from './ModeSwitch';
import {canUse, ModelPicker, pickModel, useModelInstall} from './ModelPicker';
import {currentModelId, modelsForCloning} from '../../lib/models';
import {RecordStep} from './RecordStep';
import {TranscriptStep, type Transcript} from './TranscriptStep';
import {isImport, type FileDraft, type Mode, type Take, type VideoDraft} from './types';
import {usePlayback} from './usePlayback';
import {VideoStep} from './VideoStep';

const t = strings.newVoice;

type Step = 'record' | 'transcript' | 'cloning' | 'done';

/**
 * Final screen after cloning: plays a short test sentence automatically in
 * the newly created voice (with Replay / Stop controls) so the user hears
 * the result right away without leaving the flow.
 */
function DoneStep({
  voice,
  edit,
  onExit,
  onGenerate,
}: {
  voice: Voice;
  edit: boolean;
  onExit: () => void;
  onGenerate: (voice: Voice) => void;
}) {
  const playback = usePlayback();
  const [preparing, setPreparing] = useState(false);
  const started = useRef(false);
  const testSentence =
    findLanguage(voice.language)?.firstWords ??
    LANGUAGES.find((l) => l.id === 'en')?.firstWords ??
    '';

  const playTest = async () => {
    if (playback.playing === 'test') {
      playback.stop();
      return;
    }
    setPreparing(true);
    try {
      await playback.toggle('test', 3.5, () => previewClonedVoice(voice.id, testSentence));
    } finally {
      setPreparing(false);
    }
  };

  useEffect(() => {
    if (started.current || !testSentence) return;
    started.current = true;
    void playTest();
    // Play once when the voice finishes cloning.
  }, [voice.id]);

  const playing = playback.playing === 'test';

  return (
    <Screen
      title={edit ? t.editDoneTitle(voice.name) : t.doneTitle(voice.name)}
      lead={edit ? t.editDoneLead : t.doneLead}
      actions={
        <>
          <button
            type="button"
            className="button"
            onClick={() => {
              playback.stop();
              onExit();
            }}>
            {t.backToVoices}
          </button>
          <span className="spacer" />
          <button
            type="button"
            className="button button-primary"
            onClick={() => {
              playback.stop();
              onGenerate(voice);
            }}
            autoFocus>
            <Icon name="wave" />
            {t.generateNow}
          </button>
        </>
      }>
      <div className="done-mark" aria-hidden="true">
        <Icon name="check" size={40} />
      </div>
      <div className="done-test-card">
        <div className="audio-pill">
          <button
            type="button"
            className={`audio-pill-btn${playing ? ' is-playing' : ''}`}
            disabled={preparing}
            onClick={() => void playTest()}
            aria-label={playing ? t.testStop : t.testAgain}>
            {preparing ? <Spinner size={15} /> : <Icon name={playing ? 'stop' : 'play'} size={15} />}
          </button>
          <span className="done-test-text">
            {preparing || playing ? t.testPlaying : `“${testSentence}”`}
          </span>
          {playing && (
            <progress
              className="bar bar-thin audio-pill-progress"
              max={1}
              value={playback.fraction}
              aria-hidden="true"
            />
          )}
        </div>
        <button
          type="button"
          className="button button-small"
          disabled={preparing}
          onClick={() => void playTest()}>
          <Icon name={playing ? 'stop' : 'play'} size={14} />
          {playing ? t.testStop : t.testAgain}
        </button>
      </div>
      {playback.error && (
        <Notice tone="warning" title={strings.common.errorTitle}>
          {playback.error}
        </Notice>
      )}
    </Screen>
  );
}

/** "Voice 3": the first default name that no voice uses yet. */
const defaultName = (voices: Voice[]) => {
  const used = new Set(voices.map((v) => voiceNameKey(v.name)));
  for (let n = voices.length + 1; ; n++) {
    const name = strings.voiceName.defaultName(n);
    if (!used.has(voiceNameKey(name))) return name;
  }
};

/** What createVoice or recloneVoice receives, frozen when cloning starts. */
interface CloneInput {
  model: ModelInfo;
  /** null for a model that clones from the audio alone. */
  reference: ReferenceText | null;
  /** The video or file range of the take; null for a recording. */
  source: ReferenceSource | null;
}

/** The video step's draft for a saved source, or an empty one. */
const draftFrom = (source: VoiceSource | null | undefined): VideoDraft =>
  source?.kind === 'video'
    ? {
        input: source.url,
        videoId: (() => {
          const p = parseMediaUrl(source.url);
          return p.ok ? p.link.key : source.videoId;
        })(),
        range: {start: source.startSecs, end: source.endSecs},
      }
    : {input: '', videoId: null, range: {start: 0, end: 15}};

/**
 * The file step's draft for a saved source: the file to read again (none
 * when it is missing: the user picks it again, the times are kept).
 */
const fileDraftFrom = (
  source: VoiceSource | null | undefined,
  status: FileStatus | null,
): FileDraft =>
  source?.kind === 'file'
    ? {
        path: status === 'missing' ? null : source.path,
        info: null,
        range: {start: source.startSecs, end: source.endSecs},
        changedSince: status === 'changed',
        keepRange: true,
      }
    : {path: null, info: null, range: {start: 0, end: 10}, changedSince: false, keepRange: false};

/**
 * Creating a voice: name, language and model, then a take (read, free or
 * from a video), then, in free and video modes and for a model that needs
 * it, the transcript check, then cloning. The take and the answers live
 * here, so moving between steps or destinations does not lose them.
 *
 * With `edit`, a voice taken from a video or a file, the same flow edits
 * its excerpt instead: it starts at the video or file step prefilled with
 * the saved link or file and range, keeps the voice's name, language and
 * model, and re-clones the voice in place.
 */
/** The model preselected: the current voice model when it can make this voice, else the default one. */
function preferredModel(
  models: ModelInfo[],
  voices: {id: string; model: ModelId}[],
  assistantVoiceId: string | null,
  lastModelId: ModelId | null,
  language: LanguageId | null,
): ModelId | null {
  const current = currentModelId(voices, assistantVoiceId, lastModelId) as ModelId | null;
  return models.some((m) => m.id === current && canUse(m, language)) ? current : lastModelId;
}

export function NewVoiceFlow({
  edit = null,
  editFileStatus = null,
  voices,
  models,
  sttModels,
  lastModelId,
  assistantVoiceId = null,
  active,
  onBusy,
  onModelsChanged,
  onExit,
  onCreated,
  onGenerate,
  onIsolating,
}: {
  /** The voice whose video or file excerpt is edited; null to create a voice. */
  edit?: Voice | null;
  /** For a file voice being edited: whether its file is still there as it was. */
  editFileStatus?: FileStatus | null;
  voices: Voice[];
  models: ModelInfo[];
  /** For the transcript's timing line. */
  sttModels: SttModelInfo[];
  /** Preselected when it can be used. */
  lastModelId: ModelId | null;
  /** The voice the assistant speaks with: its model is listed first. */
  assistantVoiceId?: string | null;
  /** False while the destination is hidden. */
  active: boolean;
  onBusy: (reason: BusyReason | null) => void;
  /** A model was installed here. */
  onModelsChanged: (models: ModelInfo[]) => void;
  onExit: () => void;
  /** The voice exists or was re-cloned: the list must show it from now on. */
  onCreated: (voice: Voice) => void;
  onGenerate: (voice: Voice) => void;
  /** The voice isolation workflow started on the stage: leave for it. */
  onIsolating: () => void;
}) {
  // Start directly on capture with sensible defaults (pre-filled name, UI
  // language, default cloning model); model/language options sit in an inline
  // collapsible disclosure so common cases skip an extra screen.
  const [step, setStep] = useState<Step>('record');
  const [optionsOpen, setOptionsOpen] = useState(false);
  const [name, setName] = useState(() => edit?.name ?? defaultName(voices));
  const [nameTouched, setNameTouched] = useState(false);
  // Most people clone a voice in their own language: preselect the UI one.
  const [languageId, setLanguageId] = useState<LanguageId | null>(() =>
    edit ? edit.language : LANGUAGES.some((l) => l.id === locale) ? locale : 'en',
  );
  /** The models ticked: one voice per model, from the same recording. */
  const [modelIds, setModelIds] = useState<ModelId[]>(() => {
    const id = edit
      ? edit.model
      : pickModel(models, languageId, preferredModel(models, voices, assistantVoiceId, lastModelId, languageId));
    return id ? [id] : [];
  });
  const [mode, setMode] = useState<Mode>(
    edit ? (edit.source?.kind === 'file' ? 'file' : 'video') : 'script',
  );
  // Asked again when editing: the excerpt may now be someone else's voice.
  const [consent, setConsent] = useState(false);
  /**
   * The recording stays with the voices made: ticked at each new voice,
   * never remembered (it is about the person recorded this time).
   */
  const [keepOriginal, setKeepOriginal] = useState(true);
  const [take, setTake] = useState<Take | null>(null);
  const [video, setVideo] = useState<VideoDraft>(() => draftFrom(edit?.source));
  /** Video mode: choosing a moment rather than reviewing the imported take. */
  const [videoPicking, setVideoPicking] = useState(true);
  const [file, setFile] = useState<FileDraft>(() => fileDraftFrom(edit?.source, editFileStatus));
  const [filePicking, setFilePicking] = useState(true);
  // "Clean the audio": asked at each import, preselected as last time.
  const cleaning = useCleaning();
  const [clean, setClean] = useState(true);
  useEffect(() => {
    let live = true;
    void readCleanDefault().then((v) => live && setClean(v));
    return () => {
      live = false;
    };
  }, []);
  const [transcript, setTranscript] = useState<Transcript | null>(null);
  const [created, setCreated] = useState<Voice | null>(null);
  const [confirmDiscard, setConfirmDiscard] = useState(false);
  const [busy, setBusy] = useState<BusyReason | null>(null);
  /**
   * The user's Overwrite on the name question: the name it was given for
   * and the voices it replaces, by model. Only valid while the name and the
   * voices it would collide with are still those.
   */
  const [overwrite, setOverwrite] = useState<{key: string; replace: Record<string, string>} | null>(null);
  const [askConflict, setAskConflict] = useState(false);
  /** Keep both: the name field says to choose another name. */
  const [anotherName, setAnotherName] = useState(false);

  const language = findLanguage(languageId);
  const languageChanged = take !== null && take.language !== languageId;
  const current = currentModelId(voices, assistantVoiceId, lastModelId) as ModelId | null;
  /** The models ticked that can make this voice, in display order. */
  const chosen = modelsForCloning(models, current).filter(
    (m) => modelIds.includes(m.id) && canUse(m, languageId),
  );
  // The first voice is made from the take; the others from the recording it
  // keeps, which holds its transcript only when its model took one. So a
  // model that needs the text goes first when any is ticked.
  const model = chosen.find((m) => m.needsTranscript) ?? chosen[0] ?? null;
  const also = chosen.filter((m) => m !== model);
  // Until a model is chosen, assume the longer path.
  const needsTranscript = model?.needsTranscript ?? true;

  // One name and one model is one voice: a model ticked that already has a
  // voice of this name is a conflict, asked before the take.
  const typed = cleanName(name) ?? '';
  const conflicts = edit ? [] : nameConflicts(voices, typed, chosen.map((m) => m.id));
  const joining = chosen.map((m) => m.id).filter((id) => !conflicts.some((v) => v.model === id));
  const settled =
    overwrite !== null &&
    overwrite.key === voiceNameKey(typed) &&
    conflicts.every((v) => overwrite.replace[v.model] === v.id);
  const replace: Record<string, string> = settled ? overwrite.replace : {};
  /** The name exists with other models only: the new voices join it. */
  const joinsName = !edit && conflicts.length === 0 && typed !== '' && voices.some((v) => sameVoiceName(v.name, typed));

  const stepRef = useRef(step);
  useLayoutEffect(() => {
    stepRef.current = step;
  });
  const modelInstall = useModelInstall((list, id) => {
    onModelsChanged(list);
    // Downloading a model is choosing it, unless the flow has moved on with
    // another one in the meantime.
    const installed = list.find((m) => m.id === id);
    if (stepRef.current === 'record' && installed && canUse(installed, languageId)) {
      setModelIds((prev) => (prev.includes(id) ? prev : [...prev, id]));
    }
  });

  const changeLanguage = (id: LanguageId) => {
    setLanguageId(id);
    // Models that do not speak the new language are unticked; with none
    // left, the preselection applies again.
    const kept = modelIds.filter((m) => models.some((x) => x.id === m && canUse(x, id)));
    const fallback = pickModel(models, id, preferredModel(models, voices, assistantVoiceId, lastModelId, id));
    setModelIds(kept.length > 0 ? kept : fallback ? [fallback] : []);
  };

  const report = (reason: BusyReason | null) => {
    setBusy(reason);
    onBusy(reason);
  };

  const updateTake = (next: Take | null) => {
    setTake(next);
    // A new take needs a new transcript.
    setTranscript(null);
  };

  const [cloneInput, setCloneInput] = useState<CloneInput | null>(null);

  // Free speech and video both go through the transcript check, if the
  // model uses the text at all. Capture is now step 1 (with inline defaults).
  const transcribed = mode !== 'script' && mode !== 'designed' && needsTranscript;
  const totalSteps = mode === 'designed' ? 1 : transcribed ? 3 : 2;
  const designAvailable = models.some((m) => m.id === 'omnivoice' && m.installed);

  const changeMode = (next: Mode) => {
    // The consent wording differs for someone else's voice and between a
    // video and a file: ask again.
    if (next !== mode && (isImport(next) || isImport(mode))) setConsent(false);
    setMode(next);
  };
  const kicker = (n: number) =>
    edit ? t.editStepOf(n, totalSteps) : t.stepOf(n, totalSteps);

  const cancel = () => {
    if (take) setConfirmDiscard(true);
    else onExit();
  };

  const cancelButton =
    busy === 'cloning' ? null : (
      <button type="button" className="button button-ghost" onClick={cancel} disabled={busy !== null}>
        {t.cancel}
      </button>
    );

  const startCloning = () => {
    if (!language || !model) return;
    const source = isImport(mode) ? (take?.source ?? null) : null;
    if (!model.needsTranscript) {
      setCloneInput({model, reference: null, source});
    } else if (mode === 'script') {
      setCloneInput({model, reference: {kind: 'script', text: language.script}, source});
    } else {
      const text = transcript?.text.trim() ?? '';
      // The backend rejects a blank transcript; never send one.
      if (!text) return;
      setCloneInput({model, reference: {kind: 'transcript', text}, source});
    }
    setStep('cloning');
  };

  const proceedAfterTake = () => (transcribed ? setStep('transcript') : startCloning());

  const afterTake = () => {
    if (!edit) {
      setNameTouched(true);
      if (!cleanName(name) || !language || !model) {
        if (!language || !model) setOptionsOpen(true);
        return;
      }
      if (conflicts.length > 0 && !settled) {
        setAskConflict(true);
        return;
      }
    }
    proceedAfterTake();
  };
  const afterTakeLabel = transcribed
    ? strings.common.continue
    : edit
      ? t.updateVoice
      : t.createVoice;

  if (step === 'done' && created) {
    return (
      <DoneStep
        voice={created}
        edit={Boolean(edit)}
        onExit={onExit}
        onGenerate={onGenerate}
      />
    );
  }

  const inlineHeader = !edit ? (
    <div className="clone-quick-header">
      <div className="clone-quick-top">
        <VoiceNameField
          value={name}
          onChange={(v) => {
            setName(v);
            setAnotherName(false);
          }}
          showError={nameTouched}
        />
      </div>
      {anotherName && <Notice tone="info">{strings.voices.conflictAnotherName}</Notice>}
      {joinsName && (
        <p className="muted small">
          {strings.voices.conflictJoins(chosen.map((m) => m.name).join(', '), typed)}
        </p>
      )}
      {languageChanged && <Notice tone="warning">{t.languageChangeWarning}</Notice>}
      <details
        className="clone-options"
        open={optionsOpen || !model || !language}
        onToggle={(e) => setOptionsOpen(e.currentTarget.open)}>
        <summary className="clone-options-summary">
          <Icon name="settings" size={15} />
          <span className="clone-options-label">{t.optionsToggle}</span>
          <span className="muted small clone-options-meta">
            {t.optionsSummary(
              chosen.length > 0 ? chosen.map((m) => m.name).join(', ') : t.modelNotInstalled,
              language ? (languageName(language.id) ?? language.nativeName) : '—',
            )}
          </span>
        </summary>
        <div className="clone-options-body">
          <LanguagePicker
            legend={t.languageLabel}
            hint={t.languageHint}
            value={languageId}
            onChange={(id) => {
              changeLanguage(id);
              if (take !== null && take.language !== id) updateTake(null);
            }}
          />
          <ModelPicker
            models={models}
            current={current}
            value={modelIds}
            language={languageId}
            install={modelInstall.install}
            onChange={setModelIds}
            onInstall={modelInstall.start}
            onCancelInstall={modelInstall.cancel}
          />
          <div className="field">
            <label className="checkbox">
              <input
                type="checkbox"
                checked={keepOriginal}
                onChange={(e) => setKeepOriginal(e.target.checked)}
              />
              <span>{t.keepOriginal}</span>
            </label>
            <p className="muted small">{keepOriginal ? t.keepOriginalOn : t.keepOriginalOff}</p>
          </div>
        </div>
      </details>
    </div>
  ) : null;

  let content;
  if (edit && (!language || !model)) {
    // The list checks this before opening the flow; the model may have been
    // removed since.
    content = (
      <Screen
        title={t.editTitle(edit.name)}
        actions={
          <button type="button" className="button" onClick={onExit} autoFocus>
            {t.backToVoices}
          </button>
        }>
        <Notice tone="warning">
          {t.editModelMissing(models.find((m) => m.id === edit.model)?.name ?? edit.model)}
        </Notice>
      </Screen>
    );
  } else if (!language || !model) {
    // No usable cloning model installed yet: show the inline setup block directly.
    content = (
      <Screen
        kicker={kicker(1)}
        title={t.detailsTitle}
        lead={t.detailsLead}
        actions={cancelButton}>
        {inlineHeader}
      </Screen>
    );
  } else if (step === 'record' && mode === 'designed') {
    content = (
      <GalleryStep
        kicker={kicker(1)}
        language={language}
        name={name}
        defaultName={defaultName(voices)}
        onName={setName}
        model={model}
        replaceFor={(n) => (voiceNameKey(n) === overwrite?.key ? (replace[model.id] ?? null) : null)}
        onModeChange={changeMode}
        onBusy={report}
        onBack={() => changeMode('script')}
        onCreated={(voice) => {
          setCreated(voice);
          setStep('done');
          onCreated(voice);
        }}
        footerStart={cancelButton}
      />
    );
  } else if (step === 'record' && mode === 'video') {
    content = (
      <VideoStep
        kicker={kicker(1)}
        language={language}
        take={take}
        onTake={updateTake}
        draft={video}
        onDraft={setVideo}
        picking={videoPicking || take === null}
        onPicking={setVideoPicking}
        consent={consent}
        onConsent={setConsent}
        clean={clean}
        onClean={setClean}
        cleaning={cleaning}
        active={active}
        onBusy={report}
        onModeChange={edit ? null : changeMode}
        needsTranscript={needsTranscript}
        title={edit ? t.editTitle(edit.name) : undefined}
        intro={
          edit ? (
            <Notice tone="info">{t.editIntro(edit.name, model.name)}</Notice>
          ) : null
        }
        header={inlineHeader}
        onBack={null}
        onContinue={afterTake}
        continueLabel={afterTakeLabel}
        footerStart={cancelButton}
        onIsolating={edit ? null : onIsolating}
      />
    );
  } else if (step === 'record' && mode === 'file') {
    content = (
      <FileStep
        kicker={kicker(1)}
        language={language}
        take={take}
        onTake={updateTake}
        draft={file}
        onDraft={setFile}
        picking={filePicking || take === null}
        onPicking={setFilePicking}
        consent={consent}
        onConsent={setConsent}
        clean={clean}
        onClean={setClean}
        cleaning={cleaning}
        active={active}
        onBusy={report}
        onModeChange={edit ? null : changeMode}
        needsTranscript={needsTranscript}
        title={edit ? t.editTitle(edit.name) : undefined}
        intro={
          edit ? <Notice tone="info">{t.editIntroFile(edit.name, model.name)}</Notice> : null
        }
        header={inlineHeader}
        onBack={null}
        onContinue={afterTake}
        continueLabel={afterTakeLabel}
        footerStart={cancelButton}
      />
    );
  } else if (step === 'record') {
    content = (
      <RecordStep
        kicker={kicker(1)}
        language={language}
        mode={mode}
        onModeChange={changeMode}
        needsTranscript={needsTranscript}
        take={take}
        onTake={updateTake}
        consent={consent}
        onConsent={setConsent}
        cleaning={cleaning}
        active={active}
        onBusy={report}
        header={inlineHeader}
        onBack={null}
        onContinue={afterTake}
        continueLabel={afterTakeLabel}
        footerStart={cancelButton}
      />
    );
  } else if (step === 'transcript' && transcribed) {
    content = (
      <TranscriptStep
        kicker={kicker(2)}
        fromVideo={isImport(mode)}
        cut={(take?.cut ?? 0) > 0}
        referenceSecs={take?.duration ?? 0}
        language={language}
        sttModels={sttModels}
        transcript={transcript}
        onTranscript={setTranscript}
        onBusy={report}
        onBack={() => setStep('record')}
        onRecordAgain={() => {
          if (mode === 'video') setVideoPicking(true);
          if (mode === 'file') setFilePicking(true);
          setStep('record');
        }}
        onContinue={startCloning}
        footerStart={cancelButton}
      />
    );
  } else if (step === 'cloning' && cloneInput) {
    content = (
      <CloningStep
        kicker={kicker(totalSteps)}
        voiceId={edit?.id ?? null}
        name={cleanName(name) ?? defaultName(voices)}
        language={language.id}
        model={cloneInput.model}
        reference={cloneInput.reference}
        source={cloneInput.source}
        also={edit ? [] : also}
        replace={edit ? {} : replace}
        keepOriginal={edit ? true : keepOriginal}
        onBusy={report}
        onBack={() => setStep(transcribed ? 'transcript' : 'record')}
        onCreated={(voice) => {
          setCreated(voice);
          setStep('done');
          onCreated(voice);
        }}
      />
    );
  }

  return (
    <DesignAvailable.Provider value={designAvailable && !edit}>
      {content}
      {askConflict && (
        <NameConflictDialog
          name={typed}
          conflicts={conflicts}
          models={models}
          assistantVoiceId={assistantVoiceId}
          joining={joining}
          onOverwrite={(r) => {
            setOverwrite({key: voiceNameKey(typed), replace: r});
            setAskConflict(false);
            proceedAfterTake();
          }}
          onKeepBoth={() => {
            setAskConflict(false);
            setAnotherName(true);
          }}
          onCancel={() => setAskConflict(false)}
        />
      )}
      {confirmDiscard && (
        <ConfirmModal
          title={edit ? t.editDiscardTitle : t.discardTitle}
          confirmLabel={t.discardConfirm}
          cancelLabel={t.keepGoing}
          danger
          onConfirm={onExit}
          onCancel={() => setConfirmDiscard(false)}>
          {edit ? t.editDiscardBody : isImport(mode) ? t.discardBodyVideo : t.discardBody}
        </ConfirmModal>
      )}
    </DesignAvailable.Provider>
  );
}

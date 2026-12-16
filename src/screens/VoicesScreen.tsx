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

import {useState, type FormEvent} from 'react';
import {
  deleteVoice,
  deleteVoiceOriginal,
  getFileSourceStatus,
  transcribeVoiceOriginal,
  renameVoice,
  renameVoices,
  startIsolateVoices,
  updateVoiceTuning,
  type FileStatus,
  type ModelId,
  type ModelInfo,
  type SttModelInfo,
  type Voice,
} from '../lib/api';
import {currentFirst} from '../lib/current';
import {groupByName, nameConflicts} from '../lib/voiceGroups';
import {decimalSeparator, errorMessage, formatDate, formatDateTime} from '../lib/format';
import type {BusyReason} from '../lib/hooks';
import {findLanguage} from '../lib/scripts';
import {formatTimecode} from '../lib/youtube';
import {ConfirmModal} from '../components/ConfirmModal';
import {DefaultVoiceCreditsButton} from '../components/DefaultVoiceCredits';
import {Icon, Spinner} from '../components/Icon';
import {Modal} from '../components/Modal';
import {ConflictLines} from '../components/NameConflict';
import {Notice} from '../components/Notice';
import {Screen} from '../components/Screen';
import {VoiceHintCard} from '../components/VoiceHintCard';
import {cleanName, VoiceNameField} from '../components/VoiceNameField';
import {intlLocale, languageName, locale, strings} from '../i18n';
import {NewVoiceFlow} from './newVoice/NewVoiceFlow';
import {canUse} from './newVoice/ModelPicker';
import {cloneSecs, MadeList, makeFromOriginal, ModelChecklist, type Made} from './newVoice/MultiModel';

const t = strings.voices;

/** A tuning factor, "1.05" or "1,05". */
const factor = (v: number) =>
  new Intl.NumberFormat(intlLocale, {minimumFractionDigits: 2, maximumFractionDigits: 2}).format(v);

export const voiceLanguageName = (id: string) =>
  languageName(id) ?? findLanguage(id)?.nativeName ?? id;

/** Product name of a model; the id if the backend no longer lists it. */
export const modelName = (models: ModelInfo[], id: ModelId) =>
  models.find((m) => m.id === id)?.name ?? id;

/**
 * Renames one voice, or a whole name section (every voice of the name, one
 * per model) at once: refused when the new name already exists with one of
 * their models (a rename never overwrites).
 */
function RenameDialog({
  voices,
  models,
  onDone,
  onCancel,
}: {
  voices: Voice[];
  models: ModelInfo[];
  onDone: () => Promise<void>;
  onCancel: () => void;
}) {
  const voice = voices[0];
  const [name, setName] = useState(voice.name);
  const [touched, setTouched] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    setTouched(true);
    const clean = cleanName(name);
    if (!clean) return;
    if (clean === voice.name) {
      onCancel();
      return;
    }
    setSaving(true);
    setError(null);
    (voices.length > 1 ? renameVoices(voices.map((v) => v.id), clean) : renameVoice(voice.id, clean))
      .then(onDone)
      .catch((err) => {
        setError(errorMessage(err));
        setSaving(false);
      });
  };

  return (
    <Modal
      title={voices.length > 1 ? t.renameSection : t.renameTitle}
      onClose={() => {
        if (!saving) onCancel();
      }}>
      <form className="modal-form" onSubmit={submit}>
        {voices.length > 1 && (
          <p className="muted">{t.renameSectionLead(voices.map((v) => modelName(models, v.model)).join(', '))}</p>
        )}
        <VoiceNameField value={name} onChange={setName} showError={touched} autoFocus />
        {error && (
          <Notice tone="error" title={strings.common.errorTitle}>
            {error}
          </Notice>
        )}
        <div className="modal-form-actions">
          <button type="button" className="button" onClick={onCancel} disabled={saving}>
            {strings.common.cancel}
          </button>
          <button type="submit" className="button button-primary" disabled={saving}>
            {saving && <Spinner size={16} />}
            {strings.common.save}
          </button>
        </div>
      </form>
    </Modal>
  );
}

const tc = (secs: number) => formatTimecode(secs, decimalSeparator);

/**
 * "Voice settings": one slider per parameter the backend describes for the
 * voice's model (today the speed), saved on release, with Reset.
 */
function VoiceTuning({voice, onChanged}: {voice: Voice; onChanged: () => Promise<void>}) {
  const [draft, setDraft] = useState<Record<string, number>>({});
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  if (voice.tuning.length === 0) return null;
  const save = (patch: Record<string, number | null>) => {
    setSaving(true);
    setError(null);
    updateVoiceTuning(voice.id, patch)
      .then(onChanged)
      .then(() => setDraft({}))
      .catch((err) => setError(errorMessage(err)))
      .finally(() => setSaving(false));
  };
  const changed = voice.tuning.some((p) => p.value !== p.default);
  return (
    <details className="voice-tuning small">
      <summary>{t.tuningTitle}</summary>
      {voice.tuning.map((p) => {
        const label = p.labels[locale] ?? p.labels.en ?? p.key;
        const value = draft[p.key] ?? p.value;
        return (
          <label key={p.key} className="voice-tuning-row">
            <span>{label}</span>
            <input
              type="range"
              min={p.min}
              max={p.max}
              step={p.step}
              value={value}
              disabled={saving}
              aria-valuetext={`${factor(value)}${value === p.default ? ` (${t.tuningNatural})` : ''}`}
              onChange={(e) => setDraft({...draft, [p.key]: Number(e.target.value)})}
              onPointerUp={() => draft[p.key] !== undefined && save({[p.key]: draft[p.key]})}
              onKeyUp={() => draft[p.key] !== undefined && save({[p.key]: draft[p.key]})}
            />
            <output dir="ltr">×{factor(value)}</output>
          </label>
        );
      })}
      <button
        type="button"
        className="button button-ghost"
        disabled={saving || !changed}
        onClick={() => save(Object.fromEntries(voice.tuning.map((p) => [p.key, null])))}>
        {t.tuningReset}
      </button>
      {error && (
        <Notice tone="error" title={strings.common.errorTitle}>
          {error}
        </Notice>
      )}
    </details>
  );
}

/**
 * Makes new voices from the recording kept with `voice`, one per model
 * ticked (none ticked at first), after the user's consent; the voice itself
 * stays. What each model made, or why not, is shown at the end.
 */
function MakeAgainDialog({
  voice,
  voices,
  models,
  assistantVoiceId,
  onChanged,
  onClose,
}: {
  voice: Voice;
  /** Every voice: a model ticked that already has one of this name replaces it. */
  voices: Voice[];
  assistantVoiceId: string | null;
  models: ModelInfo[];
  onChanged: () => Promise<void>;
  onClose: () => void;
}) {
  const usable = models.filter((m) => m.id !== voice.model && canUse(m, voice.language));
  const [ticked, setTicked] = useState<string[]>([]);
  const [consent, setConsent] = useState(false);
  const [transcript, setTranscript] = useState<string | null>(null);
  const [transcribing, setTranscribing] = useState(false);
  const [working, setWorking] = useState(false);
  const [made, setMade] = useState<Made[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** The voices of this name the models ticked would replace: Overwrite, its box ticked. */
  const [replaceOk, setReplaceOk] = useState(false);
  const chosen = usable.filter((m) => ticked.includes(m.id));
  const conflicts = nameConflicts(voices, voice.name, chosen.map((m) => m.id));
  // A model that needs the recording's text, with none kept: transcribed
  // once, for the user to check.
  const needsText = chosen.some((m) => m.needsTranscript) && !voice.original?.hasTranscript;

  const tick = (next: string[]) => {
    setTicked(next);
    const wants = usable.some((m) => next.includes(m.id) && m.needsTranscript);
    if (wants && !voice.original?.hasTranscript && transcript === null && !transcribing) {
      setTranscribing(true);
      transcribeVoiceOriginal(voice.id)
        .then((tr) => setTranscript(tr.text))
        .catch((e) => {
          setTranscript('');
          setError(errorMessage(e));
        })
        .finally(() => setTranscribing(false));
    }
  };

  const go = () => {
    setWorking(true);
    setError(null);
    const replace = Object.fromEntries(conflicts.map((v) => [v.model, v.id]));
    makeFromOriginal(voice.id, voice.name, chosen, needsText ? (transcript ?? '').trim() || null : null, replace)
      .then(async (out) => {
        setMade(out);
        await onChanged();
      })
      .finally(() => setWorking(false));
  };

  const ready =
    chosen.length > 0 &&
    consent &&
    (conflicts.length === 0 || replaceOk) &&
    !working &&
    !transcribing &&
    (!needsText || !!transcript?.trim());
  return (
    <Modal
      title={t.makeAgainTitle(voice.name)}
      onClose={() => {
        if (!working) onClose();
      }}
      actions={
        made ? (
          <button type="button" className="button button-primary" onClick={onClose} autoFocus>
            {strings.common.ok}
          </button>
        ) : (
          <>
            <button type="button" className="button" onClick={onClose} disabled={working}>
              {strings.common.cancel}
            </button>
            <button type="button" className="button button-primary" onClick={go} disabled={!ready}>
              {working && <Spinner />}
              {t.makeAgainGo(Math.max(chosen.length, 1))}
            </button>
          </>
        )
      }>
      {made ? (
        <MadeList made={made} />
      ) : usable.length === 0 ? (
        <p>{t.makeAgainNone}</p>
      ) : (
        <>
          <p className="muted">{t.makeAgainLead}</p>
          <ModelChecklist models={usable} ticked={ticked} onChange={tick} disabled={working} />
          {conflicts.length > 0 && (
            <div className="field">
              <p>{t.makeAgainReplaces(conflicts.map((v) => modelName(models, v.model)).join(', '))}</p>
              <ConflictLines
                conflicts={conflicts}
                models={models}
                assistantVoiceId={assistantVoiceId}
                name={voice.name}
              />
              <label className="checkbox">
                <input
                  type="checkbox"
                  checked={replaceOk}
                  disabled={working}
                  onChange={(e) => setReplaceOk(e.target.checked)}
                />
                <span>{t.conflictCheck}</span>
              </label>
            </div>
          )}
          {needsText && (
            <label className="field">
              <span>{t.makeAgainTranscript}</span>
              {transcribing ? (
                <Spinner />
              ) : (
                <textarea
                  value={transcript ?? ''}
                  rows={3}
                  disabled={working}
                  onChange={(e) => setTranscript(e.target.value)}
                />
              )}
            </label>
          )}
          <div className="consent">
            <label className="checkbox">
              <input
                type="checkbox"
                checked={consent}
                disabled={working}
                onChange={(e) => setConsent(e.target.checked)}
              />
              <span>{t.makeAgainConsent}</span>
            </label>
          </div>
          {error && <Notice tone="error">{error}</Notice>}
        </>
      )}
    </Modal>
  );
}

function VoiceRow({
  voice,
  isAssistant,
  inSection = false,
  model,
  onEditExcerpt,
  onRename,
  onDelete,
  onChanged,
  onMakeAgain,
  onDeleteOriginal,
}: {
  voice: Voice;
  /** The assistant speaks with it: listed first, marked. */
  isAssistant: boolean;
  /** A line of a name section: the model is its title, the name the section's. */
  inSection?: boolean;
  /** Reloads the list after a change of tuning. */
  onChanged: () => Promise<void>;
  /** Name of the model the voice belongs to. */
  model: string;
  /** Only for a voice taken from a video or a file. */
  onEditExcerpt: (() => void) | null;
  onRename: () => void;
  onDelete: () => void;
  /** Only for a voice whose recording is kept. */
  onMakeAgain: () => void;
  onDeleteOriginal: () => void;
}) {
  const source = voice.source;
  return (
    <li className="voice-item">
      {!inSection && (
        <span className="voice-avatar" aria-hidden="true">
          {voice.name.trim().charAt(0).toLocaleUpperCase() || '?'}
        </span>
      )}
      <div className="voice-main">
        <div className="voice-name">
          {inSection ? <span title={t.modelTitle}>{model}</span> : voice.name}
          {isAssistant && <span className="tag tag-accent voice-current">{t.assistantVoice}</span>}
        </div>
        <div className="voice-meta muted small">
          <time dateTime={new Date(voice.createdAt).toISOString()} title={formatDateTime(voice.createdAt)}>
            {t.meta(voiceLanguageName(voice.language), formatDate(voice.createdAt))}
          </time>
          {!inSection && (
            <span className="tag" title={t.modelTitle}>
              {model}
            </span>
          )}
        </div>
        {source?.kind === 'video' && (
          <div className="voice-source muted small" title={source.url}>
            {t.sourceVideo(source.title ?? source.url, tc(source.startSecs), tc(source.endSecs))}
            {voice.cleaning && <> · {t.sourceCleaned}</>}
          </div>
        )}
        {source?.kind === 'designed' && (
          <div className="voice-source muted small">
            {t.sourceDesigned(strings.newVoice.designLabel(source.spec))}
          </div>
        )}
        {source?.kind === 'default' && (
          <div className="voice-source muted small">
            {t.sourceDefault(source.licence)}
            <div>{source.attribution}</div>
          </div>
        )}
        {source?.kind === 'file' && (
          <div className="voice-source muted small" title={source.path}>
            {t.sourceFile(source.fileName, tc(source.startSecs), tc(source.endSecs))}
            {voice.cleaning && <> · {t.sourceCleaned}</>}
          </div>
        )}
        {voice.original ? (
          <div className="voice-source muted small">
            {t.originalKept(formatTimecode(voice.original.secs))}
            {voice.cloneSecs !== null && <> · {t.cloneTime(cloneSecs(voice.cloneSecs))}</>}
          </div>
        ) : voice.originalDropped ? (
          <div className="voice-source muted small">{t.originalDropped}</div>
        ) : (
          voice.cloneSecs !== null && (
            <div className="voice-source muted small">{t.cloneTime(cloneSecs(voice.cloneSecs))}</div>
          )
        )}
        <VoiceTuning voice={voice} onChanged={onChanged} />
      </div>
      <div className="row-actions">
        {voice.original && (
          <>
            <button
              type="button"
              className="button button-ghost button-icon"
              onClick={onMakeAgain}
              aria-label={`${t.makeAgain}: ${voice.name}`}
              title={t.makeAgain}>
              <Icon name="reuse" />
            </button>
            <button
              type="button"
              className="button button-ghost button-icon"
              onClick={onDeleteOriginal}
              aria-label={`${t.deleteOriginal}: ${voice.name}`}
              title={t.deleteOriginal}>
              <Icon name="clear" />
            </button>
          </>
        )}
        {onEditExcerpt && (
          <button
            type="button"
            className="button button-ghost button-icon"
            onClick={onEditExcerpt}
            aria-label={`${t.editExcerpt}: ${voice.name}`}
            title={t.editExcerpt}>
            <Icon name="scissors" />
          </button>
        )}
        <button
          type="button"
          className="button button-ghost button-icon"
          onClick={onRename}
          aria-label={`${t.rename}: ${voice.name}`}
          title={t.rename}>
          <Icon name="pencil" />
        </button>
        <button
          type="button"
          className="button button-ghost button-icon button-delete"
          onClick={onDelete}
          disabled={isAssistant}
          aria-label={`${t.delete}: ${voice.name}`}
          title={isAssistant ? t.deleteAssistantVoice : t.delete}>
          <Icon name="trash" />
        </button>
      </div>
    </li>
  );
}

/**
 * The cloned voices, and the creation flow, which replaces the list while it
 * runs. The flow stays mounted when the user switches to Generate and back.
 */
export function VoicesScreen({
  voices,
  models,
  sttModels,
  lastModelId,
  assistantVoiceId = null,
  active,
  onBusy,
  onVoicesChanged,
  onModelsChanged,
  onGenerate,
  onShowConversation,
}: {
  voices: Voice[];
  models: ModelInfo[];
  /** For the timing line of the transcript step. */
  sttModels: SttModelInfo[];
  /** The model to preselect for a new voice, if still installed. */
  lastModelId: ModelId | null;
  /** The voice the assistant speaks with (its model listed first in New voice). */
  assistantVoiceId?: string | null;
  active: boolean;
  onBusy: (reason: BusyReason | null) => void;
  /** Reloads the list; resolves once it is fresh. */
  onVoicesChanged: () => Promise<void>;
  /** A model was installed: the new list, for every screen. */
  onModelsChanged: (models: ModelInfo[]) => void;
  onGenerate: (voice: Voice) => void;
  /** Show Assistant → Conversation, where a stage workflow runs. */
  onShowConversation: () => void;
}) {
  const [creating, setCreating] = useState(false);
  /** The voice whose video or file excerpt is being edited. */
  const [editing, setEditing] = useState<Voice | null>(null);
  /** For a file voice: its file's state when the edit was asked for. */
  const [editStatus, setEditStatus] = useState<FileStatus | null>(null);
  /** A file voice whose file is gone: explain, offer to pick it again. */
  const [fileMissing, setFileMissing] = useState<Voice | null>(null);
  /** Editing was asked for a voice whose model is not installed. */
  const [cannotEdit, setCannotEdit] = useState<Voice | null>(null);
  /** One voice, or every voice of a name section. */
  const [renaming, setRenaming] = useState<Voice[] | null>(null);
  const [deleting, setDeleting] = useState<Voice | null>(null);
  const [deleteBusy, setDeleteBusy] = useState(false);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  /** The voice to make again from its kept recording. */
  const [makingAgain, setMakingAgain] = useState<Voice | null>(null);
  /** The voice whose kept recording the user is deleting. */
  const [dropping, setDropping] = useState<Voice | null>(null);
  const [dropBusy, setDropBusy] = useState(false);
  const [dropError, setDropError] = useState<string | null>(null);

  if (creating || editing) {
    const exit = () => {
      setCreating(false);
      setEditing(null);
      setEditStatus(null);
    };
    return (
      <NewVoiceFlow
        key={editing?.id ?? 'new'}
        edit={editing}
        editFileStatus={editStatus}
        voices={voices}
        models={models}
        sttModels={sttModels}
        lastModelId={lastModelId}
        assistantVoiceId={assistantVoiceId}
        active={active}
        onBusy={onBusy}
        onModelsChanged={onModelsChanged}
        onExit={exit}
        onCreated={() => void onVoicesChanged()}
        onGenerate={(voice) => {
          exit();
          onGenerate(voice);
        }}
        onIsolating={() => {
          exit();
          onShowConversation();
        }}
      />
    );
  }

  // Re-cloning needs the voice's model: say so now rather than after the
  // import and the transcript.
  const editExcerpt = async (voice: Voice) => {
    if (!models.find((m) => m.id === voice.model)?.installed) {
      setCannotEdit(voice);
      return;
    }
    // A voice isolated from a video: the isolation of the same range is
    // reopened (from the cache, or run again) on the stage; the voice
    // picked there is cloned as a new voice.
    if (voice.source?.kind === 'video' && voice.source.ranges?.length) {
      const src = voice.source;
      try {
        await startIsolateVoices(src.url, src.startSecs, src.endSecs);
        onShowConversation();
      } catch {
        setEditing(voice);
      }
      return;
    }
    if (voice.source?.kind !== 'file') {
      setEditing(voice);
      return;
    }
    // A file may have moved or changed since: say so before the step.
    const status = await getFileSourceStatus(voice.source).catch((): FileStatus => 'missing');
    setEditStatus(status);
    if (status === 'missing') setFileMissing(voice);
    else setEditing(voice);
  };

  const remove = () => {
    if (!deleting) return;
    setDeleteBusy(true);
    setDeleteError(null);
    deleteVoice(deleting.id)
      .then(onVoicesChanged)
      .then(() => setDeleting(null))
      .catch((e) => setDeleteError(errorMessage(e)))
      .finally(() => setDeleteBusy(false));
  };

  const dropOriginal = () => {
    if (!dropping) return;
    setDropBusy(true);
    setDropError(null);
    deleteVoiceOriginal(dropping.id)
      .then(onVoicesChanged)
      .then(() => setDropping(null))
      .catch((e) => setDropError(errorMessage(e)))
      .finally(() => setDropBusy(false));
  };

  const newButton = (
    <button
      type="button"
      className="button button-primary"
      onClick={() => setCreating(true)}
      autoFocus={voices.length === 0}>
      <Icon name="plus" />
      {voices.length === 0 ? t.emptyAction : t.newVoice}
    </button>
  );

  return (
    <Screen title={t.title} lead={voices.length > 0 ? t.lead : undefined}>
      <VoiceHintCard text={t.voiceHint} />
      {voices.length === 0 ? (
        <div className="empty">
          <span className="empty-mark" aria-hidden="true">
            <Icon name="voices" size={34} />
          </span>
          <h2>{t.emptyTitle}</h2>
          <p className="muted">{t.emptyBody}</p>
          {newButton}
        </div>
      ) : (
        <>
          <div className="list-toolbar">{newButton}</div>
          <ul className="voice-list" aria-label={t.listLabel}>
            {groupByName(
              currentFirst(voices, [['assistant', (v) => v.id === assistantVoiceId]]),
              (m) => m.item.name,
              {
                current: (m) => m.roles.length > 0,
                installed: (m) => models.find((x) => x.id === m.item.model)?.installed ?? false,
              },
            ).map((g) => {
              const row = ({item: v, roles}: (typeof g.voices)[number], inSection: boolean) => (
                <VoiceRow
                  key={v.id}
                  voice={v}
                  isAssistant={roles.length > 0}
                  inSection={inSection}
                  model={modelName(models, v.model)}
                  onEditExcerpt={
                    (v.source?.kind === 'video' || v.source?.kind === 'file') ? () => void editExcerpt(v) : null
                  }
                  onRename={() => setRenaming([v])}
                  onChanged={onVoicesChanged}
                  onDelete={() => {
                    setDeleteError(null);
                    setDeleting(v);
                  }}
                  onMakeAgain={() => setMakingAgain(v)}
                  onDeleteOriginal={() => {
                    setDropError(null);
                    setDropping(v);
                  }}
                />
              );
              // A name with one voice is one line; with several models, a
              // section: the name, its count, and one line per model.
              if (g.voices.length === 1) return row(g.voices[0], false);
              return (
                <li key={`name-${g.key}`} className="voice-section">
                  <details open>
                    <summary className="voice-section-head">
                      <span className="voice-avatar" aria-hidden="true">
                        {g.name.trim().charAt(0).toLocaleUpperCase() || '?'}
                      </span>
                      <span className="voice-name">{g.name}</span>
                      <span className="tag">{t.sectionCount(g.voices.length)}</span>
                      <span className="spacer" />
                      <button
                        type="button"
                        className="button button-ghost button-icon"
                        onClick={(e) => {
                          e.preventDefault();
                          setRenaming(g.voices.map((m) => m.item));
                        }}
                        aria-label={`${t.renameSection}: ${g.name}`}
                        title={t.renameSection}>
                        <Icon name="pencil" />
                      </button>
                    </summary>
                    <ul className="voice-list voice-section-list" aria-label={g.name}>
                      {g.voices.map((m) => row(m, true))}
                    </ul>
                  </details>
                </li>
              );
            })}
          </ul>
        </>
      )}
      <p className="muted small voice-credits-entry">
        <DefaultVoiceCreditsButton label={t.creditsEntry} />
      </p>

      {cannotEdit && (
        <Modal
          title={t.editExcerptUnavailableTitle}
          onClose={() => setCannotEdit(null)}
          actions={
            <button
              type="button"
              className="button button-primary"
              onClick={() => setCannotEdit(null)}
              autoFocus>
              {strings.common.ok}
            </button>
          }>
          <p>{t.editExcerptUnavailable(modelName(models, cannotEdit.model))}</p>
        </Modal>
      )}
      {fileMissing?.source?.kind === 'file' && (
        <Modal
          title={t.editFileMissingTitle}
          onClose={() => setFileMissing(null)}
          actions={
            <>
              <button type="button" className="button" onClick={() => setFileMissing(null)}>
                {strings.common.cancel}
              </button>
              <button
                type="button"
                className="button button-primary"
                onClick={() => {
                  setEditing(fileMissing);
                  setFileMissing(null);
                }}
                autoFocus>
                {t.editFileChoose}
              </button>
            </>
          }>
          <p>{t.editFileMissing(fileMissing.source.fileName, fileMissing.source.path)}</p>
        </Modal>
      )}
      {renaming && (
        <RenameDialog
          voices={renaming}
          models={models}
          onCancel={() => setRenaming(null)}
          onDone={() => onVoicesChanged().then(() => setRenaming(null))}
        />
      )}
      {makingAgain && (
        <MakeAgainDialog
          voice={makingAgain}
          voices={voices}
          assistantVoiceId={assistantVoiceId}
          models={models}
          onChanged={onVoicesChanged}
          onClose={() => setMakingAgain(null)}
        />
      )}
      {dropping && (
        <ConfirmModal
          title={t.deleteOriginalTitle(dropping.name)}
          confirmLabel={t.deleteOriginalConfirm}
          danger
          working={dropBusy}
          error={dropError}
          onConfirm={dropOriginal}
          onCancel={() => setDropping(null)}>
          {t.deleteOriginalBody}
        </ConfirmModal>
      )}
      {deleting && (
        <ConfirmModal
          title={t.deleteTitle(deleting.name)}
          confirmLabel={t.deleteConfirm}
          danger
          working={deleteBusy}
          error={deleteError}
          onConfirm={remove}
          onCancel={() => setDeleting(null)}>
          {t.deleteBody}
        </ConfirmModal>
      )}
    </Screen>
  );
}

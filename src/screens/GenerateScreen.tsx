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

import {useEffect, useId, useRef, useState, type KeyboardEvent} from 'react';
import {
  deleteGenerated,
  exportGenerated,
  generateSpeech,
  listGenerated,
  onGeneratedAdded,
  endsPlayback,
  onPlaybackEnded,
  onRecordingEnded,
  onVoiceProgress,
  playGenerated,
  startRecording,
  stopPlayback,
  stopRecording,
  transcribeDictation,
  type GeneratedClip,
  type ModelInfo,
  type SttModelInfo,
  type Transcription,
  type Voice,
  type VoiceStage,
} from '../lib/api';
import {ordered} from '../lib/current';
import {groupByName} from '../lib/voiceGroups';
import {pickExportPath} from '../lib/dialog';
import {isMac} from '../lib/platform';
import {
  errorMessage,
  formatDateTime,
  formatDuration,
  formatRelativeTime,
} from '../lib/format';
import {useBackendEvent, useElapsed, useReportBusy, type BusyReason} from '../lib/hooks';
import {Icon, Spinner} from '../components/Icon';
import {LevelMeter} from '../components/LevelMeter';
import {Notice} from '../components/Notice';
import {Screen} from '../components/Screen';
import {TranscriptionTiming} from '../components/TranscriptionTiming';
import {strings} from '../i18n';
import {modelName, voiceLanguageName} from './VoicesScreen';
import {cloneSecs} from './newVoice/MultiModel';

const t = strings.generate;

const DICTATION_MAX_SECS = 60;
/** Held longer than this, the dictation button acts as push-to-talk. */
const HOLD_MS = 350;

type Dictation = 'idle' | 'starting' | 'recording' | 'stopping' | 'transcribing';

/** Start of a text, for accessible labels that must name the row. */
const excerpt = (text: string) => (text.length > 40 ? `${text.slice(0, 40).trimEnd()}…` : text);

function GeneratedRow({
  clip,
  model,
  playing,
  exporting,
  disabled,
  onTogglePlay,
  onExport,
  onReuse,
  onDelete,
}: {
  clip: GeneratedClip;
  /** Name of the model that made it; null when every audio has the same one. */
  model: string | null;
  playing: boolean;
  exporting: boolean;
  disabled: boolean;
  onTogglePlay: () => void;
  onExport: () => void;
  /** Null hides the action. */
  onReuse: (() => void) | null;
  onDelete: () => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const name = excerpt(clip.text);
  return (
    <li className="generated-item">
      <button
        type="button"
        className="button button-round button-round-small"
        onClick={onTogglePlay}
        disabled={disabled}
        aria-label={`${playing ? t.stop : t.play}: ${name}`}
        title={playing ? t.stop : t.play}>
        <Icon name={playing ? 'stop' : 'play'} size={16} />
      </button>
      <div className="generated-main">
        <button
          type="button"
          className={expanded ? 'generated-text is-expanded' : 'generated-text'}
          onClick={() => setExpanded((e) => !e)}
          aria-expanded={expanded}
          title={expanded ? undefined : clip.text}>
          {clip.text}
        </button>
        <div className="generated-meta muted small">
          <span className="generated-voice">{clip.voiceName}</span>
          {' · '}
          {model !== null && (
            <>
              {model}
              {' · '}
            </>
          )}
          <span className="tabular">{formatDuration(clip.durationSecs)}</span>
          {' · '}
          {clip.generationSecs !== undefined && (
            <>
              <span className="tabular">{t.generatedIn(cloneSecs(clip.generationSecs))}</span>
              {' · '}
            </>
          )}
          <time dateTime={new Date(clip.createdAt).toISOString()} title={formatDateTime(clip.createdAt)}>
            {formatRelativeTime(clip.createdAt)}
          </time>
        </div>
      </div>
      <div className="generated-actions">
        {onReuse && (
          <button
            type="button"
            className="button button-ghost button-icon"
            onClick={onReuse}
            aria-label={`${t.reuse}: ${name}`}
            title={t.reuse}>
            <Icon name="reuse" />
          </button>
        )}
        <button
          type="button"
          className="button button-ghost button-icon"
          onClick={onExport}
          disabled={disabled || exporting}
          aria-label={`${t.export}: ${name}`}
          title={t.export}>
          {exporting ? <Spinner size={16} /> : <Icon name="download" />}
        </button>
        {/* Set apart from the other actions so it is not hit by accident. */}
        <button
          type="button"
          className="button button-ghost button-icon button-delete"
          onClick={onDelete}
          disabled={disabled}
          aria-label={`${t.delete}: ${name}`}
          title={t.delete}>
          <Icon name="trash" />
        </button>
      </div>
    </li>
  );
}

/** Shown instead of dead controls until a voice exists. */
function NoVoice({compact, onGoToVoices}: {compact: boolean; onGoToVoices: () => void}) {
  const action = (
    <button type="button" className="button button-primary" onClick={onGoToVoices}>
      {t.noVoiceAction}
    </button>
  );
  // Above the generated list: small, so the list stays in view.
  if (compact) {
    return (
      <Notice tone="info" title={t.noVoiceTitle} action={action}>
        {t.noVoiceBody}
      </Notice>
    );
  }
  return (
    <div className="empty">
      <span className="empty-mark" aria-hidden="true">
        <Icon name="voices" size={34} />
      </span>
      <h2>{t.noVoiceTitle}</h2>
      <p className="muted">{t.noVoiceBody}</p>
      {action}
    </div>
  );
}

/**
 * The generated list is shown with or without a voice: an audio survives the
 * deletion of its voice. What needs a voice (picker, dictation, text, the
 * Generate button) is shown only when one exists.
 */
export function GenerateScreen({
  voices,
  voice,
  models,
  sttModels,
  onSelectVoice,
  active,
  onBusy,
  onGoToVoices,
}: {
  voices: Voice[];
  /** The voice to use; the parent resolves stale ids to an existing voice. */
  voice: Voice | null;
  models: ModelInfo[];
  /** To name the speech-to-text model in the timing line. */
  sttModels: SttModelInfo[];
  onSelectVoice: (id: string) => void;
  /** False while the destination is hidden. */
  active: boolean;
  onBusy: (reason: BusyReason | null) => void;
  onGoToVoices: () => void;
}) {
  const language = voice?.language ?? null;
  /** A voice only speaks through its own model; it may have been removed. */
  const modelMissing =
    voice !== null && models.find((m) => m.id === voice.model)?.installed !== true;
  const [text, setText] = useState('');
  /**
   * The last text that clear or reuse took out of the box, for the undo
   * button. React's programmatic updates are not in the textarea's own undo
   * history, so Cmd+Z cannot bring it back.
   */
  const [previousText, setPreviousText] = useState<string | null>(null);
  const [dictation, setDictationState] = useState<Dictation>('idle');
  /** The last dictation's transcription, for its timing line. */
  const [heard, setHeard] = useState<Transcription | null>(null);
  const [generating, setGenerating] = useState(false);
  const [stage, setStage] = useState<VoiceStage | null>(null);
  const [stageMessage, setStageMessage] = useState<string | null>(null);
  const [clips, setClips] = useState<GeneratedClip[]>([]);
  /** The first listing settled, so an empty list really is empty. */
  const [listed, setListed] = useState(false);
  /** The generated audio playing, if any; only one sound plays at a time. */
  const [playing, setPlayingState] = useState<string | null>(null);
  const [exporting, setExporting] = useState<string | null>(null);
  const [notice, setNotice] = useState<{tone: 'error' | 'info' | 'success'; text: string} | null>(null);

  const dictationRef = useRef<Dictation>('idle');
  const playingRef = useRef<string | null>(null);
  /**
   * The playback shown as playing: only its own end stops it (the end of a
   * playback it replaced names another id).
   */
  const playbackRef = useRef<number | null>(null);
  const textRef = useRef<HTMLTextAreaElement>(null);
  const pressAt = useRef<number | null>(null);
  const stopWhenStarted = useRef(false);
  /** The 60 s cap fired: the clip exists even if stopRecording rejects. */
  const capped = useRef(false);
  const textId = useId();
  const voiceId = useId();

  const recordingElapsed = useElapsed(dictation === 'recording');
  const generatingElapsed = useElapsed(generating);

  useReportBusy(
    generating
      ? 'generating'
      : dictation === 'transcribing'
        ? 'transcribing'
        : dictation !== 'idle'
          ? 'recording'
          : null,
    onBusy,
  );

  const setDictation = (d: Dictation) => {
    dictationRef.current = d;
    setDictationState(d);
  };
  const setPlaying = (p: string | null) => {
    playingRef.current = p;
    setPlayingState(p);
  };
  const fail = (e: unknown) => setNotice({tone: 'error', text: errorMessage(e)});

  useBackendEvent(onPlaybackEnded, (e) => {
    if (playingRef.current !== null && endsPlayback(e, playbackRef.current)) setPlaying(null);
  });

  useEffect(() => {
    let cancelled = false;
    listGenerated()
      .then((list) => {
        if (cancelled) return;
        // An agent's audio announced while the list loaded may be missing
        // from it: keep it, once.
        setClips((prev) => [...prev.filter((c) => !list.some((l) => l.id === c.id)), ...list]);
        setListed(true);
      })
      .catch((e) => {
        if (cancelled) return;
        fail(e);
        setListed(true);
      });
    return () => {
      cancelled = true;
    };
  }, []);
  // An agent spoke (MCP `speak`). It may be playing, but the event does not
  // say so, so the play buttons cannot show it.
  useBackendEvent(onGeneratedAdded, (clip) => {
    setClips((prev) => (prev.some((c) => c.id === clip.id) ? prev : [clip, ...prev]));
  });
  useBackendEvent(onVoiceProgress, (p) => {
    setStage(p.stage);
    setStageMessage(p.message);
  });
  useBackendEvent(onRecordingEnded, () => {
    const d = dictationRef.current;
    if (d !== 'recording' && d !== 'stopping') return;
    capped.current = true;
    // While stopping, stopDictation is in flight and transcribes once it settles.
    if (d === 'recording') void transcribe();
  });

  // Hidden behind the other destination: stop what is playing.
  useEffect(() => {
    if (!active && playingRef.current !== null) stopPlayback().catch(() => {});
  }, [active]);

  useEffect(
    () => () => {
      const d = dictationRef.current;
      if (d === 'recording' || d === 'starting') stopRecording().catch(() => {});
      if (playingRef.current !== null) stopPlayback().catch(() => {});
    },
    [],
  );

  // ------------------------------------------------------------ dictation

  const transcribe = async () => {
    // Dictation is offered only with a voice, whose language Whisper needs.
    if (language === null) {
      setDictation('idle');
      return;
    }
    setDictation('transcribing');
    try {
      const result = await transcribeDictation(language);
      setHeard(result);
      const words = result.text.trim();
      if (words) {
        setText((prev) => (prev.trim() ? `${prev.trimEnd()} ${words}` : words));
      } else {
        setNotice({tone: 'info', text: t.nothingHeard});
      }
    } catch (e) {
      fail(e);
    } finally {
      setDictation('idle');
    }
  };

  const stopDictation = async () => {
    setDictation('stopping');
    try {
      await stopRecording();
    } catch (e) {
      // The cap ended the recording just before the stop: the clip is there.
      if (!capped.current) {
        fail(e);
        setDictation('idle');
        return;
      }
    }
    await transcribe();
  };

  const beginDictation = async () => {
    setNotice(null);
    setHeard(null);
    capped.current = false;
    setDictation('starting');
    try {
      if (playingRef.current !== null) await stopPlayback();
      await startRecording('dictation', DICTATION_MAX_SECS);
    } catch (e) {
      fail(e);
      setDictation('idle');
      return;
    }
    setDictation('recording');
    if (stopWhenStarted.current) void stopDictation();
  };

  const press = () => {
    const d = dictationRef.current;
    if (d === 'recording') {
      // Second click of a click-to-toggle dictation.
      void stopDictation();
      return;
    }
    if (d !== 'idle' || generating) return;
    pressAt.current = performance.now();
    stopWhenStarted.current = false;
    void beginDictation();
  };

  const release = () => {
    if (pressAt.current === null) return;
    const held = performance.now() - pressAt.current;
    pressAt.current = null;
    // A short press latches: recording continues until the next click.
    if (held < HOLD_MS) return;
    if (dictationRef.current === 'recording') void stopDictation();
    else if (dictationRef.current === 'starting') stopWhenStarted.current = true;
  };

  const onDictateKey = (e: KeyboardEvent, down: boolean) => {
    if (e.key !== ' ' && e.key !== 'Enter') return;
    e.preventDefault();
    if (down && !e.repeat) press();
    if (!down) release();
  };

  // ------------------------------------------------------------ generation

  const play = async (id: string) => {
    try {
      playbackRef.current = await playGenerated(id);
      setPlaying(id);
    } catch (e) {
      setPlaying(null);
      fail(e);
    }
  };

  const generate = async () => {
    const input = text.trim();
    if (!input) {
      setNotice({tone: 'info', text: t.emptyText});
      return;
    }
    if (voice === null || generating || dictation !== 'idle' || modelMissing) return;
    setNotice(null);
    setStage(null);
    setStageMessage(null);
    setGenerating(true);
    try {
      if (playingRef.current !== null) await stopPlayback();
      const clip = await generateSpeech(voice.id, input);
      setClips((prev) => [clip, ...prev]);
      setGenerating(false);
      await play(clip.id);
    } catch (e) {
      fail(e);
      setGenerating(false);
    }
  };

  const togglePlay = (id: string) => {
    setNotice(null);
    if (playing === id) stopPlayback().catch(fail);
    else void play(id);
  };

  const exportWav = async (id: string) => {
    setNotice(null);
    try {
      const path = await pickExportPath(t.exportDialogTitle, t.exportFilter);
      if (!path) return;
      setExporting(id);
      await exportGenerated(id, path);
      setNotice({tone: 'success', text: t.exported(path)});
    } catch (e) {
      fail(e);
    } finally {
      setExporting(null);
    }
  };

  const remove = async (id: string) => {
    setNotice(null);
    try {
      // The backend stops it first if it plays; the usual event follows.
      await deleteGenerated(id);
      setClips((prev) => prev.filter((c) => c.id !== id));
    } catch (e) {
      fail(e);
    }
  };

  /** Puts `next` in the box and keeps what it replaces for undo, if anything. */
  const replaceText = (next: string) => {
    if (text.trim() && text !== next) setPreviousText(text);
    setText(next);
    textRef.current?.focus();
  };

  const reuse = (clip: GeneratedClip) => replaceText(clip.text);

  const clearText = () => replaceText('');

  // Swaps rather than restores, so an undo pressed by mistake is undone by
  // pressing it again: no text is ever lost to it.
  const undoText = () => {
    if (previousText === null) return;
    setPreviousText(text.trim() ? text : null);
    setText(previousText);
    textRef.current?.focus();
  };

  const listening = dictation === 'recording' || dictation === 'stopping';
  const busyDictating = dictation !== 'idle';
  // The model is noise while every audio comes from the same one.
  const mixedModels = clips.some((c) => c.model !== clips[0].model);

  const list = (
    <section className="generated" aria-labelledby={`${textId}-generated`}>
      <h2 id={`${textId}-generated`} className="generated-title">
        {t.generatedTitle}
      </h2>
      {clips.length === 0 ? (
        <p className="muted small">{t.generatedEmpty}</p>
      ) : (
        <ul className="generated-list">
          {clips.map((clip) => (
            <GeneratedRow
              key={clip.id}
              clip={clip}
              model={mixedModels ? modelName(models, clip.model) : null}
              playing={playing === clip.id}
              exporting={exporting === clip.id}
              disabled={generating}
              onTogglePlay={() => togglePlay(clip.id)}
              onExport={() => void exportWav(clip.id)}
              // Reuse refills the text box, which needs a voice to exist.
              onReuse={voice ? () => reuse(clip) : null}
              onDelete={() => void remove(clip.id)}
            />
          ))}
        </ul>
      )}
    </section>
  );
  const noticeLine = notice && <Notice tone={notice.tone}>{notice.text}</Notice>;

  if (voice === null) {
    // Nothing generated either: the full invitation, as on a first visit.
    // Until the first listing settles, the title alone, to avoid a flash.
    if (clips.length === 0) {
      return (
        <Screen title={t.title}>
          {noticeLine}
          {listed && <NoVoice compact={false} onGoToVoices={onGoToVoices} />}
        </Screen>
      );
    }
    return (
      <div className="screen">
        <div className="screen-body studio">
          <h1>{t.title}</h1>
          <NoVoice compact onGoToVoices={onGoToVoices} />
          {noticeLine}
          {list}
        </div>
      </div>
    );
  }

  return (
    <div className="screen">
      <div className="screen-body studio">
        <h1 className="visually-hidden">{t.title}</h1>
        <div className="voice-picker">
          <label htmlFor={voiceId}>{t.voiceLabel}</label>
          <select
            id={voiceId}
            value={voice.id}
            onChange={(e) => onSelectVoice(e.target.value)}
            disabled={generating || busyDictating}>
            {/* A name with several models is a group, one option per model. */}
            {groupByName(ordered(voices, [['in-use', (v) => v.id === voice.id]]), (v) => v.name, {
              current: (v) => v.id === voice.id,
              installed: (v) => models.find((m) => m.id === v.model)?.installed ?? false,
            }).map((g) =>
              g.voices.length === 1 ? (
                <option key={g.voices[0].id} value={g.voices[0].id}>
                  {t.voiceOption(g.voices[0].name, voiceLanguageName(g.voices[0].language), modelName(models, g.voices[0].model))}
                </option>
              ) : (
                <optgroup key={`name-${g.key}`} label={g.name}>
                  {g.voices.map((v) => (
                    <option key={v.id} value={v.id}>
                      {t.voiceOption(v.name, voiceLanguageName(v.language), modelName(models, v.model))}
                    </option>
                  ))}
                </optgroup>
              ),
            )}
          </select>
        </div>
        {modelMissing && (
          <Notice tone="warning">{t.modelMissing(modelName(models, voice.model))}</Notice>
        )}
        <label htmlFor={textId} className="studio-label">
          {t.textLabel}
        </label>
        <div className="composer">
          <textarea
            ref={textRef}
            id={textId}
            value={text}
            placeholder={t.textPlaceholder}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) {
                e.preventDefault();
                void generate();
              }
            }}
            lang={voice.language}
            spellCheck
            autoFocus
          />
          <div className="composer-bar">
            <button
              type="button"
              className={listening ? 'button button-dictate is-recording' : 'button button-dictate'}
              aria-pressed={listening}
              aria-label={listening ? t.dictateStop : t.dictate}
              title={t.dictateHint}
              disabled={generating || dictation === 'transcribing'}
              onPointerDown={(e) => {
                if (e.button !== 0) return;
                e.currentTarget.setPointerCapture(e.pointerId);
                press();
              }}
              onPointerUp={release}
              onPointerCancel={release}
              onKeyDown={(e) => onDictateKey(e, true)}
              onKeyUp={(e) => onDictateKey(e, false)}>
              {listening ? <Icon name="stop" /> : <Icon name="mic" />}
              <span className="button-dictate-label">
                {listening ? t.dictateStop : t.dictate}
              </span>
            </button>
            <div className="composer-status" aria-live="polite">
              {listening && (
                <>
                  <span className="rec-dot" aria-hidden="true" />
                  <span className="tabular">{t.dictating(formatDuration(recordingElapsed))}</span>
                  <LevelMeter compact />
                </>
              )}
              {dictation === 'transcribing' && (
                <>
                  <Spinner size={16} />
                  <span>{t.transcribing}</span>
                </>
              )}
              {dictation === 'idle' && heard && (
                <TranscriptionTiming
                  heard={heard}
                  models={sttModels}
                  className="timing timing-inline small"
                />
              )}
            </div>
            <div className="composer-edit">
              <button
                type="button"
                className="button button-ghost button-icon"
                onClick={clearText}
                disabled={text === '' || generating || busyDictating}
                aria-label={t.clearText}
                title={t.clearText}>
                <Icon name="clear" />
              </button>
              <button
                type="button"
                className="button button-ghost button-icon"
                onClick={undoText}
                disabled={
                  previousText === null || previousText === text || generating || busyDictating
                }
                aria-label={t.undoClear}
                title={t.undoClear}>
                <Icon name="undo" />
              </button>
            </div>
            <button
              type="button"
              className="button button-primary"
              onClick={() => void generate()}
              disabled={generating || busyDictating || !text.trim() || modelMissing}
              title={isMac ? t.generateShortcut : t.generateShortcutOther}>
              {generating && <Spinner size={16} />}
              {generating ? t.generating : t.generate}
            </button>
          </div>
        </div>

        {generating && (
          <div className="progress-line" role="status">
            <Spinner size={16} />
            <span>
              {stage ? strings.stages[stage] : t.generating}
              {stageMessage && <span className="muted"> · {stageMessage}</span>}
            </span>
            <span className="tabular muted">{formatDuration(generatingElapsed)}</span>
          </div>
        )}

        {noticeLine}

        {list}
      </div>
    </div>
  );
}

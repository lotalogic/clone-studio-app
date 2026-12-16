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
  addDesignedVoice,
  listDesignedVoices,
  playDesignedPreview,
  previewDesignedVoice,
  stopPlayback,
  type DesignedPreview,
  type Gallery,
  type ModelInfo,
  type Voice,
} from '../../lib/api';
import {errorMessage} from '../../lib/format';
import {useReportBusy, type BusyReason} from '../../lib/hooks';
import type {Language} from '../../lib/scripts';
import {Icon, Spinner} from '../../components/Icon';
import {Notice} from '../../components/Notice';
import {Screen} from '../../components/Screen';
import {cleanName, VoiceNameField} from '../../components/VoiceNameField';
import {languageName, strings} from '../../i18n';
import {ModeSwitch} from './ModeSwitch';
import type {Mode} from './types';

const t = strings.newVoice;

/**
 * Ready-made voices: the gallery's cards, each heard on demand (its sample
 * is generated the first time, about 10 s), then added under a name. No
 * consent step: the voices are synthetic and imitate nobody.
 */
export function GalleryStep({
  kicker,
  language,
  name,
  defaultName,
  onName,
  model,
  replaceFor = () => null,
  onModeChange,
  onBusy,
  onBack,
  onCreated,
  footerStart,
}: {
  kicker: string;
  language: Language;
  name: string;
  /** The name the details step proposed: replaced by the card's label. */
  defaultName: string;
  onName: (name: string) => void;
  /** The model chosen at the details step (ready-made voices are OmniVoice's). */
  model: ModelInfo;
  /**
   * The voice of that name the new one overwrites (the user's choice on the
   * name question), for the name finally given; null: none.
   */
  replaceFor?: (name: string) => string | null;
  onModeChange: (mode: Mode) => void;
  onBusy: (reason: BusyReason | null) => void;
  onBack: () => void;
  onCreated: (voice: Voice) => void;
  footerStart: ReactNode;
}) {
  const [gallery, setGallery] = useState<Gallery | null>(null);
  const [chosen, setChosen] = useState<string | null>(null);
  const [preparing, setPreparing] = useState<string | null>(null);
  const [previews, setPreviews] = useState<Record<string, DesignedPreview>>({});
  const [adding, setAdding] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [nameTouched, setNameTouched] = useState(false);
  const live = useRef(true);
  useEffect(() => {
    live.current = true;
    void listDesignedVoices()
      .then((g) => live.current && setGallery(g))
      .catch((e) => live.current && setError(errorMessage(e)));
    return () => {
      live.current = false;
      void stopPlayback().catch(() => {});
    };
  }, []);
  useReportBusy(adding ? 'cloning' : preparing ? 'generating' : null, onBusy);

  const label = (id: string) => {
    const c = gallery?.cards.find((x) => x.id === id);
    return c ? t.designLabel(c.spec) : id;
  };

  const listen = async (id: string) => {
    setError(null);
    setChosen(id);
    if (name === defaultName || Object.keys(previews).some((k) => label(k) === name)) {
      onName(label(id));
    }
    const key = `${id}:${language.id}`;
    try {
      let p: DesignedPreview | undefined = previews[key];
      if (!p) {
        setPreparing(id);
        p = await previewDesignedVoice(id, language.id);
        if (!live.current) return;
        const got = p;
        setPreviews((m) => ({...m, [key]: got}));
      }
      await playDesignedPreview(p.id);
    } catch (e) {
      if (live.current) setError(errorMessage(e));
    } finally {
      if (live.current) setPreparing(null);
    }
  };

  const preview = chosen ? previews[`${chosen}:${language.id}`] : undefined;
  const add = async () => {
    setNameTouched(true);
    const n = cleanName(name);
    if (!n || !preview) return;
    setAdding(true);
    setError(null);
    try {
      await stopPlayback().catch(() => {});
      const voice = await addDesignedVoice(preview.id, n, replaceFor(n));
      if (live.current) onCreated(voice);
    } catch (e) {
      if (live.current) setError(errorMessage(e));
    } finally {
      if (live.current) setAdding(false);
    }
  };

  const checked = gallery?.checkedLanguages.includes(language.id) ?? true;
  const busy = adding || preparing !== null;

  return (
    <Screen
      kicker={kicker}
      title={t.galleryTitle}
      lead={t.galleryLead}
      actions={
        <>
          <button type="button" className="button" onClick={onBack} disabled={busy}>
            {strings.common.back}
          </button>
          {footerStart}
          <span className="spacer" />
          <button
            type="button"
            className="button button-primary"
            onClick={() => void add()}
            disabled={busy || !preview}>
            {adding ? <Spinner /> : <Icon name="plus" />}
            {adding ? t.galleryAdding : t.galleryAdd}
          </button>
        </>
      }>
      <ModeSwitch
        mode="designed"
        hasTake={false}
        needsTranscript={model.needsTranscript}
        disabled={busy}
        onChange={onModeChange}
      />
      <Notice tone="info">
        {t.gallerySynthetic} {t.galleryLicence}
      </Notice>
      {!checked && (
        <Notice tone="warning">{t.galleryUnchecked(languageName(language.id) ?? language.id)}</Notice>
      )}
      {model.id !== 'omnivoice' && <Notice tone="info">{t.galleryOmnivoiceOnly(model.name)}</Notice>}
      <p className="muted small">{t.galleryFirstTime}</p>
      <ul className="gallery" role="list">
        {gallery?.cards.map((c) => (
          <li key={c.id} className={`gallery-card${chosen === c.id ? ' gallery-card-chosen' : ''}`}>
            <div className="gallery-card-text">
              <span className="gallery-card-name">{t.designLabel(c.spec)}</span>
              <span className="muted small">{t.gallerySynthTag}</span>
            </div>
            <button
              type="button"
              className="button"
              aria-pressed={chosen === c.id}
              onClick={() => void listen(c.id)}
              disabled={busy}>
              {preparing === c.id ? <Spinner /> : <Icon name="play" />}
              {preparing === c.id ? t.galleryPreparing : t.galleryListen}
            </button>
          </li>
        ))}
      </ul>
      {preview ? (
        <VoiceNameField value={name} onChange={onName} showError={nameTouched} />
      ) : (
        <p className="muted small">{t.galleryPickFirst}</p>
      )}
      {error && <Notice tone="error">{error}</Notice>}
    </Screen>
  );
}

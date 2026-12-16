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
 * The three rounded model cards shown in a row above the presence animation
 * (change 65): speech-to-text (ear), language model / brain (brain, with the
 * provider mark beside the provider name when configured), and speech
 * synthesis (mouth). Each card is a real `<button>` whose trusted click opens
 * the host's list of models for that kind through `host-models`.
 */
import {h, setText} from './blocks/dom';
import {hasIcon, icon} from './blocks/icons';
import {t} from './i18n';
import type {BrainBadge, ModelCard, ModelCardKind} from './protocol';

interface CardSlots {
  btn: HTMLButtonElement;
  sub: HTMLSpanElement;
  subMark: HTMLSpanElement;
  subText: HTMLSpanElement;
  name: HTMLSpanElement;
  effort: HTMLSpanElement;
}

const CARD_ICONS: Record<ModelCardKind, string> = {
  stt: 'ear',
  brain: 'brain',
  tts: 'mouth',
};

export class ModelCardsBar {
  readonly el: HTMLElement;
  private cards: Record<ModelCardKind, CardSlots>;
  private actionsCard: CardSlots | null = null;
  private stt: ModelCard | null = null;
  private brain: BrainBadge | null = null;
  private tts: ModelCard | null = null;
  private loadingKind: ModelCardKind | null = null;

  constructor(private onPress: (kind: ModelCardKind) => void, onActions?: () => void) {
    this.el = h('nav', {class: 'stage-models', hidden: true});
    this.cards = {
      stt: this.buildCard('stt'),
      brain: this.buildCard('brain'),
      tts: this.buildCard('tts'),
    };
    this.el.append(this.cards.stt.btn, this.cards.brain.btn, this.cards.tts.btn);
    if (onActions) {
      this.actionsCard = this.buildActionsCard(onActions);
      this.el.append(this.actionsCard.btn);
    }
    this.render();
  }

  private buildActionsCard(onActions: () => void): CardSlots {
    const iconWrap = h('span', {class: 'stage-model-icon', 'aria-hidden': 'true'});
    const svg = icon('sparkle', 18);
    if (svg) iconWrap.append(svg);

    const subMark = h('span', {class: 'stage-model-mark', 'aria-hidden': 'true', hidden: true});
    const subText = h('span', {class: 'stage-model-sub-text'});
    const sub = h('span', {class: 'stage-model-sub'}, subMark, subText);

    const name = h('span', {class: 'stage-model-name', dir: 'auto'});
    const effort = h('span', {class: 'stage-model-effort', hidden: true});
    const titleRow = h('span', {class: 'stage-model-title-row'}, name, effort);

    const body = h('span', {class: 'stage-model-body'}, sub, titleRow);
    const btn = h('button', {
      type: 'button',
      class: 'stage-model-card',
      'data-kind': 'actions',
      'aria-haspopup': 'dialog',
      'aria-expanded': 'false',
    }, iconWrap, body);

    btn.addEventListener('click', (e) => {
      if (e.isTrusted) onActions();
    });

    return {btn, sub, subMark, subText, name, effort};
  }

  setActionsExpanded(open: boolean) {
    if (this.actionsCard) this.actionsCard.btn.setAttribute('aria-expanded', String(open));
  }

  focusActions() {
    this.actionsCard?.btn.focus();
  }

  private buildCard(kind: ModelCardKind): CardSlots {
    const iconWrap = h('span', {class: 'stage-model-icon', 'aria-hidden': 'true'});
    const svg = icon(CARD_ICONS[kind], 18);
    if (svg) iconWrap.append(svg);

    const subMark = h('span', {class: 'stage-model-mark', 'aria-hidden': 'true', hidden: true});
    const subText = h('span', {class: 'stage-model-sub-text'});
    const sub = h('span', {class: 'stage-model-sub'}, subMark, subText);

    const name = h('span', {class: 'stage-model-name', dir: 'auto'});
    const effort = h('span', {class: 'stage-model-effort', hidden: true});
    const titleRow = h('span', {class: 'stage-model-title-row'}, name, effort);

    const body = h('span', {class: 'stage-model-body'}, sub, titleRow);
    const btn = h('button', {
      type: 'button',
      class: 'stage-model-card',
      'data-kind': kind,
    }, iconWrap, body);

    btn.addEventListener('click', (e) => {
      if (e.isTrusted && this.loadingKind === null) this.onPress(kind);
    });

    return {btn, sub, subMark, subText, name, effort};
  }

  setModels(stt: ModelCard | null, tts: ModelCard | null) {
    this.stt = stt;
    this.tts = tts;
    this.render();
  }

  setBrain(brain: BrainBadge | null) {
    this.brain = brain;
    this.render();
  }

  setLoading(kind: ModelCardKind | null) {
    if (this.loadingKind === kind) return;
    this.loadingKind = kind;
    this.render();
  }

  reset() {
    this.stt = null;
    this.brain = null;
    this.tts = null;
    this.loadingKind = null;
    this.render();
  }

  refreshLocale() {
    this.render();
  }

  private render() {
    const s = t().models;
    this.el.setAttribute('aria-label', s.group);
    this.renderModelCard(this.cards.stt, s.stt, this.stt);
    this.renderBrainCard(this.cards.brain, s.brain, this.brain);
    this.renderModelCard(this.cards.tts, s.tts, this.tts);
    this.applyLoading(this.cards.stt, 'stt');
    this.applyLoading(this.cards.brain, 'brain');
    this.applyLoading(this.cards.tts, 'tts');
    if (this.actionsCard) {
      const a = t().actions;
      setText(this.actionsCard.subText, a.sub);
      setText(this.actionsCard.name, a.title);
      const label = `${a.title} · ${a.heading}`;
      this.actionsCard.btn.setAttribute('aria-label', label);
      this.actionsCard.btn.title = label;
    }
  }

  private renderModelCard(slot: CardSlots, roleLabel: string, model: ModelCard | null) {
    const s = t().models;
    slot.subMark.replaceChildren();
    slot.subMark.hidden = true;
    slot.effort.hidden = true;
    setText(slot.effort, '');

    if (!model) {
      slot.btn.dataset.state = 'missing';
      setText(slot.subText, roleLabel);
      setText(slot.name, s.notConfigured);
      const label = `${roleLabel} · ${s.notConfigured}`;
      slot.btn.setAttribute('aria-label', label);
      slot.btn.title = label;
      return;
    }

    if (model.installed) {
      delete slot.btn.dataset.state;
      setText(slot.subText, roleLabel);
      setText(slot.name, model.name);
      const label = `${roleLabel} · ${model.name}`;
      slot.btn.setAttribute('aria-label', label);
      slot.btn.title = label;
    } else {
      slot.btn.dataset.state = 'missing';
      setText(slot.subText, s.notInstalled);
      setText(slot.name, model.name);
      const label = `${roleLabel} · ${model.name} (${s.notInstalled})`;
      slot.btn.setAttribute('aria-label', label);
      slot.btn.title = label;
    }
  }

  private renderBrainCard(slot: CardSlots, roleLabel: string, brain: BrainBadge | null) {
    const s = t().models;
    slot.subMark.replaceChildren();

    if (!brain) {
      slot.btn.dataset.state = 'missing';
      slot.subMark.hidden = true;
      setText(slot.subText, roleLabel);
      setText(slot.name, s.notConfigured);
      slot.effort.hidden = true;
      setText(slot.effort, '');
      const label = `${roleLabel} · ${s.notConfigured}`;
      slot.btn.setAttribute('aria-label', label);
      slot.btn.title = label;
      return;
    }

    delete slot.btn.dataset.state;
    // Show the provider's own mark beside its name when the server names a
    // specific icon (marks in `marks.ts`, or `chip`/`endpoint`); skip duplicating
    // the generic `brain` line icon already drawn in the card's icon badge.
    const markSvg = brain.icon && brain.icon !== 'brain' && hasIcon(brain.icon) ? icon(brain.icon, 13) : null;
    if (markSvg) {
      slot.subMark.append(markSvg);
      slot.subMark.hidden = false;
    } else {
      slot.subMark.hidden = true;
    }

    const hasModel = brain.model.trim().length > 0;
    setText(slot.subText, roleLabel);
    setText(slot.name, hasModel ? brain.model : brain.name);

    const effort = brain.effort?.trim() ?? '';
    if (effort) {
      setText(slot.effort, effort);
      slot.effort.hidden = false;
    } else {
      setText(slot.effort, '');
      slot.effort.hidden = true;
    }

    const parts = [roleLabel, brain.name, brain.model, effort].filter(Boolean);
    const label = parts.join(' · ');
    slot.btn.setAttribute('aria-label', label);
    slot.btn.title = label;
  }

  private applyLoading(slot: CardSlots, kind: ModelCardKind) {
    if (this.loadingKind === kind) {
      slot.btn.dataset.loading = 'true';
      slot.btn.setAttribute('aria-busy', 'true');
      slot.btn.disabled = true;
      slot.subMark.hidden = true;
      setText(slot.subText, `${t().state.loading}…`);
    } else if (this.loadingKind !== null) {
      delete slot.btn.dataset.loading;
      slot.btn.removeAttribute('aria-busy');
      slot.btn.disabled = true;
    } else {
      delete slot.btn.dataset.loading;
      slot.btn.removeAttribute('aria-busy');
      slot.btn.disabled = false;
    }
  }
}

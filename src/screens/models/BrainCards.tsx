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

import {useEffect, useId, useRef, useState} from 'react';
import type {BrainCard, BrainCardModel, BrainCardProvider} from '../../lib/api';
import {formatBytes} from '../../lib/format';
import {BrainIcon} from '../../components/BrainIcon';
import {Icon, Spinner} from '../../components/Icon';
import {strings} from '../../i18n';

const t = strings.models;
const c = t.brainCards;

/** A switch asked from a card: the stage list's own (`chooseBrain`). */
export interface BrainPick {
  provider: string;
  model?: string | null;
  effort?: string | null;
}

const effortName = (level: string) => (strings.brain.effortLevels as Record<string, string>)[level] ?? level;

/** A card's title: the program's name, "On this computer", its name; "With an API key" for the shared card. */
function cardTitle(card: BrainCard): string {
  const [p, ...more] = card.providers;
  if (!p || more.length > 0) return c.withApiKey;
  if (p.title) return p.title;
  return p.access === 'this_computer' ? c.onThisComputer : p.name;
}

function accessLine(p: BrainCardProvider): string {
  switch (p.access) {
    case 'subscription':
      return c.accessSubscription(p.account ?? p.name);
    case 'api_key':
      return c.withApiKey;
    case 'this_computer':
      return c.accessThisComputer;
    case 'endpoint':
      return c.accessEndpoint;
  }
}

const modelInUse = (p: BrainCardProvider) => p.models.find((m) => m.current) ?? null;

/** Its line: how it is reached, then what it uses now or how many models it offers. */
function cardLine(card: BrainCard): string {
  const [p, ...more] = card.providers;
  if (!p) return '';
  if (more.length > 0) return card.providers.map((b) => b.name).join(' · ');
  const line = [accessLine(p)];
  if (card.current) {
    const m = modelInUse(p);
    line.push(m?.name || c.defaultModel);
    const v = m?.variants.find((x) => x.current);
    if (v) line.push(v.label);
    if (p.effort && m?.efforts.includes(p.effort)) line.push(c.effortAt(effortName(p.effort).toLowerCase()));
  } else if (p.access === 'subscription' && !p.modelsKnown) {
    line.push(c.modelsNotKnownYet);
  } else if (p.models.length > 0) {
    line.push(c.modelsCount(p.models.length));
  }
  return line.join(' · ');
}

const stateText = (p: BrainCardProvider) =>
  p.state === 'ready' ? t.brainState.ready : ((c.state as Record<string, string>)[p.state] ?? c.groupToSetUp);

/**
 * The assistant's providers as the stage's list of brains shows them: the
 * card in use first and unfolded on its models, every other provider a
 * folded card under "Ready to use" or "To set up", one card open at a time.
 * The cards, their order and their groups are the backend's
 * (`listBrainCards`); choosing a model switches through the stage list's own
 * switch. A provider to set up links to the assistant settings, where it is.
 */
export function BrainCards({
  cards,
  busy,
  onChoose,
  onOpenAssistantSettings,
}: {
  cards: BrainCard[];
  /** The switch asked, while it runs: its row shows a spinner. */
  busy: BrainPick | null;
  onChoose: (pick: BrainPick) => void;
  onOpenAssistantSettings: () => void;
}) {
  const id = useId();
  const inUse = cards.find((x) => x.current)?.id ?? null;
  /** Undefined: the card in use; null: every card folded. */
  const [open, setOpen] = useState<string | null | undefined>(undefined);
  const [revealed, setRevealed] = useState<ReadonlySet<string>>(new Set());
  const shown = open === undefined ? inUse : open;

  let section: boolean | null = null;
  const items = cards.map((card) => {
    // The group's title before its first card; none over the card in use.
    const heading = !card.current && section !== card.ready ? (card.ready ? c.groupReady : c.groupToSetUp) : null;
    if (!card.current) section = card.ready;
    const isOpen = shown === card.id;
    const body = `${id}-${card.id}`;
    const [first] = card.providers;
    return (
      <li key={card.id} className="brain-cards-item">
        {heading && <h3 className="brain-cards-group">{heading}</h3>}
        <section className="brain-card" data-current={card.current || undefined} data-open={isOpen || undefined}>
          <button
            type="button"
            className="brain-card-head"
            aria-expanded={isOpen}
            aria-controls={body}
            onClick={() => setOpen(isOpen ? null : card.id)}>
            <span className="brain-card-icon">
              {card.providers.length > 1 ? <Icon name="lock" size={18} /> : first && <BrainIcon name={first.icon} />}
            </span>
            <span className="brain-card-text">
              <span className="brain-card-title">{cardTitle(card)}</span>
              <span className="brain-card-line muted small">{cardLine(card)}</span>
            </span>
            {card.current ? (
              <span className="tag tag-accent">{t.brainState['in-use']}</span>
            ) : (
              first && (
                <span className="brain-card-state small" data-tone={card.ready ? 'ok' : 'warn'}>
                  {stateText(first)}
                </span>
              )
            )}
            <span className="brain-card-chevron">
              <Icon name="chevron" size={18} />
            </span>
          </button>
          {isOpen && (
            <div id={body} className="brain-card-body">
              {card.providers.length > 1 || !first ? (
                <KeyedProviders card={card} onOpenAssistantSettings={onOpenAssistantSettings} />
              ) : (
                <ProviderBody
                  provider={first}
                  revealed={revealed.has(card.id)}
                  onReveal={() => setRevealed((s) => new Set(s).add(card.id))}
                  busy={busy}
                  onChoose={(pick) => {
                    // The card chosen in becomes the one in use: it stays open.
                    setOpen(card.id);
                    onChoose(pick);
                  }}
                  onOpenAssistantSettings={onOpenAssistantSettings}
                />
              )}
            </div>
          )}
        </section>
      </li>
    );
  });
  return <ul className="brain-cards">{items}</ul>;
}

/** The providers reached with a key that have none yet: each its state, and where to give it. */
function KeyedProviders({card, onOpenAssistantSettings}: {card: BrainCard; onOpenAssistantSettings: () => void}) {
  return (
    <>
      <ul className="brain-card-members">
        {card.providers.map((p) => (
          <li key={p.provider} className="brain-card-member">
            <BrainIcon name={p.icon} />
            <span className="brain-card-member-name">{p.name}</span>
            <span className="brain-card-state small" data-tone="warn">
              {stateText(p)}
            </span>
          </li>
        ))}
      </ul>
      <SettingsLink onOpenAssistantSettings={onOpenAssistantSettings} />
    </>
  );
}

function SettingsLink({onOpenAssistantSettings}: {onOpenAssistantSettings: () => void}) {
  return (
    <div>
      <button type="button" className="button button-small" onClick={onOpenAssistantSettings}>
        <Icon name="assistant" size={16} />
        {t.llmManage}
      </button>
    </div>
  );
}

/** A row of a provider's card: one of its models, or null for the program's default model. */
type Row = BrainCardModel | null;

function ProviderBody({
  provider: p,
  revealed,
  onReveal,
  busy,
  onChoose,
  onOpenAssistantSettings,
}: {
  provider: BrainCardProvider;
  revealed: boolean;
  onReveal: () => void;
  busy: BrainPick | null;
  onChoose: (pick: BrainPick) => void;
  onOpenAssistantSettings: () => void;
}) {
  const id = useId();
  const ready = p.state === 'ready';
  // A provider to set up is set up in the assistant settings; a local
  // model still to install is chosen by its model, as on the stage.
  const toDo = !ready && p.access !== 'this_computer';
  const rows: Row[] = toDo ? [] : [...p.models];
  if (ready && p.modelId === '' && rows.length > 0) rows.unshift(null);
  if (ready && rows.length === 0) rows.push(null);
  const used = (m: Row) => p.current && (m === null ? p.modelId === '' : m.current);
  const hidden = revealed ? [] : rows.filter((m) => m !== null && m.earlier && !used(m));
  const visible = rows.filter((m) => !hidden.includes(m));
  const inUse = p.current ? modelInUse(p) : null;
  const working = busy !== null && busy.provider === p.provider;
  const models = useRef<HTMLDivElement>(null);
  const shownOlder = useRef(revealed);
  useEffect(() => {
    // "Show older" leaves with its click: the focus goes to the first row it revealed.
    if (revealed && !shownOlder.current) models.current?.querySelector<HTMLInputElement>('[data-earlier] input')?.focus();
    shownOlder.current = revealed;
  }, [revealed]);
  return (
    <>
      {visible.length > 0 && (
        <div ref={models} className="brain-card-models" role="radiogroup" aria-label={c.model}>
          {visible.map((m) => {
            const modelId = m?.id ?? null;
            const checked = used(m);
            const facts = [
              m?.diskBytes != null ? formatBytes(m.diskBytes, 1) : null,
              m?.unavailable ?? null,
            ].filter((x): x is string => !!x);
            return (
              <label
                key={modelId ?? ''}
                className="brain-model"
                data-checked={checked || undefined}
                data-earlier={m?.earlier || undefined}>
                <input
                  type="radio"
                  name={id}
                  checked={checked}
                  disabled={busy !== null || !!m?.unavailable}
                  onChange={() => onChoose({provider: p.provider, model: modelId})}
                />
                <span className="brain-model-text">
                  <span className="brain-model-name">{m?.name || c.defaultModel}</span>
                  {facts.length > 0 && <span className="muted small">{facts.join(' · ')}</span>}
                </span>
                {m?.recommended && <span className="tag tag-accent brain-model-badge">{c.recommended}</span>}
                {working && busy?.model === modelId && <Spinner size={14} />}
              </label>
            );
          })}
        </div>
      )}
      {hidden.length > 0 && (
        <button type="button" className="button button-ghost button-small brain-card-more" onClick={onReveal}>
          {c.showOlder(hidden.length)}
        </button>
      )}
      {inUse && inUse.variants.length > 1 && (
        <Choice
          label={c.variant}
          options={inUse.variants.map((v) => ({id: v.id, label: v.label, current: v.current}))}
          disabled={busy !== null}
          onPick={(v) => onChoose({provider: p.provider, model: v})}
        />
      )}
      {inUse && inUse.efforts.length > 1 && (
        <Choice
          label={c.effort}
          options={inUse.efforts.map((e) => ({id: e, label: effortName(e), current: e === p.effort}))}
          disabled={busy !== null}
          onPick={(e) => onChoose({provider: p.provider, model: p.modelId || null, effort: e})}
        />
      )}
      {!ready && (
        <>
          <p className="muted small">{stateText(p)}</p>
          <SettingsLink onOpenAssistantSettings={onOpenAssistantSettings} />
        </>
      )}
    </>
  );
}

/** A control of the model in use (its variant, its effort): one choice among a few, in order. */
function Choice({
  label,
  options,
  disabled,
  onPick,
}: {
  label: string;
  options: {id: string; label: string; current: boolean}[];
  disabled: boolean;
  onPick: (id: string) => void;
}) {
  const labelId = useId();
  return (
    <div className="brain-card-control">
      <span id={labelId} className="field-label">
        {label}
      </span>
      <div className="segmented" role="radiogroup" aria-labelledby={labelId}>
        {options.map((o) => (
          <button
            key={o.id}
            type="button"
            role="radio"
            aria-checked={o.current}
            disabled={disabled}
            className={o.current ? 'segment is-selected' : 'segment'}
            onClick={() => {
              if (!o.current) onPick(o.id);
            }}>
            {o.label}
          </button>
        ))}
      </div>
    </div>
  );
}

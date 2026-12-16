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

import {Fragment, useEffect, useId, useState, type FormEvent, type ReactNode} from 'react';
import type {
  SettingActionResult,
  SettingConfirm,
  SettingEntry,
  SettingOption,
  SettingValue,
  SettingsSection,
} from '../../lib/api';
import {getAssistantProviders, type ProviderSettings} from '../../lib/api';
import {PrivacyBlock} from '../assistant/BrainSetup';
import {errorMessage} from '../../lib/format';
import {ConfirmModal} from '../../components/ConfirmModal';
import {hasIcon, Icon, Spinner, type IconName} from '../../components/Icon';
import {Notice} from '../../components/Notice';
import {VoiceHintCard} from '../../components/VoiceHintCard';
import {locale, strings} from '../../i18n';
import {useSettings} from './SettingsContext';
import {confirmText, entryHelp, entryLabel, optionHint, optionLabel, reasonText, sectionLabel} from './settingText';
import './settings.css';

const u = strings.settingsUi;

/** A control the generic one cannot be: drawn for its key instead. */
export type CustomRenderer = (entry: SettingEntry, change: (v: SettingValue) => Promise<boolean>, disabled: boolean) => ReactNode;

/** `null` cannot be a `<select>` value. */
const NULL = '\u0000null';
const toSelect = (v: string | null) => (v === null ? NULL : v);

/** A change on its way, asked first. */
interface Pending {
  confirm: SettingConfirm;
  subject: string;
  value: SettingValue;
}

/**
 * One setting, drawn from its descriptor: a switch, a select or segmented
 * choice, a number, a text, a list of texts, a secret, an action button.
 * Disabled with the reason when it cannot change now; asks first when the
 * document says so; shows the backend's refusal under it.
 */
export function SettingControl({entry, renderers}: {entry: SettingEntry; renderers?: Record<string, CustomRenderer>}) {
  const {patch, run} = useSettings();
  const id = useId();
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [pending, setPending] = useState<Pending | null>(null);
  const [action, setAction] = useState<SettingActionResult | null>(null);
  const label = entryLabel(entry);
  const help = entryHelp(entry);
  const d = entry.descriptor;
  const disabled = !entry.writable || busy;

  // A result is about the state it was run in.
  useEffect(() => setAction(null), [entry.writable]);

  const change = (value: SettingValue): Promise<boolean> => {
    setBusy(true);
    setError(null);
    return patch({[entry.key]: value})
      .then((r) => {
        if (r.applied) return true;
        const mine = r.results[entry.key];
        setError(mine?.message ?? u.changeFailed);
        return false;
      })
      .catch((e) => {
        setError(errorMessage(e));
        return false;
      })
      .finally(() => setBusy(false));
  };

  const ask = (value: SettingValue, confirm: SettingConfirm | null, subject: string) => {
    if (confirm) setPending({confirm, value, subject});
    else void change(value);
  };

  const runAction = () => {
    setBusy(true);
    setError(null);
    setAction(null);
    run(entry.key)
      .then(setAction)
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setBusy(false));
  };

  const custom = renderers?.[entry.key];
  let control: ReactNode;
  if (custom) {
    control = custom(entry, change, disabled);
  } else {
    switch (d.type) {
      case 'boolean': {
        const on = entry.value === true;
        control = (
          <div className="setting-switch-row">
            <button
              type="button"
              role="switch"
              aria-checked={on}
              aria-labelledby={`${id}-label`}
              aria-describedby={help ? `${id}-help` : undefined}
              className="switch"
              disabled={disabled}
              onClick={() => ask(!on, on ? null : entry.confirm, label)}>
              <span className="switch-thumb" />
            </button>
            <span id={`${id}-label`} className="setting-switch-label">
              {label}
            </span>
            {busy && <Spinner size={14} />}
          </div>
        );
        break;
      }
      case 'enum': {
        const current = (entry.value as string | null) ?? null;
        const pick = (o: SettingOption) => {
          if (o.value === current || o.disabled) return;
          ask(o.value, o.confirm, optionLabel(entry, o));
        };
        if (d.style === 'segmented') {
          control = (
            <div className="segmented" role="radiogroup" aria-labelledby={`${id}-label`}>
              {d.options.map((o) => {
                const hint = optionHint(o);
                return (
                  <button
                    key={toSelect(o.value)}
                    type="button"
                    role="radio"
                    aria-checked={o.value === current}
                    className={o.value === current ? 'segment is-selected' : 'segment'}
                    disabled={disabled || o.disabled}
                    title={o.reason ? reasonText(o.reason) : (hint ?? undefined)}
                    onClick={() => pick(o)}>
                    {optionLabel(entry, o)}
                    {hint && <span className="muted small">{hint}</span>}
                  </button>
                );
              })}
            </div>
          );
        } else {
          const groups: [string | null, SettingOption[]][] = [];
          for (const o of d.options) {
            const last = groups[groups.length - 1];
            if (last && last[0] === o.group) last[1].push(o);
            else groups.push([o.group, [o]]);
          }
          const text = (o: SettingOption) => {
            const hint = o.disabled && o.reason ? reasonText(o.reason) : optionHint(o);
            return hint ? `${optionLabel(entry, o)} — ${hint}` : optionLabel(entry, o);
          };
          const known = d.options.some((o) => o.value === current);
          control = (
            <select
              id={id}
              className="setting-select"
              value={known ? toSelect(current) : ''}
              disabled={disabled}
              aria-describedby={help ? `${id}-help` : undefined}
              onChange={(ev) => {
                const o = d.options.find((x) => toSelect(x.value) === ev.target.value);
                if (o) pick(o);
              }}>
              {!known && <option value="" disabled />}
              {groups.map(([group, opts], i) =>
                group === null ? (
                  opts.map((o) => (
                    <option key={toSelect(o.value)} value={toSelect(o.value)} disabled={o.disabled}>
                      {text(o)}
                    </option>
                  ))
                ) : (
                  <optgroup key={`${group}-${i}`} label={group}>
                    {opts.map((o) => (
                      <option key={toSelect(o.value)} value={toSelect(o.value)} disabled={o.disabled}>
                        {text(o)}
                      </option>
                    ))}
                  </optgroup>
                ),
              )}
            </select>
          );
        }
        break;
      }
      case 'integer':
      case 'number':
        control = (
          <TextForm
            id={id}
            type="number"
            value={String(entry.value ?? '')}
            disabled={disabled}
            inputProps={{min: d.min, max: d.max, step: d.step}}
            valid={(v) => {
              const n = Number(v);
              return v.trim() !== '' && Number.isFinite(n) && n >= d.min && n <= d.max && (d.type === 'number' || Number.isInteger(n));
            }}
            onSave={(v) => change(Number(v))}
          />
        );
        break;
      case 'string': {
        const valid = (v: string) => {
          if (!d.pattern || v.trim() === '') return true;
          try {
            return new RegExp(d.pattern, 'u').test(v.trim());
          } catch {
            return true;
          }
        };
        control =
          d.suggestions.length > 0 ? (
            <ChoiceOrText
              id={id}
              entry={entry}
              options={d.suggestions}
              value={String(entry.value ?? '')}
              disabled={disabled}
              placeholder={d.placeholder ?? undefined}
              maxLength={d.maxLength}
              valid={valid}
              onSave={(v) => change(v)}
            />
          ) : (
            <TextForm
              id={id}
              type="text"
              value={String(entry.value ?? '')}
              disabled={disabled}
              placeholder={d.placeholder ?? undefined}
              inputProps={{maxLength: d.maxLength}}
              valid={valid}
              onSave={(v) => change(v)}
            />
          );
        break;
      }
      case 'string-list':
        control = (
          <ListEditor
            id={id}
            items={Array.isArray(entry.value) ? entry.value : []}
            maxItems={d.maxItems}
            maxLength={d.maxLength}
            disabled={disabled}
            onChange={(items) => change(items)}
          />
        );
        break;
      case 'secret':
        control = (
          <SecretField
            id={id}
            set={d.set}
            hint={d.hint}
            disabled={disabled}
            onSave={(v) => change(v)}
            onClear={() => ask(null, entry.confirm, label)}
          />
        );
        break;
      case 'info':
        control = entry.key.endsWith('.privacy') ? <ProviderInformation entry={entry} /> : null;
        break;
      case 'action':
        control = (
          <div className="stack">
            <div>
              <button
                type="button"
                className="button button-small"
                disabled={disabled}
                onClick={() => (entry.confirm ? setPending({confirm: entry.confirm, value: null, subject: label}) : runAction())}>
                {busy && <Spinner size={14} />}
                {label}
              </button>
            </div>
            {action && (
              <Notice tone={action.ok ? 'success' : 'error'}>{action.message}</Notice>
            )}
          </div>
        );
        break;
    }
  }

  const showLabel = d.type !== 'boolean' && d.type !== 'action' && !custom;
  // Information is never "not writable": there is nothing to write.
  const showReason = d.type !== 'info';
  return (
    <div className="field setting" data-key={entry.key}>
      {showLabel && (
        <label id={`${id}-label`} htmlFor={id} className="field-label">
          {label}
        </label>
      )}
      {control}
      {help && (
        <details className="setting-help">
          <summary>{u.details}<span className="visually-hidden">: {label}</span></summary>
          <p id={`${id}-help`} className="field-hint">{help}</p>
        </details>
      )}
      {showReason && !entry.writable && entry.reason && d.type !== 'action' && (
        <p className="field-hint setting-reason">{u.notNow(reasonText(entry.reason, entry.key))}</p>
      )}
      {!entry.writable && entry.reason && d.type === 'action' && (
        <p className="field-hint setting-reason">{reasonText(entry.reason, entry.key)}</p>
      )}
      {error && <p className="field-error">{error}</p>}
      {pending && (
        <ConfirmModal
          {...(() => {
            const t = confirmText(pending.confirm, pending.subject);
            return {title: t.title, confirmLabel: t.label, danger: t.danger};
          })()}
          onConfirm={() => {
            const p = pending;
            setPending(null);
            if (d.type === 'action') runAction();
            else void change(p.value);
          }}
          onCancel={() => setPending(null)}>
          {confirmText(pending.confirm, pending.subject).body}
        </ConfirmModal>
      )}
    </div>
  );
}

/** The rail also needs the translated privacy facts used by provider setup. */
function ProviderInformation({entry}: {entry: SettingEntry}) {
  const {doc} = useSettings();
  const [provider, setProvider] = useState<ProviderSettings | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [retry, setRetry] = useState(0);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!open) return;
    let live = true;
    setError(null);
    getAssistantProviders().then((result) => {
      if (live) setProvider(result.providers.find((p) => entry.key === `assistant.${p.kind}.privacy`) ?? null);
    }).catch((e) => {if (live) setError(errorMessage(e));});
    return () => {live = false;};
  }, [entry.key, doc?.revision, retry, open]);
  return <details className="setting-help" onToggle={(e) => setOpen(e.currentTarget.open)}>
    <summary>{u.details}</summary>
    {error ? <Notice tone="error" action={<button className="button" onClick={() => setRetry((n) => n + 1)}>{strings.common.retry}</button>}>{error}</Notice>
      : provider ? <PrivacyBlock provider={provider} /> : <Spinner />}
  </details>;
}

/** `null` cannot be an option of the list: "Other id…". */
const OTHER = '\u0000other';

/**
 * A value chosen from a list of named options (a model list: names, versions
 * and notes), with "Other id…" to type any value the rules allow. A current
 * value outside the list is shown as is.
 */
function ChoiceOrText({
  id,
  entry,
  options,
  value,
  disabled,
  placeholder,
  maxLength,
  valid,
  onSave,
}: {
  id: string;
  entry: SettingEntry;
  options: SettingOption[];
  value: string;
  disabled: boolean;
  placeholder?: string;
  maxLength: number;
  valid: (v: string) => boolean;
  onSave: (v: string) => Promise<boolean>;
}) {
  const [typing, setTyping] = useState(false);
  const b = strings.brain;
  if (typing) {
    return (
      <div className="stack">
        <TextForm
          id={id}
          type="text"
          value={value}
          disabled={disabled}
          placeholder={placeholder}
          inputProps={{maxLength}}
          valid={valid}
          onSave={(v) => onSave(v).then((ok) => {
            if (ok) setTyping(false);
            return ok;
          })}
        />
        <div>
          <button type="button" className="button button-small button-ghost" onClick={() => setTyping(false)}>
            {b.modelBackToList}
          </button>
        </div>
      </div>
    );
  }
  const known = options.some((o) => o.value === value);
  const text = (o: SettingOption) => {
    const hint = optionHint(o);
    return hint ? `${optionLabel(entry, o)} — ${hint}` : optionLabel(entry, o);
  };
  return (
    <select
      id={id}
      className="setting-select"
      value={value}
      disabled={disabled}
      onChange={(ev) => {
        const v = ev.target.value;
        if (v === OTHER) setTyping(true);
        else if (v !== value) void onSave(v);
      }}>
      {value === '' && (
        <option value="" disabled>
          {b.modelChoose}
        </option>
      )}
      {!known && value !== '' && <option value={value}>{value}</option>}
      {options.map((o) => (
        <option key={o.value ?? ''} value={o.value ?? ''} disabled={o.disabled} title={o.value ?? undefined}>
          {text(o)}
        </option>
      ))}
      <option value={OTHER}>{b.modelOther}</option>
    </select>
  );
}

/** A text or number, saved on Enter or with the button once changed. */
function TextForm({
  id,
  type,
  value,
  disabled,
  placeholder,
  inputProps,
  valid,
  onSave,
}: {
  id: string;
  type: 'text' | 'number';
  value: string;
  disabled: boolean;
  placeholder?: string;
  inputProps?: Record<string, number>;
  valid: (v: string) => boolean;
  onSave: (v: string) => Promise<boolean>;
}) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const changed = draft.trim() !== value.trim();
  const ok = valid(draft);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (changed && ok) void onSave(type === 'text' ? draft.trim() : draft);
  };
  return (
    <form className="key-row" onSubmit={submit}>
      <input
        id={id}
        className="input"
        type={type}
        value={draft}
        disabled={disabled}
        placeholder={placeholder}
        spellCheck={false}
        autoComplete="off"
        aria-invalid={!ok}
        onChange={(e) => setDraft(e.target.value)}
        {...inputProps}
      />
      <button type="submit" className="button button-small" disabled={disabled || !changed || !ok}>
        {u.save}
      </button>
    </form>
  );
}

/** A short list of texts: chips with a remove button, and a field to add one. */
function ListEditor({
  id,
  items,
  maxItems,
  maxLength,
  disabled,
  onChange,
}: {
  id: string;
  items: string[];
  maxItems: number;
  maxLength: number;
  disabled: boolean;
  onChange: (items: string[]) => Promise<boolean>;
}) {
  const [draft, setDraft] = useState('');
  const add = (e: FormEvent) => {
    e.preventDefault();
    const v = draft.trim();
    if (!v || items.includes(v)) return;
    void onChange([...items, v]).then((ok) => {
      if (ok) setDraft('');
    });
  };
  return (
    <div className="stack">
      {items.length > 0 && (
        <ul className="setting-chips">
          {items.map((item) => (
            <li key={item} className="setting-chip">
              <span>{item}</span>
              <button
                type="button"
                className="button button-ghost button-icon"
                disabled={disabled}
                aria-label={`${u.remove}: ${item}`}
                title={u.remove}
                onClick={() => void onChange(items.filter((x) => x !== item))}>
                <Icon name="close" size={14} />
              </button>
            </li>
          ))}
        </ul>
      )}
      {items.length < maxItems && (
        <form className="key-row" onSubmit={add}>
          <input
            id={id}
            className="input"
            value={draft}
            maxLength={maxLength}
            disabled={disabled}
            spellCheck={false}
            autoComplete="off"
            onChange={(e) => setDraft(e.target.value)}
          />
          <button type="submit" className="button button-small" disabled={disabled || !draft.trim()}>
            {u.add}
          </button>
        </form>
      )}
    </div>
  );
}

/** A secret: never shown, only whether one is saved (masked); replace or remove it. */
function SecretField({
  id,
  set,
  hint,
  disabled,
  onSave,
  onClear,
}: {
  id: string;
  set: boolean;
  hint: string | null;
  disabled: boolean;
  onSave: (v: string) => Promise<boolean>;
  onClear: () => void;
}) {
  const [replacing, setReplacing] = useState(false);
  const [draft, setDraft] = useState('');
  // Never keep a typed secret once saved or abandoned.
  useEffect(() => {
    setDraft('');
    setReplacing(false);
  }, [set, hint]);
  if (set && !replacing) {
    return (
      <div className="key-row">
        <span className="key-hint tabular">
          <Icon name="check" size={14} />
          {strings.brain.apiKeySaved(hint ?? '••••')}
        </span>
        <span className="spacer" />
        <button type="button" className="button button-small" disabled={disabled} onClick={() => setReplacing(true)}>
          {strings.brain.apiKeyReplace}
        </button>
        <button type="button" className="button button-small button-ghost" disabled={disabled} onClick={onClear}>
          {strings.brain.apiKeyClear}
        </button>
      </div>
    );
  }
  return (
    <form
      className="key-row"
      onSubmit={(e) => {
        e.preventDefault();
        if (draft.trim()) void onSave(draft.trim());
      }}>
      <input
        id={id}
        className="input"
        type="password"
        value={draft}
        disabled={disabled}
        autoComplete="off"
        spellCheck={false}
        onChange={(e) => setDraft(e.target.value)}
      />
      <button type="submit" className="button button-small" disabled={disabled || !draft.trim()}>
        {u.save}
      </button>
      {replacing && (
        <button
          type="button"
          className="button button-small button-ghost"
          onClick={() => {
            setDraft('');
            setReplacing(false);
          }}>
          {strings.common.cancel}
        </button>
      )}
    </form>
  );
}

/**
 * Several settings drawn as one block (a generated family such as
 * `assistant.voiceFor.<lang>`): `matches` claims the keys, `render` gets
 * them all, in the document's order, at the place of the first one.
 */
export interface FamilyRenderer {
  matches: (key: string) => boolean;
  render: (entries: SettingEntry[]) => ReactNode;
}

/** The section icons the document may name (`Section.icon`). */
const isIcon = (name: string | undefined): name is IconName => name !== undefined && hasIcon(name);

/** A section of the document: its heading and its settings. */
export function SettingsSectionView({
  section,
  renderers,
  families,
  only,
  headingLevel = 2,
}: {
  section: SettingsSection;
  renderers?: Record<string, CustomRenderer>;
  families?: FamilyRenderer[];
  /** Keys to show, in this order; all by default. */
  only?: string[];
  headingLevel?: 2 | 3;
}) {
  const id = useId();
  const entries = only
    ? only.map((k) => section.settings.find((e) => e.key === k)).filter((e): e is SettingEntry => e !== undefined)
    : section.settings;
  const Heading = headingLevel === 2 ? 'h2' : 'h3';
  const drawn = new Set<FamilyRenderer>();
  return (
    <section className="models-section settings-section" data-section={section.id} aria-labelledby={`${id}-title`}>
      <Heading id={`${id}-title`} className="section-title">
        {isIcon(section.icon) && <Icon name={section.icon} size={20} />}
        {sectionLabel(section)}
      </Heading>
      {entries.map((e) => {
        const family = families?.find((f) => f.matches(e.key));
        if (!family) return <SettingControl key={e.key} entry={e} renderers={renderers} />;
        if (drawn.has(family)) return null;
        drawn.add(family);
        return <Fragment key={e.key}>{family.render(entries.filter((x) => family.matches(x.key)))}</Fragment>;
      })}
    </section>
  );
}

/** Search includes advanced controls and uses translated labels, never secret values. */
export function SettingsBrowser({renderers, families, focusSection, renderSection}: {
  renderers?: Record<string, CustomRenderer>;
  families?: FamilyRenderer[];
  focusSection?: {id: string; n: number} | null;
  renderSection?: (section: SettingsSection) => ReactNode;
}) {
  const {doc, error, reload} = useSettings();
  const [selected, setSelected] = useState('assistant');
  const [query, setQuery] = useState('');
  const [advanced, setAdvanced] = useState(false);
  const id = useId();
  useEffect(() => {
    if (!focusSection || !doc) return;
    const section = doc.sections.find((s) => s.id === focusSection.id);
    if (!section) return;
    setQuery('');
    setSelected(section.group && section.group in u.groups ? section.group : 'advanced');
    setAdvanced(true);
    const frame = requestAnimationFrame(() => {
      const target = document.getElementById(id)?.querySelector<HTMLElement>(`[data-section="${CSS.escape(section.id)}"]`);
      if (!target) return;
      let parent = target.parentElement;
      while (parent) {
        if (parent instanceof HTMLDetailsElement) parent.open = true;
        parent = parent.parentElement;
      }
      target.scrollIntoView({block: 'nearest'});
      target.querySelector<HTMLElement>('input, select, button, summary')?.focus({preventScroll: true});
    });
    return () => cancelAnimationFrame(frame);
  }, [focusSection, doc, id]);
  if (!doc) return error ? <Notice tone="error" action={<button className="button" onClick={reload}>{strings.common.retry}</button>}>{error}</Notice> : <Spinner />;
  const fold = (text: string) => text.normalize('NFKD').replace(/\p{M}/gu, '').toLocaleLowerCase(locale);
  const term = fold(query.trim());
  const groupKeys = Object.keys(u.groups) as (keyof typeof u.groups)[];
  const groupOf = (s: SettingsSection) => groupKeys.find((g) => g === s.group) ?? 'advanced';
  const sections = doc.sections.filter((s) => term || groupOf(s) === selected).map((s) => ({
    ...s,
    settings: term ? s.settings.filter((e) => fold(entryLabel(e)).includes(term) || fold(sectionLabel(s)).includes(term)) : s.settings,
  })).filter((s) => s.settings.length > 0);
  const draw = (s: SettingsSection) => {
    const content = !term && renderSection ? renderSection(s) : <SettingsSectionView section={s} renderers={renderers} families={term ? undefined : families} />;
    return <Fragment key={s.id}>{!term && !renderSection && groupOf(s) === 'connections'
      ? <details className="settings-provider"><summary>{sectionLabel(s)}</summary>{content}</details>
      : content}</Fragment>;
  };
  const common = sections.filter((s) => term || !s.advanced).map((s) => ({...s,
    settings: term ? s.settings : s.settings.filter((e) => !s.advancedKeys?.includes(e.key)),
  })).filter((s) => s.settings.length > 0);
  const extra = term ? [] : sections.map((s) => ({...s,
    settings: s.advanced ? s.settings : s.settings.filter((e) => s.advancedKeys?.includes(e.key)),
  })).filter((s) => s.settings.length > 0);
  return (
    <div className="settings-browser" id={id}>
      <VoiceHintCard text={u.voiceHint} />
      <label className="settings-search field">
        <span className="field-label">{u.search}</span>
        <input type="search" className="input" value={query} onChange={(e) => setQuery(e.target.value)} />
      </label>
      <div className="settings-layout">
        <nav className="settings-nav" aria-label={strings.uiLanguage.settingsTitle}>
          {groupKeys.map((g) => <button key={g} type="button" className="button button-ghost" aria-current={!term && selected === g ? 'page' : undefined}
            onClick={() => {setSelected(g); setQuery(''); setAdvanced(false);}}>{u.groups[g]}</button>)}
        </nav>
        <div className="settings-content">
          {term && <p role="status" className="muted">{sections.length ? u.searchResults : u.noResults}</p>}
          {common.map(draw)}
          {extra.length > 0 && <details className="settings-advanced" open={advanced} onToggle={(e) => setAdvanced(e.currentTarget.open)}>
            <summary>{u.advanced}</summary>
            {extra.map(draw)}
          </details>}
        </div>
      </div>
    </div>
  );
}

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
 * Input, form and the settings section. A field shows the value the
 * server sends: the DOM value is replaced only when the prop itself
 * changes (a value said aloud fills the field at once, over what was typed
 * before), never in the middle of a keystroke burst.
 */
import {settingTexts} from '../../../src/screens/settings/settingText';
import {stringsFor, pickLocale} from '../../../src/i18n';
import {t} from '../i18n';
import type {
  FormField,
  FormNode,
  InputNode,
  InputOption,
  InputProps,
  InputValue,
  SettingEntry,
  SettingOption,
  SettingsNode,
} from '../protocol';
import {currentMark} from './actions';
import {Keyed, arr, domId, h, num, oneOf, setAttr, setText, show, str, strs} from './dom';
import type {Block, BlockContext} from './types';

const optionsOf = (v: unknown): InputOption[] =>
  arr<InputOption>(v)
    .filter((o) => typeof o?.id === 'string')
    .map((o) => ({
      id: o.id,
      label: str(o.label, o.id),
      disabled: !!o.disabled,
      description: str(o.description) || undefined,
      badge: str(o.badge) || undefined,
      current: o.current === true || o.current === 'assistant' || o.current === 'default' ? o.current : undefined,
    }));

const KINDS = ['text', 'number', 'select', 'toggle', 'slider', 'radio', 'steps'] as const;

/** A server value waits this long after the user's last keystroke. */
const TYPING_MS = 600;

/** One control of any kind. `onCommit` fires when the user settles a value. */
export class Field {
  readonly el: HTMLElement;
  private label = h('label', {class: 'b-field-label', id: domId('label')});
  private controlId = domId('control');
  private help = h('span', {class: 'b-field-help', id: domId('help')});
  private control!: HTMLElement;
  private output = h('output', {class: 'b-field-output'});
  /** `radio` and `steps`: the options, the id chosen, and the ids offered
   *  now when the field follows another (`null`: all of them). */
  private opts: InputOption[] = [];
  private choice = '';
  private scope: string[] | null = null;
  private followSig = '';
  private stepsEl: HTMLElement | null = null;
  private stepsLabels = h('div', {class: 'b-steps-labels', 'aria-hidden': 'true'});
  private stepsHint = h('p', {class: 'b-steps-hint', id: domId('hint')});
  private stepsArrows: HTMLButtonElement[] = [];
  private kind: InputProps['kind'] | null = null;
  private lastProp: unknown = Symbol('none');
  private lastOptions = '';
  private toggleOn = false;
  private row = h('span', {class: 'b-field-row'});
  /** When the user last typed in the control. */
  private lastKey = -Infinity;
  /** The Paste button of a text field that has one. */
  private pasteBtn: HTMLButtonElement | null = null;
  /** What the Paste button does (set by the form that holds the field). */
  onPaste?: () => void;

  constructor(
    props: InputProps,
    private onCommit: (v: InputValue) => void,
    private onInput?: () => void,
  ) {
    this.el = h('div', {class: 'b-field'}, this.label, this.row, this.help);
    this.update(props);
  }

  get value(): InputValue {
    const c = this.control;
    switch (this.kind) {
      case 'number':
      case 'slider': {
        const n = Number((c as HTMLInputElement).value);
        return Number.isFinite(n) ? n : 0;
      }
      case 'toggle':
        return this.toggleOn;
      case 'radio':
      case 'steps':
        return this.choice;
      default:
        return (c as HTMLInputElement | HTMLSelectElement).value;
    }
  }

  /** The options shown now: those the followed field's value offers. */
  private shown(): InputOption[] {
    const scope = this.scope;
    return scope ? this.opts.filter((o) => scope.includes(o.id)) : this.opts;
  }

  /** Whether the field has something to choose now (a `steps` field needs
   *  two levels; a following field, an entry for the followed value). */
  get offered(): boolean {
    if (this.kind === 'steps') return this.shown().length > 1;
    if (this.kind === 'radio') return this.shown().length > 0;
    return true;
  }

  /**
   * The followed field's value changed (`sig` names it and its entry):
   * the options it offers and the one shown chosen replace the choice
   * made for the value before.
   */
  follow(sig: string, ids: string[], value: string | undefined) {
    if (sig === this.followSig) return;
    this.followSig = sig;
    this.scope = ids;
    const shown = this.shown();
    if (value !== undefined && shown.some((o) => o.id === value)) this.choice = value;
    else if (!shown.some((o) => o.id === this.choice)) this.choice = shown[0]?.id ?? '';
    this.paintChoice();
  }

  focus() {
    this.control.focus();
  }

  /** Puts `v` in a text field as if typed: the server's value does not
   *  replace it (its prop did not change); nothing is submitted. */
  fill(v: string) {
    const c = this.control;
    if (!(c instanceof HTMLInputElement) || c.type !== 'text') return;
    c.value = v;
    this.lastKey = performance.now();
    c.focus();
    c.dispatchEvent(new Event('input', {bubbles: true}));
  }

  /** Shows, relabels or removes the Paste button (text fields only). */
  private paintPaste(label: string | undefined) {
    const want = this.kind === 'text' && !!label;
    if (!want) {
      this.pasteBtn?.remove();
      this.pasteBtn = null;
      return;
    }
    if (!this.pasteBtn || this.pasteBtn.parentElement !== this.row) {
      const b = h('button', {type: 'button', class: 'btn btn-paste'});
      b.addEventListener('click', () => this.onPaste?.());
      this.pasteBtn = b;
      this.row.append(b);
    }
    setText(this.pasteBtn, label ?? '');
  }

  private build(kind: InputProps['kind']) {
    this.kind = kind;
    this.row.replaceChildren();
    this.lastProp = Symbol('none');
    this.lastOptions = '';
    if (kind === 'toggle') {
      const b = h('button', {type: 'button', role: 'switch', class: 'b-switch'}, h('span', {class: 'b-switch-knob'}));
      b.addEventListener('click', () => {
        this.toggleOn = !this.toggleOn;
        this.paintToggle();
        this.onCommit(this.toggleOn);
      });
      this.control = b;
      this.el.classList.add('b-field-toggle');
      this.row.append(b);
      this.link();
      return;
    }
    if (kind === 'select') {
      const s = h('select', {class: 'b-select'});
      s.addEventListener('change', () => this.onCommit(this.value));
      this.control = s;
      this.row.append(s);
      this.link();
      return;
    }
    if (kind === 'radio') {
      // Native radio buttons: one tab stop, the arrow keys move the
      // choice (mirrored by the browser in right-to-left).
      const g = h('div', {class: 'b-radio', role: 'radiogroup'});
      g.addEventListener('change', (e) => {
        const t = e.target;
        if (!(t instanceof HTMLInputElement) || !t.checked) return;
        this.choice = t.value;
        this.paintChoice();
        this.onCommit(this.choice);
      });
      this.control = g;
      this.row.append(g);
      this.link();
      return;
    }
    if (kind === 'steps') {
      this.buildSteps();
      this.link();
      return;
    }
    const i = h('input', {class: kind === 'slider' ? 'b-slider' : 'b-input'});
    i.type = kind === 'slider' ? 'range' : kind === 'number' ? 'number' : 'text';
    if (kind === 'number') i.inputMode = 'decimal';
    i.addEventListener('change', () => this.onCommit(this.value));
    i.addEventListener('input', () => {
      this.lastKey = performance.now();
      if (kind === 'slider') setText(this.output, String(this.value));
      this.onInput?.();
    });
    this.control = i;
    this.row.append(i);
    if (kind === 'slider') this.row.append(this.output);
    this.link();
  }

  /**
   * A small ordered set of levels as one control: `role="slider"`, whose
   * value is a position on an ordered scale (a radio group would give the
   * levels no order and one stop per level to the reading). One tab stop;
   * Left/Right (mirrored in right-to-left), Up/Down, Home and End move it;
   * a click on a stop or a label, or a drag along the track, too. The
   * arrows at both ends are for the pointer only (the keys do the same).
   */
  private buildSteps() {
    const track = h('div', {class: 'b-steps-track', role: 'slider', tabindex: '0', 'aria-valuemin': '0'});
    const arrow = (by: number) => {
      const b = h('button', {type: 'button', class: `b-steps-arrow ${by < 0 ? 'is-prev' : 'is-next'}`, tabindex: '-1', 'aria-hidden': 'true'});
      b.addEventListener('click', () => this.stepBy(by));
      return b;
    };
    this.stepsArrows = [arrow(-1), arrow(1)];
    const rtl = () => getComputedStyle(track).direction === 'rtl';
    track.addEventListener('keydown', (e) => {
      const last = this.shown().length - 1;
      const at = this.stepIndex();
      const to =
        e.key === 'ArrowRight' ? at + (rtl() ? -1 : 1)
        : e.key === 'ArrowLeft' ? at + (rtl() ? 1 : -1)
        : e.key === 'ArrowUp' ? at + 1
        : e.key === 'ArrowDown' ? at - 1
        : e.key === 'Home' ? 0
        : e.key === 'End' ? last
        : null;
      if (to === null) return;
      e.preventDefault();
      this.stepTo(to, true);
    });
    // A drag shows each level it passes and settles on release, so that
    // a host acting on the change acts once.
    let dragging = false;
    let before = '';
    const under = (e: PointerEvent) => {
      const r = track.getBoundingClientRect();
      const n = this.shown().length;
      if (r.width <= 0 || n === 0) return 0;
      const x = (e.clientX - r.left) / r.width;
      return Math.floor((rtl() ? 1 - x : x) * n);
    };
    track.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      dragging = true;
      before = this.choice;
      track.setPointerCapture?.(e.pointerId);
      this.stepTo(under(e), false);
    });
    track.addEventListener('pointermove', (e) => {
      if (dragging) this.stepTo(under(e), false);
    });
    const settle = () => {
      if (!dragging) return;
      dragging = false;
      if (this.choice !== before) this.onCommit(this.choice);
    };
    track.addEventListener('pointerup', settle);
    track.addEventListener('pointercancel', settle);
    this.stepsLabels.addEventListener('click', (e) => {
      const i = Number((e.target as HTMLElement).dataset?.i);
      if (Number.isInteger(i)) this.stepTo(i, true);
    });
    this.control = track;
    this.stepsEl = h('div', {class: 'b-steps'}, this.stepsArrows[0], track, this.stepsArrows[1], this.stepsLabels, this.stepsHint);
    this.row.append(this.stepsEl);
  }

  private stepIndex(): number {
    return Math.max(0, this.shown().findIndex((o) => o.id === this.choice));
  }

  private stepBy(by: number) {
    this.stepTo(this.stepIndex() + by, true);
  }

  private stepTo(i: number, commit: boolean) {
    const shown = this.shown();
    const to = shown[Math.min(shown.length - 1, Math.max(0, i))];
    if (!to || to.id === this.choice) return;
    this.choice = to.id;
    this.paintChoice();
    if (commit) this.onCommit(this.choice);
  }

  /** Draws a `radio` or `steps` field from its options, scope and choice. */
  private paintChoice() {
    const shown = this.shown();
    if (this.kind === 'radio') {
      const name = this.controlId;
      this.control.replaceChildren(
        ...shown.map((o) => {
          const input = h('input', {type: 'radio', name, value: o.id});
          input.checked = o.id === this.choice;
          input.disabled = !!o.disabled;
          const mark = currentMark(o.current);
          return h(
            'label',
            {class: `b-radio-opt${input.checked ? ' is-on' : ''}`},
            input,
            h('span', {class: 'b-radio-label'}, o.label),
            ...(mark ? [h('span', {class: 'b-list-current'}, mark)] : []),
            ...(o.badge ? [h('span', {class: 'b-badge'}, o.badge)] : []),
          );
        }),
      );
    }
    if (this.kind === 'steps' && this.stepsEl) {
      const at = this.stepIndex();
      if (shown.length && shown[at].id !== this.choice) this.choice = shown[at].id;
      const track = this.control;
      this.stepsEl.style.setProperty('--n', String(Math.max(1, shown.length)));
      this.stepsEl.style.setProperty('--i', String(at));
      track.replaceChildren(
        h('span', {class: 'b-steps-line'}),
        h('span', {class: 'b-steps-fill'}),
        ...shown.map((_, i) => h('span', {class: `b-steps-stop${i <= at ? ' is-on' : ''}${i === at ? ' is-current' : ''}`})),
      );
      this.stepsLabels.replaceChildren(
        ...shown.map((o, i) => h('span', {class: `b-steps-label${i === at ? ' is-current' : ''}`, 'data-i': String(i)}, o.label)),
      );
      setAttr(track, 'aria-valuemax', Math.max(0, shown.length - 1));
      setAttr(track, 'aria-valuenow', at);
      setAttr(track, 'aria-valuetext', shown[at]?.label ?? '');
      setText(this.stepsHint, shown[at]?.description ?? '');
      this.stepsArrows[0].disabled = at <= 0;
      this.stepsArrows[1].disabled = at >= shown.length - 1;
    }
    show(this.el, this.offered);
  }

  /** The label names the control (a click on it focuses or flips it). */
  private link() {
    this.el.classList.toggle('b-field-toggle', this.kind === 'toggle');
    this.control.id = this.controlId;
    // A group or a slider is not a labelable element: named by reference.
    const grouped = this.kind === 'radio' || this.kind === 'steps';
    setAttr(this.control, 'aria-labelledby', grouped ? this.label.id : null);
    if (grouped) this.label.removeAttribute('for');
    else this.label.htmlFor = this.controlId;
  }

  private paintToggle() {
    setAttr(this.control, 'aria-checked', this.toggleOn ? 'true' : 'false');
    this.control.classList.toggle('is-on', this.toggleOn);
  }

  update(p: InputProps) {
    const kind = oneOf(p.kind, KINDS, 'text');
    if (kind !== this.kind) this.build(kind);
    setText(this.label, str(p.label));
    setText(this.help, str(p.help));
    show(this.help, !!p.help);
    const described = [kind === 'steps' ? this.stepsHint.id : '', p.help ? this.help.id : ''].filter(Boolean).join(' ');
    setAttr(this.control, 'aria-describedby', described || null);
    if (kind === 'radio' || kind === 'steps') {
      const opts = optionsOf(p.options);
      const sig = JSON.stringify(opts);
      const fresh = sig !== this.lastOptions;
      if (fresh) {
        this.lastOptions = sig;
        this.opts = opts;
      }
      // Only a changed prop moves the choice (a value said aloud).
      const moved = p.value !== this.lastProp;
      if (moved) {
        this.lastProp = p.value;
        if (typeof p.value === 'string') this.choice = p.value;
      }
      if (fresh || moved) this.paintChoice();
      this.paintPaste(undefined);
      return;
    }
    const c = this.control;
    if (c instanceof HTMLInputElement) {
      setAttr(c, 'placeholder', p.placeholder ?? null);
      if (kind === 'number' || kind === 'slider') {
        setAttr(c, 'min', p.min ?? null);
        setAttr(c, 'max', p.max ?? null);
        setAttr(c, 'step', p.step ?? (kind === 'slider' ? 'any' : null));
      }
    }
    if (c instanceof HTMLSelectElement) {
      const opts = optionsOf(p.options);
      const sig = JSON.stringify(opts);
      if (sig !== this.lastOptions) {
        this.lastOptions = sig;
        const keep = c.value;
        c.replaceChildren(...opts.map((o) => h('option', {value: o.id, disabled: o.disabled}, o.label)));
        c.value = keep;
        this.lastProp = Symbol('none');
      }
    }
    // Only a changed prop moves the value. The latest wins: a value the
    // server sends now (one the user just said) replaces what was typed
    // before it, but never a keystroke of the last moment.
    const typing = document.activeElement === c && kind !== 'toggle' && performance.now() - this.lastKey < TYPING_MS;
    if (p.value !== this.lastProp && !typing) {
      this.lastProp = p.value;
      if (kind === 'toggle') {
        this.toggleOn = p.value === true;
      } else if (p.value !== undefined) {
        (c as HTMLInputElement).value = String(p.value);
      } else if (kind === 'slider') {
        (c as HTMLInputElement).value = String(num(p.min, 0));
      }
    }
    if (kind === 'toggle') this.paintToggle();
    if (kind === 'slider') setText(this.output, String(this.value));
    this.paintPaste(typeof p.pasteLabel === 'string' ? p.pasteLabel : undefined);
  }
}

/** The clipboard's first non-empty line, trimmed, short enough for a
 *  field (the host applies the same rule to its own read). */
const MAX_PASTED_CHARS = 2000;
function pastedLine(text: string): string | null {
  const line = text
    .split(/\r?\n/)
    .map((l) => l.trim())
    .find((l) => l.length > 0);
  return line && [...line].length <= MAX_PASTED_CHARS ? line : null;
}

/**
 * A Paste button's click: the page's clipboard API first (a user gesture;
 * a browser may ask, WebKit may show its own Paste bubble), else the host
 * reads the clipboard and fills the field. The text only fills the field.
 */
async function pasteInto(field: Field, askHost: () => void) {
  try {
    const read = navigator.clipboard?.readText;
    if (!read) throw new Error('no clipboard API');
    const v = pastedLine(await navigator.clipboard.readText());
    if (v) {
      field.fill(v);
      return;
    }
  } catch {
    // Refused or unavailable here (a frame without the permission):
    // the host reads it.
  }
  askHost();
}

// ------------------------------------------------------------ input

export function input(node: InputNode, ctx: BlockContext): Block<InputNode> {
  let current = node;
  const field = new Field(node.props ?? {kind: 'text', label: ''}, (v) => ctx.emit(current.id, 'change', v));
  const el = h('div', {class: 'b-input-block'}, field.el);
  return {
    el,
    update(n) {
      current = n;
      field.update(n.props ?? {kind: 'text', label: ''});
    },
  };
}

// ------------------------------------------------------------ form

export function form(node: FormNode, ctx: BlockContext): Block<FormNode> {
  const fieldsEl = h('div', {class: 'b-form-fields'});
  const submit = h('button', {type: 'submit', class: 'btn tone-primary'});
  const el = h('form', {class: 'b-form', novalidate: true}, fieldsEl, h('div', {class: 'b-form-buttons'}, submit));
  let current = node;
  const fields = new Map<string, Field>();
  /** The `focus` already acted on (the first render's counts as seen). */
  let lastFocus = num(node.props?.focus, 0);

  type Holder = HTMLDivElement & {field: Field};
  /** Each field that follows another takes the options its value offers. */
  const refollow = () => {
    for (const f of arr<FormField>(current.props?.fields)) {
      const by = f.by;
      if (typeof f.follows !== 'string' || !by || typeof by !== 'object') continue;
      const [source, field] = [fields.get(f.follows), fields.get(f.id)];
      if (!source || !field) continue;
      const when = String(source.value);
      const scope = Object.prototype.hasOwnProperty.call(by, when) ? by[when] : undefined;
      field.follow(`${when}\u0000${JSON.stringify(scope ?? null)}`, strs(scope?.options), typeof scope?.value === 'string' ? scope.value : undefined);
    }
  };

  // A text field's value as typed, sent once typing pauses: a step the
  // user continues by voice then keeps what was typed (change 68).
  const typedTimers = new Map<string, ReturnType<typeof setTimeout>>();
  const typed = (key: string) => {
    const before = typedTimers.get(key);
    if (before) clearTimeout(before);
    typedTimers.set(
      key,
      setTimeout(() => {
        typedTimers.delete(key);
        const spec = arr<FormField>(current.props?.fields).find((x) => x.id === key);
        const field = fields.get(key);
        if (spec?.kind === 'text' && field && typeof field.value === 'string') ctx.emit(current.id, 'change', {key, value: field.value});
      }, 400),
    );
  };

  const keyed = new Keyed<FormField, Holder>(
    fieldsEl,
    (f) => {
      const holder = h('div', {class: 'b-form-field'}) as Holder;
      const key = f.id;
      holder.field = new Field(
        f,
        () => {
          refollow();
          typed(key);
        },
        () => typed(key),
      );
      holder.field.onPaste = () => void pasteInto(holder.field, () => ctx.emit(current.id, 'press', {paste: key}));
      // Deliver the final edit before a click opens another step.
      holder.addEventListener('focusout', () => {
        const timer = typedTimers.get(key);
        if (timer === undefined) return;
        clearTimeout(timer);
        typedTimers.delete(key);
        if (f.kind === 'text' && fields.get(key) === holder.field && typeof holder.field.value === 'string')
          ctx.emit(current.id, 'change', {key, value: holder.field.value});
      });
      holder.append(holder.field.el);
      fields.set(f.id, holder.field);
      return holder;
    },
    (holder, f) => {
      holder.field.update(f);
      fields.set(f.id, holder.field);
    },
  );

  el.addEventListener('submit', (e) => {
    e.preventDefault();
    const value: Record<string, InputValue> = {};
    for (const f of arr<FormField>(current.props?.fields)) {
      const field = fields.get(f.id);
      // A field with nothing to choose now is left out.
      if (field?.offered) value[f.id] = field.value;
    }
    ctx.emit(current.id, 'submit', value);
  });

  const update = (n: FormNode) => {
    current = n;
    const p = n.props ?? {fields: [], submitLabel: ''};
    const list = arr<FormField>(p.fields);
    keyed.sync(list, (f) => str(f.id));
    const ids = new Set(list.map((f) => f.id));
    for (const id of [...fields.keys()]) if (!ids.has(id)) fields.delete(id);
    refollow();
    setText(submit, str(p.submitLabel, 'OK'));
    const first = fieldsEl.querySelector('input, select, button');
    fieldsEl.querySelectorAll('[data-autofocus]').forEach((x) => x.removeAttribute('data-autofocus'));
    first?.setAttribute('data-autofocus', '');
    // A new `focus` (the host asks the user to type again): the first
    // field, its text selected so that typing replaces it.
    const want = num(p.focus, 0);
    if (want !== lastFocus) {
      lastFocus = want;
      if (want > 0 && first instanceof HTMLElement) {
        first.focus();
        if (first instanceof HTMLInputElement && first.type === 'text') first.select?.();
      }
    }
  };
  update(node);
  return {el, update};
}

// ------------------------------------------------------------ settings

/**
 * Host-created editable settings emit changes; model scenes remain read-only.
 * Permissions and confirmation are checked again by the host.
 */


/**
 * A section of the backend's settings document, rendered generically.
 * Secrets show only whether one is set and the masked hint.
 */
export function settings(node: SettingsNode, ctx: BlockContext): Block<SettingsNode> {
  let lastFocus = '';
  const title = h('h2', {class: 'b-settings-title', id: domId('settings')});
  const rows = h('div', {class: 'b-settings-rows'});
  const el = h('section', {class: 'b-settings', 'aria-labelledby': title.id}, title, rows);
  let current = node;
  const editable = () => current.trusted === true && current.props?.editable === true;
  const labels = () => settingTexts(stringsFor(document.documentElement.lang), pickLocale([document.documentElement.lang]));
  const send = (key: string, value: unknown) => {
    if (editable()) ctx.emit(current.id, 'change', {key, value});
  };

  type Row = HTMLDivElement & {sig: string; field?: Field; seg?: HTMLElement; action?: HTMLButtonElement; status?: HTMLElement; reason: HTMLElement; entry: SettingEntry};

  const optLabel = (o: SettingOption) => (o.hint ? `${o.label} (${o.hint})` : o.label);

  const build = (row: Row, e: SettingEntry) => {
    row.replaceChildren();
    row.field = row.seg = row.action = row.status = undefined;
    const d = e.descriptor;
    const lbl = str(e.label, e.key);
    switch (d.type) {
      case 'boolean':
        row.field = new Field({kind: 'toggle', label: lbl, help: e.help ?? undefined}, (v) => send(e.key, v));
        break;
      case 'integer':
      case 'number':
        row.field = new Field(
          {kind: 'slider', label: d.unit ? `${lbl} (${d.unit})` : lbl, min: d.min, max: d.max, step: d.step, help: e.help ?? undefined},
          (v) => send(e.key, d.type === 'integer' ? Math.round(Number(v)) : v),
        );
        break;
      case 'string':
        // Text stays a draft until the user presses the confirmation button.
        row.field = new Field({kind: 'text', label: lbl, placeholder: d.placeholder ?? undefined, help: e.help ?? undefined}, () => {});
        break;
      case 'string-list':
        row.field = new Field({kind: 'text', label: lbl, help: e.help ?? undefined}, () => {});
        break;
      case 'enum':
        if (d.style === 'segmented') {
          const group = h('div', {class: 'b-segmented', role: 'group', 'aria-label': lbl});
          row.append(h('span', {class: 'b-field-label'}, lbl), group);
          row.seg = group;
        } else {
          row.field = new Field({kind: 'select', label: lbl, help: e.help ?? undefined}, (v) =>
            send(e.key, v === '\u0000' ? null : v),
          );
        }
        break;
      case 'secret':
        // A focused, read-only secret is a native draft. Its value never
        // enters the scene or the webview.
        if (editable() || (current.trusted && current.props?.focus === e.key)) {
          row.field = new Field({kind: 'text', label: lbl}, () => {});
          const control = row.field.el.querySelector('input');
          if (control) {
            control.type = 'password';
            control.autocomplete = 'new-password';
            if (!editable()) control.placeholder = '••••••••••••';
          }
        }
        row.status = h('span', {class: 'b-settings-status'});
        if (!row.field) row.append(h('span', {class: 'b-field-label'}, lbl));
        row.append(row.status);
        break;
      case 'action':
        row.action = h('button', {type: 'button', class: 'btn tone-secondary'}, lbl);
        row.action.addEventListener('click', () => {
          if (editable()) ctx.emit(current.id, 'press', {key: row.entry.key});
        });
        row.append(row.action);
        break;
      default:
        break;
    }
    if (row.field) {
      row.append(row.field.el);
      // Only a draft (text, list, secret) needs a button: a toggle, a slider
      // or a choice is saved as it changes.
      if (editable() && ['string', 'string-list', 'secret'].includes(d.type)) {
        const save = h('button', {type: 'button', class: 'btn tone-secondary'}, stringsFor(document.documentElement.lang).settingsUi.save);
        save.addEventListener('click', () => {
          const value = row.field?.value;
          send(e.key, d.type === 'secret' && value === '' ? null : d.type === 'string-list' ? String(value).split(',').map((v) => v.trim()).filter(Boolean) : value);
        });
        row.append(save);
      }
    }
    if (!editable()) {
      const cf = e.confirm ?? (d.type === 'enum' ? d.options.find((o) => o.value === e.value)?.confirm : null);
      if (cf) row.append(h('p', {class: 'b-reason'}, labels().confirmText(cf, lbl).body));
    }
    row.append(row.reason);
  };

  const keyed = new Keyed<SettingEntry, Row>(
    rows,
    (e) => {
      const row = h('div', {class: 'b-settings-row'}) as Row;
      row.reason = h('span', {class: 'b-reason'});
      row.sig = '';
      row.entry = e;
      return row;
    },
    (row, e) => {
      row.entry = e;
      const d = e.descriptor ?? {type: 'action'};
      const sig = `${d.type}:${'style' in d ? d.style : ''}:${editable()}:${current.props?.focus === e.key}:${d.type === 'secret' ? JSON.stringify(d) : ''}`;
      if (sig !== row.sig) {
        row.sig = sig;
        build(row, e);
      }
      const off = !editable() || !e.writable;
      if (row.field) {
        const base = {label: str(e.label, e.key), help: e.help ?? undefined};
        if (d.type === 'boolean') row.field.update({...base, kind: 'toggle', value: e.value === true});
        else if (d.type === 'integer' || d.type === 'number')
          row.field.update({...base, label: d.unit ? `${base.label} (${d.unit})` : base.label, kind: 'slider', min: d.min, max: d.max, step: d.step, value: num(e.value, d.min)});
        else if (d.type === 'string') row.field.update({...base, kind: 'text', placeholder: d.placeholder ?? undefined, value: str(e.value)});
        else if (d.type === 'string-list') row.field.update({...base, kind: 'text', value: strs(e.value).join(', ')});
        else if (d.type === 'enum')
          row.field.update({
            ...base,
            kind: 'select',
            options: d.options.map((o) => ({disabled: o.disabled, id: o.value ?? '\u0000', label: optLabel(o)})),
            value: e.value === null ? '\u0000' : str(e.value),
          });
        row.querySelectorAll('input, select, button').forEach((c) => {
          (c as HTMLInputElement).disabled = off;
        });
      }
      if (row.seg && d.type === 'enum') {
        row.seg.replaceChildren(
          ...d.options.map((o) => {
            const b = h('button', {type: 'button', class: 'b-seg', 'aria-pressed': o.value === e.value ? 'true' : 'false'}, optLabel(o));
            b.disabled = off || !!o.disabled;
            b.addEventListener('click', () => send(e.key, o.value));
            return b;
          }),
        );
      }
      if (row.status && d.type === 'secret') setText(row.status, !editable() && row.field ? '' : d.set ? `${t().secretSet}${d.hint ? ` · ${d.hint}` : ''}` : t().secretUnset);
      if (row.action) row.action.disabled = off;
      const why = !e.writable && e.reason ? str(e.reason.message) : '';
      setText(row.reason, why);
      show(row.reason, !!why);
    },
  );

  const update = (n: SettingsNode) => {
    current = n;
    const raw = n.props?.document;
    const words = labels();
    const doc = raw ? {...raw, label: words.sectionLabel(raw), settings: arr<SettingEntry>(raw.settings).map((e) => ({
      ...e, label: words.entryLabel(e), help: words.entryHelp(e),
      reason: e.reason ? {...e.reason, message: words.reasonText(e.reason, e.key)} : null,
      descriptor: e.descriptor.type === 'enum' ? {...e.descriptor, options: e.descriptor.options.map((o) => ({...o, label: words.optionLabel(e, o), hint: words.optionHint(o)}))} : e.descriptor,
    }))} : undefined;
    setText(title, str(doc?.label));
    show(title, !!doc?.label);
    keyed.sync(arr<SettingEntry>(doc?.settings), (e) => str(e.key));
    if (n.props?.focus && n.props.focus !== lastFocus) {
      lastFocus = n.props.focus;
      requestAnimationFrame(() => {
        const row = [...rows.children].find((r) => (r as Row).entry.key === lastFocus);
        (row?.querySelector('input, select, button') as HTMLElement | null)?.focus();
      });
    }
  };
  update(node);
  return {el, update};
}

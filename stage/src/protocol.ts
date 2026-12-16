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

import type {InstallationStatus} from '../../src/lib/installation';
/**
 * The stage protocol, version 1: every message and node of `docs/stage.md`,
 * mirrored by the Rust types in `crates/server/src/stage/`. The document is
 * the contract; what it leaves open is decided here and marked "Page
 * decision" so the backend can match it.
 *
 * `parseServerMessage` checks the envelope only (type and the fields the
 * page needs to act). Scene nodes are validated by the server; the renderer
 * still tolerates anything (unknown types render as nothing).
 */

export const PROTOCOL = 1;

// ------------------------------------------------------------ nodes

export type Tone = 'neutral' | 'info' | 'warning' | 'danger';
export type Gap = 'sm' | 'md' | 'lg';

export interface NodeBase<T extends string, P> {
  /** Unique in the scene, `[a-z0-9_-]{1,40}`. */
  id: string;
  type: T;
  props?: P;
  children?: StageNode[];
  /**
   * Set by the host's own code only (a workflow step, an approval card),
   * on every node of the subtree; the server refuses it from models. In a
   * scene the outermost trusted node is drawn in the trusted frame; the
   * `cards` message's nodes are drawn in the system layer above the scene.
   */
  trusted?: boolean;
}

export interface StackProps {
  direction?: 'column' | 'row';
  gap?: Gap;
  /**
   * `between` (a row): the first children on the left, the last one on the
   * right; on a narrow screen the last one goes full width on top. The
   * action row of a step: `[stack row [Back, Cancel], primary button]`.
   * Page decision, to add to the catalogue.
   */
  align?: 'start' | 'center' | 'end' | 'stretch' | 'between';
}

export interface CardProps {
  title?: string;
  tone?: Tone;
  /** Escape or the close button sends `dismiss`. */
  dismissible?: boolean;
  /**
   * `hud`: a section panel (a list's family): a glowing outline with cut
   * corners, an entrance sweep, its rows revealed one after the other (no
   * motion under `prefers-reduced-motion`). Default `plain`.
   */
  look?: 'plain' | 'hud';
  /** A line icon before the title (one of `ICONS`). */
  icon?: string;
  /** Short text at the end of the header ("3 installed · 12 to install"). */
  meta?: string;
}

export interface HeadingProps {
  text: string;
  level?: 1 | 2 | 3;
}

export interface TextProps {
  text: string;
  tone?: 'normal' | 'muted';
  size?: 'sm' | 'md' | 'lg';
  /** A fixed-width font (code, links). */
  mono?: boolean;
  /** Lines shown before a "Show all" button. */
  clamp?: number;
  /** A "Copy" button (the page's own) that copies the text, e.g. a command. */
  copy?: boolean;
  /** A line icon before the text (a selected item's kind). */
  icon?: string;
}

/**
 * A picture the host serves: a pasted image, by its id in the host's paste
 * store (never an address). The page fetches it with the token and shows a
 * `blob:` URL; a click zooms it.
 */
export interface ImageProps {
  paste: string;
  alt: string;
  width?: number;
  height?: number;
}

/**
 * `len` characters of a terminal row drawn one way (change 54). A colour
 * is one of the page's sixteen (0 to 7, bright 8 to 15) or `#rrggbb`;
 * without one, the terminal's own. Data only: never a style or a class.
 */
export interface TerminalRun {
  len: number;
  fg?: number | string;
  bg?: number | string;
  bold?: boolean;
  dim?: boolean;
  italic?: boolean;
  underline?: boolean;
  /** Reverse video: foreground and background exchanged. */
  inverse?: boolean;
}

export interface TerminalProps {
  /** At most 40 rows, each at most 160 Unicode characters. */
  lines: string[];
  /**
   * How each row of `lines` is drawn: its runs in order, at most 160 a
   * row and 160 characters in all; what they do not cover is plain.
   */
  styles?: TerminalRun[][];
  /**
   * The rows that scrolled off the top of the screen (change 57), oldest
   * first: at most 500, as `lines`; and how each is drawn, as `styles`.
   * Shown above the screen in the terminal's own scrolling area.
   */
  history?: string[];
  historyStyles?: TerminalRun[][];
  /**
   * The program is starting (change 58): the host's text, shown with a
   * spinner over the screen area of the window, which already has the
   * size of the terminal to come.
   */
  busy?: string;
  /**
   * The terminal takes the keyboard and sends `input` events (change 56):
   * only on the host's own scenes.
   */
  interactive?: boolean;
  /** The cells of the one link the host may open: a press sends `{link: true}`. */
  link?: {row: number; col: number; len: number}[];
  /** The accessible name of that link. */
  linkLabel?: string;
  /**
   * The window's close control and its label (change 70): on an
   * interactive terminal, a press sends `{close: true}`.
   */
  close?: string;
  label?: string;
  /** Zero-based screen cell: row 0..39, col 0..159, including blank cells. */
  cursor?: {row: number; col: number};
}

export interface PresenceProps {
  size?: 'sm' | 'md' | 'lg' | 'fill';
}

export interface ListAction {
  id: string;
  /** Its text, or with `icon` the button's accessible name and tooltip. */
  label: string;
  tone?: 'primary' | 'secondary' | 'danger';
  /** An icon-only button (one of the stage's icons). */
  icon?: string;
  /** Shown but not pressable for now (a sample being prepared). */
  disabled?: boolean;
}

/** An inline select on a `list` item (e.g. choosing a variant of a model family). */
export interface ListItemSelect {
  /** Accessible name of the select. */
  label: string;
  /** Selected option id. */
  value: string;
  /** Options in display order. */
  options: InputOption[];
}

export interface ListItem {
  id: string;
  title: string;
  /** A line icon before the title (one of the stage's icons): a brain's provider. */
  icon?: string;
  subtitle?: string;
  meta?: string;
  badge?: string;
  /**
   * The one in use (`current` in cs-server): `true`, or its role when a
   * list has several kinds (`assistant`: the assistant's voice; `default`:
   * a default). The page shows a small localised mark. Lists come with the
   * one in use first; the page keeps the order it is given.
   */
  current?: boolean | 'assistant' | 'default';
  /** Optional inline select; changing it sends `change` `{item, value}` on the `list`. */
  select?: ListItemSelect;
  actions?: ListAction[];
  /**
   * A web page (http or https): the item gets an Open button that sends
   * `press {item, action: 'open'}`. The host opens it in the user's browser
   * only if an answer used that page; the page never opens it itself.
   */
  url?: string;
}

export interface ListProps {
  items: ListItem[];
  select?: 'none' | 'single' | 'multi';
  empty?: string;
  /**
   * `compact`: one line per item (title, then `meta` and `badge` small and
   * muted, the actions as icons at the end), no subtitle; for a long
   * homogeneous list such as ready-made voices.
   */
  density?: 'normal' | 'compact';
  /** Not in the server's catalogue (refused from models); read if a host scene sets it. */
  value?: string | string[];
}

export interface ChoiceOption {
  id: string;
  label: string;
  description?: string;
  /** A short symbol: one of `ICONS` in `blocks/icons.ts`, or one emoji / character. */
  icon?: string;
  disabled?: boolean;
  reason?: string;
  /** The section it is shown under: the id of one of the block's `groups`. */
  group?: string;
  /** A short mark beside the label ("recommended"). */
  badge?: string;
  /** The one in use, as a `list` item has it. */
  current?: boolean | 'assistant' | 'default';
  /** `accordion`: shown only once its group's `more` row was pressed. */
  extra?: boolean;
}

/** A section of a `choice`: a heading over the options that name it. */
export interface ChoiceGroup {
  id: string;
  title: string;
  /** One of the stage's icons (a provider's mark). */
  icon?: string;
  /** One short line beside the title (its state). */
  meta?: string;
  /** The group of the one in use. */
  current?: boolean;
  /** `accordion` (change 64): one muted line under the title. */
  subtitle?: string;
  /** `accordion`: a dot before `meta`, `ok` or `warn`. */
  tone?: 'ok' | 'warn';
  /** `accordion`: the card shown unfolded (one at most). */
  open?: boolean;
  /** `accordion`: a small label above the first card of each run of cards that name it. */
  section?: string;
  /** `accordion`: the label of the row that reveals the group's `extra` options. */
  more?: string;
  /** `accordion`: its options are actions (a row each, pressed), not a set to choose one from. */
  actions?: boolean;
}

export interface ChoiceProps {
  question?: string;
  options: ChoiceOption[];
  /** In display order; without it the options are one flat set. */
  groups?: ChoiceGroup[];
  multi?: boolean;
  /**
   * `accordion` (change 64): each group is a card whose header folds and
   * unfolds it, one open at a time; the open card shows its options (one
   * to choose, or its actions) and the block's children under them.
   * Emits `press` with `{group, open}` (a header) and `{more}` (the row
   * that reveals the `extra` options) beside the options' `select`.
   */
  layout?: 'cards' | 'chips' | 'list' | 'accordion';
  value?: string | string[];
}

export interface ButtonProps {
  label: string;
  tone?: 'primary' | 'secondary' | 'danger';
  disabled?: boolean;
  reason?: string;
  /** One of `ICONS`; kept for the host's use, not drawn. */
  icon?: string;
}

export interface ConfirmProps {
  title: string;
  body?: string;
  confirmLabel: string;
  cancelLabel: string;
  /** A second way to agree (another form of the same act): needs the box too, answers `alt`. */
  altLabel?: string;
  danger?: boolean;
  /** A checkbox that must be ticked before confirming (consent). */
  check?: {label: string};
}

/** Options of a `select`, `radio` or `steps` input: the same shape as a choice's options (`id`, `label`). */
export interface InputOption {
  id: string;
  label: string;
  disabled?: boolean;
  /** `steps`: the line shown under the track while this is the level chosen. */
  description?: string;
  /** `radio`: a short mark beside the label, and the one in use, as a choice's option has them. */
  badge?: string;
  current?: boolean | 'assistant' | 'default';
}

/**
 * `radio`: one of a few options, one per line. `steps`: one of a small
 * ordered set of levels, lowest first, as the stops of one track
 * (`role="slider"`; the value is the option's id).
 */
export type InputKind = 'text' | 'number' | 'select' | 'toggle' | 'slider' | 'radio' | 'steps';

/** What a field offers for one value of the field it follows. */
export interface InputScope {
  /** Ids among the field's `options`, in their order. */
  options: string[];
  /** The one shown chosen when the followed field takes this value. */
  value?: string;
}

export type InputValue = string | number | boolean;

export interface InputProps {
  kind: InputKind;
  label: string;
  value?: InputValue;
  placeholder?: string;
  options?: InputOption[];
  min?: number;
  max?: number;
  step?: number;
  help?: string;
  /**
   * A form's field whose options depend on another field of the form:
   * that field's id. `by` gives, for each of its values, the options
   * offered and the one shown chosen; a value without an entry, or with
   * fewer than two options for `steps`, hides the field, and the form's
   * `submit` value then leaves it out.
   */
  follows?: string;
  by?: Record<string, InputScope>;
  /**
   * A Paste button beside a text field, with this label: the host's own
   * steps only. A click reads the clipboard into the field (never
   * submits); when the page cannot read it, the form sends `press`
   * `{paste: <field id>}` and the host reads it.
   */
  pasteLabel?: string;
}

export interface FormField extends InputProps {
  /** The key of this field in the `submit` value (local to the form, not a node id). */
  id: string;
}

export interface FormProps {
  fields: FormField[];
  submitLabel: string;
  /** Focuses the first field (text selected) whenever it changes. */
  focus?: number;
}

export interface ProgressProps {
  label?: string;
  /** 0..1; absent = indeterminate. */
  fraction?: number;
  /** Shows a Cancel button that sends `dismiss`. */
  cancellable?: boolean;
  /** The label of a button that sends `press` "background": the work goes on without the step. */
  background?: string;
  /** A line under the bar (bytes, the install's last log line). */
  detail?: string;
  /** The model whose install (the host's shared slot) this block shows: the page's own install strip steps aside. */
  install?: string;
}

export interface NoticeProps {
  tone?: Tone | 'success';
  text: string;
  /** Optional icon from the page's icon set (defaults from `tone`). */
  icon?: string;
}

export interface RecorderProps {
  maxSecs: number;
  state: 'idle' | 'recording' | 'done';
  elapsed?: number;
  label?: string;
}

export interface PlayerProps {
  /** A clip the host offers (`reference`, `reference-original`, `reference-cleaned`). */
  clip: string;
  label?: string;
  durationSecs?: number;
  /** `paused`: the user's pause, its place kept (`elapsed`). */
  state: 'idle' | 'playing' | 'paused';
  /** Seconds already played when `state` was sent (the host's clock). */
  elapsed?: number;
}

export interface RangeProps {
  durationSecs: number;
  start: number;
  end: number;
  minSecs?: number;
  maxSecs?: number;
  /** A file the host probed: the range then also sends `play` start/stop for the selection. */
  source?: string;
  label?: string;
}

export interface TranscriptTurn {
  role: 'user' | 'assistant';
  text: string;
}

export interface TranscriptProps {
  turns: TranscriptTurn[];
  /**
   * `markdown`: the assistant turns are Markdown (another AI's answer),
   * drawn by the page as inert text (`blocks/markdown.ts`). Default `plain`.
   */
  format?: 'plain' | 'markdown';
  /** The chat's header: who answers, its icon (`ICONS`), its model. */
  name?: string;
  icon?: string;
  model?: string;
}

export interface CustomProps {
  /** A full HTML document, at most 200 kB. */
  html: string;
  /** CSS px, 40..4000; default 320. */
  height?: number;
}

// The settings document (same shape as `SettingsSection` in `src/lib/api.ts`,
// copied so the stage does not import the app's IPC contract).

export type {SettingValue, SettingReason, SettingOption, SettingDescriptor, SettingEntry, SettingsSection} from '../../src/lib/api';
import type {SettingsSection} from '../../src/lib/api';

/** One entry of a `files` listing. `id` is an opaque token of this listing. */
export interface FileEntry {
  id: string;
  name: string;
  kind: 'dir' | 'file';
  size?: number;
  /** Seconds since the Unix epoch. */
  modified?: number;
  /** Seconds, once the host probed it. */
  duration?: number;
  /** Shown greyed: a file the decoder cannot read ("show all"). */
  disabled?: boolean;
  /** A symbolic link, shown as what it points to. */
  link?: boolean;
  /** A candidate of an ambiguous spoken name. */
  highlight?: boolean;
  /** In the selection (several mode). */
  selected?: boolean;
}

/** One item of the picker's selection: an opaque id and its name. */
export interface FileSelected {
  id: string;
  name: string;
  kind: 'dir' | 'file';
}

export interface FilePlace {
  id: string;
  label: string;
  kind: 'home' | 'desktop' | 'documents' | 'downloads' | 'music' | 'movies' | 'volume';
}

/**
 * The file browser (host only: a model's scene is refused). Every id is a
 * token the host issued for this listing; the page never sends a path.
 * Emits `press` with {action: 'open', entry} | {action: 'up'} |
 * {action: 'crumb', crumb} | {action: 'place', place} | {action: 'sort',
 * by: 'name'|'date'} | {action: 'filter', all} | {action: 'page', page} |
 * {action: 'back'|'forward'|'native'} | {action: 'select', entry, how:
 * 'one'|'toggle'|'range'} | {action: 'unselect', item} | {action:
 * 'clear'|'all'|'confirm'}.
 */
export interface FilesProps {
  crumbs: {id: string; label: string}[];
  places?: FilePlace[];
  entries: FileEntry[];
  showAll?: boolean;
  sort?: 'name' | 'date';
  page?: number;
  pages?: number;
  total?: number;
  /** Files left out by the filter. */
  hidden?: number;
  canUp?: boolean;
  canBack?: boolean;
  canForward?: boolean;
  /** What can be chosen: an audio file, any file, folders, or both. */
  pick?: 'audio' | 'files' | 'folders' | 'any';
  /** Several items (the tray, checkboxes, a confirm). */
  multiple?: boolean;
  /** An opaque key of the folder shown (the block keeps its scroll). */
  folder?: string;
  /** The entry to show active (the folder this one was left by). */
  focus?: string;
  selection?: FileSelected[];
  /** "Open in the Finder": its label, when the host offers it. */
  nativeLabel?: string;
  /** Why the folder shows nothing (unreadable). */
  error?: string;
  label?: string;
}

/** Display only: the catalogue gives `settings` no events. */
export interface SettingsProps {
  document: SettingsSection;
  editable?: boolean;
  focus?: string;
}

export type StackNode = NodeBase<'stack', StackProps>;
export type CardNode = NodeBase<'card', CardProps>;
export type HeadingNode = NodeBase<'heading', HeadingProps>;
export type TextNode = NodeBase<'text', TextProps>;
export type DividerNode = NodeBase<'divider', Record<string, never>>;
export type PresenceNode = NodeBase<'presence', PresenceProps>;
export type ListNode = NodeBase<'list', ListProps>;
export type ChoiceNode = NodeBase<'choice', ChoiceProps>;
export type ButtonNode = NodeBase<'button', ButtonProps>;
export type ConfirmNode = NodeBase<'confirm', ConfirmProps>;
export type InputNode = NodeBase<'input', InputProps>;
export type FormNode = NodeBase<'form', FormProps>;
export type ProgressNode = NodeBase<'progress', ProgressProps>;
export type NoticeNode = NodeBase<'notice', NoticeProps>;
export type RecorderNode = NodeBase<'recorder', RecorderProps>;
export type PlayerNode = NodeBase<'player', PlayerProps>;
export type RangeNode = NodeBase<'range', RangeProps>;
export type TranscriptNode = NodeBase<'transcript', TranscriptProps>;
export type SettingsNode = NodeBase<'settings', SettingsProps>;
export type CustomNode = NodeBase<'custom', CustomProps>;
export type FilesNode = NodeBase<'files', FilesProps>;
export type ImageNode = NodeBase<'image', ImageProps>;
export type TerminalNode = NodeBase<'terminal', TerminalProps>;

export type StageNode =
  | StackNode
  | CardNode
  | HeadingNode
  | TextNode
  | DividerNode
  | PresenceNode
  | ListNode
  | ChoiceNode
  | ButtonNode
  | ConfirmNode
  | InputNode
  | FormNode
  | ProgressNode
  | NoticeNode
  | RecorderNode
  | PlayerNode
  | RangeNode
  | TranscriptNode
  | SettingsNode
  | CustomNode
  | FilesNode
  | ImageNode
  | TerminalNode;

export type NodeType = StageNode['type'];

export const NODE_TYPES: readonly NodeType[] = [
  'stack',
  'card',
  'heading',
  'text',
  'divider',
  'presence',
  'list',
  'choice',
  'button',
  'confirm',
  'input',
  'form',
  'progress',
  'notice',
  'recorder',
  'player',
  'range',
  'transcript',
  'settings',
  'custom',
  'files',
  'image',
  'terminal',
];

export const NODE_ID = /^[a-z0-9_-]{1,40}$/;

// ------------------------------------------------------------ ops

export type Op =
  /** Shallow merge; a prop set to `null` is removed. */
  | {op: 'set'; id: string; props: Record<string, unknown>}
  | {op: 'replace'; id: string; node: StageNode}
  | {op: 'remove'; id: string}
  /** `before`: the id of a child of `parent`; absent = at the end. */
  | {op: 'append'; parent: string; node: StageNode; before?: string};

// ------------------------------------------------------------ server to page

export type PresenceState =
  | 'idle'
  | 'waiting'
  | 'hearing'
  | 'transcribing'
  | 'thinking'
  | 'tool'
  | 'speaking'
  | 'sleeping'
  | 'paused'
  | 'blocked'
  | 'loading'
  /** A voice that is not the owner's was ignored: a brief cue (under a second). */
  | 'ignored';

export const PRESENCE_STATES: readonly PresenceState[] = [
  'idle',
  'waiting',
  'hearing',
  'transcribing',
  'thinking',
  'tool',
  'speaking',
  'sleeping',
  'paused',
  'blocked',
  'loading',
  'ignored',
];

export type PresenceStyleId = 'ring' | 'bars' | 'wave' | 'orb' | 'prism';

export const PRESENCE_STYLES: readonly PresenceStyleId[] = ['prism', 'ring', 'bars', 'wave', 'orb'];

/** Page decision: `success` is accepted besides the card tones. */
export type ToastTone = 'neutral' | 'info' | 'success' | 'warning' | 'danger';

export interface WelcomeMsg {
  type: 'welcome';
  protocol: number;
  sessionId: string;
  /** The assistant's language: the texts the host builds (steps, cards). */
  locale: string;
  theme: 'auto' | 'dark' | 'light';
  /** The interface language when the user chose one: the page's own words. */
  uiLocale?: string;
}

export interface SceneMsg {
  type: 'scene';
  rev: number;
  root: StageNode | null;
  title?: string;
}

export interface PatchMsg {
  type: 'patch';
  rev: number;
  ops: Op[];
}

/**
 * What a press on the presence does now, decided by the host (the app's
 * click rule): stop the answer, retry after a block, wake, finish what the
 * user is saying and answer it now, pause or resume listening.
 */
export type PressAction = 'stop' | 'retry' | 'wake' | 'finish' | 'pause' | 'resume';

export const PRESS_ACTIONS: readonly PressAction[] = ['stop', 'retry', 'wake', 'finish', 'pause', 'resume'];

/**
 * The presence as a control: `{type: 'event', id: PRESENCE_ID, name:
 * 'press', value: <the PressAction shown>}`. Reserved to the host (`host-`),
 * outside any scene (the server ignores `rev` for it).
 */
export const PRESENCE_ID = 'host-presence';

/** The action of a list item's Open button (items with a `url`). */
export const OPEN_ACTION = 'open';

export interface PresenceMsg {
  type: 'presence';
  state: PresenceState;
  style: PresenceStyleId;
  /** What a press does now; absent from an older host (the page then guesses from `state`). */
  press?: PressAction;
  /** What the `tool` state is about, for the spoken status only (`web`: searching the web). */
  activity?: 'web';
}

export interface AudioMsg {
  type: 'audio';
  source: 'mic' | 'speech';
  /** Base64 of 24 bytes, lowest band first (0..255 = dBFS -70..-10, as the speech track). */
  bands: string;
  /**
   * 0..255. Page decision: read as dBFS [-60, 0] mapped linearly to 0..255,
   * the speech track's envelope byte.
   */
  level: number;
}

export interface CaptionMsg {
  type: 'caption';
  role: 'user' | 'assistant';
  text: string;
  final: boolean;
}

/** Something heard was not acted on: a reason code the page words itself (never what was heard). */
export interface IgnoredMsg {
  type: 'ignored';
  reason: string;
  /** Repeats of this reason within a few seconds, this one included. */
  count: number;
  /** The assistant's name, for the lines that suggest saying it; absent while it has none. */
  name?: string;
  /** The score and the rule (the settings' detail mode only). */
  detail?: string;
  /**
   * A trusted action the line offers (change 43): today only
   * `voice-filter-off`, pressed as `press` on `host-ignored` with this nonce.
   */
  offer?: IgnoredOffer;
}

export interface IgnoredOffer {
  action: string;
  nonce: string;
}

/** The node id a press on an `ignored` line's action goes to. */
export const IGNORED_ACTION_ID = 'host-ignored';

/** The node id a press on one of the three model cards above the presence goes to (change 65). */
export const MODELS_ACTION_ID = 'host-models';

/** The node id a press on the background work strip's Stop button goes to. */
export const WORK_ACTION_ID = 'host-work';

export type ModelCardKind = 'stt' | 'brain' | 'tts';

export const MODEL_CARD_KINDS: readonly ModelCardKind[] = ['stt', 'brain', 'tts'];

/** Host display metadata of an active STT or TTS model, never part of a scene or model context. */
export interface ModelCard {
  id: string;
  name: string;
  installed: boolean;
}

export interface ToastMsg {
  type: 'toast';
  tone: ToastTone;
  text: string;
  ttlMs?: number;
}

/**
 * The approval cards (clone, deletion, install requests): host nodes, every
 * one trusted, ids starting with `host-`. Sent whole on every change, `[]`
 * when none waits; outside `rev`.
 */
export interface CardsMsg {
  type: 'cards';
  cards: StageNode[];
}

/**
 * The waiting list: questions set aside unanswered (approval cards whose
 * moment passed, ids `host-card-…`) and messages a watch could not show
 * (`host-pending-…`), every node trusted. `badge` labels the button that
 * opens it, `heading` the list. Sent whole on every change; outside `rev`.
 */
export interface PendingMsg {
  type: 'pending';
  badge: string;
  heading: string;
  items: StageNode[];
}

/** Bring the window to the front. */
export interface FocusMsg {
  type: 'focus';
}

/**
 * `hidden`: the user asked to hide the stage, the page closes its window.
 * Page decision: `unauthorized` (wrong or missing token) and `replaced`
 * stop the page from reconnecting; any other reason only slows it down.
 */
export interface ByeMsg {
  type: 'bye';
  reason: string;
}

interface InstallationMsg {
  type: 'installation';
  status: InstallationStatus;
}

export type ServerMessage =
  | {type: 'brain'; brain: BrainBadge | null}
  | {type: 'models'; stt: ModelCard | null; tts: ModelCard | null}
  | {type: 'outputVolume'; percent: number | null}
  | {type: 'activeVoice'; name: string | null}
  | {type: 'work'; label: string | null; fraction: number | null; stopLabel?: string | null; editLabel?: string | null}
  | {type: 'nav'; back: boolean; forward: boolean}
  | InstallationMsg
  | WelcomeMsg
  | SceneMsg
  | PatchMsg
  | CardsMsg
  | PendingMsg
  | PresenceMsg
  | AudioMsg
  | CaptionMsg
  | ToastMsg
  | IgnoredMsg
  | FocusMsg
  | ByeMsg;

/** Host display metadata, never part of a scene or a client command. */
export interface BrainBadge {
  provider: string;
  /** The provider's icon, chosen by the server (one of the stage's icons). */
  icon?: string;
  name: string;
  model: string;
  /** The effort level chosen, when the brain has one (`low`, `high`...). */
  effort?: string;
}

// ------------------------------------------------------------ page to server

export interface HelloMsg {
  type: 'hello';
  protocol: number;
  token: string;
  viewport: {w: number; h: number};
  locale: string;
  /** Shown inside the app's own window (a frame), not in a browser window. */
  embedded?: boolean;
}

export type EventName = 'press' | 'select' | 'change' | 'submit' | 'dismiss' | 'range' | 'record' | 'play' | 'seek' | 'input';

export interface EventMsg {
  type: 'event';
  /** The rev of the scene the user acted on (the server ignores it for `host-` nodes: cards, the presence). */
  rev: number;
  id: string;
  name: EventName;
  value?: unknown;
}

export interface CustomMsg {
  type: 'custom';
  id: string;
  name: string;
  value?: unknown;
}

export interface ResyncMsg {
  type: 'resync';
}

/** The user pasted (or dropped) what the page uploaded first (`POST /stage/paste`). */
export interface PasteMsg {
  type: 'paste';
  id: string;
}

export type ClientMessage = HelloMsg | EventMsg | CustomMsg | ResyncMsg | PasteMsg;

// ------------------------------------------------------------ parsing

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isStr = (v: unknown): v is string => typeof v === 'string';
const isNum = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);
const isModelCard = (v: unknown): v is ModelCard =>
  isObj(v) && isStr(v.id) && isStr(v.name) && typeof v.installed === 'boolean';

/** A node shaped well enough to render: an object with an id and a type. */
export const isNodeLike = (v: unknown): v is StageNode => isObj(v) && isStr(v.id) && isStr(v.type);

function isOp(v: unknown): v is Op {
  if (!isObj(v)) return false;
  switch (v.op) {
    case 'set':
      return isStr(v.id) && isObj(v.props);
    case 'replace':
      return isStr(v.id) && isNodeLike(v.node);
    case 'remove':
      return isStr(v.id);
    case 'append':
      return isStr(v.parent) && isNodeLike(v.node) && (v.before === undefined || isStr(v.before));
    default:
      return false;
  }
}

/**
 * One text frame from the server, or null when it is not a message this
 * page understands (logged and dropped, never thrown).
 */
export function parseServerMessage(text: string): ServerMessage | null {
  let v: unknown;
  try {
    v = JSON.parse(text);
  } catch {
    return null;
  }
  return checkServerMessage(v);
}

export function checkServerMessage(v: unknown): ServerMessage | null {
  if (!isObj(v) || !isStr(v.type)) return null;
  switch (v.type) {
    case 'brain':
      return v.brain === null || (isObj(v.brain) && isStr(v.brain.provider) && isStr(v.brain.name) && isStr(v.brain.model) && (v.brain.icon === undefined || isStr(v.brain.icon)) && (v.brain.effort === undefined || isStr(v.brain.effort)))
        ? v as unknown as Extract<ServerMessage, {type: 'brain'}> : null;
    case 'models':
      return (v.stt === null || isModelCard(v.stt)) && (v.tts === null || isModelCard(v.tts))
        ? (v as unknown as Extract<ServerMessage, {type: 'models'}>)
        : null;
    case 'welcome':
      return isNum(v.protocol) && isStr(v.sessionId) ? (v as unknown as WelcomeMsg) : null;
    case 'scene':
      return isNum(v.rev) && (v.root === null || isNodeLike(v.root)) && (v.title === undefined || isStr(v.title))
        ? (v as unknown as SceneMsg)
        : null;
    case 'patch':
      return isNum(v.rev) && Array.isArray(v.ops) && v.ops.every(isOp) ? (v as unknown as PatchMsg) : null;
    case 'outputVolume':
      return v.percent === null || (typeof v.percent === 'number' && Number.isInteger(v.percent) && v.percent >= 0 && v.percent <= 100)
        ? {type: 'outputVolume', percent: v.percent} : null;
    case 'activeVoice':
      return v.name === null || isStr(v.name) ? {type: 'activeVoice', name: v.name} : null;
    case 'work': {
      const label = v.label === null || isStr(v.label) ? v.label : undefined;
      const f = v.fraction === null || v.fraction === undefined ? null : isNum(v.fraction) && v.fraction >= 0 && v.fraction <= 1 ? v.fraction : undefined;
      const stopLabel = v.stop_label === undefined || v.stop_label === null ? null : isStr(v.stop_label) ? v.stop_label : undefined;
      const editLabel = v.edit_label === undefined || v.edit_label === null ? null : isStr(v.edit_label) ? v.edit_label : undefined;
      if (label === undefined || f === undefined || stopLabel === undefined || editLabel === undefined) return null;
      const out: {type: 'work'; label: string | null; fraction: number | null; stopLabel?: string | null; editLabel?: string | null} = {type: 'work', label, fraction: f};
      if (stopLabel !== null) out.stopLabel = stopLabel;
      if (editLabel !== null) out.editLabel = editLabel;
      return out;
    }
    case 'nav':
      return typeof v.back === 'boolean' && typeof v.forward === 'boolean' ? {type: 'nav', back: v.back, forward: v.forward} : null;
    case 'installation': {
      const s = v.status;
      return isObj(s) && isStr(s.name) && isStr(s.model) && isNum(s.revision) &&
        isStr(s.phase) && ['preparing', 'downloading', 'installing', 'finishing', 'installed', 'cancelled', 'failed'].includes(s.phase) &&
        (s.downloadedBytes === null || isNum(s.downloadedBytes)) && (s.totalBytes === null || isNum(s.totalBytes)) &&
        (s.detail === null || isStr(s.detail)) ? v as unknown as InstallationMsg : null;
    }
    case 'cards':
      return Array.isArray(v.cards) ? (v as unknown as CardsMsg) : null;
    case 'focus':
      return v as unknown as FocusMsg;
    case 'presence':
      return isStr(v.state) && (v.style === undefined || isStr(v.style)) && (v.press === undefined || isStr(v.press))
        ? (v as unknown as PresenceMsg)
        : null;
    case 'audio':
      return (v.source === 'mic' || v.source === 'speech') && isStr(v.bands) && isNum(v.level)
        ? (v as unknown as AudioMsg)
        : null;
    case 'caption':
      return (v.role === 'user' || v.role === 'assistant') && isStr(v.text) && typeof v.final === 'boolean'
        ? (v as unknown as CaptionMsg)
        : null;
    case 'toast':
      return isStr(v.text) && (v.ttlMs === undefined || isNum(v.ttlMs)) ? (v as unknown as ToastMsg) : null;
    case 'ignored':
      return isStr(v.reason) && isNum(v.count) && (v.name === undefined || isStr(v.name)) && (v.detail === undefined || isStr(v.detail)) &&
        (v.offer === undefined || (isObj(v.offer) && isStr(v.offer.action) && isStr(v.offer.nonce)))
        ? (v as unknown as IgnoredMsg)
        : null;
    case 'bye':
      return isStr(v.reason) ? (v as unknown as ByeMsg) : null;
    default:
      return null;
  }
}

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
 * The presence as a control, as in the app's conversation screen: a press
 * (click, Enter, Space) does what the host says a press does now
 * (`presence.press`: stop the answer, retry, wake, finish what the user
 * is saying and answer now, pause or resume listening) and sends `press` on `host-presence` with that action, so the
 * host acts only if it still holds. Escape on the page stops a running
 * answer and nothing else (see `StageApp`).
 *
 * Only real gestures count (`isTrusted`); a `custom` frame cannot reach
 * here (its messages are `custom`, its keys stay in its own document).
 * The animation answers at once (`pressedState`, a short pulse) and the
 * host's next `presence` message sets it right; without one it goes back.
 */
import {t} from '../i18n';
import {PRESS_ACTIONS, type PresenceState, type PressAction} from '../protocol';

/** After a press, further presses wait this long (a double click is one press). */
export const REARM_MS = 600;
/** The pressed look waits this long for the host's answer, then goes back. */
export const HOLD_MS = 1500;

/** When the host did not say (an older host): a guess from the state alone. */
export function pressOfState(s: PresenceState): PressAction {
  switch (s) {
    case 'transcribing':
    case 'thinking':
    case 'tool':
    case 'speaking':
    case 'loading':
      return 'stop';
    case 'blocked':
      return 'retry';
    case 'sleeping':
      return 'wake';
    case 'hearing':
      return 'finish';
    case 'paused':
      return 'resume';
    default:
      return 'pause';
  }
}

/** What the animation shows at once after a press, until the host answers. */
export function pressedState(a: PressAction): PresenceState {
  switch (a) {
    case 'pause':
      return 'paused';
    // What was said goes to be transcribed at once.
    case 'finish':
      return 'transcribing';
    case 'wake':
    case 'resume':
      return 'waiting';
    default:
      return 'idle';
  }
}

export interface ControlHooks {
  /** Sends the press (the `host-presence` event) with the action shown. */
  send(a: PressAction): void;
  /** Draws a state (the host's, or the pressed look). */
  show(s: PresenceState): void;
}

export class PresenceControl {
  private state: PresenceState = 'idle';
  private press: PressAction = 'pause';
  private label: HTMLElement;
  private about = '';
  private quietUntil = 0;
  private hold: ReturnType<typeof setTimeout> | null = null;
  private pulse: ReturnType<typeof setTimeout> | null = null;

  constructor(
    readonly el: HTMLElement,
    private hooks: ControlHooks,
    private now: () => number = () => performance.now(),
  ) {
    el.setAttribute('role', 'button');
    el.setAttribute('tabindex', '0');
    this.label = document.createElement('span');
    this.label.className = 'visually-hidden';
    el.append(this.label);
    el.addEventListener('click', (e) => {
      if (e.isTrusted) this.activate();
    });
    el.addEventListener('keydown', (e: KeyboardEvent) => {
      if (!e.isTrusted || (e.key !== 'Enter' && e.key !== ' ')) return;
      e.preventDefault();
      if (!e.repeat) this.activate();
    });
    this.render();
  }

  /** What a press does now. */
  get action(): PressAction {
    return this.press;
  }

  /** The host's `presence` message: the truth, over any pressed look. */
  fromServer(state: PresenceState, press?: string) {
    this.state = state;
    this.press = (PRESS_ACTIONS as readonly string[]).includes(press ?? '')
      ? (press as PressAction)
      : pressOfState(state);
    this.clearHold();
    this.hooks.show(state);
    this.render();
  }

  /** A press: sends it once, and shows it at once. False when ignored (too soon after another). */
  activate(): boolean {
    const at = this.now();
    if (at < this.quietUntil) return false;
    this.quietUntil = at + REARM_MS;
    const a = this.press;
    this.hooks.send(a);
    this.el.classList.remove('is-pressed');
    void this.el.offsetWidth;
    this.el.classList.add('is-pressed');
    if (this.pulse) clearTimeout(this.pulse);
    this.pulse = setTimeout(() => this.el.classList.remove('is-pressed'), 450);
    this.hooks.show(pressedState(a));
    this.clearHold();
    this.hold = setTimeout(() => {
      this.hold = null;
      this.hooks.show(this.state);
    }, HOLD_MS);
    return true;
  }

  /** Escape on the page: stops a running answer, and only that. True when it did. */
  escape(e: {isTrusted: boolean}): boolean {
    if (!e.isTrusted || this.press !== 'stop') return false;
    return this.activate();
  }

  private clearHold() {
    if (this.hold) clearTimeout(this.hold);
    this.hold = null;
  }

  /** What the tooltip says after the press action: the brain in use, which is not drawn as text. */
  setAbout(words: string) {
    this.about = words;
    this.render();
  }

  private render() {
    const words = t().press[this.press];
    this.label.textContent = words;
    this.el.title = this.about ? `${words}
${this.about}` : words;
    this.el.dataset.press = this.press;
  }
}

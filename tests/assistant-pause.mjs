// Browser mock at /?mock=ready&assistant=ready, with the Conversation tab open.
import * as api from '/src/lib/api.ts';
import {isTauri} from '/src/lib/env.ts';
import {strings} from '/src/i18n/index.ts';

async function waitFor(predicate) {
  const until = performance.now() + 5000;
  while (!(await predicate())) {
    if (performance.now() >= until) throw Error('Timed out waiting for the assistant');
    await new Promise(resolve => setTimeout(resolve, 20));
  }
}

export async function check() {
  if (isTauri || !location.search.includes('mock=ready')) throw Error('Requires the browser mock');
  const frame = document.querySelector('.stage-frame');
  const button = () => document.querySelector('.assistant-title-row button');
  await waitFor(async () => (await api.getHandsFree()).micOpen);
  const url = frame.src;
  try {
    frame.src = 'about:blank';
    const turn = api.sendAssistantText('Test');
    await waitFor(async () => (await api.getAssistantStatus()).phase !== 'idle');
    button().click();
    if ((await turn).outcome !== 'cancelled') throw Error('The answer continued after Pause');
    const paused = await api.getHandsFree();
    if (!paused.userPaused || paused.micOpen || paused.state !== 'off') throw Error('Microphone still listening');
    await api.setHandsFree(true, true);
    if (!(await api.getHandsFree()).userPaused) throw Error('Automatic startup overrode Pause');
    await waitFor(() => !button().disabled && button().textContent.includes(strings.chat.resumeListening));
    button().click();
    await waitFor(async () => (await api.getHandsFree()).micOpen);
    return 'Pause and resume passed with the conversation frame disconnected';
  } finally {
    frame.src = url;
  }
}

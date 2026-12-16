// With npm run dev running, open /?mock=ready&zonos=removed&install=pending
// in a browser and run await (await import('/tests/voice-model-sync.mjs')).check().
import {answerModelInstallRequest, getModelInstallRequest, installModel, removeModel} from '/src/lib/api.ts';
import {isTauri} from '/src/lib/env.ts';
import {strings} from '/src/i18n/index.ts';

async function waitFor(description, check) {
  const deadline = performance.now() + 5000;
  while (!check()) {
    if (performance.now() >= deadline) throw new Error(description);
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
}

export async function check() {
  if (isTauri || new URLSearchParams(location.search).get('mock') !== 'ready') {
    throw new Error('This test needs the browser mock.');
  }
  const request = await getModelInstallRequest();
  if (request?.modelId !== 'zonos3-mini') throw new Error('Start with a fresh pending install.');
  const picker = () => document.querySelector('.studio .voice-picker select');
  await waitFor('Generate should show the existing ZONOS voice', () =>
    [...(picker()?.options ?? [])].some((option) => option.text.includes('ZONOS3-Mini')));
  const select = picker();
  select.value = [...select.options].find((option) => option.text.includes('ZONOS3-Mini')).value;
  select.dispatchEvent(new Event('change', {bubbles: true}));
  const draft = document.querySelector('.studio textarea');
  Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(draft, 'Bonjour.');
  draft.dispatchEvent(new Event('input', {bubbles: true}));
  const generate = document.querySelector('.composer .button-primary');
  await waitFor('The selected voice should start unavailable', () => generate.disabled &&
    document.querySelector('.studio .notice'));
  // A stage approval calls the backend directly. No React install callback runs.
  await answerModelInstallRequest(request.id, true);
  await waitFor('Generate should enable without leaving the screen', () =>
    !generate.disabled && !document.querySelector('.studio .notice') && draft.value === 'Bonjour.');

  const label = () => [...document.querySelectorAll('.model-row-tts')]
    .find((row) => row.querySelector('.model-row-title')?.textContent.includes('Kokoro'))
    ?.querySelector('.tag')?.textContent;
  const missing = strings.newVoice.modelNotInstalled;
  await waitFor('Kokoro should initially be absent', () => label() === missing);
  await installModel('kokoro');
  await waitFor('The model list should show the completed install', () => label() === strings.models.installed);
  await removeModel('kokoro');
  await waitFor('The model list should show the removal', () => label() === missing);
  return 'Voice model sync passed';
}

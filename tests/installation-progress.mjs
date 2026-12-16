// Run in the browser mock at /?mock=ready&zonos=removed&install=pending&fail=install-model&speed=4
import * as api from '/src/lib/api.ts';
import {isTauri} from '/src/lib/env.ts';
import {strings} from '/src/i18n/index.ts';

async function until(check, error) {
  const deadline = performance.now() + 5000;
  while (!check()) {
    if (performance.now() > deadline) throw new Error(error);
    await new Promise(resolve => setTimeout(resolve, 10));
  }
}
const expect = (ok, message) => { if (!ok) throw new Error(message); };
export async function check() {
  if (isTauri || !location.search.includes('mock=ready')) throw new Error('Needs the browser mock');
  const events = [];
  const stop = await api.onInstallationStatus(s => events.push(s));
  const bar = () => document.querySelector('.installation-progress progress');
  const banner = () => document.querySelector('.request-banner-text')?.textContent ?? '';
  const last = () => events.at(-1);
  const id = 'kokoro';
  try {
    const request = await api.getModelInstallRequest();
    expect(request, 'A pending stage request is required');
    await api.answerModelInstallRequest(request.id, true).then(() => {throw Error('Expected failure')}, () => {});
    expect(last()?.phase === 'failed', 'An interrupted download should fail');
    await until(() => banner().includes(last().detail), 'Missing failure detail');

    const cancelled = api.installModel(id).then(() => {throw Error('Expected cancellation')}, () => {});
    await until(() => bar()?.hasAttribute('value') && bar().value > 0, 'Missing download progress');
    await api.cancelModelInstall();
    await cancelled;
    expect(last()?.phase === 'cancelled', 'Missing cancellation');
    await until(() => banner().includes(strings.assistant.installPhases.cancelled), 'Missing cancellation notice');

    const success = api.installModel(id);
    await until(() => last()?.phase === 'installing' && bar() && !bar().hasAttribute('value'),
      'Dependency install should show indeterminate progress');
    expect((await api.getInstallationStatus()).phase === 'installing', 'Snapshot should include a running install');
    await success;
    expect(last()?.phase === 'installed', 'Missing successful completion');
    await until(() => banner().includes(strings.assistant.installDone(last().name)), 'Missing completion notice');
    expect(events.filter(s => s.phase === 'installed').length === 1, 'Only the successful install should notify');
    expect(events.every((s, i) => !i || s.revision > events[i - 1].revision), 'Out-of-order state');
    return 'Installation progress passed (failure, cancellation, resume, dependencies and success)';
  } finally { stop(); }
}

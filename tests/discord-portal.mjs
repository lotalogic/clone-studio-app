// Exercise the fixed portal script on a synthetic, offline document.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {pathToFileURL} from 'node:url';

const root = resolve(import.meta.dirname, '..');
const browser = process.env.TEST_BROWSER || '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
const tmp = mkdtempSync(join(root, '.portal-fixture-'));
try {
  const script = readFileSync(join(root, 'crates/server/src/workflows/settings/discord_portal.js'), 'utf8');
  const controls = readFileSync(join(root, 'src-tauri/src/page_controls.js'), 'utf8');
  const page = join(tmp, 'test.html');
  writeFileSync(page, `<!doctype html><body><main></main><script>
    const locationStub = {origin: 'https://example.org', pathname: '/developers/applications'};
    const portal = (location => ${script})(locationStub);
    const control = (location => ${controls})(locationStub);
    const words = {new:['New Application'], create:['Create'], copy:['Copy'], reset:['Reset Token'], fresh:true};
    const started = Date.now() - 1000;
    const run = (phase, app) => portal({phase, app, words, started});
    const main = document.querySelector('main');
    let clicks = 0;
    main.addEventListener('click', e => { if (e.target.tagName === 'BUTTON') clicks++; });
    main.innerHTML = '<button>New Application</button>';
    const checks = [run('start').state === 'wait' && clicks === 0];
    locationStub.origin = 'https://discord.com';
    checks.push(run('start').state === 'form' && clicks === 1);
    main.innerHTML = '<div role="dialog"><input type="text"><input type="checkbox"><button>Create</button></div>';
    checks.push(run('form').state === 'terms' && main.querySelector('input').value === 'Clone Studio');
    checks.push(run('terms').state === 'wait' && clicks === 1);
    main.querySelector('[type=checkbox]').checked = true;
    checks.push(run('terms').state === 'submitted' && clicks === 2);
    const snowflake = ms => String(BigInt(ms - 1420070400000) << 22n);
    const id = snowflake(Date.now());
    locationStub.pathname += '/' + snowflake(started - 10000);
    checks.push(run('submitted').state === 'wait');
    locationStub.pathname = '/developers/applications/' + id;
    checks.push(run('submitted').app === id);
    locationStub.pathname += '/bot';
    main.innerHTML = '<button>Reset Token</button>';
    checks.push(run('created', '0').state === 'wait' && clicks === 2);
    checks.push(run('created', id).state === 'authorize' && clicks === 3);
    checks.push(run('authorize', id).state === 'wait' && clicks === 3);
    const fake = btoa(id).replace(/=+$/, '') + '.' + 'x'.repeat(6) + '.' + 'y'.repeat(32);
    main.innerHTML = '<button>Copy</button><div class="token"><span>' + fake + '</span> <button>Copy</button></div>';
    checks.push(control({action:'inspect'}) === null);
    checks.push(run('authorize', id).token === fake);
    checks.push(run('authorize', '0').state === 'wait');
    locationStub.pathname = '/oauth2/authorize';
    checks.push(control({action:'inspect'}) === null);
    document.body.textContent = JSON.stringify(checks);
  </script>`);
  const dom = execFileSync(browser, ['--headless', '--disable-gpu', '--no-first-run',
    '--disable-background-networking', '--user-data-dir=' + join(tmp, 'profile'),
    '--dump-dom', pathToFileURL(page).href], {encoding: 'utf8', timeout: 30000, stdio: ['ignore', 'pipe', 'ignore']});
  const checks = JSON.parse(dom.match(/<body>(\[.*?\])/s)?.[1] ?? '[]');
  assert.deepEqual(checks, Array(14).fill(true));
  console.log('Discord portal: 14 checks passed');
} finally {
  rmSync(tmp, {recursive: true, force: true, maxRetries: 5});
}

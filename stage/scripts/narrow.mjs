// The stage page in the assistant's side panel (beside a web page): every
// step fixture the backend writes (crates/server/tests/stage_fixtures/server/)
// rendered at 380 px wide must fit: no horizontal scroll, no element past
// the right edge, no action button cut, the presence over no control. `npm run stage:narrow` (Node 24);
// serves the page with the installed Vite (its `?demo=backend&f=` player)
// and drives this Mac's own Chrome headless through the DevTools protocol.
// Downloads nothing; needs Google Chrome in /Applications.
import {spawn} from 'node:child_process';
import {existsSync, mkdtempSync, readdirSync, rmSync, statSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {dirname, join, relative, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {createServer} from 'vite';

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, '../..');
const WIDTH = Number(process.env.STAGE_NARROW_WIDTH || 380);
const HEIGHT = 820;
const CHROME = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
if (!existsSync(CHROME)) {
  console.log('stage narrow: Google Chrome not found, skipped');
  process.exit(0);
}

const fixturesDir = join(repo, 'crates/server/tests/stage_fixtures/server');
const names = [];
const walk = (d) => {
  for (const f of readdirSync(d)) {
    const p = join(d, f);
    if (statSync(p).isDirectory()) walk(p);
    else if (f.endsWith('.json')) names.push(relative(fixturesDir, p).replace(/\.json$/, ''));
  }
};
walk(fixturesDir);
names.sort();

const server = await createServer({configFile: join(repo, 'stage/vite.config.ts'), root: join(repo, 'stage'), logLevel: 'error', server: {port: 0, strictPort: false}});
await server.listen();
const base = server.resolvedUrls.local[0];

const profile = mkdtempSync(join(tmpdir(), 'stage-narrow-'));
const port = 9400 + Math.floor(Math.random() * 400);
const chrome = spawn(CHROME, ['--headless=new', `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`,
  `--window-size=${WIDTH},${HEIGHT}`, '--hide-scrollbars', '--no-first-run', 'about:blank'], {stdio: 'ignore'});
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let target;
for (let i = 0; i < 60 && !target; i++) {
  await sleep(200);
  try {
    target = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === 'page');
  } catch {}
}
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let id = 0;
const pending = new Map();
ws.onmessage = (m) => {
  const d = JSON.parse(m.data);
  if (d.id && pending.has(d.id)) {
    pending.get(d.id)(d.result ?? d.error);
    pending.delete(d.id);
  }
};
const send = (method, params = {}) => new Promise((r) => {
  pending.set(++id, r);
  ws.send(JSON.stringify({id, method, params}));
});
const ev = async (expression) => (await send('Runtime.evaluate', {expression, awaitPromise: true, returnByValue: true})).result?.value;
await send('Page.enable');
await send('Emulation.setDeviceMetricsOverride', {width: WIDTH, height: HEIGHT, deviceScaleFactor: 1, mobile: false});

// What sticks out: the page scrolls sideways, or a visible element ends
// past the right edge (or starts before the left), ignoring what clips it.
const PROBE = `(() => {
  const w = innerWidth;
  const out = [];
  const name = (el) => (el.getAttribute('class') || el.tagName).split(' ')[0];
  if (document.scrollingElement.scrollWidth > w + 1) out.push('page scrolls sideways (' + document.scrollingElement.scrollWidth + ' px)');
  const all = [...document.querySelectorAll('.stage-scene, .stage-scene *, .trusted-dialog, .trusted-dialog *')];
  for (const el of all) {
    const s = getComputedStyle(el);
    // A box that scrolls sideways (a horizontal scrollbar in the panel).
    if (/(auto|scroll)/.test(s.overflowX) && el.scrollWidth > el.clientWidth + 1 && el.clientWidth > 0) {
      out.push(name(el) + ' scrolls sideways (' + el.scrollWidth + ' > ' + el.clientWidth + ')');
    }
  }
  // An action or a field reaching past the edge.
  for (const el of document.querySelectorAll('.stage-scene button, .stage-scene input, .stage-scene [role=button], .stage-scene [role=slider], .trusted-dialog button, .trusted-dialog input')) {
    const r = el.getBoundingClientRect();
    if (!r.width || !r.height || getComputedStyle(el).visibility === 'hidden') continue;
    if (r.right > w + 1 || r.left < -1) out.push(name(el) + ' at ' + Math.round(r.left) + '..' + Math.round(r.right));
  }
  // The presence (the voice animation) never covers an action or a field.
  const presence = document.querySelector('.presence');
  if (presence && presence.getClientRects().length) {
    const p = presence.getBoundingClientRect();
    for (const el of document.querySelectorAll('.stage-scene button, .stage-scene input, .stage-scene textarea, .stage-scene [contenteditable], .stage-scene [role=button]')) {
      if (presence.contains(el)) continue;
      const r = el.getBoundingClientRect();
      if (!r.width || !r.height || getComputedStyle(el).visibility === 'hidden') continue;
      if (r.left < p.right - 1 && r.right > p.left + 1 && r.top < p.bottom - 1 && r.bottom > p.top + 1) {
        out.push('the presence covers ' + name(el));
        break;
      }
    }
  }
  // The install strip, when shown, covers nothing of the scene (it is in
  // the page's flow above it), nor the back/forward pair or the corner.
  const strip = document.querySelector('.stage-install');
  const stripShown = !!strip && !strip.hidden && strip.getClientRects().length > 0;
  if (stripShown) {
    const s = strip.getBoundingClientRect();
    if (s.right > w + 1 || s.left < -1) out.push('the install strip at ' + Math.round(s.left) + '..' + Math.round(s.right));
    const others = [...document.querySelectorAll('.stage-scene *, .stage-nav:not([hidden]) button, .stage-corner .presence')];
    for (const el of others) {
      if (el.children.length && !el.matches('button, input, [role=button], .presence')) continue;
      const r = el.getBoundingClientRect();
      if (!r.width || !r.height || getComputedStyle(el).visibility === 'hidden') continue;
      if (r.left < s.right - 1 && r.right > s.left + 1 && r.top < s.bottom - 1 && r.bottom > s.top + 1) {
        out.push('the install strip covers ' + name(el));
        break;
      }
    }
  }
  return {out: out.slice(0, 5), nodes: all.length - 1, presence: !!presence && presence.getClientRects().length > 0, strip: stripShown};
})()`;

// What each install fixture must show: the step showing the install has
// the one display (no strip); a step that does not, the strip.
const STRIP = {'install/step_no_strip': false, 'install/choice_with_strip': true};

let failed = 0;
let checked = 0;
// The install fixtures also in the dark theme and right to left.
const runs = names.flatMap((n) => (n.startsWith('install/') ? [[n, 'theme=light'], [n, 'theme=dark&ui=ar']] : [[n, 'theme=light']]));
for (const [n, look] of runs) {
  await send('Page.navigate', {url: `${base}?demo=backend&f=${encodeURIComponent(n)}&${look}`});
  await sleep(900);
  const r = await ev(PROBE);
  if (!r || r.nodes === 0) continue; // not a scene (presence, audio…)
  checked++;
  if (n in STRIP && r.strip !== STRIP[n]) r.out.push(STRIP[n] ? 'the install strip is not shown' : 'the install is shown twice (the strip over its step)');
  if (r.out.length) {
    failed++;
    console.log(`FAIL ${n} (${look}): ${r.out.join('; ')}`);
  } else if (process.env.STAGE_NARROW_VERBOSE) {
    console.log(`ok   ${n} (${look}, ${r.nodes} nodes${r.presence ? ', presence shown' : ''}${r.strip ? ', strip' : ''})`);
  }
}
ws.close();
const gone = new Promise((r) => chrome.once('exit', r));
chrome.kill();
await Promise.race([gone, sleep(3000)]);
await server.close();
try {
  rmSync(profile, {recursive: true, force: true, maxRetries: 5, retryDelay: 200});
} catch {}
console.log(`stage narrow (${WIDTH} px): ${checked - failed} of ${checked} scenes fit`);
process.exit(failed ? 1 : 0);

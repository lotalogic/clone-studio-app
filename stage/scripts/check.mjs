// Offline checks for the stage page (`npm run stage:check`, Node 24, no
// downloads): bundles stage/scripts/entry.ts with the installed Vite into
// a temporary folder, installs a small DOM stub, and checks the pure logic
// and the renderer. Also parses every JSON fixture the backend writes in
// crates/server/tests/stage_fixtures/, when there are any.
import assert from 'node:assert/strict';
import {mkdtempSync, readdirSync, readFileSync, existsSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {dirname, join, resolve} from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {build} from 'vite';
import {installDom} from './dom-stub.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, '../..');
const out = mkdtempSync(join(tmpdir(), 'stage-check-'));

await build({
  configFile: false,
  logLevel: 'warn',
  root: resolve(here, '..'),
  build: {
    outDir: out,
    emptyOutDir: true,
    minify: false,
    lib: {entry: resolve(here, 'entry.ts'), formats: ['es'], fileName: 'checks'},
  },
});
const {Event} = installDom();
const file = readdirSync(out).find((f) => f.startsWith('checks'));
const S = await import(pathToFileURL(join(out, file)).href);
rmSync(out, {recursive: true, force: true});

let passed = 0;
const failures = [];
const test = (name, fn) => {
  try {
    fn();
    passed++;
  } catch (e) {
    failures.push(`${name}: ${e.message}`);
  }
};

const node = (type, id, props, children) => ({id, type, ...(props ? {props} : {}), ...(children ? {children} : {})});

test('brain and models messages validate, model cards render plain text, and clicks require trust', () => {
  S.setLocale('en');
  assert.equal(S.MODELS_ACTION_ID, 'host-models');
  const brain = {provider: 'codex-cli', icon: 'chatgpt', name: 'Codex', model: 'GPT-5.5 Codex'};
  assert.deepEqual(S.checkServerMessage({type: 'brain', brain}), {type: 'brain', brain});
  assert.deepEqual(S.checkServerMessage({type: 'brain', brain: null}), {type: 'brain', brain: null});
  assert.equal(S.checkServerMessage({type: 'brain', brain: {provider: 'local'}}), null);
  assert.equal(S.checkServerMessage({type: 'brain', brain: {...brain, icon: 3}}), null);
  assert.deepEqual(S.checkServerMessage({type: 'brain', brain: {...brain, effort: 'high'}}), {type: 'brain', brain: {...brain, effort: 'high'}});
  assert.equal(S.checkServerMessage({type: 'brain', brain: {...brain, effort: 3}}), null);
  // A host that names no icon is still understood.
  const {icon: _, ...bare} = brain;
  assert.deepEqual(S.checkServerMessage({type: 'brain', brain: bare}), {type: 'brain', brain: bare});

  // `models` message validation.
  const stt = {id: 'nemotron-3.5-asr', name: 'Nemotron 3.5 ASR', installed: true};
  const tts = {id: 'zonos3-mini', name: 'ZONOS3-Mini', installed: true};
  assert.deepEqual(S.checkServerMessage({type: 'models', stt, tts}), {type: 'models', stt, tts});
  assert.deepEqual(S.checkServerMessage({type: 'models', stt: null, tts: null}), {type: 'models', stt: null, tts: null});
  assert.equal(S.checkServerMessage({type: 'models', stt: {id: 'a', name: 'A'}, tts: null}), null);
  assert.equal(S.checkServerMessage({type: 'models', stt: null, tts: 'bad'}), null);

  // Presence tooltip summary stays plain text without drawing over the animation.
  assert.equal(S.brainAbout(brain), 'Codex · GPT-5.5 Codex');
  assert.equal(S.brainAbout({...brain, effort: 'high'}), 'Codex · GPT-5.5 Codex · high');
  assert.equal(S.brainAbout({...brain, model: ''}), 'Codex');
  assert.equal(S.brainAbout(null), '');

  // Three model cards above the presence: ear (STT), brain (LLM), mouth (TTS).
  const pressed = [];
  const bar = new S.ModelCardsBar((k) => pressed.push(k));
  const buttons = [...bar.el.children];
  assert.equal(buttons.length, 3);
  assert.deepEqual(buttons.map((b) => b.dataset.kind), ['stt', 'brain', 'tts']);
  assert.ok(buttons.every((b) => b.tagName === 'BUTTON' && b.querySelector('svg')));

  bar.setModels(stt, tts);
  bar.setBrain({...brain, effort: 'high'});
  assert.equal(buttons[0].querySelector('.stage-model-name').textContent, 'Nemotron 3.5 ASR');
  assert.equal(buttons[0].dataset.state, undefined);
  assert.equal(buttons[1].querySelector('.stage-model-name').textContent, 'GPT-5.5 Codex');
  assert.equal(buttons[1].querySelector('.stage-model-sub-text').textContent, 'Intelligence');
  assert.equal(buttons[1].querySelector('.stage-model-effort').textContent, 'high');
  assert.equal(buttons[1].querySelector('.stage-model-mark').hidden, false);
  assert.equal(buttons[2].querySelector('.stage-model-name').textContent, 'ZONOS3-Mini');

  // Loading state shows feedback and blocks duplicate clicks until cleared.
  bar.setLoading('brain');
  assert.equal(buttons[1].dataset.loading, 'true');
  assert.equal(buttons[1].getAttribute('aria-busy'), 'true');
  assert.equal(buttons[1].disabled, true);
  assert.equal(buttons[1].querySelector('.stage-model-sub-text').textContent, 'Loading…');
  assert.equal(buttons[0].disabled, true);
  buttons[1].dispatchEvent({type: 'click', isTrusted: true});
  assert.deepEqual(pressed, []);
  bar.setLoading(null);
  assert.equal(buttons[1].dataset.loading, undefined);
  assert.equal(buttons[1].disabled, false);
  assert.equal(buttons[1].querySelector('.stage-model-sub-text').textContent, 'Intelligence');

  // Untrusted click ignored; trusted clicks dispatch each card's kind.
  buttons[0].dispatchEvent({type: 'click', isTrusted: false});
  assert.deepEqual(pressed, []);
  for (const b of buttons) b.dispatchEvent({type: 'click', isTrusted: true});
  assert.deepEqual(pressed, ['stt', 'brain', 'tts']);

  // Not-installed and unconfigured states, and literal plain-text rendering.
  bar.setModels({id: 'w', name: '<script>x</script>', installed: false}, null);
  bar.setBrain(null);
  assert.equal(buttons[0].dataset.state, 'missing');
  assert.equal(buttons[0].querySelector('.stage-model-sub-text').textContent, 'Not installed');
  assert.equal(buttons[0].querySelector('.stage-model-name').textContent, '<script>x</script>');
  assert.equal(buttons[0].querySelector('script'), null);
  assert.equal(buttons[1].dataset.state, 'missing');
  assert.equal(buttons[1].querySelector('.stage-model-name').textContent, 'Not configured');
  assert.equal(buttons[2].dataset.state, 'missing');
  assert.equal(buttons[2].querySelector('.stage-model-name').textContent, 'Not configured');

  // Locale refresh updates accessible names and labels.
  S.setLocale('fr');
  bar.refreshLocale();
  assert.equal(bar.el.getAttribute('aria-label'), 'Modèles actifs');
  assert.equal(buttons[0].querySelector('.stage-model-sub-text').textContent, 'Non installé');
  assert.equal(buttons[1].querySelector('.stage-model-name').textContent, 'Non configuré');

  // Optional 4th Actions card on the same row: trusted clicks only, localized.
  let actionsPressed = 0;
  const barWithActions = new S.ModelCardsBar((k) => pressed.push(k), () => { actionsPressed += 1; });
  const four = [...barWithActions.el.children];
  assert.equal(four.length, 4);
  assert.deepEqual(four.map((b) => b.dataset.kind), ['stt', 'brain', 'tts', 'actions']);
  assert.equal(four[3].querySelector('.stage-model-name').textContent, 'Actions');
  four[3].dispatchEvent({type: 'click', isTrusted: false});
  assert.equal(actionsPressed, 0);
  four[3].dispatchEvent({type: 'click', isTrusted: true});
  assert.equal(actionsPressed, 1);
  S.setLocale('en');
});

test('every provider icon the server may name is drawn: marks in their colours, the others as lines', () => {
  const marks = ['claude', 'chatgpt', 'gemini', 'antigravity', 'opencode', 'grok', 'copilot'];
  const neutral = ['chip', 'endpoint', 'brain'];
  for (const name of [...marks, ...neutral]) assert.ok(S.hasIcon(name), name);
  assert.deepEqual(Object.keys(S.MARKS).sort(), [...marks].sort());
  for (const name of marks) {
    assert.ok(S.iconMark(name), name);
    assert.equal(S.iconShape(name), null, `${name}: a mark, not a line icon`);
    const svg = S.icon(name, 24);
    assert.equal(svg.getAttribute('viewBox'), S.MARKS[name].viewBox);
    assert.ok(svg.children.length > 0, name);
    // Its own fills: nothing is inherited from a `fill` or `stroke` of the element.
    assert.equal(svg.getAttribute('fill'), null);
    assert.equal(svg.getAttribute('stroke'), null);
  }
  for (const name of neutral) {
    assert.equal(S.iconMark(name), null);
    assert.equal(S.icon(name, 24).getAttribute('stroke'), 'currentColor');
  }
  // One colour by nature: the text colour, so they read on both themes.
  const doc = (name, uid = 'a') => S.markDocument(S.MARKS[name], {ink: '#123456', soft: '0.3', uid});
  for (const name of ['chatgpt', 'grok', 'copilot', 'opencode']) {
    assert.ok(doc(name).includes('fill="#123456"'), name);
    assert.ok(!/fill="#(?!123456)/.test(doc(name)), `${name}: no fixed colour`);
  }
  assert.ok(doc('opencode').includes('fill-opacity="0.3"'));
  // Brand colours as the sources give them, untouched by the text colour.
  assert.ok(doc('claude').includes('fill="#D97757"') && !doc('claude').includes('#123456'));
  assert.ok(doc('gemini').includes('fill="#3186FF"') && doc('gemini').includes('stop-color="#F94543"'));
  assert.ok(doc('antigravity').includes('fill="#3186FF"') && doc('antigravity').includes('feGaussianBlur'));
  // Two drawings of one mark never share a gradient, mask or filter id.
  for (const name of ['gemini', 'antigravity']) {
    const ids = (d) => [...d.matchAll(/ id="([^"]+)"/g)].map((m) => m[1]);
    const [a, b] = [ids(doc(name, 'a')), ids(doc(name, 'b'))];
    assert.ok(a.length > 0 && a.every((id) => id.startsWith('a-')) && !a.some((id) => b.includes(id)), name);
    assert.ok(!doc(name).includes('@'), `${name}: every reference resolved`);
    for (const ref of doc(name, 'a').matchAll(/url\(#([^)]+)\)/g)) assert.ok(a.includes(ref[1]), `${name}: ${ref[1]}`);
  }
  const [one, two] = [S.icon('gemini', 24), S.icon('gemini', 24)];
  const firstId = (svg) => svg.querySelector('linearGradient').getAttribute('id');
  assert.notEqual(firstId(one), firstId(two));
  // Fixed data: no script, handler, link or foreign content in any mark.
  for (const name of marks) assert.ok(!/<script|<foreignObject|<image|<use|href=| on[a-z]+=/i.test(doc(name)), name);
  // The window draws the neutral icons from its own copy of the paths, the marks from the same file.
  const copy = readFileSync(new URL('../../src/components/BrainIcon.tsx', import.meta.url), 'utf8');
  for (const name of neutral) assert.ok(copy.includes(`  ${name}: '${S.iconShape(name).d}',`), `${name}: src/components/BrainIcon.tsx differs`);
  assert.ok(copy.includes("from '../../stage/src/blocks/marks'"));
});

// ------------------------------------------------------------ patches

const base = () =>
  node('stack', 'root', {}, [
    node('heading', 'h', {text: 'A', level: 1}),
    node('stack', 'box', {}, [node('text', 't1', {text: 'one'}), node('text', 't2', {text: 'two'})]),
    node('progress', 'p', {fraction: 0}),
  ]);

test('set merges props and copies only the path', () => {
  const root = base();
  const r = S.applyOps(root, [{op: 'set', id: 'p', props: {fraction: 0.5, label: 'x'}}]);
  assert.ok(r.ok);
  assert.equal(S.findNode(r.root, 'p').props.fraction, 0.5);
  assert.equal(S.findNode(r.root, 'p').props.label, 'x');
  assert.equal(S.findNode(r.root, 'box'), S.findNode(root, 'box'), 'untouched subtree keeps identity');
  assert.notEqual(r.root, root);
  assert.equal(root.children[2].props.fraction, 0, 'the old tree is not mutated');
});

test('replace, remove, append (end and before)', () => {
  let r = S.applyOps(base(), [{op: 'replace', id: 't1', node: node('notice', 'n1', {tone: 'info', text: 'hi'})}]);
  assert.ok(r.ok);
  assert.equal(S.findNode(r.root, 't1'), null);
  assert.equal(S.findNode(r.root, 'n1').type, 'notice');
  r = S.applyOps(r.root, [{op: 'remove', id: 't2'}]);
  assert.deepEqual(S.findNode(r.root, 'box').children.map((c) => c.id), ['n1']);
  r = S.applyOps(r.root, [
    {op: 'append', parent: 'box', node: node('text', 'z', {text: 'z'})},
    {op: 'append', parent: 'box', node: node('text', 'a', {text: 'a'}), before: 'n1'},
  ]);
  assert.deepEqual(S.findNode(r.root, 'box').children.map((c) => c.id), ['a', 'n1', 'z']);
  r = S.applyOps(r.root, [{op: 'remove', id: 'root'}]);
  assert.ok(r.ok);
  assert.equal(r.root, null);
});

test('a missing id fails the whole patch', () => {
  assert.equal(S.applyOps(base(), [{op: 'set', id: 'nope', props: {}}]).ok, false);
  assert.equal(S.applyOps(base(), [{op: 'append', parent: 'box', node: node('text', 'q'), before: 'nope'}]).ok, false);
  assert.equal(S.applyOps(null, [{op: 'remove', id: 'x'}]).ok, false);
});

test('rev: next applies, gap resyncs, old is stale', () => {
  const st = new S.SceneStore();
  assert.equal(st.onPatch({type: 'patch', rev: 1, ops: []}).kind, 'resync', 'no scene yet');
  st.onScene({type: 'scene', rev: 4, root: base()});
  assert.equal(st.onPatch({type: 'patch', rev: 5, ops: [{op: 'set', id: 'p', props: {fraction: 1}}]}).kind, 'applied');
  assert.equal(st.rev, 5);
  assert.equal(st.onPatch({type: 'patch', rev: 7, ops: []}).kind, 'resync');
  assert.equal(st.rev, 5, 'a gap leaves the rev');
  assert.equal(st.onPatch({type: 'patch', rev: 5, ops: []}).kind, 'stale');
  const bad = st.onPatch({type: 'patch', rev: 6, ops: [{op: 'remove', id: 'ghost'}]});
  assert.equal(bad.kind, 'resync', 'a patch that does not apply asks for the scene');
  assert.equal(st.rev, 5);
});

// ------------------------------------------------------------ bands

test('bands decode 24 bytes, refuse others', () => {
  const bytes = Array.from({length: 24}, (_, i) => i * 10);
  const b = S.decodeBands(S.encodeBands(bytes));
  assert.deepEqual(Array.from(b), bytes);
  assert.equal(S.decodeBands(S.encodeBands(bytes.slice(0, 23))), null);
  assert.equal(S.decodeBands(S.encodeBands([...bytes, 1])), null);
  assert.equal(S.decodeBands('***not base64***'), null);
  assert.equal(S.decodeBands('A'.repeat(10_000)), null);
  assert.equal(S.levelToDb(255), 0);
  assert.equal(S.levelToDb(0), -60);
});

// ------------------------------------------------------------ sandbox

test('frame messages: only our windows, opaque origin, our envelope, limits', () => {
  const win = {};
  const frames = new Map([[win, {id: 'anim', tokens: S.LIMITS.burst, at: 0}]]);
  const ok = {stage: 1, kind: 'emit', name: 'hello', value: {a: 1}};
  assert.deepEqual(S.acceptFrameMessage(ok, win, 'null', frames, 0), {id: 'anim', name: 'hello', value: {a: 1}});
  assert.equal(S.acceptFrameMessage(ok, {}, 'null', frames, 0), null, 'unknown source');
  assert.equal(S.acceptFrameMessage(ok, null, 'null', frames, 0), null, 'no source');
  assert.equal(S.acceptFrameMessage(ok, win, 'http://127.0.0.1:9', frames, 0), null, 'not opaque');
  assert.equal(S.acceptFrameMessage({...ok, stage: 2}, win, 'null', frames, 0), null);
  assert.equal(S.acceptFrameMessage({...ok, kind: 'event'}, win, 'null', frames, 0), null);
  assert.equal(S.acceptFrameMessage({...ok, name: 'x y'}, win, 'null', frames, 0), null);
  assert.equal(S.acceptFrameMessage({...ok, name: 'n'.repeat(65)}, win, 'null', frames, 0), null);
  assert.equal(S.acceptFrameMessage({...ok, value: 'v'.repeat(9000)}, win, 'null', frames, 0), null);
  assert.equal(S.acceptFrameMessage('string', win, 'null', frames, 0), null);
  const circular = {};
  circular.self = circular;
  assert.equal(S.acceptFrameMessage({...ok, value: circular}, win, 'null', frames, 0), null);
  // Rate: the burst, then nothing until it refills.
  const fresh = new Map([[win, {id: 'anim', tokens: S.LIMITS.burst, at: 1000}]]);
  let n = 0;
  for (let i = 0; i < 100; i++) if (S.acceptFrameMessage(ok, win, 'null', fresh, 1000)) n++;
  assert.equal(n, S.LIMITS.burst);
  assert.ok(S.acceptFrameMessage(ok, win, 'null', fresh, 1200), 'refilled after 200 ms');
});

test('the frame document puts the CSP and the API before model code', () => {
  const doc = S.frameDocument('<script>evil()</script>');
  const csp = doc.indexOf('Content-Security-Policy');
  const api = doc.indexOf("defineProperty(window, 'stage'");
  const model = doc.indexOf('evil()');
  assert.ok(csp > 0 && csp < api && api < model);
  assert.match(S.FRAME_CSP, /default-src 'none'/);
  assert.match(S.FRAME_CSP, /connect-src 'none'/);
  assert.doesNotMatch(S.FRAME_CSP, /https?:/);
});

// ------------------------------------------------------------ protocol

test('server messages: accepted and refused', () => {
  assert.ok(S.parseServerMessage('{"type":"welcome","protocol":1,"sessionId":"s","locale":"fr","theme":"auto"}'));
  assert.ok(S.parseServerMessage('{"type":"scene","rev":1,"root":null}'));
  assert.ok(S.parseServerMessage('{"type":"patch","rev":2,"ops":[{"op":"set","id":"a","props":{}}]}'));
  assert.equal(S.parseServerMessage('{"type":"patch","rev":2,"ops":[{"op":"zap","id":"a"}]}'), null);
  assert.equal(S.parseServerMessage('{"type":"nope"}'), null);
  // The session's back and forward controls.
  assert.deepEqual(S.parseServerMessage('{"type":"nav","back":true,"forward":false}'), {type: 'nav', back: true, forward: false});
  assert.equal(S.parseServerMessage('{"type":"nav","back":1}'), null);
  assert.equal(S.parseServerMessage('not json'), null);
  assert.ok(S.parseServerMessage('{"type":"audio","source":"mic","bands":"AAAA","level":3}'));
  assert.equal(S.parseServerMessage('{"type":"audio","source":"cam","bands":"AAAA","level":3}'), null);
});

test('backoff grows to 8 s', () => {
  assert.equal(S.backoffMs(0, 0.5), 500);
  assert.equal(S.backoffMs(3, 0.5), 4000);
  assert.equal(S.backoffMs(20, 0.5), 8000);
});

test('every presence state is drawn differently', () => {
  const seen = new Set(S.PRESENCE_STATES.map((s) => JSON.stringify(S.visualOf(s)) + s.replace(/^(idle|waiting|hearing|speaking|sleeping|paused|thinking)$/, '')));
  assert.equal(seen.size, S.PRESENCE_STATES.length);
});

test('range stays within min/max and the clip', () => {
  const o = {durationSecs: 60, minSecs: 3, maxSecs: 20};
  assert.deepEqual(S.clampRange(10, 40, 'end', o), {start: 20, end: 40});
  assert.deepEqual(S.clampRange(10, 11, 'end', o), {start: 8, end: 11});
  assert.deepEqual(S.clampRange(59, 70, 'start', o), {start: 57, end: 60});
  assert.deepEqual(S.clampRange(-5, 4, 'start', o), {start: 0, end: 4});
});

// ------------------------------------------------------------ renderer

const mount = () => {
  const scene = document.createElement('main');
  const trusted = document.createElement('div');
  document.body.replaceChildren(scene, trusted);
  const events = [];
  const ctx = {
    emit: (id, name, value) => events.push({id, name, value}),
    audio: {levelOf: () => 0, listen: () => () => {}},
    sandbox: {create: () => document.createElement('iframe'), reload() {}, forget() {}, count: 0},
  };
  return {r: new S.Renderer(scene, trusted, ctx), scene, trusted, events};
};

test('terminal: literal text, non-live region, and rows retained across patches', () => {
  const {r, scene, events} = mount();
  const lines = ['<script>&</script>', '  <img src=x onerror=alert(1)>'];
  const initial = node('terminal', 'term', {lines, label: 'CLI', cursor: {row: 1, col: 2}});
  r.render(initial);
  const region = scene.querySelector('.b-terminal');
  const pre = region.querySelector('pre');
  const row = pre.querySelector('.b-terminal-row');
  const caret = pre.querySelector('.b-terminal-cursor');
  assert.equal(region.getAttribute('role'), 'region');
  assert.equal(region.getAttribute('aria-label'), 'CLI');
  assert.equal(region.getAttribute('aria-live'), 'off');
  assert.equal(pre.textContent, lines.join('\n'));
  assert.equal(pre.querySelector('script'), null);
  assert.equal(pre.querySelector('img'), null);
  assert.equal(region.querySelector('[tabindex]'), null);
  assert.equal(caret.hidden, false);
  assert.equal(caret.getAttribute('aria-hidden'), 'true');
  const patched = S.applyOps(initial, [{op: 'set', id: 'term', props: {lines: ['&<>'], cursor: null, label: null}}]);
  assert.ok(patched.ok);
  r.render(patched.root);
  assert.equal(scene.querySelector('.b-terminal'), region);
  assert.equal(pre.querySelector('.b-terminal-row'), row);
  assert.equal(pre.textContent, '&<>');
  assert.equal(pre.querySelectorAll('.b-terminal-row').length, 1);
  assert.equal(caret.hidden, true);
  assert.equal(region.getAttribute('aria-label'), null);
  r.render(node('terminal', 'term', {lines: [], cursor: {row: 39, col: 159}}));
  assert.equal(pre.querySelectorAll('.b-terminal-row').length, 0);
  assert.equal(caret.hidden, false);
  assert.deepEqual(events, []);
});

test('terminal: the window\'s close control, where the host offers it, sends close and no key', () => {
  const {r, scene, events} = mount();
  const base = {lines: ['$ '], label: 'Example CLI', interactive: true};
  r.render(node('terminal', 'term', base));
  const btn = scene.querySelector('.b-terminal-close');
  assert.ok(btn, 'the bar holds the control');
  assert.equal(btn.hidden, true, 'not offered: hidden');
  r.render(node('terminal', 'term', {...base, close: 'Close the terminal'}));
  assert.equal(btn.hidden, false);
  assert.equal(btn.getAttribute('aria-label'), 'Close the terminal');
  assert.ok(btn.querySelector('svg'), 'drawn as an icon');
  btn.click();
  assert.deepEqual(events.splice(0).map((e) => [e.id, e.name, e.value]), [['term', 'input', {close: true}]]);
  // Not interactive (a model's terminal, or one starting): no control.
  r.render(node('terminal', 'term', {...base, interactive: false, close: 'Close the terminal'}));
  assert.equal(btn.hidden, true);
  btn.click();
  assert.deepEqual(events, []);
});

test('terminal: the keys, the text and a paste of an interactive terminal are inputs for the host', () => {
  const {r, scene, events} = mount();
  const props = {lines: ['$ '], label: 'Example CLI', cursor: {row: 0, col: 2}, interactive: true,
    link: [{row: 0, col: 0, len: 1}], linkLabel: 'Open the sign-in page'};
  r.render(node('terminal', 'term', props));
  const el = scene.querySelector('.b-terminal');
  // A window: the title is the node's label, the discs are decoration,
  // and the grid stays left to right.
  assert.equal(el.querySelector('.b-terminal-title').textContent, 'Example CLI');
  assert.equal(el.querySelector('.b-terminal-dots').getAttribute('aria-hidden'), 'true');
  assert.equal(el.querySelector('.b-terminal-dots').querySelector('button'), null);
  assert.equal(el.getAttribute('dir'), 'ltr');
  const field = el.querySelector('.b-terminal-field');
  assert.ok(field);
  const sent = () => events.splice(0).map((e) => {
    assert.equal(e.id, 'term');
    assert.equal(e.name, 'input');
    return e.value;
  });
  const key = (k, mods = {}) => {
    const e = new Event('keydown', {key: k, ...mods});
    field.dispatchEvent(e);
    return e.defaultPrevented;
  };
  // Every key the terminal takes is taken from the page: nothing scrolls.
  for (const [k, name] of [['ArrowUp', 'Up'], ['ArrowDown', 'Down'], ['ArrowLeft', 'Left'], ['ArrowRight', 'Right'],
    ['Enter', 'Enter'], ['Escape', 'Escape'], ['Backspace', 'Backspace'], ['Delete', 'Delete'], ['Tab', 'Tab'],
    ['Home', 'Home'], ['End', 'End'], ['PageUp', 'PageUp'], ['PageDown', 'PageDown']]) {
    assert.equal(key(k), true, k);
    assert.deepEqual(sent(), [{key: name}], k);
  }
  assert.equal(key('Tab', {shiftKey: true}), true);
  assert.deepEqual(sent(), [{key: 'BackTab'}]);
  for (const c of ['c', 'd', 'u', 'w']) {
    assert.equal(key(c, {ctrlKey: true}), true);
    assert.deepEqual(sent(), [{ctrl: c}]);
  }
  // Left to the browser: a character (it comes as text), a paste, AltGr,
  // the Command key.
  for (const [k, mods] of [['a', {}], [' ', {}], ['v', {ctrlKey: true}], ['Insert', {shiftKey: true}],
    ['e', {ctrlKey: true, altKey: true}], ['c', {metaKey: true}]]) {
    assert.equal(key(k, mods), false, k);
  }
  assert.deepEqual(sent(), []);
  // Text as the browser composed it: typed, then through an input method.
  field.value = 'é';
  field.dispatchEvent(new Event('input'));
  assert.deepEqual(sent(), [{text: 'é'}]);
  assert.equal(field.value, '');
  field.dispatchEvent(new Event('compositionstart'));
  field.value = 'に';
  field.dispatchEvent(new Event('input'));
  assert.deepEqual(sent(), [], 'nothing while composing');
  field.value = '日本';
  field.dispatchEvent(new Event('compositionend'));
  assert.deepEqual(sent(), [{text: '日本'}]);
  field.dispatchEvent(new Event('input'));
  assert.deepEqual(sent(), [], 'sent once');
  // A long text is cut on characters.
  field.value = '\u{1F600}'.repeat(65);
  field.dispatchEvent(new Event('input'));
  assert.deepEqual(sent().map((v) => Array.from(v.text).length), [64, 1]);
  // A paste: the clipboard's text, two lines as they are (the host sends
  // the line end the program expects), and nothing typed into the field.
  const paste = new Event('paste');
  paste.clipboardData = {getData: (t) => (t === 'text/plain' ? 'one\ntwo' : '')};
  field.dispatchEvent(paste);
  assert.equal(paste.defaultPrevented, true);
  assert.deepEqual(sent(), [{paste: 'one\ntwo'}]);
  // A key pressed while the focus is elsewhere in the page (the scene's
  // scrolling root has it after a swap) is the terminal's too, taken
  // before the page scrolls on it.
  const stray = new Event('keydown', {key: 'ArrowDown', bubbles: true});
  stray.target = document.body;
  for (const l of document.captured.filter((l) => l.type === 'keydown')) l.fn(stray);
  assert.equal(stray.defaultPrevented, true);
  assert.deepEqual(sent(), [{key: 'Down'}]);
  // The link's cells are one control; a press asks the host, with no address.
  const link = el.querySelector('.b-terminal-link');
  assert.equal(link.getAttribute('aria-label'), 'Open the sign-in page');
  link.click();
  assert.deepEqual(sent(), [{link: true}]);
  // The pure parts.
  assert.deepEqual(S.terminalKey({key: 'c', ctrlKey: true, shiftKey: false, altKey: false, metaKey: false}, true), 'copy');
  assert.deepEqual(S.terminalKey({key: 'C', ctrlKey: true, shiftKey: true, altKey: false, metaKey: false}, false), 'copy');
  assert.equal(S.terminalKey({key: 'ArrowUp', ctrlKey: false, shiftKey: false, altKey: false, metaKey: false, isComposing: true}, false), null);
  // The grid that fits: never wider than the block, 80 columns kept by a
  // smaller font before any is given up.
  assert.deepEqual(S.terminalGrid(1000, 8, 17, 1080), {cols: 125, rows: 41, scale: 1});
  assert.equal(S.terminalGrid(1000, 8, 17, 2400).rows, 60);
  assert.equal(S.terminalGrid(1000, 8, 17, 300).rows, 4);
  // An arrow with modifiers held is the program's, named with them.
  const held = (key, mods) => S.terminalKey({key, ctrlKey: false, shiftKey: false, altKey: false, metaKey: false, ...mods}, false);
  assert.deepEqual(held('ArrowUp', {shiftKey: true}), {key: 'Shift+Up'});
  assert.deepEqual(held('ArrowDown', {shiftKey: true}), {key: 'Shift+Down'});
  assert.deepEqual(held('ArrowLeft', {ctrlKey: true}), {key: 'Ctrl+Left'});
  assert.deepEqual(held('ArrowRight', {altKey: true}), {key: 'Alt+Right'});
  assert.deepEqual(held('ArrowUp', {ctrlKey: true, altKey: true, shiftKey: true}), {key: 'Ctrl+Alt+Shift+Up'});
  assert.equal(held('ArrowUp', {shiftKey: true, metaKey: true}), null);
  assert.equal(S.terminalGrid(1000, 8, 17, 690).rows, 18);
  const narrow = S.terminalGrid(560, 8, 17, 700);
  assert.equal(narrow.cols, 80);
  assert.ok(narrow.scale < 1 && narrow.scale >= 0.7 && narrow.cols * 8 * narrow.scale <= 560);
  const tiny = S.terminalGrid(300, 8, 17, 700);
  assert.ok(tiny.cols < 80 && tiny.cols * 8 * tiny.scale <= 300);
  assert.equal(S.terminalGrid(0, 8, 17, 700), null);
  // The view follows the cursor's row: the bottom of the content, where a
  // program writes; higher when the cursor is above what the bottom shows.
  assert.equal(S.terminalFollow(900, 300, 870, 15), 600);
  assert.equal(S.terminalFollow(900, 300, 400, 15), 385);
  assert.equal(S.terminalFollow(900, 300, null, 0), 600);
  assert.equal(S.terminalFollow(200, 300, 30, 15), 0);
  assert.equal(S.terminalFollow(900, 30, 400, 15), 400);
});

test('terminal: a starting terminal shows the text of the host in its window and sends nothing', () => {
  const {r, scene, events} = mount();
  const initial = node('terminal', 'term', {lines: [], label: 'Example CLI', busy: 'Starting Example CLI…'});
  r.render(initial);
  const el = scene.querySelector('.b-terminal');
  const busy = el.querySelector('.b-terminal-busy');
  assert.ok(el.classList.contains('is-busy') && el.classList.contains('is-step'));
  assert.ok(!el.classList.contains('is-interactive'));
  assert.equal(busy.hidden, false);
  assert.equal(busy.getAttribute('role'), 'status');
  assert.equal(busy.querySelector('.b-terminal-busy-text').textContent, 'Starting Example CLI…');
  assert.equal(busy.querySelector('.b-terminal-spinner').getAttribute('aria-hidden'), 'true');
  // Nothing is sent while it starts: no size, no key.
  assert.deepEqual(events, []);
  // The program is there: the same window, the text gone, the keyboard taken.
  const ready = S.applyOps(initial, [{op: 'set', id: 'term', props: {lines: ['$ '], busy: null, interactive: true}}]);
  assert.ok(ready.ok);
  r.render(ready.root);
  assert.equal(scene.querySelector('.b-terminal'), el);
  assert.equal(busy.hidden, true);
  assert.ok(!el.classList.contains('is-busy') && el.classList.contains('is-interactive'));
});

test('terminal: the rows that scrolled off are drawn above the screen, inert, and patched in place', () => {
  const {r, scene} = mount();
  const props = {lines: ['Paste the code: '], cursor: {row: 0, col: 16}, interactive: true,
    history: ['<b>one</b>', 'two'], historyStyles: [[{len: 3, fg: 1}]]};
  const initial = node('terminal', 'term', props);
  r.render(initial);
  const pre = scene.querySelector('.b-terminal-pre');
  const past = pre.querySelector('.b-terminal-history');
  const screen = pre.querySelector('.b-terminal-screen');
  assert.equal(past.querySelectorAll('.b-terminal-row').length, 2);
  assert.equal(past.textContent, '<b>one</b>\ntwo\n');
  assert.equal(past.querySelector('b'), null);
  assert.equal(past.querySelectorAll('.b-terminal-run').length, 1);
  assert.equal(screen.querySelectorAll('.b-terminal-row').length, 1);
  // The cursor and the link are placed in the screen, not in the history.
  assert.equal(pre.querySelector('.b-terminal-cursor').parentNode, screen);
  const first = past.querySelector('.b-terminal-row');
  const more = S.applyOps(initial, [{op: 'set', id: 'term', props: {history: ['<b>one</b>', 'two', 'three']}}]);
  assert.ok(more.ok);
  r.render(more.root);
  assert.equal(past.querySelectorAll('.b-terminal-row').length, 3);
  assert.equal(past.querySelector('.b-terminal-row'), first);
  const none = S.applyOps(more.root, [{op: 'set', id: 'term', props: {history: null, historyStyles: null}}]);
  r.render(none.root);
  assert.equal(past.querySelectorAll('.b-terminal-row').length, 0);
  // More rows than the block takes: the newest are kept.
  r.render(node('terminal', 'term', {lines: ['$ '], history: Array.from({length: 520}, (_, i) => `row ${i}`)}));
  const rows = past.querySelectorAll('.b-terminal-row');
  assert.equal(rows.length, 500);
  assert.equal(rows[0].textContent, 'row 20\n');
});

test('terminal: without `interactive` it takes no key and sends nothing', () => {
  const {r, scene, events} = mount();
  r.render(node('terminal', 'term', {lines: ['$ '], link: [{row: 0, col: 0, len: 1}]}));
  const el = scene.querySelector('.b-terminal');
  assert.equal(el.querySelector('.b-terminal-field'), null);
  assert.equal(el.querySelector('.b-terminal-link'), null);
  assert.deepEqual(events, []);
});

test('terminal: runs are spans coloured from validated data, the text stays literal', () => {
  const {r, scene} = mount();
  const lines = ['<b>red</b> plain', 'é\u{1F600}x tail', '██ab', 'same'];
  const styles = [
    [{len: 3, fg: 1, bold: true}, {len: 3, fg: '#0AC85a', bg: 4, italic: true, underline: true}],
    // Counted in characters: the emoji is one.
    [{len: 2, inverse: true}, {len: 1, dim: true}],
    [{len: 4, fg: '#4285f4'}],
    [{len: 4, fg: 2}],
  ];
  const initial = node('terminal', 'term', {lines, styles});
  r.render(initial);
  const pre = scene.querySelector('.b-terminal').querySelector('pre');
  const rows = [...pre.querySelectorAll('.b-terminal-row')];
  assert.equal(pre.textContent, lines.join('\n'));
  assert.equal(pre.querySelector('b'), null);
  const spans = (i) => [...rows[i].querySelectorAll('.b-terminal-run')];
  const [red, green] = spans(0);
  assert.equal(red.textContent, '<b>');
  assert.match(red.style.color, /^#[0-9a-f]{6}$/);
  assert.ok(red.classList.contains('is-bold'));
  assert.equal(green.textContent, 'red');
  // On a background of its own the text is kept readable: not always the
  // colour as given.
  assert.match(green.style.color, /^#[0-9a-f]{6}$/);
  assert.match(green.style.backgroundColor, /^#[0-9a-f]{6}$/);
  // A 24-bit colour that reads well on the terminal is used as given.
  assert.equal(spans(2)[1].style.color, '#4285f4');
  assert.ok(green.classList.contains('is-italic') && green.classList.contains('is-underline'));
  // Reverse video without colours: the terminal's own two, exchanged.
  const [inverse, dim] = spans(1);
  assert.equal(inverse.textContent, 'é\u{1F600}');
  assert.notEqual(inverse.style.backgroundColor, '');
  assert.notEqual(inverse.style.color, inverse.style.backgroundColor);
  assert.equal(dim.textContent, 'x');
  // Full blocks are cells filled with the foreground colour.
  const [block, rest] = spans(2);
  assert.equal(block.textContent, '██');
  assert.equal(block.style.backgroundColor, '#4285f4');
  assert.equal(rest.textContent, 'ab');
  assert.equal(rest.style.backgroundColor ?? '', '');
  // What is not a colour or a run draws nothing of its own, and never
  // reaches a style: the row is plain text.
  const hostile = [
    [{len: 3, fg: 'red;background:url(//example.org/x)', bg: 16, style: 'color:red', class: 'x'}],
    [{len: 2, fg: '#12345'}, {len: 0}, {len: 2, fg: 1}],
    [{len: 500, fg: 1}],
    'not rows',
  ];
  const patched = S.applyOps(initial, [{op: 'set', id: 'term', props: {styles: hostile}}]);
  assert.ok(patched.ok);
  r.render(patched.root);
  assert.equal(pre.textContent, lines.join('\n'));
  assert.equal(pre.querySelectorAll('.b-terminal-row')[0], rows[0]);
  const plain = spans(0)[0];
  assert.equal(plain.style.color ?? '', '');
  assert.equal(plain.style.backgroundColor ?? '', '');
  assert.equal(plain.getAttribute('style'), null);
  assert.equal(plain.className, 'b-terminal-run');
  assert.equal(spans(1).length, 1, 'the runs stop at the first that is not one');
  assert.equal(spans(2).length, 0, 'a run longer than a row is not one');
  // The colours gone and the same text: the row loses its spans.
  assert.equal(spans(3).length, 0);
  assert.equal(rows[3].textContent, 'same');
});

test('ignored: the reason in the page language, a count for repeats, never the words heard', () => {
  S.setLocale('fr');
  const m = S.checkServerMessage({type: 'ignored', reason: 'not-recognised', count: 1, name: 'Nova'});
  assert.ok(m);
  const a = S.ignoredText(m);
  // The assistant's name is not suggested: the line says what to do.
  assert.ok(a.startsWith('Voix non reconnue') && !a.includes('Nova') && a.endsWith('dites une phrase plus longue'), a);
  // No name yet: the lines that work without it.
  const u = S.ignoredText({type: 'ignored', reason: 'not-recognised', count: 1});
  assert.ok(u.endsWith('dites une phrase plus longue') && !u.includes('«  »'), u);
  assert.ok(S.ignoredText({type: 'ignored', reason: 'asleep', count: 1}).includes('Réveiller'));
  assert.equal(S.ignoredText({type: 'ignored', reason: 'other-voice', count: 3}), 'Ce n’était pas votre voix (×3)');
  assert.ok(S.ignoredText({type: 'ignored', reason: 'asleep', count: 1, name: 'Nova'}).includes('Nova'));
  assert.equal(S.ignoredText({type: 'ignored', reason: 'unknown-x', count: 1}), null);
  assert.equal(S.checkServerMessage({type: 'ignored', reason: 'busy'}), null, 'count required');
  S.setLocale('en');
  assert.equal(S.ignoredText({type: 'ignored', reason: 'busy', count: 1}), 'I was busy: ask again');
});

test('ignored: the voice filter offer is a labelled action with the host nonce, nothing otherwise', () => {
  S.setLocale('fr');
  const m = S.checkServerMessage({type: 'ignored', reason: 'other-voice', count: 2, offer: {action: 'voice-filter-off', nonce: 'ab12'}});
  assert.ok(m);
  assert.deepEqual(S.ignoredAction(m), {label: 'Désactiver le filtre de voix', nonce: 'ab12'});
  assert.equal(S.ignoredAction({type: 'ignored', reason: 'other-voice', count: 1}), null);
  assert.equal(S.ignoredAction({type: 'ignored', reason: 'other-voice', count: 1, offer: {action: 'other', nonce: 'x'}}), null);
  assert.equal(S.checkServerMessage({type: 'ignored', reason: 'other-voice', count: 1, offer: {action: 'voice-filter-off'}}), null, 'nonce required');
  S.setLocale('en');
});

test('progress: detail line, indeterminate without a fraction, percentage rounded down', () => {
  const {r, scene} = mount();
  r.render(node('progress', 'answer', {label: 'Téléchargement des fichiers…', fraction: 0.996, detail: '199,2 Mo / 200 Mo · model.ckpt', install: 'm', cancellable: true}));
  const el = scene.querySelector('[data-node="answer"]');
  assert.ok(el.textContent.includes('99 %'), 'never 100 % before the end');
  assert.ok(el.textContent.includes('199,2 Mo / 200 Mo'));
  r.render(node('progress', 'answer', {label: 'Installation des dépendances…', detail: 'Installed 39 packages in 258ms'}));
  const el2 = scene.querySelector('[data-node="answer"]');
  assert.ok(scene.querySelector('.is-indeterminate'), 'indeterminate');
  assert.ok(!el2.textContent.includes('%'));
  assert.ok(el2.textContent.includes('Installed 39 packages'));
});

test('card: the hud look draws its icon and count in the header, the title still names it', () => {
  const {r, scene} = mount();
  r.render(
    node('card', 'section-voice', {title: 'Speech synthesis', look: 'hud', icon: 'mouth', meta: '1 installed · 3 to install'}, [
      node('text', 't', {text: 'x'}),
    ]),
  );
  const el = scene.querySelector('.b-card');
  assert.ok(el.classList.contains('look-hud'));
  assert.ok(scene.querySelector('.b-card-icon').children.length === 1 && !scene.querySelector('.b-card-icon').hidden, 'the icon is drawn');
  assert.equal(scene.querySelector('.b-card-meta').textContent, '1 installed · 3 to install');
  assert.ok(el.getAttribute('aria-labelledby'), 'named by its title');
  r.render(node('card', 'section-voice', {title: 'Plain'}, [node('text', 't', {text: 'x'})]));
  const plain = scene.querySelector('.b-card');
  assert.ok(plain.classList.contains('look-plain'));
  assert.ok(scene.querySelector('.b-card-meta').hidden, 'no meta, nothing shown');
  assert.ok(scene.querySelector('.b-card-icon').hidden, 'no icon, nothing shown');
});

test('a new form focus moves the keyboard to its first field, once', () => {
  const {r, scene} = mount();
  const st = new S.SceneStore();
  const fields = [{id: 'text', kind: 'text', label: 'Prénom', value: 'John'}];
  st.onScene({type: 'scene', rev: 1, root: node('form', 'answer', {submitLabel: 'Oui', fields})});
  r.render(st.root);
  const input = scene.querySelector('input');
  assert.notEqual(document.activeElement, input, 'no focus asked yet');
  st.onPatch({type: 'patch', rev: 2, ops: [{op: 'set', id: 'answer', props: {focus: 1}}]});
  r.render(st.root);
  assert.equal(document.activeElement, input);
  document.body.focus?.();
  document.activeElement = document.body;
  st.onPatch({type: 'patch', rev: 3, ops: [{op: 'set', id: 'answer', props: {submitLabel: 'Oui!'}}]});
  r.render(st.root);
  assert.notEqual(document.activeElement, input, 'the same focus is not asked again');
});

test('a spoken value fills the field shown, over older typing, never mid-keystroke', () => {
  const {r, scene, events} = mount();
  const st = new S.SceneStore();
  const fields = (name, lang) => [
    {id: 'name', kind: 'text', label: 'Nom', value: name},
    {id: 'language', kind: 'select', label: 'Langue', value: lang, options: [{id: 'fr', label: 'Français'}, {id: 'en', label: 'Anglais'}]},
  ];
  st.onScene({type: 'scene', rev: 1, root: node('form', 'answer', {submitLabel: 'Continuer', fields: fields('Voix 3', 'fr')})});
  r.render(st.root);
  const name = scene.querySelector('input');
  // Spoken while nothing is being typed: written at once.
  st.onPatch({type: 'patch', rev: 2, ops: [{op: 'set', id: 'answer', props: {fields: fields('John', 'fr')}}]});
  r.render(st.root);
  assert.equal(name.value, 'John');
  // Typed, then the language said: the typed name stays (its prop did not change).
  name.value = 'Jo';
  name.focus();
  name.dispatchEvent(new Event('input'));
  st.onPatch({type: 'patch', rev: 3, ops: [{op: 'set', id: 'answer', props: {fields: fields('John', 'en')}}]});
  r.render(st.root);
  assert.equal(name.value, 'Jo', 'the field not said keeps what was typed');
  assert.equal(scene.querySelector('select').value, 'en');
  // A name said in the middle of typing waits; said after a pause, it wins.
  st.onPatch({type: 'patch', rev: 4, ops: [{op: 'set', id: 'answer', props: {fields: fields('Marie', 'en')}}]});
  r.render(st.root);
  assert.equal(name.value, 'Jo', 'not under the fingers');
  const realNow = performance.now.bind(performance);
  performance.now = () => realNow() + 5_000;
  try {
    st.onPatch({type: 'patch', rev: 5, ops: [{op: 'set', id: 'answer', props: {fields: fields('Paul', 'en')}}]});
    r.render(st.root);
    assert.equal(name.value, 'Paul', 'the latest wins');
  } finally {
    performance.now = realNow;
  }
  scene.querySelector('form').dispatchEvent(new Event('submit'));
  assert.deepEqual(events.at(-1), {id: 'answer', name: 'submit', value: {name: 'Paul', language: 'en'}});
});

const filesNode = (props = {}) =>
  node('files', 'files', {
    crumbs: [{id: 'c4-0', label: 'Dossier personnel'}, {id: 'c4-1', label: 'Téléchargements'}],
    places: [{id: 'p-home', label: 'Dossier personnel', kind: 'home'}, {id: 'p-downloads', label: 'Téléchargements', kind: 'downloads'}],
    entries: [
      {id: 'e4-0', name: 'Interviews', kind: 'dir', modified: 1763000000},
      {id: 'e4-1', name: 'annonce.m4a', kind: 'file', size: 310000, modified: 1763000000, duration: 11.4},
      {id: 'e4-2', name: 'notes.txt', kind: 'file', size: 2100, disabled: true},
    ],
    showAll: true,
    sort: 'name',
    page: 0,
    pages: 1,
    total: 3,
    canUp: true,
    ...props,
  });

test('a list item draws its icon before the title, and nothing for none', () => {
  const {r, scene} = mount();
  r.render(node('list', 'l', {items: [
    {id: 'agy-cli', title: 'Antigravity CLI', icon: 'antigravity'},
    {id: 'plain', title: 'No icon'},
  ]}));
  const [a, b] = [...scene.querySelectorAll('.b-list-item')];
  assert.equal(a.querySelector('.b-list-icon').children.length, 1);
  assert.ok(!a.querySelector('.b-list-icon').hidden);
  assert.ok(b.querySelector('.b-list-icon').hidden);
});

test('a list item with select renders options, picks its value, and emits change', () => {
  const {r, scene, events} = mount();
  r.render(node('list', 'act-stt', {items: [
    {
      id: 'whisper',
      title: 'Whisper',
      select: {
        label: 'Variant: Whisper',
        value: 'whisper-large-v3-turbo-q5_0',
        options: [
          {id: 'whisper-large-v3-turbo-q5_0', label: 'Whisper large-v3-turbo q5_0 · 574 MB'},
          {id: 'whisper-base', label: 'Whisper base · 148 MB'},
        ],
      },
      actions: [{id: 'install', label: 'Install Whisper large-v3-turbo q5_0', icon: 'download', tone: 'primary'}],
    },
    {id: 'nemotron', title: 'Nemotron 3.5 ASR Streaming 0.6B Q8_0'},
  ]}));
  const [w, n] = [...scene.querySelectorAll('.b-list-item')];
  const sel = w.querySelector('.b-list-select');
  assert.ok(sel && !sel.hidden);
  assert.equal(sel.getAttribute('aria-label'), 'Variant: Whisper');
  assert.equal(sel.value, 'whisper-large-v3-turbo-q5_0');
  assert.deepEqual(sel.querySelectorAll('option').map((o) => o.getAttribute('value')), ['whisper-large-v3-turbo-q5_0', 'whisper-base']);
  assert.ok(n.querySelector('.b-list-select').hidden);
  sel.value = 'whisper-base';
  sel.dispatchEvent(new Event('change'));
  assert.deepEqual(events, [{id: 'act-stt', name: 'change', value: {item: 'whisper', value: 'whisper-base'}}]);
  // A patch updates the selected value in place.
  r.render(node('list', 'act-stt', {items: [
    {
      id: 'whisper',
      title: 'Whisper',
      select: {
        label: 'Variant: Whisper',
        value: 'whisper-base',
        options: [
          {id: 'whisper-large-v3-turbo-q5_0', label: 'Whisper large-v3-turbo q5_0 · 574 MB'},
          {id: 'whisper-base', label: 'Whisper base · 148 MB'},
        ],
      },
    },
  ]}));
  assert.equal(scene.querySelector('.b-list-select').value, 'whisper-base');
});

test('a compact list: one line per voice, play first, icon actions named, marks', () => {
  S.setLocale('fr');
  const {r, scene, events} = mount();
  r.render(node('list', 'act-voices', {density: 'compact', items: [
    {id: '0', title: 'Estelle', meta: 'CC0', badge: 'par défaut', actions: [
      {id: 'listen', label: 'Écouter Estelle', icon: 'play'},
      {id: 'add', label: 'Ajouter Estelle à mes voix', icon: 'plus'},
      {id: 'use', label: 'Utiliser Estelle', icon: 'check', tone: 'primary'}]},
    {id: '1', title: 'Un nom de voix vraiment très long pour la ligne', meta: 'CC BY 4.0 · F', current: 'assistant', actions: [
      {id: 'listen', label: 'Arrêter Paul', icon: 'stop'}]},
  ]}));
  const list = scene.querySelector('.b-list');
  assert.ok(list.classList.contains('is-compact'));
  const rows = scene.querySelectorAll('.b-list-item');
  assert.equal(rows.length, 2);
  // No subtitle line; the licence and the default mark on the same line.
  assert.equal(rows[0].querySelector('.b-list-meta').textContent, 'CC0');
  assert.equal(rows[0].querySelector('.b-badge').textContent, 'par défaut');
  const buttons = rows[0].querySelector('.b-list-actions').querySelectorAll('button').filter((b) => !b.hidden && b.dataset.action);
  assert.deepEqual(buttons.map((b) => b.dataset.action), ['listen', 'add', 'use']);
  // Icon-only, named by their label; play/stop lead the line.
  assert.ok(buttons.every((b) => b.classList.contains('icon-only') && b.getAttribute('aria-label')));
  assert.equal(buttons[0].dataset.lead, 'true');
  assert.equal(buttons[1].dataset.lead, '');
  const stop = rows[1].querySelector('.b-list-actions').querySelectorAll('button').filter((b) => b.dataset.action)[0];
  assert.equal(stop.dataset.lead, 'true');
  assert.ok(rows[1].classList.contains('is-current'));
  // The long name keeps its full text as a tooltip (ellipsis in CSS).
  assert.equal(rows[1].querySelector('.b-list-title').getAttribute('title'), 'Un nom de voix vraiment très long pour la ligne');
  buttons[2].click();
  assert.deepEqual(events, [{id: 'act-voices', name: 'press', value: {item: '0', action: 'use'}}]);
});

test('the file browser shows the listing and sends back only its ids', () => {
  S.setLocale('fr');
  const {r, scene, events} = mount();
  r.render(filesNode());
  const rows = scene.querySelectorAll('.b-files-row').filter((x) => !x.classList.contains('b-files-head'));
  assert.deepEqual(rows.map((x) => x.querySelector('.b-files-label').textContent), ['Interviews', 'annonce.m4a', 'notes.txt']);
  assert.equal(rows[1].querySelector('.b-files-len').textContent, '0:11');
  assert.match(rows[1].querySelector('.b-files-size').textContent, /\d\sko$/);
  assert.ok(rows[2].classList.contains('is-disabled'));
  rows[0].click();
  rows[2].click();
  rows[1].click();
  const list = scene.querySelector('.b-files-rows');
  list.focus();
  list.dispatchEvent(new Event('keydown', {key: 'Home'}));
  list.dispatchEvent(new Event('keydown', {key: 'ArrowDown'}));
  list.dispatchEvent(new Event('keydown', {key: 'Enter'}));
  list.dispatchEvent(new Event('keydown', {key: 'Backspace'}));
  scene.querySelectorAll('.b-files-crumb')[0].click();
  scene.querySelectorAll('.b-files-place')[1].click();
  scene.querySelectorAll('.b-seg')[1].click();
  assert.deepEqual(events, [
    {id: 'files', name: 'press', value: {action: 'open', entry: 'e4-0'}},
    {id: 'files', name: 'press', value: {action: 'open', entry: 'e4-1'}},
    {id: 'files', name: 'press', value: {action: 'open', entry: 'e4-1'}},
    {id: 'files', name: 'press', value: {action: 'up'}},
    {id: 'files', name: 'press', value: {action: 'crumb', crumb: 'c4-0'}},
    {id: 'files', name: 'press', value: {action: 'place', place: 'p-downloads'}},
    {id: 'files', name: 'press', value: {action: 'sort', by: 'date'}},
  ]);
  const ids = new Set(['e4-0', 'e4-1', 'c4-0', 'p-downloads']);
  for (const e of events) for (const v of Object.values(e.value)) assert.ok(!String(v).includes('/'), `no path: ${v}`);
  assert.ok(events.every((e) => !e.value.entry || ids.has(e.value.entry)));
  // An unreadable folder says why; one page hides the pager.
  r.render(filesNode({entries: [], error: 'Clone Studio n’a pas accès à ce dossier.', canUp: false}));
  assert.equal(scene.querySelector('.b-files-error').textContent, 'Clone Studio n’a pas accès à ce dossier.');
  assert.equal(scene.querySelector('.b-files-error').hidden, false);
  assert.equal(scene.querySelector('.b-files-pager').hidden, true);
  assert.equal(scene.querySelector('.b-files-up').disabled, true);
});

test('the picker: icon arrows, several items by click, Cmd, Shift and checkbox, the tray confirms', () => {
  S.setLocale('fr');
  const {r, scene, events} = mount();
  r.render(
    filesNode({
      multiple: true,
      pick: 'any',
      canBack: true,
      canForward: false,
      folder: 'd1',
      focus: 'e4-1',
      nativeLabel: 'Ouvrir dans le Finder',
      entries: [
        {id: 'e4-0', name: 'Interviews', kind: 'dir'},
        {id: 'e4-1', name: 'annonce.m4a', kind: 'file', size: 310000, selected: true},
        {id: 'e4-2', name: 'photo.png', kind: 'file', size: 2100},
      ],
      selection: [
        {id: 's2-0', name: 'annonce.m4a', kind: 'file'},
        {id: 's2-1', name: 'Projets', kind: 'dir'},
      ],
    }),
  );
  // Icon buttons with names, no text buttons; forward off, the filter hidden.
  const back = scene.querySelector('.b-files-back');
  assert.equal(back.getAttribute('aria-label'), 'Précédent');
  assert.equal(back.textContent, '');
  assert.equal(scene.querySelector('.b-files-forward').disabled, true);
  assert.equal(scene.querySelector('.b-files-all').hidden, true);
  assert.equal(scene.querySelector('.b-files-native').getAttribute('aria-label'), 'Ouvrir dans le Finder');
  const rows = scene.querySelectorAll('.b-files-row').filter((x) => !x.classList.contains('b-files-head'));
  // The host's focus row is active; the selected row is marked.
  assert.ok(rows[1].classList.contains('is-active'));
  assert.ok(rows[1].classList.contains('is-selected'));
  back.click();
  rows[0].click();
  rows[2].dispatchEvent(new Event('click', {metaKey: true}));
  rows[2].dispatchEvent(new Event('click', {shiftKey: true}));
  rows[1].querySelector('.b-files-box').click();
  rows[0].dispatchEvent(new Event('dblclick'));
  const list = scene.querySelector('.b-files-rows');
  list.dispatchEvent(new Event('keydown', {key: 'ArrowLeft', metaKey: true, altKey: true}));
  // The tray: two chips, a remove, a confirm counting them.
  assert.equal(scene.querySelector('.b-files-tray-count').textContent, '2 éléments sélectionnés');
  const confirm = scene.querySelector('.b-files-confirm');
  assert.equal(confirm.textContent, 'Ouvrir (2)');
  scene.querySelectorAll('.b-files-chip-x')[1].click();
  confirm.click();
  scene.querySelector('.b-files-native').click();
  assert.deepEqual(
    events.map((e) => e.value),
    [
      {action: 'back'},
      {action: 'select', entry: 'e4-0', how: 'one'},
      {action: 'select', entry: 'e4-2', how: 'toggle'},
      {action: 'select', entry: 'e4-2', how: 'range'},
      {action: 'select', entry: 'e4-1', how: 'toggle'},
      {action: 'open', entry: 'e4-0'},
      {action: 'back'},
      {action: 'unselect', item: 's2-1'},
      {action: 'confirm'},
      {action: 'native'},
    ],
  );
  for (const e of events) for (const v of Object.values(e.value)) assert.ok(!String(v).includes('/'), `no path: ${v}`);
  // Nothing selected: the confirm is off.
  r.render(filesNode({multiple: true, pick: 'any', selection: []}));
  assert.equal(scene.querySelector('.b-files-confirm').disabled, true);
});

test('patches keep the input, its typed text and its focus', () => {
  const {r, scene} = mount();
  const st = new S.SceneStore();
  st.onScene({
    type: 'scene',
    rev: 1,
    root: node('stack', 'root', {}, [
      node('input', 'name', {kind: 'text', label: 'Name', value: 'A'}),
      node('progress', 'p', {fraction: 0}),
      node('form', 'f', {submitLabel: 'Go', fields: [{id: 'x', kind: 'text', label: 'X'}]}),
    ]),
  });
  r.render(st.root);
  const input = scene.querySelector('input');
  input.value = 'typed by the user';
  input.focus();
  input.dispatchEvent(new Event('input'));
  const formInput = scene.querySelectorAll('input')[1];
  formInput.value = 'form text';
  for (let rev = 2; rev < 30; rev++) {
    assert.equal(st.onPatch({type: 'patch', rev, ops: [{op: 'set', id: 'p', props: {fraction: rev / 30}}]}).kind, 'applied');
    const out = r.render(st.root);
    assert.equal(out.created, 0, 'nothing recreated');
  }
  // The server changes the label and even the value while the user types.
  st.onPatch({type: 'patch', rev: 30, ops: [{op: 'set', id: 'name', props: {label: 'Your name', value: 'B'}}]});
  r.render(st.root);
  assert.equal(scene.querySelector('input'), input, 'same element');
  assert.equal(input.value, 'typed by the user', 'typed text kept');
  assert.equal(document.activeElement, input, 'focus kept');
  assert.equal(scene.querySelector('label').textContent, 'Your name');
  assert.equal(scene.querySelectorAll('input')[1].value, 'form text');
  // Once the user leaves the field, a new value from the host shows.
  input.blur();
  st.onPatch({type: 'patch', rev: 31, ops: [{op: 'set', id: 'name', props: {value: 'C'}}]});
  r.render(st.root);
  assert.equal(input.value, 'C');
});

test('a node moved or reordered keeps its element; type change recreates', () => {
  const {r, scene} = mount();
  const a = node('stack', 'root', {}, [node('text', 'x', {text: 'x'}), node('text', 'y', {text: 'y'})]);
  r.render(a);
  const x = scene.querySelector('[data-node="x"]');
  r.render(node('stack', 'root', {}, [node('text', 'y', {text: 'y'}), node('text', 'x', {text: 'x'})]));
  assert.equal(scene.querySelector('[data-node="x"]'), x);
  assert.deepEqual(scene.firstElementChild.children.map((c) => c.dataset.node), ['y', 'x']);
  r.render(node('stack', 'root', {}, [node('notice', 'x', {text: 'n'})]));
  assert.notEqual(scene.querySelector('[data-node="x"]'), x);
  assert.equal(scene.firstElementChild.children.length, 1);
});

test('unknown and malformed nodes render nothing, never throw', () => {
  const {r, scene} = mount();
  const out = r.render(
    node('stack', 'root', {}, [
      node('marquee', 'm', {text: 'no'}),
      {type: 'text'},
      null,
      node('text', 'ok', {text: '<img src=x onerror=alert(1)>'}),
      node('list', 'l', {items: 'not an array'}),
      node('choice', 'c', {options: [{id: 'a'}, null, {id: 'a', label: 'dup'}]}),
      node('heading', 'hh'),
      node('settings', 's', {document: {settings: [{key: 'k', descriptor: {type: 'weird'}}]}}),
    ]),
  );
  assert.equal(scene.querySelector('[data-node="m"]'), null);
  assert.equal(scene.querySelector('[data-node="ok"]').textContent, '<img src=x onerror=alert(1)>', 'text, not markup');
  assert.ok(out.created >= 5);
});

test('settings controls edit only host-created editable sections', () => {
  const {r, scene, events} = mount();
  const section = {id: 'stage', label: '', settings: [{key: 'stage.captions', labelKey: 'settings.stage.captions', label: '', help: null, who: 'user-and-assistant', confirm: null, reason: null, descriptor: {type: 'boolean'}, value: false, writable: true}]};
  const settings = node('settings', 'settings-0', {document: section, editable: true});
  r.render(settings);
  assert.ok(scene.querySelector('button').disabled);
  r.render({...settings, trusted: true});
  const toggle = scene.querySelector('button');
  assert.equal(toggle.disabled, false);
  toggle.dispatchEvent(new Event('click'));
  assert.equal(events.at(-1).name, 'change');
  assert.deepEqual(events.at(-1).value, {key: 'stage.captions', value: true});
});

test('a settings text value stays in its field until confirmed', () => {
  const {r, scene, events} = mount();
  const section = {id: 'assistant.conversation', label: '', settings: [{key: 'assistant.name', labelKey: 'settings.assistant.name', label: '', help: null, who: 'user-and-assistant', confirm: null, reason: null, descriptor: {type: 'string', maxLength: 40}, value: 'John', writable: true}]};
  r.render({...node('settings', 'settings-0', {document: section, editable: true}), trusted: true});
  const field = scene.querySelector('input');
  field.value = 'Alice';
  field.dispatchEvent(new Event('change'));
  assert.equal(events.length, 0);
  scene.querySelector('button').dispatchEvent(new Event('click'));
  assert.deepEqual(events.at(-1).value, {key: 'assistant.name', value: 'Alice'});
});

test('a grouped choice shows one section per group, its options under it, the one in use marked', () => {
  const {r, scene, events} = mount();
  const groups = [
    {id: 'agy-cli', title: 'Antigravity', icon: 'antigravity', meta: 'Ready', current: true},
    {id: 'local', title: 'Local model', icon: 'chip', meta: 'Ready'},
    {id: 'custom', title: 'Custom endpoint'},
  ];
  const options = [
    {id: 'b0', label: 'Gemini 4 Neon', group: 'agy-cli', current: true},
    {id: 'b2', label: 'Gemma 4 12B', group: 'local', description: '7.3 GB'},
    {id: 'b1', label: 'Gemini 4 Carbon', group: 'agy-cli', badge: 'Recommended'},
    {id: 'b3', label: 'Other', group: 'unknown'},
  ];
  r.render(node('choice', 'answer', {groups, options}));
  const grid = scene.querySelector('.b-choice-options');
  // Sections in the groups' order (the host's), each followed by its own
  // options; an empty group keeps its heading; an unknown group comes last.
  const rows = [...grid.children].map((el) =>
    el.classList.contains('b-choice-group')
      ? `#${el.querySelector('.b-choice-group-title').textContent}`
      : el.querySelector('.b-option-label').textContent,
  );
  assert.deepEqual(rows, ['#Antigravity', 'Gemini 4 Neon', 'Gemini 4 Carbon', '#Local model', 'Gemma 4 12B', '#Custom endpoint', 'Other']);
  const heads = scene.querySelectorAll('.b-choice-group');
  assert.equal(heads[0].querySelector('.b-choice-group-icon').getAttribute('data-icon'), 'antigravity');
  assert.equal(heads[0].querySelector('.b-choice-group-meta').textContent, 'Ready');
  assert.equal(heads[0].querySelector('.b-list-current').hidden, false);
  assert.equal(heads[1].querySelector('.b-list-current').hidden, true);
  const buttons = scene.querySelectorAll('button.b-option');
  assert.equal(buttons[0].querySelector('.b-list-current').hidden, false);
  assert.equal(buttons[1].querySelector('.b-list-current').hidden, true);
  assert.equal(buttons[1].querySelector('.b-badge').textContent, 'Recommended');
  // A heading is not a choice: only an option answers.
  heads[1].click?.();
  buttons[2].click();
  assert.deepEqual(events, [{id: 'answer', name: 'select', value: 'b2'}]);
  // Without groups the same block is the flat set.
  r.render(node('choice', 'answer', {options}));
  assert.equal(scene.querySelectorAll('.b-choice-group').length, 0);
});

test('an accordion choice: one card open at a time, its rows a radio group, its controls inside, the keys', () => {
  const {r, scene, events} = mount();
  const groups = (open, more = true) => [
    {id: 'agy-cli', title: 'Antigravity', icon: 'antigravity', current: true, subtitle: 'With your subscription · Neon', open: open === 'agy-cli'},
    {id: 'claude-cli', title: 'Claude Code', icon: 'claude', meta: 'Ready', tone: 'ok', section: 'Ready to use', open: open === 'claude-cli', ...(more ? {more: 'Show older models (1)'} : {})},
    {id: 'api-key', title: 'With an API key', icon: 'key', meta: 'Key to add', tone: 'warn', section: 'To set up', actions: true, open: open === 'api-key'},
  ];
  const options = (older = false) => [
    {id: 'neon', label: 'Neon', group: 'agy-cli'},
    {id: 'carbon', label: 'Carbon', group: 'agy-cli', badge: 'Recommended'},
    {id: 'c0', label: 'Sonnet', group: 'claude-cli'},
    {id: 'c1', label: 'Opus 4', group: 'claude-cli', ...(older ? {} : {extra: true})},
    {id: 'openai', label: 'OpenAI', icon: 'chatgpt', group: 'api-key', description: 'Key to add'},
  ];
  const tree = (open, older = false) =>
    node('choice', 'answer', {layout: 'accordion', groups: groups(open, !older), options: options(older), value: 'neon'}, [
      node('input', 'act-effort', {kind: 'steps', label: 'Effort', value: 'low', options: [{id: 'low', label: 'Low'}, {id: 'high', label: 'High'}]}),
    ]);
  r.render(tree('agy-cli'));
  const heads = () => scene.querySelectorAll('.b-acc-head');
  const expanded = () => heads().map((b) => b.getAttribute('aria-expanded'));
  const rows = () => scene.querySelectorAll('.b-acc-row').map((b) => b.querySelector('.b-acc-row-label').textContent);
  const key = (el, k) => el.dispatchEvent(Object.assign(new Event('keydown'), {key: k}));
  // One card per group, each header a button that says whether it is
  // unfolded and what it controls; a label above each run of a section.
  assert.equal(scene.querySelector('.b-choice').classList.contains('layout-accordion'), true);
  assert.deepEqual(expanded(), ['true', 'false', 'false']);
  assert.deepEqual(scene.querySelectorAll('.b-acc-section').map((p) => p.textContent), ['Ready to use', 'To set up']);
  assert.equal(heads()[0].getAttribute('aria-controls'), scene.querySelector('.b-acc-body').getAttribute('id'));
  assert.equal(heads()[0].querySelector('.b-choice-group-icon').getAttribute('data-icon'), 'antigravity');
  assert.equal(heads()[0].querySelector('.b-acc-pill').textContent.length > 0, true, 'the card in use says so');
  assert.equal(heads()[1].querySelector('.b-acc-state').textContent, 'Ready');
  assert.equal(heads()[1].querySelector('.b-acc-dot').classList.contains('is-ok'), true);
  assert.equal(heads()[2].querySelector('.b-acc-dot').classList.contains('is-warn'), true);
  // The open card: its rows as a radio group named by the card, the one
  // chosen checked and the group's one tab stop; the controls under them.
  assert.deepEqual(rows(), ['Neon', 'Carbon']);
  const group = scene.querySelector('.b-acc-rows');
  assert.equal(group.getAttribute('role'), 'radiogroup');
  assert.equal(group.getAttribute('aria-labelledby'), heads()[0].querySelector('.b-acc-title').getAttribute('id'));
  const radios = scene.querySelectorAll('.b-acc-row');
  assert.deepEqual(radios.map((b) => [b.getAttribute('role'), b.getAttribute('aria-checked'), b.getAttribute('tabindex')]), [['radio', 'true', '0'], ['radio', 'false', '-1']]);
  assert.equal(radios[1].querySelector('.b-acc-tag').textContent, 'Recommended');
  assert.ok(scene.querySelector('.b-acc-body').querySelector('.b-steps-track'), 'the effort control is in the open card');
  // The arrows move among the rows without choosing; a click chooses.
  radios[0].focus();
  key(radios[0], 'ArrowDown');
  assert.equal(document.activeElement, radios[1]);
  assert.equal(events.length, 0, 'moving the focus chooses nothing');
  radios[1].click();
  assert.deepEqual(events.splice(0), [{id: 'answer', name: 'select', value: 'carbon'}]);
  // Until the host's value follows, the choice waits: the row chosen
  // spins, the set is busy, and no other row chooses.
  const waiting = scene.querySelectorAll('.b-acc-row');
  assert.ok(waiting[1].classList.contains('is-waiting'), 'the row chosen shows it waits');
  assert.equal(scene.querySelector('.b-acc-rows').getAttribute('aria-busy'), 'true');
  waiting[0].click();
  assert.equal(events.length, 0, 'no other choice while one waits');
  // Up and Down between the headers.
  heads()[0].focus();
  key(heads()[0], 'ArrowDown');
  assert.equal(document.activeElement, heads()[1]);
  key(heads()[1], 'End');
  assert.equal(document.activeElement, heads()[2]);
  key(heads()[2], 'ArrowUp');
  assert.equal(document.activeElement, heads()[1]);
  // A header pressed unfolds its card at once and folds the other, and
  // the host is told; the keyboard goes to the card. The host's answer
  // (the same card open, without the controls of the card in use) keeps
  // it. The rows marked extra wait behind the "more" row.
  heads()[1].click();
  assert.deepEqual(expanded(), ['false', 'true', 'false']);
  assert.deepEqual(events.splice(0), [{id: 'answer', name: 'press', value: {group: 'claude-cli', open: true}}]);
  assert.deepEqual(rows(), ['Sonnet']);
  assert.equal(document.activeElement, scene.querySelector('.b-acc-row'), 'the keyboard goes to the open card');
  r.render(node('choice', 'answer', {layout: 'accordion', groups: groups('claude-cli'), options: options(), value: 'neon'}));
  assert.deepEqual(expanded(), ['false', 'true', 'false']);
  assert.equal(scene.querySelector('.b-steps-track'), null);
  const more = scene.querySelector('.b-acc-more');
  assert.equal(more.textContent, 'Show older models (1)');
  more.click();
  assert.deepEqual(rows(), ['Sonnet', 'Opus 4']);
  assert.deepEqual(events.splice(0), [{id: 'answer', name: 'press', value: {more: 'claude-cli'}}]);
  // The same header folds it: no card open.
  heads()[1].click();
  assert.deepEqual(expanded(), ['false', 'false', 'false']);
  assert.deepEqual(events.splice(0), [{id: 'answer', name: 'press', value: {group: 'claude-cli', open: false}}]);
  assert.equal(scene.querySelectorAll('.b-acc-row').length, 0);
  // The host's word wins when it changes: a card it opens is open.
  r.render(tree('api-key'));
  assert.deepEqual(expanded(), ['false', 'false', 'true']);
  const action = scene.querySelector('.b-acc-row');
  assert.equal(action.getAttribute('role'), null, 'an action is a button, not a radio');
  assert.equal(action.querySelector('.b-acc-row-desc').textContent, 'Key to add');
  assert.equal(action.querySelector('.b-choice-group-icon').getAttribute('data-icon'), 'chatgpt');
  action.click();
  assert.deepEqual(events.splice(0), [{id: 'answer', name: 'select', value: 'openai'}]);
  // The same node as a flat set again: drawn anew.
  r.render(node('choice', 'answer', {options: [{id: 'a', label: 'A'}]}));
  assert.equal(scene.querySelectorAll('.b-acc-card').length, 0);
  assert.equal(scene.querySelectorAll('button.b-option').length, 1);
});

test('provider selection shows a vertical list of four icons and sends the selected CLI', () => {
  const {r, scene, events} = mount();
  const options = [
    {id: 'claude-cli', label: 'Claude', icon: 'claude'},
    {id: 'codex-cli', label: 'ChatGPT', icon: 'chatgpt'},
    {id: 'grok-cli', label: 'Grok', icon: 'grok'},
    {id: 'local', label: 'LLM local', icon: 'chip'},
  ];
  r.render(node('choice', 'providers', {layout: 'list', options}));
  const rows = scene.querySelector('.layout-list').querySelectorAll('button');
  assert.equal(rows.length, 4);
  assert.ok(rows.every(row => row.querySelector('svg')));
  assert.deepEqual(rows.map(row => row.querySelector('.b-option-icon').getAttribute('data-icon')), options.map(o => o.icon));
  rows[2].click();
  assert.deepEqual(events, [{id: 'providers', name: 'select', value: 'grok-cli'}]);
});

test('events: button, choice, list action, form submit, confirm with check', () => {
  const {r, scene, events} = mount();
  r.render(
    node('stack', 'root', {}, [
      node('button', 'b', {label: 'Go', tone: 'primary'}),
      node('choice', 'c', {options: [{id: 'a', label: 'A'}, {id: 'z', label: 'Z', disabled: true}]}),
      node('list', 'l', {items: [{id: 'v1', title: 'Marie', actions: [{id: 'del', label: 'Delete'}]}]}),
      node('form', 'f', {submitLabel: 'OK', fields: [{id: 'name', kind: 'text', label: 'N'}, {id: 'on', kind: 'toggle', label: 'T', value: true}, {id: 'n', kind: 'number', label: 'K', value: 2}]}),
      node('confirm', 'k', {title: 'Sure?', confirmLabel: 'Yes', cancelLabel: 'No', check: {label: 'I agree'}}),
    ]),
  );
  scene.querySelector('[data-node="b"]').querySelector('button').click();
  const opts = scene.querySelector('[data-node="c"]').querySelectorAll('button');
  opts[0].click();
  opts[1].click();
  const li = scene.querySelector('[data-node="l"]');
  li.querySelector('[data-action="del"]').click();
  const f = scene.querySelector('[data-node="f"]');
  f.querySelector('input').value = 'Paul';
  f.dispatchEvent(new Event('submit'));
  const k = scene.querySelector('[data-node="k"]');
  const all = k.querySelectorAll('button');
  const no = all[0], alt = all[1], yes = all[all.length - 1];
  assert.ok(alt.hidden, 'no second button without altLabel');
  yes.click();
  assert.equal(events.filter((e) => e.id === 'k').length, 0, 'unticked consent sends nothing');
  const box = k.querySelector('input');
  box.checked = true;
  box.dispatchEvent(new Event('change', {trusted: true}));
  const synthetic = new Event('click');
  yes.dispatchEvent(synthetic);
  assert.equal(events.filter((e) => e.id === 'k' && e.name === 'press').length, 0, 'a synthetic click answers nothing');
  yes.click();
  void no;
  assert.deepEqual(events, [
    {id: 'b', name: 'press', value: undefined},
    {id: 'c', name: 'select', value: 'a'},
    {id: 'l', name: 'press', value: {item: 'v1', action: 'del'}},
    {id: 'f', name: 'submit', value: {name: 'Paul', on: true, n: 2}},
    {id: 'k', name: 'change', value: true},
    {id: 'k', name: 'press', value: 'confirm'},
  ]);
});

test('a confirm with a second form: the same box, its own answer', () => {
  const {r, scene, events} = mount();
  r.render(node('stack', 'root', {}, [
    node('confirm', 'k', {title: 'Send?', confirmLabel: 'As a voice message', cancelLabel: 'No',
      altLabel: 'As an audio file', check: {label: 'I checked'}}),
  ]));
  const k = scene.querySelector('[data-node="k"]');
  const all = k.querySelectorAll('button');
  const alt = all[1];
  assert.equal(alt.textContent, 'As an audio file');
  alt.click();
  assert.equal(events.filter((e) => e.name === 'press').length, 0, 'unticked: nothing');
  const box = k.querySelector('input');
  box.checked = true;
  box.dispatchEvent(new Event('change', {trusted: true}));
  alt.click();
  all[all.length - 1].click();
  assert.deepEqual(events.filter((e) => e.name === 'press'), [{id: 'k', name: 'press', value: 'alt'}], 'one answer');
});

test('the item in use keeps its place and shows its localised mark', () => {
  const {r, scene} = mount();
  const items = [
    {id: 'v0', title: 'Marie', current: 'assistant'},
    {id: 'v1', title: 'Paul', current: 'default'},
    {id: 'v2', title: 'Zoé'},
    {id: 'm0', title: 'ZONOS3-Mini', current: true, actions: [{id: 'use', label: 'Use'}]},
  ];
  S.setLocale('fr');
  r.render(node('list', 'voices', {items, select: 'single'}));
  const rows = [...scene.querySelectorAll('.b-list-item')];
  assert.deepEqual(rows.map((li) => li.querySelector('.b-list-title').textContent), ['Marie', 'Paul', 'Zoé', 'ZONOS3-Mini']);
  const mark = (li) => li.querySelector('.b-list-current');
  assert.equal(mark(rows[0]).textContent, 'Voix de l’assistant');
  assert.equal(mark(rows[1]).textContent, 'Par défaut');
  assert.ok(mark(rows[2]).hidden, 'no mark on the others');
  assert.equal(mark(rows[3]).textContent, 'En cours d’utilisation');
  assert.ok(rows[0].classList.contains('is-current') && !rows[2].classList.contains('is-current'));
  // Part of the item's button, so its accessible name says it.
  assert.ok(rows[0].querySelector('button.b-list-main').textContent.includes('Voix de l’assistant'));
  S.setLocale('en');
  r.render(node('list', 'voices', {items: items.map((it) => ({...it})), select: 'single'}));
  assert.equal(mark(scene.querySelectorAll('.b-list-item')[3]).textContent, 'In use');
});

test('a source item gets an Open button that asks the host, on a real click only', () => {
  const {r, scene, events} = mount();
  r.render(
    node('list', 'sources', {items: [
      {id: 's0', title: 'Marées à Brest', subtitle: 'maree.example', url: 'https://www.maree.example/brest'},
      {id: 's1', title: 'No page'},
    ]}),
  );
  const items = scene.querySelectorAll('.b-list-item');
  const open = items[0].querySelector('.b-list-actions').querySelector('button');
  assert.ok(open && !open.hidden, 'shown for an item with a url');
  assert.equal(open.getAttribute('title'), 'maree.example');
  const other = items[1].querySelector('.b-list-actions').querySelector('button');
  assert.ok(!other || other.hidden, 'none without a url');
  open.dispatchEvent(new Event('click'));
  assert.equal(events.length, 0, 'a synthetic click opens nothing');
  open.click();
  assert.deepEqual(events, [{id: 'sources', name: 'press', value: {item: 's0', action: 'open'}}]);
  // The page never opens anything itself: no anchor, no window.open.
  assert.equal(scene.querySelectorAll('a').length, 0);
});

test('only a trusted confirm is framed in a scene; model look-alikes are not', () => {
  const {r, scene} = mount();
  const trust = (x) => ({...x, trusted: true, ...(x.children ? {children: x.children.map(trust)} : {})});
  r.render(
    node('stack', 'root', {}, [
      node('text', 't', {text: 'behind'}),
      trust(node('card', 'step', {}, [node('text', 'q', {text: 'Q'}), node('confirm', 'consent', {title: 'Clone?', confirmLabel: 'Clone', cancelLabel: 'Cancel', check: {label: 'Mine'}})])),
      node('confirm', 'fake', {title: 'Clone?', confirmLabel: 'Clone', cancelLabel: 'Cancel', check: {label: 'Mine'}}),
    ]),
  );
  const frames = scene.querySelectorAll('.trusted-frame');
  assert.equal(frames.length, 1, 'one frame: around the trusted confirm only, not the whole step');
  assert.ok(frames[0].querySelector('[data-node="consent"]'));
  assert.equal(frames[0].querySelector('[data-node="q"]'), null, 'the step itself is plain content');
  assert.equal(frames[0].querySelector('[data-node="fake"]'), null);
  assert.equal(scene.hasAttribute('inert'), false, 'an in-scene step does not block the page');
  // The same confirm, no longer trusted, loses the frame but keeps its element.
  const el = scene.querySelector('[data-node="consent"]');
  r.render(node('stack', 'root', {}, [node('card', 'step', {}, [node('confirm', 'consent', {title: 'Clone?', confirmLabel: 'Clone', cancelLabel: 'Cancel'})])]));
  assert.equal(scene.querySelectorAll('.trusted-frame').length, 0);
  assert.equal(scene.querySelector('[data-node="consent"]'), el);
});

test('approval cards go to the system layer above an inert scene', () => {
  const {r, scene, trusted, events} = mount();
  r.render(node('stack', 'root', {}, [node('input', 'i', {kind: 'text', label: 'L'})]));
  const input = scene.querySelector('input');
  input.focus();
  const trust = (x) => ({...x, trusted: true, ...(x.children ? {children: x.children.map(trust)} : {})});
  const card = trust(
    node('card', 'host-card-1', {tone: 'warning'}, [
      node('button', 'host-card-1-listen', {label: 'Listen'}),
      node('confirm', 'host-card-1-confirm', {title: 'Clone?', confirmLabel: 'Approve', cancelLabel: 'Refuse', check: {label: 'Mine'}}),
    ]),
  );
  r.renderCards([card, node('card', 'not-trusted', {})]);
  assert.ok(trusted.querySelector('[data-node="host-card-1"]'));
  assert.equal(trusted.querySelector('[data-node="not-trusted"]'), null, 'an untrusted card is never drawn there');
  assert.equal(trusted.querySelectorAll('[role="dialog"]').length, 1);
  assert.ok(scene.hasAttribute('inert'));
  assert.equal(trusted.hidden, false);
  const box = trusted.querySelector('input');
  assert.equal(document.activeElement, box, 'focus on the consent box');
  assert.equal(r.escape(), true);
  assert.equal(events.length, 0, 'Escape does not answer a card');
  // An update keeps the card's elements (a ticked box survives).
  box.checked = true;
  r.renderCards([card]);
  assert.equal(trusted.querySelector('input'), box);
  r.renderCards([]);
  assert.equal(scene.hasAttribute('inert'), false);
  assert.equal(trusted.hidden, true);
  assert.equal(document.activeElement, input, 'focus given back');
});

test('set with null removes a prop; progress cancel is dismiss', () => {
  const r0 = S.applyOps(node('progress', 'p', {fraction: 0.2, label: 'x'}), [{op: 'set', id: 'p', props: {fraction: null}}]);
  assert.ok(r0.ok);
  assert.deepEqual(r0.root.props, {label: 'x'});
  const {r, scene, events} = mount();
  r.render(node('progress', 'p', {cancellable: true}));
  const shown = () => scene.querySelectorAll('button').filter((b) => !b.hidden);
  assert.equal(shown().length, 1, 'no background button unless offered');
  shown()[0].click();
  assert.deepEqual(events, [{id: 'p', name: 'dismiss', value: undefined}]);
  r.render(node('progress', 'p', {cancellable: true, background: 'Continue in the background'}));
  const [bg] = shown();
  assert.equal(bg.textContent, 'Continue in the background');
  bg.click();
  assert.deepEqual(events.at(-1), {id: 'p', name: 'press', value: 'background'});
});

test('a form reports a text field as typed, once typing pauses', async () => {
  const {r, scene, events} = mount();
  r.render(node('form', 'f', {submitLabel: 'Go', fields: [{id: 'text', kind: 'text', label: 'Message', value: 'a'}]}));
  const input = scene.querySelector('input');
  input.value = 'ab';
  input.dispatchEvent(new Event('input'));
  input.value = 'abc';
  input.dispatchEvent(new Event('input'));
  assert.deepEqual(events, [], 'nothing while typing');
  await new Promise((done) => setTimeout(done, 450));
  assert.deepEqual(events, [{id: 'f', name: 'change', value: {key: 'text', value: 'abc'}}]);
});

test('select inputs take {id, label} options', () => {
  const {r, scene, events} = mount();
  r.render(node('input', 's', {kind: 'select', label: 'Lang', value: 'en', options: [{id: 'fr', label: 'Français'}, {id: 'en', label: 'English'}]}));
  const sel = scene.querySelector('select');
  assert.deepEqual(sel.querySelectorAll('option').map((o) => o.getAttribute('value')), ['fr', 'en']);
  assert.equal(sel.value, 'en');
  sel.value = 'fr';
  sel.dispatchEvent(new Event('change'));
  assert.deepEqual(events, [{id: 's', name: 'change', value: 'fr'}]);
});

test('steps: a slider of levels, moved by the keys; in a form it follows the model chosen', () => {
  const levels = [
    {id: 'low', label: 'Low', description: 'Fast.'},
    {id: 'medium', label: 'Medium'},
    {id: 'high', label: 'High', description: 'Slow.'},
  ];
  const {r, scene, events} = mount();
  r.render(node('input', 'act-effort', {kind: 'steps', label: 'Effort', value: 'medium', options: levels}));
  const track = scene.querySelector('.b-steps-track');
  const state = (t) => ['aria-valuenow', 'aria-valuemax', 'aria-valuetext'].map((a) => String(t.getAttribute(a)));
  const key = (t, k) => t.dispatchEvent(Object.assign(new Event('keydown'), {key: k}));
  assert.equal(track.getAttribute('role'), 'slider');
  assert.deepEqual(state(track), ['1', '2', 'Medium']);
  assert.deepEqual(scene.querySelectorAll('.b-steps-label').map((l) => l.textContent), ['Low', 'Medium', 'High']);
  key(track, 'End');
  assert.deepEqual(state(track), ['2', '2', 'High']);
  assert.equal(scene.querySelector('.b-steps-hint').textContent, 'Slow.');
  key(track, 'ArrowLeft');
  key(track, 'Home');
  key(track, 'ArrowLeft');
  assert.deepEqual(events.map((e) => e.value), ['high', 'medium', 'low'], 'one change per move, none past the first level');
  assert.ok(events.every((e) => e.id === 'act-effort' && e.name === 'change'));
  assert.equal(scene.querySelectorAll('.b-steps-stop.is-on').length, 1);

  const form = mount();
  const st = new S.SceneStore();
  const fields = (model) => [
    {id: 'model', kind: 'radio', label: 'Model', value: model, options: [{id: 'a', label: 'A', current: true}, {id: 'b', label: 'B', badge: 'Recommended'}, {id: 'c', label: 'C'}]},
    {id: 'effort', kind: 'steps', label: 'Effort', value: 'high', options: levels, follows: 'model', by: {a: {options: ['low', 'medium', 'high'], value: 'high'}, b: {options: ['low', 'medium'], value: 'low'}}},
  ];
  const submitted = () => {
    form.scene.querySelector('form').dispatchEvent(new Event('submit'));
    return form.events.at(-1).value;
  };
  st.onScene({type: 'scene', rev: 1, root: node('form', 'answer', {submitLabel: 'Continue', fields: fields('a')})});
  form.r.render(st.root);
  assert.deepEqual(form.scene.querySelectorAll('.b-radio-label').map((l) => l.textContent), ['A', 'B', 'C']);
  assert.equal(form.scene.querySelector('.b-radio').getAttribute('role'), 'radiogroup');
  assert.deepEqual(submitted(), {model: 'a', effort: 'high'});
  // Another model: its own levels, the one shown for it.
  st.onPatch({type: 'patch', rev: 2, ops: [{op: 'set', id: 'answer', props: {fields: fields('b')}}]});
  form.r.render(st.root);
  assert.deepEqual(state(form.scene.querySelector('.b-steps-track')), ['0', '1', 'Low']);
  assert.deepEqual(submitted(), {model: 'b', effort: 'low'});
  // A model without levels: no control, nothing sent for it.
  st.onPatch({type: 'patch', rev: 3, ops: [{op: 'set', id: 'answer', props: {fields: fields('c')}}]});
  form.r.render(st.root);
  assert.deepEqual(submitted(), {model: 'c'});
});

// ------------------------------------------------------------ the presence as a control

const control = () => {
  const el = document.createElement('div');
  document.body.append(el);
  const sent = [];
  const shown = [];
  let clock = 0;
  const c = new S.PresenceControl(el, {send: (a) => sent.push(a), show: (s) => shown.push(s)}, () => clock);
  return {el, c, sent, shown, later: (ms) => (clock += ms)};
};

test('a press sends the action shown, once, and shows it at once', () => {
  S.setLocale('fr');
  const {el, c, sent, shown, later} = control();
  c.fromServer('speaking', 'stop');
  assert.equal(el.getAttribute('role'), 'button');
  assert.equal(el.getAttribute('tabindex'), '0');
  assert.equal(el.title, 'Arrêter la réponse');
  assert.equal(el.querySelector('.visually-hidden').textContent, 'Arrêter la réponse');
  el.click();
  el.click();
  assert.deepEqual(sent, ['stop'], 'a double click is one press');
  assert.equal(shown[shown.length - 1], 'idle', 'the animation reacts before the host answers');
  assert.ok(el.classList.contains('is-pressed'));
  later(S.REARM_MS + 1);
  c.fromServer('waiting', 'pause');
  assert.equal(el.title, 'Mettre l’écoute en pause');
  el.dispatchEvent(new Event('keydown', {bubbles: true, trusted: true, key: 'Enter'}));
  assert.deepEqual(sent, ['stop', 'pause']);
  assert.equal(shown[shown.length - 1], 'paused');
  later(S.REARM_MS + 1);
  c.fromServer('paused', 'resume');
  el.dispatchEvent(new Event('keydown', {bubbles: true, trusted: true, key: ' '}));
  assert.deepEqual(sent, ['stop', 'pause', 'resume']);
  S.setLocale('en');
  c.fromServer('blocked', 'retry');
  assert.equal(el.title, 'Try again');
  c.fromServer('sleeping', 'wake');
  assert.equal(el.title, 'Wake up');
});

test('a press while the user speaks sends it now and shows it transcribed', () => {
  S.setLocale('fr');
  const {el, c, sent, shown, later} = control();
  c.fromServer('hearing', 'finish');
  assert.equal(el.title, 'Envoyer maintenant');
  assert.equal(el.dataset.press, 'finish');
  el.click();
  assert.deepEqual(sent, ['finish']);
  assert.equal(shown[shown.length - 1], 'transcribing', 'the animation moves to transcribing at once');
  // Nothing usable heard: the host paused instead, and says so.
  later(S.REARM_MS + 1);
  c.fromServer('paused', 'resume');
  assert.equal(shown[shown.length - 1], 'paused');
  // A request held for more speech (its turn transcribing): finish too.
  c.fromServer('transcribing', 'finish');
  assert.equal(c.action, 'finish');
  el.click();
  assert.deepEqual(sent, ['finish', 'finish']);
  S.setLocale('en');
  c.fromServer('hearing', 'finish');
  assert.equal(el.title, 'Send now');
  // Escape stops answers only: it never sends what is being said.
  assert.equal(c.escape({isTrusted: true}), false);
  assert.equal(S.pressOfState('hearing'), 'finish');
  assert.equal(S.pressedState('finish'), 'transcribing');
  assert.ok(S.PRESS_ACTIONS.includes('finish'));
});

test('untrusted clicks and keys send nothing', () => {
  const {el, c, sent} = control();
  c.fromServer('speaking', 'stop');
  el.dispatchEvent(new Event('click', {bubbles: true}));
  el.dispatchEvent(new Event('keydown', {bubbles: true, key: 'Enter'}));
  assert.equal(c.escape({isTrusted: false}), false);
  el.dispatchEvent(new Event('keydown', {bubbles: true, trusted: true, key: 'a'}));
  assert.deepEqual(sent, []);
});

test('Escape stops a running answer and never pauses listening', () => {
  const {c, sent, later} = control();
  for (const [state, press] of [['waiting', 'pause'], ['idle', 'resume'], ['sleeping', 'wake'], ['blocked', 'retry'], ['paused', 'resume']]) {
    c.fromServer(state, press);
    assert.equal(c.escape({isTrusted: true}), false, state);
  }
  assert.deepEqual(sent, []);
  c.fromServer('thinking', 'stop');
  assert.equal(c.escape({isTrusted: true}), true);
  assert.deepEqual(sent, ['stop']);
  later(S.REARM_MS + 1);
});

test('without press from the host, the action is guessed from the state', () => {
  assert.equal(S.pressOfState('speaking'), 'stop');
  assert.equal(S.pressOfState('tool'), 'stop');
  assert.equal(S.pressOfState('blocked'), 'retry');
  assert.equal(S.pressOfState('sleeping'), 'wake');
  assert.equal(S.pressOfState('paused'), 'resume');
  assert.equal(S.pressOfState('idle'), 'pause');
  const {c} = control();
  c.fromServer('speaking', 'approve');
  assert.equal(c.action, 'stop', 'an unknown press is not trusted');
  assert.equal(S.PRESENCE_ID, 'host-presence');
  assert.equal(S.pressedState('pause'), 'paused');
});

test('the compact look is asked for by the framing window only', () => {
  const msg = {type: 'clone-studio:stage-size', mini: true};
  assert.equal(S.sizeMessage(msg, true, true), true);
  assert.equal(S.sizeMessage({...msg, mini: false}, true, true), false);
  // Not from the parent, or not in a frame: ignored.
  assert.equal(S.sizeMessage(msg, false, true), null);
  assert.equal(S.sizeMessage(msg, true, false), null);
  for (const bad of [null, 'mini', {type: 'clone-studio:stage-size', mini: 'yes'}, {type: 'other', mini: true}]) {
    assert.equal(S.sizeMessage(bad, true, true), null);
  }
});

test('a presence message with press is accepted', () => {
  assert.ok(S.checkServerMessage({type: 'presence', state: 'speaking', style: 'ring', press: 'stop'}));
  assert.equal(S.checkServerMessage({type: 'presence', state: 'speaking', style: 'ring', press: 3}), null);
});

// ------------------------------------------------------------ paste

const transfer = ({files = [], items = [], data = {}} = {}) => ({files, items, getData: (t) => data[t] ?? ''});

test('a paste: image files first, then items, then text, then HTML as text', () => {
  const png = {type: 'image/png', size: 10};
  assert.deepEqual(S.readTransfer(transfer({files: [png], data: {'text/plain': 'x'}})), {kind: 'image', blob: png, type: 'image/png'});
  const item = {kind: 'file', type: 'image/jpeg', getAsFile: () => ({type: 'image/jpeg'})};
  assert.equal(S.readTransfer(transfer({items: [item]})).type, 'image/jpeg', 'WebKit: the image as an item');
  assert.deepEqual(S.readTransfer(transfer({files: [{type: 'image/tiff'}], data: {'text/plain': 'bonjour'}})), {kind: 'text', text: 'bonjour'});
  assert.deepEqual(
    S.readTransfer(transfer({data: {'text/html': '<p>Un &amp; <b>deux</b></p><script>x()</script><p>trois&#33;</p>'}})),
    {kind: 'text', text: 'Un & deux\ntrois!'},
  );
  assert.equal(S.readTransfer(transfer({data: {'text/plain': '   '}})), null);
  assert.equal(S.readTransfer(null), null);
});

test('a paste in a text field is the field\'s', () => {
  const input = document.createElement('input');
  assert.ok(S.isEditable(input));
  const box = document.createElement('input');
  box.type = 'checkbox';
  assert.ok(!S.isEditable(box));
  assert.ok(S.isEditable(document.createElement('textarea')));
  assert.ok(!S.isEditable(document.createElement('button')));
  assert.ok(!S.isEditable(null));
});

test('a forwarded paste comes from the parent frame only', () => {
  const m = {type: 'clone-studio:paste', text: 'https://lemonde.fr'};
  assert.deepEqual(S.forwardedPaste(m, true, true), {kind: 'text', text: 'https://lemonde.fr'});
  assert.equal(S.forwardedPaste(m, false, true), null);
  assert.equal(S.forwardedPaste(m, true, false), null);
  assert.equal(S.forwardedPaste({type: 'clone-studio:paste', text: ' '}, true, true), null);
  assert.equal(S.forwardedPaste({type: 'other', text: 'x'}, true, true), null);
});

test('a clamped text has a Show all button; an image block asks the host for its picture', async () => {
  const {r, scene} = mount();
  const long = Array.from({length: 50}, (_, i) => `ligne ${i}`).join('\n');
  r.render(node('stack', 'root', {}, [node('text', 'body', {text: long, clamp: 40, mono: true}), node('text', 'short', {text: 'a', clamp: 40})]));
  const body = scene.querySelector('[data-node="body"]');
  assert.equal(body.textContent, long, 'the block\'s text is the scene\'s');
  const p = body.querySelector('.b-text');
  assert.ok(p.className.includes('is-mono') && p.className.includes('is-clamped'));
  const more = body.children[1];
  assert.equal(more.hidden, false);
  more.dispatchEvent(new Event('click'));
  assert.ok(!body.querySelector('.b-text').className.includes('is-clamped'), 'opened');
  assert.equal(scene.querySelector('[data-node="short"]').children[1].hidden, true, 'short: no button');
  // A command to copy: an icon button inside the text's box, named by the page.
  r.render(node('stack', 'root', {}, [node('text', 'cmd', {text: 'npm install -g x', mono: true, copy: true})]));
  const cmd = scene.querySelector('[data-node="cmd"]');
  const copyButton = cmd.querySelector('.b-text-box').querySelector('.b-text-copy');
  assert.ok(copyButton && !copyButton.hidden, 'the copy icon sits in the box');
  assert.ok(copyButton.querySelector('svg'), 'drawn as an icon');
  assert.ok(copyButton.getAttribute('aria-label'), 'named');
  assert.equal(cmd.textContent, 'npm install -g x', 'the text stays the scene\'s');
  // The image: fetched through the context, by the paste id only.
  const asked = [];
  const scene2 = document.createElement('main');
  const r2 = new S.Renderer(scene2, document.createElement('div'), {
    emit() {},
    audio: {levelOf: () => 0, listen: () => () => {}},
    sandbox: {create: () => document.createElement('iframe'), reload() {}, forget() {}, count: 0},
    pasteImage: (id) => {
      asked.push(id);
      return Promise.resolve(null);
    },
  });
  r2.render(node('image', 'img', {paste: 'p0123abcd', alt: 'L’image collée', width: 800, height: 600}));
  assert.deepEqual(asked, ['p0123abcd']);
  const el = scene2.querySelector('[data-node="img"]');
  assert.equal(el.firstElementChild.getAttribute('alt'), 'L’image collée');
  el.dispatchEvent(new Event('click'));
  assert.ok(el.className.includes('is-zoomed'));
});

// A player follows the host: the press shows at once, then only the host's
// `state` decides; time alone never turns it back to Play (change 31).
{
  const name = 'a player follows the host\'s state and never flips back by itself';
  try {
    const {r, scene, events} = mount();
    const player = (props) => node('stack', 'root', {}, [node('player', 'p', {clip: 'isolation-voice-1', label: 'Écouter', durationSecs: 6, ...props})]);
    r.render(player({state: 'idle'}));
    const el = () => scene.querySelector('.b-player');
    scene.querySelector('[data-node="p"]').querySelector('button').click();
    assert.deepEqual(events, [{id: 'p', name: 'play', value: 'start'}]);
    assert.equal(el().dataset.state, 'playing', 'the press shows at once');
    r.render(player({state: 'playing', elapsed: 1.5}));
    assert.equal(el().dataset.state, 'playing');
    // Ten seconds pass on the page's clock (past the pending wait and the
    // nominal duration): still playing until the host says it ended.
    const real = performance.now.bind(performance);
    performance.now = () => real() + 10_000;
    await new Promise((res) => setTimeout(res, 60));
    assert.equal(el().dataset.state, 'playing', 'no flip back before the host\'s end');
    // The primary control pauses while playing; the host's `paused` keeps
    // the bar where it is; pressed again, it resumes.
    const stopBtn = () => scene.querySelector('.b-player-stop');
    assert.equal(stopBtn().hidden, false, 'the stop shows while playing');
    scene.querySelector('[data-node="p"]').querySelector('.b-play-btn').click();
    assert.deepEqual(events.at(-1), {id: 'p', name: 'play', value: 'pause'});
    assert.equal(el().dataset.state, 'paused', 'the press shows at once');
    r.render(player({state: 'paused', elapsed: 2.4}));
    assert.equal(el().dataset.state, 'paused');
    assert.equal(el().querySelector('.b-player-elapsed').textContent, '0:02');
    assert.equal(el().querySelector('.b-player-remaining').textContent, '-0:04');
    assert.equal(stopBtn().hidden, false, 'the stop shows while paused');
    scene.querySelector('[data-node="p"]').querySelector('.b-play-btn').click();
    assert.deepEqual(events.at(-1), {id: 'p', name: 'play', value: 'resume'});
    r.render(player({state: 'playing', elapsed: 2.5}));
    // The small stop asks the host to stop; the state stays until it answers.
    stopBtn().click();
    assert.deepEqual(events.at(-1), {id: 'p', name: 'play', value: 'stop'});
    r.render(player({state: 'idle'}));
    assert.equal(el().dataset.state, 'idle', 'the host\'s end');
    assert.equal(stopBtn().hidden, true, 'no stop while idle');
    performance.now = real;
    passed++;
  } catch (e) {
    failures.push(`${name}: ${e.message}`);
  }
}

// A player's slider (change 46): the time played on the left, the time
// left as a negative on the right, and a seek sent once a gesture ends.
test('player times: m:ss, h:mm:ss, and both add up to the length', () => {
  assert.equal(S.playerClock(0), '0:00');
  assert.equal(S.playerClock(7.9), '0:07');
  assert.equal(S.playerClock(65), '1:05');
  assert.equal(S.playerClock(3600 + 62), '1:01:02');
  assert.deepEqual(S.playerTimes(0, 30), {elapsed: '0:00', remaining: '-0:30'});
  assert.deepEqual(S.playerTimes(7.4, 30), {elapsed: '0:07', remaining: '-0:23'});
  assert.deepEqual(S.playerTimes(30, 30), {elapsed: '0:30', remaining: '-0:00'});
  assert.deepEqual(S.playerTimes(99, 30), {elapsed: '0:30', remaining: '-0:00'});
  assert.deepEqual(S.playerTimes(-3, 6.4), {elapsed: '0:00', remaining: '-0:06'});
  assert.deepEqual(S.playerTimes(1.2, 4000), {elapsed: '0:01', remaining: '-1:06:39'});
  assert.deepEqual(S.playerTimes(NaN, NaN), {elapsed: '0:00', remaining: '-0:00'});
});

test('player slider maths: pointer and keys, within the clip', () => {
  assert.equal(S.seekFromPointer(50, 0, 100, 30), 15);
  assert.equal(S.seekFromPointer(-20, 0, 100, 30), 0);
  assert.equal(S.seekFromPointer(500, 0, 100, 30), 30);
  assert.equal(S.seekFromPointer(60, 10, 200, 40), 10);
  assert.equal(S.seekFromPointer(50, 0, 100, 0), 0);
  assert.equal(S.seekByKey('ArrowRight', false, 10, 30), 11);
  assert.equal(S.seekByKey('ArrowLeft', true, 10, 30), 5);
  assert.equal(S.seekByKey('ArrowUp', true, 28, 30), 30);
  assert.equal(S.seekByKey('ArrowDown', false, 0.5, 30), 0);
  assert.equal(S.seekByKey('PageUp', false, 10, 30), 20);
  assert.equal(S.seekByKey('Home', false, 10, 30), 0);
  assert.equal(S.seekByKey('End', false, 10, 30), 30);
  assert.equal(S.seekByKey('a', false, 10, 30), null);
});

{
  const name = 'a player seeks on release, shows the place at once, and an idle one starts there';
  try {
    S.setLocale('fr');
    const {r, scene, events} = mount();
    const player = (props) => node('stack', 'root', {}, [node('player', 'p', {clip: 'isolation-voice-1', label: 'Voix 1', durationSecs: 30, ...props})]);
    r.render(player({state: 'idle'}));
    const q = (sel) => scene.querySelector('[data-node="p"]').querySelector(sel);
    const slider = q('.b-player-slider');
    assert.equal(q('.b-player-elapsed').textContent, '0:00');
    assert.equal(q('.b-player-remaining').textContent, '-0:30');
    assert.equal(slider.getAttribute('role'), 'slider');
    assert.equal(slider.getAttribute('aria-valuemax'), '30');
    assert.equal(slider.getAttribute('aria-label'), 'Position de lecture, Voix 1');
    assert.equal(slider.getAttribute('dir'), 'ltr');
    const pointer = (type, x) => {
      const e = new Event(type, {bubbles: true});
      Object.assign(e, {clientX: x, pointerId: 1, pointerType: 'mouse', button: 0});
      slider.dispatchEvent(e);
    };
    // A drag: the labels follow; nothing is asked until the release.
    pointer('pointerdown', 10);
    pointer('pointermove', 25);
    assert.equal(q('.b-player-elapsed').textContent, '0:07');
    assert.equal(q('.b-player-remaining').textContent, '-0:23');
    assert.equal(events.length, 0, 'no seek while dragging');
    pointer('pointerup', 25);
    assert.deepEqual(events, [{id: 'p', name: 'seek', value: 7.5}]);
    assert.equal(q('.b-player-elapsed').textContent, '0:07', 'the place shows until the host answers');
    assert.equal(scene.querySelector('.b-player').dataset.state, 'playing', 'an idle player starts from there');
    // The host plays from there; a key moves it, one seek per key gesture.
    r.render(player({state: 'playing', elapsed: 7.5}));
    const key = (type, k, shiftKey = false) => slider.dispatchEvent(new Event(type, {bubbles: true, key: k, shiftKey}));
    key('keydown', 'ArrowRight', true);
    key('keydown', 'ArrowRight', true);
    assert.equal(events.length, 1);
    key('keyup', 'ArrowRight');
    assert.equal(events.length, 2);
    assert.equal(events[1].name, 'seek');
    assert.ok(events[1].value >= 17.5 && events[1].value < 18, String(events[1].value));
    // Paused: a seek keeps it paused, frozen at the new place.
    r.render(player({state: 'paused', elapsed: 17.5}));
    key('keydown', 'Home');
    key('keyup', 'Home');
    assert.deepEqual(events.at(-1), {id: 'p', name: 'seek', value: 0});
    assert.equal(scene.querySelector('.b-player').dataset.state, 'paused');
    assert.equal(q('.b-player-elapsed').textContent, '0:00');
    // A cancelled pointer moves nothing.
    const n = events.length;
    pointer('pointerdown', 90);
    pointer('pointercancel', 90);
    assert.equal(events.length, n);
    // No length: nothing to seek in.
    r.render(node('stack', 'root', {}, [node('player', 'p', {clip: 'reference', state: 'idle'})]));
    assert.equal(q('.b-player-slider').getAttribute('aria-disabled'), 'true');
    pointer('pointerdown', 50);
    assert.equal(events.length, n);
    passed++;
  } catch (e) {
    failures.push(`${name}: ${e.message}`);
  }
}

// ------------------------------------------------------------ markdown (ask_brain)

const allEls = (el) => [el, ...el.querySelectorAll('div, span, p, a, img, script, iframe, code, pre, strong, em, table, li')];

test('markdown: an injection comes out inert', () => {
  const evil = '<img src=x onerror=alert(1)> <script>alert(2)</script> [click](javascript:alert(3)) ![x](https://example.org/a.png) [ok](data:text/html,hi)';
  const blocks = S.parseMarkdown(evil);
  assert.equal(blocks.length, 1);
  const el = S.renderMarkdown(evil);
  assert.equal(el.querySelectorAll('img').length, 0, 'no image element');
  assert.equal(el.querySelectorAll('script').length, 0, 'no script element');
  assert.equal(el.querySelectorAll('a').length, 0, 'never a link element');
  assert.ok(el.textContent.includes('<img src=x onerror=alert(1)>'), 'the tag shows as text');
  assert.ok(!el.textContent.includes('javascript:'), 'a javascript: address is not shown as a target');
  for (const e of allEls(el)) {
    for (const k of e.attributes.keys()) assert.ok(!/^on|^href$|^src$/i.test(k), `attribute ${k}`);
  }
  assert.equal(S.safeHref('javascript:alert(1)'), null);
  assert.equal(S.safeHref(' JAVASCRIPT:alert(1)'), null);
  assert.equal(S.safeHref('data:text/html,x'), null);
  assert.equal(S.safeHref('https://example.org/a b'), null);
  assert.equal(S.safeHref('https://example.org/a'), 'https://example.org/a');
});

test('markdown: headings, lists, emphasis, code, quotes, tables', () => {
  const src = [
    '# Title',
    '',
    'Some **bold**, *italic*, ~~gone~~ and `code` with snake_case_name.',
    'Next line.',
    '',
    '- one',
    '- two',
    '  - nested',
    '1. first',
    '2. second',
    '',
    '> quoted',
    '',
    '```js',
    'const a = "<b>";',
    '```',
    '',
    '| Name | Age |',
    '|:-----|----:|',
    '| Alice | 30 |',
    '| Bob | 41 |',
    '',
    '---',
    'See [the site](https://example.org/x).',
  ].join('\n');
  const b = S.parseMarkdown(src);
  assert.deepEqual(
    b.map((x) => x.t),
    ['h', 'p', 'list', 'list', 'quote', 'code', 'table', 'hr', 'p'],
  );
  assert.equal(b[0].level, 1);
  const kinds = b[1].kids.map((k) => k.t);
  for (const k of ['strong', 'em', 'del', 'code', 'br']) assert.ok(kinds.includes(k), k);
  assert.ok(b[1].kids.some((k) => k.t === 'text' && k.s.includes('snake_case_name')), 'underscores inside a word stay');
  assert.equal(b[2].items.length, 2);
  assert.equal(b[2].items[1][1].t, 'list', 'nested list');
  assert.equal(b[3].ordered, true);
  assert.equal(b[5].lang, 'js');
  assert.equal(b[5].text, 'const a = "<b>";');
  assert.deepEqual(b[6].align, ['left', 'right']);
  assert.equal(b[6].rows.length, 2);
  const el = S.renderMarkdown(src);
  assert.equal(el.querySelectorAll('table').length, 1);
  assert.equal(el.querySelector('.md-table').getAttribute('tabindex'), '0', 'the table scrolls by keyboard too');
  assert.equal(el.querySelectorAll('pre').length, 1);
  assert.equal(el.querySelector('pre').textContent, 'const a = "<b>";');
  assert.ok(el.querySelector('.md-copy'), 'code blocks have the page’s Copy');
  const link = el.querySelector('.md-link');
  assert.equal(link.textContent, 'the site');
  assert.equal(link.getAttribute('title'), 'https://example.org/x');
  assert.ok(el.querySelector('.md-link-url').textContent.includes('https://example.org/x'));
});

test('markdown: deep nesting and unclosed marks stay bounded', () => {
  const deep = '> '.repeat(200) + 'x';
  const el = S.renderMarkdown(deep);
  assert.ok(el.textContent.includes('x'));
  const stars = '*'.repeat(5000) + 'a' + '['.repeat(3000);
  assert.ok(S.renderMarkdown(stars).textContent.length >= 7900);
  assert.deepEqual(S.parseMarkdown('```\nnever closed'), [{t: 'code', lang: '', text: 'never closed'}]);
});

test('transcript: markdown answers, header, plain questions, page-own Copy', () => {
  const {r, scene} = mount();
  r.render(
    node('stack', 'root', {}, [
      node('transcript', 'ab-thread', {
        format: 'markdown',
        name: 'ChatGPT (OpenAI)',
        icon: 'chatgpt',
        model: 'GPT-5.4',
        turns: [
          {role: 'user', text: 'Summarise **Dune**'},
          {role: 'assistant', text: '## Summary\n\n- **Paul** <b>x</b>'},
        ],
      }),
    ]),
  );
  const q = (s) => scene.querySelector(s);
  assert.ok(q('.b-transcript').classList.contains('is-chat'));
  assert.equal(q('.b-chat-name').textContent, 'ChatGPT (OpenAI)');
  assert.equal(q('.b-chat-model').textContent, 'GPT-5.4');
  assert.equal(q('.b-chat-icon').children.length, 1, 'the provider icon');
  const turns = scene.querySelectorAll('.b-turn');
  assert.equal(turns.length, 2);
  // The user's words stay plain text.
  assert.equal(turns[0].querySelector('.b-turn-text').textContent, 'Summarise **Dune**');
  assert.equal(turns[1].querySelector('.b-turn-who').textContent, 'ChatGPT (OpenAI)');
  assert.ok(turns[1].querySelector('.md-h2'));
  assert.ok(turns[1].querySelector('strong'));
  assert.equal(turns[1].querySelectorAll('b').length, 0, 'HTML stays text');
  assert.ok(!turns[1].querySelector('.b-turn-copy').hidden, 'an answer has Copy');
  assert.ok(turns[0].querySelector('.b-turn-copy').hidden, 'a question has none');
  // Plain transcripts are unchanged.
  r.render(node('stack', 'root', {}, [node('transcript', 't', {turns: [{role: 'assistant', text: '**x**'}]})]));
  assert.equal(scene.querySelector('.b-turn-text').textContent, '**x**');
  assert.ok(scene.querySelector('.b-chat-head').hidden);
});

// ------------------------------------------------------------ work

test('work protocol message: a line and a fraction, or hidden', () => {
  assert.deepEqual(S.checkServerMessage({type: 'work', label: 'Isolating', fraction: 0.5}), {type: 'work', label: 'Isolating', fraction: 0.5});
  assert.deepEqual(S.checkServerMessage({type: 'work', label: 'Isolating', fraction: null}), {type: 'work', label: 'Isolating', fraction: null});
  assert.deepEqual(S.checkServerMessage({type: 'work', label: null, fraction: null}), {type: 'work', label: null, fraction: null});
  assert.equal(S.checkServerMessage({type: 'work', label: 3, fraction: null}), null);
  assert.equal(S.checkServerMessage({type: 'work', label: 'x', fraction: 2}), null);
});

// ------------------------------------------------------------ activeVoice

test('activeVoice protocol message parses string and null, refuses others', () => {
  assert.deepEqual(S.checkServerMessage({type: 'activeVoice', name: 'John'}), {type: 'activeVoice', name: 'John'});
  assert.deepEqual(S.checkServerMessage({type: 'activeVoice', name: null}), {type: 'activeVoice', name: null});
  assert.equal(S.checkServerMessage({type: 'activeVoice', name: 42}), null);
  assert.equal(S.checkServerMessage({type: 'activeVoice'}), null);
});

// ------------------------------------------------------------ backend fixtures

const fixtures = join(repo, 'crates/server/tests/stage_fixtures');
let fixtureCount = 0;
if (existsSync(fixtures)) {
  const walkDir = (d) =>
    readdirSync(d, {withFileTypes: true}).flatMap((e) => (e.isDirectory() ? walkDir(join(d, e.name)) : e.name.endsWith('.json') ? [join(d, e.name)] : []));
  const CLIENT = new Set(['hello', 'event', 'custom', 'resync', 'paste']);
  for (const path of walkDir(fixtures)) {
    const name = path.slice(fixtures.length + 1);
    test(`fixture ${name}`, () => {
      const v = JSON.parse(readFileSync(path, 'utf8'));
      const items = Array.isArray(v) ? v : [v];
      for (const item of items) {
        fixtureCount++;
        // Fixtures of refused input are expected to fail validation on the server, not here.
        if (/invalid|reject|refus|bad/i.test(name)) continue;
        if (item && typeof item.type === 'string' && CLIENT.has(item.type)) continue;
        if (item && typeof item.type === 'string' && S.NODE_TYPES.includes(item.type) && 'id' in item) {
          const {r} = mount();
          r.render(item);
          continue;
        }
        const m = S.checkServerMessage(item);
        assert.ok(m, `not a message the page accepts: ${JSON.stringify(item).slice(0, 120)}`);
        if (m.type === 'scene' && m.root) {
          const {r} = mount();
          r.render(m.root);
        }
      }
    });
  }
}

console.log(`stage checks: ${passed} passed, ${failures.length} failed${existsSync(fixtures) ? `, ${fixtureCount} fixture items` : ', no backend fixtures yet'}`);
for (const f of failures) console.log(`  FAIL ${f}`);
process.exit(failures.length ? 1 : 0);

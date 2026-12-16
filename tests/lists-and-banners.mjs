// node tests/lists-and-banners.mjs (Node 24 strips the types itself).
// The window's device lists (the one in use first) and the install banner
// that steps aside for an install the stage shows.
import assert from 'node:assert/strict';
import {currentFirst as markedFirst, ordered} from '../src/lib/current.ts';
import {currentFirst} from '../src/lib/devices.ts';
import {stageShowsInstall} from '../src/lib/installation.ts';
import {currentModelId, modelsForCloning} from '../src/lib/models.ts';

const d = (id, isDefault = false) => ({id, isDefault});
const ids = (l) => l.map((x) => x.id);
const list = [d('a'), d('def', true), d('b'), d('usb')];
assert.deepEqual(ids(currentFirst(list, 'usb')), ['usb', 'def', 'a', 'b']);
assert.deepEqual(ids(currentFirst(list, null)), ['def', 'a', 'b', 'usb']);
assert.deepEqual(ids(currentFirst(list, 'def')), ['def', 'a', 'b', 'usb']);

const status = (phase, model = 'mel') => ({revision: 1, model, name: 'Mel', phase, downloadedBytes: null, totalBytes: null, detail: null});
// The stage on screen shows this install: the banner steps aside.
assert.equal(stageShowsInstall(status('installing'), 'mel'), true);
// Another screen, or the stage showing something else: the banner shows.
assert.equal(stageShowsInstall(status('installing'), null), false);
assert.equal(stageShowsInstall(status('installing', 'other'), 'mel'), false);
// Over: the outcome shows in the banner.
assert.equal(stageShowsInstall(status('installed'), 'mel'), false);
assert.equal(stageShowsInstall(null, 'mel'), false);
// The model list of New voice: the current model first, even one that
// does not clone (shown, not selectable); then the models that clone.
const models = [{id: 'omnivoice', clones: true}, {id: 'zonos3-mini', clones: true}, {id: 'kokoro', clones: false}];
assert.deepEqual(ids(modelsForCloning(models, 'zonos3-mini')), ['zonos3-mini', 'omnivoice']);
assert.deepEqual(ids(modelsForCloning(models, 'kokoro')), ['kokoro', 'omnivoice', 'zonos3-mini']);
assert.deepEqual(ids(modelsForCloning(models, null)), ['omnivoice', 'zonos3-mini']);
const voices = [{id: 'v1', model: 'kokoro'}];
assert.equal(currentModelId(voices, 'v1', 'omnivoice'), 'kokoro');
assert.equal(currentModelId(voices, null, 'omnivoice'), 'omnivoice');
// The one rule of every list (current.ts, cs-server `current`): one
// current item, several roles, none, the rest stable, idempotent.
const xs = ['a', 'b', 'c', 'd'];
assert.deepEqual(ordered(xs, [['in-use', (x) => x === 'c']]), ['c', 'a', 'b', 'd']);
const two = markedFirst(xs, [
  ['assistant', (x) => x === 'd'],
  ['default', (x) => x === 'b' || x === 'd'],
]);
assert.deepEqual(two.map((m) => m.item), ['d', 'b', 'a', 'c']);
assert.deepEqual(two[0].roles, ['assistant', 'default']);
assert.deepEqual(two[1].roles, ['default']);
assert.deepEqual(two[2].roles, []);
assert.deepEqual(ordered(xs, [['in-use', () => false]]), xs);
const rules = [['in-use', (x) => x === 'c' || x === 'e'], ['default', (x) => x === 'a']];
const once = ordered(['a', 'b', 'c', 'd', 'e'], rules);
assert.deepEqual(once, ['c', 'e', 'a', 'b', 'd']);
assert.deepEqual(ordered(once, rules), once);
console.log('lists and banners: ok');

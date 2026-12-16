// node tests/voice-groups.mjs (Node 24 strips the types itself).
// Voices grouped by name, one line per model, as cs-server's grouped_by_name.
import assert from 'node:assert/strict';
import {groupByName, nameAdjacent, nameConflicts, voiceNameKey} from '../src/lib/voiceGroups.ts';

const v = (id, name, model, installed = true) => ({id, name, model, installed});
const voices = [
  v('b1', 'Bob', 'omnivoice'),
  v('a1', 'Alice', 'omnivoice', false),
  v('c1', 'Carol', 'kokoro'),
  v('a2', 'alice', 'zonos3-mini'),
  v('a3', 'Alicé', 'kokoro'),
];

// Case and accents aside, as the engine compares names.
assert.equal(voiceNameKey(' Alicé '), 'alice');

// Sections in order of first appearance; inside, current then installed.
const groups = groupByName(voices, (x) => x.name, {
  current: (x) => x.id === 'a3',
  installed: (x) => x.installed,
});
assert.deepEqual(
  groups.map((g) => [g.name, g.voices.map((x) => x.id)]),
  [
    ['Bob', ['b1']],
    ['Alice', ['a3', 'a2', 'a1']],
    ['Carol', ['c1']],
  ],
);
// Flattened: same-name voices adjacent, the order kept otherwise.
assert.deepEqual(
  nameAdjacent(voices, (x) => x.name).map((x) => x.id),
  ['b1', 'a1', 'a2', 'a3', 'c1'],
);
// Applying it again changes nothing.
const once = nameAdjacent(voices, (x) => x.name);
assert.deepEqual(nameAdjacent(once, (x) => x.name), once);

// One name and one model is one voice: what a new one would replace.
assert.deepEqual(nameConflicts(voices, 'ALICE', ['zonos3-mini', 'pocket-tts']).map((x) => x.id), ['a2']);
assert.deepEqual(nameConflicts(voices, 'Alice', ['pocket-tts']), []);
assert.deepEqual(nameConflicts(voices, 'Dave', ['omnivoice']), []);
console.log('voice groups: ok');

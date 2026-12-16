// node tests/launch-destination.mjs (Node 24 strips the types itself).
// Where the window opens at launch, once the wizard is done.
import assert from 'node:assert/strict';
import {launchDestination} from '../src/lib/launch.ts';

const at = (assistantReady, hasVoices, alreadyChosen = false) =>
  launchDestination({assistantReady, hasVoices, alreadyChosen});
// The assistant in use with a brain ready: the Assistant, voices or not.
assert.equal(at(true, true), 'assistant');
assert.equal(at(true, false), 'assistant');
// No brain ready, or the assistant declined (the backend then says not
// ready): the former rule, Generate with a voice, otherwise Voices.
assert.equal(at(false, true), 'generate');
assert.equal(at(false, false), 'voices');
// Something chose a destination while loading: left as it is.
assert.equal(at(true, true, true), null);
assert.equal(at(false, false, true), null);
console.log('launch destination: ok');

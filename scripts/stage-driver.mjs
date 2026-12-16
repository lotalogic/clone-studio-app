#!/usr/bin/env node
// The stage's developer driver (docs/stage.md, "Developer driver"): drives a
// running debug build of the app without a microphone. Node 22 or later
// (built-in fetch and WebSocket), no dependency.
//
//   node scripts/stage-driver.mjs <settings.json> <command> [args]
//
// <settings.json> is the app's settings file (its data root), read for the
// stage's port and token; the token is never printed. Commands:
//   heard [--wait [--timeout <s>]] "<text>"
//                            the text as the owner's transcribed utterance;
//                            --wait: until THAT utterance (its sequence number)
//                            has its final outcome and the turn and the step
//                            have settled (30 s at most by default), then its
//                            code, the interpreter's fields and the step
//   state                    the snapshot (workflow, step, cards, page, outcomes;
//                            the file browser's listing when it shows; on a
//                            confirm, its trusted texts and its confirm node)
//   scene                    the scene and the cards: each node's id, type,
//                            trusted flag and visible texts (160 chars each)
//   page                     the page shown: host, state, counts (never its text)
//   pause | resume           the microphone, as the Conversation header's
//                            Pause assistant / Resume listening button
//   files                    the file browser's listing: id, kind, size, name
//   open <entry id>          the file browser: open a folder or pick a file
//   select <entry id> [one|toggle|range]
//                            the file browser: select an entry (default one;
//                            toggle adds or removes it, range extends to it)
//   nav <up|back|forward|confirm|clear|all>   the file browser's own buttons
//   place <place id>         the file browser: a place (Downloads…)
//   crumb <crumb id>         the file browser: a folder of the path
//   press <node> [json]      a press on a node (a card's button: value "confirm")
//   change <node> <json>     a change (a checkbox: true)
//   submit <node> <json>     a form's submit (its values)
//   wait <ms | step id>      sleep, or wait (30 s at most) until that step shows
//   watch                    print the stage's messages, one line each
//
// The WebSocket says `dev: true` in its hello: in a debug build it then counts
// as no page (the app's framed page, its browser window and "the stage is
// seen" are as without it).

import {readFileSync} from 'node:fs';

const [, , settingsPath, command, ...args] = process.argv;

function usage(msg) {
  if (msg) {
    console.error(msg);
  }
  console.error(
    'usage: node scripts/stage-driver.mjs <settings.json> heard [--wait [--timeout <s>]] "<text>" | state | scene | page | pause | resume | files | open <id> | select <id> [one|toggle|range] | nav <up|back|forward|confirm|clear|all> | place <id> | crumb <id> | press <node> [json] | change <node> <json> | submit <node> <json> | wait <ms|step id> | watch',
  );
  process.exit(2);
}

if (!settingsPath || !command) {
  usage();
}

let port;
let token;
try {
  const s = JSON.parse(readFileSync(settingsPath, 'utf8'));
  port = s.stagePort;
  token = s.stageToken;
  if (s.stageEnabled === false) {
    usage('The stage is off in these settings (stageEnabled: false).');
  }
} catch (e) {
  usage(`Cannot read the settings: ${e.message}`);
}
if (!port || !token) {
  usage('The settings have no stage port or token yet (start the app once).');
}

const base = `http://127.0.0.1:${port}`;
const auth = {authorization: `Bearer ${token}`};

function parseJson(text, what) {
  try {
    return JSON.parse(text);
  } catch {
    usage(`${what} is not JSON: ${text}`);
  }
}

async function http(method, path, body) {
  let r;
  try {
    r = await fetch(base + path, {
      method,
      headers: body ? {...auth, 'content-type': 'application/json'} : auth,
      body: body ? JSON.stringify(body) : undefined,
    });
  } catch (e) {
    console.error(`No stage on port ${port}: ${e.cause?.code ?? e.message} (is the app running on these settings?)`);
    process.exit(1);
  }
  const text = await r.text();
  if (!r.ok) {
    console.error(`${method} ${path}: ${r.status} ${text}`);
    if (r.status === 404) {
      console.error('(a release build, or an older debug build, has no driver)');
    }
    process.exit(1);
  }
  return text ? JSON.parse(text) : null;
}

const state = () => http('GET', '/stage/dev/state');

// A driver connection: resolves once the snapshot is in, with the socket and
// the latest rev (kept up to date).
function connect(onMessage) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(`ws://127.0.0.1:${port}/stage/ws`, {
      headers: {origin: base},
    });
    const conn = {ws, rev: 0};
    let ready = false;
    ws.onopen = () => {
      ws.send(JSON.stringify({type: 'hello', protocol: 1, token, embedded: false, dev: true}));
    };
    ws.onmessage = ev => {
      let m;
      try {
        m = JSON.parse(ev.data);
      } catch {
        return;
      }
      if (typeof m.rev === 'number') {
        conn.rev = m.rev;
      }
      onMessage?.(m);
      // The snapshot ends with the presence.
      if (!ready && m.type === 'presence') {
        ready = true;
        resolve(conn);
      }
    };
    ws.onclose = ev => {
      if (!ready) {
        reject(new Error(`the stage closed the socket (${ev.code} ${ev.reason})`));
      } else if (command === 'watch') {
        console.log(`closed (${ev.code})`);
        process.exit(0);
      }
    };
    ws.onerror = () => {};
    setTimeout(() => !ready && reject(new Error('no snapshot from the stage in 5 s')), 5000);
  });
}

async function send(name, id, value) {
  if (!id) {
    usage(`${name} needs a node id`);
  }
  const conn = await connect();
  const msg = {type: 'event', rev: conn.rev, id, name};
  if (value !== undefined) {
    msg.value = value;
  }
  conn.ws.send(JSON.stringify(msg));
  // Let the host act before the socket goes.
  await new Promise(r => setTimeout(r, 400));
  conn.ws.close();
  console.log(`${name} ${id} sent (rev ${conn.rev})`);
}

function line(m) {
  switch (m.type) {
    case 'scene': {
      const root = m.root;
      return `scene rev ${m.rev}${m.title ? ` "${m.title}"` : ''}${root ? ` root ${root.id} (${root.kind})` : ' (none)'}`;
    }
    case 'patch':
      return `patch rev ${m.rev}: ${m.ops.map(o => `${o.op} ${o.id ?? ''}`.trim()).join(', ')}`;
    case 'cards':
      return `cards: ${m.cards.length ? m.cards.map(c => c.id).join(', ') : 'none'}`;
    case 'presence':
      return `presence ${m.state}`;
    case 'caption':
      return `caption ${m.role}: ${m.text}`;
    case 'toast':
      return `toast ${m.tone ?? ''}: ${m.text ?? ''}`;
    case 'ignored':
      return `ignored ${m.reason ?? ''}`;
    default:
      return m.type;
  }
}

// High-rate streams, not worth a line each.
const QUIET = new Set(['audio', 'spectrum', 'level', 'pong']);

// The file browser's listing in the snapshot, or exit.
async function files() {
  const s = await state();
  const f = s.workflow?.files;
  if (!f) {
    console.error(`No file browser on screen (step ${s.workflow?.id ?? 'none'}).`);
    process.exit(1);
  }
  return f;
}

// A press on the file browser, as the page sends it.
const browse = value => send('press', 'files', value);

switch (command) {
  case 'heard': {
    let rest = args;
    const wait = rest[0] === '--wait';
    if (wait) {
      rest = rest.slice(1);
    }
    let timeout = 30;
    if (wait && rest[0] === '--timeout') {
      timeout = Number(rest[1]);
      if (!(timeout > 0)) {
        usage('--timeout takes a number of seconds');
      }
      rest = rest.slice(2);
    }
    const text = rest.join(' ');
    if (!text.trim()) {
      usage('heard needs a text');
    }
    const r = await http('POST', '/stage/dev/heard', {text});
    const seq = r?.seq;
    console.log(`heard: ${text.length} chars queued (seq ${seq ?? '?'})`);
    if (!wait) {
      break;
    }
    if (typeof seq !== 'number') {
      console.error('this build gives no sequence number: cannot wait for this utterance');
      process.exit(1);
    }
    const until = Date.now() + timeout * 1000;
    const mine = s => (s.outcomes ?? []).filter(o => o.seq === seq);
    let end;
    let s;
    // Its own final outcome first (an utterance's fate, or a reason it was
    // ignored), never an earlier utterance's.
    for (;;) {
      s = await state();
      end = mine(s).find(o => o.kind === 'utterance' || o.kind === 'ignored');
      if (end) {
        break;
      }
      if (Date.now() > until) {
        console.error(`no outcome for seq ${seq} in ${timeout} s`);
        process.exit(1);
      }
      await new Promise(r => setTimeout(r, 200));
    }
    // Then the turn and the step settle (a request to the brain, a step at
    // work), within the same bound.
    while ((s.turn_running || s.workflow?.busy) && Date.now() < until) {
      await new Promise(r => setTimeout(r, 250));
      s = await state();
    }
    console.log(`outcome: ${end.kind} ${end.code} (seq ${seq})`);
    for (const o of mine(s).filter(o => o.kind === 'interpreter')) {
      console.log(`interpreter: ${o.code} ${JSON.stringify(o.detail ?? {})}`);
    }
    if (s.turn_running || s.workflow?.busy) {
      console.log('(still at work when the wait ended)');
    }
    console.log(`step now: ${s.workflow?.id ?? 'none'}${s.workflow?.workflow ? ` (${s.workflow.workflow})` : ''}`);
    break;
  }
  case 'scene': {
    const v = await http('GET', '/stage/dev/scene');
    const print = n => {
      const texts = Object.entries(n.texts ?? {})
        .map(([k, t]) => `${k}=${JSON.stringify(t)}`)
        .join(' ');
      console.log(`${'  '.repeat(n.depth)}${n.id} (${n.type})${n.trusted ? ' trusted' : ''}${texts ? ` ${texts}` : ''}`);
    };
    console.log(`scene rev ${v.rev}${v.title ? ` "${v.title}"` : ''}${v.nodes.length ? '' : ' (none)'}`);
    v.nodes.forEach(print);
    if (v.cards.length) {
      console.log('cards:');
      v.cards.forEach(print);
    }
    break;
  }
  case 'pause':
  case 'resume': {
    const st = await http('POST', '/stage/dev/mic', {on: command === 'resume'});
    console.log(`microphone ${command === 'resume' ? 'resumed' : 'paused'}: ${JSON.stringify(st)}`);
    break;
  }
  case 'page':
    console.log(JSON.stringify(await http('GET', '/stage/dev/page'), null, 2));
    break;
  case 'files': {
    const f = await files();
    console.log(`folder ${f.folder ?? '?'}, page ${(f.page ?? 0) + 1}/${f.pages ?? 1}, ${f.total ?? f.entries.length} entries`);
    for (const e of f.entries) {
      const size = e.size === undefined ? '' : ` ${e.size} B`;
      const flags = [e.disabled && 'disabled', e.selected && 'selected'].filter(Boolean).join(',');
      console.log(`${e.id}\t${e.kind}${size}\t${e.name}${flags ? `\t(${flags})` : ''}`);
    }
    break;
  }
  case 'open':
  case 'select': {
    if (!args[0]) {
      usage(`${command} needs an entry id (see: files)`);
    }
    const value = {action: command, entry: args[0]};
    if (command === 'select') {
      const how = args[1] ?? 'one';
      if (!['one', 'toggle', 'range'].includes(how)) {
        usage('select takes one, toggle or range');
      }
      value.how = how;
    }
    await files();
    await browse(value);
    break;
  }
  case 'nav': {
    const what = args[0];
    if (!['up', 'back', 'forward', 'confirm', 'clear', 'all'].includes(what)) {
      usage('nav takes up, back, forward, confirm, clear or all');
    }
    await files();
    await browse({action: what});
    break;
  }
  case 'place':
    await files();
    await browse({action: 'place', place: args[0]});
    break;
  case 'crumb':
    await files();
    await browse({action: 'crumb', crumb: args[0]});
    break;
  case 'state':
    console.log(JSON.stringify(await state(), null, 2));
    break;
  case 'press':
    await send('press', args[0], args[1] === undefined ? undefined : parseJson(args[1], 'the value'));
    break;
  case 'change':
    await send('change', args[0], parseJson(args[1] ?? '', 'the value'));
    break;
  case 'submit':
    await send('submit', args[0], parseJson(args[1] ?? '', 'the value'));
    break;
  case 'wait': {
    const what = args[0];
    if (!what) {
      usage('wait needs a number of ms or a step id');
    }
    if (/^\d+$/.test(what)) {
      await new Promise(r => setTimeout(r, Number(what)));
      break;
    }
    const until = Date.now() + 30_000;
    for (;;) {
      const s = await state();
      if (s.workflow?.id === what) {
        console.log(`step ${what} (${s.workflow.workflow}): ${s.workflow.title ?? ''}`);
        break;
      }
      if (Date.now() > until) {
        console.error(`step ${what} not shown in 30 s; now: ${s.workflow?.id ?? 'no workflow'}`);
        process.exit(1);
      }
      await new Promise(r => setTimeout(r, 250));
    }
    break;
  }
  case 'watch':
    await connect(m => {
      if (!QUIET.has(m.type)) {
        console.log(`${new Date().toISOString().slice(11, 23)} ${line(m)}`);
      }
    });
    // Runs until interrupted (Ctrl-C) or the stage closes the socket.
    await new Promise(() => {});
    break;
  default:
    usage(`unknown command: ${command}`);
}

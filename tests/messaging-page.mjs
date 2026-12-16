// Offline DOM checks against the production host script, with no site session.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtempSync, readFileSync, writeFileSync, rmSync} from 'node:fs';
import {resolve, join} from 'node:path';
import {pathToFileURL} from 'node:url';

const root = resolve(import.meta.dirname, '..');
const temp = mkdtempSync(join(root, '.messaging-fixture-'));
const browser = process.env.TEST_BROWSER || 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe';
try {
  const fixture = readFileSync(join(root, 'tests/fixtures/discord.html'), 'utf8');
  const control = readFileSync(join(root, 'src-tauri/src/page_controls.js'), 'utf8');
  const checks = `
    const control = ${control};
    const results = {};
    results.rows = control({action: 'find'});
    results.notes = control({action: 'inspect', kind: 'audio'});
    results.messagesBefore = control({action: 'messages'});
    const incoming = document.createElement('article');
    incoming.setAttribute('data-message-id', 'msg-42');
    incoming.textContent = 'Are you free tonight?';
    document.querySelector('[role="log"]').append(incoming);
    results.messagesAfter = control({action: 'messages'});
    // Runs of messages on one side, each run's author named once by a
    // heading; hovering a row mounts its toolbar (an edit control on the
    // user's own rows only), as a page does on pointer events.
    const run = (author, text, own) => {
      const li = document.createElement('li');
      if (author) {
        const h = document.createElement('h3');
        h.innerHTML = '<span>' + author + '</span> <time>14:12</time>';
        li.append(h);
      }
      const body = document.createElement('div');
      body.textContent = text;
      li.append(body);
      li.addEventListener('mouseover', () => {
        if (li.querySelector('.bar')) return;
        const bar = document.createElement('div');
        bar.className = 'bar';
        bar.innerHTML = '<button aria-label="Add Reaction">+</button><button aria-label="' +
          (own ? 'Edit' : 'Reply') + '">e</button><button aria-label="More">m</button>';
        li.append(bar);
      });
      document.querySelector('[role="log"]').append(li);
    };
    run('John', 'Hello there', true);
    run(null, 'Still me', true);
    run('Alice', 'Hi John', false);
    results.authored = control({action: 'messages'});
    const row = text => results.authored.messages.find(m => m.text.includes(text));
    results.hoverOwn = control({action: 'hover', target: row('Still me').id});
    results.revealedOwn = control({action: 'revealed'});
    results.hoverTheirs = control({action: 'hover', target: row('Hi John').id});
    results.revealedTheirs = control({action: 'revealed'});
    results.compose = control({action: 'find_compose'});
    const channel = results.rows.items.find(row => row.title === 'general');
    results.open = control({action: 'click', target: channel.id});
    results.header = document.querySelector('h1').textContent;
    document.getElementById('record').remove();
    results.fallback = control({action: 'find_compose'});
    document.querySelector('[aria-haspopup]').click();
    results.menu = control({action: 'inspect'});
    const output = document.createElement('pre');
    output.id = 'checks';
    output.textContent = JSON.stringify(results);
    document.body.append(output);
  `;
  const page = join(temp, 'fixture.html');
  writeFileSync(page, `${fixture}<script>${checks}</script>`);
  const dom = execFileSync(browser, [
    '--headless', '--disable-gpu', '--no-first-run', '--disable-background-networking',
    `--user-data-dir=${join(temp, 'profile')}`, '--window-size=1200,900',
    '--dump-dom', pathToFileURL(page).href,
  ], {encoding: 'utf8', timeout: 60000, maxBuffer: 2 * 1024 * 1024, stdio: ['ignore', 'pipe', 'ignore']});
  const encoded = dom.match(/<pre id="checks">([\s\S]*?)<\/pre>/)?.[1];
  assert.ok(encoded, 'fixture completed');
  const r = JSON.parse(encoded.replaceAll('&quot;', '"').replaceAll('&lt;', '<').replaceAll('&gt;', '>').replaceAll('&amp;', '&'));
  const rows = r.rows.items.filter(row => row.row && row.list === 'tree');
  assert.deepEqual(rows.map(row => row.title), ['Alice Taylor', 'Alice Miller', 'general']);
  assert.deepEqual(r.notes.elements.filter(item => item.duration_secs).map(item => item.duration_secs), [12, 17, 8]);
  assert.equal(r.compose.status, 'found_compose');
  assert.ok(r.compose.record && r.compose.box);
  assert.equal(r.open.status, 'click_dispatched');
  assert.equal(r.header, 'general');
  assert.equal(r.fallback.status, 'not_found');
  assert.ok(r.fallback.box, 'file fallback retains a composer');
  assert.ok(r.menu.elements.flatMap(item => [item, ...(item.controls || [])]).some(item => item.label === 'Download'));
  assert.equal(r.messagesBefore.status, 'messages');
  assert.equal(r.messagesBefore.open_title, 'Alice Taylor');
  assert.equal(r.messagesBefore.messages.length, 3);
  assert.ok(r.messagesBefore.messages.every(m => m.kind === 'audio' && m.id && m.key));
  assert.equal(r.messagesAfter.messages.length, 4);
  assert.equal(r.messagesAfter.messages[3].kind, 'text');
  assert.equal(r.messagesAfter.messages[3].key, 'attr:msg-42');
  assert.equal(r.messagesAfter.messages[3].text, 'Are you free tonight?');
  // Authors carried over a run; the hover reveals the edit control on the
  // user's own row only.
  assert.deepEqual(r.authored.messages.slice(-3).map(m => m.author), ['John', 'John', 'Alice']);
  assert.ok(r.authored.messages.slice(0, -3).every(m => m.author === undefined));
  assert.equal(r.hoverOwn.status, 'hover_events_dispatched');
  assert.deepEqual(r.revealedOwn.elements.map(e => e.label), ['Add Reaction', 'Edit', 'More']);
  assert.equal(r.hoverTheirs.status, 'hover_events_dispatched');
  assert.deepEqual(r.revealedTheirs.elements.map(e => e.label), ['Add Reaction', 'Reply', 'More']);
  console.log('messaging page: 24 assertions passed (synthetic Discord structure)');
} finally {
  rmSync(temp, {recursive: true, force: true, maxRetries: 5, retryDelay: 200});
}

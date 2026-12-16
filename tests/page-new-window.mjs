// Offline checks for src-tauri/src/page_new_window.js (`npm run page:check`,
// Node, no browser): the script runs in a fresh context over a small fake
// window and document, and every navigation it starts is recorded as a
// `location.assign` call. What WebKit does with those navigations (the
// host's policy, the back list) needs the real webview and is not checked.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {dirname, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import vm from 'node:vm';

const here = dirname(fileURLToPath(import.meta.url));
const source = readFileSync(resolve(here, '../src-tauri/src/page_new_window.js'), 'utf8');

class El {
  constructor(tag, attrs = {}, parent = null) {
    this.nodeType = 1;
    this.tagName = tag.toUpperCase();
    this.attrs = {...attrs};
    this.parentNode = parent;
  }
  getAttribute(k) {
    return k in this.attrs ? this.attrs[k] : null;
  }
  hasAttribute(k) {
    return k in this.attrs;
  }
  setAttribute(k, v) {
    this.attrs[k] = String(v);
  }
  closest(sel) {
    for (let n = this; n; n = n.parentNode) {
      if (n.nodeType === 1 && sel.split(',').some((s) => n.tagName === s.split('[')[0].toUpperCase() && n.hasAttribute('href'))) {
        return n;
      }
    }
    return null;
  }
}

function page({url = 'https://news.google.com/home?hl=fr', frames = {}} = {}) {
  const assigned = [];
  const listeners = {};
  const nativeCalls = [];
  const location = {
    href: url,
    assign: (u) => assigned.push(u),
  };
  const w = {
    name: '',
    frames,
    document: {baseURI: url},
    location,
    open: (...args) => {
      nativeCalls.push(args);
      return null;
    },
    addEventListener: (type, fn, capture) => {
      (listeners[type] ||= []).push({fn, capture});
    },
    URL,
  };
  w.top = w;
  w.window = w;
  const before = new Set(Object.keys(w));
  const ctx = vm.createContext(w);
  vm.runInContext(source, ctx);
  const added = Object.keys(w).filter((k) => !before.has(k));
  const fire = (type, target, extra = {}) => {
    const e = {
      type,
      target,
      button: 0,
      defaultPrevented: false,
      preventDefault() {
        this.defaultPrevented = true;
      },
      ...extra,
    };
    if (extra.pagePrevents) e.defaultPrevented = true;
    for (const l of listeners[type] ?? []) l.fn(e);
    return e;
  };
  return {w, assigned, nativeCalls, listeners, added, fire, open: (...a) => vm.runInContext('open', ctx)(...a)};
}

// Nothing new on the window: only `open` replaced, listeners in the bubble phase.
{
  const p = page();
  assert.deepEqual(p.added, []);
  assert.notEqual(p.w.open.name, '');
  assert.deepEqual(Object.keys(p.listeners).sort(), ['auxclick', 'click', 'submit']);
  assert.ok(Object.values(p.listeners).flat().every((l) => l.capture === false));
  assert.ok(!/__TAURI|webkit\.messageHandlers|\bipc\b|postMessage\(/.test(source.replace(/postMessage\(\) \{\}/, '')));
  assert.ok(/^\(\(\) => \{/m.test(source) && source.trimEnd().endsWith('})();'));
}

// A Google News article: a relative `target=_blank` link, resolved and opened in place.
{
  const p = page();
  const a = new El('a', {href: './read/CBMiABC?hl=fr&gl=FR&ceid=FR%3Afr', target: '_blank'});
  const span = new El('span', {}, a);
  const e = p.fire('click', span);
  assert.ok(e.defaultPrevented);
  assert.deepEqual(p.assigned, ['https://news.google.com/read/CBMiABC?hl=fr&gl=FR&ceid=FR%3Afr']);
}

// Plain links, `_self`, `_top`, downloads, other schemes, option-click and
// links the page handles itself are left alone.
{
  const p = page();
  for (const attrs of [
    {href: '/a'},
    {href: '/a', target: '_self'},
    {href: '/a', target: '_TOP'},
    {href: '/f.pdf', target: '_blank', download: ''},
    {href: 'mailto:a@example.org', target: '_blank'},
    {href: 'tel:+33100000000', target: '_blank'},
    {href: 'javascript:void(0)', target: '_blank'},
  ]) {
    const e = p.fire('click', new El('a', attrs));
    assert.equal(e.defaultPrevented, false, JSON.stringify(attrs));
  }
  assert.equal(p.fire('click', new El('a', {href: '/a', target: '_blank'}), {altKey: true}).defaultPrevented, false);
  p.fire('click', new El('a', {href: '/a', target: '_blank'}), {pagePrevents: true});
  p.fire('click', new El('a', {href: '/a', target: '_blank'}), {button: 2});
  assert.deepEqual(p.assigned, []);
}

// A named target that is an existing frame stays a frame navigation; an
// unknown name is a new window.
{
  const frame = {};
  frame.window = frame;
  const p = page({frames: {content: frame}});
  assert.equal(p.fire('click', new El('a', {href: '/x', target: 'content'})).defaultPrevented, false);
  assert.equal(p.fire('click', new El('area', {href: '/y', target: 'other'})).defaultPrevented, true);
  assert.deepEqual(p.assigned, ['https://news.google.com/y']);
}

// Cmd/Ctrl/Shift-clicks and middle clicks: in place.
{
  const p = page({url: 'https://www.google.com/search?q=lyon'});
  p.fire('click', new El('a', {href: 'https://fr.wikipedia.org/wiki/Lyon'}), {metaKey: true});
  p.fire('click', new El('a', {href: '/url?q=x'}), {ctrlKey: true});
  p.fire('auxclick', new El('a', {href: 'https://example.org/'}), {button: 1});
  p.fire('auxclick', new El('a', {href: 'https://example.org/'}), {button: 2});
  assert.deepEqual(p.assigned, [
    'https://fr.wikipedia.org/wiki/Lyon',
    'https://www.google.com/url?q=x',
    'https://example.org/',
  ]);
}

// Forms aimed at a new window submit in place; the submitter's formtarget wins.
{
  const p = page();
  const f = new El('form', {target: '_blank', action: '/s'});
  assert.equal(p.fire('submit', f).defaultPrevented, false);
  assert.equal(f.getAttribute('target'), '_top');
  const g = new El('form', {action: '/s'});
  const b = new El('button', {formtarget: '_blank'}, g);
  p.fire('submit', g, {submitter: b});
  assert.equal(b.getAttribute('formtarget'), '_top');
  const h = new El('form', {action: '/s'});
  p.fire('submit', h);
  assert.equal(h.getAttribute('target'), null);
}

// window.open(url): in place, a stand-in window back; noopener gives null.
{
  const p = page();
  const win = p.w.open('/read/X', '_blank');
  assert.deepEqual(p.assigned, ['https://news.google.com/read/X']);
  assert.equal(typeof win.focus, 'function');
  win.focus();
  win.close();
  assert.equal(win.closed, true);
  assert.equal(p.w.open('https://example.org/', '_blank', 'noopener,noreferrer'), null);
  assert.equal(p.w.open('https://example.org/b', '', 'width=500, noopener'), null);
  assert.equal(p.assigned.length, 3);
  // `_self` and other schemes are the platform's.
  p.w.open('/same', '_self');
  p.w.open('mailto:a@example.org');
  assert.equal(p.nativeCalls.length, 2);
  assert.equal(p.assigned.length, 3);
}

// window.open('') then the script sets the location, in every usual way.
{
  const p = page();
  const ways = [
    (w) => (w.location = 'https://a.example/1'),
    (w) => (w.location.href = '/2'),
    (w) => w.location.assign('/3'),
    (w) => w.location.replace('/4'),
    (w) => (w.document.location = '/5'),
    (w) => (w.document.location.href = '/6'),
  ];
  for (const set of ways) {
    const w = p.w.open('', '_blank');
    assert.ok(w);
    set(w);
  }
  const w = p.w.open('about:blank');
  w.document.open();
  w.document.write('<META HTTP-EQUIV="refresh" content="0; url=https://b.example/?a=1&amp;b=2">');
  w.document.close();
  assert.deepEqual(p.assigned, [
    'https://a.example/1',
    'https://news.google.com/2',
    'https://news.google.com/3',
    'https://news.google.com/4',
    'https://news.google.com/5',
    'https://news.google.com/6',
    'https://b.example/?a=1&b=2',
  ]);
  // A stand-in told to go to another scheme does nothing.
  p.w.open('').location = 'javascript:alert(1)';
  assert.equal(p.assigned.length, 7);
}

// In a cross-origin frame the top is out of reach: the platform's path.
{
  const p = page({url: 'https://ads.example/frame'});
  p.w.top = {
    get location() {
      throw new Error('SecurityError');
    },
  };
  assert.equal(p.fire('click', new El('a', {href: '/x', target: '_blank'})).defaultPrevented, false);
  p.w.open('/x');
  assert.equal(p.nativeCalls.length, 1);
  assert.deepEqual(p.assigned, []);
}

// The dialog plugin's stand-ins (they call a refused IPC; confirm returns a
// Promise) become a plain Cancel; native ones are kept.
{
  const p = page();
  assert.equal(typeof p.w.confirm, 'undefined');
  const q = (() => {
    const w = {document: {baseURI: 'https://a.example/'}, location: {assign() {}}, open() {}, addEventListener() {}, URL,
      confirm: async () => true, alert: () => {}};
    w.top = w;
    w.window = w;
    vm.runInContext(source, vm.createContext(w));
    return w;
  })();
  assert.equal(q.confirm('Delete?'), false);
  assert.equal(q.alert('x'), undefined);
}

console.log('page new-window script: all checks passed');

// A minimal DOM for the stage's checks under Node: enough of Element,
// events, focus and a few selectors for the renderer and its blocks. Any
// write to innerHTML/outerHTML throws, so a test fails if scene text is
// ever parsed as markup.

class Node_ {
  constructor() {
    this.parentNode = null;
    this.childNodes = [];
  }
  get parentElement() {
    return this.parentNode instanceof Element_ ? this.parentNode : null;
  }
  get isConnected() {
    let n = this;
    while (n.parentNode) n = n.parentNode;
    return n === globalThis.document;
  }
  get textContent() {
    return this.childNodes.map((c) => c.textContent).join('');
  }
  set textContent(v) {
    for (const c of this.childNodes) c.parentNode = null;
    this.childNodes = [];
    if (v !== '' && v !== null && v !== undefined) this._insert(new Text_(String(v)), null);
  }
  _insert(node, ref) {
    if (node instanceof Fragment_) {
      for (const c of [...node.childNodes]) this._insert(c, ref);
      return node;
    }
    if (node.parentNode) node.parentNode._detach(node);
    const i = ref ? this.childNodes.indexOf(ref) : -1;
    if (ref && i < 0) throw new Error('NotFoundError: ref is not a child');
    if (i < 0) this.childNodes.push(node);
    else this.childNodes.splice(i, 0, node);
    node.parentNode = this;
    return node;
  }
  _detach(node) {
    const i = this.childNodes.indexOf(node);
    if (i >= 0) this.childNodes.splice(i, 1);
    node.parentNode = null;
  }
  appendChild(n) {
    return this._insert(n, null);
  }
  insertBefore(n, ref) {
    return this._insert(n, ref ?? null);
  }
  removeChild(n) {
    this._detach(n);
    return n;
  }
  append(...ns) {
    for (const n of ns) this._insert(typeof n === 'string' ? new Text_(n) : n, null);
  }
  prepend(...ns) {
    const first = this.childNodes[0] ?? null;
    for (const n of ns) this._insert(typeof n === 'string' ? new Text_(n) : n, first);
  }
  replaceChildren(...ns) {
    for (const c of [...this.childNodes]) this._detach(c);
    this.append(...ns);
  }
  remove() {
    this.parentNode?._detach(this);
  }
  replaceWith(n) {
    const p = this.parentNode;
    if (!p) return;
    p._insert(n, this);
    p._detach(this);
  }
  contains(n) {
    for (let x = n; x; x = x.parentNode) if (x === this) return true;
    return false;
  }
}

class Text_ extends Node_ {
  constructor(t) {
    super();
    this.data = t;
  }
  get textContent() {
    return this.data;
  }
  set textContent(v) {
    this.data = String(v);
  }
}

class Fragment_ extends Node_ {}

class ClassList {
  constructor(el) {
    this.el = el;
  }
  get _set() {
    return new Set(this.el.className.split(/\s+/).filter(Boolean));
  }
  _write(s) {
    this.el.className = [...s].join(' ');
  }
  add(...c) {
    const s = this._set;
    c.forEach((x) => s.add(x));
    this._write(s);
  }
  remove(...c) {
    const s = this._set;
    c.forEach((x) => s.delete(x));
    this._write(s);
  }
  toggle(c, force) {
    const s = this._set;
    const on = force === undefined ? !s.has(c) : !!force;
    if (on) s.add(c);
    else s.delete(c);
    this._write(s);
    return on;
  }
  contains(c) {
    return this._set.has(c);
  }
}

const camelToData = (k) => 'data-' + k.replace(/[A-Z]/g, (m) => '-' + m.toLowerCase());

// An element's inline style: plain properties, and the three methods the
// blocks call for custom properties.
class Style_ {
  setProperty(k, v) {
    this[k] = String(v);
  }
  getPropertyValue(k) {
    return this[k] ?? '';
  }
  removeProperty(k) {
    delete this[k];
  }
}

class Element_ extends Node_ {
  constructor(tag) {
    super();
    this.tagName = tag.toUpperCase();
    this.attributes = new Map();
    this.style = new Style_();
    this.listeners = new Map();
    this.classList = new ClassList(this);
    const self = this;
    this.dataset = new Proxy(
      {},
      {
        get: (_t, k) => (typeof k === 'string' ? self.getAttribute(camelToData(k)) ?? undefined : undefined),
        set: (_t, k, v) => {
          self.setAttribute(camelToData(k), String(v));
          return true;
        },
        deleteProperty: (_t, k) => {
          self.removeAttribute(camelToData(k));
          return true;
        },
      },
    );
  }
  get className() {
    return this.attributes.get('class') ?? '';
  }
  set className(v) {
    this.attributes.set('class', String(v));
  }
  get id() {
    return this.attributes.get('id') ?? '';
  }
  set id(v) {
    this.attributes.set('id', String(v));
  }
  get hidden() {
    return this.attributes.has('hidden');
  }
  set hidden(v) {
    if (v) this.attributes.set('hidden', '');
    else this.attributes.delete('hidden');
  }
  get title() {
    return this.attributes.get('title') ?? '';
  }
  set title(v) {
    this.attributes.set('title', String(v));
  }
  set innerHTML(_v) {
    throw new Error('innerHTML written');
  }
  set outerHTML(_v) {
    throw new Error('outerHTML written');
  }
  get children() {
    return this.childNodes.filter((c) => c instanceof Element_);
  }
  get firstElementChild() {
    return this.children[0] ?? null;
  }
  get lastElementChild() {
    const c = this.children;
    return c[c.length - 1] ?? null;
  }
  get nextElementSibling() {
    const p = this.parentNode;
    if (!p) return null;
    const c = p.children;
    return c[c.indexOf(this) + 1] ?? null;
  }
  getAttribute(k) {
    return this.attributes.has(k) ? this.attributes.get(k) : null;
  }
  setAttribute(k, v) {
    this.attributes.set(k, String(v));
  }
  removeAttribute(k) {
    this.attributes.delete(k);
  }
  hasAttribute(k) {
    return this.attributes.has(k);
  }
  toggleAttribute(k, force) {
    const on = force === undefined ? !this.attributes.has(k) : !!force;
    if (on) this.attributes.set(k, '');
    else this.attributes.delete(k);
    return on;
  }
  addEventListener(type, fn) {
    if (!this.listeners.has(type)) this.listeners.set(type, []);
    this.listeners.get(type).push(fn);
  }
  removeEventListener(type, fn) {
    const l = this.listeners.get(type);
    if (l) this.listeners.set(type, l.filter((x) => x !== fn));
  }
  dispatchEvent(e) {
    e.target ??= this;
    for (let n = this; n; n = n.parentNode) {
      e.currentTarget = n;
      for (const fn of n.listeners?.get(e.type) ?? []) fn(e);
      if (!e.bubbles || e._stopped) break;
    }
    return !e.defaultPrevented;
  }
  /** A real click, as a user's (isTrusted: true). */
  click() {
    if (this.disabled) return;
    this.dispatchEvent(new Event_('click', {bubbles: true, trusted: true}));
  }
  focus() {
    globalThis.document.activeElement = this;
  }
  blur() {
    if (globalThis.document.activeElement === this) globalThis.document.activeElement = globalThis.document.body;
  }
  get offsetWidth() {
    return 100;
  }
  get offsetParent() {
    return this.parentNode;
  }
  getBoundingClientRect() {
    return {left: 0, top: 0, width: 100, height: 20, right: 100, bottom: 20};
  }
  setPointerCapture() {}
  querySelectorAll(sel) {
    const out = [];
    const groups = sel.split(',').map((s) => s.trim());
    const visit = (el) => {
      for (const c of el.children) {
        if (groups.some((g) => matches(c, g))) out.push(c);
        visit(c);
      }
    };
    visit(this);
    return out;
  }
  querySelector(sel) {
    return this.querySelectorAll(sel)[0] ?? null;
  }
}

/** tag, .class, [a], [a="v"], :not([a]) / :not([a="v"]) — what the stage uses. */
function matches(el, sel) {
  let rest = sel;
  const tag = /^[a-z0-9]+/i.exec(rest);
  if (tag) {
    if (el.tagName !== tag[0].toUpperCase()) return false;
    rest = rest.slice(tag[0].length);
  }
  const part = /^(:not\()?\[([a-z-]+)(?:="([^"]*)")?\]\)?/i;
  while (rest) {
    const cls = /^\.([a-z0-9_-]+)/i.exec(rest);
    if (cls) {
      if (!el.classList.contains(cls[1])) return false;
      rest = rest.slice(cls[0].length);
      continue;
    }
    const m = part.exec(rest);
    if (!m) throw new Error(`stub: selector ${sel}`);
    const has = el.hasAttribute(m[2]) && (m[3] === undefined || el.getAttribute(m[2]) === m[3]);
    if (m[1] ? has : !has) return false;
    rest = rest.slice(m[0].length);
  }
  return true;
}

class HTMLElement_ extends Element_ {}
class HTMLButtonElement_ extends HTMLElement_ {
  constructor(t) {
    super(t);
    this.disabled = false;
    this.type = 'submit';
  }
}
class HTMLInputElement_ extends HTMLElement_ {
  constructor(t) {
    super(t);
    this.value = '';
    this.checked = false;
    this.disabled = false;
    this.type = 'text';
    this.inputMode = '';
  }
}
class HTMLSelectElement_ extends HTMLElement_ {
  constructor(t) {
    super(t);
    this._value = '';
    this.disabled = false;
  }
  get value() {
    const opts = this.querySelectorAll('option');
    if (opts.some((o) => o.getAttribute('value') === this._value)) return this._value;
    return opts[0]?.getAttribute('value') ?? '';
  }
  set value(v) {
    this._value = String(v);
  }
}
class HTMLLabelElement_ extends HTMLElement_ {
  get htmlFor() {
    return this.getAttribute('for') ?? '';
  }
  set htmlFor(v) {
    this.setAttribute('for', v);
  }
}
class HTMLIFrameElement_ extends HTMLElement_ {
  constructor(t) {
    super(t);
    this.srcdoc = '';
    this.contentWindow = {postMessage() {}};
  }
}
class HTMLFormElement_ extends HTMLElement_ {}

const TAGS = {
  button: HTMLButtonElement_,
  input: HTMLInputElement_,
  select: HTMLSelectElement_,
  label: HTMLLabelElement_,
  iframe: HTMLIFrameElement_,
  form: HTMLFormElement_,
};

class Event_ {
  constructor(type, o = {}) {
    this.type = type;
    this.bubbles = !!o.bubbles;
    this.defaultPrevented = false;
    this.isTrusted = !!o.trusted;
    this.key = o.key;
    this.shiftKey = !!o.shiftKey;
    this.metaKey = !!o.metaKey;
    this.ctrlKey = !!o.ctrlKey;
    this.altKey = !!o.altKey;
  }
  preventDefault() {
    this.defaultPrevented = true;
  }
  stopPropagation() {
    this._stopped = true;
  }
}

export function installDom() {
  const document = new Node_();
  Object.assign(document, {
    body: null,
    activeElement: null,
    hidden: false,
    documentElement: null,
    createElement: (tag) => new (TAGS[tag] ?? HTMLElement_)(tag),
    createElementNS: (_ns, tag) => new Element_(tag),
    createTextNode: (t) => new Text_(t),
    createDocumentFragment: () => new Fragment_(),
    // Only capture-phase listeners are kept (a block's guard on the
    // page's keys); a check calls them through `captured`.
    captured: [],
    addEventListener(type, fn, capture) {
      if (capture === true) document.captured.push({type, fn});
    },
    removeEventListener(type, fn) {
      document.captured = document.captured.filter((l) => l.fn !== fn);
    },
    hasFocus: () => true,
  });
  document.documentElement = document.createElement('html');
  document.body = document.createElement('body');
  document.appendChild(document.documentElement);
  document.documentElement.appendChild(document.body);
  document.activeElement = document.body;
  Object.assign(globalThis, {
    document,
    window: globalThis,
    HTMLElement: HTMLElement_,
    HTMLButtonElement: HTMLButtonElement_,
    HTMLInputElement: HTMLInputElement_,
    HTMLSelectElement: HTMLSelectElement_,
    HTMLDivElement: HTMLElement_,
    HTMLLIElement: HTMLElement_,
    HTMLIFrameElement: HTMLIFrameElement_,
    Element: Element_,
    Event: Event_,
    requestAnimationFrame: (fn) => setTimeout(() => fn(performance.now()), 16),
    cancelAnimationFrame: (id) => clearTimeout(id),
    addEventListener() {},
    getComputedStyle: () => ({getPropertyValue: () => ''}),
    matchMedia: () => ({matches: false, addEventListener() {}}),
  });
  return {Event: Event_};
}

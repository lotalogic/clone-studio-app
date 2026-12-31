// Evaluated only in the external page webview. The host supplies JSON arguments.
// Nothing site-specific: what is listed comes from roles, ARIA and layout.
(function controlPage(request) {
  // The developer portal can display a bot token as plain text. Only
  // the dedicated local setup flow may interact with this document.
  if (typeof location !== 'undefined' && location.origin === 'https://discord.com' &&
      (location.pathname.startsWith('/developers/') || location.pathname.startsWith('/oauth2/authorize'))) return null;
  const visible = el => el.checkVisibility
    ? el.checkVisibility({checkOpacity: true, checkVisibilityCSS: true}) && el.getClientRects().length > 0
    : el.getClientRects().length > 0 && getComputedStyle(el).visibility === 'visible';
  const label = el => (el.getAttribute('aria-label') || el.innerText || el.title || el.querySelector('img')?.alt || '')
    .replace(/\s+/g, ' ').trim().slice(0, 140);
  const eligible = el => visible(el) && !el.matches(':disabled,[aria-disabled="true"]');
  const newId = () => Array.from(crypto.getRandomValues(new Uint32Array(4)), n => n.toString(16).padStart(8, '0')).join('');
  const state = window.__cloneStudioPageControls ||= {targets: new Map(), media: new WeakMap()};
  state.regions ||= new Map();
  // One id per element for as long as it stays in the document: an id from
  // an earlier inspection still clicks (bounded: the oldest go first).
  state.ids ||= new WeakMap();
  const TARGETS_KEPT = 400;
  // Elements per inspection, and how many items of a long list are listed.
  const MAX = 60, LIST_SHOWN = 8, LIST_OVER = 12, REVEALED_MAX = 30;
  // What a user can act on: one entry per target.
  const ACTION = 'a[href],button,select,summary,[role="button"],[role="link"],[role="menuitem"],' +
    '[role="menuitemcheckbox"],[role="menuitemradio"],[role="option"],[role="tab"],[role="checkbox"],' +
    '[role="radio"],[role="switch"],[role="slider"],[role="gridcell"],[role="row"],[role="treeitem"],' +
    '[role="combobox"],[tabindex]:not([tabindex="-1"]),[onclick],[aria-haspopup]:not([aria-haspopup="false"])';
  // Text fields are listed by their name, never their content (`type`
  // writes into them).
  const FIELD = 'input:not([type="hidden"]):not([type="submit"]):not([type="button"]):not([type="checkbox"]):not([type="radio"]),' +
    'textarea,[contenteditable]:not([contenteditable="false"])';
  const CONTROLS = ACTION + ',[role],[tabindex],[title],[aria-label],h1,h2,h3,li,' + FIELD;
  // Open now and in front: listed first.
  const OPEN = 'dialog[open],[role="dialog"],[role="alertdialog"],[aria-modal="true"],[role="menu"],[role="listbox"]';
  const LANDMARK = 'main,nav,aside,header,footer,[role="main"],[role="navigation"],[role="complementary"],' +
    '[role="banner"],[role="contentinfo"],[role="search"],[role="region"][aria-label],section[aria-label]';
  const LIST = '[role="grid"],[role="list"],[role="listbox"],[role="tree"],[role="treegrid"],[role="feed"],' +
    '[role="log"],[role="table"],ul,ol';
  const ITEM = '[role="row"],[role="listitem"],[role="option"],[role="treeitem"],[role="article"],li,article';
  // Containers are regions or lists, not entries.
  const STRUCTURE = LANDMARK + ',' + LIST + ',[role="presentation"],[role="none"],[role="generic"],[role="group"],' +
    '[role="application"],[role="document"],[role="rowgroup"],[role="menu"],[role="dialog"],[role="alertdialog"],dialog';
  // Never read: what the user types.
  const PRIVATE = 'script,style,noscript,template,input,textarea,[contenteditable]:not([contenteditable="false"])';
  const isAction = el => el.matches(ACTION);
  const isField = el => el.matches(FIELD) && !el.parentElement?.closest('[contenteditable]:not([contenteditable="false"])');
  const fieldLabel = el => (el.getAttribute('aria-label') || el.getAttribute('placeholder') ||
    el.labels?.[0]?.innerText || el.title || 'text field').replace(/\s+/g, ' ').trim().slice(0, 140);
  const inView = el => {
    const r = el.getBoundingClientRect();
    return r.bottom > 0 && r.right > 0 && r.top < innerHeight && r.left < innerWidth;
  };
  // What names a conversation's header: its own name, not a status line
  // under it ("online", "typing…") that changes by itself.
  const titleOf = el => (el.getAttribute('aria-label') || el.title ||
    (el.innerText || '').split('\n').map(t => t.trim()).find(Boolean) || '').replace(/\s+/g, ' ').trim().slice(0, 140);
  const describe = el => {
    let selector = CSS.escape(el.localName);
    if (el.id) selector += '#' + CSS.escape(el.id);
    else if (el.hasAttribute('role')) selector += '[role=' + CSS.escape(el.getAttribute('role')) + ']';
    else if (el.classList.length) selector += '.' + CSS.escape(el.classList[0]);
    return selector.slice(0, 200);
  };
  const roleOf = el => el.getAttribute('role') || (el.matches('a[href]') ? 'link' : el.localName);
  // The states a page exposes: durations, open menus, selection.
  const stateOf = (el, extra) => {
    const a = n => el.getAttribute(n);
    const out = [];
    if (a('aria-valuetext')) out.push('value ' + a('aria-valuetext'));
    else if (a('aria-valuenow')) out.push('value ' + a('aria-valuenow') + (a('aria-valuemax') ? '/' + a('aria-valuemax') : ''));
    if (a('aria-expanded')) out.push('expanded=' + a('aria-expanded'));
    if (a('aria-selected') === 'true') out.push('selected');
    if (a('aria-checked')) out.push('checked=' + a('aria-checked'));
    if (a('aria-pressed')) out.push('pressed=' + a('aria-pressed'));
    if (a('aria-current') && a('aria-current') !== 'false') out.push('current');
    const popup = a('aria-haspopup');
    if (popup && popup !== 'false') out.push('opens ' + (popup === 'true' ? 'menu' : popup));
    for (const d of extra || []) out.push(d);
    const s = out.join('; ').slice(0, 200);
    return s || undefined;
  };
  // Lengths: "0:17", "1:05", "1:02:03"; the last time in a value text
  // ("0:00/0:31") is the whole length.
  const TIME = /(\d+):([0-5]\d)(?::([0-5]\d))?/g;
  const secsOf = text => {
    const m = [...(text || '').matchAll(TIME)];
    if (!m.length) return undefined;
    const t = m[m.length - 1];
    return t[3] !== undefined ? +t[1] * 3600 + +t[2] * 60 + +t[3] : +t[1] * 60 + +t[2];
  };
  const leaves = el => {
    const out = [];
    const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    while (w.nextNode() && out.length < 40) {
      const t = w.currentNode.nodeValue.trim();
      if (t) out.push(t);
    }
    return out;
  };
  // The length of a media element or a time-shaped slider or progress bar,
  // and where it was read: `media` (the element's own duration),
  // `valuetext` (a time in the slider's value text, the last of a pair
  // "0:00/0:31"), `valuemax` (a bare maximum, counted only when the
  // control's own surroundings show it as a time: never the whole row,
  // whose clock time "1:40" would make a percent slider of 100 a 100 s
  // note).
  const durationOf = el => {
    if (el.matches('audio,video')) {
      return Number.isFinite(el.duration) && el.duration > 0
        ? {secs: Math.round(el.duration * 10) / 10, from: 'media'} : undefined;
    }
    if (!el.matches('[role="slider"],[role="progressbar"],[role="meter"],progress')) return undefined;
    const fromText = secsOf(el.getAttribute('aria-valuetext'));
    if (fromText !== undefined) return {secs: fromText, from: 'valuetext'};
    const max = Number(el.getAttribute('aria-valuemax'));
    const item = el.closest(ITEM) || el.parentElement;
    // The control's own box: up to two levels above it, inside the item.
    let scope = el.parentElement;
    if (scope && scope !== item && scope.parentElement && scope.parentElement !== item &&
        item && item.contains(scope.parentElement)) scope = scope.parentElement;
    const times = scope ? leaves(scope).filter(t => /^\d+:\d{2}(:\d{2})?$/.test(t)) : [];
    // The row itself: only when it shows one time (no clock time beside
    // the length to be mistaken for it).
    // 100 is a percentage as often as a length (a progress slider beside
    // a clock time "1:40"): unknown, rather than a 100 s note made up.
    if (max > 0 && max !== 100 && times.some(t => secsOf(t) === max) && (scope !== item || times.length === 1)) {
      return {secs: max, from: 'valuemax'};
    }
    return undefined;
  };
  // Where an item's content sits in its row (in chats, the user's own
  // messages are usually on the right).
  const sideOf = item => {
    const r = item.getBoundingClientRect();
    if (r.width <= 0) return undefined;
    let parts = [...item.children].filter(visible).map(c => c.getBoundingClientRect()).filter(x => x.width > 0);
    // A row whose children span its width (a full-width wrapper around the
    // bubble): the bubble is where its visible text and media sit, measured
    // with text Ranges so a full-width wrapper div or sr-only span never
    // stretches the box across the whole row.
    if (parts.length && Math.max(...parts.map(x => x.width)) > r.width * 0.9) {
      const inner = [];
      const w = document.createTreeWalker(item, NodeFilter.SHOW_TEXT);
      const rg = document.createRange();
      while (w.nextNode() && inner.length < 40) {
        const node = w.currentNode;
        const p = node.parentElement;
        if (!p || !node.nodeValue.trim() || !visible(p) || p.closest(PRIVATE + ',[aria-hidden="true"]')) continue;
        rg.selectNodeContents(node);
        const br = rg.getBoundingClientRect();
        if (br.width > 1 && br.height > 1 && br.width < r.width * 0.92) inner.push(br);
      }
      for (const m of item.querySelectorAll(MEDIA_SEL)) {
        if (!visible(m) || m.closest(PRIVATE + ',[aria-hidden="true"]')) continue;
        const br = m.getBoundingClientRect();
        if (br.width > 1 && br.height > 1 && br.width < r.width * 0.92) inner.push(br);
      }
      if (inner.length) parts = inner;
    }
    if (!parts.length) return undefined;
    const minLeft = Math.min(...parts.map(x => x.left));
    const maxRight = Math.max(...parts.map(x => x.right));
    const leftGap = Math.max(0, minLeft - r.left);
    const rightGap = Math.max(0, r.right - maxRight);
    const mid = (minLeft + maxRight) / 2;
    const off = (mid - (r.left + r.width / 2)) / r.width;
    // Wide bubbles in narrow side-by-side panes can span 70–85% of the row,
    // bringing |off| below 0.1 while still showing a clear left/right margin
    // asymmetry (centered banners keep roughly equal gaps on both sides).
    if (off < -0.1 || (off < -0.035 && rightGap - leftGap >= 24 && leftGap < rightGap * 0.6)) return 'left';
    if (off > 0.1 || (off > 0.035 && leftGap - rightGap >= 24 && rightGap < leftGap * 0.6)) return 'right';
    // Tie-breaker for very wide multi-line bubbles in narrow panes: inspect
    // generic CSS flex alignment on the row or its full-width wrapper children
    // (only when margins also lean the same way; centered banners stay unsided).
    const rtl = getComputedStyle(item).direction === 'rtl';
    for (const el of [item, ...item.children]) {
      const cs = getComputedStyle(el);
      if (!cs.display.includes('flex')) continue;
      const align = cs.flexDirection.startsWith('column') ? cs.alignItems : cs.justifyContent;
      const start = align === 'flex-start' || align === 'start';
      const end = align === 'flex-end' || align === 'end';
      if (start && ((!rtl && rightGap - leftGap >= 8) || (rtl && leftGap - rightGap >= 8))) return rtl ? 'right' : 'left';
      if (end && ((!rtl && leftGap - rightGap >= 8) || (rtl && rightGap - leftGap >= 8))) return rtl ? 'left' : 'right';
    }
    return undefined;
  };
  // The names of the icons around a media item, up to its message: the
  // widest ancestor holding no other media item and no more than one
  // message's text (a delivery status and a bubble's tail sit outside the
  // player itself).
  const mediaMarks = item => {
    const own = item.querySelectorAll(MEDIA_SEL).length;
    let top = item;
    for (let p = item.parentElement, i = 0; p && i < 8; p = p.parentElement, i++) {
      if (p.querySelectorAll(MEDIA_SEL).length > own || (p.textContent || '').length > 1500) break;
      top = p;
    }
    const out = new Set();
    for (const e of top.querySelectorAll('[data-icon], svg > title')) {
      if (out.size >= 12) break;
      const n = (e.getAttribute('data-icon') || e.textContent || '').trim();
      if (/^[A-Za-z0-9_-]{1,40}$/.test(n)) out.add(n);
    }
    return [...out];
  };
  // A clock time shown in the item ("14:12", "2:05 PM"), not its length.
  const timeOf = (item, secs) => leaves(item).filter(t => /^\d{1,2}[:h]\d{2}(\s?[AaPp]\.?[Mm]\.?)?$/.test(t))
    .filter(t => secsOf(t.replace('h', ':')) !== secs && !/^0+:00$/.test(t)).pop();
  const scrollable = e => e.scrollHeight > e.clientHeight + 4 &&
    /(auto|scroll|overlay)/.test(getComputedStyle(e).overflowY);
  const MEDIA_SEL = 'audio,video,[role="slider"],[role="progressbar"],[role="meter"],progress';
  // The conversation's scrolling area, generically: the scroller that holds
  // media items; else the one above the composer (the last editable box in
  // view); else the largest. A chat list beside it is never preferred
  // when the conversation scrolls.
  const conversation = () => {
    const size = e => e.clientWidth * e.clientHeight;
    const largest = l => l.sort((a, b) => size(b) - size(a))[0];
    let boxes = [...document.querySelectorAll('*')].filter(e => scrollable(e) && visible(e));
    const composer = [...document.querySelectorAll('textarea,[contenteditable]:not([contenteditable="false"])')]
      .filter(e => visible(e) && inView(e)).pop();
    const c = composer?.getBoundingClientRect();
    const x = c ? (c.left + c.right) / 2 : 0;
    if (composer) {
      // With a composer in view the conversation is in its column: a list
      // beside it (the discussions) is never taken for it.
      boxes = boxes.filter(b => {
        const r = b.getBoundingClientRect();
        return r.left <= x && r.right >= x;
      });
    }
    const withMedia = boxes.filter(b => b.querySelector(MEDIA_SEL));
    if (withMedia.length) return largest(withMedia);
    if (composer) {
      const above = boxes.filter(b => b.getBoundingClientRect().top < c.top && !b.contains(composer));
      if (above.length) return largest(above);
      // A short discussion does not scroll yet: the composer's nearest
      // ancestor that holds items other than the composer's own.
      for (let a = composer.parentElement; a && a !== document.body; a = a.parentElement) {
        if ([...a.querySelectorAll(ITEM)].some(i => {
          const r = i.getBoundingClientRect();
          return visible(i) && !i.contains(composer) && r.left <= x && r.right >= x;
        })) return a;
      }
    }
    return largest(boxes) || document.scrollingElement;
  };
  // Counts only, never text: what the conversation has rendered and where
  // it is scrolled (its content stable means the page has drawn it).
  const paneFacts = box => box ? {items: box.querySelectorAll(ITEM).length,
    nodes: box.getElementsByTagName('*').length, top: Math.round(box.scrollTop),
    height: box.scrollHeight, view: box.clientHeight} : undefined;
  const emit = (el, name, info) => {
    let id = state.ids.get(el);
    if (!id || !state.targets.has(id)) { id = newId(); state.ids.set(el, id); }
    state.targets.delete(id);
    state.targets.set(id, {el, name, title: titleOf(el), href: el.href, page: location.href});
    for (const [k, t] of state.targets) {
      if (state.targets.size <= TARGETS_KEPT) break;
      if (!t.el.isConnected || state.targets.size > TARGETS_KEPT) state.targets.delete(k);
    }
    const e = {id, label: name, role: roleOf(el), selector: describe(el)};
    if (info) e.info = info;
    if (!inView(el)) e.offscreen = true;
    return e;
  };
  const regionId = el => {
    for (const [id, r] of state.regions) if (r === el) return id;
    const id = newId();
    state.regions.set(id, el);
    return id;
  };
  const openNow = () => [...document.querySelectorAll(OPEN)].filter(visible);
  const normalize = value => value.normalize('NFC').toLowerCase().replace(/[\u200e\u200f]/g, '');
  const actionable = () => [...document.querySelectorAll(ACTION)].filter(el => !el.closest(PRIVATE) && eligible(el));
  const media = [...document.querySelectorAll('video,audio')].find(visible) || document.querySelector('audio');
  const report = {address: location.origin + location.pathname, title: document.title.slice(0, 140), elements: [], text: '', status: 'inspected'};
  if (media) {
    if (!state.media.has(media)) state.media.set(media, newId());
    report.media = {id: state.media.get(media), time: media.currentTime || 0,
      advertisement: !!media.closest('.html5-video-player.ad-showing'),
      paused: media.paused, muted: media.muted || media.volume === 0, ended: media.ended};
  }
  switch (request.action) {
    case 'inspect': {
      const needle = normalize(request.text || '');
      // `within`: an element or a region of the latest inspection.
      let root = document;
      if (request.within) {
        const r = state.regions.get(request.within) || state.targets.get(request.within)?.el;
        if (!r || !r.isConnected || !visible(r)) { report.status = 'stale_target'; break; }
        root = r;
      }
      if (!request.within) state.regions.clear();
      let raw;
      try {
        raw = [...root.querySelectorAll(request.selector || CONTROLS)];
      } catch {
        report.status = 'invalid_selector';
        break;
      }
      const cand = raw.filter(el => (isField(el) || (!el.closest(PRIVATE) && !el.matches(STRUCTURE))) && eligible(el));
      const set = new Set(cand);
      const names = new Map(cand.map(el => [el, isField(el) ? fieldLabel(el) : label(el)]));
      // Wrappers: an element and its nearest listed ancestor with the same
      // label are one target (the inner one when it acts); what does not act
      // inside something that does is part of it (its label a detail).
      const drop = new Set();
      const details = new Map();
      for (const el of cand) {
        let near = null, act = null;
        for (let p = el.parentElement; p && p !== root.parentElement; p = p.parentElement) {
          if (!set.has(p)) continue;
          near ||= p;
          if (isAction(p)) { act = p; break; }
        }
        if (near && names.get(near) === names.get(el)) {
          if (isAction(el) || !isAction(near)) drop.add(near); else { drop.add(el); continue; }
        }
        if (act && !isAction(el)) {
          drop.add(el);
          const l = names.get(el);
          if (l && !names.get(act).includes(l) && l.length <= 80) details.set(act, [...(details.get(act) || []), l]);
        }
      }
      // Media items (a voice message, a clip): the item is one entry with
      // its length; its controls (play, slider, options) go under it.
      const mediaItems = new Map();
      for (const m of root.querySelectorAll('audio,video,[role="slider"],[role="progressbar"],[role="meter"],progress')) {
        if (m.closest(PRIVATE)) continue;
        const d = durationOf(m);
        if (d === undefined) continue;
        const item = m.closest(ITEM) || m.parentElement;
        if (!item || mediaItems.has(item) || !visible(item) || (root !== document && !root.contains(item))) continue;
        mediaItems.set(item, {secs: d.secs, from: d.from, media: m, controls: []});
      }
      for (const [item, info] of mediaItems) {
        if (!set.has(item)) { set.add(item); cand.push(item); }
        // An item that shows no text is named by its control.
        names.set(item, label(item) || label(info.media) || 'media');
        drop.delete(item);
        for (const el of cand) {
          if (el === item || !item.contains(el)) continue;
          drop.add(el);
          if (isAction(el) && names.get(el)) info.controls.push(el);
          else if (names.get(el) && names.get(el).length <= 80) details.set(item, [...(details.get(item) || []), names.get(el)]);
        }
      }
      cand.sort((a, b) => a === b ? 0 : a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1);
      // Long lists: their items in view (or the first ones), the rest counted.
      const hidden = new Set();
      const lists = [];
      const kind = request.kind;
      if (!needle && !request.selector && !kind) {
        for (const l of root.querySelectorAll(LIST)) {
          if (l === root || l.closest(PRIVATE) || !visible(l)) continue;
          const items = [...l.querySelectorAll(ITEM)].filter(it => it.parentElement?.closest(LIST) === l && visible(it));
          if (items.length <= LIST_OVER) continue;
          let keep = items.filter(inView).slice(0, LIST_SHOWN);
          if (!keep.length) keep = items.slice(0, LIST_SHOWN);
          const kept = new Set(keep);
          const left = new Set(items.filter(it => !kept.has(it)));
          for (const el of cand) {
            for (let it = el.closest(ITEM); it && l.contains(it); it = it.parentElement?.closest(ITEM)) {
              if (left.has(it)) { hidden.add(el); break; }
              if (kept.has(it)) break;
            }
          }
          const total = Number(l.getAttribute('aria-rowcount') || l.getAttribute('aria-setsize') ||
            items[0].getAttribute('aria-setsize')) || undefined;
          lists.push({id: regionId(l), label: (l.getAttribute('aria-label') || '').slice(0, 80), kind: 'list',
            role: roleOf(l), selector: describe(l), shown: keep.length, count: items.length, total});
        }
      }
      let kept = cand.filter(el => !drop.has(el) && !hidden.has(el) && names.get(el) &&
        (!needle || normalize(names.get(el)).includes(needle) ||
          (details.get(el) || []).some(d => normalize(d).includes(needle))));
      if (kind) {
        // Only media items, in page order, long enough.
        const min = Number(request.min_secs) || 0;
        report.durations_found = [...mediaItems.values()].map(m => m.secs);
        // For the host's log and its outcome line: the media items whose
        // length could not be read (a media element without a duration
        // yet, a slider or progress inside a list item that shows no time),
        // and where the known ones were read. Counts only.
        const unknown = new Set();
        for (const m of root.querySelectorAll(MEDIA_SEL)) {
          if (m.closest(PRIVATE)) continue;
          const listed = m.closest(ITEM);
          if (!m.matches('audio,video') && !listed) continue;
          const item = listed || m.parentElement;
          if (!item || mediaItems.has(item) || (root !== document && !root.contains(item))) continue;
          if (!visible(item) && !m.matches('audio,video')) continue;
          if (durationOf(m) === undefined) unknown.add(item);
        }
        const from = {};
        for (const m of mediaItems.values()) from[m.from] = (from[m.from] || 0) + 1;
        report.media_seen = {known: mediaItems.size, unknown: unknown.size, from};
        report.pane = paneFacts(conversation());
        kept = kept.filter(el => mediaItems.has(el) && mediaItems.get(el).secs >= min);
      }
      // What is open in front comes first; then each region gets its share,
      // what is in view first.
      const opens = request.within || request.selector ? [] : openNow();
      const first = kept.filter(el => opens.some(o => o.contains(el)));
      const firstSet = new Set(first);
      const page = innerWidth * innerHeight;
      const rects = new Map();
      const area = el => {
        if (!rects.has(el)) { const r = el.getBoundingClientRect(); rects.set(el, r); }
        return rects.get(el);
      };
      const pane = el => {
        if (el.matches(LANDMARK)) return true;
        if (!el.id) return false;
        const r = area(el);
        return r.width >= innerWidth * 0.25 && r.height >= innerHeight * 0.4;
      };
      const regionOf = el => {
        let best = null;
        for (let p = el.parentElement; p && p !== root && p !== document.body; p = p.parentElement) {
          if (!pane(p)) continue;
          const r = area(p);
          if (r.width * r.height < page * 0.9) best = p;
        }
        return best;
      };
      const groups = new Map();
      for (const el of kept) {
        if (firstSet.has(el)) continue;
        const k = regionOf(el) || root;
        if (!groups.has(k)) groups.set(k, []);
        groups.get(k).push(el);
      }
      for (const g of groups.values()) g.sort((a, b) => Number(inView(b)) - Number(inView(a)));
      const share = Math.max(6, Math.floor(Math.max(0, MAX - first.length) / Math.max(1, groups.size)));
      // Media items asked for: in page order (oldest first in a chat).
      const ordered = kind ? [...kept] : [...first];
      const pending = kind ? [] : [...groups.values()].map(g => [...g]);
      while (pending.some(g => g.length)) for (const g of pending) ordered.push(...g.splice(0, share));
      const start = request.offset || 0;
      const shown = ordered.slice(start, start + MAX);
      if (ordered.length > start + MAX) report.next_offset = start + MAX;
      for (const el of shown) {
        const e = emit(el, names.get(el), stateOf(el, details.get(el)));
        const m = mediaItems.get(el);
        if (m) {
          e.duration_secs = m.secs;
          e.duration_from = m.from;
          const side = sideOf(el);
          if (side) e.side = side;
          const marks = mediaMarks(el);
          if (marks.length) e.marks = marks;
          const time = timeOf(el, m.secs);
          if (time) e.time = time;
          e.controls = m.controls.slice(0, 6).map(c => {
            const x = emit(c, names.get(c), stateOf(c));
            delete x.selector;
            return x;
          });
        }
        report.elements.push(e);
      }
      const shownSet = new Set(shown);
      report.regions = [];
      for (const [k, g] of groups) {
        if (k === root || g.length < 2) continue;
        report.regions.push({id: regionId(k), label: (k.getAttribute('aria-label') || '').slice(0, 80), kind: 'region',
          role: roleOf(k), selector: describe(k), shown: g.filter(el => shownSet.has(el)).length, count: g.length});
      }
      report.regions.push(...lists);
      if (!report.regions.length) delete report.regions;
      // Text: what is in view in the region asked (else the main one),
      // whatever the tags, each piece once.
      if (!request.selector && !needle && !kind) {
        let textRoot = request.within ? root : document.querySelector('main,[role="main"]');
        if (!textRoot || !visible(textRoot)) {
          textRoot = [...groups.keys()].filter(k => k !== root && k.nodeType === 1)
            .sort((a, b) => area(b).width * area(b).height - area(a).width * area(a).height)[0] || document.body;
        }
        const seen = new Set();
        const parts = [];
        let size = 0;
        const shownParent = new Map();
        const walker = document.createTreeWalker(textRoot, NodeFilter.SHOW_TEXT);
        while (size < 1600 && walker.nextNode()) {
          const s = walker.currentNode.nodeValue.replace(/\s+/g, ' ').trim();
          const p = walker.currentNode.parentElement;
          if (s.length < 2 || !p || seen.has(s)) continue;
          if (!shownParent.has(p)) shownParent.set(p, !p.closest(PRIVATE + ',[aria-hidden="true"]') && visible(p) && inView(p));
          if (!shownParent.get(p)) continue;
          seen.add(s);
          parts.push(s.slice(0, 240));
          size += s.length + 3;
        }
        report.text = parts.join(' | ').slice(0, 1600);
      }
      break;
    }
    case 'scroll': {
      // A region scrolled by most of its height, so a list that loads
      // older items on scroll (a chat) can be looked further back.
      let el = null;
      if (request.within) {
        el = state.regions.get(request.within) || state.targets.get(request.within)?.el;
        if (!el || !el.isConnected) { report.status = 'stale_target'; break; }
      }
      let box = null;
      if (el) {
        for (let p = el; p && !box; p = p.parentElement) if (scrollable(p)) box = p;
        if (!box) box = [...el.querySelectorAll('*')].find(e => scrollable(e) && visible(e)) || null;
      }
      // No region named: the conversation (see `conversation`).
      if (!box) box = conversation();
      const before = box.scrollTop;
      const dy = Math.round(box.clientHeight * 0.8) * (request.direction === 'down' ? 1 : -1);
      box.scrollBy({top: dy, behavior: 'instant'});
      report.status = box.scrollTop !== before ? 'scrolled' : dy < 0 ? 'at_top' : 'at_bottom';
      report.pane = paneFacts(box);
      break;
    }
    case 'pane': {
      // The conversation's rendered size and scroll position, for the host
      // to wait until a discussion just opened has drawn its messages.
      report.pane = paneFacts(conversation());
      report.status = 'pane';
      break;
    }
    case 'composer': {
      // The text waiting in the open conversation's composer (the last
      // editable box in view); `clear`: emptied, as the user would (a
      // voice message's record control shows only on an empty composer).
      const box = [...document.querySelectorAll('textarea,[contenteditable]:not([contenteditable="false"])')]
        .filter(e => visible(e) && inView(e)).pop();
      const read = () => box ? String(box.tagName === 'TEXTAREA' ? box.value : box.innerText || '').trim() : '';
      report.text = read().slice(0, 4000);
      if (box) report.field = emit(box, fieldLabel(box)).id;
      if (box && request.clear && report.text) {
        box.focus();
        if (box.tagName === 'TEXTAREA') box.select();
        else {
          const r = document.createRange();
          r.selectNodeContents(box);
          const s = getSelection();
          s.removeAllRanges();
          s.addRange(r);
        }
        document.execCommand('delete');
        report.cleared = !read();
      }
      report.status = 'composer';
      break;
    }
    case 'messages': {
      // The last messages of the open conversation (host only, for
      // discussion watching): side, kind (text/audio), text, time, audio
      // element id and duration, author, and a stable key per message.
      const limit = Math.max(1, Math.min(40, Number(request.limit) || 20));
      const CHROME = 'nav,[role="navigation"],header,footer,[role="banner"],[role="contentinfo"]';
      let box = conversation();
      if (!box || box === document.scrollingElement || box === document.body) {
        const main = document.querySelector('main,[role="main"]');
        box = (main && [...main.querySelectorAll('[role="log"],[role="feed"]')].find(visible))
          || (main && visible(main) ? main : null)
          || [...document.querySelectorAll('[role="log"],[role="feed"]')].find(visible)
          || box;
      }
      const head = [...document.querySelectorAll('main header,[role="main"] header,#main header')].find(visible)
        || (box && box.closest('main,[role="main"]')?.querySelector('h1,h2,h3,[role="heading"]'));
      if (head && visible(head) && titleOf(head)) report.open_title = titleOf(head);
      const rows = box
        ? [...box.querySelectorAll(ITEM)].filter(el => {
            if (!visible(el) || el.closest(PRIVATE) || el.closest(CHROME)) return false;
            const parentItem = el.parentElement?.closest(ITEM);
            return !parentItem || !box.contains(parentItem);
          })
        : [];
      // The name each message is shown under, where the page names the
      // author once per run of messages (a heading opening the run): its
      // heading's first words, carried to the rows after it. The host uses
      // it only to tell the user's own messages on a page without sides.
      const authorOf = el => {
        const h = [...el.querySelectorAll('h1,h2,h3,h4,h5,h6,[role="heading"]')]
          .find(x => visible(x) && !x.closest(PRIVATE));
        if (!h) return undefined;
        const w = document.createTreeWalker(h, NodeFilter.SHOW_TEXT);
        while (w.nextNode()) {
          const p = w.currentNode.parentElement;
          const t = w.currentNode.nodeValue.replace(/\s+/g, ' ').trim();
          if (t && p && visible(p)) return t.slice(0, 80);
        }
        return undefined;
      };
      const authors = [];
      let carried;
      for (const el of rows) {
        const a = authorOf(el);
        if (a !== undefined) carried = a;
        authors.push(carried);
      }
      // The names of the icons a message carries (an icon's data-icon, an
      // SVG's <title>): names, not words, that a site's descriptor maps to
      // whose the message is (a delivery status, a bubble's tail).
      const marksOf = el => {
        const out = new Set();
        for (const e of el.querySelectorAll('[data-icon], svg > title')) {
          if (out.size >= 12) break;
          const n = (e.getAttribute('data-icon') || e.textContent || '').trim();
          if (/^[A-Za-z0-9_-]{1,40}$/.test(n)) out.add(n);
        }
        return [...out];
      };
      const tail = rows.slice(-limit);
      const counts = new Map();
      const msgs = [];
      for (const [i, el] of tail.entries()) {
        const side = sideOf(el);
        const author = authors[rows.length - tail.length + i];
        const mediaCandidates = [...el.querySelectorAll(MEDIA_SEL)].filter(m => !m.closest(PRIVATE));
        let audioMedia = null, audioDur = undefined;
        for (const m of mediaCandidates) {
          const d = durationOf(m);
          if (d !== undefined) { audioMedia = m; audioDur = d; break; }
          if (!audioMedia && m.matches('audio')) audioMedia = m;
        }
        const stableAttr = el.getAttribute('data-id') || el.getAttribute('data-message-id') ||
          el.getAttribute('data-msg-id') || (el.id && el.id.length <= 120 ? el.id : '');
        if (audioMedia) {
          const time = timeOf(el, audioDur?.secs);
          const emitted = emit(el, label(el) || label(audioMedia) || 'audio');
          const base = stableAttr
            ? 'attr:' + stableAttr
            : ['audio', side || '', time || '', audioDur ? String(audioDur.secs) : ''].join('|');
          const n = counts.get(base) || 0;
          counts.set(base, n + 1);
          const key = stableAttr ? base : base + '#' + n;
          const entry = {key, kind: 'audio', text: '', id: emitted.id};
          if (side) entry.side = side;
          if (time) entry.time = time;
          if (audioDur) entry.duration_secs = audioDur.secs;
          if (author) entry.author = author;
          const marks = marksOf(el);
          if (marks.length) entry.marks = marks;
          msgs.push(entry);
        } else {
          const time = timeOf(el, undefined);
          const parts = [];
          const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
          while (w.nextNode() && parts.length < 60) {
            const p = w.currentNode.parentElement;
            if (!p || p.closest(PRIVATE + ',[aria-hidden="true"],button,[role="button"]') || !visible(p)) continue;
            const t = w.currentNode.nodeValue.replace(/\s+/g, ' ').trim();
            if (t) parts.push(t);
          }
          if (time && parts.length > 1 && parts[parts.length - 1] === time) parts.pop();
          const text = parts.join(' ').replace(/\s+/g, ' ').trim().slice(0, 1000);
          if (!text) continue;
          const base = stableAttr
            ? 'attr:' + stableAttr
            : ['text', side || '', time || '', text.slice(0, 120)].join('|');
          const n = counts.get(base) || 0;
          counts.set(base, n + 1);
          const key = stableAttr ? base : base + '#' + n;
          // Its row's id too: the host hovers it to reach its menu (the
          // user's own message deleted, on the user's click).
          const entry = {key, kind: 'text', text, id: emit(el, label(el) || 'message').id};
          if (side) entry.side = side;
          if (time) entry.time = time;
          if (author) entry.author = author;
          const marks = marksOf(el);
          if (marks.length) entry.marks = marks;
          msgs.push(entry);
        }
      }
      report.messages = msgs;
      report.status = 'messages';
      break;
    }
    case 'revealed': {
      // What appeared since the last hover or click: controls inside the
      // hovered item, and the items of a menu or dialog that opened.
      const r = state.reveal;
      state.reveal = null;
      const found = [];
      const add = el => {
        if (!found.includes(el) && !el.closest(PRIVATE) && eligible(el) && label(el)) found.push(el);
      };
      if (r?.container?.isConnected) {
        for (const el of r.container.querySelectorAll(ACTION)) if (!r.before.has(el)) add(el);
      }
      for (const o of openNow()) {
        if (r?.opens.has(o)) continue;
        for (const el of o.querySelectorAll(ACTION)) add(el);
      }
      for (const el of found.slice(0, REVEALED_MAX)) report.elements.push(emit(el, label(el), stateOf(el)));
      report.status = found.length ? 'revealed' : 'nothing_revealed';
      break;
    }
    case 'pin': {
      // The host keeps one control (a record button, a conversation's
      // header) across inspections: the user confirms long after the
      // model inspected.
      const entry = state.targets.get(request.target);
      if (!entry || !entry.el.isConnected || entry.page !== location.href || !eligible(entry.el)) {
        report.status = 'stale_target';
        break;
      }
      if (request.actionable && !isAction(entry.el)) { report.status = 'not_actionable'; break; }
      state.pins ||= new Map();
      const pin = newId();
      state.pins.set(pin, {...entry, title: titleOf(entry.el)});
      report.pin = pin;
      report.text = titleOf(entry.el);
      report.elements.push({id: pin, label: entry.name, role: roleOf(entry.el), selector: describe(entry.el)});
      report.status = 'pinned';
      break;
    }
    case 'pin_state': {
      // Still there, on the same page, naming the same thing.
      const entry = state.pins?.get(request.pin);
      const same = !!entry && entry.el.isConnected && entry.page === location.href && visible(entry.el) &&
        titleOf(entry.el) === entry.title;
      report.text = entry && entry.el.isConnected ? titleOf(entry.el) : '';
      report.status = same ? 'pinned' : 'stale_target';
      break;
    }
    case 'mark':
      // What can be acted on now, to tell what a press makes appear; with
      // `pin`, the region around that control (the composer row) for
      // `recorder_state`.
      state.mark = new Map(actionable().map(el => [el, label(el)]));
      if (request.pin) {
        const e = state.pins?.get(request.pin)?.el;
        let region = e ? (e.closest('footer') || null) : null;
        for (let p = e?.parentElement, i = 0; !region && p && i < 6; p = p.parentElement, i++) {
          if (p.querySelectorAll('button,[role="button"]').length >= 2) region = p;
        }
        state.region = region || null;
      }
      report.status = 'marked';
      break;
    case 'recorder_state': {
      // While recording, in the composer region: the send control (named
      // send, never a toggle, never a cancel or pause), the cancel control,
      // the m:ss timer, and whether the record control is back (at rest).
      const region = state.region && state.region.isConnected ? state.region : document.body;
      const re = p => { try { return p ? new RegExp(p, 'i') : null; } catch { return null; } };
      const SEND = re(request.send), CANCEL = re(request.cancel), PAUSE = re(request.pause);
      const controls = [...region.querySelectorAll('button,[role="button"],[role="switch"],[role="checkbox"]')].filter(eligible);
      const toggle = el => el.hasAttribute('aria-pressed') || el.hasAttribute('aria-checked') ||
        ['switch', 'checkbox'].includes(el.getAttribute('role'));
      // One control drawn as nested same-name buttons: the inner one.
      const one = list => list.filter(el => !list.some(o => o !== el && el.contains(o) && label(o) === label(el)));
      const named = controls.filter(el => label(el));
      let send = one(named.filter(el => !toggle(el) && SEND && SEND.test(label(el)) &&
        !(CANCEL && CANCEL.test(label(el))) && !(PAUSE && PAUSE.test(label(el)))));
      // Only when no control has a name: the one new icon button.
      if (!named.length) {
        const before = state.mark || new Map();
        send = controls.filter(el => !before.has(el) && !toggle(el));
      }
      const cancel = one(named.filter(el => !toggle(el) && CANCEL && CANCEL.test(label(el))));
      let timer = null;
      const walker = document.createTreeWalker(region, NodeFilter.SHOW_TEXT);
      while (walker.nextNode()) {
        const m = /^\s*(\d{1,2}):(\d{2})\s*$/.exec(walker.currentNode.nodeValue || '');
        if (m && walker.currentNode.parentElement && visible(walker.currentNode.parentElement)) {
          timer = Number(m[1]) * 60 + Number(m[2]);
          break;
        }
      }
      // The record control back: its pinned element, or one drawn again
      // with the same name.
      const entry = request.pin ? state.pins?.get(request.pin) : null;
      const pinned = entry && entry.el && entry.el.isConnected && eligible(entry.el) ? entry.el
        : entry ? actionable().find(el => label(el) === entry.name) || null : null;
      report.send = send.slice(0, 5).map(el => emit(el, label(el)).id);
      report.cancel = cancel.slice(0, 5).map(el => emit(el, label(el)).id);
      report.toggles = controls.filter(toggle).length;
      report.timer = timer;
      report.record_back = !!pinned;
      // The composer at rest: an editable box in the region; the
      // conversation's items outside it (one more: a message went out).
      report.composer = [...region.querySelectorAll('[contenteditable]:not([contenteditable="false"]),textarea,[role="textbox"]')]
        .some(el => visible(el));
      report.items = [...document.querySelectorAll(ITEM)].filter(el => !region.contains(el) && visible(el)).length;
      report.status = 'recorder';
      break;
    }
    case 'find_new': {
      // Controls that appeared (or changed their name) since `mark` whose
      // name has the words asked for (the model's) or matches the host's
      // fixed pattern.
      const needle = normalize(request.label || '');
      let pattern = null;
      try { pattern = request.pattern ? new RegExp(request.pattern, 'i') : null; } catch { pattern = null; }
      const before = state.mark || new Map();
      const found = actionable().filter(el => {
        const l = label(el);
        if (!l || (before.has(el) && before.get(el) === l)) return false;
        return needle ? normalize(l).includes(needle) : !!pattern && pattern.test(l);
      });
      for (const el of found.slice(0, 10)) report.elements.push(emit(el, label(el), stateOf(el)));
      report.status = found.length ? 'found' : 'not_found';
      break;
    }
    case 'hover':
    case 'download':
    case 'click': {
      let entry = request.pin ? state.pins?.get(request.pin) : state.targets.get(request.target);
      if (request.pin && entry && entry.page === location.href && !(entry.el.isConnected && eligible(entry.el))) {
        // Drawn again by the page: the one control with the same name.
        const same = actionable().filter(el => label(el) === entry.name);
        if (same.length === 1) {
          entry = {...entry, el: same[0], href: same[0].href};
          state.pins.set(request.pin, entry);
        }
      }
      // Gone, moved to another page, or now naming something else (its own
      // name: a row's last message may change, its contact does not).
      if (!entry || !entry.el.isConnected || entry.page !== location.href || !eligible(entry.el) ||
          (entry.title ?? entry.name) !== titleOf(entry.el) || entry.href !== entry.el.href) {
        report.status = 'stale_target';
        break;
      }
      const target = entry.el;
      target.scrollIntoView({block: 'nearest', inline: 'nearest', behavior: 'instant'});
      let rect = target.getBoundingClientRect();
      let hit = document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2);
      if (request.action === 'hover' && hit === target) {
        // A row wider than what it shows (a message bubble on one side):
        // hover its content, where the page listens, not the empty space.
        const parts = [...target.children].filter(visible).map(c => c.getBoundingClientRect())
          .filter(r => r.width > 0 && r.height > 0);
        if (parts.length) {
          const x0 = Math.min(...parts.map(r => r.left)), x1 = Math.max(...parts.map(r => r.right));
          const y0 = Math.min(...parts.map(r => r.top)), y1 = Math.max(...parts.map(r => r.bottom));
          const at = document.elementFromPoint((x0 + x1) / 2, (y0 + y1) / 2);
          if (target.contains(at)) {
            rect = new DOMRect(x0, y0, x1 - x0, y1 - y0);
            hit = at;
          }
        }
      }
      if (!entry.el.contains(hit)) { report.status = 'target_obscured'; break; }
      // What is there now, to tell what the gesture reveals.
      const container = request.action === 'hover' ? (target.closest(ITEM) || target.parentElement || target) : null;
      const before = new Set(container ? [...container.querySelectorAll(ACTION)].filter(eligible) : []);
      state.reveal = {container, before, opens: new Set(openNow())};
      if (request.action === 'hover') {
        // Page listeners (React's delegated pointerover/mouseover) get the
        // events here, always: WebKit drops a native move while the app is
        // not the active one (measured with page_inspect_probe). The native
        // pointer, when asked, comes after, for CSS :hover.
        const options = {clientX: rect.x + rect.width / 2, clientY: rect.y + rect.height / 2,
          view: window, composed: true, pointerType: 'mouse'};
        for (const type of ['pointerover', 'mouseover', 'pointerenter', 'mouseenter', 'pointermove', 'mousemove']) {
          if (!hit.isConnected) break;
          const EventClass = type.startsWith('pointer') ? PointerEvent : MouseEvent;
          const enters = type.endsWith('enter');
          const recipients = [hit];
          if (enters) {
            for (let parent = hit.parentElement; parent; parent = parent.parentElement) recipients.push(parent);
            recipients.reverse();
          }
          for (const node of recipients) node.dispatchEvent(new EventClass(type, {...options, bubbles: !enters}));
        }
        report.status = 'hover_events_dispatched';
        if (request.nativeHover) {
          report.hoverPoint = {x: (rect.x + rect.width / 2) / innerWidth,
            y: (rect.y + rect.height / 2) / innerHeight};
          report.status = 'hover_requested';
        }
        break;
      }
      const nestedAction = hit.closest('a[href],button,input,select,textarea,[role="button"],[role="link"]');
      if (nestedAction && entry.el !== nestedAction && entry.el.contains(nestedAction)) {
        report.status = 'inspect_nested_control';
        break;
      }
      // Send a press as well as a click for widgets that select on pointerdown.
      const options = {bubbles: true, cancelable: true, composed: true, view: window,
        clientX: rect.x + rect.width / 2, clientY: rect.y + rect.height / 2, button: 0};
      // A press held (`phase: down`, then `up`): a recorder that records
      // only while pressed.
      const sequence = request.phase === 'down' ? ['pointerdown', 'mousedown']
        : request.phase === 'up' ? ['pointerup', 'mouseup', 'click']
        : ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click'];
      for (const type of sequence) {
        if (!hit.isConnected || !entry.el.contains(hit) || entry.page !== location.href ||
            titleOf(entry.el) !== (entry.title ?? entry.name) || entry.href !== entry.el.href || !eligible(entry.el)) break;
        const buttons = type.endsWith('down') ? 1 : 0;
        const event = type.startsWith('pointer')
          ? new PointerEvent(type, {...options, buttons, pointerId: 1, pointerType: 'mouse', isPrimary: true})
          : new MouseEvent(type, {...options, buttons, detail: 1});
        hit.dispatchEvent(event);
      }
      report.status = request.phase === 'down' ? 'press_held' : 'click_dispatched';
      break;
    }
    case 'assess': {
      // Facts for the page's state (decided in Rust, `page_sense`): fields
      // by kind (never their content), square pictures, headings, buttons
      // and list items outside the header and nav, and what covers the
      // content.
      const chrome = 'header,nav,footer,[role="banner"],[role="navigation"],[role="contentinfo"]';
      const outside = el => !el.closest(chrome);
      const shown = el => visible(el) && inView(el);
      const f = {password: 0, otp: 0, email: 0, tel: 0, username: 0};
      for (const i of document.querySelectorAll('input')) {
        if (!shown(i)) continue;
        const t = (i.type || '').toLowerCase(), ac = (i.autocomplete || '').toLowerCase();
        const nm = ((i.name || '') + ' ' + (i.id || '')).toLowerCase();
        if (t === 'password') f.password++;
        else if (ac.includes('one-time-code') || (i.inputMode === 'numeric' && i.maxLength > 0 && i.maxLength <= 8)) f.otp++;
        else if (t === 'email' || ac.includes('email')) f.email++;
        else if (t === 'tel' || ac.includes('tel')) f.tel++;
        else if (ac.includes('username') || /\b(login|user(name)?|identifiant)\b/.test(nm)) f.username++;
      }
      let qr = 0, qrLabelled = false;
      for (const el of document.querySelectorAll('canvas,img,svg')) {
        if (!shown(el) || el.parentElement?.closest('svg')) continue;
        const r = el.getBoundingClientRect();
        if (r.width < 150 || r.height < 150 || Math.abs(r.width - r.height) > 0.15 * r.width) continue;
        qr++;
        const names = [el.getAttribute('aria-label'), el.getAttribute('alt'), el.getAttribute('title'),
          el.parentElement?.closest('[aria-label]')?.getAttribute('aria-label')].join(' ');
        if (/\bqr\b/i.test(names)) qrLabelled = true;
      }
      const texts = (sel, n) => [...document.querySelectorAll(sel)].filter(el => outside(el) && shown(el))
        .map(label).filter(Boolean).slice(0, n);
      const out = {fields: f, qr, qr_labelled: qrLabelled,
        headings: texts('h1,h2,[role="heading"]', 6),
        buttons: texts('button,[role="button"],input[type="submit"]', 12),
        content_items: [...document.querySelectorAll(ITEM)].filter(el => outside(el) && shown(el)).length,
        ready_state: document.readyState, nodes: document.body ? document.body.getElementsByTagName('*').length : 0,
        busy: [...document.querySelectorAll('progress,[role="progressbar"],[aria-busy="true"]')].some(el => outside(el) && shown(el))};
      const parts = [];
      let size = 0;
      const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
      const ok = new Map();
      while (size < 800 && walker.nextNode()) {
        const t = walker.currentNode.nodeValue.replace(/\s+/g, ' ').trim();
        const p = walker.currentNode.parentElement;
        if (t.length < 2 || !p) continue;
        if (!ok.has(p)) ok.set(p, outside(p) && !p.closest(PRIVATE + ',[aria-hidden="true"]') && shown(p));
        if (!ok.get(p)) continue;
        parts.push(t.slice(0, 200));
        size += t.length + 3;
      }
      out.text = parts.join(' | ').slice(0, 800);
      // What covers the content: a declared modal, or a layer over other
      // content at most sampled points (a backdrop; a sticky header or a
      // chat bubble in a corner covers none of them).
      const big = el => { const r = el.getBoundingClientRect(); return r.width >= 160 && r.height >= 60; };
      let box = [...document.querySelectorAll('dialog,[role="dialog"],[role="alertdialog"],[aria-modal="true"]')]
        .find(el => visible(el) && big(el) && (el.matches('[aria-modal="true"]') || el.matches(':modal')));
      let how = box ? 'modal' : '';
      let points = box ? 5 : 0;
      if (!box) {
        const layers = new Map();
        for (const [px, py] of [[0.5, 0.5], [0.3, 0.3], [0.7, 0.3], [0.3, 0.7], [0.7, 0.7]]) {
          const stack = document.elementsFromPoint(innerWidth * px, innerHeight * py);
          const hit = stack[0];
          if (!hit) continue;
          const under = stack.find(e => !e.contains(hit) && e !== document.body && e !== document.documentElement);
          if (!under) continue;
          let layer = hit;
          while (layer.parentElement && layer.parentElement !== document.body && !layer.parentElement.contains(under)) layer = layer.parentElement;
          layers.set(layer, (layers.get(layer) || 0) + 1);
        }
        // The page's own main content is no dialog, even laid over other
        // content: a narrow, single-pane app shows its conversation as a
        // layer over the list. Main content: a main landmark, or a text box
        // to type in with a list of items (the composer and the messages).
        const mainContent = el => el.matches('main,[role="main"]') || !!el.querySelector('main,[role="main"]') ||
          (!!el.querySelector('textarea,[contenteditable="true"],[role="textbox"]') &&
            [...el.querySelectorAll(ITEM)].filter(shown).length >= 6);
        for (const [layer, n] of layers) {
          if (n < 3) continue;
          const declared = layer.matches('dialog,[role="dialog"],[role="alertdialog"]') ||
            !!layer.querySelector('dialog,[role="dialog"],[role="alertdialog"]');
          if (!declared && mainContent(layer)) { out.layer_skipped = 'main_content'; continue; }
          box = layer; how = 'overlay'; points = n;
        }
        if (box) box = box.querySelector('dialog,[role="dialog"],[role="alertdialog"]') || box;
      }
      if (box) {
        const heading = box.querySelector('h1,h2,h3,h4,[role="heading"]');
        const byId = box.getAttribute('aria-labelledby') && document.getElementById(box.getAttribute('aria-labelledby'));
        const buttons = [...box.querySelectorAll('button,[role="button"],a[href],input[type="submit"],input[type="button"]')]
          .filter(el => eligible(el) && (label(el) || el.value)).slice(0, 8)
          .map(el => ({id: emit(el, label(el) || el.value).id, label: label(el) || el.value}));
        // Its own first lines, short: never a dump of a region.
        const lines = (box.innerText || '').split('\n').map(t => t.replace(/\s+/g, ' ').trim()).filter(Boolean);
        let text = '';
        for (const l of lines.slice(0, 4)) { if (text.length + l.length > 160) break; text += (text ? ' · ' : '') + l; }
        if (!text && lines.length) text = lines[0].slice(0, 160);
        // Whether it covers the composer (the last text box in view): a
        // layer beside it does not stop what types or records there.
        const composer = [...document.querySelectorAll('textarea,[contenteditable="true"],[role="textbox"]')]
          .filter(el => shown(el) && !box.contains(el)).pop();
        let coversCompose = null;
        if (composer) {
          const r = composer.getBoundingClientRect();
          const at = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
          coversCompose = !!at && box.contains(at);
        }
        const br = box.getBoundingClientRect();
        out.dialog = {title: (byId ? label(byId) : heading ? label(heading) : box.getAttribute('aria-label') || '').slice(0, 140),
          text, buttons, how,
          fields: [...box.querySelectorAll('input:not([type="hidden"]):not([type="submit"]):not([type="button"]),textarea,select,[contenteditable="true"]')]
            .filter(visible).length,
          covers_compose: coversCompose,
          facts: {points, area: Math.round(100 * (br.width * br.height) / Math.max(1, innerWidth * innerHeight)),
            role: box.getAttribute('role') || '', tag: box.tagName.toLowerCase(),
            modal: box.matches('[aria-modal="true"]') || box.matches(':modal'),
            buttons: buttons.length}};
      }
      report.assess = out;
      report.status = 'assessed';
      break;
    }
    case 'find': {
      // Rows, links and buttons with their own name (a row's first line)
      // and whole label, for a name as heard (ranked in Rust); and the
      // lists, rendered of their total.
      let root = document;
      if (request.within) {
        const r = state.regions.get(request.within) || state.targets.get(request.within)?.el;
        if (!r || !r.isConnected || !visible(r)) { report.status = 'stale_target'; break; }
        root = r;
      }
      const SEL = '[role="row"],[role="listitem"],[role="option"],[role="treeitem"],[role="gridcell"],li,' +
        'a[href],button,[role="button"],[role="link"],[role="tab"]';
      const cand = [...root.querySelectorAll(SEL)].filter(el => !el.closest(PRIVATE) && eligible(el) && titleOf(el));
      const set = new Set(cand);
      const drop = new Set();
      for (const el of cand) {
        for (let p = el.parentElement; p; p = p.parentElement) {
          if (set.has(p) && titleOf(p) === titleOf(el)) { drop.add(p); break; }
        }
      }
      const ROWISH = '[role="row"],[role="gridcell"],[role="listitem"],[role="option"],[role="treeitem"],li';
      const isSelected = el => !!el.closest('[aria-selected="true"],[aria-current]:not([aria-current="false"])');
      report.items = cand.filter(el => !drop.has(el)).slice(0, 300).map(el => {
        const e = emit(el, label(el));
        return {id: e.id, title: titleOf(el), label: label(el), role: e.role, offscreen: !!e.offscreen,
          row: el.matches(ROWISH) && !!el.closest(LIST), selected: isSelected(el),
          list: (() => { const l = el.closest(LIST); return l ? (l.getAttribute('role') || l.localName) : ''; })()};
      });
      // The open conversation's name: the header at the top of the largest
      // pane that is not a list (where the page shows what is open).
      const head = [...document.querySelectorAll('main header,[role="main"] header,#main header')].find(visible);
      if (head && titleOf(head)) report.open_title = titleOf(head);
      report.regions = [];
      for (const l of root.querySelectorAll(LIST)) {
        if (l.closest(PRIVATE) || !visible(l)) continue;
        const items = [...l.querySelectorAll(ITEM)].filter(it => it.parentElement?.closest(LIST) === l && visible(it));
        if (items.length < 6) continue;
        const total = Number(l.getAttribute('aria-rowcount') || l.getAttribute('aria-setsize') ||
          items[0].getAttribute('aria-setsize')) || undefined;
        report.regions.push({id: regionId(l), label: (l.getAttribute('aria-label') || '').slice(0, 80), kind: 'list',
          role: roleOf(l), selector: describe(l), shown: items.length, count: items.length, total});
      }
      if (!report.regions.length) delete report.regions;
      report.status = 'found';
      break;
    }
    case 'search_field': {
      // The field that searches the page's list (its discussions): a
      // search input or box by its role or type, else a text field whose
      // name or placeholder says search (a few languages), else the one
      // text field above the largest list; never the conversation's
      // compose box (the last editable box in view, below the content).
      // Its content is never read.
      const SEARCH = /search|find|filter|recherch|cherche|such|buscar|busca|cerca|pesquis|procurar|zoek|搜索|查找|検索|검색|بحث|חיפוש|חפש/i;
      const fields = [...document.querySelectorAll(FIELD)].filter(el => eligible(el) && inView(el) &&
        !el.parentElement?.closest('[contenteditable]:not([contenteditable="false"])') &&
        !(el.matches('input') && !/^(|text|search)$/i.test(el.type || '')));
      const editables = fields.filter(el => el.matches('textarea,[contenteditable]:not([contenteditable="false"])'));
      const compose = editables[editables.length - 1] || null;
      const fieldsOk = fields.filter(el => el !== compose || el.matches('input[type="search"],[role="searchbox"]'));
      const named = el => SEARCH.test([fieldLabel(el), el.getAttribute('title') || '', el.getAttribute('aria-placeholder') || '',
        el.closest('[role="search"],search') ? 'search' : ''].join(' '));
      let pick = fieldsOk.filter(el => el.matches('input[type="search"],[role="searchbox"]') || el.closest('[role="search"],search'));
      if (pick.length !== 1) pick = fieldsOk.filter(named);
      if (pick.length !== 1) {
        // The one field just above the largest list in view.
        const lists = [...document.querySelectorAll(LIST)].filter(l => visible(l) && !l.closest(PRIVATE));
        const big = lists.sort((a, b) => b.querySelectorAll(ITEM).length - a.querySelectorAll(ITEM).length)[0];
        if (big) {
          const lr = big.getBoundingClientRect();
          pick = fieldsOk.filter(el => {
            const r = el.getBoundingClientRect();
            return r.bottom <= lr.top + 4 && lr.top - r.bottom < 160 && r.right > lr.left && r.left < lr.right;
          });
        }
      }
      report.fields = fields.length;
      if (pick.length !== 1) { report.status = 'no_search'; break; }
      report.field = emit(pick[0], fieldLabel(pick[0])).id;
      report.status = 'search_field';
      break;
    }
    case 'clear_field': {
      // The search field emptied again: select all and delete (the
      // editing command, which pages listen to), else the value setter;
      // else its own clear control; Escape as a last resort. Only its
      // length is read.
      const entry = state.targets.get(request.target);
      const el = entry?.el;
      if (!el || !el.isConnected) { report.status = 'stale_target'; break; }
      const len = () => el.matches('input,textarea') ? el.value.length : (el.textContent || '').length;
      el.focus();
      if (len() > 0) {
        if (el.matches('input,textarea')) el.select?.();
        else { const r = document.createRange(); r.selectNodeContents(el); const s = getSelection(); s.removeAllRanges(); s.addRange(r); }
        try { document.execCommand('delete'); } catch { /* the setter below */ }
      }
      if (len() > 0 && el.matches('input,textarea')) {
        const proto = el.matches('input') ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
        Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, '');
        el.dispatchEvent(new InputEvent('input', {bubbles: true, inputType: 'deleteContentBackward'}));
      }
      if (len() > 0) {
        const CLEAR = /clear|cancel|effacer|annuler|löschen|borrar|cancella|limpar|wissen|清除|クリア|지우기|مسح|נקה/i;
        const near = el.closest('form,[role="search"],search') || el.parentElement?.parentElement;
        const c = near && [...near.querySelectorAll('button,[role="button"]')].find(b => eligible(b) && CLEAR.test(label(b)));
        if (c) c.click();
      }
      if (len() > 0) {
        for (const type of ['keydown', 'keyup']) {
          el.dispatchEvent(new KeyboardEvent(type, {key: 'Escape', code: 'Escape', keyCode: 27, bubbles: true}));
        }
      }
      report.status = len() === 0 ? 'cleared' : 'not_cleared';
      break;
    }
    case 'find_compose': {
      // A conversation's compose area: its text box (the last editable one
      // in view), the record (voice message) control beside it, by name in
      // a few languages, and the conversation's header (the first line at
      // the top of the pane that holds the box). Nothing site-specific.
      const RECORD = /voice message|voice note|record|microphone|\bmic\b|message vocal|vocal|enregistr|micro|sprachnachricht|aufnehm|mensaje de voz|grabar|messaggio vocale|registra|mensagem de voz|gravar|spraakbericht|opnemen|语音|録音|音声|음성/i;
      const boxes = [...document.querySelectorAll('[contenteditable]:not([contenteditable="false"]),textarea')]
        .filter(el => visible(el) && inView(el) && !el.parentElement?.closest('[contenteditable]:not([contenteditable="false"])'));
      const box = boxes[boxes.length - 1] || null;
      const buttons = [...document.querySelectorAll('button,[role="button"]')].filter(el => eligible(el) && inView(el));
      const hint = el => [el.getAttribute('data-icon'), el.getAttribute('data-testid'), el.querySelector('[data-icon]')?.getAttribute('data-icon')]
        .filter(Boolean).join(' ');
      // One control drawn as nested buttons with the same name (an outer
      // wrapper and the inner focusable one, same box): the innermost.
      const box4 = el => { const r = el.getBoundingClientRect(); return [r.left, r.top, r.right, r.bottom]; };
      const sameBox = (a, b) => box4(a).every((v, i) => Math.abs(v - box4(b)[i]) <= 2);
      const focusable = el => el.tabIndex >= 0 && el.hasAttribute('tabindex');
      // The same control twice (a wrapper and the focusable button inside
      // or beside it, one name, one box): the focusable inner one.
      const collapse = list => list.filter(el => !list.some(o => o !== el && label(o) === label(el)
        && (el.contains(o) || (sameBox(el, o) && focusable(o) && !focusable(el)))));
      const named = collapse(buttons.filter(el => RECORD.test(label(el) || '') || /\b(mic|ptt|voice|audio)\b/i.test(hint(el))));
      const depth = (a, b) => {
        let n = 0;
        for (let p = b; p; p = p.parentElement, n++) if (p.contains(a)) return n;
        return 99;
      };
      // Not a message's own play button: outside the conversation's items;
      // the closest to the text box.
      const own = named.filter(el => !el.closest(ITEM));
      let near = [];
      if (box) {
        const d = own.map(el => depth(el, box));
        const min = Math.min(99, ...d);
        if (min <= 5) near = own.filter((_, i) => d[i] === min);
      }
      if (near.length !== 1) near = own.length === 1 ? own : near;
      // Weak evidence when no name fits: the composer row's trailing
      // icon-only button (no text, no menu), the one after the text box.
      if (near.length !== 1 && box) {
        let row = box.parentElement;
        for (let i = 0; i < 4 && row && !collapse([...row.querySelectorAll('button,[role="button"]')].filter(eligible)).length; i++) row = row.parentElement;
        const after = row ? collapse([...row.querySelectorAll('button,[role="button"]')].filter(el => eligible(el)
          && (box.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING)
          && !(el.innerText || '').trim() && el.getAttribute('aria-haspopup') == null)) : [];
        if (after.length === 1) near = after;
        report.trailing = after.length;
      }
      report.candidates = named.length;
      report.boxes = boxes.length;
      report.buttons = buttons.length;
      // The text box by its name (never its content): where a file is
      // dropped or pasted when no recording can be made.
      if (box) report.box = emit(box, fieldLabel(box)).id;
      if (near.length !== 1) { report.status = box ? 'not_found' : 'no_composer'; break; }
      report.record = emit(near[0], label(near[0])).id;
      if (box) {
        let pane = box;
        while (pane.parentElement && pane.getBoundingClientRect().height < innerHeight * 0.5) pane = pane.parentElement;
        const header = pane.querySelector('header') ||
          [...pane.querySelectorAll('h1,h2,h3,[role="heading"]')].find(visible);
        if (header && visible(header) && titleOf(header)) report.chat = emit(header, titleOf(header)).id;
      }
      report.status = 'found_compose';
      break;
    }
    case 'drop_point': {
      // The middle of the pinned composer, where a file is dropped, if
      // nothing covers it there.
      const e = state.pins?.get(request.pin)?.el;
      if (!e || !e.isConnected || !visible(e)) { report.status = 'stale_target'; break; }
      e.scrollIntoView({block: 'nearest', inline: 'nearest', behavior: 'instant'});
      const r = e.getBoundingClientRect();
      const x = r.x + r.width / 2, y = r.y + r.height / 2;
      const hit = document.elementFromPoint(x, y);
      if (!hit || !(e.contains(hit) || hit.contains(e))) { report.status = 'target_obscured'; break; }
      report.x = x;
      report.y = y;
      report.status = 'point';
      break;
    }
    case 'focus_pin': {
      // The pinned composer focused, its caret at the end: where a paste
      // goes. Its content is never read.
      const e = state.pins?.get(request.pin)?.el;
      if (!e || !e.isConnected || !eligible(e)) { report.status = 'stale_target'; break; }
      e.focus();
      report.status = document.activeElement === e || e.contains(document.activeElement) ? 'focused' : 'not_focused';
      break;
    }
    case 'preview_state': {
      // After a file was offered: the controls that appeared (or were
      // renamed) since `mark`, anywhere (a preview is often an overlay):
      // the send control (named send, never a toggle, a cancel or a pause;
      // the one new unnamed control only when none has a name), the
      // control that closes the preview, the conversation's items outside
      // what is open in front, and whether a watched control is gone.
      const re = p => { try { return p ? new RegExp(p, 'i') : null; } catch { return null; } };
      const SEND = re(request.send), CANCEL = re(request.cancel), PAUSE = re(request.pause);
      const before = state.mark || new Map();
      const toggle = el => el.hasAttribute('aria-pressed') || el.hasAttribute('aria-checked') ||
        ['switch', 'checkbox'].includes(el.getAttribute('role')) || el.matches('input[type="checkbox"],input[type="radio"]');
      const fresh = actionable().filter(el => !before.has(el) || before.get(el) !== label(el));
      const one = list => list.filter(el => !list.some(o => o !== el && el.contains(o) && label(o) === label(el)));
      const named = fresh.filter(el => label(el));
      let send = one(named.filter(el => !toggle(el) && SEND && SEND.test(label(el)) &&
        !(CANCEL && CANCEL.test(label(el))) && !(PAUSE && PAUSE.test(label(el)))));
      if (!named.length) send = fresh.filter(el => !toggle(el));
      const cancel = one(named.filter(el => !toggle(el) && CANCEL && CANCEL.test(label(el)) && !(SEND && SEND.test(label(el)))));
      report.send = send.slice(0, 5).map(el => emit(el, label(el)).id);
      report.cancel = cancel.slice(0, 5).map(el => emit(el, label(el)).id);
      report.fresh = fresh.length;
      report.toggles = fresh.filter(toggle).length;
      const front = openNow();
      report.items = [...document.querySelectorAll(ITEM)].filter(el => visible(el) && !front.some(o => o.contains(el))).length;
      if (request.watch) {
        const w = state.targets.get(request.watch);
        report.gone = !w || !w.el.isConnected || !visible(w.el);
      }
      report.status = 'preview';
      break;
    }
    case 'focus_field': {
      // Where `type` writes: the target, or the one text field inside it.
      // Never a password, a one-time code or a card field.
      const entry = state.targets.get(request.target);
      if (!entry || !entry.el.isConnected || entry.page !== location.href || !eligible(entry.el)) {
        report.status = 'stale_target';
        break;
      }
      const FIELD = 'input,textarea,[contenteditable]:not([contenteditable="false"])';
      let el = entry.el.matches(FIELD) ? entry.el : [...entry.el.querySelectorAll(FIELD)].find(eligible);
      if (el && !el.matches(FIELD)) el = null;
      const ac = (el?.getAttribute('autocomplete') || '').toLowerCase();
      const nm = ((el?.name || '') + ' ' + (el?.id || '')).toLowerCase();
      if (el && ((el.type || '').toLowerCase() === 'password' || /password|one-time-code|^cc-| cc-/.test(ac) ||
          /pass|pwd|cvc|cvv|card/.test(nm))) {
        report.status = 'refused_sensitive';
        break;
      }
      if (!el || (el.matches('input') && !/^(|text|search|url|email|tel|number)$/i.test(el.type || ''))) {
        report.status = 'not_a_text_field';
        break;
      }
      el.scrollIntoView({block: 'nearest', behavior: 'instant'});
      el.focus();
      if (el.matches('input,textarea')) {
        el.setSelectionRange?.(el.value.length, el.value.length);
      } else {
        const range = document.createRange();
        range.selectNodeContents(el);
        range.collapse(false);
        const sel = getSelection();
        sel.removeAllRanges();
        sel.addRange(range);
      }
      state.typing = el;
      state.typingBefore = el.matches('input,textarea') ? el.value.length : (el.textContent || '').length;
      report.status = document.activeElement === el || el.contains(document.activeElement) ? 'focused' : 'not_focused';
      break;
    }
    case 'type_fallback': {
      // Where the native text input did not arrive: the editing command
      // (fires beforeinput / input), else the value setter React watches.
      const el = state.typing;
      if (!el || !el.isConnected) { report.status = 'stale_target'; break; }
      el.focus();
      let done = false;
      // Chromium (WebView2) fires no `beforeinput` for the editing command,
      // so an editor that inserts on `beforeinput` itself (Lexical) never
      // saw the text: it gets the event first, and when it takes it
      // (default prevented) the command is not run as well.
      if (el.isContentEditable) {
        const ev = new InputEvent('beforeinput', {bubbles: true, cancelable: true, composed: true,
          inputType: 'insertText', data: String(request.text || '')});
        done = !el.dispatchEvent(ev);
      }
      if (!done) try { done = document.execCommand('insertText', false, String(request.text || '')); } catch { done = false; }
      if (!done && el.matches('input,textarea')) {
        const proto = el.matches('input') ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
        Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, el.value + String(request.text || ''));
        el.dispatchEvent(new InputEvent('input', {bubbles: true, inputType: 'insertText', data: String(request.text || '')}));
      }
      report.status = 'typed';
      break;
    }
    case 'typed_check': {
      // Whether the field grew: its text is never read back.
      const el = state.typing;
      if (!el || !el.isConnected) { report.status = 'stale_target'; break; }
      const now = el.matches('input,textarea') ? el.value.length : (el.textContent || '').length;
      report.status = now > (state.typingBefore || 0) ? 'typed' : 'not_typed';
      break;
    }
    case 'submit_composer': {
      // Sends a typed message in a chat composer by pressing Enter (no Shift).
      const el = state.typing;
      if (!el || !el.isConnected) { report.status = 'stale_target'; break; }
      el.focus();
      for (const type of ['keydown', 'keypress', 'keyup']) {
        el.dispatchEvent(new KeyboardEvent(type, {
          key: 'Enter', code: 'Enter', keyCode: 13, which: 13,
          bubbles: true, cancelable: true, composed: true,
        }));
      }
      report.status = 'submitted';
      break;
    }
    case 'play':
      if (!media) { report.status = 'no_media'; break; }
      if (media.paused) media.play().catch(() => {});
      report.status = 'play_requested';
      break;
    case 'sample':
      break;
  }
  return report;
})

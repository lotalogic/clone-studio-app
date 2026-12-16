// Injected by the host at document start into the main frame of the page
// view (never the app's own webview): the voice message's virtual
// microphone. Unarmed, it changes nothing: the page's microphone requests
// go to the platform, which the host denies (a page never gets the real
// microphone). The host arms it for one take with the speech it generated:
// the next audio-only request then resolves with a stream fed from that
// speech (WebAudio: a buffer source into a MediaStream destination; nothing
// reaches the speakers), once; it disarms when that stream ends, at the
// host's word, after its deadline, and with the document (a navigation
// loads a new, unarmed one).
//
// The host reaches it through one non-enumerable, read-only function whose
// name and key are random per view (the host fills them in before
// injecting); calls without the key do nothing. A page can find the name
// but not the key (never in any function's source, never passed through
// anything the page can replace). What the page receives is only the
// audio the host chose to send it. No IPC, nothing of the app.
//
// The same hook carries a file sent as it is (an audio file when a
// recording cannot be made or is not wanted, or any document): one file,
// armed by the host after the user's click for one offer, its bytes in
// base64 chunks, offered to the page as a user would: dropped on the
// composer (the point the host hit-tested), pasted into the focused
// composer, or set on the page's own file input that takes its type (never
// a native picker opened). It disarms after its offer, at the host's word,
// after its deadline, and with the document.
(() => {
  'use strict';
  const NAME = '__CS_MIC_NAME__';
  const KEY = '__CS_MIC_KEY__';
  const w = window;
  // Windows injects into every frame: only the main frame records.
  if (w.top !== w) return;
  const MD = w.MediaDevices && w.MediaDevices.prototype;
  if (!MD || typeof MD.getUserMedia !== 'function') return;
  // Speech kept at most (seconds) and the silence before it starts, so the
  // page's recorder is running when the first word comes.
  const MAX_SECS = 120;
  const LEAD_SECS = 0.35;
  const Ctx = w.AudioContext || w.webkitAudioContext;
  const now = () => w.performance.now();
  let armed = null;
  // The file offered once (the fallback): its bytes, name and type.
  let file = null;
  const MAX_FILE_BYTES = 64 * 1024 * 1024;
  const fileDisarm = () => {
    if (!file) return;
    w.clearTimeout(file.timer);
    file = null;
  };

  const disarm = (why) => {
    const a = armed;
    if (!a) return;
    armed = null;
    w.clearTimeout(a.timer);
    if (a.pageNodes) {
      for (const n of a.pageNodes) {
        try { n.src.stop(); } catch (_) {}
        try { n.out.disconnect(); } catch (_) {}
        try { n.analyser.disconnect(); } catch (_) {}
        try { n.sink.disconnect(); } catch (_) {}
      }
      a.pageNodes = null;
    }
    try { if (a.source) a.source.stop(); } catch (_) {}
    try { if (a.sink) a.sink.disconnect(); } catch (_) {}
    try { if (a.analyser) a.analyser.disconnect(); } catch (_) {}
    try { if (a.dest) a.dest.disconnect(); } catch (_) {}
    try { if (a.track && a.track.readyState === 'live') a.track.stop(); } catch (_) {}
    try { a.ctx.close(); } catch (_) {}
    a.pageCtxs = null;
    a.why = why;
  };

  const samplePeak = (a) => {
    if (!a) return;
    if (a.analyser && a.probe) {
      try {
        a.analyser.getFloatTimeDomainData(a.probe);
        for (let i = 0; i < a.probe.length; i++) {
          const v = Math.abs(a.probe[i]);
          if (v > a.peak) a.peak = v;
        }
      } catch (_) {}
    }
    if (a.pageNodes) {
      for (const n of a.pageNodes) {
        if (!n.analyser || !n.probe || n.ctx.state === 'closed') continue;
        try {
          n.analyser.getFloatTimeDomainData(n.probe);
          for (let i = 0; i < n.probe.length; i++) {
            const v = Math.abs(n.probe[i]);
            if (v > a.pagePeak) a.pagePeak = v;
          }
        } catch (_) {}
      }
    }
  };

  const feedInContext = (a, pageCtx, stream) => {
    const out = pageCtx.createGain();
    const buf = pageCtx.createBuffer(1, a.pcm.length, a.rate);
    buf.copyToChannel(a.pcm, 0);
    const src = pageCtx.createBufferSource();
    src.buffer = buf;
    src.connect(out);
    // Keep the page's graph pulled and measure actual PCM peak inside the
    // page's own AudioContext without emitting any speaker sound.
    const analyser = pageCtx.createAnalyser();
    analyser.fftSize = 2048;
    const sink = pageCtx.createGain();
    sink.gain.value = 0;
    out.connect(analyser);
    analyser.connect(sink);
    sink.connect(pageCtx.destination);
    const node = {
      ctx: pageCtx,
      src,
      out,
      analyser,
      sink,
      probe: new Float32Array(analyser.fftSize),
      ended: false,
    };
    src.onended = () => { node.ended = true; };
    // Start the first WebAudio consumer cleanly at offset 0 (after a short lead
    // so the page finishes wiring its encoder); any second consumer (e.g. a
    // separate waveform analyser) stays synced to the first.
    const lead = 0.15;
    if (!a.pageStartedAt) {
      a.pageStartedAt = now() + lead * 1000;
      src.start(pageCtx.currentTime + lead);
    } else {
      const elapsed = (now() - a.pageStartedAt) / 1000;
      if (elapsed < 0) {
        src.start(pageCtx.currentTime + Math.min(lead, -elapsed));
      } else if (elapsed < a.pcm.length / a.rate) {
        src.start(pageCtx.currentTime, elapsed);
      } else {
        node.ended = true;
      }
    }
    try {
      Object.defineProperty(out, 'mediaStream', {value: stream, configurable: true});
    } catch (_) {}
    a.pageNodes.push(node);
    return out;
  };

  const noteVia = (a, how) => {
    if (a && a.via && !a.via.includes(how)) a.via.push(how);
  };

  const isOurStream = (s) => {
    const a = armed;
    if (!a || !s || typeof s !== 'object') return false;
    if (s === a.stream) return true;
    try {
      const tracks = typeof s.getAudioTracks === 'function' ? s.getAudioTracks() : [];
      return tracks.some((t) => t === a.track || (a.track && t.label === a.track.label));
    } catch (_) {
      return false;
    }
  };

  // The stream handed to the page, once per arming.
  const take = () => {
    const a = armed;
    a.used = true;
    a.requested = now();
    const ctx = a.ctx;
    const dest = ctx.createMediaStreamDestination();
    dest.channelCount = 1;
    const buf = ctx.createBuffer(1, a.pcm.length, a.rate);
    buf.copyToChannel(a.pcm, 0);
    const src = ctx.createBufferSource();
    src.buffer = buf;
    src.connect(dest);
    // Keep the graph actively pulled in WebKit without emitting any speaker
    // sound, and keep strong refs on `a` so JSC GC cannot collect `dest`
    // mid-recording on heavy SPAs.
    const analyser = ctx.createAnalyser();
    analyser.fftSize = 2048;
    const sink = ctx.createGain();
    sink.gain.value = 0;
    src.connect(analyser);
    analyser.connect(sink);
    sink.connect(ctx.destination);
    src.onended = () => { if (armed === a) a.ended = now(); };
    if (ctx.state !== 'running') ctx.resume().catch(() => {});
    src.start(ctx.currentTime + LEAD_SECS);
    a.source = src;
    a.dest = dest;
    a.analyser = analyser;
    a.probe = new Float32Array(analyser.fftSize);
    a.sink = sink;
    a.peak = 0;
    a.startsAt = a.requested + LEAD_SECS * 1000;
    const stream = dest.stream;
    a.stream = stream;
    const track = stream.getAudioTracks()[0];
    a.track = track;
    // What a page may read of its microphone: plausible, and honest about
    // its name.
    try {
      Object.defineProperty(track, 'label', {value: 'Clone Studio voice message', configurable: true});
      const settings = {deviceId: 'default', groupId: '', sampleRate: ctx.sampleRate, sampleSize: 16,
        channelCount: 1, echoCancellation: false, autoGainControl: false, noiseSuppression: false};
      Object.defineProperty(track, 'getSettings', {value: () => Object.assign({}, settings), configurable: true});
    } catch (_) {}
    track.addEventListener('ended', () => { if (armed === a) disarm('track-ended'); });
    return stream;
  };

  const audioOnly = (c) => !!c && typeof c === 'object' && !!c.audio && !c.video;

  // Proxies keep the page's view of the platform's functions (name, length,
  // `[native code]`).
  const nativeGum = MD.getUserMedia;
  MD.getUserMedia = new Proxy(nativeGum, {
    apply(target, self, args) {
      if (armed && !armed.used && audioOnly(args[0])) {
        try {
          return Promise.resolve(take());
        } catch (e) {
          disarm('failed');
          return Promise.reject(e);
        }
      }
      return Reflect.apply(target, self, args);
    },
  });
  const nativeEnum = MD.enumerateDevices;
  if (typeof nativeEnum === 'function') {
    MD.enumerateDevices = new Proxy(nativeEnum, {
      apply(target, self, args) {
        const listed = Reflect.apply(target, self, args);
        if (!armed) return listed;
        // Armed: a page that looks for a microphone before recording finds
        // one (the platform may list none before any grant).
        return listed.then((list) => list.some((d) => d.kind === 'audioinput') ? list : list.concat([{
          deviceId: 'default', groupId: '', kind: 'audioinput', label: '',
          toJSON() { return {deviceId: 'default', groupId: '', kind: 'audioinput', label: ''}; },
        }]));
      },
    });
  }
  const P = w.Permissions && w.Permissions.prototype;
  if (P && typeof P.query === 'function') {
    const nativeQuery = P.query;
    P.query = new Proxy(nativeQuery, {
      apply(target, self, args) {
        const d = args[0];
        if (!armed || !d || d.name !== 'microphone') return Reflect.apply(target, self, args);
        const granted = (s) => {
          try { Object.defineProperty(s, 'state', {value: 'granted', configurable: true}); } catch (_) {}
          return s;
        };
        return Reflect.apply(target, self, args).then(granted, () => granted(new EventTarget()));
      },
    });
  }
  // When armed and the page connects our virtual microphone into its own
  // AudioContext (e.g. a WebAudio Opus encoder), feed `armed.pcm` directly
  // through a native AudioBufferSourceNode inside that AudioContext instead of
  // WebKit's cross-context MediaStreamAudioDestinationNode ->
  // MediaStreamAudioSourceNode bridge (which delivers silence on WhatsApp Web).
  const AC = (w.AudioContext && w.AudioContext.prototype) || (w.webkitAudioContext && w.webkitAudioContext.prototype);
  if (AC && typeof AC.createMediaStreamSource === 'function') {
    const nativeSource = AC.createMediaStreamSource;
    AC.createMediaStreamSource = new Proxy(nativeSource, {
      apply(target, self, args) {
        if (armed && isOurStream(args[0])) {
          noteVia(armed, 'webaudio');
          if (armed.pageCtxs && self && typeof self.resume === 'function') {
            armed.pageCtxs.add(self);
            if (self.state === 'suspended') self.resume().catch(() => {});
          }
          try {
            return feedInContext(armed, self, args[0]);
          } catch (_) {
            // Fall back to the native MediaStreamAudioSourceNode if anything fails.
          }
        }
        return Reflect.apply(target, self, args);
      },
    });
  }
  if (typeof w.MediaRecorder === 'function') {
    const NativeMR = w.MediaRecorder;
    w.MediaRecorder = new Proxy(NativeMR, {
      construct(target, args, newTarget) {
        if (armed && isOurStream(args[0])) noteVia(armed, 'mediarecorder');
        return Reflect.construct(target, args, newTarget);
      },
    });
  }

  const decodeInto = (a, at, b64) => {
    const bin = w.atob(b64);
    const n = bin.length >> 1;
    if (at < 0 || at + n > a.pcm.length) return false;
    for (let i = 0; i < n; i++) {
      let v = bin.charCodeAt(2 * i) | (bin.charCodeAt(2 * i + 1) << 8);
      if (v >= 0x8000) v -= 0x10000;
      a.pcm[at + i] = v / 32768;
    }
    a.received += n;
    return true;
  };

  const status = () => {
    const a = armed;
    if (!a) return {armed: false};
    if (a.ctx && a.ctx.state === 'suspended') a.ctx.resume().catch(() => {});
    const pageCtx = [];
    if (a.pageCtxs) {
      for (const c of a.pageCtxs) {
        if (c.state === 'suspended') c.resume().catch(() => {});
        pageCtx.push(c.state);
      }
    }
    samplePeak(a);
    const t = now();
    const hasPageNodes = !!(a.pageNodes && a.pageNodes.length > 0);
    const ended = hasPageNodes
      ? a.pageNodes.every((n) => n.ended || n.ctx.state === 'closed')
      : !!a.ended;
    return {armed: true, used: !!a.used, ctx: a.ctx.state, loaded: a.received === a.pcm.length,
      requested_ms: a.requested ? Math.round(t - a.requested) : null,
      playing: !!a.used && !ended && t >= a.startsAt, ended,
      // Stopped by the page (a recorder that records only while pressed
      // stops at the release); `stop()` fires no `ended` event.
      track_ended: !!a.track && a.track.readyState === 'ended',
      track_muted: !!a.track && !!a.track.muted,
      peak: +(a.peak || 0).toFixed(3),
      page_peak: +(a.pagePeak || 0).toFixed(3),
      page_nodes: a.pageNodes ? a.pageNodes.length : 0,
      via: a.via || [],
      page_ctx: pageCtx,
      secs: a.pcm.length / a.rate};
  };


  // What a site reads of a drop or a paste: a DataTransfer holding the file.
  const transfer = (f) => {
    const dt = new w.DataTransfer();
    dt.items.add(f);
    return dt;
  };
  // The event with its data: the constructor's field when the engine takes
  // it, else the property set on the event.
  const withData = (ev, key, dt) => {
    if (ev[key] !== dt) {
      try { Object.defineProperty(ev, key, {value: dt, configurable: true}); } catch (_) {}
    }
    return ev;
  };
  const accepts = (input, f) => {
    const list = (input.getAttribute('accept') || '').split(',').map((x) => x.trim().toLowerCase()).filter(Boolean);
    if (!list.length) return true;
    const ext = '.' + (f.name.split('.').pop() || '').toLowerCase();
    // A file of any kind (audio, or a document as it is): its own major
    // type's wildcard, its exact type, or its extension.
    const major = (f.type.split('/')[0] || '') + '/*';
    return list.some((a) => a === '*' || a === '*/*' || a === major || a === f.type || a === ext);
  };
  const offerFile = (msg) => {
    const f = file;
    if (!f || f.offered || f.received !== f.bytes.length) return {status: 'not_ready'};
    const obj = f.obj || (f.obj = new w.File([f.bytes], f.name, {type: f.type, lastModified: Date.now()}));
    const opts = {bubbles: true, cancelable: true, composed: true};
    switch (msg.how) {
      case 'drop': {
        const x = Number(msg.x), y = Number(msg.y);
        const el = Number.isFinite(x) && Number.isFinite(y) ? w.document.elementFromPoint(x, y) : null;
        if (!el) return {status: 'no_target'};
        const dt = transfer(obj);
        try { dt.dropEffect = 'copy'; dt.effectAllowed = 'copy'; } catch (_) {}
        const at = {...opts, clientX: x, clientY: y, dataTransfer: dt};
        const fire = (type) => {
          const ev = withData(new w.DragEvent(type, at), 'dataTransfer', dt);
          el.dispatchEvent(ev);
          return ev.defaultPrevented;
        };
        // A drop target says so by cancelling dragenter or dragover.
        const enter = fire('dragenter');
        const over = fire('dragover');
        if (!enter && !over) {
          fire('dragleave');
          return {status: 'refused'};
        }
        f.offered = true;
        const taken = fire('drop');
        return {status: taken ? 'accepted' : 'dropped'};
      }
      case 'paste': {
        const el = w.document.activeElement;
        if (!el || !(el.isContentEditable || el.matches('textarea,input'))) return {status: 'no_focus'};
        const dt = transfer(obj);
        let ev;
        try { ev = new w.ClipboardEvent('paste', {...opts, clipboardData: dt}); } catch (_) { ev = new w.Event('paste', opts); }
        el.dispatchEvent(withData(ev, 'clipboardData', dt));
        if (!ev.defaultPrevented) return {status: 'refused'};
        f.offered = true;
        return {status: 'accepted'};
      }
      case 'input': {
        const inputs = [...w.document.querySelectorAll('input[type="file"]')].filter((i) => i.isConnected && !i.disabled && accepts(i, obj));
        if (inputs.length !== 1) return {status: inputs.length ? 'several_inputs' : 'no_input'};
        const input = inputs[0];
        const set = Object.getOwnPropertyDescriptor(w.HTMLInputElement.prototype, 'files');
        try { set.set.call(input, transfer(obj).files); } catch (_) { return {status: 'refused'}; }
        f.offered = true;
        input.dispatchEvent(new w.Event('input', {bubbles: true, composed: true}));
        input.dispatchEvent(new w.Event('change', {bubbles: true}));
        return {status: 'set'};
      }
      default:
        return null;
    }
  };

  const hook = function (key, msg) {
    if (key !== KEY || !msg || typeof msg !== 'object') return null;
    switch (msg.op) {
      case 'arm': {
        if (armed) return {ok: false, why: 'already-armed'};
        const rate = Number(msg.rate), total = Number(msg.samples), secs = Number(msg.timeout_secs);
        if (!Ctx || !(rate >= 8000 && rate <= 96000) || !(total > 0 && total <= rate * MAX_SECS) || !(secs > 0)) {
          return {ok: false, why: 'invalid'};
        }
        let ctx;
        try { ctx = new Ctx(); } catch (_) { return {ok: false, why: 'no-audio-context'}; }
        // Started now, while the host's call counts as the user's gesture.
        ctx.resume().catch(() => {});
        armed = {pcm: new Float32Array(total), rate, received: 0, ctx, used: false,
          peak: 0, pagePeak: 0, pageNodes: [], pageStartedAt: 0, via: [], pageCtxs: new Set()};
        const a = armed;
        a.timer = w.setTimeout(() => { if (armed === a) disarm('timeout'); }, Math.min(secs, 600) * 1000);
        return {ok: true, ctx: ctx.state};
      }
      case 'chunk':
        if (!armed || armed.used) return {ok: false, why: 'not-armed'};
        return {ok: decodeInto(armed, Number(msg.at), String(msg.b64 || ''))};
      case 'status':
        return status();
      case 'disarm': {
        const was = status();
        disarm('host');
        return was;
      }
      case 'file_arm': {
        if (file) return {ok: false, why: 'already-armed'};
        const size = Number(msg.size), secs = Number(msg.timeout_secs);
        const name = String(msg.name || ''), type = String(msg.type || '');
        if (!(size > 0 && size <= MAX_FILE_BYTES) || !(secs > 0) || !name || name.length > 120 ||
            /[\\/]/.test(name) || !/^[a-z]+\/[a-z0-9.+-]+$/.test(type)) return {ok: false, why: 'invalid'};
        file = {bytes: new Uint8Array(size), received: 0, name, type, offered: false};
        const f = file;
        f.timer = w.setTimeout(() => { if (file === f) fileDisarm(); }, Math.min(secs, 600) * 1000);
        return {ok: true};
      }
      case 'file_chunk': {
        const f = file;
        if (!f || f.offered) return {ok: false, why: 'not-armed'};
        const bin = w.atob(String(msg.b64 || ''));
        const at = Number(msg.at);
        if (!(at >= 0) || at + bin.length > f.bytes.length) return {ok: false};
        for (let i = 0; i < bin.length; i++) f.bytes[at + i] = bin.charCodeAt(i);
        f.received += bin.length;
        return {ok: true};
      }
      case 'file_offer': {
        try { return offerFile(msg); } catch (e) { return {status: 'failed', why: String(e && e.name)}; }
      }
      case 'file_status':
        return file ? {armed: true, size: file.bytes.length, received: file.received, offered: file.offered} : {armed: false};
      case 'file_disarm':
        fileDisarm();
        return {ok: true};
      default:
        return null;
    }
  };
  Object.defineProperty(w, NAME, {value: hook, enumerable: false, configurable: false, writable: false});
  w.addEventListener('pagehide', () => { disarm('pagehide'); fileDisarm(); });
})();

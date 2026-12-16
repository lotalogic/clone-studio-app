// Evaluated by the host in the app's own webview, never in a site's page:
// the web engine's Opus encoder (WebCodecs `AudioEncoder`) turns the
// speech the host hands over (16-bit base64 chunks) into bare Opus packets,
// which the host muxes into an Ogg file (cs-engine `media::ogg_opus`). The
// page that receives the file sees only that file. Faster than real time
// (one second of speech in about 50 ms in WebKit), unlike `MediaRecorder`.
// State lives on one property of the app's window; nothing of a site.
(function encodeAudio(req) {
  'use strict';
  const S = window.__csAudioEncode || (window.__csAudioEncode = {});
  // Mono voice at a voice note's bitrate.
  const config = (rate, bitrate) => ({codec: 'opus', sampleRate: rate, numberOfChannels: 1, bitrate});
  const b64 = (bytes) => {
    let s = '';
    for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    return btoa(s);
  };
  switch (req.op) {
    case 'caps': {
      // What this engine can encode; computed once, asked again until done.
      if (!S.caps) {
        S.caps = {pending: true};
        (async () => {
          const out = {pending: false, recorder: {}, encoder: {}};
          for (const t of ['audio/ogg;codecs=opus', 'audio/webm;codecs=opus', 'audio/mp4'])
            out.recorder[t] = typeof MediaRecorder !== 'undefined' && MediaRecorder.isTypeSupported(t);
          for (const [k, c] of [['opus', config(48000, 32000)],
            ['aac', {codec: 'mp4a.40.2', sampleRate: 48000, numberOfChannels: 1, bitrate: 64000}]]) {
            try {
              out.encoder[k] = typeof AudioEncoder !== 'undefined' && !!(await AudioEncoder.isConfigSupported(c)).supported;
            } catch (_) { out.encoder[k] = false; }
          }
          S.caps = out;
        })();
      }
      return S.caps;
    }
    case 'begin': {
      const rate = Number(req.rate), frames = Number(req.frames), bitrate = Number(req.bitrate);
      if (!(rate >= 8000 && rate <= 96000) || !(frames > 0 && frames <= rate * 600) || !(bitrate >= 6000)) return {ok: false};
      S.job = {pcm: new Float32Array(frames), rate, bitrate, received: 0, packets: [], head: null, state: 'loading'};
      return {ok: true};
    }
    case 'chunk': {
      const j = S.job;
      if (!j || j.state !== 'loading') return {ok: false};
      const bin = atob(String(req.b64 || ''));
      const n = bin.length >> 1, at = Number(req.at);
      if (!(at >= 0) || at + n > j.pcm.length) return {ok: false};
      for (let i = 0; i < n; i++) {
        let v = bin.charCodeAt(2 * i) | (bin.charCodeAt(2 * i + 1) << 8);
        if (v >= 0x8000) v -= 0x10000;
        j.pcm[at + i] = v / 32768;
      }
      j.received += n;
      return {ok: true};
    }
    case 'run': {
      const j = S.job;
      if (!j || j.state !== 'loading' || j.received !== j.pcm.length) return {ok: false};
      j.state = 'encoding';
      (async () => {
        try {
          const enc = new AudioEncoder({
            output: (chunk, meta) => {
              const b = new Uint8Array(chunk.byteLength);
              chunk.copyTo(b);
              j.packets.push(b);
              const d = meta && meta.decoderConfig && meta.decoderConfig.description;
              if (d && !j.head) j.head = new Uint8Array(d instanceof ArrayBuffer ? d : d.buffer);
            },
            error: (e) => { j.state = 'error'; j.error = String(e && e.name); },
          });
          enc.configure(config(j.rate, j.bitrate));
          // One second per frame of input.
          for (let at = 0; at < j.pcm.length; at += j.rate) {
            const part = j.pcm.subarray(at, Math.min(j.pcm.length, at + j.rate));
            enc.encode(new AudioData({format: 'f32', sampleRate: j.rate, numberOfFrames: part.length,
              numberOfChannels: 1, timestamp: Math.round(at / j.rate * 1e6), data: part}));
          }
          await enc.flush();
          enc.close();
          if (j.state === 'encoding') j.state = 'done';
        } catch (e) {
          j.state = 'error';
          j.error = String(e && e.name);
        }
      })();
      return {ok: true};
    }
    case 'status': {
      const j = S.job;
      if (!j) return {state: 'none'};
      return {state: j.state, error: j.error || null, packets: j.packets.length,
        head: j.head ? b64(j.head) : null};
    }
    case 'take': {
      // Packets from `from`, as many as fit in `max` bytes (the host's reply
      // limit), each with its length.
      const j = S.job;
      if (!j || j.state !== 'done') return {ok: false};
      const from = Number(req.from) || 0, max = Number(req.max) || 60000;
      const lens = [];
      let total = 0, i = from;
      for (; i < j.packets.length && (total + j.packets[i].length <= max || !lens.length); i++) {
        lens.push(j.packets[i].length);
        total += j.packets[i].length;
      }
      const all = new Uint8Array(total);
      let at = 0;
      for (let k = from; k < i; k++) { all.set(j.packets[k], at); at += j.packets[k].length; }
      return {ok: true, lens, b64: b64(all), next: i, total: j.packets.length};
    }
    case 'end':
      delete S.job;
      return {ok: true};
    default:
      return null;
  }
})

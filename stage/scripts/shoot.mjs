// A review tool for the stage page: drives this Mac's own Chrome headless
// through the DevTools protocol. Needs only Node 24 (global WebSocket and
// fetch) and Google Chrome installed in /Applications; downloads nothing.
// Example: node stage/scripts/shoot.mjs /tmp/shots 1280x900 'http://localhost:1430/?demo=clone&theme=light' clicktext:'Depuis une vidéo' wait:600 shot:step2
// Drives the Mac's own Chrome headless through the DevTools protocol (Node 24: global WebSocket, fetch).
// usage: node shoot.mjs <outDir> <width>x<height> <url> [step ...]
// steps: shot:<name> | click:<css selector> | clicktext:<text> | wait:<ms> | key:<Key> | eval:<js>
import {spawn} from 'node:child_process';
import {writeFileSync, mkdirSync} from 'node:fs';
const [outDir, size, url, ...steps] = process.argv.slice(2);
const [w, h] = size.split('x').map(Number);
mkdirSync(outDir, {recursive: true});
const port = 9333 + Math.floor(Math.random() * 500);
const chrome = spawn('/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', [
  '--headless=new', `--remote-debugging-port=${port}`, `--user-data-dir=${outDir}/.profile`,
  `--window-size=${w},${h}`, '--hide-scrollbars', '--no-first-run', 'about:blank',
], {stdio: 'ignore'});
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let target;
for (let i = 0; i < 50 && !target; i++) {
  await sleep(200);
  try { target = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === 'page'); } catch {}
}
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let id = 0; const pending = new Map(); const logs = [];
ws.onmessage = (m) => {
  const d = JSON.parse(m.data);
  if (d.id && pending.has(d.id)) { pending.get(d.id)(d.result ?? d.error); pending.delete(d.id); }
  if (d.method === 'Runtime.consoleAPICalled') logs.push(d.params.type + ': ' + d.params.args.map((a) => a.value ?? a.description).join(' '));
  if (d.method === 'Runtime.exceptionThrown') logs.push('EXCEPTION: ' + (d.params.exceptionDetails.exception?.description ?? d.params.exceptionDetails.text));
};
const send = (method, params = {}) => new Promise((r) => { pending.set(++id, r); ws.send(JSON.stringify({id, method, params})); });
await send('Runtime.enable'); await send('Page.enable');
await send('Emulation.setDeviceMetricsOverride', {width: w, height: h, deviceScaleFactor: 1, mobile: false});
await send('Page.navigate', {url}); await sleep(1500);
const ev = async (expression) => (await send('Runtime.evaluate', {expression, awaitPromise: true, returnByValue: true, userGesture: true})).result?.value;
const clickAt = async (x, y) => {
  for (const type of ['mousePressed', 'mouseReleased']) await send('Input.dispatchMouseEvent', {type, x, y, button: 'left', clickCount: 1});
};
for (const s of steps) {
  const i = s.indexOf(':'); const k = s.slice(0, i); const v = s.slice(i + 1);
  if (k === 'shot') { const r = await send('Page.captureScreenshot', {format: 'png'}); writeFileSync(`${outDir}/${v}.png`, Buffer.from(r.data, 'base64')); }
  else if (k === 'wait') await sleep(Number(v));
  else if (k === 'eval') console.log('eval:', JSON.stringify(await ev(v)));
  else if (k === 'key') { for (const type of ['keyDown', 'keyUp']) await send('Input.dispatchKeyEvent', {type, key: v, code: v}); }
  else if (k === 'click' || k === 'clicktext') {
    const find = k === 'click'
      ? `document.querySelector(${JSON.stringify(v)})`
      : `[...document.querySelectorAll('button,[role=button],[role=radio],[role=option],label,a')].find(e => e.textContent.trim().includes(${JSON.stringify(v)}))`;
    const p = await ev(`(() => { const e = ${find}; if (!e) return null; e.scrollIntoView({block:'center'}); const r = e.getBoundingClientRect(); return {x: r.x + r.width/2, y: r.y + r.height/2}; })()`);
    if (!p) console.log('NOT FOUND:', v); else { await clickAt(p.x, p.y); await sleep(450); }
  }
}
if (logs.length) console.log(logs.slice(0, 20).join('\n'));
ws.close(); chrome.kill();

// A stand-in for a vendor's sign-in menu written the way Node terminal
// libraries write one (used by the ignored test of `pty_session.rs` that
// needs Node): stdin in raw mode read as bytes, the menu redrawn whole on
// each key, bracketed paste asked for, and the keyboard-protocol requests
// such programs send at start, which a terminal that does not know them
// must ignore.
const LABELS = ['First method', 'Second method', 'Third method'];
let selected = 0;
let typed = '';
let pasted = '';

const out = (s) => process.stdout.write(s);
const draw = () => {
  let s = '\x1b[?25l\x1b[2J\x1b[H\x1b[1mSelect login method:\x1b[0m\r\n\r\n';
  LABELS.forEach((label, i) => {
    s += i === selected ? `\x1b[32m> ${i + 1}. ${label}\x1b[0m\r\n` : `  ${i + 1}. ${label}\r\n`;
  });
  if (typed) s += `typed: ${typed}\r\n`;
  if (pasted) s += `pasted: ${pasted}\r\n`;
  out(s);
};

process.stdin.setRawMode(true);
process.stdin.resume();
// Bracketed paste on; the Kitty protocol asked about and pushed.
out('\x1b[?2004h\x1b[?u\x1b[>1u');
draw();

let pending = '';
const UP = ['\x1b[A', '\x1bOA'];
const DOWN = ['\x1b[B', '\x1bOB'];
const take = () => {
  while (pending) {
    const start = pending.startsWith('\x1b[200~');
    if (start) {
      const end = pending.indexOf('\x1b[201~');
      if (end < 0) return;
      pasted += pending.slice(6, end).replace(/\r/g, '|');
      pending = pending.slice(end + 6);
      continue;
    }
    const up = UP.find((k) => pending.startsWith(k));
    const down = DOWN.find((k) => pending.startsWith(k));
    if (up) {
      selected = Math.max(0, selected - 1);
      pending = pending.slice(up.length);
    } else if (down) {
      selected = Math.min(LABELS.length - 1, selected + 1);
      pending = pending.slice(down.length);
    } else if (pending[0] === '\x1b') {
      // An unfinished or unknown sequence: wait for more, or drop a lone
      // Escape.
      if (pending.length < 3 && pending !== '\x1b') return;
      pending = pending.slice(pending === '\x1b' ? 1 : 3);
    } else if (pending[0] === '\r') {
      out(`\x1b[2J\x1b[Hchosen: ${selected + 1}\r\n\x1b[?2004l\x1b[<u\x1b[?25h`);
      setTimeout(() => process.exit(0), 300);
      pending = '';
      return;
    } else {
      const c = Array.from(pending)[0];
      if (c >= '1' && c <= '3') selected = Number(c) - 1;
      else if (c === '\x03') typed += '^C';
      else if (c >= ' ') typed += c;
      pending = pending.slice(c.length);
    }
  }
};
process.stdin.setEncoding('utf8');
process.stdin.on('data', (d) => {
  pending += d;
  take();
  draw();
});
// Never outlives its test.
setTimeout(() => process.exit(3), 60000);

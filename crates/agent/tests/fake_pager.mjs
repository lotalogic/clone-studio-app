// A stand-in for a program that pages its own output when the terminal is
// short: with fewer than 25 rows it writes what fits and a line saying
// which lines those are, as a pager does; with 25 rows or more it writes
// everything, then the prompt a code is pasted on. It names the arrows it
// receives with Shift held (what a pager moves with) and echoes what is
// typed on the prompt's row.
const out = (s) => process.stdout.write(s);
const rows = process.stdout.rows ?? 24;
const address = 'https://login.example.org/o/oauth2/auth?state=' + 'a1b2c3d4e5'.repeat(30);
const lines = ['Your browser should open automatically. If not:', '', address, ''];
for (let i = lines.length + 1; i <= 24; i++) lines.push(`line ${i}`);
if (rows < 25) {
  const shown = Math.max(1, rows - 3);
  out(lines.slice(0, shown).join('\r\n'));
  out(`\r\n(1-${shown} of 25 lines)\r\nshift+up/down Navigate`);
} else {
  out(lines.join('\r\n'));
  out('\r\nPaste the code: ');
}
process.stdin.setRawMode?.(true);
process.stdin.on('data', (d) => {
  let s = d.toString('utf8');
  for (const [seq, name] of [['\x1b[1;2A', 'shift-up'], ['\x1b[1;2B', 'shift-down']]) {
    while (s.includes(seq)) {
      s = s.replace(seq, '');
      out(`\r\nkey: ${name}\r\nPaste the code: `);
    }
  }
  if (s.includes('\r')) {
    out('\r\ndone\r\n');
    setTimeout(() => process.exit(0), 300);
    return;
  }
  out(s);
});

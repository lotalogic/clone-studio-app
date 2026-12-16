
// A stand-in for a program that signs in with a code: it writes lines
// once (a banner, an address far longer than the terminal is wide, a
// prompt), as a program that is not a full-screen interface does, then
// echoes what it reads on the prompt's row. Enter shows what it took.
const out = (s) => process.stdout.write(s);
const address = 'https://login.example.org/o/oauth2/auth?state=' + 'a1b2c3d4e5'.repeat(36);
for (let i = 1; i <= 9; i++) out(`banner ${i}\r\n`);
out(`Open this address to sign in:\r\n\r\n${address}\r\n\r\nPaste the code: `);
let typed = '';
process.stdin.setRawMode?.(true);
process.stdin.on('data', (d) => {
  for (const c of d.toString('utf8')) {
    if (c === '\r') {
      out(`\r\ntaken: ${typed.length}\r\n`);
      setTimeout(() => process.exit(0), 300);
      return;
    }
    typed += c;
    out(c);
  }
});

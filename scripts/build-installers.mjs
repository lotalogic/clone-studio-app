#!/usr/bin/env node
/**
 * The Windows installers (`npm run installers`, extra arguments go to
 * `tauri build`, e.g. `-- --features vulkan`): two NSIS setups, as VS Code
 * ships them, and no MSI.
 *
 * - `clonestudio-x64-user-<version>-opensource.exe`: for the current user,
 *   no administrator rights (`installMode: currentUser`, the default of
 *   `src-tauri/tauri.windows.conf.json`);
 * - `clonestudio-x64-<version>-opensource.exe`: for every user of the
 *   machine, in Program Files (`installMode: perMachine`).
 *
 * Tauri makes one NSIS mode per build, so the bundle is made twice; the
 * second build reuses the compiled app and only packs it again. The setups
 * are copied to `<target>/release/bundle/installers/`, where `<target>` is
 * `CARGO_TARGET_DIR` or `src-tauri/target`.
 */
import {spawnSync} from 'node:child_process';
import {copyFileSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync} from 'node:fs';
import {dirname, join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
if (process.platform !== 'win32') {
  console.error('build-installers: Windows only (NSIS setups).');
  process.exit(1);
}
const conf = JSON.parse(readFileSync(join(root, 'src-tauri', 'tauri.conf.json'), 'utf8'));
const version = conf.version;
const arch = process.arch === 'x64' ? 'x64' : process.arch;
const target = process.env.CARGO_TARGET_DIR ? resolve(process.env.CARGO_TARGET_DIR) : join(root, 'src-tauri', 'target');
const nsisDir = join(target, 'release', 'bundle', 'nsis');
const outDir = join(target, 'release', 'bundle', 'installers');
const extra = process.argv.slice(2);

const builds = [
  {mode: 'currentUser', name: `clonestudio-${arch}-user-${version}-opensource.exe`},
  {mode: 'perMachine', name: `clonestudio-${arch}-${version}-opensource.exe`},
];

mkdirSync(outDir, {recursive: true});
for (const b of builds) {
  // A setup left by an earlier build must not be taken for this one.
  rmSync(nsisDir, {recursive: true, force: true});
  // A file, not inline JSON: the Windows shell strips the quotes.
  const override = join(outDir, `nsis-${b.mode}.json`);
  writeFileSync(override, JSON.stringify({bundle: {windows: {nsis: {installMode: b.mode}}}}));
  console.log(`build-installers: ${b.mode}`);
  const r = spawnSync('npx', ['tauri', 'build', '--bundles', 'nsis', '--config', `"${override}"`, ...extra], {
    cwd: root,
    stdio: 'inherit',
    shell: true,
  });
  if (r.status !== 0) process.exit(r.status ?? 1);
  const setups = readdirSync(nsisDir).filter(f => f.endsWith('-setup.exe'));
  if (setups.length !== 1) {
    console.error(`build-installers: expected one setup in ${nsisDir}, found ${setups.length}`);
    process.exit(1);
  }
  const dest = join(outDir, b.name);
  copyFileSync(join(nsisDir, setups[0]), dest);
  console.log(`build-installers: ${dest} (${(statSync(dest).size / 1048576).toFixed(1)} MiB)`);
}

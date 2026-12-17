#!/usr/bin/env node
/**
 * Release installers (`npm run installers`, extra arguments go to
 * `tauri build`, e.g. `-- --features metal` on macOS or `-- --features vulkan`
 * on Windows):
 *
 * - macOS: `clonestudio-<arch>-<version>-opensource.dmg` (`arm64` / `x64`);
 * - Windows: two NSIS setups, as VS Code ships them, and no MSI:
 *   - `clonestudio-x64-user-<version>-opensource.exe` (`installMode: currentUser`);
 *   - `clonestudio-x64-<version>-opensource.exe` (`installMode: perMachine`).
 *
 * On Windows, Tauri makes one NSIS mode per build, so the bundle is made twice;
 * the second build reuses the compiled app and only packs it again. All
 * installers are copied to `<target>/release/bundle/installers/`, where
 * `<target>` is `CARGO_TARGET_DIR` or `<repo>/target`.
 *
 * Only a release is packed: HEAD must carry the tag `v<version>` of the
 * app's version (`npm run release -- <x.y.z>` makes both), with no change to
 * tracked files, so the installers of a GitHub release are built from its tag.
 */
import {spawnSync} from 'node:child_process';
import {copyFileSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {cargoVersion, dirty, headTags, packageVersion, root} from './version.mjs';

const platform = process.platform;
if (platform !== 'win32' && platform !== 'darwin') {
  console.error('build-installers: macOS (DMG) and Windows (NSIS) only.');
  process.exit(1);
}
const version = cargoVersion();
const refuse = message => {
  console.error(`build-installers: ${message}`);
  process.exit(1);
};
if (packageVersion() !== version) refuse(`package.json says ${packageVersion()}, Cargo.toml ${version}`);
const tags = headTags();
if (!tags.includes(`v${version}`)) {
  refuse(
    `HEAD is not tagged v${version}` +
      (tags.length ? ` (it carries ${tags.join(', ')})` : '') +
      ': make a release first (npm run release -- <x.y.z>) or check out its tag',
  );
}
if (dirty()) refuse(`tracked files differ from v${version}: commit, stash or check out the tag`);
// The NSIS template is a copy of tauri-cli's own (`src-tauri/windows/installer.nsi`,
// for the uninstaller's shared models check box): another tauri-cli would pack
// an installer from a template its bundler does not expect.
if (platform === 'win32') {
  const templateCli = /tauri-cli v(\d+\.\d+\.\d+)/.exec(
    readFileSync(join(root, 'src-tauri', 'windows', 'installer.nsi'), 'utf8'),
  )?.[1];
  const cli = JSON.parse(readFileSync(join(root, 'node_modules', '@tauri-apps', 'cli', 'package.json'), 'utf8')).version;
  if (templateCli !== cli) {
    refuse(
      `src-tauri/windows/installer.nsi is tauri-cli ${templateCli}'s template, the installed tauri-cli is ${cli}: copy its template again`,
    );
  }
}
const arch = process.arch === 'x64' ? 'x64' : process.arch;
const target = process.env.CARGO_TARGET_DIR ? resolve(process.env.CARGO_TARGET_DIR) : join(root, 'target');
const outDir = join(target, 'release', 'bundle', 'installers');
const extra = process.argv.slice(2);

mkdirSync(outDir, {recursive: true});

if (platform === 'darwin') {
  const dmgDir = join(target, 'release', 'bundle', 'dmg');
  // A DMG left by an earlier build must not be taken for this one.
  rmSync(dmgDir, {recursive: true, force: true});
  const r = spawnSync('npx', ['tauri', 'build', '--bundles', 'dmg', ...extra], {
    cwd: root,
    stdio: 'inherit',
  });
  if (r.status !== 0) process.exit(r.status ?? 1);
  const dmgs = readdirSync(dmgDir).filter(f => f.endsWith('.dmg'));
  if (dmgs.length !== 1) {
    console.error(`build-installers: expected one DMG in ${dmgDir}, found ${dmgs.length}`);
    process.exit(1);
  }
  const dest = join(outDir, `clonestudio-${arch}-${version}-opensource.dmg`);
  copyFileSync(join(dmgDir, dmgs[0]), dest);
  console.log(`build-installers: ${dest} (${(statSync(dest).size / 1048576).toFixed(1)} MiB)`);
} else {
  const nsisDir = join(target, 'release', 'bundle', 'nsis');
  const builds = [
    {mode: 'currentUser', name: `clonestudio-${arch}-user-${version}-opensource.exe`},
    {mode: 'perMachine', name: `clonestudio-${arch}-${version}-opensource.exe`},
  ];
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
}

// The app's version, read from its one source: `[workspace.package] version`
// of the workspace's Cargo.toml (every crate and the bundle inherit it).
// Shared by `release.mjs` and `build-installers.mjs`.
import {spawnSync} from 'node:child_process';
import {readFileSync} from 'node:fs';
import {dirname, join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';

export const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');

/** SemVer 2.0.0 without build metadata: `1.2.3` or `1.2.3-beta.1`. */
export const SEMVER = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$/;

const WORKSPACE_VERSION = /(\[workspace\.package\][^[]*?\nversion\s*=\s*")([^"]+)(")/;

export function cargoVersion() {
  const text = readFileSync(join(root, 'Cargo.toml'), 'utf8');
  const m = WORKSPACE_VERSION.exec(text);
  if (!m) throw new Error('Cargo.toml: no `version` under [workspace.package]');
  return m[2];
}

/** The workspace Cargo.toml with its version replaced. */
export function withCargoVersion(text, version) {
  if (!WORKSPACE_VERSION.test(text)) throw new Error('Cargo.toml: no `version` under [workspace.package]');
  return text.replace(WORKSPACE_VERSION, `$1${version}$3`);
}

export function packageVersion() {
  return JSON.parse(readFileSync(join(root, 'package.json'), 'utf8')).version;
}

export function git(...args) {
  const r = spawnSync('git', args, {cwd: root, encoding: 'utf8'});
  return {ok: r.status === 0, out: (r.stdout ?? '').trim(), err: (r.stderr ?? '').trim()};
}

/** The release tags (`v<version>`) pointing at HEAD. */
export function headTags() {
  const r = git('tag', '--points-at', 'HEAD', '--list', 'v*');
  return r.ok && r.out ? r.out.split(/\r?\n/) : [];
}

/** Tracked files changed since HEAD (untracked files do not go into a build). */
export function dirty() {
  const r = git('status', '--porcelain', '--untracked-files=no');
  return r.ok ? r.out : 'git status failed';
}

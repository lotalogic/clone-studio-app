#!/usr/bin/env node
/**
 * A release (`npm run release -- <x.y.z>`): sets the app's version, commits
 * it and tags the commit `v<x.y.z>` (annotated), so a GitHub release and the
 * installers built from it point at the same commit. Nothing is pushed: the
 * command to push is printed.
 *
 * The version lives in one place, `[workspace.package] version` of the
 * workspace's Cargo.toml; the crates and the bundle inherit it, and
 * `package.json` / `package-lock.json` are kept equal to it here.
 */
import {spawnSync} from 'node:child_process';
import {readFileSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {SEMVER, cargoVersion, dirty, git, root, withCargoVersion} from './version.mjs';

function fail(message) {
  console.error(`release: ${message}`);
  process.exit(1);
}

const version = process.argv[2];
if (!version || !SEMVER.test(version)) fail('usage: npm run release -- <x.y.z> (SemVer, e.g. 0.2.0 or 0.2.0-beta.1)');
const tag = `v${version}`;
const current = cargoVersion();
if (version === current) fail(`the version is already ${current}`);
if (dirty()) fail('commit or stash the changes to tracked files first');
if (git('rev-parse', '-q', '--verify', `refs/tags/${tag}`).ok) fail(`the tag ${tag} already exists`);

const cargoPath = join(root, 'Cargo.toml');
writeFileSync(cargoPath, withCargoVersion(readFileSync(cargoPath, 'utf8'), version));

// `npm version` keeps package.json and package-lock.json in step, without
// its own commit or tag (this script makes them).
const npm = spawnSync('npm', ['version', version, '--no-git-tag-version', '--allow-same-version'], {
  cwd: root,
  stdio: 'inherit',
  shell: true,
});
if (npm.status !== 0) fail('npm version failed');

// The workspace crates' versions in Cargo.lock, offline.
const cargo = spawnSync('cargo', ['update', '--workspace', '--offline'], {cwd: root, stdio: 'inherit', shell: true});
if (cargo.status !== 0) fail('cargo update --workspace failed');

const files = ['Cargo.toml', 'Cargo.lock', 'package.json', 'package-lock.json'];
for (const step of [
  ['add', '--', ...files],
  ['commit', '-m', `Release ${tag}`],
  ['tag', '-a', tag, '-m', `Clone Studio ${version}`],
]) {
  const r = git(...step);
  if (!r.ok) fail(`git ${step[0]} failed: ${r.err}`);
}
console.log(`release: ${current} -> ${version}, committed and tagged ${tag}`);
console.log(`release: to publish it: git push origin HEAD ${tag}`);

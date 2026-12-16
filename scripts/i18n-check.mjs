#!/usr/bin/env node
/**
 * The translations against English (`npm run i18n:check`), for the app
 * (`src/i18n/*.ts`) and the stage page (`stage/src/locales/*.ts`):
 *
 * - every key of English, none more, a function where English has one;
 * - every value a function puts in its English text, in its translation too
 *   (functions are called with markers; a count's marker must appear in the
 *   forms that show the number, which `plural` gives as `other` for a marker);
 * - no value left in English: in the five non-Latin-script languages an
 *   untouched English text is an error (names, acronyms and units are
 *   allowed); in the Latin-script ones it is listed as a warning only, since
 *   many words are shared ("Audio", "Port", "Stop").
 *
 * The compiler already refuses a missing key through the `Strings` type; this
 * also catches placeholders and untranslated text, and runs without a build.
 * Exit code 1 on any error.
 */
import {mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {basename, dirname, join, resolve} from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';
import ts from 'typescript';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const NON_LATIN = new Set(['zh', 'ja', 'ko', 'ar', 'he']);

/** Values that are the same in every language: names, acronyms, units, symbols. */
const SAME_EVERYWHERE = new Set([
  'Clone Studio', 'OmniVoice', 'ZONOS3-Mini', 'Kokoro', 'Whisper', 'Parakeet', 'Silero', 'DeepFilterNet 3',
  'Claude', 'Claude Code', 'ChatGPT', 'Codex', 'Gemini', 'SearXNG', 'YouTube', 'MCP', 'API', 'URL',
  'OK', 'CPU', 'GPU', 'Metal', 'CUDA', 'ID', 'JSON', 'HTTP', 'WAV', 'English', 'Français', 'Deutsch',
]);

/** A text that names, measures or codes rather than says. */
const isName = (s) =>
  SAME_EVERYWHERE.has(s.trim()) ||
  // No word of three lowercase letters or more: "MCP", "Qwen3-ASR 0.6B", "× 1.5", "⌥P".
  !/\b[a-z]{3,}\b/.test(s.replace(/\b[A-Z][a-zA-Z0-9]*(?:[-.][A-Za-z0-9]+)*\b/g, '')) ||
  // Code, a URL, a path, a flag, a key's prefix ("sk-ant-…").
  /^(https?:\/\/|\/|--|`|~\/|\.)/.test(s.trim()) ||
  /^\S*[\d_-]\S*$/.test(s.trim());

function compile(files, outDir) {
  for (const f of files) {
    const src = readFileSync(f, 'utf8');
    let js = ts.transpileModule(src, {
      compilerOptions: {module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2022},
    }).outputText;
    // Relative imports point at the compiled copies.
    js = js.replace(/from '(\.{1,2}\/[^']+)'/g, (_, p) => `from './${basename(p)}.mjs'`);
    writeFileSync(join(outDir, `${basename(f, '.ts')}.mjs`), js);
  }
}

const MARK = (i) => `⟦${i}⟧`;

/** A stand-in for any argument: a marker as text, and as any field of an object. */
const markerArg = (i) =>
  new Proxy(
    {},
    {
      get: (_, k) =>
        k === Symbol.toPrimitive || k === 'toString' || k === 'valueOf' ? () => MARK(i) : `${MARK(i)}.${String(k)}`,
    },
  );

const call = (f, args) => {
  try {
    return {ok: true, out: String(f(...args))};
  } catch (e) {
    return {ok: false, out: String(e)};
  }
};

function compare(ref, loc, path, lang, errors, warnings) {
  for (const k of Object.keys(ref)) {
    const p = path ? `${path}.${k}` : k;
    if (!(k in loc)) {
      errors.push(`${lang}: missing ${p}`);
      continue;
    }
    const r = ref[k];
    const l = loc[k];
    if (typeof r === 'function') {
      if (typeof l !== 'function') {
        errors.push(`${lang}: ${p} should be a function`);
        continue;
      }
      const n = Math.max(r.length, l.length, 1);
      // Strings first; then objects (VoiceSpec-like arguments).
      for (const make of [(i) => MARK(i), markerArg]) {
        const args = Array.from({length: n}, (_, i) => make(i));
        const re = call(r, args);
        if (!re.ok) continue;
        const le = call(l, args);
        if (!le.ok) {
          errors.push(`${lang}: ${p} throws (${le.out})`);
          break;
        }
        const wanted = [...new Set(re.out.match(/⟦\d+⟧/g) ?? [])];
        const missing = wanted.filter((m) => !le.out.includes(m));
        if (missing.length) errors.push(`${lang}: ${p} drops ${missing.join(' ')} → ${le.out}`);
        if (le.out === re.out && !isName(re.out.replace(/⟦\d+⟧(\.\w+)?/g, 'X'))) {
          (NON_LATIN.has(lang) ? errors : warnings).push(`${lang}: ${p} is the English text`);
        }
        break;
      }
    } else if (r && typeof r === 'object') {
      if (!l || typeof l !== 'object') errors.push(`${lang}: ${p} should be an object`);
      else compare(r, l, p, lang, errors, warnings);
    } else if (typeof r === 'string') {
      if (typeof l !== 'string') errors.push(`${lang}: ${p} should be text`);
      else if (l === r && r.trim() && !isName(r)) {
        (NON_LATIN.has(lang) ? errors : warnings).push(`${lang}: ${p} is the English text: ${r.slice(0, 60)}`);
      }
    }
  }
  for (const k of Object.keys(loc)) {
    if (!(k in ref)) errors.push(`${lang}: extra ${path ? `${path}.${k}` : k}`);
  }
}

async function checkSet(label, dir, files, exported, errors, warnings) {
  const out = mkdtempSync(join(tmpdir(), 'cs-i18n-'));
  try {
    compile(files, out);
    const load = async (name) => import(pathToFileURL(join(out, `${name}.mjs`)).href);
    const {ref, locales} = await exported(load);
    for (const [lang, loc] of Object.entries(locales)) compare(ref, loc, '', lang, errors, warnings);
    console.log(`${label}: ${Object.keys(locales).length} languages checked against English`);
  } finally {
    rmSync(out, {recursive: true, force: true});
  }
}

const errors = [];
const warnings = [];

// The app.
const appDir = join(root, 'src/i18n');
const appFiles = readdirSync(appDir)
  .filter((f) => f.endsWith('.ts') && f !== 'index.ts')
  .map((f) => join(appDir, f));
await checkSet('app', appDir, appFiles, async (load) => {
  const ref = (await load('en')).en;
  const locales = {};
  for (const f of appFiles) {
    const name = basename(f, '.ts');
    if (['en', 'plural', 'locales'].includes(name)) continue;
    locales[name] = (await load(name))[name];
  }
  return {ref, locales};
}, errors, warnings);

// The stage page: English and French in `i18n.ts`, the others in `locales/`.
const stageLocales = join(root, 'stage/src/locales');
const stageFiles = [
  ...readdirSync(stageLocales).filter((f) => f.endsWith('.ts')).map((f) => join(stageLocales, f)),
  join(root, 'stage/src/plural.ts'),
];
{
  // `i18n.ts` imports the locales and touches `document`: take its two objects only.
  const src = readFileSync(join(root, 'stage/src/i18n.ts'), 'utf8');
  const en = src.slice(src.indexOf('const EN = {'), src.indexOf('export type Strings'));
  const fr = src.slice(src.indexOf('const FR: Strings = {'), src.indexOf('/**', src.indexOf('const FR: Strings = {')));
  const out = mkdtempSync(join(tmpdir(), 'cs-i18n-stage-'));
  try {
    const tmp = join(out, 'stage-ref.ts');
    writeFileSync(tmp, `type Strings = typeof EN;\n${en}\n${fr}\nexport {EN, FR};\n`);
    compile([tmp], out);
    const {EN, FR} = await import(pathToFileURL(join(out, 'stage-ref.mjs')).href);
    await checkSet('stage', stageLocales, stageFiles, async (load) => {
      const locales = {fr: FR};
      for (const f of stageFiles) {
        const name = basename(f, '.ts');
        if (name === 'plural') continue;
        locales[name] = (await load(name))[name.toUpperCase()];
      }
      return {ref: EN, locales};
    }, errors, warnings);
  } finally {
    rmSync(out, {recursive: true, force: true});
  }
}

if (process.argv.includes('--warnings')) for (const w of warnings) console.log(`warning: ${w}`);
else if (warnings.length) console.log(`${warnings.length} Latin-script values equal to English (--warnings to list)`);
for (const e of errors) console.error(`error: ${e}`);
console.log(errors.length ? `${errors.length} error(s)` : 'i18n: OK');
process.exit(errors.length ? 1 : 0);

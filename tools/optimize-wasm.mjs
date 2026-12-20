// Runs wasm-opt on a module and keeps the result only when it downloads
// smaller. Called by tools/build-web.* and tools/build-iron-web.*.
//   node tools/optimize-wasm.mjs <file.wasm>
// wasm-opt comes from WASM_OPT, the PATH or ~/.cache/binaryen-*/bin
// (https://github.com/WebAssembly/binaryen/releases); without it the module
// stays as it is.
//
// What a visitor waits for is the compressed size, and the two disagree: plain
// `-Oz` made the gallery 13% smaller on disk and 2% LARGER in gzip, because
// its inlining breaks the repetition compression lives on. Without that pass
// both shrink (R87-05).
import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, renameSync, rmSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { gzipSync } from 'node:zlib';

const file = process.argv[2];
if (!file) { console.error('usage: node tools/optimize-wasm.mjs <file.wasm>'); process.exit(2); }

function candidates() {
  if (process.env.WASM_OPT) return [process.env.WASM_OPT];
  const name = process.platform === 'win32' ? 'wasm-opt.exe' : 'wasm-opt';
  const cache = join(homedir(), '.cache');
  const local = existsSync(cache)
    ? readdirSync(cache).filter((d) => d.startsWith('binaryen-')).sort().reverse().map((d) => join(cache, d, 'bin', name)).filter(existsSync)
    : [];
  return ['wasm-opt', ...local];
}
const tool = candidates().find((path) => spawnSync(path, ['--version']).status === 0);
if (!tool) {
  if (process.env.WASM_OPT) { console.error(`WASM_OPT does not run: ${process.env.WASM_OPT}`); process.exit(1); }
  console.log('wasm-opt not found: the module stays as it is (optional).');
  process.exit(0);
}

const size = (path) => { const bytes = readFileSync(path); return { raw: bytes.length, gzip: gzipSync(bytes, { level: 6 }).length }; };
const output = `${file}.opt`;
const run = spawnSync(tool, [
  '-Oz', '--skip-pass=inlining-optimizing',
  '--enable-bulk-memory', '--enable-reference-types', '--enable-sign-ext',
  '--enable-mutable-globals', '--enable-nontrapping-float-to-int', '--enable-multivalue',
  '-o', output, file,
], { stdio: 'inherit' });
if (run.status !== 0) { rmSync(output, { force: true }); console.error('wasm-opt failed.'); process.exit(1); }
const before = size(file), after = size(output);
const kept = after.gzip < before.gzip;
if (kept) renameSync(output, file); else rmSync(output);
console.log(`wasm-opt: raw ${before.raw} -> ${after.raw}, gzip ${before.gzip} -> ${after.gzip}${kept ? '' : ' (not smaller to download: discarded)'}`);

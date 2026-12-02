#!/usr/bin/env node
// Searches the local index of "The Rust Programming Language".
//
//   node tools/rust-book-index/search.mjs "query" [-k 8]
//
// Ranking: 0.5 * cosine similarity (TF-IDF, L2-normalized vectors)
//        + 0.5 * BM25 score divided by the best BM25 score of the query.
// Results are de-duplicated per section (best-scoring chunk of each section).

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { tokenize, K1, B } from './lib.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const INDEX = path.join(HERE, '..', '..', 'docs', 'referencia', 'rust-book', 'index.json');

const args = process.argv.slice(2);
let k = 8;
const kIdx = args.findIndex((a) => a === '-k' || a === '--k');
if (kIdx >= 0) {
  k = Number(args[kIdx + 1]);
  args.splice(kIdx, 2);
}
const query = args.join(' ').trim();
if (!query || !Number.isFinite(k) || k < 1) {
  console.error('uso: node tools/rust-book-index/search.mjs "consulta" [-k 8]');
  process.exit(2);
}

if (!fs.existsSync(INDEX)) {
  console.error(`indice nao encontrado: ${INDEX}\nrode: node tools/rust-book-index/build.mjs`);
  process.exit(1);
}

const idx = JSON.parse(fs.readFileSync(INDEX, 'utf8'));
const { vocab, df, idf, chunks, meta } = idx;
const N = meta.chunks;
const termId = new Map(vocab.map((t, i) => [t, i]));

// Query vector: (1 + ln tf) * idf, L2-normalized, over known terms only.
const qtf = new Map();
for (const t of tokenize(query)) {
  if (termId.has(t)) qtf.set(termId.get(t), (qtf.get(termId.get(t)) || 0) + 1);
}
if (qtf.size === 0) {
  console.log(`Nenhum termo da consulta existe no indice: "${query}"`);
  process.exit(0);
}
const qw = new Map();
let qnorm = 0;
for (const [id, f] of qtf) {
  const w = (1 + Math.log(f)) * idf[id];
  qw.set(id, w);
  qnorm += w * w;
}
qnorm = Math.sqrt(qnorm) || 1;
for (const [id, w] of qw) qw.set(id, w / qnorm);

// BM25 IDF per query term.
const bm25Idf = new Map();
for (const id of qtf.keys()) {
  bm25Idf.set(id, Math.log((N - df[id] + 0.5) / (df[id] + 0.5) + 1));
}

const scored = [];
let maxBm25 = 0;
for (const c of chunks) {
  let cos = 0;
  for (const [id, w] of c.v) {
    const q = qw.get(id);
    if (q !== undefined) cos += q * w;
  }
  let bm = 0;
  if (cos > 0 || c.tf.length) {
    const tfMap = new Map(c.tf);
    for (const id of qtf.keys()) {
      const f = tfMap.get(id);
      if (!f) continue;
      const denom = f + K1 * (1 - B + (B * c.len) / meta.avgdl);
      bm += bm25Idf.get(id) * ((f * (K1 + 1)) / denom);
    }
  }
  if (bm > maxBm25) maxBm25 = bm;
  if (cos > 0 || bm > 0) scored.push({ c, cos, bm });
}

for (const s of scored) s.score = 0.5 * s.cos + 0.5 * (maxBm25 ? s.bm / maxBm25 : 0);
scored.sort((a, b) => b.score - a.score);

// One result per section.
const seen = new Set();
const results = [];
for (const s of scored) {
  const key = `${s.c.pageId}#${s.c.anchor}`;
  if (seen.has(key)) continue;
  seen.add(key);
  results.push(s);
  if (results.length >= k) break;
}

// Snippet around the first query word found in the chunk text.
const words = query
  .toLowerCase()
  .split(/\s+/)
  .map((w) => w.replace(/[^a-z0-9_]/g, ''))
  .filter((w) => w.length > 2);
function snippet(text) {
  const flat = text.replace(/\s+/g, ' ');
  const lower = flat.toLowerCase();
  let pos = -1;
  for (const w of words) {
    const p = lower.indexOf(w);
    if (p >= 0 && (pos < 0 || p < pos)) pos = p;
  }
  const start = Math.max(0, (pos < 0 ? 0 : pos) - 50);
  const s = flat.slice(start, start + 140).trim();
  return (start > 0 ? '... ' : '') + s + (start + 140 < flat.length ? ' ...' : '');
}

console.log(`Consulta: "${query}"  (${results.length} resultado(s) de ${scored.length} trecho(s) pontuado(s))`);
results.forEach((r, i) => {
  console.log('');
  console.log(
    `[${i + 1}] score ${r.score.toFixed(3)} (cos ${r.cos.toFixed(3)}, bm25 ${maxBm25 ? (r.bm / maxBm25).toFixed(3) : '0.000'})`,
  );
  console.log(`    pagina: ${r.c.page}`);
  console.log(`    secao:  ${r.c.section}`);
  console.log(`    url:    ${r.c.url}`);
  console.log(`    trecho: ${snippet(r.c.text)}`);
});

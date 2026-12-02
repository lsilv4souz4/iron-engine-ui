#!/usr/bin/env node
// Builds the local searchable index of "The Rust Programming Language" book.
//
//   node tools/rust-book-index/build.mjs            # build from tools/rust-book-index/source/
//   node tools/rust-book-index/build.mjs --fetch    # re-download print.html and SUMMARY.md first
//
// Outputs (in the local `rust-book` reference folder):
//   pages/<page-id>.md   full text of each book page, with section anchors and URLs
//   index.json           chunks (~400 words, 60 overlap) with TF-IDF vectors and BM25 stats
//   coverage.json        result of the TOC-vs-pages coverage check
//
// Exits with status 1 when the coverage check fails.

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { tokenize, K1, B } from './lib.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO = path.resolve(HERE, '..', '..');
const SRC = path.join(HERE, 'source');
const OUT = path.join(REPO, 'docs', 'referencia', 'rust-book');
const PAGES_OUT = path.join(OUT, 'pages');

const BOOK_URL = 'https://doc.rust-lang.org/stable/book/';
const PRINT_URL = BOOK_URL + 'print.html';
const TOC_SOURCE_URL = 'https://raw.githubusercontent.com/rust-lang/book/main/src/SUMMARY.md';
const FETCHED = '2026-10-24';
const CHUNK_WORDS = 400;
const CHUNK_OVERLAP = 60;
const MIN_PAGE_WORDS = 5;

// ---------- helpers ----------

const NAMED = {
  amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ',
  ndash: '–', mdash: '—', lsquo: '‘', rsquo: '’', ldquo: '“', rdquo: '”',
  hellip: '…', copy: '©', times: '×', rarr: '→', larr: '←',
};

function decode(s) {
  return s.replace(/&(#x[0-9a-fA-F]+|#\d+|[a-zA-Z]+);/g, (m, e) => {
    if (e[0] === '#') {
      const n = e[1] === 'x' || e[1] === 'X' ? parseInt(e.slice(2), 16) : parseInt(e.slice(1), 10);
      return String.fromCodePoint(n);
    }
    return NAMED[e] ?? m;
  });
}

const stripTags = (s) => s.replace(/<[^>]*>/g, '');
const plain = (s) => decode(stripTags(s)).replace(/\s+/g, ' ').trim();
const norm = (s) => s.toLowerCase().replace(/[^a-z0-9]+/g, '');

// Convert an HTML fragment of the book into markdown-ish text.
// Code blocks are kept verbatim and fenced with their language.
function htmlToMd(html) {
  const store = [];
  const hold = (text) => {
    store.push(text);
    return `${store.length - 1}`;
  };
  let s = html;
  // Drop chrome and non-text elements.
  s = s.replace(/<(script|style|svg|button|nav|select|input)\b[\s\S]*?<\/\1>/gi, '');
  s = s.replace(/<(input|img|br|hr)\b[^>]*\/?>/gi, (m) => (/<br/i.test(m) ? '\n' : ''));
  // Heading anchor links (<a class="header">) keep their text only.
  s = s.replace(/<a [^>]*class="header"[^>]*>([\s\S]*?)<\/a>/g, '$1');
  // Code blocks: verbatim, fenced, protected from further processing.
  s = s.replace(/<pre[^>]*>\s*<code([^>]*)>([\s\S]*?)<\/code>\s*<\/pre>/g, (m, attrs, code) => {
    const lang = (attrs.match(/language-([\w-]+)/) || [])[1] || '';
    const body = decode(stripTags(code)).replace(/\n+$/, '');
    return hold(`\n\n\`\`\`${lang}\n${body}\n\`\`\`\n\n`);
  });
  s = s.replace(/<pre[^>]*>([\s\S]*?)<\/pre>/g, (m, code) =>
    hold(`\n\n\`\`\`\n${decode(stripTags(code)).replace(/\n+$/, '')}\n\`\`\`\n\n`));
  // Inline code.
  s = s.replace(/<code[^>]*>([\s\S]*?)<\/code>/g, (m, c) =>
    hold('`' + decode(stripTags(c)).replace(/\s+/g, ' ').trim() + '`'));
  // Images keep their alt text as a marker.
  s = s.replace(/<img[^>]*alt="([^"]*)"[^>]*>/g, (m, a) => ` [imagem: ${decode(a)}] `);
  s = s.replace(/<img[^>]*>/g, ' ');
  // Collapse source whitespace, then add structure.
  s = s.replace(/\s+/g, ' ');
  s = s.replace(/<li[^>]*>/g, '\n- ');
  s = s.replace(/<t[dh][^>]*>/g, ' ').replace(/<\/t[dh]>/g, ' |');
  s = s.replace(/<br\s*\/?>/g, '\n');
  s = s.replace(/<\/(p|div|ul|ol|blockquote|li|table|tr|thead|tbody|dt|dd|h[1-6])>/g, '\n');
  s = s.replace(/<(p|div|ul|ol|blockquote|table|tr|h[1-6])\b[^>]*>/g, '\n');
  s = stripTags(s);
  s = decode(s);
  // Restore protected blocks.
  s = s.replace(/(\d+)/g, (m, i) => store[Number(i)]);
  // Tidy lines.
  s = s
    .split('\n')
    .map((l) => l.replace(/[ \t]+/g, ' ').trimEnd())
    .join('\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
  return s;
}

// ---------- 1. fetch (optional) ----------

async function download(url, file) {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`HTTP ${res.status} for ${url}`);
  fs.writeFileSync(file, Buffer.from(await res.arrayBuffer()));
  console.log(`fetched ${url} -> ${path.relative(REPO, file)}`);
}

if (process.argv.includes('--fetch')) {
  fs.mkdirSync(SRC, { recursive: true });
  await download(PRINT_URL, path.join(SRC, 'print.html'));
  await download(TOC_SOURCE_URL, path.join(SRC, 'SUMMARY.md'));
}

// ---------- 2. parse TOC and book ----------

const summary = fs.readFileSync(path.join(SRC, 'SUMMARY.md'), 'utf8');
const toc = [];
for (const line of summary.split('\n')) {
  const m = line.match(/\[([^\]]+)\]\(([^)\s]+?\.md)\)/);
  if (!m) continue;
  const file = m[2];
  const id = file.replace(/\.md$/, '');
  const url = id === 'title-page' ? BOOK_URL : BOOK_URL + id + '.html';
  toc.push({ title: m[1].trim(), file, id, url });
}

const printHtml = fs.readFileSync(path.join(SRC, 'print.html'), 'utf8');
const mainMatch = printHtml.match(/<main>([\s\S]*?)<\/main>/);
if (!mainMatch) throw new Error('print.html: <main> not found');
const main = mainMatch[1];

const h1s = [];
for (const m of main.matchAll(/<h1 id="([^"]*)"[^>]*>([\s\S]*?)<\/h1>/g)) {
  h1s.push({ id: m[1], title: plain(m[2]), index: m.index });
}

// Map each TOC entry to its <h1> in print.html, in book order.
const mapped = [];
let cursor = 0;
for (const entry of toc) {
  const want = norm(entry.title);
  let j = -1;
  for (let k = cursor; k < h1s.length; k++) {
    if (norm(h1s[k].title) === want) {
      j = k;
      break;
    }
  }
  if (j < 0) {
    mapped.push({ ...entry, h1: null });
  } else {
    cursor = j + 1;
    mapped.push({ ...entry, h1: j });
  }
}

// Each page spans from its <h1> to the next mapped page's <h1>.
const starts = mapped.filter((p) => p.h1 !== null);
for (let i = 0; i < starts.length; i++) {
  const page = starts[i];
  const startIdx = h1s[page.h1].index;
  const endIdx = i + 1 < starts.length ? h1s[starts[i + 1].h1].index : main.length;
  page.html = main.slice(startIdx, endIdx);
}

// Split a page into sections on h2/h3 headings.
function splitSections(page) {
  const html = page.html.replace(/<h1[^>]*>[\s\S]*?<\/h1>/, '');
  const heads = [...html.matchAll(/<h([23]) id="([^"]*)"[^>]*>([\s\S]*?)<\/h\1>/g)];
  const sections = [];
  const firstEnd = heads.length ? heads[0].index : html.length;
  sections.push({ anchor: page.id, title: page.title, body: html.slice(0, firstEnd) });
  heads.forEach((h, i) => {
    const bodyStart = h.index + h[0].length;
    const bodyEnd = i + 1 < heads.length ? heads[i + 1].index : html.length;
    sections.push({ anchor: h[2], title: plain(h[3]), body: html.slice(bodyStart, bodyEnd) });
  });
  return sections.map((s) => ({ ...s, text: htmlToMd(s.body) }));
}

// ---------- 3. write per-page markdown and chunk ----------

fs.rmSync(OUT, { recursive: true, force: true });
fs.mkdirSync(PAGES_OUT, { recursive: true });

const pagesMeta = [];
const sectionsAll = [];

for (const page of mapped) {
  if (page.h1 === null) {
    pagesMeta.push({ id: page.id, title: page.title, url: page.url, found: false, words: 0, sections: 0 });
    continue;
  }
  const sections = splitSections(page).filter((s) => s.text.length > 0 || s.title);
  const lines = [`# ${page.title}`, '', `Fonte: ${page.url}`, ''];
  for (const s of sections) {
    const url = s.anchor === page.id ? page.url : `${page.url}#${s.anchor}`;
    if (s.anchor !== page.id) {
      lines.push(`## ${s.title}`, `URL: ${url}`, '', s.text, '');
    } else if (s.text) {
      lines.push(s.text, '');
    }
    sectionsAll.push({ page, section: s, url, text: s.text });
  }
  const md = lines.join('\n').replace(/\n{3,}/g, '\n\n') + '\n';
  fs.writeFileSync(path.join(PAGES_OUT, `${page.id}.md`), md, 'utf8');
  const words = (md.match(/\S+/g) || []).length;
  pagesMeta.push({ id: page.id, title: page.title, url: page.url, found: true, words, sections: sections.length });
}

// Chunk sections into ~400-word windows with 60-word overlap.
const rawChunks = [];
for (const { page, section, url, text } of sectionsAll) {
  const body = section.anchor === page.id ? text : `${section.title}\n${text}`;
  if (!body.trim()) continue;
  const spans = [...body.matchAll(/\S+/g)];
  const n = spans.length;
  const step = CHUNK_WORDS - CHUNK_OVERLAP;
  for (let start = 0, k = 0; start < n; start += step, k++) {
    const end = Math.min(start + CHUNK_WORDS, n);
    const first = spans[start].index;
    const last = spans[end - 1].index + spans[end - 1][0].length;
    rawChunks.push({
      pageId: page.id,
      page: page.title,
      section: section.title,
      anchor: section.anchor,
      url: section.anchor === page.id ? page.url : `${page.url}#${section.anchor}`,
      words: end - start,
      text: body.slice(first, last),
      tokenSource: `${section.title} ${body.slice(first, last)}`,
      k,
    });
    if (end >= n) break;
  }
}

// ---------- 4. TF-IDF and BM25 stats ----------

const N = rawChunks.length;
const termFreqs = rawChunks.map((c) => {
  const tf = new Map();
  const toks = tokenize(c.tokenSource);
  for (const t of toks) tf.set(t, (tf.get(t) || 0) + 1);
  c.len = toks.length;
  return tf;
});
const df = new Map();
for (const tf of termFreqs) for (const t of tf.keys()) df.set(t, (df.get(t) || 0) + 1);

const vocab = [...df.keys()].sort();
const termId = new Map(vocab.map((t, i) => [t, i]));
const dfArr = vocab.map((t) => df.get(t));
const idfArr = vocab.map((t) => Math.round((Math.log((N + 1) / (df.get(t) + 1)) + 1) * 1e5) / 1e5);
const avgdl = rawChunks.reduce((a, c) => a + c.len, 0) / Math.max(N, 1);

const chunks = rawChunks.map((c, i) => {
  const tf = termFreqs[i];
  const raw = [];
  let norm2 = 0;
  for (const [t, f] of tf) {
    const id = termId.get(t);
    const w = (1 + Math.log(f)) * idfArr[id];
    raw.push([id, w]);
    norm2 += w * w;
  }
  const nrm = Math.sqrt(norm2) || 1;
  const v = raw.map(([id, w]) => [id, Math.round((w / nrm) * 1e5) / 1e5]).sort((a, b) => a[0] - b[0]);
  const tfPairs = [...tf].map(([t, f]) => [termId.get(t), f]).sort((a, b) => a[0] - b[0]);
  return {
    id: `c${String(i).padStart(4, '0')}`,
    page: c.page,
    pageId: c.pageId,
    section: c.section,
    anchor: c.anchor,
    url: c.url,
    words: c.words,
    len: c.len,
    text: c.text,
    v,
    tf: tfPairs,
  };
});

// ---------- 5. coverage check ----------

const failures = [];
const pageReports = [];
for (const p of pagesMeta) {
  const chunkCount = chunks.filter((c) => c.pageId === p.id).length;
  const report = { id: p.id, title: p.title, found: p.found, words: p.words, sections: p.sections, chunks: chunkCount };
  pageReports.push(report);
  if (!p.found) failures.push(`missing page in print.html: ${p.id} (${p.title})`);
  else if (p.words < MIN_PAGE_WORDS) failures.push(`empty page: ${p.id}`);
  else if (chunkCount === 0) failures.push(`no chunks for page: ${p.id}`);
  if (p.found && !fs.existsSync(path.join(PAGES_OUT, `${p.id}.md`))) failures.push(`page file not written: ${p.id}`);
}
// Every <h1> in print.html should belong to a TOC page or be a known part heading.
const usedH1 = new Set(mapped.filter((p) => p.h1 !== null).map((p) => p.h1));
const unmappedH1 = h1s.filter((_, i) => !usedH1.has(i)).map((h) => h.title);

const coverage = {
  tocEntries: toc.length,
  pagesFound: pagesMeta.filter((p) => p.found).length,
  pagesMissing: pagesMeta.filter((p) => !p.found).map((p) => p.id),
  pagesEmpty: pagesMeta.filter((p) => p.found && p.words < MIN_PAGE_WORDS).map((p) => p.id),
  unmappedH1,
  pages: pageReports,
  result: failures.length === 0 ? 'PASS' : 'FAIL',
  failures,
};
fs.writeFileSync(path.join(OUT, 'coverage.json'), JSON.stringify(coverage, null, 2) + '\n', 'utf8');

// ---------- 6. write index ----------

const index = {
  meta: {
    title: 'The Rust Programming Language (livro oficial) - indice local',
    source: BOOK_URL,
    printSource: PRINT_URL,
    tocSource: TOC_SOURCE_URL,
    license: 'MIT OR Apache-2.0',
    fetched: FETCHED,
    builtBy: 'tools/rust-book-index/build.mjs',
    pages: pagesMeta.length,
    chunks: N,
    vocab: vocab.length,
    avgdl: Math.round(avgdl * 100) / 100,
    k1: K1,
    b: B,
    chunkWords: CHUNK_WORDS,
    chunkOverlap: CHUNK_OVERLAP,
    scoring: 'score = 0.5 * cosine(TF-IDF) + 0.5 * BM25 / max BM25',
  },
  pages: pagesMeta.map(({ id, title, url, words }) => ({ id, title, url, words })),
  vocab,
  df: dfArr,
  idf: idfArr,
  chunks,
};
const json = JSON.stringify(index);
const MAX_BYTES = 25 * 1024 * 1024;
if (json.length > MAX_BYTES) throw new Error(`index.json is ${json.length} bytes; sharding required`);
fs.writeFileSync(path.join(OUT, 'index.json'), json, 'utf8');

// ---------- report ----------

console.log(`TOC entries:      ${toc.length}`);
console.log(`pages found:      ${coverage.pagesFound}`);
console.log(`pages missing:    ${coverage.pagesMissing.length}`);
console.log(`pages empty:      ${coverage.pagesEmpty.length}`);
console.log(`print.html h1s:   ${h1s.length} (unmapped: ${unmappedH1.length})`);
console.log(`chunks:           ${N}`);
console.log(`vocabulary:       ${vocab.length}`);
console.log(`index.json:       ${(Buffer.byteLength(json) / 1024 / 1024).toFixed(2)} MB`);
console.log(`coverage check:   ${coverage.result}`);
for (const f of failures) console.log(`  FAIL: ${f}`);
if (failures.length) process.exit(1);

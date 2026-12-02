// Shared tokenizer and scoring helpers for build.mjs and search.mjs.
// No external dependencies.

// Common English function words. They are dropped only from plain words;
// Rust identifiers, operators and generic/path forms are always kept.
const STOP = new Set([
  'a', 'an', 'the', 'and', 'or', 'of', 'to', 'in', 'is', 'it', 'be', 'for', 'on',
  'with', 'as', 'at', 'by', 'this', 'that', 'from', 'are', 'was', 'were', 'which',
  'when', 'where', 'what', 'how', 'you', 'your', 'we', 'our', 'i', 'can', 'will',
  'do', 'not', 'but', 'if', 'then', 'else', 'so', 'there', 'their', 'they', 'he',
  'she', 'its', 'into', 'than', 'also', 'may', 'such', 'each', 'any', 'all', 'one',
  'more', 'most', 'here', 'these', 'those', 'has', 'have', 'had', 'been', 'being',
  'no', 'yes', 'just', 'only', 'out', 'up', 'about', 'over', 'under', 'again',
  'some', 'while', 'because', 'since', 'until', 'after', 'before', 'between',
  'through', 'they', 'them', 'us', 'my', 'me', 'his', 'her', 'who', 'whom',
]);

// Generic argument list with up to two nesting levels: Rc<RefCell<T>>, Result<T, E>.
const GEN = '<(?:[^<>\\n]|<(?:[^<>\\n]|<[^<>\\n]*>)*>)*>';
const IDENT = '[A-Za-z_][A-Za-z0-9_]*';

const TOKEN_RE = new RegExp(
  [
    `${IDENT}${GEN}`,                 // Rc<RefCell<T>>, Box<dyn Error>
    `'[A-Za-z_][A-Za-z0-9_]*`,        // lifetimes: 'a, 'static
    `&mut\\b`,                        // &mut
    `${IDENT}(?:::${IDENT})+`,        // paths: std::thread::spawn
    `${IDENT}!`,                      // macros: println!
    `\\?`,                            // the ? operator
    `\\d+(?:\\.\\d+)?`,               // numbers
    IDENT,                            // plain words and identifiers
  ].join('|'),
  'g',
);

export function tokenize(text) {
  const out = [];
  for (const m of text.matchAll(TOKEN_RE)) {
    const t = m[0];
    if (t.includes('<')) {
      out.push(t.replace(/\s+/g, '').toLowerCase());
      for (const part of t.split(/[<>,\s()]+/)) {
        const p = part.toLowerCase();
        if (p && !/^\d/.test(p) && !STOP.has(p)) out.push(p);
      }
    } else if (t.includes('::')) {
      out.push(t.toLowerCase());
      for (const seg of t.split('::')) {
        const p = seg.toLowerCase();
        if (p && !STOP.has(p)) out.push(p);
      }
    } else if (t[0] === "'" || t.startsWith('&') || t.endsWith('!') || t === '?') {
      out.push(t.toLowerCase());
    } else {
      const w = t.toLowerCase();
      if (!STOP.has(w)) out.push(w);
    }
  }
  return out;
}

// BM25 parameters.
export const K1 = 1.2;
export const B = 0.75;

//! # Text differences
//!
//! An in-house implementation of the differences between two texts, with no
//! third-party crate:
//!
//! - [`diff`]: Myers' O(ND) algorithm in linear space (the "middle snake"
//!   divide and conquer), over any slice of hashable items. It returns
//!   [`DiffOp`]s in order: runs of [`DiffKind::Equal`] items and, between
//!   them, one change block made of a [`DiffKind::Delete`] followed by a
//!   [`DiffKind::Insert`] (either may be missing). The script is minimal
//!   within a work budget; past it, it stays correct but may be less than
//!   minimal, so huge and very different inputs stay fast (see [`diff`]).
//! - [`diff_lines`]: the line diff of two texts, as [`DiffLine`]s with the
//!   line numbers of both versions. Replaced lines (a deleted line paired with
//!   the inserted line at the same position of its change block) carry word
//!   [`DiffSpan`]s from [`diff_words`], for the intra-line highlight.
//! - [`parse_unified_patch`]: reads a unified patch (`git diff`, `diff -u`)
//!   with one or more files, into [`PatchFile`]s and [`PatchHunk`]s whose
//!   lines are the same [`DiffLine`]s.
//!
//! ```
//! use iron_engine_core::text::diff::{diff_lines, DiffKind};
//!
//! let lines = diff_lines("one\ntwo\nthree\n", "one\n2\nthree\n");
//! let kinds: Vec<DiffKind> = lines.iter().map(|l| l.kind).collect();
//! assert_eq!(
//!     kinds,
//!     [DiffKind::Equal, DiffKind::Delete, DiffKind::Insert, DiffKind::Equal]
//! );
//! assert_eq!(lines[1].old_no, Some(2));
//! assert_eq!(lines[2].new_no, Some(2));
//! ```

use std::collections::HashMap;
use std::hash::Hash;
use std::ops::Range;

/// What happened to an item (a line or a word) between the two versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiffKind {
    /// Present in both versions.
    Equal,
    /// Only in the new version.
    Insert,
    /// Only in the old version.
    Delete,
}

/// One run of the edit script returned by [`diff`].
///
/// `old` and `new` are index ranges into the two inputs. An `Insert` has an
/// empty `old` range at the position where it goes; a `Delete` has an empty
/// `new` range. For `Equal` both ranges have the same length.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffOp {
    /// Kind of the run.
    pub kind: DiffKind,
    /// Range in the old input.
    pub old: Range<usize>,
    /// Range in the new input.
    pub new: Range<usize>,
}

/// A stretch of a line's text, in bytes, and whether it changed. The spans
/// of a line cover it whole and in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffSpan {
    /// Byte range of the stretch within [`DiffLine::text`].
    pub range: Range<usize>,
    /// The stretch differs from the paired line (drawn stronger).
    pub changed: bool,
}

/// One line of a line diff or of a patch hunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    /// Equal (context), inserted or deleted.
    pub kind: DiffKind,
    /// 1-based line number in the old version (`None` for an insert).
    pub old_no: Option<usize>,
    /// 1-based line number in the new version (`None` for a delete).
    pub new_no: Option<usize>,
    /// Text of the line, without the line break.
    pub text: String,
    /// Word spans when this line replaces (or is replaced by) a paired line;
    /// empty when there is no intra-line detail.
    pub spans: Vec<DiffSpan>,
}

impl DiffLine {
    /// Whether the line is an insert or a delete.
    pub fn is_change(&self) -> bool {
        self.kind != DiffKind::Equal
    }
}

/// Splits `text` into lines: `\n` and `\r\n` end a line, and a final line
/// break does not start an empty last line. An empty text has no lines.
pub fn split_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let body = text.strip_suffix('\n').unwrap_or(text);
    body.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

/// Builds the ordered edit script, merging neighbours of the same kind and
/// grouping each change block as one delete followed by one insert.
#[derive(Default)]
struct Script {
    ops: Vec<DiffOp>,
    /// Pending change block: old range and new range.
    change: Option<(Range<usize>, Range<usize>)>,
}

impl Script {
    fn equal(&mut self, old: usize, new: usize, len: usize) {
        if len == 0 {
            return;
        }
        self.flush();
        if let Some(last) = self.ops.last_mut() {
            if last.kind == DiffKind::Equal && last.old.end == old && last.new.end == new {
                last.old.end += len;
                last.new.end += len;
                return;
            }
        }
        self.ops.push(DiffOp {
            kind: DiffKind::Equal,
            old: old..old + len,
            new: new..new + len,
        });
    }

    fn change(&mut self, old: Range<usize>, new: Range<usize>) {
        if old.is_empty() && new.is_empty() {
            return;
        }
        self.change = Some(match self.change.take() {
            Some((o, n)) => (o.start..old.end.max(o.end), n.start..new.end.max(n.end)),
            None => (old, new),
        });
    }

    fn flush(&mut self) {
        if let Some((old, new)) = self.change.take() {
            if !old.is_empty() {
                self.ops.push(DiffOp {
                    kind: DiffKind::Delete,
                    old: old.clone(),
                    new: new.start..new.start,
                });
            }
            if !new.is_empty() {
                self.ops.push(DiffOp {
                    kind: DiffKind::Insert,
                    old: old.end..old.end,
                    new,
                });
            }
        }
    }

    fn finish(mut self) -> Vec<DiffOp> {
        self.flush();
        self.ops
    }
}

/// Longest edit distance (`D` in Myers' terms) that one middle-snake search
/// explores before its stretch falls back to anchors (see [`diff`]). A
/// search costs about `D²` steps, so this caps one search near a million.
const MAX_SNAKE_COST: usize = 1024;

/// Work budget of one [`diff`] call: diagonal steps, snake items and items
/// hashed for anchors. About 10 ms of work on a desktop CPU.
const WORK_BUDGET: usize = 1 << 23;

/// Myers' algorithm (linear space) over two slices: an edit script that
/// turns `old` into `new`, as ordered [`DiffOp`]s (see the module).
///
/// # Cost and minimality
///
/// The script is the shortest one (its equal items are a longest common
/// subsequence) whenever the work fits a fixed budget: every stretch whose
/// edit distance is at most 1024 items, within a total of a few million
/// steps. That covers any edit of everyday size, even in very long inputs.
///
/// Past the budget the result stays correct (applying it to `old` always
/// gives `new`) but may be less than minimal, so the cost stays near
/// linear instead of quadratic:
///
/// 1. a stretch whose search is too costly is split at its *unique
///    anchors*: items that occur exactly once in each side of the stretch,
///    kept in the longest order both sides agree on, which then match;
/// 2. a stretch with no anchors, or met after the budget ran out, becomes
///    one replaced block (a delete followed by an insert), after its common
///    prefix and suffix are matched.
///
/// Two texts of 100 000 lines, every line different, take a few
/// milliseconds instead of tens of seconds.
pub fn diff<T: Eq + Hash>(old: &[T], new: &[T]) -> Vec<DiffOp> {
    diff_with_limits(old, new, MAX_SNAKE_COST, WORK_BUDGET)
}

/// [`diff`] with its limits as parameters (the tests use tiny ones to reach
/// the fallbacks with small inputs).
fn diff_with_limits<T: Eq + Hash>(
    old: &[T],
    new: &[T],
    max_cost: usize,
    budget: usize,
) -> Vec<DiffOp> {
    let mut script = Script::default();
    let reach = ((old.len() + new.len()) / 2 + 3).min(max_cost + 3);
    let size = 2 * reach + 1;
    let mut search = Search {
        vf: vec![0; size],
        vb: vec![0; size],
        max_cost,
        budget,
    };
    // An explicit stack instead of recursion: the anchor fallback can split
    // a stretch into many pieces, and the depth must not grow with them.
    let mut tasks = vec![Task::Solve(0..old.len(), 0..new.len())];
    while let Some(task) = tasks.pop() {
        match task {
            Task::Equal {
                old: o,
                new: n,
                len,
            } => script.equal(o, n, len),
            Task::Solve(a, b) => solve(old, new, a, b, &mut search, &mut tasks, &mut script),
        }
    }
    script.finish()
}

/// Pending work of [`diff_with_limits`], popped in input order.
enum Task {
    /// Diff these ranges of the old and the new input.
    Solve(Range<usize>, Range<usize>),
    /// Emit an equal run.
    Equal { old: usize, new: usize, len: usize },
}

/// Myers' search vectors and what is left of the limits.
struct Search {
    vf: Vec<isize>,
    vb: Vec<isize>,
    max_cost: usize,
    budget: usize,
}

fn common_prefix<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| x == y).count()
}

fn common_suffix<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    a.iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count()
}

/// One stretch of the divide and conquer: the ranges `ar` of `old` and `br`
/// of `new`. Emits the common prefix now and queues the rest in order.
fn solve<T: Eq + Hash>(
    old: &[T],
    new: &[T],
    ar: Range<usize>,
    br: Range<usize>,
    search: &mut Search,
    tasks: &mut Vec<Task>,
    out: &mut Script,
) {
    let a = old.get(ar.clone()).unwrap_or(&[]);
    let b = new.get(br.clone()).unwrap_or(&[]);
    let prefix = common_prefix(a, b);
    out.equal(ar.start, br.start, prefix);
    let (a, b) = (
        a.get(prefix..).unwrap_or(&[]),
        b.get(prefix..).unwrap_or(&[]),
    );
    let (ao, bo) = (ar.start + prefix, br.start + prefix);
    let suffix = common_suffix(a, b);
    let (a, b) = (
        a.get(..a.len() - suffix).unwrap_or(&[]),
        b.get(..b.len() - suffix).unwrap_or(&[]),
    );
    // Popped after everything queued below.
    tasks.push(Task::Equal {
        old: ao + a.len(),
        new: bo + b.len(),
        len: suffix,
    });
    if a.is_empty() || b.is_empty() {
        out.change(ao..ao + a.len(), bo..bo + b.len());
        return;
    }
    let split = middle_snake(a, b, search).filter(|&(x, y)| {
        x <= a.len() && y <= b.len() && (x, y) != (0, 0) && (x, y) != (a.len(), b.len())
    });
    if let Some((x, y)) = split {
        tasks.push(Task::Solve(ao + x..ao + a.len(), bo + y..bo + b.len()));
        tasks.push(Task::Solve(ao..ao + x, bo..bo + y));
        return;
    }
    // Over the cost limit (or the budget): split at the unique anchors.
    let anchors = if search.budget > 0 {
        unique_anchors(a, b, &mut search.budget)
    } else {
        Vec::new()
    };
    if anchors.is_empty() {
        out.change(ao..ao + a.len(), bo..bo + b.len());
        return;
    }
    let mut end = (a.len(), b.len());
    for &(x, y) in anchors.iter().rev() {
        tasks.push(Task::Solve(ao + x + 1..ao + end.0, bo + y + 1..bo + end.1));
        tasks.push(Task::Equal {
            old: ao + x,
            new: bo + y,
            len: 1,
        });
        end = (x, y);
    }
    tasks.push(Task::Solve(ao..ao + end.0, bo..bo + end.1));
}

/// Occurrences of one item in the two sides of a stretch.
#[derive(Default)]
struct Seen {
    in_a: usize,
    in_b: usize,
    at_b: usize,
}

/// The unique anchors of `a` and `b` (see [`diff`]): pairs `(i, j)` with
/// `a[i] == b[j]`, the item occurring once in each side, increasing in both
/// coordinates and as many as possible. Charges its hashing to `budget`.
fn unique_anchors<T: Eq + Hash>(a: &[T], b: &[T], budget: &mut usize) -> Vec<(usize, usize)> {
    *budget = budget.saturating_sub(a.len() + b.len());
    let mut seen: HashMap<&T, Seen> = HashMap::with_capacity(a.len());
    for item in a {
        seen.entry(item).or_default().in_a += 1;
    }
    for (j, item) in b.iter().enumerate() {
        if let Some(s) = seen.get_mut(item) {
            s.in_b += 1;
            s.at_b = j;
        }
    }
    let pairs: Vec<(usize, usize)> = a
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            seen.get(item)
                .filter(|s| s.in_a == 1 && s.in_b == 1)
                .map(|s| (i, s.at_b))
        })
        .collect();
    longest_increasing(&pairs)
}

/// The longest run of `pairs` (already increasing in the first coordinate)
/// that also increases in the second, in O(k log k).
fn longest_increasing(pairs: &[(usize, usize)]) -> Vec<(usize, usize)> {
    // tails[k]: index of the pair ending the lowest run of length k + 1.
    let mut tails: Vec<usize> = Vec::new();
    let mut prev: Vec<Option<usize>> = vec![None; pairs.len()];
    for (i, &(_, y)) in pairs.iter().enumerate() {
        let k = tails.partition_point(|&t| pairs.get(t).is_some_and(|p| p.1 < y));
        if let (Some(slot), Some(k1)) = (prev.get_mut(i), k.checked_sub(1)) {
            *slot = tails.get(k1).copied();
        }
        match tails.get_mut(k) {
            Some(tail) => *tail = i,
            None => tails.push(i),
        }
    }
    let mut out = Vec::with_capacity(tails.len());
    let mut at = tails.last().copied();
    while let Some(i) = at {
        out.extend(pairs.get(i).copied());
        at = prev.get(i).copied().flatten();
    }
    out.reverse();
    out
}

/// Finds a split point on an optimal path through the middle snake of two
/// non-empty slices: the start of the forward snake or the end of the
/// backward one. `None` when the edit distance passes `search.max_cost` or
/// the work passes `search.budget` (charged as it goes).
fn middle_snake<T: PartialEq>(a: &[T], b: &[T], search: &mut Search) -> Option<(usize, usize)> {
    let Search {
        vf,
        vb,
        max_cost,
        budget,
    } = search;
    let n = a.len() as isize;
    let m = b.len() as isize;
    let delta = n - m;
    let odd = delta & 1 != 0;
    let max = ((n + m + 1) / 2 + 1).min(*max_cost as isize + 1);
    let offset = max + 1;
    let len = (2 * offset + 1) as usize;
    let (vf, vb) = (vf.get_mut(..len)?, vb.get_mut(..len)?);
    vf.fill(0);
    vb.fill(0);
    let at = |k: isize| (k + offset) as usize;
    let read = |v: &[isize], k: isize| v.get(at(k)).copied().unwrap_or(0);
    let same = |x: isize, y: isize| match (a.get(x as usize), b.get(y as usize)) {
        (Some(p), Some(q)) => p == q,
        _ => false,
    };
    for d in 0..max {
        // Both directions visit d + 1 diagonals each.
        let steps = 2 * d.unsigned_abs() + 2;
        if *budget < steps {
            return None;
        }
        *budget -= steps;
        let mut k = -d;
        while k <= d {
            let mut x = if k == -d || (k != d && read(vf, k - 1) < read(vf, k + 1)) {
                read(vf, k + 1)
            } else {
                read(vf, k - 1) + 1
            };
            let mut y = x - k;
            let (x0, y0) = (x, y);
            if y >= 0 {
                while x < n && y < m && same(x, y) {
                    x += 1;
                    y += 1;
                }
            }
            *budget = budget.saturating_sub((x - x0).unsigned_abs());
            if let Some(slot) = vf.get_mut(at(k)) {
                *slot = x;
            }
            let c = delta - k;
            if odd && c.abs() < d && x + read(vb, c) >= n && x0 >= 0 && y0 >= 0 {
                return Some((x0 as usize, y0 as usize));
            }
            k += 2;
        }
        let mut k = -d;
        while k <= d {
            let mut x = if k == -d || (k != d && read(vb, k - 1) < read(vb, k + 1)) {
                read(vb, k + 1)
            } else {
                read(vb, k - 1) + 1
            };
            let mut y = x - k;
            let x0 = x;
            if y >= 0 {
                while x < n && y < m && same(n - x - 1, m - y - 1) {
                    x += 1;
                    y += 1;
                }
            }
            *budget = budget.saturating_sub((x - x0).unsigned_abs());
            if let Some(slot) = vb.get_mut(at(k)) {
                *slot = x;
            }
            let c = delta - k;
            if !odd && c.abs() <= d && x + read(vf, c) >= n && n - x >= 0 && m - y >= 0 {
                return Some(((n - x) as usize, (m - y) as usize));
            }
            k += 2;
        }
    }
    None
}

/// Lines longer than this (in bytes) get no word diff: the highlight would
/// cost more than it shows.
const MAX_WORD_DIFF_BYTES: usize = 8 * 1024;

/// Word diffs of one [`highlight_words`] call stop after this many bytes of
/// paired line text: a huge rewrite keeps its first replaced lines detailed
/// and the rest whole, so the cost stays bounded.
const MAX_WORD_DIFF_TOTAL_BYTES: usize = 256 * 1024;

/// How line ends take part in the line diff of [`diff_lines_with`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineEndings {
    /// A line with `\r\n` differs from one with `\n`, and a last line with
    /// no break differs from the same line with one, as git shows them.
    #[default]
    Exact,
    /// Only the text of the lines is compared; the breaks are ignored.
    Ignore,
}

/// Removes the line break (`\n` or `\r\n`) that ends `segment`, if any.
fn strip_break(segment: &str) -> &str {
    let body = segment.strip_suffix('\n').unwrap_or(segment);
    body.strip_suffix('\r').unwrap_or(body)
}

/// The lines of `text` as comparison keys: each with its break under
/// [`LineEndings::Exact`], without it under [`LineEndings::Ignore`].
fn line_keys(text: &str, endings: LineEndings) -> Vec<&str> {
    text.split_inclusive('\n')
        .map(|segment| match endings {
            LineEndings::Exact => segment,
            LineEndings::Ignore => strip_break(segment),
        })
        .collect()
}

/// The line diff of two texts (see the module), with the default
/// [`LineEndings::Exact`]. Replaced lines carry word spans (within the
/// limits of [`highlight_words`]). The line match follows [`diff`]: minimal
/// within its work budget, correct and near linear past it.
pub fn diff_lines(old: &str, new: &str) -> Vec<DiffLine> {
    diff_lines_with(old, new, LineEndings::Exact)
}

/// [`diff_lines`] with the line endings compared as `endings` says. The
/// text of each line never has its break.
pub fn diff_lines_with(old: &str, new: &str, endings: LineEndings) -> Vec<DiffLine> {
    let a = line_keys(old, endings);
    let b = line_keys(new, endings);
    // Compare small integers instead of strings.
    let mut ids: HashMap<&str, u32> = HashMap::with_capacity(a.len() + b.len());
    let mut ia = Vec::with_capacity(a.len());
    for line in &a {
        let next = ids.len() as u32;
        ia.push(*ids.entry(line).or_insert(next));
    }
    let mut ib = Vec::with_capacity(b.len());
    for line in &b {
        let next = ids.len() as u32;
        ib.push(*ids.entry(line).or_insert(next));
    }
    let mut out = Vec::with_capacity(a.len().max(b.len()));
    for op in diff(&ia, &ib) {
        match op.kind {
            DiffKind::Equal => {
                for (i, j) in op.old.clone().zip(op.new.clone()) {
                    out.push(DiffLine {
                        kind: DiffKind::Equal,
                        old_no: Some(i + 1),
                        new_no: Some(j + 1),
                        text: strip_break(b.get(j).copied().unwrap_or_default()).to_owned(),
                        spans: Vec::new(),
                    });
                }
            }
            DiffKind::Delete => {
                for i in op.old.clone() {
                    out.push(DiffLine {
                        kind: DiffKind::Delete,
                        old_no: Some(i + 1),
                        new_no: None,
                        text: strip_break(a.get(i).copied().unwrap_or_default()).to_owned(),
                        spans: Vec::new(),
                    });
                }
            }
            DiffKind::Insert => {
                for j in op.new.clone() {
                    out.push(DiffLine {
                        kind: DiffKind::Insert,
                        old_no: None,
                        new_no: Some(j + 1),
                        text: strip_break(b.get(j).copied().unwrap_or_default()).to_owned(),
                        spans: Vec::new(),
                    });
                }
            }
        }
    }
    highlight_words(&mut out);
    out
}

/// Fills the word spans of replaced lines: in each change block (a run of
/// changed lines), the n-th deleted line pairs with the n-th inserted line.
/// Lines without a pair keep empty spans, and so do pairs with a line over
/// 8 KiB, and every pair after the first 256 KiB of paired text (a huge
/// rewrite shows its first replaced lines detailed and the rest whole).
pub fn highlight_words(lines: &mut [DiffLine]) {
    let mut left = MAX_WORD_DIFF_TOTAL_BYTES;
    let mut start = 0;
    while start < lines.len() {
        if !lines.get(start).is_some_and(DiffLine::is_change) {
            start += 1;
            continue;
        }
        let end = lines
            .iter()
            .skip(start)
            .position(|l| !l.is_change())
            .map_or(lines.len(), |p| start + p);
        let deleted: Vec<usize> = (start..end)
            .filter(|i| lines.get(*i).is_some_and(|l| l.kind == DiffKind::Delete))
            .collect();
        let inserted: Vec<usize> = (start..end)
            .filter(|i| lines.get(*i).is_some_and(|l| l.kind == DiffKind::Insert))
            .collect();
        for (d, i) in deleted.iter().zip(&inserted) {
            let (Some(old), Some(new)) = (lines.get(*d), lines.get(*i)) else {
                continue;
            };
            if old.text.len() > MAX_WORD_DIFF_BYTES || new.text.len() > MAX_WORD_DIFF_BYTES {
                continue;
            }
            let Some(rest) = left.checked_sub(old.text.len() + new.text.len()) else {
                return;
            };
            left = rest;
            let (old_spans, new_spans) = diff_words(&old.text, &new.text);
            if let Some(line) = lines.get_mut(*d) {
                line.spans = old_spans;
            }
            if let Some(line) = lines.get_mut(*i) {
                line.spans = new_spans;
            }
        }
        start = end;
    }
}

/// Word tokens of a line: runs of letters, digits and `_`, runs of
/// whitespace, and every other character on its own.
fn word_tokens(text: &str) -> Vec<Range<usize>> {
    #[derive(PartialEq, Clone, Copy)]
    enum Class {
        Word,
        Space,
        Other,
    }
    let class = |c: char| {
        if c.is_alphanumeric() || c == '_' {
            Class::Word
        } else if c.is_whitespace() {
            Class::Space
        } else {
            Class::Other
        }
    };
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut current: Option<(Range<usize>, Class)> = None;
    for (i, c) in text.char_indices() {
        let k = class(c);
        let end = i + c.len_utf8();
        current = match current.take() {
            Some((range, prev)) if prev == k && k != Class::Other => Some((range.start..end, k)),
            Some((range, _)) => {
                out.push(range);
                Some((i..end, k))
            }
            None => Some((i..end, k)),
        };
    }
    if let Some((range, _)) = current {
        out.push(range);
    }
    out
}

/// Word diff of two lines: the spans of the old line and of the new line.
/// Both are empty when the lines share no word (a whole-line change has no
/// intra-line detail).
pub fn diff_words<'a>(old: &'a str, new: &'a str) -> (Vec<DiffSpan>, Vec<DiffSpan>) {
    let ta = word_tokens(old);
    let tb = word_tokens(new);
    let words = |text: &'a str, tokens: &[Range<usize>]| -> Vec<&'a str> {
        tokens
            .iter()
            .map(|r| text.get(r.clone()).unwrap_or_default())
            .collect()
    };
    let (wa, wb) = (words(old, &ta), words(new, &tb));
    let ops = diff(&wa, &wb);
    let shares_a_word = ops.iter().any(|op| {
        op.kind == DiffKind::Equal
            && wa
                .get(op.old.clone())
                .is_some_and(|w| w.iter().any(|w| !w.trim().is_empty()))
    });
    if !shares_a_word {
        return (Vec::new(), Vec::new());
    }
    let byte_range = |tokens: &[Range<usize>], range: &Range<usize>| -> Option<Range<usize>> {
        let first = tokens.get(range.start)?;
        let last = tokens.get(range.end.checked_sub(1)?)?;
        Some(first.start..last.end)
    };
    let push = |spans: &mut Vec<DiffSpan>, range: Range<usize>, changed: bool| {
        if let Some(last) = spans.last_mut() {
            if last.changed == changed && last.range.end == range.start {
                last.range.end = range.end;
                return;
            }
        }
        spans.push(DiffSpan { range, changed });
    };
    let (mut sa, mut sb) = (Vec::new(), Vec::new());
    for op in &ops {
        let changed = op.kind != DiffKind::Equal;
        if let Some(range) = byte_range(&ta, &op.old) {
            push(&mut sa, range, changed);
        }
        if let Some(range) = byte_range(&tb, &op.new) {
            push(&mut sb, range, changed);
        }
    }
    (sa, sb)
}

/// Lines of the old version, in order (everything but inserts).
pub fn old_lines(lines: &[DiffLine]) -> impl Iterator<Item = &str> {
    lines
        .iter()
        .filter(|l| l.kind != DiffKind::Insert)
        .map(|l| l.text.as_str())
}

/// Lines of the new version, in order (everything but deletes).
pub fn new_lines(lines: &[DiffLine]) -> impl Iterator<Item = &str> {
    lines
        .iter()
        .filter(|l| l.kind != DiffKind::Delete)
        .map(|l| l.text.as_str())
}

/// Counts of inserted and deleted lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DiffStats {
    /// Inserted lines.
    pub added: usize,
    /// Deleted lines.
    pub removed: usize,
}

impl DiffStats {
    /// Counts the inserts and deletes of `lines`.
    pub fn of(lines: &[DiffLine]) -> Self {
        lines.iter().fold(Self::default(), |mut s, l| {
            match l.kind {
                DiffKind::Insert => s.added += 1,
                DiffKind::Delete => s.removed += 1,
                DiffKind::Equal => {}
            }
            s
        })
    }
}

/// One `@@ -a,b +c,d @@` block of a unified patch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchHunk {
    /// First old line covered (1-based; the line before when `old_len` is 0).
    pub old_start: usize,
    /// Number of old lines covered.
    pub old_len: usize,
    /// First new line covered (1-based; the line before when `new_len` is 0).
    pub new_start: usize,
    /// Number of new lines covered.
    pub new_len: usize,
    /// Text after the closing `@@` (often the enclosing function), trimmed.
    pub section: String,
    /// The lines of the hunk, numbered, with word spans on replaced lines.
    pub lines: Vec<DiffLine>,
}

impl PatchHunk {
    /// The header as written in a patch: `@@ -a,b +c,d @@ section`.
    pub fn header(&self) -> String {
        let mut header = format!(
            "@@ -{},{} +{},{} @@",
            self.old_start, self.old_len, self.new_start, self.new_len
        );
        if !self.section.is_empty() {
            header.push(' ');
            header.push_str(&self.section);
        }
        header
    }
}

/// The changes to one file of a unified patch.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PatchFile {
    /// Path after `---` (`None` for `/dev/null` or a patch without headers).
    pub old_path: Option<String>,
    /// Path after `+++` (`None` for `/dev/null` or a patch without headers).
    pub new_path: Option<String>,
    /// The hunks, in order.
    pub hunks: Vec<PatchHunk>,
}

impl PatchFile {
    /// The path to show: the new path (or the old one for a deleted file),
    /// without git's `a/` and `b/` prefixes.
    pub fn path(&self) -> Option<&str> {
        let path = self.new_path.as_deref().or(self.old_path.as_deref())?;
        Some(
            path.strip_prefix("b/")
                .or_else(|| path.strip_prefix("a/"))
                .unwrap_or(path),
        )
    }
}

/// Why a unified patch could not be read. Line numbers are 1-based.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PatchError {
    /// A line starting with `@@` is not a valid hunk header.
    BadHunkHeader {
        /// Line of the header.
        line: usize,
    },
    /// A hunk ended (another header, an unexpected line or the end of the
    /// text) before the line counts of its header were reached.
    TruncatedHunk {
        /// Line where the hunk stopped.
        line: usize,
    },
}

impl std::fmt::Display for PatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadHunkHeader { line } => write!(f, "invalid hunk header at line {line}"),
            Self::TruncatedHunk { line } => write!(f, "hunk truncated at line {line}"),
        }
    }
}

impl std::error::Error for PatchError {}

/// `-a,b` or `+c,d` (the count defaults to 1).
fn parse_range(part: &str, sign: char) -> Option<(usize, usize)> {
    let body = part.strip_prefix(sign)?;
    match body.split_once(',') {
        Some((start, len)) => Some((start.parse().ok()?, len.parse().ok()?)),
        None => Some((body.parse().ok()?, 1)),
    }
}

/// `@@ -a,b +c,d @@ section` into the hunk with no lines yet.
fn parse_hunk_header(line: &str) -> Option<PatchHunk> {
    let body = line.strip_prefix("@@ ")?;
    let (ranges, section) = body.split_once("@@")?;
    let mut parts = ranges.split_whitespace();
    let (old_start, old_len) = parse_range(parts.next()?, '-')?;
    let (new_start, new_len) = parse_range(parts.next()?, '+')?;
    if parts.next().is_some() {
        return None;
    }
    Some(PatchHunk {
        old_start,
        old_len,
        new_start,
        new_len,
        section: section.trim().to_owned(),
        lines: Vec::new(),
    })
}

/// Path of a `---`/`+++` line: no timestamp, no quotes; `/dev/null` is none.
fn parse_path(rest: &str) -> Option<String> {
    let path = rest.split('\t').next().unwrap_or(rest).trim_end();
    let path = path
        .strip_prefix('"')
        .and_then(|p| p.strip_suffix('"'))
        .unwrap_or(path);
    (path != "/dev/null" && !path.is_empty()).then(|| path.to_owned())
}

/// Paths of a `diff --git a/x b/y` line (best effort, for files with no
/// `---`/`+++` lines such as renames and binaries).
fn parse_git_paths(rest: &str) -> (Option<String>, Option<String>) {
    match rest.split_once(" b/") {
        Some((old, new)) => (Some(old.to_owned()), Some(format!("b/{new}"))),
        None => (None, None),
    }
}

/// A hunk being read: what is left of its counts and the next numbers.
struct OpenHunk {
    hunk: PatchHunk,
    old_left: usize,
    new_left: usize,
    old_no: usize,
    new_no: usize,
}

impl OpenHunk {
    fn new(hunk: PatchHunk) -> Self {
        Self {
            old_left: hunk.old_len,
            new_left: hunk.new_len,
            old_no: hunk.old_start,
            new_no: hunk.new_start,
            hunk,
        }
    }

    fn done(&self) -> bool {
        self.old_left == 0 && self.new_left == 0
    }

    /// Takes one body line; `false` when it does not fit the counts.
    fn take(&mut self, line: &str) -> bool {
        let (kind, text) = match line.chars().next() {
            None => (DiffKind::Equal, ""),
            Some(' ') => (DiffKind::Equal, line.get(1..).unwrap_or_default()),
            Some('-') => (DiffKind::Delete, line.get(1..).unwrap_or_default()),
            Some('+') => (DiffKind::Insert, line.get(1..).unwrap_or_default()),
            Some(_) => return false,
        };
        let uses_old = kind != DiffKind::Insert;
        let uses_new = kind != DiffKind::Delete;
        if (uses_old && self.old_left == 0) || (uses_new && self.new_left == 0) {
            return false;
        }
        let old_no = uses_old.then_some(self.old_no);
        let new_no = uses_new.then_some(self.new_no);
        if uses_old {
            self.old_left -= 1;
            self.old_no += 1;
        }
        if uses_new {
            self.new_left -= 1;
            self.new_no += 1;
        }
        self.hunk.lines.push(DiffLine {
            kind,
            old_no,
            new_no,
            text: text.to_owned(),
            spans: Vec::new(),
        });
        true
    }

    fn finish(mut self) -> PatchHunk {
        highlight_words(&mut self.hunk.lines);
        self.hunk
    }
}

/// Reads a unified patch with one or more files (see the module).
///
/// Lines outside hunks that are not file headers (`diff --git`, `index`,
/// mode lines, a commit message) are skipped; `\ No newline at end of file`
/// is ignored. A hunk with no file header before it goes into a file with
/// no paths.
pub fn parse_unified_patch(text: &str) -> Result<Vec<PatchFile>, PatchError> {
    let mut files: Vec<PatchFile> = Vec::new();
    let mut file: Option<PatchFile> = None;
    // The current file came from `diff --git` and has seen no `---` yet.
    let mut git_header = false;
    let mut open: Option<OpenHunk> = None;
    let lines = split_lines(text);
    for (index, line) in lines.iter().enumerate() {
        let number = index + 1;
        if let Some(hunk) = open.as_mut() {
            if line.starts_with('\\') {
                continue;
            }
            if !hunk.take(line) {
                return Err(PatchError::TruncatedHunk { line: number });
            }
            if hunk.done() {
                if let (Some(done), Some(file)) = (open.take(), file.as_mut()) {
                    file.hunks.push(done.finish());
                }
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("diff --git ") {
            files.extend(file.take());
            let (old_path, new_path) = parse_git_paths(rest);
            file = Some(PatchFile {
                old_path,
                new_path,
                hunks: Vec::new(),
            });
            git_header = true;
        } else if let Some(rest) = line.strip_prefix("--- ") {
            let continues_git = git_header && file.as_ref().is_some_and(|f| f.hunks.is_empty());
            if !continues_git {
                files.extend(file.take());
            }
            let mut current = file.take().unwrap_or_default();
            current.old_path = parse_path(rest);
            current.new_path = None;
            file = Some(current);
            git_header = false;
        } else if let Some(rest) = line.strip_prefix("+++ ") {
            let current = file.get_or_insert_with(PatchFile::default);
            current.new_path = parse_path(rest);
        } else if line.starts_with("@@") {
            let hunk = parse_hunk_header(line).ok_or(PatchError::BadHunkHeader { line: number })?;
            let current = file.get_or_insert_with(PatchFile::default);
            let hunk = OpenHunk::new(hunk);
            if hunk.done() {
                current.hunks.push(hunk.finish());
            } else {
                open = Some(hunk);
            }
            git_header = false;
        }
    }
    if open.is_some() {
        return Err(PatchError::TruncatedHunk {
            line: lines.len() + 1,
        });
    }
    files.extend(file);
    Ok(files)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    #[cfg(not(target_arch = "wasm32"))]
    use proptest::prelude::*;

    fn kinds(lines: &[DiffLine]) -> Vec<DiffKind> {
        lines.iter().map(|l| l.kind).collect()
    }

    /// Rebuilds `new` from `old` and the script (the meaning of a diff).
    fn apply<T: Clone>(old: &[T], new: &[T], ops: &[DiffOp]) -> Vec<T> {
        let mut out = Vec::new();
        let mut cursor = 0;
        for op in ops {
            assert_eq!(op.old.start, cursor, "ops are contiguous over old");
            match op.kind {
                DiffKind::Equal => out.extend_from_slice(&old[op.old.clone()]),
                DiffKind::Insert => out.extend_from_slice(&new[op.new.clone()]),
                DiffKind::Delete => {}
            }
            cursor = op.old.end;
        }
        assert_eq!(cursor, old.len());
        out
    }

    #[test]
    fn diff_identity_has_no_changes() {
        let lines = diff_lines("a\nb\nc\n", "a\nb\nc\n");
        assert_eq!(kinds(&lines), vec![DiffKind::Equal; 3]);
        assert_eq!(lines[2].old_no, Some(3));
        assert_eq!(lines[2].new_no, Some(3));
        assert_eq!(diff::<u8>(&[], &[]), vec![]);
        assert_eq!(DiffStats::of(&lines), DiffStats::default());
    }

    #[test]
    fn diff_pure_insert_and_pure_delete() {
        let insert = diff_lines("a\nc\n", "a\nb\nc\n");
        assert_eq!(
            kinds(&insert),
            [DiffKind::Equal, DiffKind::Insert, DiffKind::Equal]
        );
        assert_eq!(insert[1].text, "b");
        assert_eq!((insert[1].old_no, insert[1].new_no), (None, Some(2)));
        assert_eq!((insert[2].old_no, insert[2].new_no), (Some(2), Some(3)));

        let delete = diff_lines("a\nb\nc\n", "a\nc\n");
        assert_eq!(
            kinds(&delete),
            [DiffKind::Equal, DiffKind::Delete, DiffKind::Equal]
        );
        assert_eq!((delete[1].old_no, delete[1].new_no), (Some(2), None));

        let from_empty = diff_lines("", "x\ny");
        assert_eq!(kinds(&from_empty), [DiffKind::Insert, DiffKind::Insert]);
        let to_empty = diff_lines("x\ny", "");
        assert_eq!(kinds(&to_empty), [DiffKind::Delete, DiffKind::Delete]);
    }

    #[test]
    fn diff_mixed_changes_group_deletes_before_inserts() {
        let old = "fn main() {\n    let a = 1;\n    let b = 2;\n    print(a);\n}\n";
        let new = "fn main() {\n    let a = 10;\n    print(a);\n    done();\n}\n";
        let lines = diff_lines(old, new);
        assert_eq!(
            kinds(&lines),
            [
                DiffKind::Equal,
                DiffKind::Delete,
                DiffKind::Delete,
                DiffKind::Insert,
                DiffKind::Equal,
                DiffKind::Insert,
                DiffKind::Equal,
            ]
        );
        assert_eq!(old_lines(&lines).collect::<Vec<_>>(), split_lines(old));
        assert_eq!(new_lines(&lines).collect::<Vec<_>>(), split_lines(new));
        assert_eq!(
            DiffStats::of(&lines),
            DiffStats {
                added: 2,
                removed: 2
            }
        );
    }

    #[test]
    fn diff_word_spans_mark_only_the_changed_word() {
        let lines = diff_lines("let total = 1;\n", "let total = 10;\n");
        let (old, new) = (&lines[0], &lines[1]);
        let changed = |line: &DiffLine| -> Vec<String> {
            line.spans
                .iter()
                .filter(|s| s.changed)
                .map(|s| line.text[s.range.clone()].to_owned())
                .collect()
        };
        assert_eq!(changed(old), ["1"]);
        assert_eq!(changed(new), ["10"]);
        // Spans cover the line whole and in order.
        assert_eq!(new.spans.first().map(|s| s.range.start), Some(0));
        assert_eq!(new.spans.last().map(|s| s.range.end), Some(new.text.len()));
        // Lines that share no word get no intra-line detail.
        let (a, b) = diff_words("alpha beta", "gamma");
        assert!(a.is_empty() && b.is_empty());
        // Multibyte text keeps char boundaries.
        let (a, b) = diff_words("ação rápida", "ação lenta");
        assert!(a
            .iter()
            .all(|s| "ação rápida".is_char_boundary(s.range.start)));
        assert_eq!(b.last().map(|s| s.changed), Some(true));
    }

    #[test]
    fn split_lines_handles_crlf_and_final_break() {
        assert_eq!(split_lines("a\r\nb\r\n"), ["a", "b"]);
        assert_eq!(split_lines("a\n\nb"), ["a", "", "b"]);
        assert!(split_lines("").is_empty());
        assert_eq!(split_lines("\n"), [""]);
    }

    #[test]
    fn diff_shows_crlf_and_missing_final_break_by_default() {
        // Same words, other line endings: each line counts as changed.
        let crlf = diff_lines("a\r\nb\r\n", "a\nb\n");
        assert_eq!(
            kinds(&crlf),
            [
                DiffKind::Delete,
                DiffKind::Delete,
                DiffKind::Insert,
                DiffKind::Insert
            ]
        );
        // A missing final break shows as a change of the last line.
        let no_final = diff_lines("a\nb", "a\nb\n");
        assert_eq!(
            kinds(&no_final),
            [DiffKind::Equal, DiffKind::Delete, DiffKind::Insert]
        );
        assert_eq!(no_final[1].text, "b");
        // Equal CRLF texts stay equal, and the text shown has no `\r`.
        let same = diff_lines("a\r\n", "a\r\n");
        assert_eq!(kinds(&same), [DiffKind::Equal]);
        assert_eq!(same[0].text, "a");
    }

    #[test]
    fn diff_ignoring_line_endings_hides_crlf_and_final_break() {
        let lines = diff_lines_with("a\r\nb", "a\nb\n", LineEndings::Ignore);
        assert_eq!(kinds(&lines), [DiffKind::Equal, DiffKind::Equal]);
        assert_eq!(lines[1].text, "b");
        // A real change still shows.
        let changed = diff_lines_with("a\r\nb\n", "a\nc\n", LineEndings::Ignore);
        assert_eq!(
            kinds(&changed),
            [DiffKind::Equal, DiffKind::Delete, DiffKind::Insert]
        );
    }

    const TWO_FILES: &str = "\
diff --git a/src/lib.rs b/src/lib.rs
index 1111111..2222222 100644
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1,4 +1,4 @@ mod tests
 fn one() {}
-fn two() {}
+fn two() -> u8 { 2 }
 fn three() {}
 fn four() {}
@@ -10,2 +10,3 @@
 fn ten() {}
+fn eleven() {}
 fn twelve() {}
diff --git a/README.md b/README.md
new file mode 100644
--- /dev/null
+++ b/README.md
@@ -0,0 +1,2 @@
+# Title
+Body
\\ No newline at end of file
";

    #[test]
    fn patch_with_two_files_is_parsed() {
        let files = parse_unified_patch(TWO_FILES).unwrap();
        assert_eq!(files.len(), 2);
        let lib = &files[0];
        assert_eq!(lib.old_path.as_deref(), Some("a/src/lib.rs"));
        assert_eq!(lib.path(), Some("src/lib.rs"));
        assert_eq!(lib.hunks.len(), 2);
        let first = &lib.hunks[0];
        assert_eq!(
            (
                first.old_start,
                first.old_len,
                first.new_start,
                first.new_len
            ),
            (1, 4, 1, 4)
        );
        assert_eq!(first.section, "mod tests");
        assert_eq!(first.header(), "@@ -1,4 +1,4 @@ mod tests");
        assert_eq!(
            kinds(&first.lines),
            [
                DiffKind::Equal,
                DiffKind::Delete,
                DiffKind::Insert,
                DiffKind::Equal,
                DiffKind::Equal
            ]
        );
        assert_eq!(first.lines[1].old_no, Some(2));
        assert_eq!(first.lines[2].new_no, Some(2));
        assert_eq!(first.lines[3].old_no, Some(3));
        assert!(
            first.lines[2].spans.iter().any(|s| s.changed),
            "replaced line has word spans"
        );
        let second = &lib.hunks[1];
        assert_eq!(second.lines[1].kind, DiffKind::Insert);
        assert_eq!(second.lines[1].new_no, Some(11));
        assert_eq!(second.lines[2].old_no, Some(11));

        let readme = &files[1];
        assert_eq!(readme.old_path, None);
        assert_eq!(readme.path(), Some("README.md"));
        assert_eq!(readme.hunks.len(), 1);
        assert_eq!(readme.hunks[0].lines.len(), 2);
        assert_eq!(readme.hunks[0].lines[0].text, "# Title");
        assert_eq!(readme.hunks[0].lines[1].new_no, Some(2));
    }

    #[test]
    fn patch_without_headers_and_errors() {
        let files = parse_unified_patch("@@ -1 +1 @@\n-a\n+b\n").unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path(), None);
        assert_eq!(files[0].hunks[0].lines.len(), 2);
        assert_eq!(
            parse_unified_patch("@@ -x +1 @@\n"),
            Err(PatchError::BadHunkHeader { line: 1 })
        );
        assert_eq!(
            parse_unified_patch("@@ -1,2 +1,2 @@\n a\n"),
            Err(PatchError::TruncatedHunk { line: 3 })
        );
        assert_eq!(
            parse_unified_patch("@@ -1,2 +1,2 @@\n a\n?\n"),
            Err(PatchError::TruncatedHunk { line: 3 })
        );
        assert_eq!(parse_unified_patch(""), Ok(vec![]));
    }

    #[test]
    fn patch_from_this_repository_reads_right() {
        // A real `git diff` of this repository (a commit that changes strings, trimmed).
        let patch = "\
diff --git a/crates/iron-engine-core/src/locale/strings/en_us.rs b/crates/iron-engine-core/src/locale/strings/en_us.rs
index 3c1f2a0..9d8e7b1 100644
--- a/crates/iron-engine-core/src/locale/strings/en_us.rs
+++ b/crates/iron-engine-core/src/locale/strings/en_us.rs
@@ -159,6 +159,14 @@ pub(super) const EN_US: UiStrings = UiStrings {
     kbd_plus: \"plus\",
     status_bar_label: \"Status bar\",
     questionnaire_label: \"Questionnaire\",
+    diff_label: \"Changes\",
+    diff_added_line: \"Added line\",
+    diff_removed_line: \"Removed line\",
+    diff_unchanged_template: \"{0} unchanged lines\",
+    diff_next_change: \"Next change\",
+    diff_previous_change: \"Previous change\",
+    diff_side_by_side: \"Side by side\",
+    diff_inline: \"Inline\",
     settings_search: \"Search settings\",
     settings_reset: \"Reset\",
     settings_no_results: \"No settings found\",
";
        let files = parse_unified_patch(patch).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(
            files[0].path(),
            Some("crates/iron-engine-core/src/locale/strings/en_us.rs")
        );
        let hunk = &files[0].hunks[0];
        assert_eq!(hunk.lines.len(), 14);
        assert_eq!(DiffStats::of(&hunk.lines).added, 8);
        assert_eq!(hunk.lines[3].new_no, Some(162));
        assert_eq!(hunk.lines[11].old_no, Some(162));
        assert_eq!(hunk.lines[13].new_no, Some(172));
    }

    #[test]
    fn diff_large_input_with_few_changes_is_small() {
        let old: Vec<u32> = (0..10_000).collect();
        let mut new = old.clone();
        for i in (0..10_000).step_by(100) {
            new[i] = 1_000_000 + i as u32;
        }
        let ops = diff(&old, &new);
        let changed: usize = ops
            .iter()
            .filter(|o| o.kind == DiffKind::Insert)
            .map(|o| o.new.len())
            .sum();
        assert_eq!(changed, 100);
        assert_eq!(apply(&old, &new, &ops), new);
    }

    fn numbered(n: usize, tag: &str) -> Vec<String> {
        (0..n).map(|i| format!("{tag} line {i}")).collect()
    }

    /// Best of 3 runs, in ms, and the last result.
    fn best_of_3<R>(mut run: impl FnMut() -> R) -> (f64, R) {
        let mut best = f64::MAX;
        let mut last = None;
        for _ in 0..3 {
            let start = crate::time::Instant::now();
            let out = run();
            best = best.min(start.elapsed().as_secs_f64() * 1000.0);
            last = Some(out);
        }
        (best, last.unwrap())
    }

    #[test]
    #[cfg_attr(debug_assertions, ignore = "timing: run with --release")]
    fn diff_of_100k_all_different_lines_is_fast() {
        let old = numbered(100_000, "old");
        let new = numbered(100_000, "new");
        let (ms, ops) = best_of_3(|| diff(&old, &new));
        println!("diff, 100k all-different lines: {ms:.1} ms");
        assert_eq!(apply(&old, &new, &ops), new);
        assert!(ms < 50.0, "diff took {ms:.1} ms");

        let (a, b) = (old.join("\n"), new.join("\n"));
        let (ms, lines) = best_of_3(|| diff_lines(&a, &b));
        println!("diff_lines, 100k all-different lines: {ms:.1} ms");
        assert_eq!(new_lines(&lines).collect::<Vec<_>>(), split_lines(&b));
        assert!(ms < 50.0, "diff_lines took {ms:.1} ms");
    }

    /// Limits that never trigger: the plain Myers search.
    fn unlimited<T: Eq + Hash>(old: &[T], new: &[T]) -> Vec<DiffOp> {
        // A quarter of usize: never reached, leaves room for `+ 3` and the
        // `as isize` cast, and fits 32-bit targets (wasm32).
        diff_with_limits(old, new, usize::MAX / 4, usize::MAX)
    }

    fn equal_count(ops: &[DiffOp]) -> usize {
        ops.iter()
            .filter(|o| o.kind == DiffKind::Equal)
            .map(|o| o.old.len())
            .sum()
    }

    #[test]
    fn word_highlight_stops_after_its_byte_budget() {
        let (old, new) = (numbered(40_000, "old"), numbered(40_000, "new"));
        let lines = diff_lines(&old.join("\n"), &new.join("\n"));
        let detailed: Vec<&DiffLine> = lines.iter().filter(|l| !l.spans.is_empty()).collect();
        let bytes: usize = detailed.iter().map(|l| l.text.len()).sum();
        assert!(bytes <= MAX_WORD_DIFF_TOTAL_BYTES);
        assert!(
            bytes > MAX_WORD_DIFF_TOTAL_BYTES - 64,
            "budget used: {bytes}"
        );
        // The first replaced pair is detailed, the last is whole.
        assert!(!lines[0].spans.is_empty() && !lines[40_000].spans.is_empty());
        assert!(lines[39_999].spans.is_empty() && lines[79_999].spans.is_empty());
    }

    #[test]
    fn longest_increasing_keeps_the_longest_agreeing_order() {
        let pairs = [(0, 3), (1, 0), (2, 1), (3, 4), (4, 2), (5, 5)];
        assert_eq!(longest_increasing(&pairs), [(1, 0), (2, 1), (4, 2), (5, 5)]);
        assert!(longest_increasing(&[]).is_empty());
    }

    #[test]
    fn diff_past_the_budget_stays_correct_and_keeps_anchors() {
        // Every other item changed: 20 000 edits, far past the cost limit.
        let old: Vec<u32> = (0..40_000).collect();
        let new: Vec<u32> = old
            .iter()
            .map(|&i| if i % 2 == 0 { i } else { 1_000_000 + i })
            .collect();
        let ops = diff(&old, &new);
        assert_eq!(apply(&old, &new, &ops), new);
        assert_eq!(equal_count(&ops), 20_000, "unique anchors keep every match");

        // A moved block: the two halves swapped.
        let old: Vec<u32> = (0..50_000).collect();
        let new: Vec<u32> = (25_000..50_000).chain(0..25_000).collect();
        let ops = diff(&old, &new);
        assert_eq!(apply(&old, &new, &ops), new);
        assert_eq!(equal_count(&ops), 25_000);

        // No unique item at all: one replaced block between prefix and suffix.
        let old: Vec<u8> = (0..30_000).map(|i| (i % 2) as u8).collect();
        let mut new: Vec<u8> = (0..30_000).map(|i| ((i / 2) % 2) as u8).collect();
        new.insert(0, 0);
        let ops = diff(&old, &new);
        assert_eq!(apply(&old, &new, &ops), new);

        // All different: a single replaced block.
        let (old, new) = (numbered(20_000, "old"), numbered(20_000, "new"));
        let kinds: Vec<DiffKind> = diff(&old, &new).iter().map(|o| o.kind).collect();
        assert_eq!(kinds, [DiffKind::Delete, DiffKind::Insert]);
    }

    #[test]
    fn diff_within_the_budget_matches_the_unlimited_search() {
        // 1 000 scattered edits in 10 000 lines: minimal and identical.
        let old: Vec<u32> = (0..10_000).collect();
        let mut new = old.clone();
        for i in (0..10_000).step_by(10) {
            new[i] = 1_000_000 + i as u32;
        }
        new.drain(5_000..5_200);
        assert_eq!(diff(&old, &new), unlimited(&old, &new));
    }

    // proptest is a native-only dev-dependency (it does not build for wasm32).
    #[cfg(not(target_arch = "wasm32"))]
    proptest! {
        #[test]
        fn prop_small_inputs_match_the_unlimited_search(
            old in proptest::collection::vec(0u8..6, 0..200),
            new in proptest::collection::vec(0u8..6, 0..200),
        ) {
            prop_assert_eq!(diff(&old, &new), unlimited(&old, &new));
        }

        #[test]
        fn prop_fallbacks_still_rebuild_new(
            old in proptest::collection::vec(0u8..12, 0..80),
            new in proptest::collection::vec(0u8..12, 0..80),
            max_cost in 0usize..4,
            budget in 0usize..300,
        ) {
            let ops = diff_with_limits(&old, &new, max_cost, budget);
            prop_assert_eq!(apply(&old, &new, &ops), new.clone());
            for pair in ops.windows(2) {
                prop_assert!(pair[0].kind != pair[1].kind);
                prop_assert!(!(pair[0].kind == DiffKind::Insert && pair[1].kind == DiffKind::Delete));
            }
        }

        #[test]
        fn prop_applying_the_diff_to_old_gives_new(
            old in proptest::collection::vec(0u8..6, 0..60),
            new in proptest::collection::vec(0u8..6, 0..60),
        ) {
            let ops = diff(&old, &new);
            prop_assert_eq!(apply(&old, &new, &ops), new.clone());
            // Canonical: no two neighbouring runs of the same kind, and the
            // equal runs plus the changes cover both inputs.
            for pair in ops.windows(2) {
                prop_assert!(pair[0].kind != pair[1].kind);
                prop_assert!(!(pair[0].kind == DiffKind::Insert && pair[1].kind == DiffKind::Delete));
            }
            let covered_new: usize = ops.iter().filter(|o| o.kind != DiffKind::Delete).map(|o| o.new.len()).sum();
            prop_assert_eq!(covered_new, new.len());
        }

        #[test]
        fn prop_equal_inputs_give_no_changes(text in proptest::collection::vec("[a-c ]{0,6}", 0..30)) {
            let joined = text.join("\n");
            let lines = diff_lines(&joined, &joined);
            prop_assert!(lines.iter().all(|l| l.kind == DiffKind::Equal));
            prop_assert_eq!(lines.len(), split_lines(&joined).len());
        }

        #[test]
        fn prop_line_diff_rebuilds_both_versions(
            old in proptest::collection::vec("[a-c]{0,3}", 0..40),
            new in proptest::collection::vec("[a-c]{0,3}", 0..40),
        ) {
            let (old, new) = (old.join("\n"), new.join("\n"));
            let lines = diff_lines(&old, &new);
            prop_assert_eq!(old_lines(&lines).collect::<Vec<_>>(), split_lines(&old));
            prop_assert_eq!(new_lines(&lines).collect::<Vec<_>>(), split_lines(&new));
            for line in &lines {
                if let Some(last) = line.spans.last() {
                    prop_assert_eq!(last.range.end, line.text.len());
                }
            }
        }

        #[test]
        fn prop_diff_is_minimal_against_lcs(
            old in proptest::collection::vec(0u8..4, 0..25),
            new in proptest::collection::vec(0u8..4, 0..25),
        ) {
            // Myers is optimal: the equal items are a longest common subsequence.
            let mut lcs = vec![vec![0usize; new.len() + 1]; old.len() + 1];
            for i in (0..old.len()).rev() {
                for j in (0..new.len()).rev() {
                    lcs[i][j] = if old[i] == new[j] { lcs[i + 1][j + 1] + 1 } else { lcs[i + 1][j].max(lcs[i][j + 1]) };
                }
            }
            let equal: usize = diff(&old, &new).iter().filter(|o| o.kind == DiffKind::Equal).map(|o| o.old.len()).sum();
            prop_assert_eq!(equal, lcs[0][0]);
        }
    }
}

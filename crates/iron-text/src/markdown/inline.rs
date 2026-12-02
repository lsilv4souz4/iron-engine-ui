use super::*;
use std::collections::HashMap;

// ======================================================================
// Inlines
// ======================================================================

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Inline {
    Text(String),
    Code(String),
    SoftBreak,
    HardBreak,
    Emph(Vec<Inline>),
    Strong(Vec<Inline>),
    Strike(Vec<Inline>),
    /// Embedded HTML or footnote reference, kept
    /// as the source text.
    Raw(String),
    /// Raw inline HTML (an open or closing tag, a comment...), as written;
    /// only read when the HTML mode asks for it.
    Html(String),
    Link {
        dest: String,
        title: String,
        children: Vec<Inline>,
    },
    Image {
        dest: String,
        title: String,
        children: Vec<Inline>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum IKind {
    Root,
    Text(String),
    Code(String),
    Soft,
    Hard,
    Emph,
    Strong,
    Strike,
    Raw(String),
    Html(String),
    Link(String, String),
    Image(String, String),
}

#[derive(Debug, Clone)]
pub(super) struct INode {
    pub(super) kind: IKind,
    pub(super) parent: Option<usize>,
    pub(super) first: Option<usize>,
    pub(super) last: Option<usize>,
    pub(super) prev: Option<usize>,
    pub(super) next: Option<usize>,
}

#[derive(Debug, Clone)]
pub(super) struct Delim {
    pub(super) cc: char,
    pub(super) num: usize,
    pub(super) orig: usize,
    pub(super) node: usize,
    pub(super) prev: Option<usize>,
    pub(super) next: Option<usize>,
    pub(super) can_open: bool,
    pub(super) can_close: bool,
    /// Offset of the run in the subject.
    pub(super) pos: usize,
}

/// What [`InlineParser::parse_with_cut`] needs to find where the inlines
/// of a growing paragraph can be cut.
#[derive(Debug, Default)]
pub(super) struct Cuts {
    /// Line breaks: their node and the subject offset right after the `\n`.
    breaks: Vec<(usize, usize)>,
    /// Stretches `(from, to)` no cut may fall in: a cut at `c` with
    /// `from < c <= to` would split a construct whose meaning depends on what
    /// follows `c` (`usize::MAX`: on text not written yet).
    blocked: Vec<(usize, usize)>,
}

#[derive(Debug, Clone)]
pub(super) struct Bracket {
    pub(super) node: usize,
    pub(super) prev_delim: Option<usize>,
    pub(super) index: usize,
    pub(super) image: bool,
    pub(super) active: bool,
    pub(super) bracket_after: bool,
}

pub(super) struct InlineParser<'r> {
    /// Borrowed, never copied: a definition-heavy paragraph builds one
    /// parser per definition.
    pub(super) subject: &'r str,
    pub(super) pos: usize,
    pub(super) nodes: Vec<INode>,
    pub(super) delims: Vec<Delim>,
    pub(super) delim_top: Option<usize>,
    pub(super) brackets: Vec<Bracket>,
    pub(super) refs: &'r RefMap,
    pub(super) gfm: bool,
    /// Raw inline HTML is read as `Inline::Html` (also without GFM).
    pub(super) html: bool,
    /// Closers already known to be missing from the rest of the subject
    ///: a failed search is never repeated.
    html_close: CloseMemo,
    /// Kept only by `parse_with_cut`.
    cuts: Option<Cuts>,
}

pub(super) fn is_ascii_punct(c: char) -> bool {
    c.is_ascii_punctuation()
}

/// Code points inside the ranges of [`is_punct`] that are letters, numbers,
/// marks or format characters (categories L, N, M, Cf), so they are not
/// punctuation. Ranges are inclusive and sorted.
const NOT_PUNCT: &[(u32, u32)] = &[
    (0x00AA, 0x00AA), // ª Lo
    (0x00AD, 0x00AD), // soft hyphen, Cf
    (0x00B2, 0x00B3), // ² ³ No
    (0x00B5, 0x00B5), // µ Ll
    (0x00B9, 0x00BA), // ¹ No, º Lo
    (0x00BC, 0x00BE), // ¼ ½ ¾ No
    (0x2102, 0x2102),
    (0x2107, 0x2107),
    (0x210A, 0x2113),
    (0x2115, 0x2115),
    (0x2119, 0x211D),
    (0x2124, 0x2124),
    (0x2126, 0x2126),
    (0x2128, 0x2128),
    (0x212A, 0x212D),
    (0x212F, 0x2139),
    (0x213C, 0x213F),
    (0x2145, 0x2149),
    (0x214E, 0x214E), // letterlike symbols: letters, in 0x2100..=0x214F
    (0x2460, 0x249B), // enclosed alphanumerics: numbers and letters, in 0x2190..=0x2BFF
    (0x24EA, 0x24FF),
    (0x2776, 0x2793), // dingbat numbers
    (0x2E2F, 0x2E2F), // vertical tilde, Lm
];

/// Unicode punctuation (categories P and S), by ranges with the letters,
/// numbers and marks of [`NOT_PUNCT`] taken out. Unassigned code points inside
/// the ranges still count as punctuation (known approximation).
pub(super) fn is_punct(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_punctuation();
    }
    let u = c as u32;
    in_punct_ranges(u) && !NOT_PUNCT.iter().any(|&(lo, hi)| (lo..=hi).contains(&u))
}

fn in_punct_ranges(u: u32) -> bool {
    matches!(u,
        0xA1..=0xBF | 0xD7 | 0xF7
        | 0x2010..=0x2027 | 0x2030..=0x205E
        | 0x20A0..=0x20CF
        | 0x2100..=0x214F | 0x2190..=0x2BFF
        | 0x2E00..=0x2E7F
        | 0x3001..=0x3003 | 0x3008..=0x3011 | 0x3014..=0x301F
        | 0xFE10..=0xFE19 | 0xFE30..=0xFE6B
        | 0xFF01..=0xFF0F | 0xFF1A..=0xFF20 | 0xFF3B..=0xFF40 | 0xFF5B..=0xFF65
        | 0x055A..=0x055F | 0x0589 | 0x05BE | 0x05C0 | 0x05C3 | 0x05F3 | 0x05F4
        | 0x060C | 0x061B | 0x061F | 0x066A..=0x066D | 0x06D4
        | 0x0964 | 0x0965 | 0x0E4F | 0x0E5A | 0x0E5B
        | 0x1F300..=0x1FAFF)
}

pub(super) fn is_unicode_ws(c: char) -> bool {
    c.is_whitespace()
}

pub(super) fn normalize_label(label: &str) -> String {
    let inner = label
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(label);
    let mut out = String::new();
    let mut ws = false;
    for c in trim_ws(inner).chars() {
        if matches!(c, ' ' | '\t' | '\n' | '\r') {
            ws = true;
        } else {
            if ws && !out.is_empty() {
                out.push(' ');
            }
            ws = false;
            out.push(c);
        }
    }
    out.to_lowercase().to_uppercase()
}

impl<'r> InlineParser<'r> {
    pub(super) fn new(subject: &'r str, refs: &'r RefMap, gfm: bool, html: bool) -> Self {
        Self {
            subject,
            pos: 0,
            nodes: vec![INode {
                kind: IKind::Root,
                parent: None,
                first: None,
                last: None,
                prev: None,
                next: None,
            }],
            delims: Vec::new(),
            delim_top: None,
            brackets: Vec::new(),
            refs,
            gfm,
            html,
            html_close: CloseMemo::default(),
            cuts: None,
        }
    }

    /// No cut may fall in `from < c <= to` (see [`Cuts`]).
    fn block_cuts(&mut self, from: usize, to: usize) {
        if let Some(cuts) = self.cuts.as_mut() {
            cuts.blocked.push((from, to));
        }
    }

    /// The line break `node` ends a line; the next one starts at `at`.
    fn line_break(&mut self, node: usize, at: usize) {
        if let Some(cuts) = self.cuts.as_mut() {
            cuts.breaks.push((node, at));
        }
    }

    fn peek(&self) -> Option<char> {
        peek(self.subject, self.pos)
    }

    fn rest(&self) -> &str {
        self.subject.get(self.pos..).unwrap_or("")
    }

    // ---- tree ----

    pub(super) fn new_node(&mut self, kind: IKind) -> usize {
        self.nodes.push(INode {
            kind,
            parent: None,
            first: None,
            last: None,
            prev: None,
            next: None,
        });
        self.nodes.len() - 1
    }

    fn append_child(&mut self, parent: usize, child: usize) {
        self.unlink(child);
        let last = self.nodes.get(parent).and_then(|n| n.last);
        if let Some(c) = self.nodes.get_mut(child) {
            c.parent = Some(parent);
            c.prev = last;
            c.next = None;
        }
        match last {
            Some(l) => {
                if let Some(n) = self.nodes.get_mut(l) {
                    n.next = Some(child);
                }
            }
            None => {
                if let Some(p) = self.nodes.get_mut(parent) {
                    p.first = Some(child);
                }
            }
        }
        if let Some(p) = self.nodes.get_mut(parent) {
            p.last = Some(child);
        }
    }

    fn append(&mut self, kind: IKind) -> usize {
        let n = self.new_node(kind);
        self.append_child(0, n);
        n
    }

    fn text(&mut self, s: &str) -> usize {
        self.append(IKind::Text(s.to_owned()))
    }

    fn unlink(&mut self, n: usize) {
        let Some(node) = self.nodes.get(n).cloned() else {
            return;
        };
        if let Some(p) = node.prev {
            if let Some(x) = self.nodes.get_mut(p) {
                x.next = node.next;
            }
        } else if let Some(parent) = node.parent {
            if let Some(x) = self.nodes.get_mut(parent) {
                x.first = node.next;
            }
        }
        if let Some(nx) = node.next {
            if let Some(x) = self.nodes.get_mut(nx) {
                x.prev = node.prev;
            }
        } else if let Some(parent) = node.parent {
            if let Some(x) = self.nodes.get_mut(parent) {
                x.last = node.prev;
            }
        }
        if let Some(x) = self.nodes.get_mut(n) {
            x.parent = None;
            x.prev = None;
            x.next = None;
        }
    }

    fn insert_after(&mut self, at: usize, n: usize) {
        self.unlink(n);
        let (parent, next) = match self.nodes.get(at) {
            Some(x) => (x.parent, x.next),
            None => return,
        };
        if let Some(x) = self.nodes.get_mut(n) {
            x.parent = parent;
            x.prev = Some(at);
            x.next = next;
        }
        if let Some(x) = self.nodes.get_mut(at) {
            x.next = Some(n);
        }
        match next {
            Some(nx) => {
                if let Some(x) = self.nodes.get_mut(nx) {
                    x.prev = Some(n);
                }
            }
            None => {
                if let Some(p) = parent.and_then(|p| self.nodes.get_mut(p)) {
                    p.last = Some(n);
                }
            }
        }
    }

    // ---- delimitadores ----

    fn remove_delim(&mut self, d: usize) {
        let Some(delim) = self.delims.get(d).cloned() else {
            return;
        };
        if let Some(p) = delim.prev {
            if let Some(x) = self.delims.get_mut(p) {
                x.next = delim.next;
            }
        }
        match delim.next {
            Some(nx) => {
                if let Some(x) = self.delims.get_mut(nx) {
                    x.prev = delim.prev;
                }
            }
            None => self.delim_top = delim.prev,
        }
    }

    fn scan_delims(&self, cc: char) -> (usize, bool, bool) {
        let rest = self.rest();
        let num = rest.chars().take_while(|c| *c == cc).count();
        if num == 0 {
            return (0, false, false);
        }
        let before = self
            .subject
            .get(..self.pos)
            .and_then(|s| s.chars().next_back())
            .unwrap_or('\n');
        let after = rest
            .get(num..)
            .and_then(|s| s.chars().next())
            .unwrap_or('\n');
        let after_ws = is_unicode_ws(after);
        let after_p = is_punct(after);
        let before_ws = is_unicode_ws(before);
        let before_p = is_punct(before);
        let left = !after_ws && (!after_p || before_ws || before_p);
        let right = !before_ws && (!before_p || after_ws || after_p);
        let (open, close) = if cc == '_' {
            (left && (!right || before_p), right && (!left || after_p))
        } else {
            (left, right)
        };
        (num, open, close)
    }

    fn handle_delim(&mut self, cc: char) -> bool {
        let (num, can_open, can_close) = self.scan_delims(cc);
        if num == 0 {
            return false;
        }
        let start = self.pos;
        self.pos += num;
        let text = self.subject.get(start..self.pos).unwrap_or("").to_owned();
        let node = self.text(&text);
        if cc == '~' && num > 2 {
            return true;
        }
        let id = self.delims.len();
        self.delims.push(Delim {
            cc,
            num,
            orig: num,
            node,
            prev: self.delim_top,
            next: None,
            can_open,
            can_close,
            pos: start,
        });
        if let Some(top) = self.delim_top {
            if let Some(x) = self.delims.get_mut(top) {
                x.next = Some(id);
            }
        }
        self.delim_top = Some(id);
        true
    }

    fn process_emphasis(&mut self, bottom: Option<usize>) {
        let mut openers_bottom: HashMap<(char, bool, usize), Option<usize>> = HashMap::new();
        let mut closer = self.delim_top;
        while let Some(c) = closer {
            let prev = self.delims.get(c).and_then(|d| d.prev);
            if prev == bottom {
                break;
            }
            closer = prev;
        }
        while let Some(c) = closer {
            let Some(cd) = self.delims.get(c).cloned() else {
                break;
            };
            if !cd.can_close {
                closer = cd.next;
                continue;
            }
            let key = (cd.cc, cd.can_open, cd.orig % 3);
            let ob = openers_bottom.get(&key).copied().unwrap_or(bottom);
            let mut opener = cd.prev;
            let mut found = false;
            while let Some(o) = opener {
                if Some(o) == bottom || Some(o) == ob {
                    break;
                }
                let Some(od) = self.delims.get(o) else {
                    break;
                };
                let odd = (cd.can_open || od.can_close)
                    && cd.orig % 3 != 0
                    && (od.orig + cd.orig) % 3 == 0;
                let tilde_ok = cd.cc != '~' || od.num == cd.num;
                if od.cc == cd.cc && od.can_open && (cd.cc == '~' || !odd) && tilde_ok {
                    found = true;
                    break;
                }
                opener = od.prev;
            }
            let old_closer = c;
            match (found, opener) {
                (true, Some(o)) => {
                    let Some(od) = self.delims.get(o).cloned() else {
                        break;
                    };
                    let use_delims = if cd.cc == '~' {
                        cd.num
                    } else if cd.num >= 2 && od.num >= 2 {
                        2
                    } else {
                        1
                    };
                    let (oi, ci) = (od.node, cd.node);
                    if let Some(x) = self.delims.get_mut(o) {
                        x.num -= use_delims;
                    }
                    if let Some(x) = self.delims.get_mut(c) {
                        x.num -= use_delims;
                    }
                    for n in [oi, ci] {
                        if let Some(INode {
                            kind: IKind::Text(t),
                            ..
                        }) = self.nodes.get_mut(n)
                        {
                            let keep = t.len().saturating_sub(use_delims);
                            t.truncate(keep);
                        }
                    }
                    let kind = match (cd.cc, use_delims) {
                        ('~', _) => IKind::Strike,
                        (_, 1) => IKind::Emph,
                        _ => IKind::Strong,
                    };
                    let emph = self.new_node(kind);
                    let mut tmp = self.nodes.get(oi).and_then(|n| n.next);
                    while let Some(t) = tmp {
                        if t == ci {
                            break;
                        }
                        let nx = self.nodes.get(t).and_then(|n| n.next);
                        self.append_child(emph, t);
                        tmp = nx;
                    }
                    self.insert_after(oi, emph);
                    // Removes the delimiters between the opener and the closer.
                    if cd.prev != Some(o) {
                        if let Some(x) = self.delims.get_mut(c) {
                            x.prev = Some(o);
                        }
                        if let Some(x) = self.delims.get_mut(o) {
                            x.next = Some(c);
                        }
                    }
                    if self.delims.get(o).is_some_and(|d| d.num == 0) {
                        self.unlink(oi);
                        self.remove_delim(o);
                    }
                    if self.delims.get(c).is_some_and(|d| d.num == 0) {
                        self.unlink(ci);
                        let next = self.delims.get(c).and_then(|d| d.next);
                        self.remove_delim(c);
                        closer = next;
                    }
                }
                _ => {
                    closer = cd.next;
                    openers_bottom.insert(key, cd.prev);
                    if !cd.can_open {
                        self.remove_delim(old_closer);
                    }
                }
            }
        }
        while let Some(top) = self.delim_top {
            if Some(top) == bottom {
                break;
            }
            // An opener left unmatched may still meet its closer later.
            if let Some(d) = self.delims.get(top).filter(|d| d.can_open && d.num > 0) {
                let pos = d.pos;
                self.block_cuts(pos, usize::MAX);
            }
            self.remove_delim(top);
        }
    }

    // ---- elementos ----

    fn spnl(&mut self) {
        let rest = self.rest();
        let mut i = 0;
        let bytes = rest.as_bytes();
        while matches!(bytes.get(i), Some(b' ' | b'\t')) {
            i += 1;
        }
        if bytes.get(i) == Some(&b'\n') {
            i += 1;
            while matches!(bytes.get(i), Some(b' ' | b'\t')) {
                i += 1;
            }
        }
        self.pos += i;
    }

    /// `[...]` label: size in bytes (0 if there is none).
    fn link_label_len(s: &str) -> usize {
        if !s.starts_with('[') {
            return 0;
        }
        let mut units = 0;
        let mut it = s.char_indices().skip(1);
        while let Some((i, c)) = it.next() {
            match c {
                '\\' => {
                    if it.next().is_none() {
                        return 0;
                    }
                }
                '[' => return 0,
                ']' => {
                    return if units <= 999 { i + 1 } else { 0 };
                }
                _ => {}
            }
            units += 1;
            if units > 1000 {
                return 0;
            }
        }
        0
    }

    fn parse_link_destination(&mut self) -> Option<String> {
        let rest = self.rest();
        if rest.starts_with('<') {
            let mut it = rest.char_indices().skip(1);
            while let Some((i, c)) = it.next() {
                match c {
                    '\\' => {
                        if matches!(it.next(), None | Some((_, '\n'))) {
                            return None;
                        }
                    }
                    '>' => {
                        let inner = rest.get(1..i).unwrap_or("").to_owned();
                        self.pos += i + 1;
                        return Some(normalize_uri(&unescape_string(&inner)));
                    }
                    '<' | '\n' | '\0' => return None,
                    _ => {}
                }
            }
            return None;
        }
        let mut depth = 0usize;
        let mut end = 0;
        let mut it = rest.char_indices().peekable();
        let mut stop_char = None;
        while let Some((i, c)) = it.next() {
            end = i;
            match c {
                '\\' if it.peek().is_some_and(|(_, n)| is_ascii_punct(*n)) => {
                    it.next();
                    end = i + 2;
                    continue;
                }
                '(' => depth += 1,
                ')' => {
                    if depth == 0 {
                        stop_char = Some(')');
                        break;
                    }
                    depth -= 1;
                }
                c if c <= ' ' => {
                    stop_char = Some(c);
                    break;
                }
                _ => {}
            }
            end = i + c.len_utf8();
        }
        if stop_char.is_none() && it.peek().is_none() {
            end = rest.len();
        }
        if end == 0 && stop_char != Some(')') {
            return None;
        }
        if depth != 0 {
            return None;
        }
        let raw = rest.get(..end).unwrap_or("").to_owned();
        self.pos += end;
        Some(normalize_uri(&unescape_string(&raw)))
    }

    fn parse_link_title(&mut self) -> Option<String> {
        let rest = self.rest();
        let open = rest.chars().next()?;
        let close = match open {
            '"' => '"',
            '\'' => '\'',
            '(' => ')',
            _ => return None,
        };
        let mut it = rest.char_indices().skip(1);
        while let Some((i, c)) = it.next() {
            if c == '\\' {
                it.next()?;
                continue;
            }
            if c == '\0' || (open == '(' && c == '(') {
                return None;
            }
            if c == close {
                let inner = rest.get(1..i).unwrap_or("").to_owned();
                self.pos += i + 1;
                return Some(unescape_string(&inner));
            }
        }
        None
    }

    /// Reads a `[label]: destination "title"` definition from the start of `s`.
    /// Returns the bytes consumed (0 if there is none).
    pub(super) fn parse_reference(s: &str, refs: &mut RefMap, gfm: bool) -> usize {
        Self::parse_reference_tracked(s, refs, gfm, &mut Vec::new())
    }

    /// Like [`Self::parse_reference`]; the label of a definition that was
    /// added to `refs` (the first definition of a label wins) is pushed to
    /// `added`, so the caller can take it out again without scanning `refs`.
    pub(super) fn parse_reference_tracked(
        s: &str,
        refs: &mut RefMap,
        gfm: bool,
        added: &mut Vec<String>,
    ) -> usize {
        let empty = RefMap::new();
        let mut p = InlineParser::new(s, &empty, false, false);
        let label_len = Self::link_label_len(s);
        // In GFM, `[^label]:` defines a footnote, not a link.
        if label_len == 0 || (gfm && s.starts_with("[^")) {
            return 0;
        }
        let raw_label = s.get(..label_len).unwrap_or("").to_owned();
        p.pos = label_len;
        if p.peek() != Some(':') {
            return 0;
        }
        p.pos += 1;
        p.spnl();
        let Some(dest) = p.parse_link_destination() else {
            return 0;
        };
        let before_title = p.pos;
        p.spnl();
        let mut title = None;
        if p.pos != before_title {
            title = p.parse_link_title();
        }
        let title = match title {
            Some(t) => t,
            None => {
                p.pos = before_title;
                String::new()
            }
        };
        let at_line_end = |p: &InlineParser| -> Option<usize> {
            let rest = p.rest();
            let ws = rest.chars().take_while(|c| *c == ' ' || *c == '\t').count();
            match rest.get(ws..).and_then(|r| r.chars().next()) {
                None => Some(ws),
                Some('\n') => Some(ws + 1),
                _ => None,
            }
        };
        let (title, end) = match at_line_end(&p) {
            Some(n) => (title, p.pos + n),
            None => {
                if title.is_empty() {
                    return 0;
                }
                p.pos = before_title;
                match at_line_end(&p) {
                    Some(n) => (String::new(), p.pos + n),
                    None => return 0,
                }
            }
        };
        let norm = normalize_label(&raw_label);
        if norm.is_empty() {
            return 0;
        }
        if let std::collections::hash_map::Entry::Vacant(slot) = refs.entry(norm) {
            added.push(slot.key().clone());
            slot.insert((dest, title));
        }
        end
    }

    fn handle_newline(&mut self) {
        self.pos += 1;
        let last = self.nodes.first().and_then(|r| r.last);
        let mut hard = false;
        let mut soft_strip = false;
        if let Some(l) = last {
            if let Some(INode {
                kind: IKind::Text(t),
                ..
            }) = self.nodes.get_mut(l)
            {
                if t.ends_with(' ') {
                    hard = t.ends_with("  ");
                    let keep = t.trim_end_matches(' ').len();
                    t.truncate(keep);
                    soft_strip = true;
                }
            }
        }
        let _ = soft_strip;
        let node = self.append(if hard { IKind::Hard } else { IKind::Soft });
        self.line_break(node, self.pos);
        let skip = self.rest().chars().take_while(|c| *c == ' ').count();
        self.pos += skip;
    }

    fn handle_backslash(&mut self) {
        self.pos += 1;
        match self.peek() {
            Some('\n') => {
                self.pos += 1;
                let node = self.append(IKind::Hard);
                self.line_break(node, self.pos);
            }
            Some(c) if is_ascii_punct(c) => {
                self.pos += 1;
                self.text(&c.to_string());
            }
            _ => {
                self.text("\\");
            }
        }
    }

    fn handle_backticks(&mut self) {
        let ticks = self.rest().chars().take_while(|c| *c == '`').count();
        let after_open = self.pos + ticks;
        let rest = self.subject.get(after_open..).unwrap_or("");
        let mut i = 0;
        let bytes = rest.as_bytes();
        while i < bytes.len() {
            if bytes.get(i) == Some(&b'`') {
                let run = bytes
                    .get(i..)
                    .map_or(0, |b| b.iter().take_while(|x| **x == b'`').count());
                if run == ticks {
                    let contents = rest.get(..i).unwrap_or("").replace('\n', " ");
                    let literal = if contents.starts_with(' ')
                        && contents.ends_with(' ')
                        && contents.chars().any(|c| c != ' ')
                    {
                        contents.get(1..contents.len() - 1).unwrap_or("").to_owned()
                    } else {
                        contents
                    };
                    self.pos = after_open + i + run;
                    self.append(IKind::Code(literal));
                    return;
                }
                i += run.max(1);
            } else {
                i += 1;
            }
        }
        // A closing run written later makes this a code span.
        self.block_cuts(self.pos, usize::MAX);
        let t = "`".repeat(ticks);
        self.pos = after_open;
        self.text(&t);
    }

    fn handle_autolink(&mut self) -> bool {
        let rest = self.rest();
        // An email or URI cannot hold `<`, `>` or a character up to the
        // space, so the search stops at the first of them: a run of
        // `<` costs one step each, not a scan to the end of the text.
        let end = rest
            .char_indices()
            .skip(1)
            .find(|&(_, c)| c == '>' || c == '<' || c <= ' ')
            .filter(|&(_, c)| c == '>')
            .map(|(i, _)| i);
        let Some(end) = end else {
            return false;
        };
        let inner = rest.get(1..end).unwrap_or("");
        if is_email(inner) {
            let dest = normalize_uri(&format!("mailto:{inner}"));
            let label = inner.to_owned();
            self.pos += end + 1;
            let link = self.append(IKind::Link(dest, String::new()));
            let t = self.new_node(IKind::Text(label));
            self.append_child(link, t);
            return true;
        }
        if is_uri(inner) {
            let dest = normalize_uri(inner);
            let label = inner.to_owned();
            self.pos += end + 1;
            let link = self.append(IKind::Link(dest, String::new()));
            let t = self.new_node(IKind::Text(label));
            self.append_child(link, t);
            return true;
        }
        false
    }

    /// Embedded HTML (`<sub>`, `</sub>`, `<!-- … -->`) becomes a
    /// raw span with the source text.
    fn handle_raw_html(&mut self) -> bool {
        let rest = self.subject.get(self.pos..).unwrap_or("");
        let n = html_inline_len_memo(rest, &mut self.html_close);
        if n == 0 {
            if self.cuts.is_some() && html_inline_open(rest) {
                self.block_cuts(self.pos, usize::MAX);
            }
            return false;
        }
        if self.html {
            // A tag styles (and the policy balances) what follows it.
            self.block_cuts(self.pos, usize::MAX);
        }
        let raw = self.rest().get(..n).unwrap_or("").to_owned();
        self.pos += n;
        self.append(if self.html {
            IKind::Html(raw)
        } else {
            IKind::Raw(raw)
        });
        true
    }

    fn handle_entity(&mut self) -> bool {
        let rest = self.rest();
        if let Some((decoded, len)) = match_entity(rest) {
            self.pos += len;
            self.text(&decoded);
            true
        } else {
            false
        }
    }

    fn add_bracket(&mut self, node: usize, index: usize, image: bool) {
        if let Some(top) = self.brackets.last_mut() {
            top.bracket_after = true;
        }
        self.brackets.push(Bracket {
            node,
            prev_delim: self.delim_top,
            index,
            image,
            active: true,
            bracket_after: false,
        });
    }

    fn handle_close_bracket(&mut self) {
        self.pos += 1;
        let start = self.pos;
        let Some(opener) = self.brackets.last().cloned() else {
            self.text("]");
            return;
        };
        if !opener.active {
            self.brackets.pop();
            self.block_cuts(opener.index, start);
            self.text("]");
            return;
        }
        // A failed `](` may still become a link with text written later
        // (taken as open whenever it fails, a safe superset), as may a `]`
        // that ends the text.
        let open = !matches!(self.peek(), Some(c) if c != '(');
        let save = self.pos;
        let mut matched = false;
        let mut dest = String::new();
        let mut title = String::new();
        if self.peek() == Some('(') {
            self.pos += 1;
            self.spnl();
            if let Some(d) = self.parse_link_destination() {
                let before = self.pos;
                self.spnl();
                let ws_before = self
                    .subject
                    .get(..self.pos)
                    .and_then(|s| s.chars().next_back())
                    .is_some_and(|c| matches!(c, ' ' | '\t' | '\n'));
                let t = if ws_before && self.pos != before {
                    self.parse_link_title()
                } else {
                    None
                };
                self.spnl();
                if self.peek() == Some(')') {
                    self.pos += 1;
                    matched = true;
                    dest = d;
                    title = t.unwrap_or_default();
                }
            }
            if !matched {
                self.pos = save;
            }
        }
        if !matched {
            let before_label = self.pos;
            let n = Self::link_label_len(self.rest());
            let mut ref_label = None;
            if n > 2 {
                ref_label = self
                    .subject
                    .get(before_label..before_label + n)
                    .map(str::to_owned);
            } else if !opener.bracket_after {
                ref_label = self.subject.get(opener.index..start).map(str::to_owned);
            }
            if n == 0 {
                self.pos = save;
            } else {
                self.pos += n;
            }
            if let Some(label) = ref_label {
                if let Some((d, t)) = self.refs.get(&normalize_label(&label)) {
                    dest = d.clone();
                    title = t.clone();
                    matched = true;
                }
            }
            if !matched && n > 0 {
                self.pos = save;
                if n > 2 {
                    // explicit label without a definition: nothing matches
                } else if n > 0 {
                    // empty `[]` without a definition
                }
            }
        }
        if matched {
            let kind = if opener.image {
                IKind::Image(dest, title)
            } else {
                IKind::Link(dest, title)
            };
            let node = self.new_node(kind);
            let mut tmp = self.nodes.get(opener.node).and_then(|n| n.next);
            while let Some(t) = tmp {
                let nx = self.nodes.get(t).and_then(|n| n.next);
                self.append_child(node, t);
                tmp = nx;
            }
            self.append_child(0, node);
            self.process_emphasis(opener.prev_delim);
            self.brackets.pop();
            self.unlink(opener.node);
            if !opener.image {
                for b in &mut self.brackets {
                    if !b.image {
                        b.active = false;
                    }
                }
            }
        } else {
            self.brackets.pop();
            self.block_cuts(opener.index, if open { usize::MAX } else { start });
            self.pos = start;
            self.text("]");
        }
    }

    fn is_special(&self, c: char) -> bool {
        matches!(
            c,
            '\n' | '`' | '[' | ']' | '\\' | '!' | '<' | '&' | '*' | '_'
        ) || (self.gfm && c == '~')
    }

    pub(super) fn parse(mut self) -> Vec<Inline> {
        self.scan();
        self.process_emphasis(None);
        self.collect(0, 0)
    }

    /// [`parse`](Self::parse), and the last place where the inlines of a
    /// paragraph that is still being written can be cut: `(item, at)`, where
    /// `at` is the subject offset of a line start and `item` the index of the
    /// first inline of that line. Whatever is written after the subject, the
    /// inlines of the longer subject are `inlines[..item]` followed by the
    /// inlines of its text from `at` on read alone: no construct open before
    /// `at` (emphasis or strikethrough opener, bracket, code span opener,
    /// embedded HTML, a link destination) can still change, and the line
    /// break before `at` is at the top level.
    pub(super) fn parse_with_cut(mut self) -> (Vec<Inline>, Option<(usize, usize)>) {
        self.cuts = Some(Cuts::default());
        self.scan();
        self.process_emphasis(None);
        let open: Vec<usize> = self.brackets.iter().map(|b| b.index).collect();
        for index in open {
            self.block_cuts(index, usize::MAX);
        }
        let cuts = std::mem::take(&mut self.cuts).unwrap_or_default();
        // Line breaks still at the top level, in order (an emphasis or link
        // that took one in is closed after it).
        let top: Vec<usize> = cuts
            .breaks
            .iter()
            .filter(|(node, _)| self.nodes.get(*node).is_some_and(|n| n.parent == Some(0)))
            .map(|(_, at)| *at)
            .collect();
        // Mark the breaks inside a blocked stretch (a difference array over
        // the sorted break offsets).
        let mut marks = vec![0i64; top.len() + 1];
        for &(from, to) in &cuts.blocked {
            let lo = top.partition_point(|&c| c <= from);
            let hi = top.partition_point(|&c| c <= to);
            if lo < hi {
                if let Some(m) = marks.get_mut(lo) {
                    *m += 1;
                }
                if let Some(m) = marks.get_mut(hi) {
                    *m -= 1;
                }
            }
        }
        let mut depth = 0i64;
        let mut chosen = None;
        for (k, at) in top.iter().enumerate() {
            depth += marks.get(k).copied().unwrap_or(0);
            if depth == 0 {
                chosen = Some((k, *at));
            }
        }
        let items = self.collect(0, 0);
        let cut = chosen.and_then(|(k, at)| {
            let item = items
                .iter()
                .enumerate()
                .filter(|(_, i)| matches!(i, Inline::SoftBreak | Inline::HardBreak))
                .nth(k)?
                .0;
            Some((item + 1, at))
        });
        (items, cut)
    }

    fn scan(&mut self) {
        let mut guard = 0usize;
        while let Some(c) = self.peek() {
            guard += 1;
            if guard > 4 * self.subject.len() + 16 {
                // A reading cut short has no place to cut.
                self.block_cuts(0, usize::MAX);
                break;
            }
            let handled = match c {
                '\n' => {
                    self.handle_newline();
                    true
                }
                '\\' => {
                    self.handle_backslash();
                    true
                }
                '`' => {
                    self.handle_backticks();
                    true
                }
                '*' | '_' => self.handle_delim(c),
                '~' if self.gfm => self.handle_delim(c),
                '[' if self.gfm && footnote_ref_len(self.rest()) > 0 => {
                    // `[^1]` is a footnote reference, not a link.
                    let n = footnote_ref_len(self.rest());
                    let raw = self.rest().get(..n).unwrap_or("").to_owned();
                    self.pos += n;
                    self.append(IKind::Raw(raw));
                    true
                }
                '[' => {
                    self.pos += 1;
                    let n = self.text("[");
                    self.add_bracket(n, self.pos - 1, false);
                    true
                }
                '!' => {
                    if self.rest().starts_with("![") {
                        self.pos += 2;
                        let n = self.text("![");
                        self.add_bracket(n, self.pos - 1, true);
                    } else {
                        self.pos += 1;
                        self.text("!");
                    }
                    true
                }
                ']' => {
                    self.handle_close_bracket();
                    true
                }
                '<' => {
                    self.handle_autolink() || ((self.gfm || self.html) && self.handle_raw_html())
                }
                '&' => self.handle_entity(),
                _ => {
                    let rest = self.rest();
                    let len = rest
                        .char_indices()
                        .find(|(_, ch)| self.is_special(*ch))
                        .map_or(rest.len(), |(i, _)| i);
                    if len > 0 {
                        let s = rest.get(..len).unwrap_or("").to_owned();
                        self.pos += len;
                        self.text(&s);
                        true
                    } else {
                        false
                    }
                }
            };
            if !handled {
                self.pos += c.len_utf8();
                self.text(&c.to_string());
            }
        }
    }

    fn collect(&self, parent: usize, depth: usize) -> Vec<Inline> {
        let mut out: Vec<Inline> = Vec::new();
        let mut cur = self.nodes.get(parent).and_then(|n| n.first);
        while let Some(n) = cur {
            let Some(node) = self.nodes.get(n) else {
                break;
            };
            let kids = || {
                if depth < MAX_DEPTH * 2 {
                    self.collect(n, depth + 1)
                } else {
                    Vec::new()
                }
            };
            let item = match &node.kind {
                IKind::Text(t) => {
                    if let Some(Inline::Text(prev)) = out.last_mut() {
                        prev.push_str(t);
                        cur = node.next;
                        continue;
                    }
                    if t.is_empty() {
                        cur = node.next;
                        continue;
                    }
                    Inline::Text(t.clone())
                }
                IKind::Code(t) => Inline::Code(t.clone()),
                IKind::Soft => Inline::SoftBreak,
                IKind::Hard => Inline::HardBreak,
                IKind::Emph => Inline::Emph(kids()),
                IKind::Strong => Inline::Strong(kids()),
                IKind::Strike => Inline::Strike(kids()),
                IKind::Raw(t) => Inline::Raw(t.clone()),
                IKind::Html(t) => Inline::Html(t.clone()),
                IKind::Link(d, t) => Inline::Link {
                    dest: d.clone(),
                    title: t.clone(),
                    children: kids(),
                },
                IKind::Image(d, t) => Inline::Image {
                    dest: d.clone(),
                    title: t.clone(),
                    children: kids(),
                },
                IKind::Root => Inline::Text(String::new()),
            };
            out.push(item);
            cur = node.next;
        }
        out
    }
}

pub(super) fn is_email(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    if local.is_empty()
        || !local
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".!#$%&'*+/=?^_`{|}~-".contains(c))
    {
        return false;
    }
    !domain.is_empty()
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                && !label.starts_with('-')
                && !label.ends_with('-')
        })
}

pub(super) fn is_uri(s: &str) -> bool {
    let Some((scheme, rest)) = s.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    first_ok
        && (2..=32).contains(&scheme.len())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
        && rest.chars().all(|c| c > ' ' && c != '<' && c != '>')
}

/// Percent-encoding of URLs (like the reference's `mdurl.encode`).
pub(super) fn normalize_uri(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes.get(i).copied().unwrap_or(0);
        if b == b'%'
            && bytes.get(i + 1).is_some_and(u8::is_ascii_hexdigit)
            && bytes.get(i + 2).is_some_and(u8::is_ascii_hexdigit)
        {
            out.push_str(s.get(i..i + 3).unwrap_or(""));
            i += 3;
            continue;
        }
        if b.is_ascii_alphanumeric() || b";/?:@&=+$,-_.!~*'()#".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
        i += 1;
    }
    out
}

/// Backslash escapes and entities.
pub(super) fn unescape_string(s: &str) -> String {
    if !s.contains(['\\', '&']) {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while let Some(c) = peek(s, i) {
        if c == '\\' {
            if let Some(n) = peek(s, i + 1).filter(|n| is_ascii_punct(*n)) {
                out.push(n);
                i += 2;
                continue;
            }
        } else if c == '&' {
            if let Some((decoded, len)) = match_entity(s.get(i..).unwrap_or("")) {
                out.push_str(&decoded);
                i += len;
                continue;
            }
        }
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// `&name;`, `&#123;`, `&#x1F;` at the start of `s`: (text, bytes).
pub(super) fn match_entity(s: &str) -> Option<(String, usize)> {
    let body = s.strip_prefix('&')?;
    // The longest name is 32 bytes, so the `;` must be within the first 33
    // bytes: a run of `&` does not scan to the end of the text.
    let semi = body.bytes().take(33).position(|b| b == b';')?;
    let name = body.get(..semi)?;
    let len = semi + 2;
    if let Some(num) = name.strip_prefix('#') {
        let (digits, radix, max) = match num.strip_prefix(['x', 'X']) {
            Some(h) => (h, 16, 6),
            None => (num, 10, 7),
        };
        if digits.is_empty() || digits.len() > max || !digits.chars().all(|c| c.is_digit(radix)) {
            return None;
        }
        let code = u32::from_str_radix(digits, radix).ok()?;
        let ch = if code == 0 {
            '\u{FFFD}'
        } else {
            char::from_u32(code).unwrap_or('\u{FFFD}')
        };
        return Some((ch.to_string(), len));
    }
    if name.len() < 2
        || name.len() > 32
        || !name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        || !name.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return None;
    }
    named_entity(name).map(|t| (t.to_owned(), len))
}

// ======================================================================
// Link destinations
// ======================================================================

/// Applies the link rule and the image rule of `policy` to a parsed document,
/// in place. A link the policy refuses is replaced by its label (the children
/// stay visible). An image the policy refuses (`allows_image`) becomes its
/// alternative text. Every path that writes a Markdown image (HTML and rich
/// text) calls this one function, so an image has one rule.
pub(super) fn restrict_links(blocks: &mut [MdBlock], policy: &ContentPolicy) {
    for block in blocks {
        match block {
            MdBlock::Paragraph(items) | MdBlock::Heading(_, items) => {
                restrict_inlines(items, policy, 0);
            }
            MdBlock::Quote(body) | MdBlock::Alert(_, body) => restrict_links(body, policy),
            MdBlock::List { items, .. } => {
                for (_, body) in items {
                    restrict_links(body, policy);
                }
            }
            MdBlock::Table { rows, .. } => {
                for cell in rows.iter_mut().flatten() {
                    restrict_inlines(cell, policy, 0);
                }
            }
            MdBlock::Code(..) | MdBlock::Rule | MdBlock::Html(..) => {}
        }
    }
}

fn restrict_inlines(items: &mut Vec<Inline>, policy: &ContentPolicy, depth: usize) {
    if depth > MAX_DEPTH * 2 {
        // The inline parser never nests this deep; whatever does is dropped
        // (rich text drops it at the same depth).
        items.clear();
        return;
    }
    let old = std::mem::take(items);
    for item in old {
        match item {
            Inline::Link {
                dest,
                title,
                mut children,
            } => {
                restrict_inlines(&mut children, policy, depth + 1);
                if policy.allows_link(&dest) {
                    items.push(Inline::Link {
                        dest,
                        title,
                        children,
                    });
                } else {
                    items.extend(children);
                }
            }
            Inline::Image {
                dest,
                title,
                mut children,
            } => {
                restrict_inlines(&mut children, policy, depth + 1);
                if policy.allows_image(&dest) {
                    items.push(Inline::Image {
                        dest,
                        title,
                        children,
                    });
                } else {
                    items.push(Inline::Text(plain(&children)));
                }
            }
            Inline::Emph(mut c) => {
                restrict_inlines(&mut c, policy, depth + 1);
                items.push(Inline::Emph(c));
            }
            Inline::Strong(mut c) => {
                restrict_inlines(&mut c, policy, depth + 1);
                items.push(Inline::Strong(c));
            }
            Inline::Strike(mut c) => {
                restrict_inlines(&mut c, policy, depth + 1);
                items.push(Inline::Strike(c));
            }
            other => items.push(other),
        }
    }
}

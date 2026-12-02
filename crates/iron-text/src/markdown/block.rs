use super::*;
use crate::CellAlign;
use std::collections::HashMap;

// ======================================================================
// Block tree
// ======================================================================

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ListData {
    pub(super) ordered: bool,
    pub(super) bullet: char,
    pub(super) delim: char,
    pub(super) start: u32,
    pub(super) marker_offset: usize,
    pub(super) padding: usize,
    pub(super) tight: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Fence {
    pub(super) ch: char,
    pub(super) len: usize,
    pub(super) offset: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Kind {
    Document,
    Quote,
    List(ListData),
    Item(ListData, Option<bool>),
    Paragraph,
    Heading(u8),
    Code(Option<Fence>, String),
    Rule,
    Table(Vec<CellAlign>, Vec<Vec<String>>),
    /// HTML block of CommonMark type 1 to 7 (the number).
    Html(u8),
}

#[derive(Debug, Clone)]
pub(super) struct Node {
    pub(super) kind: Kind,
    pub(super) parent: Option<usize>,
    pub(super) children: Vec<usize>,
    pub(super) open: bool,
    pub(super) content: String,
    pub(super) start_line: usize,
    pub(super) end_line: usize,
}

pub(super) type RefMap = HashMap<String, (String, String)>;

pub(super) struct BlockParser {
    pub(super) nodes: Vec<Node>,
    pub(super) tip: usize,
    pub(super) oldtip: usize,
    pub(super) line: String,
    pub(super) line_number: usize,
    pub(super) offset: usize,
    pub(super) column: usize,
    pub(super) next_nonspace: usize,
    pub(super) next_nonspace_column: usize,
    pub(super) indent: usize,
    pub(super) indented: bool,
    pub(super) blank: bool,
    pub(super) partially_consumed_tab: bool,
    pub(super) all_closed: bool,
    pub(super) last_matched: usize,
    pub(super) refs: RefMap,
    /// Labels of the definitions found in this text (not in the seed `refs`).
    pub(super) added: Vec<String>,
    pub(super) gfm: bool,
    /// Recognize HTML blocks (CommonMark types 1 to 7). Off, they are text.
    pub(super) html: bool,
    /// The first line continues a top-level paragraph read before (it
    /// opens a paragraph whatever it holds; see `parse_open`).
    pub(super) seeded: bool,
}

pub(super) fn peek(s: &str, i: usize) -> Option<char> {
    s.get(i..).and_then(|r| r.chars().next())
}

pub(super) fn is_space_or_tab(c: Option<char>) -> bool {
    matches!(c, Some(' ' | '\t'))
}

pub(super) fn is_blank(s: &str) -> bool {
    s.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r'))
}

pub(super) fn trim_ws(s: &str) -> &str {
    s.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r'))
}

impl BlockParser {
    pub(super) fn new(gfm: bool, html: bool) -> Self {
        Self {
            nodes: vec![Node {
                kind: Kind::Document,
                parent: None,
                children: Vec::new(),
                open: true,
                content: String::new(),
                start_line: 1,
                end_line: 0,
            }],
            tip: 0,
            oldtip: 0,
            line: String::new(),
            line_number: 0,
            offset: 0,
            column: 0,
            next_nonspace: 0,
            next_nonspace_column: 0,
            indent: 0,
            indented: false,
            blank: false,
            partially_consumed_tab: false,
            all_closed: true,
            last_matched: 0,
            refs: HashMap::new(),
            added: Vec::new(),
            gfm,
            html,
            seeded: false,
        }
    }

    fn depth_of(&self, mut n: usize) -> usize {
        let mut d = 0;
        while let Some(p) = self.nodes.get(n).and_then(|x| x.parent) {
            d += 1;
            n = p;
        }
        d
    }

    fn kind(&self, n: usize) -> &Kind {
        self.nodes.get(n).map_or(&Kind::Document, |x| &x.kind)
    }

    fn last_child(&self, n: usize) -> Option<usize> {
        self.nodes.get(n).and_then(|x| x.children.last().copied())
    }

    fn add_line(&mut self) {
        let mut s = String::new();
        if self.partially_consumed_tab {
            self.offset += 1;
            let n = 4 - (self.column % 4);
            s.extend(std::iter::repeat_n(' ', n));
        }
        s.push_str(self.line.get(self.offset..).unwrap_or(""));
        s.push('\n');
        if let Some(n) = self.nodes.get_mut(self.tip) {
            n.content.push_str(&s);
        }
    }

    fn find_next_nonspace(&mut self) {
        let bytes = self.line.as_bytes();
        let mut i = self.offset;
        let mut cols = self.column;
        loop {
            match bytes.get(i) {
                Some(b' ') => {
                    i += 1;
                    cols += 1;
                }
                Some(b'\t') => {
                    i += 1;
                    cols += 4 - cols % 4;
                }
                _ => break,
            }
        }
        self.blank = i >= bytes.len();
        self.next_nonspace = i;
        self.next_nonspace_column = cols;
        self.indent = cols - self.column;
        self.indented = self.indent >= 4;
    }

    fn advance_next_nonspace(&mut self) {
        self.offset = self.next_nonspace;
        self.column = self.next_nonspace_column;
        self.partially_consumed_tab = false;
    }

    fn advance_offset(&mut self, mut count: usize, columns: bool) {
        while count > 0 {
            let Some(c) = peek(&self.line, self.offset) else {
                break;
            };
            if c == '\t' {
                let to_tab = 4 - self.column % 4;
                if columns {
                    self.partially_consumed_tab = to_tab > count;
                    let adv = to_tab.min(count);
                    self.column += adv;
                    if !self.partially_consumed_tab {
                        self.offset += 1;
                    }
                    count -= adv;
                } else {
                    self.partially_consumed_tab = false;
                    self.column += to_tab;
                    self.offset += 1;
                    count -= 1;
                }
            } else {
                self.partially_consumed_tab = false;
                self.offset += c.len_utf8();
                self.column += 1;
                count -= 1;
            }
        }
    }

    fn can_contain(parent: &Kind, child: &Kind) -> bool {
        match parent {
            Kind::Document | Kind::Quote | Kind::Item(..) => !matches!(child, Kind::Item(..)),
            Kind::List(_) => matches!(child, Kind::Item(..)),
            _ => false,
        }
    }

    fn add_child(&mut self, kind: Kind) -> usize {
        while !Self::can_contain(self.kind(self.tip), &kind) {
            let line = self.line_number.saturating_sub(1);
            self.finalize(self.tip, line);
        }
        let id = self.nodes.len();
        self.nodes.push(Node {
            kind,
            parent: Some(self.tip),
            children: Vec::new(),
            open: true,
            content: String::new(),
            start_line: self.line_number,
            end_line: self.line_number,
        });
        if let Some(p) = self.nodes.get_mut(self.tip) {
            p.children.push(id);
        }
        self.tip = id;
        id
    }

    fn close_unmatched(&mut self) {
        if !self.all_closed {
            while self.oldtip != self.last_matched {
                let parent = self.nodes.get(self.oldtip).and_then(|n| n.parent);
                let line = self.line_number.saturating_sub(1);
                self.finalize(self.oldtip, line);
                match parent {
                    Some(p) => self.oldtip = p,
                    None => break,
                }
            }
            self.all_closed = true;
        }
    }

    fn remove_child(&mut self, node: usize) {
        if let Some(p) = self.nodes.get(node).and_then(|n| n.parent) {
            if let Some(parent) = self.nodes.get_mut(p) {
                parent.children.retain(|c| *c != node);
            }
        }
    }

    fn ends_with_blank_line(&self, siblings: &[usize], i: usize) -> bool {
        match (siblings.get(i), siblings.get(i + 1)) {
            (Some(&a), Some(&b)) => {
                let end = self.nodes.get(a).map_or(0, |n| n.end_line);
                let start = self.nodes.get(b).map_or(0, |n| n.start_line);
                end + 1 != start
            }
            _ => false,
        }
    }

    fn finalize(&mut self, b: usize, line: usize) {
        let parent = self.nodes.get(b).and_then(|n| n.parent);
        if let Some(n) = self.nodes.get_mut(b) {
            n.open = false;
            n.end_line = line;
        }
        let kind = self.kind(b).clone();
        match kind {
            Kind::Paragraph => {
                let mut content = self
                    .nodes
                    .get(b)
                    .map(|n| n.content.clone())
                    .unwrap_or_default();
                let mut had_refs = false;
                // Offset into `content`, copied once at the end.
                let mut from = 0;
                while content.get(from..).is_some_and(|r| r.starts_with('[')) {
                    let used = InlineParser::parse_reference_tracked(
                        content.get(from..).unwrap_or(""),
                        &mut self.refs,
                        self.gfm,
                        &mut self.added,
                    );
                    if used == 0 {
                        break;
                    }
                    from += used;
                    had_refs = true;
                }
                if from > 0 {
                    content = content.get(from..).unwrap_or("").to_owned();
                }
                if had_refs && is_blank(&content) {
                    self.remove_child(b);
                }
                if let Some(n) = self.nodes.get_mut(b) {
                    n.content = content;
                }
            }
            Kind::Code(Some(fence), _) => {
                let content = self
                    .nodes
                    .get(b)
                    .map(|n| n.content.clone())
                    .unwrap_or_default();
                let (first, rest) = match content.find('\n') {
                    Some(i) => (
                        content.get(..i).unwrap_or(""),
                        content.get(i + 1..).unwrap_or(""),
                    ),
                    None => (content.as_str(), ""),
                };
                let info = unescape_string(trim_ws(first));
                let rest = rest.to_owned();
                if let Some(n) = self.nodes.get_mut(b) {
                    n.kind = Kind::Code(Some(fence), info);
                    n.content = rest;
                }
            }
            Kind::Code(None, _) => {
                if let Some(n) = self.nodes.get_mut(b) {
                    let mut s = std::mem::take(&mut n.content);
                    let mut changed = false;
                    while let Some(i) = s.rfind('\n') {
                        if s.get(i + 1..).is_some_and(|r| r.chars().all(|c| c == ' ')) {
                            s.truncate(i);
                            changed = true;
                        } else {
                            break;
                        }
                    }
                    if changed || !s.ends_with('\n') {
                        s.push('\n');
                    }
                    n.content = s;
                }
            }
            Kind::Item(..) => {
                let end = self
                    .last_child(b)
                    .and_then(|c| self.nodes.get(c))
                    .map(|c| c.end_line);
                if let Some(n) = self.nodes.get_mut(b) {
                    n.end_line = end.unwrap_or(n.start_line);
                }
            }
            Kind::List(mut data) => {
                let items = self
                    .nodes
                    .get(b)
                    .map(|n| n.children.clone())
                    .unwrap_or_default();
                let mut tight = true;
                'outer: for (i, &item) in items.iter().enumerate() {
                    if self.ends_with_blank_line(&items, i) {
                        tight = false;
                        break;
                    }
                    let subs = self
                        .nodes
                        .get(item)
                        .map(|n| n.children.clone())
                        .unwrap_or_default();
                    for j in 0..subs.len() {
                        if self.ends_with_blank_line(&subs, j) {
                            tight = false;
                            break 'outer;
                        }
                    }
                }
                data.tight = tight;
                let end = items
                    .last()
                    .and_then(|c| self.nodes.get(*c))
                    .map(|c| c.end_line);
                if let Some(n) = self.nodes.get_mut(b) {
                    n.kind = Kind::List(data);
                    if let Some(end) = end {
                        n.end_line = end;
                    }
                }
            }
            Kind::Html(_) => {
                // The literal has no trailing blank lines (`(\n *)+$`).
                if let Some(n) = self.nodes.get_mut(b) {
                    loop {
                        let kept = n.content.trim_end_matches(' ').len();
                        if n.content.get(..kept).is_some_and(|s| s.ends_with('\n')) {
                            n.content.truncate(kept - 1);
                        } else {
                            break;
                        }
                    }
                }
            }
            Kind::Table(aligns, mut rows) => {
                let content = self
                    .nodes
                    .get(b)
                    .map(|n| n.content.clone())
                    .unwrap_or_default();
                for line in content.lines().filter(|l| !is_blank(l)) {
                    let mut cells = split_row(line);
                    cells.resize(aligns.len(), String::new());
                    rows.push(cells);
                }
                if let Some(n) = self.nodes.get_mut(b) {
                    n.kind = Kind::Table(aligns, rows);
                    n.content.clear();
                }
            }
            _ => {}
        }
        self.tip = parent.unwrap_or(0);
    }

    /// 0 = continues, 1 = did not match, 2 = line consumed (end of fence).
    fn continue_block(&mut self, c: usize) -> u8 {
        match self.kind(c).clone() {
            Kind::Document | Kind::List(_) => 0,
            Kind::Quote => {
                if !self.indented && peek(&self.line, self.next_nonspace) == Some('>') {
                    self.advance_next_nonspace();
                    self.advance_offset(1, false);
                    if is_space_or_tab(peek(&self.line, self.offset)) {
                        self.advance_offset(1, true);
                    }
                    0
                } else {
                    1
                }
            }
            Kind::Item(data, _) => {
                if self.blank {
                    if self.nodes.get(c).is_some_and(|n| n.children.is_empty()) {
                        return 1;
                    }
                    self.advance_next_nonspace();
                } else if self.indent >= data.marker_offset + data.padding {
                    self.advance_offset(data.marker_offset + data.padding, true);
                } else {
                    return 1;
                }
                0
            }
            Kind::Heading(_) | Kind::Rule => 1,
            Kind::Code(Some(fence), _) => {
                let rest = self.line.get(self.next_nonspace..).unwrap_or("");
                let run = rest.chars().take_while(|ch| *ch == fence.ch).count();
                let closing = self.indent <= 3
                    && run >= 3
                    && run >= fence.len
                    && rest
                        .get(run..)
                        .is_some_and(|r| r.chars().all(|ch| ch == ' ' || ch == '\t'));
                if closing {
                    self.finalize(c, self.line_number);
                    return 2;
                }
                let mut i = fence.offset;
                while i > 0 && is_space_or_tab(peek(&self.line, self.offset)) {
                    self.advance_offset(1, true);
                    i -= 1;
                }
                0
            }
            Kind::Code(None, _) => {
                if self.indent >= 4 {
                    self.advance_offset(4, true);
                } else if self.blank {
                    self.advance_next_nonspace();
                } else {
                    return 1;
                }
                0
            }
            Kind::Paragraph => u8::from(self.blank),
            // GFM: a table ends at a blank line or where another block
            // structure starts. A lazy line (indented 4 or more)
            // is still a row.
            Kind::Table(..) => {
                let rest = self.line.get(self.next_nonspace..).unwrap_or("");
                let interrupt = !self.indented && interrupts_table(rest);
                u8::from(self.blank || interrupt)
            }
            // Types 6 and 7 end at a blank line; types 1 to 5 at their end
            // condition (checked when the line is added).
            Kind::Html(t) => u8::from(self.blank && matches!(t, 6 | 7)),
        }
    }

    fn accepts_lines(kind: &Kind) -> bool {
        matches!(
            kind,
            Kind::Paragraph | Kind::Code(..) | Kind::Table(..) | Kind::Html(_)
        )
    }

    /// 0 = nothing, 1 = container opened, 2 = leaf opened.
    fn try_starts(&mut self, container: usize) -> u8 {
        let rest = self.line.get(self.next_nonspace..).unwrap_or("").to_owned();
        let first = rest.chars().next();
        let deep = self.depth_of(container) >= MAX_DEPTH;
        // Quote.
        if !self.indented && first == Some('>') && !deep {
            self.advance_next_nonspace();
            self.advance_offset(1, false);
            if is_space_or_tab(peek(&self.line, self.offset)) {
                self.advance_offset(1, true);
            }
            self.close_unmatched();
            self.add_child(Kind::Quote);
            return 1;
        }
        // ATX heading.
        if !self.indented && first == Some('#') {
            let hashes = rest.chars().take_while(|c| *c == '#').count();
            let after = rest.get(hashes..).unwrap_or("");
            if (1..=6).contains(&hashes) && (after.is_empty() || after.starts_with([' ', '\t'])) {
                self.advance_next_nonspace();
                self.advance_offset(hashes, false);
                let mut content = self.line.get(self.offset..).unwrap_or("").to_owned();
                let t = content.trim_end_matches([' ', '\t']);
                if !t.is_empty() && t.trim_start_matches([' ', '\t']).chars().all(|c| c == '#') {
                    content.clear();
                } else {
                    let stripped = t.trim_end_matches('#');
                    if stripped.len() < t.len() && stripped.ends_with([' ', '\t']) {
                        content = stripped.trim_end_matches([' ', '\t']).to_owned();
                    }
                }
                self.close_unmatched();
                let h = self.add_child(Kind::Heading(hashes as u8));
                if let Some(n) = self.nodes.get_mut(h) {
                    n.content = content;
                }
                let len = self.line.len();
                self.offset = len;
                return 2;
            }
        }
        // Fenced code.
        if !self.indented && matches!(first, Some('`' | '~')) {
            let ch = first.unwrap_or('`');
            let len = rest.chars().take_while(|c| *c == ch).count();
            let info_ok = ch == '~' || !rest.get(len..).unwrap_or("").contains('`');
            if len >= 3 && info_ok {
                self.close_unmatched();
                self.add_child(Kind::Code(
                    Some(Fence {
                        ch,
                        len,
                        offset: self.indent,
                    }),
                    String::new(),
                ));
                self.advance_next_nonspace();
                self.advance_offset(len, false);
                return 2;
            }
        }
        // HTML block (CommonMark "HTML blocks"): the line stays whole, its
        // indentation included.
        if self.html && !self.indented && first == Some('<') {
            let lazy =
                !self.all_closed && !self.blank && matches!(self.kind(self.tip), Kind::Paragraph);
            let in_paragraph = matches!(self.kind(container), Kind::Paragraph);
            if let Some(kind) = html_block_start(&rest, in_paragraph || lazy) {
                self.close_unmatched();
                self.add_child(Kind::Html(kind));
                return 2;
            }
        }
        // Table (GFM): the delimiter row after the header.
        if self.gfm
            && !self.indented
            && matches!(self.kind(container), Kind::Paragraph)
            && container == self.tip
        {
            if let Some(aligns) = delimiter_row(&rest) {
                let content = self
                    .nodes
                    .get(container)
                    .map(|n| n.content.clone())
                    .unwrap_or_default();
                let body = content.trim_end_matches('\n');
                let (before, header) = match body.rfind('\n') {
                    Some(i) => (
                        body.get(..=i).unwrap_or(""),
                        body.get(i + 1..).unwrap_or(""),
                    ),
                    None => ("", body),
                };
                let cells = split_row(header);
                if cells.len() == aligns.len() {
                    self.close_unmatched();
                    let parent = self.nodes.get(container).and_then(|n| n.parent);
                    if before.is_empty() {
                        if let Some(n) = self.nodes.get_mut(container) {
                            n.kind = Kind::Table(aligns, vec![cells]);
                            n.content.clear();
                        }
                    } else {
                        if let Some(n) = self.nodes.get_mut(container) {
                            n.content = before.to_owned();
                        }
                        let line = self.line_number.saturating_sub(1);
                        self.finalize(container, line);
                        self.tip = parent.unwrap_or(0);
                        self.add_child(Kind::Table(aligns, vec![cells]));
                    }
                    let len = self.line.len();
                    self.offset = len;
                    return 2;
                }
            }
        }
        // Setext heading.
        if !self.indented && matches!(self.kind(container), Kind::Paragraph) {
            let t = rest.trim_end_matches([' ', '\t']);
            let level = if !t.is_empty() && t.chars().all(|c| c == '=') {
                Some(1)
            } else if !t.is_empty() && t.chars().all(|c| c == '-') {
                Some(2)
            } else {
                None
            };
            if let Some(level) = level {
                self.close_unmatched();
                let mut content = self
                    .nodes
                    .get(container)
                    .map(|n| n.content.clone())
                    .unwrap_or_default();
                let mut from = 0;
                while content.get(from..).is_some_and(|r| r.starts_with('[')) {
                    let used = InlineParser::parse_reference_tracked(
                        content.get(from..).unwrap_or(""),
                        &mut self.refs,
                        self.gfm,
                        &mut self.added,
                    );
                    if used == 0 {
                        break;
                    }
                    from += used;
                }
                if from > 0 {
                    content = content.get(from..).unwrap_or("").to_owned();
                }
                if !content.is_empty() {
                    if let Some(n) = self.nodes.get_mut(container) {
                        n.kind = Kind::Heading(level);
                        n.content = content;
                    }
                    let len = self.line.len();
                    self.offset = len;
                    return 2;
                }
                if let Some(n) = self.nodes.get_mut(container) {
                    n.content = content;
                }
            }
        }
        // Thematic break.
        if !self.indented && is_thematic_break(&rest) {
            self.close_unmatched();
            self.add_child(Kind::Rule);
            let len = self.line.len();
            self.offset = len;
            return 2;
        }
        // List item.
        if (!self.indented || matches!(self.kind(container), Kind::List(_))) && !deep {
            if let Some(data) = self.parse_list_marker(container) {
                self.close_unmatched();
                let matches_list = match self.kind(self.tip) {
                    Kind::List(l) => {
                        l.ordered == data.ordered
                            && l.bullet == data.bullet
                            && l.delim == data.delim
                    }
                    _ => false,
                };
                if !matches_list {
                    self.add_child(Kind::List(data));
                }
                self.add_child(Kind::Item(data, None));
                return 1;
            }
        }
        // Indented code.
        if self.indented && !matches!(self.kind(self.tip), Kind::Paragraph) && !self.blank {
            self.advance_offset(4, true);
            self.close_unmatched();
            self.add_child(Kind::Code(None, String::new()));
            return 2;
        }
        0
    }

    fn parse_list_marker(&mut self, container: usize) -> Option<ListData> {
        if self.indent >= 4 {
            return None;
        }
        let rest = self.line.get(self.next_nonspace..).unwrap_or("");
        let in_para = matches!(self.kind(container), Kind::Paragraph);
        let first = rest.chars().next()?;
        let (mut data, marker_len) = if matches!(first, '*' | '+' | '-') {
            (
                ListData {
                    ordered: false,
                    bullet: first,
                    delim: ' ',
                    start: 0,
                    marker_offset: 0,
                    padding: 0,
                    tight: true,
                },
                1,
            )
        } else {
            let digits = rest.chars().take_while(char::is_ascii_digit).count();
            if !(1..=9).contains(&digits) {
                return None;
            }
            let delim = rest.get(digits..).and_then(|r| r.chars().next())?;
            if !matches!(delim, '.' | ')') {
                return None;
            }
            let start: u32 = rest.get(..digits)?.parse().ok()?;
            if in_para && start != 1 {
                return None;
            }
            (
                ListData {
                    ordered: true,
                    bullet: ' ',
                    delim,
                    start,
                    marker_offset: 0,
                    padding: 0,
                    tight: true,
                },
                digits + 1,
            )
        };
        let after = rest.get(marker_len..).unwrap_or("");
        let next = after.chars().next();
        if !(next.is_none() || is_space_or_tab(next)) {
            return None;
        }
        if in_para && is_blank(after) {
            return None;
        }
        self.advance_next_nonspace();
        self.advance_offset(marker_len, true);
        let spaces_start_col = self.column;
        let spaces_start_offset = self.offset;
        loop {
            self.advance_offset(1, true);
            let n = peek(&self.line, self.offset);
            if !(self.column - spaces_start_col < 5 && is_space_or_tab(n)) {
                break;
            }
        }
        let blank_item = peek(&self.line, self.offset).is_none();
        let spaces_after = self.column - spaces_start_col;
        if !(1..5).contains(&spaces_after) || blank_item {
            data.padding = marker_len + 1;
            self.column = spaces_start_col;
            self.offset = spaces_start_offset;
            if is_space_or_tab(peek(&self.line, self.offset)) {
                self.advance_offset(1, true);
            }
        } else {
            data.padding = marker_len + spaces_after;
        }
        data.marker_offset = self.indent;
        Some(data)
    }

    fn incorporate_line(&mut self, line: &str) {
        self.line = line.to_owned();
        self.line_number += 1;
        self.offset = 0;
        self.column = 0;
        self.blank = false;
        self.partially_consumed_tab = false;
        if self.seeded && self.line_number == 1 {
            self.find_next_nonspace();
            self.advance_next_nonspace();
            self.add_child(Kind::Paragraph);
            self.add_line();
            return;
        }
        let mut all_matched = true;
        let mut container = 0;
        self.oldtip = self.tip;
        while let Some(last) = self.last_child(container) {
            if !self.nodes.get(last).is_some_and(|n| n.open) {
                break;
            }
            container = last;
            self.find_next_nonspace();
            match self.continue_block(container) {
                0 => {}
                1 => {
                    container = self
                        .nodes
                        .get(container)
                        .and_then(|n| n.parent)
                        .unwrap_or(0);
                    all_matched = false;
                    break;
                }
                _ => return,
            }
        }
        let _ = all_matched;
        self.all_closed = container == self.oldtip;
        self.last_matched = container;
        let mut matched_leaf = !matches!(self.kind(container), Kind::Paragraph)
            && Self::accepts_lines(self.kind(container));
        while !matched_leaf {
            self.find_next_nonspace();
            match self.try_starts(container) {
                1 => container = self.tip,
                2 => {
                    container = self.tip;
                    matched_leaf = true;
                }
                _ => {
                    self.advance_next_nonspace();
                    break;
                }
            }
        }
        if !self.all_closed && !self.blank && matches!(self.kind(self.tip), Kind::Paragraph) {
            self.add_line();
        } else {
            self.close_unmatched();
            let kind = self.kind(container).clone();
            if Self::accepts_lines(&kind) {
                self.add_line();
                // Types 1 to 5 end on the line that holds their end
                // condition, the start line included.
                if let Kind::Html(t) = kind {
                    if html_block_ends(t, self.line.get(self.offset..).unwrap_or("")) {
                        self.finalize(container, self.line_number);
                    }
                }
            } else if self.offset < self.line.len() && !self.blank {
                self.add_child(Kind::Paragraph);
                self.advance_next_nonspace();
                self.add_line();
            }
        }
    }

    pub(super) fn run(mut self, text: &str) -> (Vec<Node>, RefMap, Vec<String>) {
        let text = text.replace('\0', "\u{FFFD}");
        let mut lines: Vec<&str> = Vec::new();
        let mut rest = text.as_str();
        while !rest.is_empty() {
            match rest.find(['\n', '\r']) {
                Some(i) => {
                    lines.push(rest.get(..i).unwrap_or(""));
                    let skip = if rest.get(i..).is_some_and(|r| r.starts_with("\r\n")) {
                        2
                    } else {
                        1
                    };
                    rest = rest.get(i + skip..).unwrap_or("");
                }
                None => {
                    lines.push(rest);
                    rest = "";
                }
            }
        }
        for line in &lines {
            self.incorporate_line(line);
        }
        let total = lines.len();
        loop {
            let tip = self.tip;
            self.finalize(tip, total);
            if tip == 0 {
                break;
            }
        }
        if self.gfm {
            self.mark_tasks();
        }
        (self.nodes, self.refs, self.added)
    }

    /// GFM: `[ ]`/`[x]` at the start of the first paragraph of an item.
    fn mark_tasks(&mut self) {
        for i in 0..self.nodes.len() {
            let Some(Kind::Item(data, None)) = self.nodes.get(i).map(|n| n.kind.clone()) else {
                continue;
            };
            let Some(&first) = self.nodes.get(i).and_then(|n| n.children.first()) else {
                continue;
            };
            let Some(para) = self.nodes.get(first) else {
                continue;
            };
            if para.kind != Kind::Paragraph {
                continue;
            }
            let c = para.content.as_str();
            let checked = if c.starts_with("[ ]") {
                false
            } else if c.starts_with("[x]") || c.starts_with("[X]") {
                true
            } else {
                continue;
            };
            if !matches!(c.get(3..4), Some(" " | "\t")) {
                continue;
            }
            let rest = c.get(4..).unwrap_or("").to_owned();
            if let Some(p) = self.nodes.get_mut(first) {
                p.content = rest;
            }
            if let Some(n) = self.nodes.get_mut(i) {
                n.kind = Kind::Item(data, Some(checked));
            }
        }
    }
}

pub(super) fn is_thematic_break(rest: &str) -> bool {
    let mut ch = None;
    let mut count = 0;
    for c in rest.chars() {
        match c {
            ' ' | '\t' => {}
            '*' | '-' | '_' => {
                if ch.is_some_and(|x| x != c) {
                    return false;
                }
                ch = Some(c);
                count += 1;
            }
            _ => return false,
        }
    }
    count >= 3
}

/// Type (1 to 7) of the HTML block that starts at `rest` (a line from its
/// first non-space character, which is `<`), if one starts. Type 7 cannot
/// interrupt a paragraph (`in_paragraph`).
fn html_block_start(rest: &str, in_paragraph: bool) -> Option<u8> {
    let after = rest.strip_prefix('<')?;
    let ends_name = |s: &str| s.is_empty() || s.starts_with([' ', '\t', '>']);
    let named = |s: &str, names: &[&str]| {
        let (name, n) = tag_name(s)?;
        (names.contains(&name.as_str()) && s.get(n..).is_some_and(ends_name)).then_some(())
    };
    // 1: `<script`, `<pre`, `<textarea` or `<style`, then space, `>` or the end.
    if named(after, &["script", "pre", "textarea", "style"]).is_some() {
        return Some(1);
    }
    if after.starts_with("!--") {
        return Some(2);
    }
    if after.starts_with('?') {
        return Some(3);
    }
    if after.starts_with("![CDATA[") {
        return Some(5);
    }
    if after.starts_with('!')
        && after
            .get(1..)
            .is_some_and(|r| r.starts_with(|c: char| c.is_ascii_alphabetic()))
    {
        return Some(4);
    }
    // 6: a block-level tag name, opening or closing, then space, `>`, `/>` or the end.
    let body = after.strip_prefix('/').unwrap_or(after);
    if let Some((name, n)) = tag_name(body) {
        let tail = body.get(n..).unwrap_or("");
        if BLOCK_TAGS.contains(&name.as_str()) && (ends_name(tail) || tail.starts_with("/>")) {
            return Some(6);
        }
    }
    // 7: a complete open or closing tag alone on the line.
    let len = tag_len(rest);
    if !in_paragraph
        && len > 0
        && rest
            .get(len..)
            .is_some_and(|r| r.trim_matches([' ', '\t']).is_empty())
    {
        return Some(7);
    }
    None
}

/// Does `line` hold the end condition of an HTML block of type `kind`
/// (only types 1 to 5 have one)?
fn html_block_ends(kind: u8, line: &str) -> bool {
    match kind {
        1 => {
            let lower = line.to_ascii_lowercase();
            ["</script>", "</pre>", "</textarea>", "</style>"]
                .iter()
                .any(|end| lower.contains(end))
        }
        2 => line.contains("-->"),
        3 => line.contains("?>"),
        4 => line.contains('>'),
        5 => line.contains("]]>"),
        _ => false,
    }
}

/// Does the line `rest` (from its first non-space character) start a block
/// structure that ends a GFM table: a block quote, an ATX heading, a code
/// fence, a thematic break or a list item?
fn interrupts_table(rest: &str) -> bool {
    let first = rest.chars().next();
    if first == Some('>') {
        return true;
    }
    let ends_here = |after: &str| after.is_empty() || after.starts_with([' ', '\t']);
    let hashes = rest.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) && rest.get(hashes..).is_some_and(ends_here) {
        return true;
    }
    if let Some(ch) = first.filter(|c| matches!(c, '`' | '~')) {
        let run = rest.chars().take_while(|c| *c == ch).count();
        let info = rest.get(run..).unwrap_or("");
        if run >= 3 && (ch == '~' || !info.contains('`')) {
            return true;
        }
    }
    if is_thematic_break(rest) {
        return true;
    }
    if matches!(first, Some('-' | '+' | '*')) && rest.get(1..).is_some_and(ends_here) {
        return true;
    }
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    (1..=9).contains(&digits)
        && rest
            .get(digits..)
            .and_then(|r| r.strip_prefix(['.', ')']))
            .is_some_and(ends_here)
}

/// Table delimiter row (`| :-- | --: |`): alignments.
pub(super) fn delimiter_row(rest: &str) -> Option<Vec<CellAlign>> {
    let t = rest.trim_end_matches([' ', '\t']);
    if !t.contains('|') && !t.contains(':') {
        return None;
    }
    let cells = split_row(t);
    if cells.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    for cell in cells {
        let c = cell.trim();
        let left = c.starts_with(':');
        let right = c.ends_with(':') && c.len() > 1;
        let core = c.trim_start_matches(':').trim_end_matches(':');
        if core.is_empty() || !core.chars().all(|x| x == '-') {
            return None;
        }
        out.push(match (left, right) {
            (true, true) => CellAlign::Center,
            (true, false) => CellAlign::Left,
            (false, true) => CellAlign::Right,
            _ => CellAlign::None,
        });
    }
    Some(out)
}

/// Cells of a table row (`\|` stays literal).
pub(super) fn split_row(line: &str) -> Vec<String> {
    let mut t = trim_ws(line);
    if let Some(s) = t.strip_prefix('|') {
        t = s;
    }
    if t.ends_with('|') && !t.ends_with("\\|") {
        t = t.get(..t.len() - 1).unwrap_or("");
    }
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                cur.push('|');
                chars.next();
            }
            '|' => cells.push(std::mem::take(&mut cur).trim().to_owned()),
            _ => cur.push(c),
        }
    }
    cells.push(cur.trim().to_owned());
    cells
}

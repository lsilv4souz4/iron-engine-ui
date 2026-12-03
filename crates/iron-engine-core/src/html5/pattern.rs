//! # The HTML5 `pattern` attribute
//!
//! A small regular expression engine of our own, to validate form fields
//! without an external dependency. As in `<input pattern>`, the pattern
//! must match the whole value (`^(?:pattern)$`).
//!
//! Supports: literals, `.`, classes `[a-z]` and `[^...]`, `\d \w \s \D \W \S`,
//! metacharacter escapes, groups `(...)` and `(?:...)`, alternation `|`,
//! quantifiers `* + ? {n} {n,} {n,m}` (and the lazy versions with `?`)
//! and anchors `^ $`. There are no backreferences or lookaround. The search has a step
//! limit: a pathological pattern returns "no match" instead of hanging.
//!
//! ```
//! use iron_engine_core::html5::pattern::Pattern;
//!
//! let cep = Pattern::new(r"\d{5}-?\d{3}")?;
//! assert!(cep.matches("01310-100"));
//! assert!(!cep.matches("0131-100"));
//! # Ok::<(), iron_engine_core::html5::pattern::PatternError>(())
//! ```

use std::cell::Cell;

/// Step limit of the backtracking search.
const STEP_LIMIT: u32 = 200_000;

/// Error compiling a pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternError {
    /// Position (in characters) where the error was found.
    pub position: usize,
    /// Short description of the problem.
    pub message: &'static str,
}

impl std::fmt::Display for PatternError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "invalid pattern at position {}: {}",
            self.position, self.message
        )
    }
}

impl std::error::Error for PatternError {}

#[derive(Debug, Clone, PartialEq)]
enum ClassItem {
    Range(char, char),
    Digit(bool),
    Word(bool),
    Space(bool),
}

impl ClassItem {
    fn matches(&self, c: char) -> bool {
        match *self {
            ClassItem::Range(a, b) => a <= c && c <= b,
            ClassItem::Digit(neg) => c.is_ascii_digit() != neg,
            ClassItem::Word(neg) => (c.is_ascii_alphanumeric() || c == '_') != neg,
            ClassItem::Space(neg) => c.is_whitespace() != neg,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Char(char),
    Any,
    Class {
        items: Vec<ClassItem>,
        negated: bool,
    },
    Start,
    End,
    Group(Vec<Vec<Node>>),
    Repeat {
        node: Box<Node>,
        min: u32,
        max: Option<u32>,
        greedy: bool,
    },
}

/// Compiled pattern.
#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    source: String,
    root: Node,
}

impl Pattern {
    /// Compiles `source`.
    pub fn new(source: &str) -> Result<Self, PatternError> {
        let mut parser = Parser {
            chars: source.chars().collect(),
            pos: 0,
        };
        let alt = parser.alternation()?;
        if parser.pos < parser.chars.len() {
            return Err(parser.error("closing parenthesis without an opening one"));
        }
        Ok(Self {
            source: source.to_string(),
            root: Node::Group(alt),
        })
    }

    /// Original text of the pattern.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// `true` when the pattern matches the whole of `text`.
    pub fn matches(&self, text: &str) -> bool {
        let text: Vec<char> = text.chars().collect();
        let m = Matcher {
            text: &text,
            steps: Cell::new(0),
        };
        m.seq(std::slice::from_ref(&self.root), 0, &mut |p| {
            p == text.len()
        })
    }
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
}

impl Parser {
    fn error(&self, message: &'static str) -> PatternError {
        PatternError {
            position: self.pos,
            message,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn alternation(&mut self) -> Result<Vec<Vec<Node>>, PatternError> {
        let mut alts = vec![self.sequence()?];
        while self.eat('|') {
            alts.push(self.sequence()?);
        }
        Ok(alts)
    }

    fn sequence(&mut self) -> Result<Vec<Node>, PatternError> {
        let mut seq = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            let atom = self.atom()?;
            seq.push(self.quantified(atom)?);
        }
        Ok(seq)
    }

    fn atom(&mut self) -> Result<Node, PatternError> {
        let Some(c) = self.peek() else {
            return Err(self.error("unexpected end"));
        };
        self.pos += 1;
        Ok(match c {
            '.' => Node::Any,
            '^' => Node::Start,
            '$' => Node::End,
            '(' => {
                if self.eat('?') && !self.eat(':') {
                    return Err(self.error("only the (?:...) group is supported"));
                }
                let alt = self.alternation()?;
                if !self.eat(')') {
                    return Err(self.error("unclosed group"));
                }
                Node::Group(alt)
            }
            '[' => self.class()?,
            '\\' => match self.escape()? {
                Escaped::Char(c) => Node::Char(c),
                Escaped::Class(item) => Node::Class {
                    items: vec![item],
                    negated: false,
                },
            },
            '*' | '+' | '?' => return Err(self.error("quantifier with nothing before it")),
            c => Node::Char(c),
        })
    }

    fn escape(&mut self) -> Result<Escaped, PatternError> {
        let Some(c) = self.peek() else {
            return Err(self.error("backslash at the end"));
        };
        self.pos += 1;
        Ok(match c {
            'd' => Escaped::Class(ClassItem::Digit(false)),
            'D' => Escaped::Class(ClassItem::Digit(true)),
            'w' => Escaped::Class(ClassItem::Word(false)),
            'W' => Escaped::Class(ClassItem::Word(true)),
            's' => Escaped::Class(ClassItem::Space(false)),
            'S' => Escaped::Class(ClassItem::Space(true)),
            'n' => Escaped::Char('\n'),
            't' => Escaped::Char('\t'),
            'r' => Escaped::Char('\r'),
            c => Escaped::Char(c),
        })
    }

    fn class(&mut self) -> Result<Node, PatternError> {
        let negated = self.eat('^');
        let mut items = Vec::new();
        let mut first = true;
        loop {
            let Some(c) = self.peek() else {
                return Err(self.error("unclosed class"));
            };
            if c == ']' && !first {
                self.pos += 1;
                break;
            }
            first = false;
            self.pos += 1;
            let lo = if c == '\\' {
                match self.escape()? {
                    Escaped::Char(c) => c,
                    Escaped::Class(item) => {
                        items.push(item);
                        continue;
                    }
                }
            } else {
                c
            };
            if self.peek() == Some('-') && self.chars.get(self.pos + 1).is_some_and(|&n| n != ']') {
                self.pos += 1;
                let Some(mut hi) = self.peek() else {
                    return Err(self.error("unclosed class"));
                };
                self.pos += 1;
                if hi == '\\' {
                    match self.escape()? {
                        Escaped::Char(c) => hi = c,
                        Escaped::Class(_) => return Err(self.error("range with a class")),
                    }
                }
                if hi < lo {
                    return Err(self.error("range out of order"));
                }
                items.push(ClassItem::Range(lo, hi));
            } else {
                items.push(ClassItem::Range(lo, lo));
            }
        }
        Ok(Node::Class { items, negated })
    }

    fn number(&mut self) -> Option<u32> {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        self.chars
            .get(start..self.pos)?
            .iter()
            .collect::<String>()
            .parse()
            .ok()
    }

    /// `{n}`, `{n,}` or `{n,m}`; `None` (and position untouched) when it is not one.
    fn braces(&mut self) -> Result<Option<(u32, Option<u32>)>, PatternError> {
        let start = self.pos;
        if !self.eat('{') {
            return Ok(None);
        }
        let Some(min) = self.number() else {
            self.pos = start;
            return Ok(None);
        };
        let max = if self.eat(',') {
            self.number()
        } else {
            Some(min)
        };
        if !self.eat('}') {
            self.pos = start;
            return Ok(None);
        }
        if max.is_some_and(|m| m < min) {
            return Err(self.error("quantifier {n,m} with m < n"));
        }
        Ok(Some((min, max)))
    }

    fn quantified(&mut self, atom: Node) -> Result<Node, PatternError> {
        let (min, max) = match self.peek() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            Some('{') => match self.braces()? {
                Some(q) => {
                    let greedy = !self.eat('?');
                    return Ok(Node::Repeat {
                        node: Box::new(atom),
                        min: q.0,
                        max: q.1,
                        greedy,
                    });
                }
                None => {
                    // A stray `{` is a literal, as in JavaScript.
                    return Ok(atom);
                }
            },
            _ => return Ok(atom),
        };
        self.pos += 1;
        if matches!(atom, Node::Start | Node::End) {
            return Err(self.error("anchor cannot be repeated"));
        }
        let greedy = !self.eat('?');
        Ok(Node::Repeat {
            node: Box::new(atom),
            min,
            max,
            greedy,
        })
    }
}

enum Escaped {
    Char(char),
    Class(ClassItem),
}

struct Matcher<'a> {
    text: &'a [char],
    steps: Cell<u32>,
}

impl Matcher<'_> {
    fn tick(&self) -> bool {
        let n = self.steps.get() + 1;
        self.steps.set(n);
        n <= STEP_LIMIT
    }

    fn seq(&self, nodes: &[Node], pos: usize, k: &mut dyn FnMut(usize) -> bool) -> bool {
        if !self.tick() {
            return false;
        }
        let Some((node, rest)) = nodes.split_first() else {
            return k(pos);
        };
        let here = self.text.get(pos).copied();
        match node {
            Node::Char(c) => here == Some(*c) && self.seq(rest, pos + 1, k),
            Node::Any => here.is_some_and(|c| c != '\n') && self.seq(rest, pos + 1, k),
            Node::Class { items, negated } => {
                here.is_some_and(|c| items.iter().any(|i| i.matches(c)) != *negated)
                    && self.seq(rest, pos + 1, k)
            }
            Node::Start => pos == 0 && self.seq(rest, pos, k),
            Node::End => pos == self.text.len() && self.seq(rest, pos, k),
            Node::Group(alts) => alts
                .iter()
                .any(|alt| self.seq(alt, pos, &mut |p| self.seq(rest, p, &mut *k))),
            Node::Repeat {
                node,
                min,
                max,
                greedy,
            } => self.repeat(node, (*min, *max, *greedy), 0, pos, rest, k),
        }
    }

    fn repeat(
        &self,
        node: &Node,
        q: (u32, Option<u32>, bool),
        count: u32,
        pos: usize,
        rest: &[Node],
        k: &mut dyn FnMut(usize) -> bool,
    ) -> bool {
        let (min, max, greedy) = q;
        let can_more = max.is_none_or(|m| count < m);
        let more = |k: &mut dyn FnMut(usize) -> bool| {
            can_more
                && self.seq(std::slice::from_ref(node), pos, &mut |p| {
                    // An empty iteration only counts while the minimum has not been reached.
                    (p != pos || count < min) && self.repeat(node, q, count + 1, p, rest, &mut *k)
                })
        };
        let rest_now = |k: &mut dyn FnMut(usize) -> bool| count >= min && self.seq(rest, pos, k);
        if greedy {
            more(k) || rest_now(k)
        } else if rest_now(k) {
            true
        } else {
            more(k)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(p: &str, t: &str) -> bool {
        Pattern::new(p).is_ok_and(|p| p.matches(t))
    }

    #[test]
    fn whole_value_must_match() {
        assert!(m("abc", "abc"));
        assert!(!m("abc", "abcd"));
        assert!(!m("b", "abc"));
    }

    #[test]
    fn classes_quantifiers_and_groups() {
        assert!(m(r"\d{3}\.\d{3}\.\d{3}-\d{2}", "123.456.789-09"));
        assert!(m("[A-Z][a-z]+( [A-Z][a-z]+)*", "Ana Maria Souza"));
        assert!(!m("[A-Z][a-z]+( [A-Z][a-z]+)*", "ana"));
        assert!(!m("(?:gato|cão)s?", "cães"));
        assert!(m("(?:gato|cão)s?", "gatos"));
        assert!(m("[^0-9]*", "abc"));
        assert!(!m("[^0-9]*", "a1"));
        assert!(m(r"\w+@\w+\.com", "ana_1@site.com"));
        assert!(m("a{2,}", "aaaa"));
        assert!(!m("a{2,3}", "aaaa"));
        assert!(m("a{,", "a{,"), "unterminated brace is literal");
        assert!(m("x*?y", "xxy"));
        assert!(m("(a?){3}", ""));
        assert!(m("[-a]+", "-a-"));
    }

    #[test]
    fn invalid_patterns_are_errors() {
        for p in ["(", "a)", "[a", "*a", "a{3,1}", "[z-a]", "\\", "(?=a)"] {
            assert!(Pattern::new(p).is_err(), "{p}");
        }
    }

    #[test]
    fn pathological_pattern_stops() {
        assert!(Pattern::new("(a*)*b").is_ok());
        assert!(!m("(a*)*b", &"a".repeat(40)));
    }
}

//! Minimal XML tokenizer for the SVG subset.
//!
//! Borrowing: tokens are slices of the input; only attribute values that
//! contain entity references are decoded into a new `String`. Comments,
//! CDATA sections, processing instructions and the document type
//! declaration are skipped. An internal DTD subset that declares entities
//! (`<!ENTITY`) is rejected, so there is no entity expansion at all; the
//! only references understood are the five predefined entities and numeric
//! character references.

use super::SvgError;
use std::borrow::Cow;

/// A token of the document (text content is skipped by the tokenizer).
#[derive(Debug)]
pub(super) enum Token<'a> {
    /// Start tag; the attributes are left in the tokenizer's buffer.
    Start {
        /// Qualified name of the element.
        name: &'a str,
        /// `<name ... />`.
        self_closing: bool,
    },
    /// End tag `</name>`.
    End {
        /// Qualified name of the element.
        name: &'a str,
    },
}

/// Pull tokenizer over the input text.
pub(super) struct Tokenizer<'a> {
    s: &'a str,
    i: usize,
    /// Raw (still entity-encoded) attributes of the last start tag.
    pub(super) attrs: Vec<(&'a str, &'a str)>,
}

fn xml_err(offset: usize, message: &'static str) -> SvgError {
    SvgError::Xml { offset, message }
}

fn is_name_byte(b: u8) -> bool {
    !(b.is_ascii_whitespace() || matches!(b, b'/' | b'>' | b'<' | b'=' | b'"' | b'\'' | b'&'))
}

impl<'a> Tokenizer<'a> {
    pub(super) fn new(s: &'a str) -> Self {
        Self {
            s,
            i: 0,
            attrs: Vec::new(),
        }
    }

    /// Current byte offset (for error messages).
    pub(super) fn offset(&self) -> usize {
        self.i
    }

    fn peek(&self) -> Option<u8> {
        self.s.as_bytes().get(self.i).copied()
    }

    fn rest(&self) -> &'a str {
        self.s.get(self.i..).unwrap_or("")
    }

    fn starts_with(&self, p: &str) -> bool {
        self.rest().starts_with(p)
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(|b| b.is_ascii_whitespace()) {
            self.i += 1;
        }
    }

    /// Advances past the next occurrence of `end`.
    fn skip_past(&mut self, end: &str, what: &'static str) -> Result<(), SvgError> {
        match self.rest().find(end) {
            Some(at) => {
                self.i += at + end.len();
                Ok(())
            }
            None => Err(xml_err(self.i, what)),
        }
    }

    fn name(&mut self) -> Result<&'a str, SvgError> {
        let start = self.i;
        while self.peek().is_some_and(is_name_byte) {
            self.i += 1;
        }
        match self.s.get(start..self.i) {
            Some(n) if !n.is_empty() => Ok(n),
            _ => Err(xml_err(start, "expected a name")),
        }
    }

    /// Skips `<!DOCTYPE ...>`, rejecting entity declarations.
    fn skip_doctype(&mut self) -> Result<(), SvgError> {
        let start = self.i;
        let mut depth = 0usize;
        while let Some(b) = self.peek() {
            match b {
                b'"' | b'\'' => {
                    self.i += 1;
                    let q = if b == b'"' { "\"" } else { "'" };
                    self.skip_past(q, "unterminated literal in DOCTYPE")?;
                    continue;
                }
                b'[' => depth += 1,
                b']' => depth = depth.saturating_sub(1),
                b'<' if self.starts_with("<!ENTITY") => return Err(SvgError::EntityDeclaration),
                b'<' if self.starts_with("<!--") => {
                    self.skip_past("-->", "unterminated comment")?;
                    continue;
                }
                b'>' if depth == 0 => {
                    self.i += 1;
                    return Ok(());
                }
                _ => {}
            }
            self.i += 1;
        }
        Err(xml_err(start, "unterminated DOCTYPE"))
    }

    /// Next start or end tag, or `None` at the end of the input.
    pub(super) fn next_token(&mut self) -> Result<Option<Token<'a>>, SvgError> {
        loop {
            // Text content is not used by the supported subset.
            match self.rest().find('<') {
                Some(at) => self.i += at,
                None => {
                    self.i = self.s.len();
                    return Ok(None);
                }
            }
            if self.starts_with("<!--") {
                self.skip_past("-->", "unterminated comment")?;
            } else if self.starts_with("<![CDATA[") {
                self.skip_past("]]>", "unterminated CDATA section")?;
            } else if self.starts_with("<!DOCTYPE") {
                self.skip_doctype()?;
            } else if self.starts_with("<!") {
                return Err(xml_err(self.i, "unsupported markup declaration"));
            } else if self.starts_with("<?") {
                self.skip_past("?>", "unterminated processing instruction")?;
            } else if self.starts_with("</") {
                self.i += 2;
                let name = self.name()?;
                self.skip_ws();
                if self.peek() != Some(b'>') {
                    return Err(xml_err(self.i, "expected '>' in end tag"));
                }
                self.i += 1;
                return Ok(Some(Token::End { name }));
            } else {
                self.i += 1;
                return self.start_tag().map(Some);
            }
        }
    }

    fn start_tag(&mut self) -> Result<Token<'a>, SvgError> {
        let name = self.name()?;
        self.attrs.clear();
        loop {
            let had_ws = self.peek().is_some_and(|b| b.is_ascii_whitespace());
            self.skip_ws();
            match self.peek() {
                None => return Err(xml_err(self.i, "unterminated start tag")),
                Some(b'>') => {
                    self.i += 1;
                    return Ok(Token::Start {
                        name,
                        self_closing: false,
                    });
                }
                Some(b'/') => {
                    if self.s.as_bytes().get(self.i + 1) != Some(&b'>') {
                        return Err(xml_err(self.i, "expected '/>'"));
                    }
                    self.i += 2;
                    return Ok(Token::Start {
                        name,
                        self_closing: true,
                    });
                }
                Some(_) if !had_ws => {
                    return Err(xml_err(self.i, "expected whitespace before attribute"))
                }
                Some(_) => {}
            }
            let attr = self.name()?;
            self.skip_ws();
            if self.peek() != Some(b'=') {
                return Err(xml_err(self.i, "expected '=' after attribute name"));
            }
            self.i += 1;
            self.skip_ws();
            let quote = match self.peek() {
                Some(q @ (b'"' | b'\'')) => q,
                _ => return Err(xml_err(self.i, "expected a quoted attribute value")),
            };
            self.i += 1;
            let start = self.i;
            let len = self
                .rest()
                .bytes()
                .position(|b| b == quote || b == b'<')
                .ok_or_else(|| xml_err(start, "unterminated attribute value"))?;
            self.i += len;
            if self.peek() != Some(quote) {
                return Err(xml_err(self.i, "'<' in attribute value"));
            }
            let value = self.s.get(start..self.i).unwrap_or("");
            self.i += 1;
            self.attrs.push((attr, value));
        }
    }
}

/// Decodes the predefined entities and character references of `raw`.
pub(super) fn decode(raw: &str) -> Result<Cow<'_, str>, SvgError> {
    if !raw.contains('&') {
        return Ok(Cow::Borrowed(raw));
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(rest.get(..at).unwrap_or(""));
        let after = rest.get(at + 1..).unwrap_or("");
        let end = after
            .bytes()
            .take(12)
            .position(|b| b == b';')
            .ok_or(SvgError::Xml {
                offset: 0,
                message: "unterminated entity reference",
            })?;
        let name = after.get(..end).unwrap_or("");
        let ch = match name {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => {
                let code = if let Some(hex) = name.strip_prefix("#x") {
                    u32::from_str_radix(hex, 16).ok()
                } else if let Some(dec) = name.strip_prefix('#') {
                    dec.parse::<u32>().ok()
                } else {
                    None
                };
                code.and_then(char::from_u32).filter(|c| *c != '\0')
            }
        };
        let ch = ch.ok_or(SvgError::Xml {
            offset: 0,
            message: "unknown entity reference",
        })?;
        out.push(ch);
        rest = after.get(end + 1..).unwrap_or("");
    }
    out.push_str(rest);
    Ok(Cow::Owned(out))
}

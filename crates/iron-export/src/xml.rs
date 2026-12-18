//! The small XML helpers of the text manifests (MSIX, and later Apple's
//! property lists): escaping, and a well-formedness check the tests run on
//! every document written here.

/// Escapes `text` for an attribute value or element content.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// Why a document is not well-formed XML, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlWellFormedError {
    /// Byte offset in the document where the fault was found.
    pub offset: usize,
    /// What is wrong.
    pub reason: XmlWellFormedReason,
}

/// What [`check_well_formed`] found wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum XmlWellFormedReason {
    /// `<?xml` without `?>`.
    UnterminatedDeclaration,
    /// No root element where one must start.
    ExpectedRoot,
    /// Something other than spaces and comments after the root element.
    ContentAfterRoot,
    /// `<!--` without `-->`.
    UnterminatedComment,
    /// No element or attribute name where one must be.
    ExpectedName,
    /// The same attribute twice on one element.
    DuplicateAttribute(String),
    /// An attribute without `=`.
    ExpectedEquals,
    /// An attribute value without quotes.
    ExpectedQuotedValue,
    /// An attribute value without its closing quote.
    UnterminatedAttributeValue,
    /// `<` inside an attribute value.
    LessThanInAttribute,
    /// The element is never closed.
    Unclosed(String),
    /// An end tag that closes another element.
    MismatchedEnd {
        /// The name in the end tag.
        found: String,
        /// The element that is open.
        open: String,
    },
    /// An end tag without `>`.
    ExpectedGreaterThan,
    /// `&` without `;`.
    AmpersandWithoutSemicolon,
    /// An entity that is not one of the five predefined ones nor a
    /// character reference.
    UnknownEntity(String),
    /// `]]>` in character data.
    CdataEndInText,
}

impl std::fmt::Display for XmlWellFormedReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnterminatedDeclaration => f.write_str("unterminated XML declaration"),
            Self::ExpectedRoot => f.write_str("expected the root element"),
            Self::ContentAfterRoot => f.write_str("content after the root element"),
            Self::UnterminatedComment => f.write_str("unterminated comment"),
            Self::ExpectedName => f.write_str("expected a name"),
            Self::DuplicateAttribute(name) => write!(f, "attribute {name} twice"),
            Self::ExpectedEquals => f.write_str("expected '='"),
            Self::ExpectedQuotedValue => f.write_str("expected a quoted value"),
            Self::UnterminatedAttributeValue => f.write_str("unterminated attribute value"),
            Self::LessThanInAttribute => f.write_str("'<' in an attribute value"),
            Self::Unclosed(name) => write!(f, "<{name}> is not closed"),
            Self::MismatchedEnd { found, open } => write!(f, "</{found}> closes <{open}>"),
            Self::ExpectedGreaterThan => f.write_str("expected '>'"),
            Self::AmpersandWithoutSemicolon => f.write_str("'&' without ';'"),
            Self::UnknownEntity(entity) => write!(f, "unknown entity &{entity};"),
            Self::CdataEndInText => f.write_str("']]>' in text"),
        }
    }
}

impl std::fmt::Display for XmlWellFormedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at byte {}", self.reason, self.offset)
    }
}

impl std::error::Error for XmlWellFormedError {}

/// Checks that `doc` is well-formed XML in the subset this crate writes:
/// an optional `<?xml ...?>` declaration, one root element, elements with
/// quoted attributes (no attribute twice), text, comments, the five
/// predefined entities and numeric character references. Returns what is
/// wrong and where. Not a validating parser: schemas are the stores'.
pub fn check_well_formed(doc: &str) -> Result<(), XmlWellFormedError> {
    let mut p = Parser { s: doc, at: 0 };
    p.skip_space();
    if p.rest().starts_with("<?xml") {
        let end = p
            .rest()
            .find("?>")
            .ok_or_else(|| p.error(XmlWellFormedReason::UnterminatedDeclaration))?;
        p.at += end + 2;
    }
    p.skip_misc()?;
    if !p.rest().starts_with('<') {
        return Err(p.error(XmlWellFormedReason::ExpectedRoot));
    }
    p.element()?;
    p.skip_misc()?;
    if p.at != doc.len() {
        return Err(p.error(XmlWellFormedReason::ContentAfterRoot));
    }
    Ok(())
}

struct Parser<'a> {
    s: &'a str,
    at: usize,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        self.s.get(self.at..).unwrap_or_default()
    }

    fn error(&self, reason: XmlWellFormedReason) -> XmlWellFormedError {
        XmlWellFormedError {
            offset: self.at,
            reason,
        }
    }

    fn skip_space(&mut self) {
        let rest = self.rest();
        self.at += rest.len() - rest.trim_start().len();
    }

    /// Spaces and comments around the root element.
    fn skip_misc(&mut self) -> Result<(), XmlWellFormedError> {
        loop {
            self.skip_space();
            if self.rest().starts_with("<!--") {
                self.comment()?;
            } else {
                return Ok(());
            }
        }
    }

    fn comment(&mut self) -> Result<(), XmlWellFormedError> {
        let end = self
            .rest()
            .find("-->")
            .ok_or_else(|| self.error(XmlWellFormedReason::UnterminatedComment))?;
        self.at += end + 3;
        Ok(())
    }

    fn name(&mut self) -> Result<&'a str, XmlWellFormedError> {
        let rest = self.rest();
        let len = rest
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, ':' | '_' | '-' | '.')))
            .unwrap_or(rest.len());
        let name = rest.get(..len).unwrap_or_default();
        if name.is_empty()
            || name
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit() || c == '-' || c == '.')
        {
            return Err(self.error(XmlWellFormedReason::ExpectedName));
        }
        self.at += len;
        Ok(name)
    }

    fn element(&mut self) -> Result<(), XmlWellFormedError> {
        self.at += 1; // '<'
        let name = self.name()?.to_owned();
        let mut seen: Vec<String> = Vec::new();
        loop {
            self.skip_space();
            let rest = self.rest();
            if rest.starts_with("/>") {
                self.at += 2;
                return Ok(());
            }
            if rest.starts_with('>') {
                self.at += 1;
                break;
            }
            let attr = self.name()?.to_owned();
            if seen.contains(&attr) {
                return Err(self.error(XmlWellFormedReason::DuplicateAttribute(attr)));
            }
            seen.push(attr);
            self.skip_space();
            if !self.rest().starts_with('=') {
                return Err(self.error(XmlWellFormedReason::ExpectedEquals));
            }
            self.at += 1;
            self.skip_space();
            let quote = self
                .rest()
                .chars()
                .next()
                .filter(|c| *c == '"' || *c == '\'')
                .ok_or_else(|| self.error(XmlWellFormedReason::ExpectedQuotedValue))?;
            self.at += 1;
            let end = self
                .rest()
                .find(quote)
                .ok_or_else(|| self.error(XmlWellFormedReason::UnterminatedAttributeValue))?;
            let value = self.rest().get(..end).unwrap_or_default().to_owned();
            if value.contains('<') {
                return Err(self.error(XmlWellFormedReason::LessThanInAttribute));
            }
            self.text(&value)?;
            self.at += end + 1;
        }
        // Content up to the matching end tag.
        loop {
            let rest = self.rest();
            let lt = rest
                .find('<')
                .ok_or_else(|| self.error(XmlWellFormedReason::Unclosed(name.clone())))?;
            let text = rest.get(..lt).unwrap_or_default().to_owned();
            self.text(&text)?;
            self.at += lt;
            let rest = self.rest();
            if rest.starts_with("</") {
                self.at += 2;
                let end = self.name()?;
                if end != name {
                    return Err(self.error(XmlWellFormedReason::MismatchedEnd {
                        found: end.to_owned(),
                        open: name,
                    }));
                }
                self.skip_space();
                if !self.rest().starts_with('>') {
                    return Err(self.error(XmlWellFormedReason::ExpectedGreaterThan));
                }
                self.at += 1;
                return Ok(());
            }
            if rest.starts_with("<!--") {
                self.comment()?;
            } else {
                self.element()?;
            }
        }
    }

    /// Character data: `&` only as an entity, no `>` after `]]`.
    fn text(&self, text: &str) -> Result<(), XmlWellFormedError> {
        let mut rest = text;
        while let Some(amp) = rest.find('&') {
            let after = rest.get(amp + 1..).unwrap_or_default();
            let semi = after
                .find(';')
                .ok_or_else(|| self.error(XmlWellFormedReason::AmpersandWithoutSemicolon))?;
            let entity = after.get(..semi).unwrap_or_default();
            let known = matches!(entity, "amp" | "lt" | "gt" | "quot" | "apos")
                || entity
                    .strip_prefix("#x")
                    .is_some_and(|h| !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()))
                || entity
                    .strip_prefix('#')
                    .is_some_and(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()));
            if !known {
                return Err(self.error(XmlWellFormedReason::UnknownEntity(entity.to_owned())));
            }
            rest = after.get(semi + 1..).unwrap_or_default();
        }
        if text.contains("]]>") {
            return Err(self.error(XmlWellFormedReason::CdataEndInText));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{check_well_formed, escape, XmlWellFormedError, XmlWellFormedReason};

    #[test]
    fn escape_covers_the_five_entities() {
        assert_eq!(escape(r#"a<b>&"c"'"#), "a&lt;b&gt;&amp;&quot;c&quot;&apos;");
        assert!(check_well_formed(&format!("<a b=\"{}\"/>", escape("<&\"'>"))).is_ok());
    }

    #[test]
    fn well_formed_documents_pass() {
        for doc in [
            "<a/>",
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<a x='1' y=\"2\">t &amp; &#38; &#x26;<b/><!-- c --></a>\n",
            "<p:a xmlns:p=\"u\"><p:b>text</p:b></p:a>",
        ] {
            assert_eq!(check_well_formed(doc), Ok(()), "{doc}");
        }
    }

    #[test]
    fn broken_documents_are_refused() {
        for doc in [
            "",
            "<a>",
            "<a></b>",
            "<a x=1/>",
            "<a x=\"1\" x=\"2\"/>",
            "<a>&nbsp;</a>",
            "<a>& </a>",
            "<a/><b/>",
            "<a x=\"<\"/>",
            "text",
        ] {
            assert!(check_well_formed(doc).is_err(), "{doc:?}");
        }
    }

    #[test]
    fn xml_well_formed_error_says_what_and_where() {
        let err = check_well_formed("<a></b>").err();
        assert_eq!(
            err,
            Some(XmlWellFormedError {
                offset: 6,
                reason: XmlWellFormedReason::MismatchedEnd {
                    found: "b".into(),
                    open: "a".into(),
                },
            })
        );
        assert_eq!(
            err.map(|e| e.to_string()).as_deref(),
            Some("</b> closes <a> at byte 6")
        );
        let err = check_well_formed("<a x=\"1\" x=\"2\"/>").err();
        assert_eq!(
            err.as_ref().map(|e| &e.reason),
            Some(&XmlWellFormedReason::DuplicateAttribute("x".into()))
        );
        assert_eq!(
            err.map(|e| e.to_string()).as_deref(),
            Some("attribute x twice at byte 10")
        );
    }
}

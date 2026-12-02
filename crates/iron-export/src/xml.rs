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

/// Checks that `doc` is well-formed XML in the subset this crate writes:
/// an optional `<?xml ...?>` declaration, one root element, elements with
/// quoted attributes (no attribute twice), text, comments, the five
/// predefined entities and numeric character references. Returns what is
/// wrong and where. Not a validating parser: schemas are the stores'.
pub fn check_well_formed(doc: &str) -> Result<(), String> {
    let mut p = Parser { s: doc, at: 0 };
    p.skip_space();
    if p.rest().starts_with("<?xml") {
        p.at += p.rest().find("?>").ok_or("unterminated XML declaration")? + 2;
    }
    p.skip_misc()?;
    if !p.rest().starts_with('<') {
        return Err(p.error("expected the root element"));
    }
    p.element()?;
    p.skip_misc()?;
    if p.at != doc.len() {
        return Err(p.error("content after the root element"));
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

    fn error(&self, what: &str) -> String {
        format!("{what} at byte {}", self.at)
    }

    fn skip_space(&mut self) {
        let rest = self.rest();
        self.at += rest.len() - rest.trim_start().len();
    }

    /// Spaces and comments around the root element.
    fn skip_misc(&mut self) -> Result<(), String> {
        loop {
            self.skip_space();
            if self.rest().starts_with("<!--") {
                self.comment()?;
            } else {
                return Ok(());
            }
        }
    }

    fn comment(&mut self) -> Result<(), String> {
        let end = self
            .rest()
            .find("-->")
            .ok_or_else(|| self.error("unterminated comment"))?;
        self.at += end + 3;
        Ok(())
    }

    fn name(&mut self) -> Result<&'a str, String> {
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
            return Err(self.error("expected a name"));
        }
        self.at += len;
        Ok(name)
    }

    fn element(&mut self) -> Result<(), String> {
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
                return Err(self.error(&format!("attribute {attr} twice")));
            }
            seen.push(attr);
            self.skip_space();
            if !self.rest().starts_with('=') {
                return Err(self.error("expected '='"));
            }
            self.at += 1;
            self.skip_space();
            let quote = self
                .rest()
                .chars()
                .next()
                .filter(|c| *c == '"' || *c == '\'')
                .ok_or_else(|| self.error("expected a quoted value"))?;
            self.at += 1;
            let end = self
                .rest()
                .find(quote)
                .ok_or_else(|| self.error("unterminated attribute value"))?;
            let value = self.rest().get(..end).unwrap_or_default().to_owned();
            if value.contains('<') {
                return Err(self.error("'<' in an attribute value"));
            }
            self.text(&value)?;
            self.at += end + 1;
        }
        // Content up to the matching end tag.
        loop {
            let rest = self.rest();
            let lt = rest
                .find('<')
                .ok_or_else(|| self.error(&format!("<{name}> is not closed")))?;
            let text = rest.get(..lt).unwrap_or_default().to_owned();
            self.text(&text)?;
            self.at += lt;
            let rest = self.rest();
            if rest.starts_with("</") {
                self.at += 2;
                let end = self.name()?;
                if end != name {
                    return Err(self.error(&format!("</{end}> closes <{name}>")));
                }
                self.skip_space();
                if !self.rest().starts_with('>') {
                    return Err(self.error("expected '>'"));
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
    fn text(&self, text: &str) -> Result<(), String> {
        let mut rest = text;
        while let Some(amp) = rest.find('&') {
            let after = rest.get(amp + 1..).unwrap_or_default();
            let semi = after
                .find(';')
                .ok_or_else(|| self.error("'&' without ';'"))?;
            let entity = after.get(..semi).unwrap_or_default();
            let known = matches!(entity, "amp" | "lt" | "gt" | "quot" | "apos")
                || entity
                    .strip_prefix("#x")
                    .is_some_and(|h| !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()))
                || entity
                    .strip_prefix('#')
                    .is_some_and(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()));
            if !known {
                return Err(self.error(&format!("unknown entity &{entity};")));
            }
            rest = after.get(semi + 1..).unwrap_or_default();
        }
        if text.contains("]]>") {
            return Err(self.error("']]>' in text"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{check_well_formed, escape};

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
}

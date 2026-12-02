//! The filter of HTML inside Markdown.
//!
//! It reads HTML with the crate's own tolerant reader (the `Lexer` of
//! `html.rs` in its embedded mode) and writes it again, keeping only what the
//! [`ContentPolicy`] allows. The output is built from parts the filter checks,
//! never copied from the input:
//!
//! - an element is written only if its name is allowed (a valid name, so it
//!   cannot carry markup), and an element left open is closed at the end;
//! - an attribute is written only if the policy allows it for that element,
//!   with a double-quoted, escaped value; a URL attribute must pass the link
//!   rule on its decoded value, and the `src`/`srcset` of an `img` must pass
//!   the image rule ([`ContentPolicy::allows_image`]); `style` is reduced to a
//!   valid `color`. An attribute outside the list of URL attributes is not
//!   read as a URL (see [`ContentPolicy::allow_html_attribute`]);
//! - text keeps its entities but loses every `<` and `>`;
//! - the content of a `script` or `style` element that is not allowed is
//!   dropped, and the text of any other filtered element stays as text.
//!
//! Nothing here fails or recurses: open elements are limited to
//! [`MAX_OPEN`] (an element past the limit is dropped, its content stays as
//! text), so the work is linear in the size of the input.

use crate::html::{color_css, escape_attr, style_color, Lexer, Tok};
use crate::ContentPolicy;

/// Most elements the filter keeps open at once (the same limit as the HTML
/// reader's inline nesting).
const MAX_OPEN: usize = 128;

/// Elements without content (no end tag).
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// Attributes that hold one URL: the link rule decides.
const URL_ATTRS: &[&str] = &[
    "action",
    "background",
    "cite",
    "data",
    "formaction",
    "href",
    "longdesc",
    "poster",
    "src",
    "xlink:href",
];

/// A running filter. One per block of HTML, or one per paragraph whose inline
/// HTML comes tag by tag.
pub(crate) struct HtmlFilter<'p> {
    policy: &'p ContentPolicy,
    /// Every well-formed element and attribute passes (the rich-text reader
    /// of the `Raw` mode); the link rule and the removal of `script` and
    /// `style` stay.
    permissive: bool,
    open: Vec<String>,
    /// Name of the dropped `script`/`style` whose content is being hidden.
    hidden: Option<String>,
}

impl<'p> HtmlFilter<'p> {
    pub(crate) fn new(policy: &'p ContentPolicy, permissive: bool) -> Self {
        Self {
            policy,
            permissive,
            open: Vec::new(),
            hidden: None,
        }
    }

    /// Is the content of a dropped `script` or `style` being hidden? Text
    /// that comes between two `feed` calls must be dropped too.
    pub(crate) fn is_hidden(&self) -> bool {
        self.hidden.is_some()
    }

    /// Filters `src` and appends the result to `out`.
    pub(crate) fn feed(&mut self, src: &str, out: &mut String) {
        let mut lexer = Lexer::embedded(src);
        while let Some(tok) = lexer.next_token() {
            match tok {
                Tok::Text(text) => {
                    if self.hidden.is_none() {
                        self.text(text, out);
                    }
                }
                Tok::Start {
                    name,
                    attrs,
                    self_closing,
                } => self.start(&name, &attrs, self_closing, out),
                Tok::End(name) => self.end(&name, out),
            }
        }
    }

    /// Closes what is still open and stops hiding.
    pub(crate) fn finish(&mut self, out: &mut String) {
        while let Some(name) = self.open.pop() {
            out.push_str("</");
            out.push_str(&name);
            out.push('>');
        }
        self.hidden = None;
    }

    fn text(&self, text: &str, out: &mut String) {
        if matches!(
            self.open.last().map(String::as_str),
            Some("script" | "style")
        ) {
            // Only an app that allowed the element gets here. The reader ends
            // the text at the closing tag; `<!--` is broken so it cannot
            // change how a browser reads the element.
            out.push_str(&text.replace("<!--", "<\\!--"));
            return;
        }
        for c in text.chars() {
            match c {
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                _ => out.push(c),
            }
        }
    }

    fn element_allowed(&self, name: &str) -> bool {
        if self.permissive {
            let plain = name.starts_with(|c: char| c.is_ascii_alphabetic())
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
            plain && !matches!(name, "script" | "style")
        } else {
            self.policy.allows_html_element(name)
        }
    }

    fn start(
        &mut self,
        name: &str,
        attrs: &[(String, String)],
        self_closing: bool,
        out: &mut String,
    ) {
        if self.hidden.is_some() {
            return;
        }
        if !self.element_allowed(name) {
            if matches!(name, "script" | "style") && !self_closing {
                self.hidden = Some(name.to_owned());
            }
            return;
        }
        let void = VOID.contains(&name);
        if !void && self.open.len() >= MAX_OPEN {
            // Past the limit: the tag is dropped, its content stays as text.
            return;
        }
        out.push('<');
        out.push_str(name);
        self.attributes(name, attrs, out);
        if void {
            out.push_str(" />");
        } else if self_closing {
            // `<div/>` is an open tag in HTML; written as an empty element.
            out.push_str("></");
            out.push_str(name);
            out.push('>');
        } else {
            out.push('>');
            self.open.push(name.to_owned());
        }
    }

    fn end(&mut self, name: &str, out: &mut String) {
        if let Some(hidden) = &self.hidden {
            if hidden == name {
                self.hidden = None;
            }
            return;
        }
        let Some(at) = self.open.iter().rposition(|open| open == name) else {
            return;
        };
        while self.open.len() > at {
            if let Some(open) = self.open.pop() {
                out.push_str("</");
                out.push_str(&open);
                out.push('>');
            }
        }
    }

    fn attributes(&self, element: &str, attrs: &[(String, String)], out: &mut String) {
        let mut seen: Vec<&str> = Vec::new();
        for (key, value) in attrs {
            // The first of a repeated attribute wins, as in a browser.
            if seen.contains(&key.as_str()) {
                continue;
            }
            seen.push(key);
            let name_ok = key.starts_with(|c: char| c.is_ascii_alphabetic())
                && key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'));
            if !name_ok || !(self.permissive || self.policy.allows_html_attribute(element, key)) {
                continue;
            }
            let Some(value) = self.value(element, key, value) else {
                continue;
            };
            out.push(' ');
            out.push_str(key);
            out.push_str("=\"");
            escape_attr(&value, out);
            out.push('"');
        }
    }

    /// Is this URL allowed in this attribute of this element? An image source
    /// (`src` or `srcset` of `img`) follows the image rule; every other URL
    /// follows the link rule. The one place that chooses between them.
    fn url_allowed(&self, element: &str, key: &str, url: &str) -> bool {
        if element.eq_ignore_ascii_case("img") && matches!(key, "src" | "srcset") {
            self.policy.allows_image(url)
        } else {
            self.policy.allows_link(url)
        }
    }

    /// The value to write for an allowed attribute, or `None` to drop it.
    fn value(&self, element: &str, key: &str, value: &str) -> Option<String> {
        if key == "style" {
            return style_color(value).map(|color| format!("color:{}", color_css(color)));
        }
        if key == "srcset" {
            // One URL per candidate; one refused URL drops the attribute.
            let all_ok = value
                .split(',')
                .filter_map(|candidate| candidate.split_whitespace().next())
                .all(|url| self.url_allowed(element, key, url));
            return all_ok.then(|| value.to_owned());
        }
        if URL_ATTRS.contains(&key) {
            let url = value.trim();
            return (!url.is_empty() && self.url_allowed(element, key, url))
                .then(|| url.to_owned());
        }
        Some(value.to_owned())
    }
}

/// Filters a block of HTML: balanced, with every rule of `policy`.
pub(crate) fn filter_block(src: &str, policy: &ContentPolicy, permissive: bool) -> String {
    let mut filter = HtmlFilter::new(policy, permissive);
    let mut out = String::with_capacity(src.len());
    filter.feed(src, &mut out);
    filter.finish(&mut out);
    out
}

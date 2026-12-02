//! Content policy: the one place that decides what the readers and writers of
//! the crate (Markdown, HTML and rich text) may let through.
//!
//! The policy holds the **link destination rule**, the
//! **image source rule** (one rule for every image, in every path), and
//! the **embedded HTML rules**: how HTML inside Markdown is
//! read, which elements and attributes it may use, and the same link rule for
//! `href` and the image rule for `img` `src`.

use crate::html::decode_entities;

/// The link schemes allowed by default. Relative links are
/// allowed too.
const DEFAULT_LINK_SCHEMES: [&str; 4] = ["http", "https", "mailto", "tel"];

/// The image schemes allowed by default. `data:` is not in this list:
/// it is governed by [`DEFAULT_IMAGE_DATA_TYPES`]. Relative images are allowed.
const DEFAULT_IMAGE_SCHEMES: [&str; 2] = ["http", "https"];

/// The `data:` media types allowed for images by default: raster formats
/// only. SVG is not here, because an SVG document can carry script.
const DEFAULT_IMAGE_DATA_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/// Elements allowed by default in [`HtmlMode::Sanitized`]: text formatting,
/// headings, paragraphs, lists, tables, quotes, code, rule, break, links,
/// image, `details`/`summary`, `sub`/`sup`, `kbd`, `mark`, `del`/`ins`, and
/// `span`/`div` (without style).
const DEFAULT_HTML_ELEMENTS: &[&str] = &[
    "a",
    "abbr",
    "b",
    "blockquote",
    "br",
    "caption",
    "cite",
    "code",
    "dd",
    "del",
    "details",
    "div",
    "dl",
    "dt",
    "em",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "i",
    "img",
    "ins",
    "kbd",
    "li",
    "mark",
    "ol",
    "p",
    "pre",
    "q",
    "s",
    "samp",
    "small",
    "span",
    "strong",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "u",
    "ul",
    "var",
];

/// Attributes allowed by default, per element (`*` is every allowed element).
const DEFAULT_HTML_ATTRIBUTES: &[(&str, &[&str])] = &[
    ("*", &["title", "lang", "dir"]),
    ("a", &["href"]),
    ("img", &["src", "alt", "width", "height"]),
    ("ol", &["start"]),
    ("td", &["align", "colspan", "rowspan"]),
    ("th", &["align", "colspan", "rowspan"]),
    ("details", &["open"]),
    ("code", &["class"]),
    ("q", &["cite"]),
];

/// How HTML written inside Markdown (HTML blocks and raw inline HTML, as in
/// CommonMark 0.31.2) is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum HtmlMode {
    /// HTML in Markdown is plain text: a block becomes a paragraph of escaped
    /// text and rich text keeps it as raw source (the behavior before the
    /// embedded HTML existed).
    Text,
    /// HTML is read and filtered by the allowed elements and attributes of
    /// the policy: what is filtered out disappears without leaving any
    /// executable code (the text inside a filtered element stays, except for
    /// `script` and `style`, whose content disappears). **The default.**
    #[default]
    Sanitized,
    /// HTML is passed on as it came (what the CommonMark specification asks
    /// for). Only for sources you trust. In rich text, which cannot hold
    /// executable content, every element and attribute is read, but the link
    /// rule still applies to every link and image source.
    Raw,
}

/// What the crate lets through when it reads or writes documents.
///
/// `ContentPolicy::default()` is the safe policy: links may only point to
/// `http`, `https`, `mailto`, `tel` or be relative. A destination that is not
/// allowed becomes plain text (the label stays visible); it is never written
/// as an `href` and never kept as the link of a rich-text span.
///
/// Images follow their own rule ([`ContentPolicy::allows_image`]): `http`,
/// `https`, relative sources, and `data:` only for raster image types (PNG,
/// JPEG, GIF, WebP; not SVG). A refused image becomes its alternative text.
/// The same image rule applies to Markdown images, to rich-text images and to
/// the `src` of an `img` written inside Markdown.
///
/// An app changes the rules by building its own policy and passing it to the
/// `*_with_policy` functions ([`crate::RichText::from_markdown_with_policy`],
/// [`crate::RichText::from_html_with_policy`],
/// [`crate::RichText::to_html_with_policy`] and
/// [`crate::markdown_to_html_with_policy`]):
///
/// ```
/// use iron_text::ContentPolicy;
///
/// let policy = ContentPolicy::default().allow_link_scheme("file");
/// assert!(policy.allows_link("file:///c:/x.txt"));
/// assert!(!ContentPolicy::default().allows_link("file:///c:/x.txt"));
/// ```
///
/// # Embedded HTML
///
/// HTML inside Markdown is read according to [`HtmlMode`]; the default is
/// [`HtmlMode::Sanitized`]. In that mode the policy decides which elements
/// and which attributes of each element pass. The URL attributes of a fixed
/// list (`href`, `src`, `cite`, `poster`, `action`, `formaction`, `data`,
/// `background`, `longdesc`, `srcset`, `xlink:href`) go through the link rule
/// above, and the `src`/`srcset` of an `img` through the image rule. An
/// attribute the app allows outside that list is **not** read as a URL: it
/// passes unfiltered, and the app is responsible for it (see
/// [`ContentPolicy::allow_html_attribute`]). The defaults are conservative (see
/// [`ContentPolicy::html_elements`]): there is no `script`, `style`, `iframe`,
/// `object`, `embed`, `form` or form field, `link`, `meta` or `base`; no event
/// handler (`on*`), no `style`, no `srcdoc`; and nothing is loaded by the
/// library. The app changes each rule:
///
/// ```
/// use iron_text::{markdown_to_html_with_policy, ContentPolicy, HtmlMode};
///
/// let md = "<div onclick=\"x()\">a <mark>b</mark></div>";
/// let safe = markdown_to_html_with_policy(md, &ContentPolicy::default());
/// assert!(!safe.contains("onclick"));
/// let policy = ContentPolicy::default()
///     .allow_html_attribute("div", "onclick")
///     .deny_html_element("mark");
/// let out = markdown_to_html_with_policy(md, &policy);
/// assert!(out.contains("onclick") && !out.contains("<mark>"));
/// let text = ContentPolicy::default().with_html_mode(HtmlMode::Text);
/// assert!(markdown_to_html_with_policy(md, &text).contains("&lt;div"));
/// ```
///
/// The type is `#[non_exhaustive]`: build it with [`ContentPolicy::default`]
/// and the `with_*`/`allow_*`/`deny_*` methods.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ContentPolicy {
    link_schemes: Vec<String>,
    relative_links: bool,
    image_schemes: Vec<String>,
    relative_images: bool,
    image_data_types: Vec<String>,
    html_mode: HtmlMode,
    html_elements: Vec<String>,
    /// `(element or "*", attributes)`, names in lowercase.
    html_attributes: Vec<(String, Vec<String>)>,
    extended_autolink: bool,
}

impl Default for ContentPolicy {
    fn default() -> Self {
        Self {
            link_schemes: DEFAULT_LINK_SCHEMES
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            relative_links: true,
            image_schemes: DEFAULT_IMAGE_SCHEMES
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            relative_images: true,
            image_data_types: DEFAULT_IMAGE_DATA_TYPES
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            html_mode: HtmlMode::Sanitized,
            html_elements: DEFAULT_HTML_ELEMENTS
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            html_attributes: DEFAULT_HTML_ATTRIBUTES
                .iter()
                .map(|(el, attrs)| {
                    (
                        (*el).to_owned(),
                        attrs.iter().map(|a| (*a).to_owned()).collect(),
                    )
                })
                .collect(),
            extended_autolink: false,
        }
    }
}

impl ContentPolicy {
    /// Turns the GFM extended autolink on or off (**off by
    /// default**). When on, a bare `https://...`, `http://...`, `ftp://...`,
    /// `www....` or e-mail address in the text of a GFM document becomes a
    /// link. The link it makes goes through the link rule like any other link
    /// ([`ContentPolicy::allows_link`]): `ftp://...` stays plain text unless
    /// the policy allows the `ftp` scheme.
    ///
    /// This is a reading option more than a safety rule, but it lives here so
    /// that a component has one property ("the content policy") for everything
    /// that changes what a document shows.
    ///
    /// ```
    /// use iron_text::{markdown_to_html_with_policy, ContentPolicy};
    ///
    /// let md = "see www.example.com/a.";
    /// assert!(!markdown_to_html_with_policy(md, &ContentPolicy::default()).contains("<a "));
    /// let on = ContentPolicy::default().with_extended_autolink(true);
    /// assert!(markdown_to_html_with_policy(md, &on)
    ///     .contains("<a href=\"http://www.example.com/a\">www.example.com/a</a>."));
    /// ```
    #[must_use]
    pub fn with_extended_autolink(mut self, enabled: bool) -> Self {
        self.extended_autolink = enabled;
        self
    }

    /// Whether the GFM extended autolink is on (default: off).
    pub fn extended_autolink(&self) -> bool {
        self.extended_autolink
    }

    /// Adds a scheme to the allowed ones (for example `"file"` or an app's own
    /// scheme). Case and a trailing `:` are ignored.
    #[must_use]
    pub fn allow_link_scheme(mut self, scheme: &str) -> Self {
        let scheme = normalize_scheme(scheme);
        if !scheme.is_empty() && !self.link_schemes.contains(&scheme) {
            self.link_schemes.push(scheme);
        }
        self
    }

    /// Replaces the allowed schemes by `schemes` (an empty list blocks every
    /// absolute link).
    #[must_use]
    pub fn with_link_schemes<'a>(mut self, schemes: impl IntoIterator<Item = &'a str>) -> Self {
        self.link_schemes.clear();
        for scheme in schemes {
            self = self.allow_link_scheme(scheme);
        }
        self
    }

    /// Allows or blocks links without a scheme (`/path`, `page.html`, `#id`).
    #[must_use]
    pub fn with_relative_links(mut self, allowed: bool) -> Self {
        self.relative_links = allowed;
        self
    }

    /// The allowed link schemes, lowercase and without the `:`.
    pub fn link_schemes(&self) -> &[String] {
        &self.link_schemes
    }

    /// Whether links without a scheme are allowed.
    pub fn relative_links(&self) -> bool {
        self.relative_links
    }

    /// Adds a scheme to the image schemes (for example `"file"`). Case and a
    /// trailing `:` are ignored. `data` is ignored here: `data:` images are
    /// allowed by media type, see [`ContentPolicy::allow_image_data_type`].
    #[must_use]
    pub fn allow_image_scheme(mut self, scheme: &str) -> Self {
        let scheme = normalize_scheme(scheme);
        if !scheme.is_empty() && scheme != "data" && !self.image_schemes.contains(&scheme) {
            self.image_schemes.push(scheme);
        }
        self
    }

    /// Replaces the allowed image schemes by `schemes` (an empty list blocks
    /// every absolute image source except `data:` images of an allowed type).
    #[must_use]
    pub fn with_image_schemes<'a>(mut self, schemes: impl IntoIterator<Item = &'a str>) -> Self {
        self.image_schemes.clear();
        for scheme in schemes {
            self = self.allow_image_scheme(scheme);
        }
        self
    }

    /// Allows or blocks image sources without a scheme (`pic.png`, `/img/a.png`).
    #[must_use]
    pub fn with_relative_images(mut self, allowed: bool) -> Self {
        self.relative_images = allowed;
        self
    }

    /// The allowed image schemes, lowercase and without the `:` (`data` is
    /// not listed: see [`ContentPolicy::image_data_types`]).
    pub fn image_schemes(&self) -> &[String] {
        &self.image_schemes
    }

    /// Whether image sources without a scheme are allowed.
    pub fn relative_images(&self) -> bool {
        self.relative_images
    }

    /// Allows a `data:` media type for images, for example `"image/avif"`.
    /// The type is `type/subtype`, case is ignored. SVG (`image/svg+xml`) can
    /// carry script: the app allows it only knowing that. A value that is not
    /// a media type is ignored.
    #[must_use]
    pub fn allow_image_data_type(mut self, media_type: &str) -> Self {
        if let Some(media_type) = normalize_media_type(media_type) {
            if !self.image_data_types.contains(&media_type) {
                self.image_data_types.push(media_type);
            }
        }
        self
    }

    /// Replaces the `data:` media types allowed for images by `media_types`.
    #[must_use]
    pub fn with_image_data_types<'a>(
        mut self,
        media_types: impl IntoIterator<Item = &'a str>,
    ) -> Self {
        self.image_data_types.clear();
        for media_type in media_types {
            self = self.allow_image_data_type(media_type);
        }
        self
    }

    /// The `data:` media types allowed for images, lowercase.
    pub fn image_data_types(&self) -> &[String] {
        &self.image_data_types
    }

    /// Sets how HTML inside Markdown is read (see [`HtmlMode`]).
    #[must_use]
    pub fn with_html_mode(mut self, mode: HtmlMode) -> Self {
        self.html_mode = mode;
        self
    }

    /// How HTML inside Markdown is read.
    pub fn html_mode(&self) -> HtmlMode {
        self.html_mode
    }

    /// Allows an element in [`HtmlMode::Sanitized`] (for example `"iframe"`
    /// for an app that trusts its sources). The name is lowercased; a name
    /// that is not a plain element name (letters, digits and `-`) is ignored.
    #[must_use]
    pub fn allow_html_element(mut self, element: &str) -> Self {
        if let Some(name) = normalize_name(element) {
            if !self.html_elements.contains(&name) {
                self.html_elements.push(name);
            }
        }
        self
    }

    /// Replaces the allowed elements by `elements`.
    #[must_use]
    pub fn with_html_elements<'a>(mut self, elements: impl IntoIterator<Item = &'a str>) -> Self {
        self.html_elements.clear();
        for element in elements {
            self = self.allow_html_element(element);
        }
        self
    }

    /// Stops allowing an element.
    #[must_use]
    pub fn deny_html_element(mut self, element: &str) -> Self {
        let name = element.trim().to_ascii_lowercase();
        self.html_elements.retain(|e| *e != name);
        self
    }

    /// Allows an attribute on an element; `element` `"*"` means every allowed
    /// element.
    ///
    /// The crate checks a value as a URL only for a fixed list of URL
    /// attributes: `href`, `src`, `cite`, `poster`, `action`, `formaction`,
    /// `data`, `background`, `longdesc`, `srcset` and `xlink:href`. Those go
    /// through the link rule, except an `src` or `srcset` of `img`, which goes
    /// through the image rule ([`ContentPolicy::allows_image`]). `style` is
    /// reduced to a valid `color`.
    ///
    /// Any other attribute the app allows here passes **without a filter**:
    /// for example `ping`, `manifest`, `srcdoc` or an `on*` event handler. The
    /// app takes the responsibility for what it allows, and the crate does not
    /// check it. Allow such an attribute only for sources you trust.
    #[must_use]
    pub fn allow_html_attribute(mut self, element: &str, attribute: &str) -> Self {
        let (Some(element), Some(attribute)) = (
            normalize_element_or_star(element),
            normalize_attr(attribute),
        ) else {
            return self;
        };
        match self.html_attributes.iter_mut().find(|(e, _)| *e == element) {
            Some((_, attrs)) => {
                if !attrs.contains(&attribute) {
                    attrs.push(attribute);
                }
            }
            None => self.html_attributes.push((element, vec![attribute])),
        }
        self
    }

    /// Replaces the attributes allowed on `element` (`"*"` for the ones of
    /// every allowed element) by `attributes`.
    #[must_use]
    pub fn with_html_attributes<'a>(
        mut self,
        element: &str,
        attributes: impl IntoIterator<Item = &'a str>,
    ) -> Self {
        let Some(key) = normalize_element_or_star(element) else {
            return self;
        };
        self.html_attributes.retain(|(e, _)| *e != key);
        for attribute in attributes {
            self = self.allow_html_attribute(&key, attribute);
        }
        self
    }

    /// Stops allowing an attribute on an element (`"*"` for the global ones).
    #[must_use]
    pub fn deny_html_attribute(mut self, element: &str, attribute: &str) -> Self {
        let (Some(element), Some(attribute)) = (
            normalize_element_or_star(element),
            normalize_attr(attribute),
        ) else {
            return self;
        };
        for (e, attrs) in &mut self.html_attributes {
            if *e == element {
                attrs.retain(|a| *a != attribute);
            }
        }
        self
    }

    /// The allowed elements, lowercase.
    pub fn html_elements(&self) -> &[String] {
        &self.html_elements
    }

    /// Is this element allowed in [`HtmlMode::Sanitized`]? Case is ignored.
    pub fn allows_html_element(&self, element: &str) -> bool {
        self.html_elements
            .iter()
            .any(|e| e.eq_ignore_ascii_case(element))
    }

    /// Is this attribute allowed on this element in [`HtmlMode::Sanitized`]?
    /// Case is ignored. Whether the attribute's value passes is another
    /// question (URLs follow the link rule): see
    /// [`ContentPolicy::allow_html_attribute`].
    pub fn allows_html_attribute(&self, element: &str, attribute: &str) -> bool {
        self.html_attributes.iter().any(|(e, attrs)| {
            (e == "*" || e.eq_ignore_ascii_case(element))
                && attrs.iter().any(|a| a.eq_ignore_ascii_case(attribute))
        })
    }

    /// Is this link destination allowed? The one rule every path of the crate
    /// uses.
    ///
    /// Like a browser, it ignores case, tabs, line breaks and control
    /// characters (also inside the scheme, which is stricter than a browser)
    /// and leading spaces; and it decodes entities first, so `java&#x73;cript:`
    /// and `java\tscript:` are read as `javascript:`. A destination whose
    /// first `:` comes before any `/`, `?`, `#` or `\` has a scheme and must be
    /// in the list; any other destination is relative.
    pub fn allows_link(&self, dest: &str) -> bool {
        match read_url(dest) {
            Some((scheme, _)) => self.link_schemes.contains(&scheme),
            None => self.relative_links,
        }
    }

    /// Is this image source allowed? The one rule every path of the crate uses
    /// for an image: Markdown images, rich-text images, and the `src` (and
    /// `srcset`) of an `img` written inside Markdown.
    ///
    /// The destination is read as [`ContentPolicy::allows_link`] reads it. A
    /// `data:` source is allowed only if its media type is in
    /// [`ContentPolicy::image_data_types`] (raster types by default; `data:`
    /// is not checked against the image schemes). Any other scheme must be in
    /// [`ContentPolicy::image_schemes`] (`http` and `https` by default), and a
    /// source without a scheme follows [`ContentPolicy::relative_images`].
    pub fn allows_image(&self, dest: &str) -> bool {
        match read_url(dest) {
            Some((scheme, rest)) if scheme == "data" => {
                let media_type = rest
                    .split([',', ';'])
                    .next()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                self.image_data_types.contains(&media_type)
            }
            Some((scheme, _)) => self.image_schemes.contains(&scheme),
            None => self.relative_images,
        }
    }
}

/// Reads a URL the way a browser does, for the link and image rules: decodes
/// the entities that can hide a scheme, then ignores case, control characters,
/// whitespace and leading spaces. Returns the scheme (lowercase, without the
/// `:`) and the rest after the `:` (control characters and whitespace removed),
/// or `None` for a relative destination. A first `:` that does not follow a
/// valid scheme (`:x`, `foo):x`) makes the destination relative, as a browser
/// reads it.
fn read_url(dest: &str) -> Option<(String, String)> {
    // The readers do not know every HTML5 entity, but a browser does: these
    // three can hide a scheme (`javascript&colon;`), so they are read here as
    // the browser would read them.
    let decoded = decode_entities(
        &dest
            .replace("&colon;", ":")
            .replace("&Tab;", "")
            .replace("&NewLine;", ""),
    );
    let mut scheme = String::new();
    for (at, c) in decoded.char_indices() {
        if c.is_control() || c.is_whitespace() {
            continue;
        }
        match c {
            ':' => {
                if !is_scheme(&scheme) {
                    return None;
                }
                let rest = decoded
                    .get(at + 1..)
                    .unwrap_or_default()
                    .chars()
                    .filter(|c| !(c.is_control() || c.is_whitespace()))
                    .collect();
                return Some((scheme, rest));
            }
            '/' | '?' | '#' | '\\' => return None,
            _ => scheme.extend(c.to_lowercase()),
        }
    }
    None
}

/// URL scheme syntax: an ASCII letter, then letters, digits, `+`, `-`, `.`.
fn is_scheme(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// A media type `type/subtype` in lowercase, or `None` if it is not one.
fn normalize_media_type(media_type: &str) -> Option<String> {
    let media_type = media_type.trim().to_ascii_lowercase();
    let well_formed = media_type
        .split_once('/')
        .is_some_and(|(kind, sub)| !kind.is_empty() && !sub.is_empty() && !sub.contains('/'))
        && media_type
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '+' | '-' | '.'));
    well_formed.then_some(media_type)
}

fn normalize_scheme(scheme: &str) -> String {
    scheme.trim().trim_end_matches(':').to_lowercase()
}

/// Plain element name: ASCII letters, digits and `-`, lowercased.
fn normalize_name(name: &str) -> Option<String> {
    let name = name.trim().to_ascii_lowercase();
    (!name.is_empty()
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
    .then_some(name)
}

fn normalize_element_or_star(name: &str) -> Option<String> {
    if name.trim() == "*" {
        Some("*".to_owned())
    } else {
        normalize_name(name)
    }
}

/// Attribute name: ASCII letters, digits, `-`, `_`, `:` and `.`, lowercased.
fn normalize_attr(name: &str) -> Option<String> {
    let name = name.trim().to_ascii_lowercase();
    (!name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.')))
    .then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_the_d1_list() {
        let p = ContentPolicy::default();
        assert_eq!(p.link_schemes(), ["http", "https", "mailto", "tel"]);
        assert!(p.relative_links());
    }

    #[test]
    fn scheme_names_are_normalized() {
        let p = ContentPolicy::default()
            .allow_link_scheme(" FILE: ")
            .allow_link_scheme("");
        assert!(p.allows_link("file:///x"));
        assert_eq!(p.link_schemes().len(), 5);
        let only = ContentPolicy::default().with_link_schemes(["Ftp"]);
        assert!(only.allows_link("FTP://h/f"));
        assert!(!only.allows_link("https://h"));
    }

    #[test]
    fn relative_links_can_be_blocked() {
        let p = ContentPolicy::default().with_relative_links(false);
        assert!(!p.allows_link("/a"));
        assert!(!p.allows_link("a.html"));
        assert!(p.allows_link("https://a"));
    }

    #[test]
    fn html_defaults_are_conservative() {
        let p = ContentPolicy::default();
        assert_eq!(p.html_mode(), HtmlMode::Sanitized);
        for no in [
            "script", "style", "iframe", "object", "embed", "form", "input", "button", "select",
            "textarea", "link", "meta", "base", "svg", "math",
        ] {
            assert!(!p.allows_html_element(no), "{no}");
        }
        for yes in [
            "a", "img", "details", "summary", "sub", "sup", "kbd", "mark", "span", "div",
        ] {
            assert!(p.allows_html_element(yes), "{yes}");
        }
        assert!(p.allows_html_attribute("a", "HREF"));
        assert!(p.allows_html_attribute("p", "title"));
        for no in ["onclick", "onerror", "style", "srcdoc", "id", "class"] {
            assert!(!p.allows_html_attribute("a", no), "{no}");
        }
        assert!(p.allows_html_attribute("code", "class"));
        assert!(!p.allows_html_attribute("p", "href"));
    }

    #[test]
    fn html_rules_can_be_changed() {
        let p = ContentPolicy::default()
            .allow_html_element(" IFRAME ")
            .allow_html_element("bad name")
            .deny_html_element("div")
            .allow_html_attribute("*", "data-x")
            .deny_html_attribute("a", "href");
        assert!(p.allows_html_element("iframe"));
        assert!(!p.allows_html_element("bad name"));
        assert!(!p.allows_html_element("div"));
        assert!(p.allows_html_attribute("span", "data-x"));
        assert!(!p.allows_html_attribute("a", "href"));
        let only = ContentPolicy::default()
            .with_html_elements(["p"])
            .with_html_attributes("*", []);
        assert_eq!(only.html_elements(), ["p"]);
        assert!(!only.allows_html_attribute("p", "title"));
    }
}

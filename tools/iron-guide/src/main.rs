//! Generator of the user guide site.
//!
//! Reads `docs/guia/SUMARIO.md` (order and titles), converts each chapter
//! with the in-house Markdown parser
//! (`iron_components::widgets::markdown_to_html`, CommonMark + GFM) and writes
//! a static site: one `.html` per chapter and per translation of a chapter,
//! with a sidebar of chapters, headings that can be linked to, `.md` links
//! rewritten to `.html`, and the web gallery (`examples/iron-gallery/web`,
//! when built with `tools/build-web.sh`) copied to `galeria/` and embedded by
//! the "Galeria web" chapter.
//!
//! ```text
//! cargo run -p iron-guide -- [docs/guia] [target/guia]
//! ```
//!
//! Links that leave the guide folder (`../...`) keep only their text: the site
//! does not carry the target, and `docs/` is not part of the public repository.
//!
//! The parser treats raw HTML as text (security). The one exception in the
//! guide is the gallery's `<iframe ...>` line: lines that start with
//! `<iframe` are passed through without escaping.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use iron_components::widgets::{markdown_to_html_with_policy, ContentPolicy, HtmlMode};

/// One Markdown link: label and `.md` file relative to the guide folder.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Link {
    label: String,
    file: String,
}

/// One entry of the summary: the chapter, listed in the side menu, and the
/// same chapter in other languages, labelled with the language name.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Chapter {
    main: Link,
    translations: Vec<Link>,
}

/// Every `[label](file.md)` link of a line, in order.
fn md_links(line: &str) -> Vec<Link> {
    let mut links = Vec::new();
    let mut rest = line;
    while let Some((_, tail)) = rest.split_once('[') {
        let Some((label, tail)) = tail.split_once("](") else {
            break;
        };
        let Some((file, tail)) = tail.split_once(')') else {
            break;
        };
        if file.ends_with(".md") && !file.contains("://") {
            links.push(Link {
                label: label.to_string(),
                file: file.to_string(),
            });
        }
        rest = tail;
    }
    links
}

/// Extracts the `- [Title](file.md) ([Language](other.md))` entries of the
/// summary, in order. The first link of a line is the chapter.
fn parse_summary(summary: &str) -> Vec<Chapter> {
    summary
        .lines()
        .map(str::trim_start)
        .filter(|line| line.starts_with("- [") || line.starts_with("* ["))
        .filter_map(|line| {
            let mut links = md_links(line).into_iter();
            Some(Chapter {
                main: links.next()?,
                translations: links.collect(),
            })
        })
        .collect()
}

/// Rewrites relative links to `x.md` and `x.md#anchor` to `.html`, and
/// replaces links that leave the guide folder with their text.
fn rewrite_links(html: &str) -> String {
    const OPEN: &str = "<a href=\"";
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some((before, tail)) = rest.split_once(OPEN) {
        out.push_str(before);
        let Some((target, after)) = tail.split_once('"') else {
            out.push_str(OPEN);
            rest = tail;
            break;
        };
        if target.starts_with("../") {
            // `>` is escaped inside attributes and links do not nest.
            if let Some((text, after)) = after
                .split_once('>')
                .and_then(|(_, inner)| inner.split_once("</a>"))
            {
                out.push_str(text);
                rest = after;
                continue;
            }
        }
        let external = target.contains("://") || target.starts_with("mailto:");
        let (path, anchor) = match target.split_once('#') {
            Some((path, anchor)) => (path, Some(anchor)),
            None => (target, None),
        };
        out.push_str(OPEN);
        match path.strip_suffix(".md") {
            Some(stem) if !external => {
                out.push_str(stem);
                out.push_str(".html");
                if let Some(anchor) = anchor {
                    out.push('#');
                    out.push_str(anchor);
                }
            }
            _ => out.push_str(target),
        }
        out.push('"');
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Text of an HTML fragment written by the parser: no tags, no entities.
fn plain_text(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => text.push(c),
            _ => {}
        }
    }
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

/// Anchor of a heading, in the form repository hosts use: lower case, spaces
/// as `-`, punctuation dropped, accented letters kept.
fn slug(text: &str) -> String {
    let slug: String = text
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            c if c.is_whitespace() => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect();
    if slug.is_empty() {
        "section".to_string()
    } else {
        slug
    }
}

/// Gives every heading an `id`. A repeated heading gets `-1`, `-2`... so that
/// each id is unique in the page.
fn add_heading_ids(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut used = HashSet::new();
    let mut rest = html;
    while let Some((before, tail)) = rest.split_once("<h") {
        out.push_str(before);
        out.push_str("<h");
        rest = tail;
        // `<hr />` also starts with `<h`.
        let heading = tail.split_once('>').and_then(|(level, body)| {
            matches!(level, "1" | "2" | "3" | "4" | "5" | "6")
                .then(|| body.split_once(&format!("</h{level}>")))
                .flatten()
                .map(|(inner, after)| (level, inner, after))
        });
        let Some((level, inner, after)) = heading else {
            continue;
        };
        let base = slug(&plain_text(inner));
        let mut id = base.clone();
        let mut repeat = 0;
        while !used.insert(id.clone()) {
            repeat += 1;
            id = format!("{base}-{repeat}");
        }
        out.push_str(&format!("{level} id=\"{id}\">{inner}</h{level}>"));
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Converts a chapter, letting `<iframe` lines through without escaping.
fn render_markdown(markdown: &str) -> String {
    let mut raw = Vec::new();
    let mut source = String::with_capacity(markdown.len());
    for line in markdown.lines() {
        if line.trim_start().starts_with("<iframe") {
            source.push_str(&format!("\nIRONGUIDERAW{}\n\n", raw.len()));
            raw.push(line.trim().to_string());
        } else {
            source.push_str(line);
            source.push('\n');
        }
    }
    // The guide is our own text: any HTML in a chapter is shown as text
    // (escaped), as it always was; only the `<iframe` lines pass through raw.
    let policy = ContentPolicy::default().with_html_mode(HtmlMode::Text);
    let html = markdown_to_html_with_policy(&source, &policy);
    let mut html = add_heading_ids(&rewrite_links(&html));
    for (i, line) in raw.iter().enumerate() {
        html = html.replace(&format!("<p>IRONGUIDERAW{i}</p>"), line);
    }
    html
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

const STYLE: &str = "\
:root{--bg:#fdf8fd;--fg:#1c1b1f;--side:#f3edf7;--accent:#6750a4;--code:#ece6f0}\
@media (prefers-color-scheme:dark){:root{--bg:#141218;--fg:#e6e0e9;--side:#1d1b20;--accent:#d0bcff;--code:#2b2930}}\
body{margin:0;font:16px/1.6 system-ui,sans-serif;background:var(--bg);color:var(--fg);display:flex}\
nav{width:260px;min-height:100vh;background:var(--side);padding:16px;box-sizing:border-box;flex-shrink:0}\
nav a{display:block;color:var(--fg);text-decoration:none;padding:4px 8px;border-radius:8px}\
nav a.current{background:var(--accent);color:var(--bg)}\
main{padding:24px 32px;max-width:900px;min-width:0;flex:1}\
a{color:var(--accent)}pre{background:var(--code);padding:12px;border-radius:8px;overflow:auto}\
code{background:var(--code);border-radius:4px;padding:0 3px}table{border-collapse:collapse}\
td,th{border:1px solid var(--code);padding:4px 8px}\
@media (max-width:700px){body{display:block}nav{width:auto;min-height:0}main{padding:16px}}";

/// Title of a translated page: its first heading, or `fallback` without one.
fn first_heading(markdown: &str, fallback: &str) -> String {
    markdown
        .lines()
        .find_map(|line| line.strip_prefix("# "))
        .unwrap_or(fallback)
        .trim()
        .to_string()
}

/// Language tag of a translation, from the label of its summary link.
fn language_tag(label: &str) -> &'static str {
    match label {
        "English" => "en",
        _ => "pt-BR",
    }
}

/// A full page. `current` is the position of the chapter in the side menu;
/// a translation highlights the chapter it belongs to.
fn page(chapters: &[Chapter], current: usize, title: &str, lang: &str, body: &str) -> String {
    let mut nav = String::new();
    for (i, chapter) in chapters.iter().enumerate() {
        let class = if i == current {
            " class=\"current\""
        } else {
            ""
        };
        nav.push_str(&format!(
            "<a href=\"{}\"{class}>{}</a>",
            escape(&html_name(&chapter.main.file)),
            escape(&chapter.main.label)
        ));
    }
    format!(
        "<!doctype html><html lang=\"{lang}\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<title>{} — Iron Engine UI</title><style>{STYLE}</style></head>\
<body><nav><strong>Iron Engine UI</strong>{nav}</nav><main>{body}</main></body></html>\n",
        escape(title)
    )
}

fn html_name(file: &str) -> String {
    match file.strip_suffix(".md") {
        Some(stem) => format!("{stem}.html"),
        None => file.to_string(),
    }
}

fn copy_dir(from: &Path, to: &Path) -> io::Result<u64> {
    fs::create_dir_all(to)?;
    let mut copied = 0;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copied += copy_dir(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
            copied += 1;
        }
    }
    Ok(copied)
}

/// Builds the site; returns the number of pages written, translations
/// included.
fn build(source: &Path, out: &Path, gallery: &Path) -> io::Result<usize> {
    let summary = fs::read_to_string(source.join("SUMARIO.md"))?;
    let chapters = parse_summary(&summary);
    fs::create_dir_all(out)?;
    let mut pages = 0;
    for (i, chapter) in chapters.iter().enumerate() {
        let markdown = fs::read_to_string(source.join(&chapter.main.file))?;
        let body = render_markdown(&markdown);
        let html = page(&chapters, i, &chapter.main.label, "pt-BR", &body);
        fs::write(out.join(html_name(&chapter.main.file)), html)?;
        pages += 1;
        for translation in &chapter.translations {
            let markdown = fs::read_to_string(source.join(&translation.file))?;
            let title = first_heading(&markdown, &chapter.main.label);
            let lang = language_tag(&translation.label);
            let html = page(&chapters, i, &title, lang, &render_markdown(&markdown));
            fs::write(out.join(html_name(&translation.file)), html)?;
            pages += 1;
        }
    }
    if let Some(first) = chapters.first() {
        let index = format!(
            "<!doctype html><meta charset=\"utf-8\"><meta http-equiv=\"refresh\" content=\"0; url={0}\"><a href=\"{0}\">Guia</a>\n",
            escape(&html_name(&first.main.file))
        );
        fs::write(out.join("index.html"), index)?;
    }
    if gallery.join("pkg").is_dir() {
        let copied = copy_dir(gallery, &out.join("galeria"))?;
        println!("web gallery: {copied} files copied");
    } else {
        println!(
            "web gallery not built ({}): run tools/build-web.sh to embed it",
            gallery.display()
        );
    }
    Ok(pages)
}

fn main() -> io::Result<()> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut args = std::env::args().skip(1);
    let source = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("docs/guia"));
    let out = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/guia"));
    let count = build(&source, &out, &root.join("examples/iron-gallery/web"))?;
    println!("{count} pages in {}", out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn summary_keeps_order_and_titles() {
        let chapters =
            parse_summary("# T\n\n- [One](01-um.md)\n  - [Two](02.md)\n- [x](http://e)\n");
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[1].main.label, "Two");
    }

    #[test]
    fn summary_keeps_translations_out_of_the_menu() {
        let chapters = parse_summary("- [Um](1.md) ([English](1-en.md))\n- [Dois](2.md)\n");
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[0].translations.len(), 1);
        assert_eq!(chapters[0].translations[0].file, "1-en.md");
        let html = page(&chapters, 0, "One", "en", "");
        assert!(html.contains("<a href=\"1.html\" class=\"current\">Um</a>"));
        assert!(!html.contains("1-en.html"));
    }

    #[test]
    fn md_links_become_html_but_external_stay() {
        let html = rewrite_links("<a href=\"a.md#x\">a</a><a href=\"https://x/y.md\">b</a>");
        assert_eq!(
            html,
            "<a href=\"a.html#x\">a</a><a href=\"https://x/y.md\">b</a>"
        );
    }

    #[test]
    fn links_out_of_the_guide_keep_only_their_text() {
        let html = rewrite_links("<p>a <a href=\"../x/y.md\"><em>b</em></a> c</p>");
        assert_eq!(html, "<p>a <em>b</em> c</p>");
    }

    #[test]
    fn headings_get_unique_ids_with_accents() {
        let html = render_markdown(
            "# Animação: `A` & <b>\n\n---\n\n## Uso\n\n## Uso\n\n## Uso 1\n\n## ?\n",
        );
        assert!(html.contains("<h1 id=\"animação-a--b\">"), "{html}");
        assert!(html.contains("<h2 id=\"uso\">"), "{html}");
        assert!(html.contains("<h2 id=\"uso-1\">"), "{html}");
        assert!(html.contains("<h2 id=\"uso-1-1\">"), "{html}");
        assert!(html.contains("<h2 id=\"section\">"), "{html}");
        assert!(html.contains("<hr />"), "{html}");
    }

    #[test]
    fn iframe_line_passes_raw_and_other_html_is_escaped() {
        let html = render_markdown("<b>x</b>\n\n<iframe src=\"galeria/index.html\"></iframe>\n");
        assert!(html.contains("<iframe src=\"galeria/index.html\"></iframe>"));
        assert!(!html.contains("<b>"));
    }

    /// Values of an attribute in a page, in order.
    fn attributes(html: &str, name: &str) -> Vec<String> {
        html.split(&format!(" {name}=\""))
            .skip(1)
            .filter_map(|tail| tail.split_once('"'))
            .map(|(value, _)| value.to_string())
            .collect()
    }

    fn percent_decode(text: &str) -> String {
        let mut bytes = Vec::new();
        let mut rest = text.as_bytes();
        while let Some((&first, tail)) = rest.split_first() {
            let code = (first == b'%')
                .then(|| tail.get(..2))
                .flatten()
                .and_then(|hex| std::str::from_utf8(hex).ok())
                .and_then(|hex| u8::from_str_radix(hex, 16).ok());
            bytes.push(code.unwrap_or(first));
            rest = if code.is_some() { &tail[2..] } else { tail };
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// Internal links and anchors of the site at `out` without a target, and
    /// ids repeated in a page.
    fn broken_links(out: &Path) -> io::Result<Vec<String>> {
        let mut pages = std::collections::BTreeMap::new();
        for entry in fs::read_dir(out)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".html") {
                pages.insert(name, fs::read_to_string(entry.path())?);
            }
        }
        let mut broken = Vec::new();
        for (name, html) in &pages {
            let ids = attributes(html, "id");
            if ids.iter().collect::<HashSet<_>>().len() != ids.len() {
                broken.push(format!("{name}: repeated id"));
            }
            for href in attributes(html, "href") {
                if href.contains("://") || href.starts_with("mailto:") {
                    continue;
                }
                let (path, anchor) = href.split_once('#').unwrap_or((&href, ""));
                let path = percent_decode(path);
                let target = if path.is_empty() { name } else { &path };
                let found = match pages.get(target) {
                    Some(page) => {
                        anchor.is_empty()
                            || attributes(page, "id").contains(&percent_decode(anchor))
                    }
                    None => anchor.is_empty() && out.join(target).is_file(),
                };
                if !found {
                    broken.push(format!("{name}: {href}"));
                }
            }
        }
        Ok(broken)
    }

    /// Builds `source` in a temporary folder; returns the number of pages and
    /// the broken links.
    fn build_and_check(source: &Path, name: &str) -> io::Result<(usize, Vec<String>)> {
        let out = std::env::temp_dir().join(format!("iron-guide-{name}-{}", std::process::id()));
        let result = build(source, &out, &out.join("no-gallery"))
            .and_then(|pages| Ok((pages, broken_links(&out)?)));
        let _ = fs::remove_dir_all(&out);
        result
    }

    #[test]
    fn missing_pages_and_anchors_are_found() {
        let source = std::env::temp_dir().join(format!("iron-guide-src-{}", std::process::id()));
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("SUMARIO.md"), "- [A](a.md) ([English](b.md))\n").unwrap();
        fs::write(
            source.join("a.md"),
            "# Ação\n\n[1](#ação) [2](b.md#one) [3](b.md#two) [4](c.md) [5](#x)\n",
        )
        .unwrap();
        fs::write(source.join("b.md"), "# One\n\n[1](a.md#ação)\n").unwrap();
        let checked = build_and_check(&source, "broken");
        let _ = fs::remove_dir_all(&source);
        let (pages, broken) = checked.unwrap();
        assert_eq!(pages, 2);
        assert_eq!(
            broken,
            ["a.html: b.html#two", "a.html: c.html", "a.html: #x"]
        );
    }

    #[test]
    fn real_guide_builds() {
        let guide = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/guia");
        let summary = fs::read_to_string(guide.join("SUMARIO.md")).unwrap();
        let (pages, broken) = build_and_check(&guide, "real").unwrap();
        assert!(pages >= 20, "{pages}");
        assert_eq!(pages, summary.matches(".md)").count());
        assert!(broken.is_empty(), "{broken:#?}");
    }
}

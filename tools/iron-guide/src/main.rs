//! Generator of the user guide site.
//!
//! Reads `docs/guia/SUMARIO.md` (order and titles), converts each chapter
//! with the in-house Markdown parser
//! (`iron_components::widgets::markdown_to_html`, CommonMark + GFM) and writes
//! a static site: one `.html` per chapter, with a sidebar, `.md` links
//! rewritten to `.html`, and the web gallery (`examples/iron-gallery/web`,
//! when built with `tools/build-web.sh`) copied to `galeria/` and embedded by
//! the "Galeria web" chapter.
//!
//! ```text
//! cargo run -p iron-guide -- [docs/guia] [target/guia]
//! ```
//!
//! The parser treats raw HTML as text (security). The one exception in the
//! guide is the gallery's `<iframe ...>` line: lines that start with
//! `<iframe` are passed through without escaping.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use iron_components::widgets::{markdown_to_html_with_policy, ContentPolicy, HtmlMode};

/// One entry of the summary: title and `.md` file relative to the guide folder.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Chapter {
    title: String,
    file: String,
}

/// Extracts the `- [Title](file.md)` links of the summary, in order.
fn parse_summary(summary: &str) -> Vec<Chapter> {
    summary
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let rest = line
                .strip_prefix("- [")
                .or_else(|| line.strip_prefix("* ["))?;
            let (title, rest) = rest.split_once("](")?;
            let (file, _) = rest.split_once(')')?;
            file.ends_with(".md").then(|| Chapter {
                title: title.to_string(),
                file: file.to_string(),
            })
        })
        .collect()
}

/// Rewrites relative `href="x.md"` and `href="x.md#anchor"` to `.html`.
fn rewrite_links(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find("href=\"") {
        let (head, tail) = rest.split_at(start + 6);
        out.push_str(head);
        let end = tail.find('"').unwrap_or(tail.len());
        let target = &tail[..end];
        let external = target.contains("://") || target.starts_with("mailto:");
        let (path, anchor) = match target.find('#') {
            Some(i) => target.split_at(i),
            None => (target, ""),
        };
        if !external && path.ends_with(".md") {
            out.push_str(&path[..path.len() - 3]);
            out.push_str(".html");
            out.push_str(anchor);
        } else {
            out.push_str(target);
        }
        rest = &tail[end..];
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
    let mut html = rewrite_links(&markdown_to_html_with_policy(&source, &policy));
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
nav a.atual{background:var(--accent);color:var(--bg)}\
main{padding:24px 32px;max-width:900px;min-width:0;flex:1}\
a{color:var(--accent)}pre{background:var(--code);padding:12px;border-radius:8px;overflow:auto}\
code{background:var(--code);border-radius:4px;padding:0 3px}table{border-collapse:collapse}\
td,th{border:1px solid var(--code);padding:4px 8px}\
@media (max-width:700px){body{display:block}nav{width:auto;min-height:0}main{padding:16px}}";

fn page(chapters: &[Chapter], current: usize, body: &str) -> String {
    let mut nav = String::new();
    for (i, chapter) in chapters.iter().enumerate() {
        let class = if i == current { " class=\"atual\"" } else { "" };
        nav.push_str(&format!(
            "<a href=\"{}\"{class}>{}</a>",
            escape(&html_name(&chapter.file)),
            escape(&chapter.title)
        ));
    }
    let title = chapters
        .get(current)
        .map(|c| c.title.as_str())
        .unwrap_or("Guia");
    format!(
        "<!doctype html><html lang=\"pt-BR\"><head><meta charset=\"utf-8\">\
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

/// Builds the site; returns the number of chapters written.
fn build(source: &Path, out: &Path, gallery: &Path) -> io::Result<usize> {
    let summary = fs::read_to_string(source.join("SUMARIO.md"))?;
    let chapters = parse_summary(&summary);
    fs::create_dir_all(out)?;
    for (i, chapter) in chapters.iter().enumerate() {
        let markdown = fs::read_to_string(source.join(&chapter.file))?;
        let html = page(&chapters, i, &render_markdown(&markdown));
        fs::write(out.join(html_name(&chapter.file)), html)?;
    }
    if let Some(first) = chapters.first() {
        let index = format!(
            "<!doctype html><meta charset=\"utf-8\"><meta http-equiv=\"refresh\" content=\"0; url={0}\"><a href=\"{0}\">Guia</a>\n",
            escape(&html_name(&first.file))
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
    Ok(chapters.len())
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
    println!("{count} chapters in {}", out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_keeps_order_and_titles() {
        let chapters =
            parse_summary("# T\n\n- [One](01-um.md)\n  - [Two](02.md)\n- [x](http://e)\n");
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[1].title, "Two");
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
    fn iframe_line_passes_raw_and_other_html_is_escaped() {
        let html = render_markdown("<b>x</b>\n\n<iframe src=\"galeria/index.html\"></iframe>\n");
        assert!(html.contains("<iframe src=\"galeria/index.html\"></iframe>"));
        assert!(!html.contains("<b>"));
    }

    #[test]
    fn real_guide_builds() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let out = std::env::temp_dir().join(format!("iron-guide-test-{}", std::process::id()));
        let built = build(&root.join("docs/guia"), &out, &root.join("nao-existe"));
        let _ = fs::remove_dir_all(&out);
        assert!(matches!(built, Ok(n) if n >= 20), "{built:?}");
    }
}

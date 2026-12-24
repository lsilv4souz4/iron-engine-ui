//! The component catalog served as `iron://ui/catalog`
//! (`src/catalog.json`) is generated from the source of the component
//! crates and the gallery pages, never written by hand. This test builds it
//! again and fails when the file differs: a component made public, a
//! builder added or a page changed without the catalog. To write it again:
//! `IRON_BLESS=1 cargo test -p iron-mcp --test catalog`.
//!
//! What each entry holds: the crate and file, the first paragraph of the
//! type's documentation, its accessibility roles, its constructors,
//! properties (methods that take the widget and give it back) and events
//! (`on_*`), the values of the engine's enums its methods take, and the
//! gallery pages that show it with the first example among them.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use iron_mcp::json::Json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The crates whose widgets the catalog lists.
const CRATES: [&str; 6] = [
    "iron-engine-core",
    "iron-controls",
    "iron-components",
    "iron-components-data",
    "iron-components-document",
    "md3-charts",
];

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("the workspace")
        .to_path_buf()
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if path.is_dir() {
            if name != "tests" {
                rust_files(&path, out);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") {
            out.push(path);
        }
    }
}

/// The source with comments, strings and char literals blanked out (each
/// replaced by spaces, newlines kept), so braces and words can be counted.
fn blank(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    let keep_lines = |c: char| if c == '\n' { '\n' } else { ' ' };
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            while i < chars.len() && chars[i] != '\n' {
                out.push(' ');
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            let mut depth = 0;
            while i < chars.len() {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    out.push(keep_lines(chars[i]));
                    i += 1;
                }
            }
        } else if (c == 'r' || (c == 'b' && next == Some('r')))
            && !i
                .checked_sub(1)
                .is_some_and(|p| chars[p].is_alphanumeric() || chars[p] == '_')
            && {
                let start = if c == 'b' { i + 2 } else { i + 1 };
                let mut j = start;
                while chars.get(j) == Some(&'#') {
                    j += 1;
                }
                chars.get(j) == Some(&'"')
            }
        {
            let start = if c == 'b' { i + 2 } else { i + 1 };
            let mut hashes = 0;
            let mut j = start;
            while chars.get(j) == Some(&'#') {
                hashes += 1;
                j += 1;
            }
            for _ in i..=j {
                out.push(' ');
            }
            i = j + 1;
            while i < chars.len() {
                if chars[i] == '"' && (1..=hashes).all(|k| chars.get(i + k) == Some(&'#')) {
                    for _ in 0..=hashes {
                        out.push(' ');
                    }
                    i += hashes + 1;
                    break;
                }
                out.push(keep_lines(chars[i]));
                i += 1;
            }
        } else if c == '"' {
            out.push(' ');
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' {
                    out.push(' ');
                    if let Some(&escaped) = chars.get(i + 1) {
                        out.push(keep_lines(escaped));
                    }
                    i += 2;
                    continue;
                }
                if chars[i] == '"' {
                    out.push(' ');
                    i += 1;
                    break;
                }
                out.push(keep_lines(chars[i]));
                i += 1;
            }
        } else if c == '\'' {
            // A char literal ('x', '\n', '\u{..}') or a lifetime ('a).
            let end = if next == Some('\\') {
                (i + 2..chars.len().min(i + 12)).find(|&j| chars[j] == '\'')
            } else if chars.get(i + 2) == Some(&'\'') {
                Some(i + 2)
            } else {
                None
            };
            match end {
                Some(end) => {
                    for _ in i..=end {
                        out.push(' ');
                    }
                    i = end + 1;
                }
                None => {
                    out.push(c);
                    i += 1;
                }
            }
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// One item with a body, as found in a file.
struct Block {
    /// The text before its `{`, whitespace collapsed.
    header: String,
    /// The line of the header's start (0-based).
    line: usize,
    /// Depth of the block (0 = file level).
    depth: usize,
    /// Byte range of its body in the blanked text.
    body: std::ops::Range<usize>,
}

fn blocks(clean: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let mut header_start = 0;
    let bytes = clean.as_bytes();
    for (pos, &b) in bytes.iter().enumerate() {
        match b {
            b'{' => {
                let raw = &clean[header_start..pos];
                let header =
                    without_attributes(&raw.split_whitespace().collect::<Vec<_>>().join(" "));
                let lead = raw.len() - raw.trim_start().len();
                let line = clean[..header_start + lead].matches('\n').count();
                out.push(Block {
                    header,
                    line,
                    depth: open.len(),
                    body: pos + 1..pos + 1,
                });
                open.push(out.len() - 1);
                header_start = pos + 1;
            }
            b'}' => {
                if let Some(index) = open.pop() {
                    out[index].body.end = pos;
                }
                header_start = pos + 1;
            }
            b';' => header_start = pos + 1,
            _ => {}
        }
    }
    out
}

/// `header` without the attributes in front of it (`#[derive(..)]`,
/// `#[cfg_attr(..)]`).
fn without_attributes(header: &str) -> String {
    let mut rest = header.trim_start();
    while let Some(after) = rest.strip_prefix("#[").or_else(|| rest.strip_prefix("#![")) {
        let mut depth = 1;
        let mut cut = after.len();
        for (i, c) in after.char_indices() {
            match c {
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth == 0 {
                        cut = i + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        rest = after[cut..].trim_start();
    }
    rest.to_owned()
}

/// The `///` lines right above `line` (attributes skipped), first paragraph.
fn doc_above(lines: &[&str], line: usize) -> String {
    let mut docs = Vec::new();
    let mut at = line;
    while at > 0 {
        at -= 1;
        let text = lines[at].trim();
        if let Some(doc) = text.strip_prefix("///") {
            docs.push(doc.strip_prefix(' ').unwrap_or(doc).to_owned());
        } else if text.starts_with("#[") || text.starts_with("#![") || text.ends_with(")]") {
            continue;
        } else {
            break;
        }
    }
    docs.reverse();
    let paragraph: Vec<String> = docs
        .into_iter()
        .take_while(|line| !line.trim().is_empty())
        .collect();
    paragraph.join(" ").trim().to_owned()
}

/// The name after `impl<..>` (or after `for` when `trait_impl`).
fn impl_target(header: &str) -> Option<(String, Option<String>)> {
    let rest = header.strip_prefix("impl")?;
    let rest = rest.trim_start();
    // Skip the generics of `impl<...>`.
    let rest = if rest.starts_with('<') {
        let mut depth = 0;
        let mut cut = rest.len();
        for (i, c) in rest.char_indices() {
            match c {
                '<' => depth += 1,
                '>' => {
                    depth -= 1;
                    if depth == 0 {
                        cut = i + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        rest[cut..].trim_start()
    } else {
        rest
    };
    let last_word = |path: &str| -> String {
        let path = path.split('<').next().unwrap_or(path).trim();
        path.rsplit("::").next().unwrap_or(path).trim().to_owned()
    };
    match rest.split_once(" for ") {
        Some((tr, ty)) => Some((last_word(ty.split(" where ").next()?), Some(last_word(tr)))),
        None => Some((last_word(rest.split(" where ").next()?), None)),
    }
}

#[derive(Default)]
struct Component {
    krate: String,
    file: String,
    summary: String,
    public: bool,
    roles: BTreeSet<String>,
    constructors: Vec<Json>,
    properties: Vec<Json>,
    events: Vec<Json>,
    enums: BTreeSet<String>,
}

fn method(signature: &str, doc: String) -> Json {
    let mut pairs = vec![("fn", Json::str(signature))];
    if !doc.is_empty() {
        pairs.push(("doc", Json::String(doc)));
    }
    Json::object(pairs)
}

struct Page {
    id: String,
    title: String,
    example: String,
    file_text: String,
}

/// The string literals of `Page::new(...)` calls: id, group, title,
/// description and example, in that order.
fn pages(root: &Path) -> Vec<Page> {
    let mut files = Vec::new();
    rust_files(&root.join("examples/iron-gallery/src/demos"), &mut files);
    let mut out = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let Some(start) = text.find("Page::new(") else {
            continue;
        };
        let mut strings = Vec::new();
        let chars: Vec<char> = text[start..].chars().collect();
        let mut i = "Page::new(".len();
        let mut depth = 1;
        while i < chars.len() && depth > 0 {
            match chars[i] {
                '(' => depth += 1,
                ')' => depth -= 1,
                '"' => {
                    let mut s = String::new();
                    i += 1;
                    while i < chars.len() && chars[i] != '"' {
                        if chars[i] == '\\' {
                            i += 1;
                            match chars.get(i) {
                                Some('n') => s.push('\n'),
                                Some('t') => s.push('\t'),
                                Some(&other) => s.push(other),
                                None => {}
                            }
                        } else {
                            s.push(chars[i]);
                        }
                        i += 1;
                    }
                    strings.push(s);
                }
                _ => {}
            }
            i += 1;
        }
        if strings.len() >= 5 {
            out.push(Page {
                id: strings[0].clone(),
                title: strings[2].clone(),
                example: strings[4].clone(),
                file_text: text,
            });
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Whether `text` uses the type `name` (`Name::`, `Name {` or `Name<`) as
/// a whole word.
fn uses(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = &text[at + name.len()..];
        !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
            && (after.starts_with("::") || after.starts_with(" {") || after.starts_with('<'))
    })
}

fn generate(root: &Path) -> String {
    let mut components: BTreeMap<String, Component> = BTreeMap::new();
    let mut enums: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut methods: Vec<(String, String, String, bool)> = Vec::new();
    for krate in CRATES {
        let mut files = Vec::new();
        rust_files(&root.join("crates").join(krate).join("src"), &mut files);
        for path in files {
            let src = std::fs::read_to_string(&path).unwrap_or_default();
            let clean = blank(&src);
            let lines: Vec<&str> = src.lines().collect();
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let found = blocks(&clean);
            for (index, block) in found.iter().enumerate() {
                let header = block.header.as_str();
                if let Some(name) = header
                    .strip_prefix("pub enum ")
                    .map(|r| r.split(['<', ' ']).next().unwrap_or(r).to_owned())
                {
                    let body = &clean[block.body.clone()];
                    let mut variants = Vec::new();
                    let mut depth = 0;
                    let mut start = true;
                    for c in body.chars() {
                        match c {
                            '{' | '(' | '<' | '[' => depth += 1,
                            '}' | ')' | '>' | ']' => depth -= 1,
                            ',' if depth == 0 => start = true,
                            c if start && depth == 0 && c.is_uppercase() => {
                                variants.push(String::from(c));
                                start = false;
                            }
                            c if !start
                                && depth == 0
                                && variants.last().is_some()
                                && (c.is_alphanumeric() || c == '_') =>
                            {
                                if let Some(last) = variants.last_mut() {
                                    if !last.ends_with(' ') {
                                        last.push(c);
                                    }
                                }
                            }
                            c if !start && depth == 0 && !c.is_whitespace() => {
                                if let Some(last) = variants.last_mut() {
                                    if !last.ends_with(' ') {
                                        last.push(' ');
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    // Attributes like `#[default]` leave a `#` before a name.
                    let variants: Vec<String> =
                        variants.into_iter().map(|v| v.trim().to_owned()).collect();
                    if !variants.is_empty() {
                        enums.entry(name).or_insert(variants);
                    }
                    continue;
                }
                if let Some(name) = header
                    .strip_prefix("pub struct ")
                    .map(|r| r.split(['<', ' ', '(']).next().unwrap_or(r).to_owned())
                {
                    let entry = components.entry(name).or_default();
                    entry.public = true;
                    entry.krate = krate.to_owned();
                    entry.file = rel.clone();
                    entry.summary = doc_above(&lines, block.line);
                    continue;
                }
                let Some((target, trait_name)) = impl_target(header) else {
                    continue;
                };
                match trait_name.as_deref() {
                    Some("Widget") => {
                        let body = &clean[block.body.clone()];
                        let entry = components.entry(target).or_default();
                        for (at, _) in body.match_indices("AccessibilityRole::") {
                            let role: String = body[at + "AccessibilityRole::".len()..]
                                .chars()
                                .take_while(|c| c.is_alphanumeric())
                                .collect();
                            if !role.is_empty() {
                                entry.roles.insert(role);
                            }
                        }
                    }
                    Some(_) => {}
                    None => {
                        // The methods of an inherent impl: blocks one level in.
                        for inner in found[index + 1..]
                            .iter()
                            .take_while(|b| b.body.start < block.body.end)
                            .filter(|b| b.depth == block.depth + 1)
                        {
                            let h = inner.header.as_str();
                            let Some(signature) = h.strip_prefix("pub ") else {
                                continue;
                            };
                            let signature =
                                signature.strip_prefix("const ").unwrap_or(signature).trim();
                            if !signature.starts_with("fn ") {
                                continue;
                            }
                            let doc = doc_above(&lines, inner.line);
                            methods.push((target.clone(), signature.to_owned(), doc, true));
                        }
                    }
                }
            }
        }
    }
    // Widgets only: a type with an `impl Widget`, public.
    let widget_names: BTreeSet<String> = {
        let mut names = BTreeSet::new();
        for krate in CRATES {
            let mut files = Vec::new();
            rust_files(&root.join("crates").join(krate).join("src"), &mut files);
            for path in files {
                let clean = blank(&std::fs::read_to_string(&path).unwrap_or_default());
                for block in blocks(&clean) {
                    if let Some((target, Some(tr))) = impl_target(&block.header) {
                        if tr == "Widget" {
                            names.insert(target);
                        }
                    }
                }
            }
        }
        names
    };
    for (target, signature, doc, _) in methods {
        let Some(entry) = components.get_mut(&target) else {
            continue;
        };
        let params = signature.split_once('(').map_or("", |(_, rest)| {
            rest.rsplit_once(')').map_or(rest, |(p, _)| p)
        });
        let takes_self = params
            .split(',')
            .next()
            .is_some_and(|first| first.trim().trim_start_matches("mut ").trim() == "self");
        let by_ref = params.trim_start().starts_with('&');
        let returns_self =
            signature.contains("-> Self") || signature.contains(&format!("-> {target}"));
        let name = signature
            .strip_prefix("fn ")
            .and_then(|s| s.split(['(', '<']).next())
            .unwrap_or_default();
        for enum_name in enums.keys() {
            if uses_word(&signature, enum_name) {
                entry.enums.insert(enum_name.clone());
            }
        }
        let item = method(&signature, doc);
        if !takes_self && !by_ref && returns_self {
            entry.constructors.push(item);
        } else if takes_self && returns_self {
            if name.starts_with("on_") || name.contains("_on_") {
                entry.events.push(item);
            } else {
                entry.properties.push(item);
            }
        }
    }
    let pages = pages(root);
    let mut out = String::from(
        "{\"format\":1,\"note\":\"Generated from the source by crates/iron-mcp/tests/catalog.rs (IRON_BLESS=1 cargo test -p iron-mcp --test catalog); do not edit.\",\"components\":[\n",
    );
    let mut first = true;
    for (name, c) in components {
        if !c.public || !widget_names.contains(&name) {
            continue;
        }
        // The pages whose example builds it; else the first three whose
        // demo uses it.
        let mut showing: Vec<&Page> = pages.iter().filter(|p| uses(&p.example, &name)).collect();
        if showing.is_empty() {
            showing = pages
                .iter()
                .filter(|p| uses(&p.file_text, &name))
                .take(3)
                .collect();
        }
        let example = showing
            .iter()
            .find(|p| uses(&p.example, &name))
            .map(|p| Json::str(p.example.as_str()));
        let mut pairs = vec![
            ("name", Json::str(name.as_str())),
            ("crate", Json::String(c.krate)),
            ("file", Json::String(c.file)),
            ("summary", Json::String(c.summary)),
            (
                "roles",
                Json::Array(c.roles.into_iter().map(Json::String).collect()),
            ),
            ("constructors", Json::Array(c.constructors)),
            ("properties", Json::Array(c.properties)),
            ("events", Json::Array(c.events)),
            (
                "values",
                Json::object(c.enums.iter().map(|e| {
                    (
                        e.clone(),
                        Json::Array(enums[e].iter().map(|v| Json::str(v.as_str())).collect()),
                    )
                })),
            ),
            (
                "pages",
                Json::Array(
                    showing
                        .iter()
                        .map(|p| {
                            Json::object([
                                ("id", Json::str(p.id.as_str())),
                                ("title", Json::str(p.title.as_str())),
                            ])
                        })
                        .collect(),
                ),
            ),
        ];
        if let Some(example) = example {
            pairs.push(("example", example));
        }
        if !first {
            out.push_str(",\n");
        }
        first = false;
        out.push_str(&Json::object(pairs).to_text());
    }
    out.push_str("\n]}\n");
    out
}

fn uses_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
            && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}

#[test]
fn the_catalog_matches_the_source() {
    let root = workspace();
    if !root.join("examples/iron-gallery").is_dir() {
        // A published copy of the crate has no workspace to read.
        eprintln!("SKIPPED (no workspace): a published copy of the crate has no source to compare");
        return;
    }
    let generated = generate(&root);
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/catalog.json");
    if std::env::var_os("IRON_BLESS").is_some() {
        std::fs::write(&path, &generated).expect("write the catalog");
        return;
    }
    let kept = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    if kept != generated {
        let kept_names: BTreeSet<&str> = kept.lines().filter_map(name_of).collect();
        let new_names: BTreeSet<&str> = generated.lines().filter_map(name_of).collect();
        let missing: Vec<&&str> = new_names.difference(&kept_names).collect();
        let gone: Vec<&&str> = kept_names.difference(&new_names).collect();
        panic!(
            "src/catalog.json is out of date (missing: {missing:?}; no longer there: {gone:?}; \
             or an entry changed). Write it again with \
             IRON_BLESS=1 cargo test -p iron-mcp --test catalog"
        );
    }
}

fn name_of(line: &str) -> Option<&str> {
    let rest = &line[line.find("\"name\":\"")? + 8..];
    Some(&rest[..rest.find('"')?])
}

/// The catalog covers the components the gallery shows, and each entry can
/// be built from what it lists.
#[test]
fn the_catalog_is_complete_enough_to_build_with() {
    let text = include_str!("../src/catalog.json");
    let catalog = Json::parse(text).expect("the catalog is JSON");
    let components = catalog
        .get("components")
        .and_then(Json::as_array)
        .expect("components");
    assert!(components.len() >= 150, "{} components", components.len());
    let names: BTreeSet<&str> = components
        .iter()
        .filter_map(|c| c.get("name").and_then(Json::as_str))
        .collect();
    for wanted in [
        "Md3Button",
        "Md3Switch",
        "Md3TextField",
        "FlexContainer",
        "Md3List",
    ] {
        assert!(names.contains(wanted), "{wanted} is in the catalog");
    }
    let buildable = components
        .iter()
        .filter(|c| {
            c.get("constructors")
                .and_then(Json::as_array)
                .is_some_and(|list| !list.is_empty())
        })
        .count();
    assert!(
        buildable * 10 >= components.len() * 9,
        "{buildable} of {} components have a constructor",
        components.len()
    );
}

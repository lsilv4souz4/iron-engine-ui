//! Icon scanner of `iron icons`: finds the icon names an app uses in its Rust
//! sources and combines them with the `icons.toml` manifest.
//!
//! This module does not know the icon catalog; the caller passes an
//! `is_known` predicate to [`resolve`].

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Manifest `icons.toml` of an app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconManifest {
    /// Icon styles to generate. Allowed values: `outlined`, `rounded`, `sharp`.
    pub styles: Vec<String>,
    /// Extra icon names to include even when they are not found in the sources.
    pub include: Vec<String>,
    /// Icon names to drop even when they were found in the sources.
    pub exclude: Vec<String>,
    /// Folders to scan, relative to the manifest directory. Empty means the app package dir.
    pub scan: Vec<String>,
    /// Output folder of the generated icons.
    pub out: String,
    /// Whether to include the names the engine draws itself.
    pub engine: bool,
    /// App helpers whose first string literal argument is an icon
    /// name, such as `symbol_button(rt, "play_arrow", ...)`.
    pub calls: Vec<String>,
}

impl Default for IconManifest {
    fn default() -> Self {
        Self {
            styles: vec!["outlined".to_string()],
            include: Vec::new(),
            exclude: Vec::new(),
            scan: Vec::new(),
            out: "assets/icons".to_string(),
            engine: true,
            calls: Vec::new(),
        }
    }
}

/// Parses the text of an `icons.toml` manifest.
///
/// Supports `#` comments, blank lines, an optional `[icons]` header, and the
/// keys `styles`, `include`, `exclude`, `scan`, `calls` (string arrays), `out`
/// (string) and `engine` (bool). Arrays may span several lines.
///
/// # Errors
///
/// Returns a message with the 1-based line number for syntax errors, unknown
/// keys, wrong value types, other table headers and unknown styles.
pub fn parse_manifest(text: &str) -> Result<IconManifest, String> {
    let mut manifest = IconManifest::default();
    let lines: Vec<&str> = text.lines().collect();
    let mut idx = 0;
    while let Some(raw) = lines.get(idx) {
        let lineno = idx + 1;
        idx += 1;
        let line = strip_toml_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if line == "[icons]" {
                continue;
            }
            return Err(format!("icons.toml line {lineno}: unknown table {line}"));
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| format!("icons.toml line {lineno}: expected `key = value`"))?;
        let key = key.trim();
        let mut value = value.trim().to_string();
        if value.starts_with('[') {
            while !array_closed(&value) {
                let Some(next) = lines.get(idx) else {
                    return Err(format!(
                        "icons.toml line {lineno}: array without the closing ]"
                    ));
                };
                idx += 1;
                value.push('\n');
                value.push_str(strip_toml_comment(next).trim());
            }
        }
        assign(&mut manifest, key, value.trim(), lineno)?;
    }
    Ok(manifest)
}

/// Stores one parsed `key = value` pair into the manifest.
fn assign(
    manifest: &mut IconManifest,
    key: &str,
    value: &str,
    lineno: usize,
) -> Result<(), String> {
    match key {
        "styles" => {
            let styles = parse_str_array(value, lineno)?;
            for style in &styles {
                if !matches!(style.as_str(), "outlined" | "rounded" | "sharp") {
                    return Err(format!(
                        "icons.toml line {lineno}: unknown style \"{style}\" (use outlined, rounded or sharp)"
                    ));
                }
            }
            manifest.styles = styles;
        }
        "include" => manifest.include = parse_str_array(value, lineno)?,
        "exclude" => manifest.exclude = parse_str_array(value, lineno)?,
        "scan" => manifest.scan = parse_str_array(value, lineno)?,
        "calls" => manifest.calls = parse_str_array(value, lineno)?,
        "out" => {
            let (text, rest) = parse_quoted(value)
                .ok_or_else(|| format!("icons.toml line {lineno}: expected quoted text"))?;
            if !rest.trim().is_empty() {
                return Err(format!(
                    "icons.toml line {lineno}: unexpected content after the text"
                ));
            }
            manifest.out = text;
        }
        "engine" => {
            manifest.engine = match value {
                "true" => true,
                "false" => false,
                _ => return Err(format!("icons.toml line {lineno}: expected true or false")),
            };
        }
        other => return Err(format!("icons.toml line {lineno}: unknown key {other}")),
    }
    Ok(())
}

/// Returns the line without its `#` comment (a `#` inside a string is kept).
fn strip_toml_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut escaped = false;
    for (pos, c) in line.char_indices() {
        if in_str {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
        } else if c == '"' {
            in_str = true;
        } else if c == '#' {
            return line.get(..pos).unwrap_or(line);
        }
    }
    line
}

/// Tells whether an array value has its closing `]` outside any string.
fn array_closed(value: &str) -> bool {
    let mut in_str = false;
    let mut escaped = false;
    for c in value.chars() {
        if in_str {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
        } else if c == '"' {
            in_str = true;
        } else if c == ']' {
            return true;
        }
    }
    false
}

/// Parses a quoted string at the start of `src`; returns the content and the rest.
/// Only `\"` and `\\` escapes are accepted.
fn parse_quoted(src: &str) -> Option<(String, &str)> {
    let mut chars = src.strip_prefix('"')?.char_indices();
    let mut out = String::new();
    while let Some((pos, c)) = chars.next() {
        match c {
            '"' => return src.get(pos + 2..).map(|rest| (out, rest)),
            '\\' => match chars.next() {
                Some((_, '"')) => out.push('"'),
                Some((_, '\\')) => out.push('\\'),
                _ => return None,
            },
            _ => out.push(c),
        }
    }
    None
}

/// Parses a `["a", "b",]` array of strings (trailing comma allowed).
fn parse_str_array(value: &str, lineno: usize) -> Result<Vec<String>, String> {
    let err = || format!("icons.toml line {lineno}: expected an array of quoted texts");
    let mut rest = value.trim().strip_prefix('[').ok_or_else(err)?.trim_start();
    let mut out = Vec::new();
    loop {
        if let Some(after) = rest.strip_prefix(']') {
            rest = after;
            break;
        }
        let (text, after) = parse_quoted(rest).ok_or_else(err)?;
        out.push(text);
        rest = after.trim_start();
        if let Some(after) = rest.strip_prefix(',') {
            rest = after.trim_start();
        } else if let Some(after) = rest.strip_prefix(']') {
            rest = after;
            break;
        } else {
            return Err(err());
        }
    }
    if !rest.trim().is_empty() {
        return Err(format!(
            "icons.toml line {lineno}: unexpected content after the array"
        ));
    }
    Ok(out)
}

/// How a name was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum UsageKind {
    /// A call such as `with_symbol("add")`; the string literal is the name.
    Call,
    /// A constant path such as `icons::VIDEO_LIBRARY`; the name is lowercased.
    Const,
}

/// A name found in a source file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Usage {
    /// The icon name.
    pub name: String,
    /// The source file, relative to the scanned root (the file name when the root is a file).
    pub file: PathBuf,
    /// The 1-based line number.
    pub line: usize,
    /// How the name was found.
    pub kind: UsageKind,
}

/// Finds icon names in the text of a Rust source.
///
/// Returns `(name, line, kind)` triples in source order. Line comments
/// (`//`) are ignored, while `//` inside string literals is not a comment.
#[cfg(test)]
pub fn scan_text(text: &str) -> Vec<(String, usize, UsageKind)> {
    scan_text_with(text, &[])
}

/// Finds icon names in the text of a Rust source, also reading the first
/// string literal passed to each helper named in `calls`.
///
/// Returns `(name, line, kind)` triples in source order. Line comments
/// (`//`) are ignored, while `//` inside string literals is not a comment.
pub fn scan_text_with(text: &str, calls: &[String]) -> Vec<(String, usize, UsageKind)> {
    let mut result = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let mut found = Vec::new();
        scan_line(line, calls, &mut found);
        for (name, kind) in found {
            result.push((name, idx + 1, kind));
        }
    }
    result
}

/// Scans one line of Rust code, appending the names found to `out`.
fn scan_line(line: &str, calls: &[String], out: &mut Vec<(String, UsageKind)>) {
    let chars: Vec<char> = line.chars().collect();
    let at = |i: usize| chars.get(i).copied();
    let mut i = 0;
    while let Some(c) = at(i) {
        if c == '/' && at(i + 1) == Some('/') {
            break;
        }
        if c == '"' {
            i = skip_string(&chars, i + 1);
            continue;
        }
        if c == '\'' {
            // Char literals such as '"' or '\'' must not open a string.
            if at(i + 1) == Some('\\') && at(i + 3) == Some('\'') {
                i += 4;
            } else if at(i + 2) == Some('\'') {
                i += 3;
            } else {
                i += 1;
            }
            continue;
        }
        if c.is_ascii_digit() {
            while at(i).is_some_and(is_ident_char) {
                i += 1;
            }
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while at(i).is_some_and(is_ident_char) {
                i += 1;
            }
            let ident = text_of(&chars, start, i);
            if calls.contains(&ident) {
                if let Some(name) = first_literal(&chars, i) {
                    out.push((name, UsageKind::Call));
                }
            } else if ident.to_ascii_lowercase().contains("symbol") || ident.ends_with("icon") {
                // `with_symbol("add")`, and the icon setters that take a
                // symbol name or an SVG path (`with_icon("dashboard")`,
                // `with_trailing_icon(..)`, `ToolbarItem::icon(..)`): a path
                // is not a literal name and is dropped here or by the
                // catalog (IMM-V3).
                if let Some(name) = call_name(&chars, i) {
                    out.push((name, UsageKind::Call));
                }
            } else if ident == "icons" && at(i) == Some(':') && at(i + 1) == Some(':') {
                let start = i + 2;
                let mut end = start;
                while at(end).is_some_and(is_ident_char) {
                    end += 1;
                }
                let id = text_of(&chars, start, end);
                let first_ok = id
                    .chars()
                    .next()
                    .is_some_and(|f| f.is_ascii_uppercase() || f.is_ascii_digit());
                if first_ok
                    && id
                        .chars()
                        .all(|f| f.is_ascii_uppercase() || f.is_ascii_digit() || f == '_')
                {
                    out.push((id.to_ascii_lowercase(), UsageKind::Const));
                }
                i = end;
            }
            continue;
        }
        i += 1;
    }
}

/// Returns the index just after the closing quote of a string whose content starts at `i`.
fn skip_string(chars: &[char], mut i: usize) -> usize {
    while let Some(&c) = chars.get(i) {
        if c == '\\' {
            i += 2;
        } else if c == '"' {
            return i + 1;
        } else {
            i += 1;
        }
    }
    i
}

/// Reads the first string literal among the arguments of the call that opens
/// at `i` (same line, nested parentheses skipped). Same name rules as
/// [`call_name`].
fn first_literal(chars: &[char], mut i: usize) -> Option<String> {
    let at = |j: usize| chars.get(j).copied();
    while at(i).is_some_and(char::is_whitespace) {
        i += 1;
    }
    if at(i) != Some('(') {
        return None;
    }
    let mut depth = 0usize;
    while let Some(c) = at(i) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return None;
                }
            }
            '"' if depth == 1 => {
                let end = skip_string(chars, i + 1);
                let name = text_of(chars, i + 1, end.saturating_sub(1));
                let valid = !name.is_empty()
                    && name
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
                return valid.then_some(name);
            }
            '"' => {
                i = skip_string(chars, i + 1);
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Reads `( "name" )` after a `symbol`-like identifier ending at `i`.
/// Returns the name only when it is made of `[a-z0-9_]`.
fn call_name(chars: &[char], mut i: usize) -> Option<String> {
    let at = |j: usize| chars.get(j).copied();
    while at(i).is_some_and(char::is_whitespace) {
        i += 1;
    }
    if at(i) != Some('(') {
        return None;
    }
    i += 1;
    while at(i).is_some_and(char::is_whitespace) {
        i += 1;
    }
    if at(i) != Some('"') {
        return None;
    }
    i += 1;
    let start = i;
    while at(i).is_some_and(|c| c != '"') {
        i += 1;
    }
    if at(i) != Some('"') {
        return None;
    }
    let name = text_of(chars, start, i);
    let valid = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if valid {
        Some(name)
    } else {
        None
    }
}

/// Whether a character may continue a Rust identifier.
fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Collects `chars[start..end]` into a string (empty when out of range).
fn text_of(chars: &[char], start: usize, end: usize) -> String {
    chars
        .get(start..end)
        .map(|s| s.iter().collect())
        .unwrap_or_default()
}

/// Scans a `.rs` file and appends its usages, labelled with `rel`.
fn scan_file(path: &Path, rel: &Path, calls: &[String], out: &mut Vec<Usage>) -> io::Result<()> {
    let bytes = fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    for (name, line, kind) in scan_text_with(&text, calls) {
        out.push(Usage {
            name,
            file: rel.to_path_buf(),
            line,
            kind,
        });
    }
    Ok(())
}

/// Whether a path has the `.rs` extension.
fn is_rs(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "rs")
}

/// Recursively walks `dir`, scanning every `.rs` file.
fn walk(root: &Path, dir: &Path, calls: &[String], out: &mut Vec<Usage>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name == "target" || name == "node_modules" || name.starts_with('.') {
                continue;
            }
            walk(root, &path, calls, out)?;
        } else if file_type.is_file() && is_rs(&path) {
            let rel = path
                .strip_prefix(root)
                .map(Path::to_path_buf)
                .unwrap_or_else(|_| path.clone());
            scan_file(&path, &rel, calls, out)?;
        }
    }
    Ok(())
}

/// Scans `root` for icon usages.
///
/// `root` may be a directory (walked recursively; only `*.rs` files; folders
/// named `target`, `node_modules` or starting with `.` are skipped) or a single
/// `.rs` file. Usage file paths are relative to `root`.
///
/// # Errors
///
/// Returns the I/O error when a directory or file cannot be read.
#[cfg(test)]
pub fn scan_dir(root: &Path) -> io::Result<Vec<Usage>> {
    scan_dir_with(root, &[])
}

/// Scans `root` for icon usages, also reading the helpers of `icons.toml`
/// `calls`.
///
/// `root` may be a directory (walked recursively; only `*.rs` files; folders
/// named `target`, `node_modules` or starting with `.` are skipped) or a single
/// `.rs` file. Usage file paths are relative to `root`.
///
/// # Errors
///
/// Returns the I/O error when a directory or file cannot be read.
pub fn scan_dir_with(root: &Path, calls: &[String]) -> io::Result<Vec<Usage>> {
    let mut out = Vec::new();
    if root.is_file() {
        if is_rs(root) {
            let name = root.file_name().map(PathBuf::from).unwrap_or_default();
            scan_file(root, &name, calls, &mut out)?;
        }
    } else {
        walk(root, root, calls, &mut out)?;
    }
    out.sort();
    Ok(out)
}

/// Result of combining scan + manifest.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resolved {
    /// The final set of icon names.
    pub names: std::collections::BTreeSet<String>,
    /// Human-readable reports of unknown names, sorted and deduplicated.
    pub unknown: Vec<String>,
}

/// Combines the scanned usages and the manifest into the final icon set.
///
/// Order: `Call` usages (unknown ones are reported), `Const` usages (unknown
/// ones are ignored silently), `manifest.include` (unknown ones are reported),
/// `engine_names` when `manifest.engine` is set (unknown ones are ignored),
/// and finally `manifest.exclude` removes names from the set.
pub fn resolve(
    manifest: &IconManifest,
    usages: &[Usage],
    engine_names: &[&str],
    is_known: impl Fn(&str) -> bool,
) -> Resolved {
    let mut names = std::collections::BTreeSet::new();
    let mut unknown = std::collections::BTreeSet::new();

    for usage in usages.iter().filter(|u| u.kind == UsageKind::Call) {
        if is_known(usage.name.as_str()) {
            names.insert(usage.name.clone());
        } else {
            unknown.insert(format!(
                "{}:{}: unknown symbol \"{}\"",
                usage.file.display(),
                usage.line,
                usage.name
            ));
        }
    }

    for usage in usages.iter().filter(|u| u.kind == UsageKind::Const) {
        if is_known(usage.name.as_str()) {
            names.insert(usage.name.clone());
        }
    }

    for name in &manifest.include {
        if is_known(name.as_str()) {
            names.insert(name.clone());
        } else {
            unknown.insert(format!("icons.toml include: unknown symbol \"{name}\""));
        }
    }

    if manifest.engine {
        for name in engine_names {
            if is_known(name) {
                names.insert((*name).to_string());
            }
        }
    }

    for name in &manifest.exclude {
        names.remove(name.as_str());
    }

    Resolved {
        names,
        unknown: unknown.into_iter().collect(),
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    fn unique_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        std::env::temp_dir().join(format!(
            "iron_icons_scan_{tag}_{}_{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn manifest_defaults() {
        let m = IconManifest::default();
        assert_eq!(m.styles, vec!["outlined".to_string()]);
        assert!(m.include.is_empty());
        assert!(m.exclude.is_empty());
        assert!(m.scan.is_empty());
        assert_eq!(m.out, "assets/icons");
        assert!(m.engine);
        assert_eq!(parse_manifest("").unwrap(), m);
    }

    #[test]
    fn manifest_full_with_comments_and_multiline_arrays() {
        let text = r#"
# comment at the top
[icons]
styles = ["outlined", "rounded"] # trailing
include = [
    "home",   # house
    "close",
]
exclude = []
scan = ["src", "ui/parts",]
out = "assets/ic#ons"
engine = false
"#;
        let m = parse_manifest(text).unwrap();
        assert_eq!(m.styles, vec!["outlined", "rounded"]);
        assert_eq!(m.include, vec!["home", "close"]);
        assert!(m.exclude.is_empty());
        assert_eq!(m.scan, vec!["src", "ui/parts"]);
        assert_eq!(m.out, "assets/ic#ons");
        assert!(!m.engine);
    }

    #[test]
    fn manifest_unknown_key_reports_line() {
        let err = parse_manifest("[icons]\n\nfoo = true\n").unwrap_err();
        assert!(err.contains("line 3"), "{err}");
        assert!(err.contains("foo"), "{err}");
    }

    #[test]
    fn manifest_bad_style_and_types() {
        let err = parse_manifest("styles = [\"neon\"]\n").unwrap_err();
        assert!(err.contains("neon"), "{err}");
        assert!(err.contains("line 1"), "{err}");
        assert!(parse_manifest("engine = \"yes\"\n").is_err());
        assert!(parse_manifest("include = \"home\"\n").is_err());
        assert!(parse_manifest("[other]\n").is_err());
        assert!(parse_manifest("include = [\"a\"\n").is_err());
    }

    #[test]
    fn scan_text_calls() {
        let src = "b.with_symbol(\"add\");\n\
                   let x = Md3IconButton::symbol( \"close\" );\n\
                   find_symbol(\"home\")\n\
                   // find_symbol(\"nope\")\n\
                   let u = \"http://x\"; b.symbol(\"search\")\n\
                   with_selected_symbol(\"Bad-Name\")\n\
                   b.with_icon(\"dashboard\").with_trailing_icon(\"arrow_drop_down\")\n\
                   b.with_icon(Md3IconPaths::ADD).with_icon_size(24)\n";
        let found = scan_text(src);
        assert_eq!(
            found,
            vec![
                ("add".to_string(), 1, UsageKind::Call),
                ("close".to_string(), 2, UsageKind::Call),
                ("home".to_string(), 3, UsageKind::Call),
                ("search".to_string(), 5, UsageKind::Call),
                ("dashboard".to_string(), 7, UsageKind::Call),
                ("arrow_drop_down".to_string(), 7, UsageKind::Call),
            ]
        );
    }

    /// Helpers listed in `calls` give their first string literal.
    #[test]
    fn scan_text_reads_declared_helpers() {
        let calls = vec!["symbol_button".to_string(), "tool".to_string()];
        let src = "symbol_button(rt, \"play_arrow\", \"Tocar\");
\n                   tool(f(1, \"x y\"), \"content_cut\")
\n                   other(rt, \"ignored\")
\n                   symbol_button(rt, name)";
        let names: Vec<String> = scan_text_with(src, &calls)
            .into_iter()
            .map(|(n, _, _)| n)
            .collect();
        assert_eq!(names, ["play_arrow", "content_cut"]);
        assert!(scan_text(src).is_empty());
        let manifest = parse_manifest("calls = [\"symbol_button\"]").unwrap_or_default();
        assert_eq!(manifest.calls, ["symbol_button"]);
    }

    #[test]
    fn scan_text_consts() {
        let found = scan_text("let a = icons::VIDEO_LIBRARY;\nlet b = icons::Foo;\n");
        assert_eq!(
            found,
            vec![("video_library".to_string(), 1, UsageKind::Const)]
        );
    }

    #[test]
    fn scan_dir_walks_rs_files_and_skips_folders() -> Result<(), String> {
        let base = unique_dir("walk");
        let io = |e: io::Error| e.to_string();
        fs::create_dir_all(base.join("sub")).map_err(io)?;
        fs::create_dir_all(base.join("target")).map_err(io)?;
        fs::create_dir_all(base.join(".hidden")).map_err(io)?;
        fs::create_dir_all(base.join("node_modules")).map_err(io)?;
        fs::write(base.join("a.rs"), "b.symbol(\"add\");\n").map_err(io)?;
        fs::write(base.join("sub").join("c.rs"), "icons::VIDEO_LIBRARY\n").map_err(io)?;
        fs::write(base.join("target").join("t.rs"), "b.symbol(\"skip\");\n").map_err(io)?;
        fs::write(base.join(".hidden").join("h.rs"), "b.symbol(\"skip\");\n").map_err(io)?;
        fs::write(
            base.join("node_modules").join("n.rs"),
            "b.symbol(\"skip\");\n",
        )
        .map_err(io)?;
        fs::write(base.join("notes.txt"), "symbol(\"skip\")\n").map_err(io)?;

        let result = scan_dir(&base).map_err(io);
        let single = scan_dir(&base.join("a.rs")).map_err(io);
        let _ = fs::remove_dir_all(&base);

        let usages = result?;
        assert_eq!(
            usages,
            vec![
                Usage {
                    name: "add".to_string(),
                    file: PathBuf::from("a.rs"),
                    line: 1,
                    kind: UsageKind::Call,
                },
                Usage {
                    name: "video_library".to_string(),
                    file: PathBuf::from("sub").join("c.rs"),
                    line: 1,
                    kind: UsageKind::Const,
                },
            ]
        );
        let single = single?;
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].file, PathBuf::from("a.rs"));
        Ok(())
    }

    #[test]
    fn resolve_combines_sources() {
        let manifest = IconManifest {
            include: vec!["star".to_string(), "x".to_string()],
            exclude: vec!["close".to_string()],
            ..IconManifest::default()
        };
        let usage = |name: &str, kind: UsageKind| Usage {
            name: name.to_string(),
            file: PathBuf::from("src/main.rs"),
            line: 12,
            kind,
        };
        let usages = vec![
            usage("add", UsageKind::Call),
            usage("close", UsageKind::Call),
            usage("hom", UsageKind::Call),
            usage("video_library", UsageKind::Const),
            usage("foo", UsageKind::Const),
        ];
        let known = |n: &str| matches!(n, "add" | "close" | "video_library" | "star" | "settings");
        let resolved = resolve(&manifest, &usages, &["settings", "nope"], known);
        let names: Vec<&str> = resolved.names.iter().map(String::as_str).collect();
        assert_eq!(names, vec!["add", "settings", "star", "video_library"]);
        assert_eq!(
            resolved.unknown,
            vec![
                "icons.toml include: unknown symbol \"x\"".to_string(),
                "src/main.rs:12: unknown symbol \"hom\"".to_string(),
            ]
        );

        let no_engine = IconManifest {
            engine: false,
            ..manifest
        };
        let resolved = resolve(&no_engine, &usages, &["settings"], known);
        assert!(!resolved.names.contains("settings"));
    }
}

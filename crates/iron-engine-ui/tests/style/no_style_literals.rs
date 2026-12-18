//! Guard: corner radii (and the legacy white surface) must not come back as
//! literals in component code. Style comes from the theme (`StyleSlot`),
//! the local override from `ThemeScope`, then `with_style(StyleOverride)`.
//!
//! Forbidden (see `docs/referencia/estilo-do-app.md`, "Guard"):
//! - F1: a non-zero float literal in the value of `corner_radii:`, `radii:`,
//!   `corner_radius:`, `CornerRadius4::all(`, `CornerRadius4 {`,
//!   `.with_corner_radius(`.
//! - F2: `const NAME: f32 = <non-zero literal>` where NAME has RADIUS or CORNER.
//! - F3: `radius_dp(` together with `ShapeCorner`/`CornerRole` outside md3-design.
//! - F4: in a file that paints the resting entry of a `StyleSlot` (any slot
//!   outside `OWN_LOOK_SLOTS`), a scheme color read by role (a
//!   `DynamicScheme` field `surface*`, `outline*`, `inverse_surface`, whatever
//!   the receiver is called) or an elevation level
//!   (`Elevation::Level*`, `ElevationLevel::*`) outside a marker
//!   `// style-variant: <reason>` (on the statement, or on its own line above
//!   it). A stale marker or one with no reason fails too.
//! - F5: any `LEGACY_` identifier (color sentinels).
//! - F6: every `StyleSlot` has a row in the doc's slot table (between the
//!   `slot-table` markers) with the built-in values, and no row is extra.
//!
//! Allowed: `0.0`; values whose only literals halve something (`* 0.5`,
//! `/ 2.0`) or that derive from a parent radius (`concentric(`); non-literal
//! values; a literal marked
//! `// geometry: <reason>` on its line or the line above. A marker with no
//! radius construct (stale) or with no reason fails too.
//!
//! The source comes from `support/source.rs`: strings and comments are
//! blanked before matching, and only the items behind `#[cfg(test)]` are cut
//! (a test module, a test field, a test `use`); the rest of the file is
//! scanned. A marker covers its own line or the statement right below it; a
//! marker above a `fn` covers the whole function only when the function name
//! has `_variant_` in it. The number of markers is capped by
//! `MAX_GEOMETRY_MARKERS` and `MAX_VARIANT_MARKERS`: a new marker is a
//! decision to review, not a way to silence the guard.

#![allow(clippy::indexing_slicing, clippy::expect_used)]

use crate::source::{rs_files, Source};
use std::fs;
use std::path::Path;

/// Cap of `// geometry:` markers in the scanned source (a ratchet: lower it
/// when markers go away, raise it only with a reason in the commit).
const MAX_GEOMETRY_MARKERS: usize = 19;
/// Cap of `// style-variant:` markers in the scanned source.
const MAX_VARIANT_MARKERS: usize = 46;

const SCOPE: &[&str] = &[
    "iron-controls/src",
    "iron-components/src",
    "iron-components-data/src",
    "iron-components-document/src",
    "iron-engine-core/src/core/widget",
    "iron-engine-core/src/scene",
    "md3-charts/src",
    "iron-webview/src",
    "iron-host-winit/src",
    "iron-scene3d/src",
];

/// Files that only forward an explicit radius parameter (public API).
const FORWARDERS: &[&str] = &["box_style.rs", "material.rs"];

const F1_TOKENS: &[&str] = &[
    "corner_radii:",
    "radii:",
    "corner_radius:",
    "CornerRadius4::all(",
    "CornerRadius4 {",
    ".with_corner_radius(",
];

/// One finding: 1-based line and message.
type Finding = (usize, String);

/// Reason after `// geometry:` on a line, if the marker is present.
fn marker(line: &str) -> Option<&str> {
    line.find("// geometry:")
        .map(|at| line[at + "// geometry:".len()..].trim())
}

fn has_valid_marker(lines: &[String], index: usize) -> bool {
    let here = marker(&lines[index]).is_some_and(|r| !r.is_empty());
    let above = index > 0 && marker(&lines[index - 1]).is_some_and(|r| !r.is_empty());
    here || above
}

/// Non-zero float literals (`4.0`, `0.5`) of an expression, in order.
fn float_literals(text: &str) -> Vec<f32> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        let prev_ident = i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
        if c.is_ascii_digit() && !prev_ident {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                i += 1;
            }
            let mut is_float = false;
            if i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
                is_float = true;
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if is_float {
                if let Ok(v) = text[start..i].replace('_', "").parse::<f32>() {
                    out.push(v);
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

/// True when the expression only halves something (a circle or pill of the
/// element itself, e.g. `rect.height * 0.5`, `size / 2.0`) or derives from a
/// parent radius (`ShapeTokens::concentric`).
fn size_derived(expr: &str) -> bool {
    expr.contains("concentric(")
        || float_literals(expr)
            .iter()
            .all(|v| *v == 0.5 || *v == 2.0 || *v == 0.0)
}

/// The text of the value that starts right after `token_end` in `lines[index]`.
fn value_after(lines: &[String], index: usize, token_end: usize, opens: bool) -> String {
    let mut depth = if opens { 1i32 } else { 0 };
    let mut out = String::new();
    let mut first = true;
    for line in lines.iter().skip(index).take(12) {
        let code = line.as_str();
        let part = if first { &code[token_end..] } else { code };
        first = false;
        for ch in part.chars() {
            match ch {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => {
                    depth -= 1;
                    if depth < 0 {
                        return out;
                    }
                    if depth == 0 && opens {
                        return out;
                    }
                }
                ',' | ';' if depth == 0 => return out,
                _ => {}
            }
            out.push(ch);
        }
        out.push(' ');
    }
    out
}

fn is_const_radius(code: &str) -> Option<f32> {
    let at = code.find("const ")?;
    let rest = &code[at + 6..];
    let (name, after) = rest.split_once(':')?;
    let upper = name.trim().to_ascii_uppercase();
    if !(upper.contains("RADIUS") || upper.contains("CORNER")) || upper.contains("ANGLE") {
        return None;
    }
    let after = after.trim_start();
    let value = after.strip_prefix("f32")?.trim_start().strip_prefix('=')?;
    float_literals(value).into_iter().find(|v| *v != 0.0)
}

/// Scans one file's text. `forwarder` skips F1 (explicit-radius APIs).
fn scan(source: &Source, forwarder: bool) -> Vec<Finding> {
    let production = source.code_text();
    let lines = &source.code;
    let markers = &source.raw;
    let mut found = Vec::new();
    let mut construct_lines = vec![false; lines.len()];
    for (index, code) in lines.iter().enumerate() {
        let code = code.as_str();
        if code.contains("LEGACY_") {
            found.push((index + 1, "F5: LEGACY_ color sentinel".to_string()));
        }
        if code.contains("radius_dp(")
            && (production.contains("ShapeCorner") || production.contains("CornerRole"))
        {
            found.push((index + 1, "F3: radius_dp outside md3-design".to_string()));
        }
        if is_const_radius(code).is_some() {
            construct_lines[index] = true;
            if !has_valid_marker(markers, index) {
                found.push((index + 1, format!("F2: radius const `{}`", code.trim())));
            }
        }
        for token in F1_TOKENS {
            let mut from = 0;
            while let Some(at) = code[from..].find(token) {
                let start = from + at;
                let end = start + token.len();
                from = end;
                let prev = code[..start].chars().next_back();
                if prev.is_some_and(|c| c.is_alphanumeric() || c == '_') && !token.starts_with('.')
                {
                    continue; // `radii:` inside `corner_radii:`
                }
                if code[..start].trim_end().ends_with("->") {
                    continue; // a signature, not a value
                }
                construct_lines[index] = true;
                if forwarder {
                    continue;
                }
                let opens = token.ends_with('(') || token.ends_with('{');
                let value = value_after(lines, index, end, opens);
                let literals: Vec<f32> = float_literals(&value)
                    .into_iter()
                    .filter(|v| *v != 0.0)
                    .collect();
                if literals.is_empty() || size_derived(&value) {
                    continue;
                }
                if !has_valid_marker(markers, index) {
                    found.push((
                        index + 1,
                        format!("F1: literal radius `{}{}`", token, value.trim()),
                    ));
                }
            }
        }
    }
    for (index, raw) in markers.iter().enumerate() {
        if let Some(reason) = marker(raw) {
            let constructs =
                construct_lines[index] || construct_lines.get(index + 1).copied().unwrap_or(false);
            if reason.is_empty() {
                found.push((
                    index + 1,
                    "marker `// geometry:` without reason".to_string(),
                ));
            } else if !constructs {
                found.push((index + 1, "stale `// geometry:` marker".to_string()));
            }
        }
    }
    found
}

#[test]
fn components_have_no_literal_style() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for scope in SCOPE {
        files.extend(rs_files(&crates.join(scope)).into_iter().filter(|path| {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let in_tests = path.components().any(|c| c.as_os_str() == "tests");
            !in_tests && name != "tests.rs" && !name.contains("_test")
        }));
    }
    assert!(files.len() > 100, "scope found only {} files", files.len());
    let mut problems = Vec::new();
    let mut markers = 0usize;
    let mut variants = 0usize;
    for file in &files {
        let Ok(text) = fs::read_to_string(file) else {
            continue;
        };
        let source = Source::parse(&text);
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let forwarder = FORWARDERS.contains(&name);
        markers += source.count_raw("// geometry:");
        variants += source.count_raw(VARIANT);
        let mut findings = scan(&source, forwarder);
        findings.extend(scan_f4(&source));
        for (line, message) in findings {
            problems.push(format!("{}:{line}: {message}", file.display()));
        }
    }
    println!(
        "{} files scanned, {markers} geometry markers, {variants} style-variant markers",
        files.len()
    );
    assert!(
        markers <= MAX_GEOMETRY_MARKERS,
        "{markers} `// geometry:` markers, the cap is {MAX_GEOMETRY_MARKERS}"
    );
    assert!(
        variants <= MAX_VARIANT_MARKERS,
        "{variants} `// style-variant:` markers, the cap is {MAX_VARIANT_MARKERS}"
    );
    assert!(
        problems.is_empty(),
        "style literals found (use a StyleSlot role, or mark internal geometry with `// geometry: <reason>`):\n{}",
        problems.join("\n")
    );
}

// Self-test: positive and negative fixtures.

fn fails(code: &str) -> bool {
    !scan(&Source::parse(code), false).is_empty()
}

#[test]
fn guard_rejects_reintroduced_literals() {
    assert!(fails("let s = Foo { corner_radii: [4.0; 4] };"));
    assert!(fails(
        "let s = Foo { corner_radii: [12.0, 12.0, 0.0, 0.0] };"
    ));
    assert!(fails("let r = CornerRadius4::all(8.0);"));
    assert!(fails("b.with_corner_radius(6.0)"));
    assert!(fails("const CHIP_RADIUS: f32 = 8.0;"));
    assert!(fails("pub const SKELETON_CORNER_SMALL_DP: f32 = 4.0;"));
    assert!(fails("const INSIDE_CORNER: f32 = 2.0;"));
    assert!(fails("corner_radii: [1.0; 4], // geometry:"));
    assert!(fails("let x = 1; // geometry: caret"));
    assert!(fails("let c = LEGACY_SURFACE;"));
    assert!(fails("const LEGACY_ICON: Argb = Argb::WHITE;"));
    assert!(fails("let c = LEGACY_BADGE_TEXT;"));
    assert!(fails("corner_radii: [r.height * 0.5 + 3.0; 4],"));
    assert!(fails("radii: [4.0; 4],"));
    assert!(fails("fn x() { let _ = CornerRadius4::all(8.0); }"));
    // What follows a test item is scanned: a test field, a test `use`, a
    // test function, then production code.
    assert!(fails(
        "struct S {\n    #[cfg(test)]\n    a: u8,\n}\nfn x() { let _ = CornerRadius4::all(8.0); }"
    ));
    assert!(fails(
        "#[cfg(test)]\nuse a::b;\nfn x() { let _ = CornerRadius4::all(8.0); }"
    ));
    assert!(fails(
        "#[cfg(test)]\nmod t { fn f() {} }\nconst A_RADIUS: f32 = 8.0;"
    ));
    // A `//` inside a string does not hide the code after it.
    assert!(fails(
        "let m = \"a // b\"; let r = CornerRadius4::all(8.0);"
    ));
    // A block comment does not hide code after it.
    assert!(fails("/* note */ let r = CornerRadius4::all(8.0);"));
}

#[test]
fn guard_accepts_allowed_forms() {
    assert!(!fails("let s = Foo { corner_radii: [0.0; 4] };"));
    assert!(!fails("let s = Foo { corner_radii: [r.height * 0.5; 4] };"));
    assert!(!fails("let s = Foo { corner_radii: [radius; 4] };"));
    assert!(!fails("corner_radii: [1.0; 4], // geometry: caret"));
    assert!(!fails(
        "// geometry: search highlight\ncorner_radii: [2.0; 4],"
    ));
    assert!(!fails(
        "const HANDLE_RADIUS: f32 = 8.0; // geometry: bezier handle"
    ));
    assert!(!fails("const CORNER_ANGLE: f32 = 0.0;"));
    // Test modules are cut, and only them.
    assert!(!fails(
        "fn a() {}\n#[cfg(test)]\nmod t { const X_RADIUS: f32 = 3.0; }"
    ));
    // Strings and comments are not code.
    assert!(!fails(
        "let m = \"corner_radii: [4.0; 4]\"; // CornerRadius4::all(8.0)"
    ));
    assert!(!fails("let m = \"a // b\"; let n = 1;"));
    assert!(!fails("/* CornerRadius4::all(8.0) */ let n = 1;"));
}

// F4: fill, border and elevation of a component with a slot come from the slot.

const VARIANT: &str = "// style-variant:";

/// Reason after `// style-variant:` on a line, if the marker is present.
fn variant_marker(line: &str) -> Option<&str> {
    line.find(VARIANT)
        .map(|at| line[at + VARIANT.len()..].trim())
}

/// Fields of `struct <name>` in `source` whose type is `ty`.
fn fields_of(source: &str, name: &str, ty: Option<&str>) -> Vec<String> {
    let head = format!("pub struct {name} {{");
    let Some(at) = source.find(&head) else {
        return Vec::new();
    };
    let body = &source[at + head.len()..];
    let body = &body[..body.find("\n}").unwrap_or(body.len())];
    let mut out = Vec::new();
    for line in body.lines() {
        let Some(rest) = line.trim().strip_prefix("pub ") else {
            continue;
        };
        let Some((field, field_ty)) = rest.split_once(':') else {
            continue;
        };
        if ty.is_none_or(|t| field_ty.trim().trim_end_matches(',') == t) {
            out.push(field.trim().to_string());
        }
    }
    out
}

/// What the guard reads from the code of `md3-design`, so a new color role
/// or surface field needs no edit here: the roles chosen by color
/// (`DynamicScheme`'s `surface*`, `outline*`, `inverse_surface` fields) and
/// the fields of `SurfaceStyle` (`slot.surface.fill`, not a scheme color).
struct Roles {
    scheme: Vec<String>,
    surface_style: Vec<String>,
}

fn roles() -> &'static Roles {
    static ROLES: std::sync::OnceLock<Roles> = std::sync::OnceLock::new();
    ROLES.get_or_init(|| {
        let design = Path::new(env!("CARGO_MANIFEST_DIR")).join("../md3-design/src");
        let read = |file: &str| fs::read_to_string(design.join(file)).unwrap_or_default();
        let scheme = fields_of(&read("color/scheme.rs"), "DynamicScheme", Some("Argb"))
            .into_iter()
            .filter(|f| {
                f.starts_with("surface") || f.starts_with("outline") || f == "inverse_surface"
            })
            .collect();
        let surface_style = fields_of(&read("app_style.rs"), "SurfaceStyle", None);
        Roles {
            scheme,
            surface_style,
        }
    })
}

/// What `code` reads by role: a scheme color (a `DynamicScheme` field such as
/// `.surface_container` or `.outline`, whatever the receiver is called) or an
/// elevation level (`Elevation::Level1`, `ElevationLevel::Level4`).
fn f4_hit(code: &str) -> Option<String> {
    for level in ["Elevation::Level", "ElevationLevel::"] {
        if let Some(at) = code.find(level) {
            let tail: String = code[at..]
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == ':' || *c == '_')
                .collect();
            return Some(tail);
        }
    }
    let roles = roles();
    let mut from = 0;
    while let Some(at) = code[from..].find('.') {
        let dot = from + at;
        from = dot + 1;
        if code[..dot].ends_with('.') || code[dot + 1..].starts_with('.') {
            continue; // a range
        }
        let field: String = code[dot + 1..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let end = dot + 1 + field.len();
        if !roles.scheme.contains(&field) || code.as_bytes().get(end) == Some(&b'(') {
            continue; // not a role, or a method such as `.surface(..)`
        }
        // `slot.surface.fill`: the `surface` of a slot, not of a scheme.
        if let Some(next) = code[end..].strip_prefix('.') {
            let name: String = next
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if roles.surface_style.contains(&name) {
                continue;
            }
        }
        return Some(format!(".{field}"));
    }
    None
}

/// Statement that starts at `index`: the last line it spans (parentheses and
/// brackets balanced, ends with `;`, `,`, `{`, `}` or `=>`; at most 12 lines).
fn statement_end(code: &[String], index: usize) -> usize {
    let mut depth = 0i32;
    for (k, line) in code.iter().enumerate().skip(index).take(12) {
        for ch in line.chars() {
            match ch {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                _ => {}
            }
        }
        let t = line.trim_end();
        if depth <= 0 && (t.ends_with([';', ',', '{', '}']) || t.ends_with("=>")) {
            return k;
        }
    }
    index
}

/// Name of the function declared on `line`, if any.
fn fn_name(line: &str) -> Option<String> {
    let t = line.trim_start();
    let head = t.split('(').next().unwrap_or("");
    let words: Vec<&str> = head.split_whitespace().collect();
    let at = words.iter().position(|w| *w == "fn")?;
    let name = words.get(at + 1)?;
    Some(name.split('<').next().unwrap_or(name).to_string())
}

/// Line range `[first, last]` that a `// style-variant:` marker on `index`
/// covers. A marker after code covers that statement. A marker on its own
/// covers the statement right below it, or the whole function when that is a
/// function with `_variant_` in its name.
fn variant_scope(code: &[String], index: usize) -> (usize, usize) {
    if !code[index].trim().is_empty() {
        return (index, statement_end(code, index));
    }
    for next in index + 1..code.len().min(index + 4) {
        let t = code[next].trim_start();
        if t.is_empty() && !code[next].is_empty() {
            continue; // a comment line (blanked)
        }
        if t.is_empty() {
            break;
        }
        if t.starts_with("#[") {
            continue;
        }
        if fn_name(t).is_some_and(|n| n.contains("_variant_")) {
            let indent = code[next].len() - t.len();
            for (last, line) in code.iter().enumerate().skip(next + 1) {
                let lt = line.trim_start();
                if lt.starts_with('}') && line.len() - lt.len() == indent {
                    return (index, last);
                }
            }
            return (index, code.len() - 1);
        }
        return (index, statement_end(code, next));
    }
    (index, index)
}

/// Slots read only for their interaction-state patches: the component
/// computes its resting look by itself (`OwnLook`) and the theme's resting
/// entry of the slot is never painted, so its role literals are its look, not
/// a bypass of the slot.
const OWN_LOOK_SLOTS: &[&str] = &[
    "ToggleButton",
    "ButtonGroup",
    "SegmentedButton",
    "SplitButton",
    "Radio",
    "MenuItem",
    "Tab",
    "NavigationItem",
    "ToolbarItem",
    "Slider",
    "SliderTrack",
    "SliderTick",
    "Rating",
    "StepperStep",
    "DataRow",
    "PageButton",
    "DateCell",
    "SearchBar",
    "Breadcrumb",
    "CodeEditor",
];

/// Whether the file names a slot whose resting entry it paints.
fn uses_a_resting_slot(code: &str) -> bool {
    code.split("StyleSlot::").skip(1).any(|rest| {
        let name: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        !OWN_LOOK_SLOTS.contains(&name.as_str())
    })
}

/// F4 over one file. Only files that paint the resting entry of a
/// `StyleSlot` are checked.
fn scan_f4(source: &Source) -> Vec<Finding> {
    if !uses_a_resting_slot(&source.code_text()) {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut scopes = Vec::new();
    for (index, raw) in source.raw.iter().enumerate() {
        if let Some(reason) = variant_marker(raw) {
            if reason.is_empty() {
                found.push((
                    index + 1,
                    "marker `// style-variant:` without reason".to_string(),
                ));
            } else {
                scopes.push(variant_scope(&source.code, index));
            }
        }
    }
    let mut used = vec![false; scopes.len()];
    for (index, code) in source.code.iter().enumerate() {
        let Some(hit) = f4_hit(code) else {
            continue;
        };
        let mut covered = false;
        for (k, (first, last)) in scopes.iter().enumerate() {
            if index >= *first && index <= *last {
                used[k] = true;
                covered = true;
            }
        }
        if !covered {
            found.push((
                index + 1,
                format!("F4: `{hit}` chosen by role in a component with a slot"),
            ));
        }
    }
    for (k, (first, _)) in scopes.iter().enumerate() {
        if !used[k] {
            found.push((first + 1, "stale `// style-variant:` marker".to_string()));
        }
    }
    found
}

// F6: every StyleSlot variant has a row in the doc table, and no row is extra.

const SLOT_TABLE_DOC: &str = "../../docs/referencia/estilo-do-app.md";

/// Rows of the table between the slot-table markers: cells of each row.
fn parse_slot_table(doc: &str) -> Option<Vec<Vec<String>>> {
    let mut inside = false;
    let mut seen = false;
    let mut rows = Vec::new();
    for line in doc.lines() {
        let t = line.trim();
        if t == "<!-- slot-table -->" {
            inside = true;
            seen = true;
        } else if t == "<!-- /slot-table -->" {
            inside = false;
        } else if inside && t.starts_with('|') {
            let cells: Vec<String> = t
                .trim_matches('|')
                .split('|')
                .map(|c| c.trim().trim_matches('`').to_string())
                .collect();
            if cells
                .first()
                .is_some_and(|c| c != "Slot" && !c.starts_with("---"))
            {
                rows.push(cells);
            }
        }
    }
    seen.then_some(rows)
}

/// F6: `expected` is what the enum says, `doc` the document text.
fn check_slot_table(expected: &[Vec<String>], doc: &str) -> Vec<String> {
    let Some(rows) = parse_slot_table(doc) else {
        return vec!["F6: no <!-- slot-table --> block in the doc".to_string()];
    };
    let mut problems = Vec::new();
    for want in expected {
        let found: Vec<&Vec<String>> = rows.iter().filter(|r| r[0] == want[0]).collect();
        match found.as_slice() {
            [] => problems.push(format!(
                "F6: slot `{}` has no row in the doc table",
                want[0]
            )),
            [row] if *row != want => problems.push(format!(
                "F6: row of `{}` is {:?}, built-in is {:?}",
                want[0], row, want
            )),
            [_] => {}
            _ => problems.push(format!("F6: slot `{}` has two rows", want[0])),
        }
    }
    for row in &rows {
        if !expected.iter().any(|w| w[0] == row[0]) {
            problems.push(format!("F6: doc row `{}` is not a StyleSlot", row[0]));
        }
    }
    problems
}

/// One row per `StyleSlot`, in the column order of the doc table.
fn builtin_rows() -> Vec<Vec<String>> {
    use iron_engine_ui::design::app_style::StyleSlot;
    StyleSlot::ALL
        .iter()
        .map(|slot| {
            let b = slot.builtin();
            vec![
                format!("{slot:?}"),
                format!("{:?}", slot.group()),
                format!("{:?}", b.corner),
                format!("{:?}", b.surface.fill),
                format!("{:?}", b.surface.border),
                format!("{:?}", b.surface.border_width),
                format!("{:?}", b.surface.elevation),
            ]
        })
        .collect()
}

/// The table the doc carries between the markers, from `rows`.
fn render_slot_table(rows: &[Vec<String>]) -> String {
    let mut out = String::from(
        "| Slot | Group | Corner | Fill | Border | Border dp | Elevation |
|---|---|---|---|---|---|---|
",
    );
    for row in rows {
        let cells: Vec<String> = row
            .iter()
            .enumerate()
            .map(|(i, c)| if i == 0 { format!("`{c}`") } else { c.clone() })
            .collect();
        out.push_str(&format!(
            "| {} |
",
            cells.join(" | ")
        ));
    }
    out
}

/// `doc` with the text between the slot-table markers replaced by the table
/// of `rows`; `None` when the markers are missing.
fn bless_slot_table(doc: &str, rows: &[Vec<String>]) -> Option<String> {
    let open = "<!-- slot-table -->
";
    let close = "<!-- /slot-table -->";
    let start = doc.find(open)? + open.len();
    let end = start + doc[start..].find(close)?;
    Some(format!(
        "{}{}{}",
        &doc[..start],
        render_slot_table(rows),
        &doc[end..]
    ))
}

#[test]
fn slot_table_matches_the_enum() {
    let doc_path = Path::new(env!("CARGO_MANIFEST_DIR")).join(SLOT_TABLE_DOC);
    let mut doc = fs::read_to_string(&doc_path).unwrap_or_default();
    // `IRON_BLESS=1 cargo test -p iron-engine-ui --test style` rewrites the
    // table of the doc from the built-in values, then checks it as usual.
    if std::env::var_os("IRON_BLESS").is_some_and(|v| v == "1") {
        let blessed = bless_slot_table(&doc.replace("\r\n", "\n"), &builtin_rows())
            .expect("the doc has the slot-table markers");
        if blessed != doc {
            fs::write(&doc_path, &blessed).expect("write the blessed doc");
            doc = blessed;
        }
    }
    let problems = check_slot_table(&builtin_rows(), &doc);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn guard_rejects_reintroduced_slot_style() {
    let slot = "use S; fn a() { let _ = StyleSlot::Card; }\n";
    let bad = |body: &str| !scan_f4(&Source::parse(&format!("{slot}{body}"))).is_empty();
    assert!(bad("let c = s.surface_container;"));
    assert!(bad("let c = theme.scheme().surface;"));
    assert!(bad("let c = scheme.outline;"));
    assert!(bad("let c = s.inverse_surface.with_alpha(3);"));
    assert!(bad("let e = Elevation::Level2;"));
    assert!(bad("let e = ElevationLevel::Level4;"));
    assert!(bad("// style-variant:\nlet c = s.outline;"));
    assert!(bad("// style-variant: nothing here\nlet c = 1;"));
    assert!(bad("// style-variant: far\n\n\nlet c = s.outline;"));
    // By field, not by the name of the variable.
    assert!(bad("let c = palette.surface_container_high;"));
    assert!(bad("let c = self.theme.scheme().outline_variant;"));
    // A marker above a plain `fn` covers its line, not the body.
    assert!(bad(
        "// style-variant: one\nfn pick(s: &S) -> u8 {\n    let a = s.outline;\n    1\n}\n"
    ));
    // A marker covers one statement, not what comes after it.
    assert!(bad(
        "// style-variant: one\nlet a = s.outline;\nlet b = s.surface;\n"
    ));
    // F6: a slot missing from the doc, an extra row, a changed value.
    let rows = builtin_rows();
    let doc = |rows: &[Vec<String>]| {
        let mut out = String::from("<!-- slot-table -->\n| Slot |\n|---|\n");
        for r in rows {
            out.push_str(&format!("| {} |\n", r.join(" | ")));
        }
        out.push_str("<!-- /slot-table -->\n");
        out
    };
    assert!(check_slot_table(&rows, &doc(&rows)).is_empty());
    assert!(!check_slot_table(&rows, "no table").is_empty());
    assert!(!check_slot_table(&rows, &doc(&rows[1..])).is_empty());
    let mut extra = rows.clone();
    extra.push(vec!["NotASlot".to_string()]);
    assert!(!check_slot_table(&rows, &doc(&extra)).is_empty());
    let mut changed = rows.clone();
    changed[0][2] = "None".to_string();
    assert!(!check_slot_table(&rows, &doc(&changed)).is_empty());
    let mut twice = rows.clone();
    twice.push(rows[0].clone());
    assert!(!check_slot_table(&rows, &doc(&twice)).is_empty());
}

#[test]
fn bless_regenerates_the_table() {
    let rows = builtin_rows();
    let stale = "intro
<!-- slot-table -->
| Slot |
|---|
| `Button` |
<!-- /slot-table -->
tail
";
    let blessed = bless_slot_table(stale, &rows).expect("markers");
    assert!(check_slot_table(&rows, &blessed).is_empty());
    assert!(
        blessed.starts_with(
            "intro
"
        ) && blessed.ends_with(
            "tail
"
        )
    );
    // Blessing a blessed doc changes nothing.
    assert_eq!(
        bless_slot_table(&blessed, &rows).as_deref(),
        Some(&*blessed)
    );
    assert!(bless_slot_table("no markers", &rows).is_none());
}

#[test]
fn guard_accepts_marked_slot_style() {
    let slot = "use S; fn a() { let _ = StyleSlot::Card; }\n";
    let ok = |body: &str| scan_f4(&Source::parse(&format!("{slot}{body}"))).is_empty();
    assert!(ok("let c = r.fill;"));
    assert!(ok("let c = Md3Card::surface(|s| s.primary);"));
    assert!(ok("x.surface(a);"));
    assert!(ok(
        "let c = s.outline; // style-variant: outlined button border"
    ));
    assert!(ok("// style-variant: variant colors\nlet c = s.outline;"));
    assert!(ok(
        "// style-variant: variant table\nfn pick_variant_colors(s: &S) -> u8 {\n    let a = s.outline;\n    let b = Elevation::Level1;\n    1\n}\n"
    ));
    // Files without a slot are not checked, and test modules are cut.
    assert!(scan_f4(&Source::parse("let c = s.outline;")).is_empty());
    // The surface of a slot is not a scheme color.
    assert!(ok("let f = slot.surface.fill;"));
    assert!(ok(
        "#[cfg(test)]\nmod t { fn f() { let _ = Elevation::Level1; } }"
    ));
}

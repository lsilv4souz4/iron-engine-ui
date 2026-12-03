//! No loose key number in the product. A virtual key code is a
//! `KeyCode` (`KeyCode::Enter`, `KeyCode::ArrowDown.vk()`), never a bare
//! number such as `13` or `40`: the key table in
//! `iron-engine-core/src/core/keyboard.rs` is the one place that holds the numbers.
//!
//! The sweep reads every product source file of the workspace (`crates/*/src`,
//! without the `#[cfg(test)]` items and the test files) and looks at the
//! numbers that `key_code` or `vk` is compared or matched with, the value of
//! `KEY_*` and `VK_*` constants, and the numeric arms of a `match` on a key. A number above 0
//! (0 is "no key") on such a line is a loose key number.

use std::fs;
use std::path::{Path, PathBuf};

/// The product `.rs` files under `dir`, recursively.
fn product_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "tests" && name != "target" {
                product_files(&path, out);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") {
            out.push(path);
        }
    }
}

/// The lines of `source` that are not inside a `#[cfg(test)]` item (a module
/// with a body, or a one-line declaration).
fn product_lines(source: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut depth: i32 = 0;
    let mut skipping = false;
    let mut pending = false;
    for (index, line) in source.lines().enumerate() {
        let trimmed = line.trim();
        if !skipping && !pending && trimmed.starts_with("#[cfg(test)]") {
            pending = true;
            continue;
        }
        if pending && trimmed.starts_with("#[") {
            continue;
        }
        if pending || skipping {
            let code = trimmed.split("//").next().unwrap_or_default();
            depth += code.matches('{').count() as i32 - code.matches('}').count() as i32;
            if pending && depth == 0 && code.ends_with(';') {
                pending = false;
                continue;
            }
            if pending && depth > 0 {
                pending = false;
                skipping = true;
            }
            if skipping && depth <= 0 {
                skipping = false;
                depth = 0;
            }
            continue;
        }
        out.push((index + 1, line));
    }
    out
}

/// The integer literals above zero in the code part of `line` (comments and
/// strings removed); floats and `0` are not key codes.
fn numbers(line: &str) -> Vec<u64> {
    let code = line.split("//").next().unwrap_or_default();
    let mut clean = String::new();
    let mut in_string = false;
    for c in code.chars() {
        if c == '"' {
            in_string = !in_string;
        } else if !in_string {
            clean.push(c);
        }
    }
    let chars: Vec<char> = clean.chars().collect();
    let at = |i: usize| chars.get(i).copied();
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = at(i).unwrap_or(' ');
        let prev = i.checked_sub(1).and_then(at);
        let prev_is_word = prev.is_some_and(|p| p.is_alphanumeric() || p == '_');
        let after_dot = prev == Some('.') && i.checked_sub(2).and_then(at) != Some('.');
        if !c.is_ascii_digit() || prev_is_word || after_dot {
            i += 1;
            continue;
        }
        let mut text = String::new();
        while let Some(d) = at(i).filter(|d| d.is_ascii_digit() || *d == '_') {
            if d != '_' {
                text.push(d);
            }
            i += 1;
        }
        let is_float = at(i) == Some('.') && at(i + 1).is_some_and(|d| d.is_ascii_digit());
        if let Ok(value) = text.parse::<u64>() {
            if value > 0 && !is_float {
                found.push(value);
            }
        }
        // The suffix (`u32`) or the fraction of a float.
        while at(i).is_some_and(|d| {
            d.is_alphanumeric()
                || d == '_'
                || (d == '.' && at(i + 1).is_some_and(|n| n.is_ascii_digit()))
        }) {
            i += 1;
        }
    }
    found
}

/// The pattern of a `match` arm (`37 | 39 if shift =>` gives `37 | 39`).
fn arm_pattern(line: &str) -> Option<&str> {
    let code = line.split("//").next().unwrap_or_default();
    let (pattern, _) = code.split_once("=>")?;
    Some(pattern.split(" if ").next().unwrap_or_default().trim())
}

fn words(code: &str) -> impl Iterator<Item = &str> {
    code.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
}

/// The text that a key name is compared or matched with on `line`: what
/// follows `key_code` or `vk` (`== 13`, `: 8 | 46`, `, 33..=40` in `matches!`),
/// what stands before it (`13 == key_code`) and the value of a `KEY_*` or
/// `VK_*` constant. Numbers elsewhere on the line are not key codes.
fn key_operands(line: &str) -> String {
    let code = line.split("//").next().unwrap_or_default();
    let chars: Vec<char> = code.chars().collect();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut operands = String::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars.get(i).copied().is_some_and(is_word) {
            i += 1;
            continue;
        }
        let start = i;
        let mut word = String::new();
        while let Some(c) = chars.get(i).copied().filter(|c| is_word(*c)) {
            word.push(c);
            i += 1;
        }
        let followed_by_path = chars.get(i) == Some(&':') && chars.get(i + 1) == Some(&':');
        let is_key_name = matches!(word.as_str(), "key_code" | "vk") && !followed_by_path;
        if (word.starts_with("KEY_") || word.starts_with("VK_")) && code.contains("const ") {
            if let Some((_, value)) = code.split_once(" = ") {
                operands.push_str(value);
                operands.push(' ');
            }
        }
        if !is_key_name {
            continue;
        }
        // Before: `13 == key_code`.
        let before: String = chars.iter().take(start).collect();
        let before = before.trim_end();
        if let Some(rest) = before
            .strip_suffix("==")
            .or_else(|| before.strip_suffix("!="))
        {
            let token: String = rest
                .trim_end()
                .chars()
                .rev()
                .take_while(|c| is_word(*c) || *c == ':')
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            operands.push_str(&token);
            operands.push(' ');
        }
        // After: `== 13`, `: 8 | 46`, `, 33..=40)`, `@ (8 | 13)`.
        let rest: String = chars.iter().skip(i).collect();
        let rest = rest.trim_start();
        let rest = rest
            .strip_prefix("==")
            .or_else(|| rest.strip_prefix("!="))
            .or_else(|| rest.strip_prefix('@'))
            .or_else(|| rest.strip_prefix(':').filter(|r| !r.starts_with(':')))
            .or_else(|| rest.strip_prefix(','));
        let Some(rest) = rest else {
            continue;
        };
        let mut depth = 0;
        let mut taken = String::new();
        for c in rest.chars() {
            match c {
                '(' => depth += 1,
                ')' if depth == 0 => break,
                ')' => depth -= 1,
                ',' | '{' | '}' | ';' | '&' if depth == 0 => break,
                _ => {}
            }
            taken.push(c);
            if depth == 0 && taken.ends_with("=>") {
                break;
            }
        }
        operands.push_str(&taken);
        operands.push(' ');
    }
    operands
}

/// Which product lines are arms of a `match` on a key (`match key_code {`,
/// `match *vk {`, `match key {`): the numeric arms of those are key codes.
fn key_match_arms(lines: &[(usize, &str)]) -> Vec<bool> {
    let mut stack: Vec<(i32, bool)> = Vec::new();
    let mut depth: i32 = 0;
    let mut result = Vec::with_capacity(lines.len());
    for (_, line) in lines {
        let code = line.split("//").next().unwrap_or_default();
        while stack.last().is_some_and(|(open, _)| depth <= *open) {
            stack.pop();
        }
        let in_key_match = stack
            .last()
            .is_some_and(|(open, is_key)| *is_key && depth == *open + 1);
        result.push(in_key_match);
        if let Some((_, after)) = code.split_once("match ") {
            let scrutinee = after.split('{').next().unwrap_or_default();
            let is_key = words(scrutinee).any(|w| matches!(w, "key_code" | "vk" | "key" | "code"));
            if code.trim_end().ends_with('{') {
                stack.push((depth, is_key));
            }
        }
        depth += code.matches('{').count() as i32 - code.matches('}').count() as i32;
    }
    result
}

#[test]
fn no_product_file_holds_a_loose_key_number() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    let crates = fs::read_dir(&root);
    assert!(crates.is_ok(), "cannot read the crates directory");
    let Ok(crates) = crates else {
        return;
    };
    for krate in crates.flatten() {
        product_files(&krate.path().join("src"), &mut files);
    }
    assert!(files.len() > 200, "the sweep must see the workspace");
    let table = Path::new("iron-engine-core")
        .join("src")
        .join("core")
        .join("keyboard.rs");
    let mut loose = Vec::new();
    for file in &files {
        if file.ends_with(&table) {
            continue;
        }
        let Ok(source) = fs::read_to_string(file) else {
            continue;
        };
        let handles_keys = source.contains("key_code") || source.contains("KeyDown");
        let lines = product_lines(&source);
        let key_arms = key_match_arms(&lines);
        for ((number, line), in_key_match) in lines.into_iter().zip(key_arms) {
            let in_arm = in_key_match
                && handles_keys
                && arm_pattern(line).is_some_and(|pattern| !numbers(pattern).is_empty());
            let hit = !numbers(&key_operands(line)).is_empty() || in_arm;
            if hit {
                loose.push(format!("{}:{number}: {}", file.display(), line.trim()));
            }
        }
    }
    assert!(
        loose.is_empty(),
        "{} loose key numbers (use KeyCode):\n{}",
        loose.len(),
        loose.join("\n")
    );
}

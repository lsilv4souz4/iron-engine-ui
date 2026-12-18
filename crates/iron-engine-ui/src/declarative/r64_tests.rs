//! Errors with line and column, value ranges, repeated TOML
//! tables, file size and the watcher's missing-file report.

use super::{load_str, load_theme_str, Format, ScreenLoadError};

fn schema_texts(text: &str, format: Format) -> Result<Vec<String>, String> {
    match load_str(text, format) {
        Err(ScreenLoadError::Schema(errors)) => {
            Ok(errors.iter().map(ToString::to_string).collect())
        }
        other => Err(format!("expected a schema error, got {other:?}")),
    }
}

fn parse_error(text: &str, format: Format) -> Result<(usize, String), String> {
    match load_str(text, format) {
        Err(e @ (ScreenLoadError::Json(_) | ScreenLoadError::Toml(_))) => {
            let (line, _) = e.position().ok_or("a syntax error has a position")?;
            Ok((line, e.to_string()))
        }
        other => Err(format!("expected a parse error, got {other:?}")),
    }
}

fn first_error(text: &str) -> Result<String, String> {
    schema_texts(text, Format::Json)?
        .into_iter()
        .next()
        .ok_or_else(|| "no error".to_owned())
}

fn root_with(extra: &str) -> String {
    format!("{{\"root\":{{\"type\":\"column\",{extra}}}}}")
}

#[test]
fn schema_error_in_json_says_line_and_column() -> Result<(), String> {
    let text = "{\n  \"root\": {\n    \"type\": \"colunm\"\n  }\n}";
    let all = schema_texts(text, Format::Json)?;
    assert!(
        all.iter()
            .any(|e| e.contains("root.type") && e.contains("line 3") && e.contains("column 5")),
        "{all:?}"
    );
    Ok(())
}

#[test]
fn cross_check_errors_point_at_the_node() -> Result<(), String> {
    let text = "{\"state\":{\"n\":1},\n\"root\":{\"type\":\"column\",\"children\":[\n\
        {\"type\":\"switch\",\"bind\":\"n\"}]}}";
    let all = schema_texts(text, Format::Json)?;
    let at = all
        .iter()
        .find(|e| e.contains("needs bool"))
        .ok_or("no bind error")?;
    assert!(at.contains("root.children[0].bind"), "{at}");
    assert!(at.contains("line 3"), "{at}");
    Ok(())
}

#[test]
fn schema_error_in_toml_says_line_and_column() -> Result<(), String> {
    let text = "title = \"x\"\n\n[root]\ntype = \"column\"\nbogus = 1\n";
    let all = schema_texts(text, Format::Toml)?;
    assert!(
        all.iter()
            .any(|e| e.contains("root.bogus") && e.contains("line 5") && e.contains("column 1")),
        "{all:?}"
    );
    Ok(())
}

#[test]
fn toml_array_of_tables_paths_are_located() -> Result<(), String> {
    let text = "[[pages]]\nid = \"a\"\n[pages.root]\ntype = \"column\"\n[[pages]]\nid = \"b\"\n\
        [pages.root]\ntype = \"nope\"\n";
    let all = schema_texts(text, Format::Toml)?;
    assert!(
        all.iter()
            .any(|e| e.contains("pages[1].root.type") && e.contains("line 8")),
        "{all:?}"
    );
    Ok(())
}

#[test]
fn toml_parse_error_says_the_column() -> Result<(), String> {
    let (line, message) = parse_error("a = 1\nb = \n", Format::Toml)?;
    assert_eq!(line, 2);
    assert!(message.contains("column 5"), "{message}");
    Ok(())
}

#[test]
fn theme_errors_use_the_line_of_the_user_file() -> Result<(), String> {
    let (line, message) = match load_theme_str("seed = \"#336699\"\ndark = \n", Format::Toml) {
        Err(e @ (ScreenLoadError::Json(_) | ScreenLoadError::Toml(_))) => {
            (e.position().map_or(0, |(line, _)| line), e.to_string())
        }
        other => return Err(format!("{other:?}")),
    };
    assert_eq!(line, 2, "{message}");
    let (line, message) = match load_theme_str("{\n  \"seed\": 5,\n  \"dark\": }", Format::Json) {
        Err(e @ (ScreenLoadError::Json(_) | ScreenLoadError::Toml(_))) => {
            (e.position().map_or(0, |(line, _)| line), e.to_string())
        }
        other => return Err(format!("{other:?}")),
    };
    assert_eq!(line, 3, "{message}");
    assert!(message.contains("column 11"), "{message}");
    Ok(())
}

#[test]
fn theme_schema_errors_are_located_in_the_user_file() -> Result<(), String> {
    match load_theme_str("{\n  \"seed\": \"nope\"\n}", Format::Json) {
        Err(ScreenLoadError::Schema(errors)) => {
            let text = errors[0].to_string();
            assert!(text.contains("seed") && text.contains("line 2"), "{text}");
            assert!(!text.contains("theme.seed"), "{text}");
        }
        other => return Err(format!("{other:?}")),
    }
    match load_theme_str("dark = true\nseed = \"nope\"\n", Format::Toml) {
        Err(ScreenLoadError::Schema(errors)) => {
            let text = errors[0].to_string();
            assert!(text.contains("line 2"), "{text}");
        }
        other => return Err(format!("{other:?}")),
    }
    Ok(())
}

#[test]
fn toml_repeated_table_is_refused() -> Result<(), String> {
    let text = "[theme]\ndark = true\n[theme]\nseed = \"#336699\"\n[root]\ntype = \"column\"\n";
    let (line, message) = parse_error(text, Format::Toml)?;
    assert_eq!(line, 3, "{message}");
    assert!(message.contains("theme"), "{message}");
    Ok(())
}

#[test]
fn toml_table_after_dotted_keys_is_refused() -> Result<(), String> {
    let text = "[root]\ntype = \"column\"\nlayout.a = 1\n[root.layout]\nb = 2\n";
    parse_error(text, Format::Toml).map(|_| ())
}

#[test]
fn toml_value_array_and_array_of_tables_are_not_mixed() -> Result<(), String> {
    parse_error("a = [1]\n[[a]]\nx = 1\n", Format::Toml)?;
    parse_error("[[a]]\nx = 1\n[a]\ny = 2\n", Format::Toml)?;
    // A static array cannot be extended by a table header either.
    parse_error("a = [{ x = 1 }]\n[a.b]\ny = 2\n", Format::Toml)?;
    Ok(())
}

#[test]
fn toml_valid_nesting_still_loads() -> Result<(), String> {
    let text = "[root]\ntype = \"column\"\n[[root.children]]\ntype = \"text\"\ntext = \"a\"\n\
        [[root.children]]\ntype = \"text\"\ntext = \"b\"\n[theme.extra]\n";
    // `theme.extra` is unknown to the schema, but the TOML itself is fine.
    let all = schema_texts(text, Format::Toml)?;
    assert!(all.iter().any(|e| e.contains("theme.extra")), "{all:?}");
    // A super-table may be defined after its sub-table.
    let ok = "[root.layout]\n[root]\ntype = \"column\"\n";
    assert!(!matches!(
        load_str(ok, Format::Toml),
        Err(ScreenLoadError::Json(_) | ScreenLoadError::Toml(_))
    ));
    Ok(())
}

#[test]
fn negative_sizes_are_refused() -> Result<(), String> {
    for (extra, key) in [
        ("\"gap\":-10", "root.gap"),
        ("\"padding\":-4", "root.padding"),
        ("\"width\":-1", "root.width"),
        ("\"min_height\":-2", "root.min_height"),
        ("\"row_gap\":-2", "root.row_gap"),
        ("\"basis\":-2", "root.basis"),
    ] {
        let text = root_with(extra);
        let all = schema_texts(&text, Format::Json)?;
        assert!(
            all.iter()
                .any(|e| e.contains(key) && e.contains("negative")),
            "{extra}: {all:?}"
        );
    }
    // Margin and inset may be negative (as in CSS).
    let ok = root_with("\"margin\":-4,\"inset\":-2");
    assert!(load_str(&ok, Format::Json).is_ok());
    Ok(())
}

#[test]
fn numbers_that_overflow_f32_are_refused() -> Result<(), String> {
    for extra in ["\"gap\":1e300", "\"width\":1e300", "\"grow\":1e300"] {
        let all = schema_texts(&root_with(extra), Format::Json)?;
        assert!(all.iter().any(|e| e.contains("range")), "{extra}: {all:?}");
    }
    let slider =
        "{\"state\":{\"v\":1},\"root\":{\"type\":\"slider\",\"bind\":\"v\",\"max\":1e300}}";
    let all = schema_texts(slider, Format::Json)?;
    assert!(all.iter().any(|e| e.contains("range")), "{all:?}");
    Ok(())
}

#[test]
fn slider_steps_must_be_a_positive_integer() -> Result<(), String> {
    for steps in ["-5", "2.7", "0", "1e300"] {
        let text = format!(
            "{{\"state\":{{\"v\":1}},\"root\":{{\"type\":\"slider\",\"bind\":\"v\",\"steps\":{steps}}}}}"
        );
        let all = schema_texts(&text, Format::Json)?;
        assert!(all.iter().any(|e| e.contains("steps")), "{steps}: {all:?}");
    }
    let ok = "{\"state\":{\"v\":1},\"root\":{\"type\":\"slider\",\"bind\":\"v\",\"steps\":10}}";
    assert!(load_str(ok, Format::Json).is_ok());
    Ok(())
}

#[test]
fn a_newer_version_is_said_to_be_newer() -> Result<(), String> {
    let all = schema_texts(
        "{\"version\":2,\"root\":{\"type\":\"column\"}}",
        Format::Json,
    )?;
    assert!(
        all.iter().any(|e| e.contains("newer")),
        "a newer version must be named: {all:?}"
    );
    let all = schema_texts(
        "{\"version\":0,\"root\":{\"type\":\"column\"}}",
        Format::Json,
    )?;
    assert!(!all.iter().any(|e| e.contains("newer")), "{all:?}");
    Ok(())
}

#[test]
fn names_with_a_hyphen_are_accepted_and_the_message_says_so() -> Result<(), String> {
    let ok = "{\"state\":{\"a-b\":1},\"root\":{\"type\":\"text\",\"bind\":\"a-b\"}}";
    assert!(load_str(ok, Format::Json).is_ok());
    let bad = "{\"state\":{\"a b\":1},\"root\":{\"type\":\"column\"}}";
    let first = first_error(bad)?;
    assert!(first.contains("hyphen"), "{first}");
    Ok(())
}

#[test]
fn toml_accepts_the_escapes_of_toml_1_0() -> Result<(), String> {
    let text = "title = \"a\\bb\\fc\\u0041\\U0001F600\\t\"\n[root]\ntype = \"column\"\n";
    let screen = load_str(text, Format::Toml).map_err(|e| e.to_string())?;
    assert_eq!(screen.title, "a\u{8}b\u{c}cA\u{1F600}\t");
    // `\e` is TOML 1.1, not 1.0; a sign in the hex digits is never valid.
    parse_error("title = \"\\e\"\n[root]\ntype=\"column\"\n", Format::Toml)?;
    parse_error(
        "title = \"\\u+041\"\n[root]\ntype=\"column\"\n",
        Format::Toml,
    )?;
    Ok(())
}

#[test]
fn toml_numbers_follow_the_grammar() -> Result<(), String> {
    for bad in ["01", "1__0", "_1", "1_", "1.", ".5", "1e", "+-1", "1.e3"] {
        let text = format!("n = {bad}\n[root]\ntype=\"column\"\n");
        parse_error(&text, Format::Toml).map_err(|e| format!("{bad}: {e}"))?;
    }
    for good in [
        "0", "-0", "1_000", "+5", "0.5", "1e5", "-1.25E+2", "1_0.5_0",
    ] {
        let text = format!("n = {good}\n[root]\ntype=\"column\"\n");
        let r = load_str(&text, Format::Toml);
        assert!(
            !matches!(r, Err(ScreenLoadError::Json(_) | ScreenLoadError::Toml(_))),
            "{good}: {r:?}"
        );
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("iron_r64_{}_{name}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn a_file_over_the_limit_is_refused_by_its_size() -> Result<(), String> {
    use super::load;
    let dir = scratch("big");
    let path = dir.join("big.json");
    // 8 MiB of valid UTF-8 (zeros): a reader that loads it first would only
    // fail later, with another message.
    let f = std::fs::File::create(&path).map_err(|e| e.to_string())?;
    f.set_len(8 << 20).map_err(|e| e.to_string())?;
    drop(f);
    let result = load(&path);
    let _ = std::fs::remove_dir_all(&dir);
    match result {
        Err(ScreenLoadError::TooLarge { size, limit }) => {
            assert_eq!(size, Some(8 << 20));
            assert_eq!(limit, super::json::Json::MAX_INPUT as u64);
            Ok(())
        }
        other => Err(format!("expected TooLarge, got {other:?}")),
    }
}

// The watcher runs in debug builds only (release apps do not reload), so
// this test has nothing to watch in a release run.
#[test]
#[cfg(all(not(target_arch = "wasm32"), debug_assertions))]
fn a_file_removed_while_watched_is_reported() -> Result<(), String> {
    use super::load;
    use crate::core::conductor::HeadlessHost;
    let dir = scratch("gone");
    let path = dir.join("screen.json");
    std::fs::write(&path, "{\"root\":{\"type\":\"column\"}}").map_err(|e| e.to_string())?;
    let mut host = HeadlessHost::new();
    let screen = load(&path).map_err(|e| e.to_string())?;
    let session = super::Session::new(screen);
    let hot = super::watch(&session, &path).ok_or("watch did not start")?;
    // Let the watcher thread read the file's first modification time.
    std::thread::sleep(std::time::Duration::from_millis(200));
    std::fs::remove_file(&path).map_err(|e| e.to_string())?;
    let mut seen = None;
    for _ in 0..60 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        let _ = host.drain();
        seen = hot.last_error();
        if seen.is_some() {
            break;
        }
    }
    drop(hot);
    let _ = std::fs::remove_dir_all(&dir);
    let message = seen.ok_or("the removed file was not reported")?;
    assert!(
        message.contains("remov") || message.contains("read"),
        "{message}"
    );
    Ok(())
}

#[test]
fn set_number_refuses_what_overflows_f32() -> Result<(), String> {
    let screen = load_str(
        "{\"state\":{\"x\":1},\"root\":{\"type\":\"text\",\"bind\":\"x\"}}",
        Format::Json,
    )
    .map_err(|e| e.to_string())?;
    let session = super::Session::new(screen);
    assert!(session.set_number("x", 1e300).is_err());
    assert_eq!(session.get_number("x"), Ok(1.0), "the value did not change");
    assert!(session.set_number("x", 2.5).is_ok());
    let too_big = "{\"state\":{\"x\":1e300},\"root\":{\"type\":\"column\"}}";
    let all = schema_texts(too_big, Format::Json)?;
    assert!(all.iter().any(|e| e.contains("range")), "{all:?}");
    Ok(())
}

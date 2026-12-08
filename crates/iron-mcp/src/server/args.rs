//! Tool arguments checked against the tool's own `inputSchema`.
//!
//! One checker for every tool: the schema that `tools/list` publishes is the
//! only description of what a tool accepts, so a call that does not fit it
//! is refused (as a tool result with `isError`, which models can read and
//! correct) and never runs. A wrong type or an unknown field used to be
//! ignored in silence, and `{"id": "7", "label": "Delete"}` acted on the
//! label.
//!
//! Supported keywords: `type` (object, array, string, integer, number,
//! boolean), `properties`, `required`, `additionalProperties: false`,
//! `items`. `null` for an optional property means "not given".

use super::*;

/// Most problems listed in one message.
const MAX_PROBLEMS: usize = 6;

/// Checks the `arguments` of a call of `tool`. `Ok` when they fit the
/// schema; `Err` is the text for the client.
pub(super) fn check_tool_arguments(tool: &str, arguments: Option<&Json>) -> Result<(), String> {
    let empty = Json::object::<&str>([]);
    let arguments = match arguments {
        None | Some(Json::Null) => &empty,
        Some(other) => other,
    };
    let mut problems = Vec::new();
    check(&tool_schema(tool), arguments, "arguments", &mut problems);
    click_point_hint(tool, arguments, &mut problems);
    if tool == "run_script" && problems.is_empty() {
        check_steps(arguments, &mut problems);
    }
    if problems.is_empty() {
        return Ok(());
    }
    let more = problems.len().saturating_sub(MAX_PROBLEMS);
    problems.truncate(MAX_PROBLEMS);
    let mut text = format!(
        "invalid arguments for {tool}, nothing was done: {}",
        problems.join("; ")
    );
    if more > 0 {
        text.push_str(&format!("; and {more} more"));
    }
    Err(text)
}

/// Every step of a `run_script` has the arguments its tool takes.
fn check_steps(arguments: &Json, problems: &mut Vec<String>) {
    let steps = arguments
        .get("steps")
        .and_then(Json::as_array)
        .unwrap_or_default();
    for (index, step) in steps.iter().enumerate() {
        let at = format!("steps[{index}]");
        if !matches!(step, Json::Object(_)) {
            problems.push(format!(
                "{at} must be an object {{\"tool\", \"arguments\"}}"
            ));
            continue;
        }
        if let Json::Object(map) = step {
            if let Some(unknown) = map.keys().find(|k| *k != "tool" && *k != "arguments") {
                problems.push(format!("{at}: unknown field \"{unknown}\""));
            }
        }
        let Some(tool) = step.get("tool").and_then(Json::as_str) else {
            problems.push(format!("{at}.tool must be a string"));
            continue;
        };
        // An unknown or disallowed tool, or a script inside a script, is the
        // step's own failure, reported in the script log.
        if tool == "run_script" || !all_tools().any(|(name, _, _)| *name == tool) {
            continue;
        }
        let step_arguments = match step.get("arguments") {
            None | Some(Json::Null) => continue,
            Some(args) => args,
        };
        check(
            &tool_schema(tool),
            step_arguments,
            &format!("{at} ({tool}).arguments"),
            problems,
        );
        click_point_hint(tool, step_arguments, problems);
    }
}

/// `click` acts on a widget found by id or label; a point goes to `pointer`.
/// One tool per case: `click` does not take `x`/`y`, it says where to go.
fn click_point_hint(tool: &str, arguments: &Json, problems: &mut Vec<String>) {
    if tool == "click" && (arguments.get("x").is_some() || arguments.get("y").is_some()) {
        problems.insert(
            0,
            "for a point, use pointer {x, y, action: \"click\"}".to_owned(),
        );
    }
}

fn type_name(value: &Json) -> &'static str {
    match value {
        Json::Null => "null",
        Json::Bool(_) => "boolean",
        Json::Number(n) if n.fract() == 0.0 => "integer",
        Json::Number(_) => "number",
        Json::String(_) => "string",
        Json::Array(_) => "array",
        Json::Object(_) => "object",
    }
}

fn fits_type(kind: &str, value: &Json) -> bool {
    match (kind, value) {
        ("object", Json::Object(_))
        | ("array", Json::Array(_))
        | ("string", Json::String(_))
        | ("boolean", Json::Bool(_))
        | ("null", Json::Null) => true,
        ("number", Json::Number(n)) => n.is_finite(),
        ("integer", Json::Number(n)) => n.is_finite() && n.fract() == 0.0,
        _ => false,
    }
}

fn describe(value: &Json) -> String {
    let text = value.to_text();
    if text.chars().count() > 40 {
        let cut: String = text.chars().take(40).collect();
        format!("{} {cut}...", type_name(value))
    } else {
        format!("{} {text}", type_name(value))
    }
}

fn check(schema: &Json, value: &Json, path: &str, problems: &mut Vec<String>) {
    if let Some(kind) = schema.get("type").and_then(Json::as_str) {
        if !fits_type(kind, value) {
            let article = if kind == "integer" || kind == "array" || kind == "object" {
                "an"
            } else {
                "a"
            };
            problems.push(format!(
                "{path} must be {article} {kind}, got {}",
                describe(value)
            ));
            return;
        }
    }
    match value {
        Json::Object(map) => {
            let properties = schema.get("properties");
            if let Some(required) = schema.get("required").and_then(Json::as_array) {
                for name in required.iter().filter_map(Json::as_str) {
                    if matches!(map.get(name), None | Some(Json::Null)) {
                        problems.push(format!("{path}.{name} is required"));
                    }
                }
            }
            for (name, item) in map {
                let child = format!("{path}.{name}");
                match properties.and_then(|p| p.get(name)) {
                    Some(_) if matches!(item, Json::Null) => {}
                    Some(sub) => check(sub, item, &child, problems),
                    None if schema.get("additionalProperties") == Some(&Json::Bool(false)) => {
                        let known = match properties {
                            Some(Json::Object(p)) => p.keys().map(String::as_str).collect(),
                            _ => Vec::new(),
                        };
                        let hint = iron_engine_core::text::suggest::did_you_mean(
                            name,
                            known.iter().copied(),
                        )
                        .map(|near| format!(" (did you mean \"{near}\"?)"))
                        .unwrap_or_default();
                        problems.push(format!("unknown field {child}{hint}"));
                    }
                    None => {}
                }
            }
        }
        Json::Array(items) => {
            if let Some(sub) = schema.get("items") {
                for (index, item) in items.iter().enumerate() {
                    check(sub, item, &format!("{path}[{index}]"), problems);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Json {
        Json::parse(text).unwrap_or(Json::Null)
    }

    #[test]
    fn a_wrong_type_is_refused_and_never_falls_to_another_target() {
        let r = check_tool_arguments("click", Some(&args(r#"{"id":"7","label":"Delete"}"#)));
        let text = r.err().unwrap_or_default();
        assert!(text.contains("arguments.id must be an integer"), "{text}");
        assert!(text.contains("nothing was done"), "{text}");
    }

    #[test]
    fn unknown_and_missing_fields_are_named() {
        let text = check_tool_arguments("type", Some(&args(r#"{"txt":"a"}"#)))
            .err()
            .unwrap_or_default();
        assert!(text.contains("unknown field arguments.txt"), "{text}");
        assert!(text.contains("arguments.text is required"), "{text}");
    }

    #[test]
    fn a_click_with_a_point_points_to_the_pointer_tool() {
        for body in [r#"{"x":10,"y":20}"#, r#"{"id":3,"x":10}"#] {
            let text = check_tool_arguments("click", Some(&args(body)))
                .err()
                .unwrap_or_default();
            assert!(
                text.contains("for a point, use pointer {x, y, action: \"click\"}"),
                "{text}"
            );
            assert!(text.contains("nothing was done"), "{text}");
        }
        let script = check_tool_arguments(
            "run_script",
            Some(&args(
                r#"{"steps":[{"tool":"click","arguments":{"x":1,"y":2}}]}"#,
            )),
        )
        .err()
        .unwrap_or_default();
        assert!(script.contains("use pointer {x, y"), "{script}");
        assert!(check_tool_arguments("click", Some(&args(r#"{"id":3}"#))).is_ok());
    }

    #[test]
    fn null_means_not_given_and_integers_are_whole() {
        assert!(check_tool_arguments("click", Some(&args(r#"{"id":null,"label":"x"}"#))).is_ok());
        assert!(check_tool_arguments("click", Some(&args(r#"{"id":2.5}"#))).is_err());
        assert!(check_tool_arguments("click", None).is_ok());
        assert!(check_tool_arguments("click", Some(&args("[1]"))).is_err());
    }

    #[test]
    fn script_steps_are_checked_against_their_tool() {
        let text = check_tool_arguments(
            "run_script",
            Some(&args(
                r#"{"steps":[{"tool":"click","arguments":{"id":"7"}}]}"#,
            )),
        )
        .err()
        .unwrap_or_default();
        assert!(text.contains("steps[0] (click).arguments.id"), "{text}");
    }
}

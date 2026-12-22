//! `inspect_tree` with `view: "functions"`: what each function costs, in a
//! build whose functions are marked where they start and
//! end. Any other build answers how to make one.

#[cfg(not(iron_function_map))]
pub(crate) fn function_map(_args: &super::json::Json) -> Result<String, String> {
    Err("this program was built without the function map".to_owned())
}

#[cfg(iron_function_map)]
pub(crate) fn function_map(args: &super::json::Json) -> Result<String, String> {
    use super::json::Json;
    use iron_function_map::{report, reset, Row, NOT_MARKED};

    match args.get("action").and_then(Json::as_str) {
        Some("start") => {
            reset();
            return Ok("the function map starts again from zero: do the steps, then call inspect_tree with view \"functions\"".to_owned());
        }
        None | Some("read" | "stop") => {}
        Some(_) => return Err("action must be \"start\", \"read\" or \"stop\"".to_owned()),
    }
    let filter = args.get("filter").and_then(Json::as_str).unwrap_or("");
    let limit = args
        .get("limit")
        .and_then(Json::as_u64)
        .map_or(30, |n| n.clamp(1, 1000) as usize);
    let report = report();
    let own: f64 = report.rows.iter().map(|r| r.own).sum();
    let round = |v: f64| Json::Number((v * 1000.0).round() / 1000.0);
    let count = |n: u64| Json::Number(n as f64);
    let line = |r: &Row| {
        Json::object([
            ("function", Json::str(r.function.name)),
            (
                "at",
                Json::String(format!("{}:{}", r.function.file, r.function.line)),
            ),
            ("calls", count(r.calls)),
            ("open", count(r.open)),
            ("own_ms", round(r.own / 1e6)),
            ("share", round(r.own / own.max(1.0))),
            ("whole_ms", round(r.whole / 1e6)),
            ("mean_own_us", round(r.own / 1e3 / r.calls.max(1) as f64)),
            ("slowest_us", round(r.slowest / 1e3)),
            ("thread", Json::String(r.thread.clone())),
        ])
    };
    let kept: Vec<&Row> = report
        .rows
        .iter()
        .filter(|r| r.function.name.contains(filter))
        .collect();
    let left_out = NOT_MARKED
        .iter()
        .map(|(why, n)| Json::object([("why", Json::str(*why)), ("functions", count(*n as u64))]))
        .collect();
    Ok(Json::object([
        ("seconds", round(report.seconds)),
        ("marked", count(report.functions as u64)),
        ("ran", count(report.rows.len() as u64)),
        ("not_marked", Json::Array(left_out)),
        ("mark_ns_inside", round(report.mark_ns.0)),
        ("mark_ns_in_caller", round(report.mark_ns.1)),
        ("found", count(kept.len() as u64)),
        ("functions", Json::Array(kept.into_iter().take(limit).map(line).collect())),
        (
            "how_to_read",
            Json::str("own_ms is the function's own time, without the marked functions it calls, with the cost of the marks taken out; whole_ms has them. open counts calls that started and have not ended. A function that waits (for the window system, the GPU or a message) counts the wait as its own time. A mark keeps a tiny function from being inlined: under about 0.2 us a mean is not to be trusted."),
        ),
    ])
    .to_text())
}

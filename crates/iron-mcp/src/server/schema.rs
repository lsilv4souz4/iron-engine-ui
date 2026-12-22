//! JSON Schema of every tool's arguments.
//! Split out of `server.rs`; every public item keeps its
//! `iron_mcp::server` path.

use super::*;

/// What the `selector` field says in every tool that names a node. Not to be mixed
/// with `id`, `tag`, `label`, `label_exact` or `role`.
const SELECTOR_HELP: &str = "Node selector, instead of id, tag, label or role (do not mix). Terms separated by spaces must all hold: role=button (or role=a,b), name=Save (equal, any case; name==\"Save\" exact; name~=av contains), state=focused,!disabled (focused focusable enabled disabled checked unchecked mixed selected expanded collapsed invalid required busy modal hidden password), @tag (test tag), nth=1 (from 1; nth=-1 is the last). Quote values with spaces: name=\"Save as\". A >> B means B inside A. Examples: role=button name=Save | role=dialog >> role=button name=OK | role=list >> role=listitem nth=3. The tool needs one node: say how to choose when several match";

pub(super) fn tool_schema(name: &str) -> Json {
    let prop = |kind: &str, description: &str| {
        Json::object([
            ("type", Json::str(kind)),
            ("description", Json::str(description)),
        ])
    };
    // Arrays and objects the tools read element by element: the schema
    // says what an element is, so a wrong type in one is refused too.
    let array_of = |item: Json, description: &str| {
        Json::object([
            ("type", Json::str("array")),
            ("items", item),
            ("description", Json::str(description)),
        ])
    };
    let object_of = |fields: Vec<(&str, Json)>, description: &str| {
        Json::object([
            ("type", Json::str("object")),
            ("properties", Json::object(fields)),
            ("additionalProperties", Json::Bool(false)),
            ("description", Json::str(description)),
        ])
    };
    let place = |description: &str| {
        object_of(
            vec![
                ("id", prop("integer", "Node id")),
                ("label", prop("string", "Node label")),
                ("x", prop("number", "Horizontal position in dp")),
                ("y", prop("number", "Vertical position in dp")),
            ],
            description,
        )
    };
    let text_item = || Json::object([("type", Json::str("string"))]);
    let target = [
        ("selector", prop("string", SELECTOR_HELP)),
        ("id", prop("integer", "Node id from the accessibility tree")),
        (
            "tag",
            prop(
                "string",
                "Test tag the app gave the widget (stable across runs and languages)",
            ),
        ),
        (
            "label",
            prop("string", "Accessible label (exact, else substring)"),
        ),
        (
            "label_exact",
            prop("boolean", "Match the whole label only (no substring)"),
        ),
        (
            "role",
            prop(
                "string",
                "Role that narrows a repeated label (button, textfield...)",
            ),
        ),
    ];
    let mut props: Vec<(&str, Json)> = Vec::new();
    let mut required: Vec<&str> = Vec::new();
    match name {
        "focus" | "click" | "read_value" => {
            props.extend(target);
            if name == "click" {
                props.push((
                    "realistic",
                    prop("boolean", "Press, hold and release with the pointer instead of the accessibility action"),
                ));
            }
        }
        "type_keys" => {
            props.extend(target);
            props.push(("text", prop("string", "Text typed key by key")));
            required.push("text");
        }
        "type" => {
            props.extend(target);
            props.push(("text", prop("string", "Text to type")));
            props.push((
                "replace",
                prop(
                    "boolean",
                    "Select all (Ctrl+A) first, so the text replaces the value",
                ),
            ));
            required.push("text");
        }
        "press_keys" => {
            props.extend(target);
            props.push((
                "keys",
                prop(
                    "string",
                    "Chord: Enter, Tab, Shift+Tab, Escape, ArrowDown, Ctrl+S, Ctrl+Shift+Z, Alt+F4, F5...",
                ),
            ));
            required.push("keys");
        }
        "scroll" => {
            props.extend(target);
            props.push(("direction", prop("string", "up or down")));
            props.push(("pages", prop("integer", "Pages (1-20)")));
        }
        "select" => {
            props.push(("label", prop("string", "Label of the item")));
            required.push("label");
        }
        "navigate" => {
            props.push(("page", prop("string", "Page id")));
            props.push((
                "state",
                prop(
                    "string",
                    "\"keep\" (default): the page as the session left it; \"fresh\": rebuilt from zero with its defaults and an empty text cache; \"session\": rebuilt with the state the app keeps for it",
                ),
            ));
            props.push((
                "caches",
                prop(
                    "string",
                    "With state: \"clear\" empties the text and image decode caches, \"keep\" leaves them (default: clear for fresh, keep for session)",
                ),
            ));
            props.push((
                "values",
                prop(
                    "object",
                    "With state: starting values of the app's named state, name to string, number or boolean",
                ),
            ));
            required.push("page");
        }
        "run_command" => {
            props.push(("id", prop("string", "Command id")));
            required.push("id");
        }
        "inspect_tree" => {
            props.push(("format", prop("string", "\"text\" (default) or \"json\"")));
            props.push((
                "view",
                prop(
                    "string",
                    "\"tree\" (default), \"timing\": what each component costs, \"paint_check\": whether the screen that is reused is the one a painting from nothing gives, or \"functions\": what each function costs, in a build marked for it; the last three as JSON",
                ),
            ));
            props.push((
                "action",
                prop(
                    "string",
                    "view timing and paint_check: start, read or stop (default: start when it is off, read otherwise). view functions: start (again from zero) or read (default); it records from the start of the program",
                ),
            ));
            props.push((
                "expect_clean",
                prop(
                    "boolean",
                    "view paint_check: the call fails when a frame kept something old",
                ),
            ));
            props.push((
                "floor_us",
                prop(
                    "integer",
                    "view timing: own time, in microseconds, under which a component is left out of last_frame (default 250)",
                ),
            ));
            props.push((
                "limit",
                prop(
                    "integer",
                    "view timing: most kinds of component in since_start (default 15); view functions: most functions (default 30)",
                ),
            ));
            props.push((
                "filter",
                prop(
                    "string",
                    "view functions: only those whose name contains this text, such as md3_design or paint",
                ),
            ));
            props.push((
                "created_in",
                prop(
                    "string",
                    "Only the widgets created in a file whose path contains this text (as their \"at file:line\" shows), with their ancestors",
                ),
            ));
            props.push((
                "baseline",
                prop(
                    "string",
                    "Keep this tree under this name for a later call with since (up to 8 names per server; a name given again replaces its tree). Nothing is kept when this is not given",
                ),
            ));
            props.push((
                "since",
                prop(
                    "string",
                    "Name of a tree kept with baseline: returns only the lines added (+), removed (-) and changed (~) since then, in the text format, matched by node id; or one line saying nothing changed. Without that tree, the whole tree follows after a warning line. Text format only",
                ),
            ));
        }
        "inspect_audit" => {
            props.push(("format", prop("string", "\"text\" (default) or \"json\"")));
            props.push((
                "fail_on",
                prop(
                    "string",
                    "\"error\" or \"warning\": the call fails when a finding is that severe or worse (the report is the error text)",
                ),
            ));
        }
        "capture_screenshot" => {
            props.extend(target);
            props.push((
                "baseline",
                prop("string", "Keep the capture under this name"),
            ));
            props.push((
                "scale",
                prop("number", "Share of the size kept, above 0 and at most 1 (0.5: half the width and height). A capture above about 4 Mpx is refused: give the scale the refusal names"),
            ));
            props.push((
                "ignore",
                array_of(
                    text_item(),
                    "Labels of nodes whose area does not count in a later capture_compare that also gives ignore (whole window only)",
                ),
            ));
        }
        "capture_compare" => {
            props.extend(target);
            props.push((
                "baseline",
                prop("string", "Name given to capture_screenshot"),
            ));
            props.push((
                "scale",
                prop(
                    "number",
                    "Share of the size kept, the one the baseline was taken with",
                ),
            ));
            props.push((
                "tolerance",
                prop("integer", "Per-channel tolerance (default 2)"),
            ));
            props.push((
                "max_ratio",
                prop("number", "Allowed differing ratio (default 0)"),
            ));
            props.push((
                "record_missing",
                prop("boolean", "With no baseline of that name (in memory or in the baseline folder), keep this capture as the baseline and pass"),
            ));
            props.push((
                "ignore",
                array_of(
                    text_item(),
                    "Labels of nodes whose area (now and in the baseline) does not count: a counter or a clock (whole window only)",
                ),
            ));
            required.push("baseline");
        }
        "wait_for" | "assert" => {
            props.extend(target);
            props.push((
                "state",
                prop(
                    "string",
                    "present (default), absent, enabled, disabled, focused, checked, unchecked, selected, unselected, expanded, collapsed, invalid, valid",
                ),
            ));
            props.push(("value", prop("string", "Text the value must contain")));
            props.push(("value_equals", prop("string", "Text the value must equal")));
            props.push((
                "description",
                prop(
                    "string",
                    "Text the description (read after the name) must contain",
                ),
            ));
            props.push((
                "role",
                prop("string", "Role as the tree names it (button, tab, textfield...); with label it narrows the match"),
            ));
            props.push((
                "count",
                prop(
                    "integer",
                    "How many nodes must match role and/or label, or the selector",
                ),
            ));
            if name == "wait_for" {
                props.push((
                    "max_frames",
                    prop("integer", "Frames to wait (default 120, max 600)"),
                ));
                props.push((
                    "timeout_ms",
                    prop(
                        "number",
                        "Time to wait in ms, instead of max_frames (at most 100000)",
                    ),
                ));
            }
        }
        "run_script" => {
            props.push((
                "steps",
                prop(
                    "array",
                    "Steps [{\"tool\": name, \"arguments\": {...}}], up to 500 (a recorded session fits)",
                ),
            ));
            props.push((
                "stop_on_error",
                prop("boolean", "Stop at the first failure (default true)"),
            ));
            props.push((
                "atomic",
                prop(
                    "boolean",
                    "All the steps or none: the app's named state is taken before the first step and written back if a step fails (the answer has rolled_back). Stops at the first failure. Needs the lifecycle tool. Not undone: unnamed state, secrets, effects outside the app",
                ),
            ));
            props.push((
                "state",
                prop(
                    "object",
                    "State to start from, as record or lifecycle list_state gives it: written back before the first step",
                ),
            ));
            required.push("steps");
        }
        "set_environment" => {
            props.push(("dark", prop("boolean", "Dark theme")));
            props.push((
                "locale",
                prop("string", "pt-BR, en-US, de-DE, fr-FR, es-ES or ja-JP"),
            ));
            props.push(("rtl", prop("boolean", "Right-to-left direction")));
            props.push(("reduced_motion", prop("boolean", "Reduced motion")));
            props.push((
                "profile",
                prop(
                    "string",
                    "Visual profile: MD3Default, MD3Glass, MD3Crisp or MD3Minimal",
                ),
            ));
            props.push((
                "facets",
                prop(
                    "object",
                    "Single facets from a profile, after profile: shape, surface, measures, anatomy, motion, material, typography, each a profile name",
                ),
            ));
        }
        "resize_window" => {
            props.push(("width", prop("number", "Client width in dp")));
            props.push(("height", prop("number", "Client height in dp")));
            required.push("width");
            required.push("height");
        }
        "read_logs" => {
            props.push((
                "min_level",
                prop("string", "debug, info (default), warn or error"),
            ));
            props.push((
                "limit",
                prop("integer", "Entries of each kind (default 100)"),
            ));
        }
        "hover" => {
            props.extend(target);
            props.push(("x", prop("number", "Horizontal position in dp")));
            props.push(("y", prop("number", "Vertical position in dp")));
        }
        "drag" => {
            props.push(("from", place("{id}, {label} or {x, y}")));
            props.push(("to", place("{id}, {label} or {x, y}")));
            props.push((
                "steps",
                prop("integer", "Moves between the points (default 8)"),
            ));
            required.push("from");
            required.push("to");
        }
        "inspect_pick" => {
            props.push(("x", prop("number", "Horizontal position in dp")));
            props.push(("y", prop("number", "Vertical position in dp")));
            required.push("x");
            required.push("y");
        }
        "observe_control" => {
            props.push((
                "enabled",
                prop(
                    "boolean",
                    "Turn recording on or off, and with it the watch for hangs of the UI thread",
                ),
            ));
            props.push((
                "hang_ms",
                prop(
                    "integer",
                    "How long a callback of the UI loop may take before it is a hang (default 250)",
                ),
            ));
            props.push(("tracing", prop("boolean", "Turn span tracing on or off")));
            props.push(("reset", prop("boolean", "Clear all recorded data")));
            props.push((
                "reset_telemetry",
                prop(
                    "boolean",
                    "Start a new measurement phase of iron://ui/telemetry (frames, input, pages); the session identity stays",
                ),
            ));
        }
        "inspect_idle" => {
            props.push(("action", prop("string", "\"start\" or \"stop\"")));
            props.push((
                "expect_rest",
                prop(
                    "boolean",
                    "stop: fail when the app drew frames of its own in the interval",
                ),
            ));
            required.push("action");
        }
        "read_metrics" => {
            props.push((
                "format",
                prop("string", "\"summary\" (default) or \"otlp\""),
            ));
            props.push((
                "filter",
                prop(
                    "string",
                    "Only metrics whose name contains this, such as \"process.\"",
                ),
            ));
        }
        "diagnose" => {
            props.push((
                "include_info",
                prop("boolean", "Also the informative notes"),
            ));
        }
        "compare_metrics" => {
            props.push((
                "action",
                prop(
                    "string",
                    "\"start\", \"save\", \"measure\", \"compare\", \"list\" or \"delete\"",
                ),
            ));
            props.push((
                "name",
                prop("string", "save, measure, delete: the set of runs"),
            ));
            props.push((
                "baseline",
                prop(
                    "string",
                    "compare: the runs before (default: the reference saved last)",
                ),
            ));
            props.push((
                "candidate",
                prop(
                    "string",
                    "compare: the runs after (default: the run being measured)",
                ),
            ));
            props.push((
                "reference",
                prop(
                    "boolean",
                    "save, measure: keep the set as it is, to compare later versions with",
                ),
            ));
            props.push((
                "filter",
                prop("string", "measure: only operations with this in their name"),
            ));
            props.push((
                "rounds",
                prop("integer", "measure: runs to make (default 8, at most 20)"),
            ));
            props.push((
                "fail_on_regression",
                prop("boolean", "compare: fail when something got worse"),
            ));
            required.push("action");
        }
        "assert_perf" => {
            for (key, what) in [
                ("max_frame_ms_p95", "Frame time, 95th percentile (ms)"),
                ("max_frame_ms_max", "Slowest frame (ms)"),
                ("max_jank", "Janky frames"),
                ("max_action_ms_p95", "Input to screen, 95th percentile (ms)"),
                ("max_rss_mib", "Process memory (MiB)"),
                ("max_gpu_mib", "GPU memory (MiB)"),
                (
                    "max_cpu_percent",
                    "CPU of the process, in percent of one core",
                ),
                ("max_threads", "Threads of the process"),
                (
                    "max_gpu_busy_percent",
                    "Share of time the GPU is busy (estimate)",
                ),
                (
                    "max_rss_growth_mib",
                    "Memory growth since the mark (MiB); needs mark: true before",
                ),
                ("max_private_mib", "Memory only this process uses (MiB)"),
                (
                    "max_gpu_dedicated_mib",
                    "Memory of the graphics card the process uses (MiB)",
                ),
                (
                    "max_gpu_utilization_percent",
                    "GPU time of the process since the previous reading, as the system counts it",
                ),
                ("max_cache_mib", "All the caches of the inventory together (MiB)"),
                (
                    "max_allocs_per_frame",
                    "Heap allocations per frame since the mark (the app declares CountingAllocator)",
                ),
                (
                    "max_frames_since_mark",
                    "Frames drawn since the mark (a screen at rest draws none)",
                ),
            ] {
                props.push((key, prop("number", what)));
            }
            props.push((
                "mark",
                prop("boolean", "Record this point (memory and frames drawn) for max_rss_growth_mib and max_frames_since_mark"),
            ));
        }
        "animation_list" => {
            props.push((
                "include_finished",
                prop("boolean", "Also list the finished animations"),
            ));
        }
        "animation_control" => {
            props.push(("action", prop("string", "seek, speed, pause or resume")));
            props.push(("id", prop("integer", "Id from animation_list")));
            props.push(("name", prop("string", "Name from animation_list")));
            props.push(("time", prop("number", "seek: seconds")));
            props.push(("progress", prop("number", "seek: from 0 to 1")));
            props.push(("label", prop("string", "seek: a label of the timeline")));
            props.push(("scale", prop("number", "speed: 1 = normal, 0 stops")));
            required.push("action");
        }
        "inspect_reactive" => {
            props.push((
                "view",
                prop("string", "summary (default), nodes, trace or owners"),
            ));
            props.push((
                "id",
                prop("string", "trace: a node id; owners: an owner id to open"),
            ));
            props.push((
                "widget",
                prop(
                    "string",
                    "trace: a widget id from inspect_tree (as text: ids pass 2^53); traces the effect its constructor made (where its reactive values come from)",
                ),
            ));
            props.push((
                "name",
                prop("string", "The name of a named signal (nodes: part of it)"),
            ));
            props.push(("kind", prop("string", "nodes: signal, computed or effect")));
            props.push((
                "at",
                prop(
                    "string",
                    "nodes, owners: part of the file:line that created them",
                ),
            ));
            props.push((
                "owner",
                prop("string", "nodes: only the nodes of this owner id"),
            ));
            props.push((
                "without_owner",
                prop("boolean", "nodes: only the ones no owner will free"),
            ));
            props.push((
                "depth",
                prop("integer", "trace: links to follow (default 4, at most 16)"),
            ));
            props.push((
                "limit",
                prop("integer", "Most entries to list (at most 1000)"),
            ));
        }
        "inspect_conductors" => {
            props.push((
                "view",
                prop(
                    "string",
                    "summary (default), conductors, tasks or cancellation",
                ),
            ));
        }
        "observe_causality" => {
            props.push(("action", prop("string", "start, read, stop or status")));
            props.push((
                "expect_no_waste",
                prop(
                    "boolean",
                    "read, stop: fail when work that changed nothing was recorded",
                ),
            ));
            props.push((
                "limit",
                prop(
                    "integer",
                    "Most events and chains to list, or frames in the frames view (default 40)",
                ),
            ));
            props.push((
                "view",
                prop("string", "read, stop: summary (default), frames or input"),
            ));
            props.push((
                "expect_finished",
                prop(
                    "boolean",
                    "read, stop: fail when a load or a worker's write started in the recording has not ended",
                ),
            ));
            required.push("action");
        }
        "inspect_cleanup" => {
            props.push(("action", prop("string", "report (default), mark or verify")));
            props.push((
                "expect_clean",
                prop(
                    "boolean",
                    "verify: fail when something held since the mark was not given back",
                ),
            ));
            props.push((
                "keep_mark",
                prop("boolean", "verify: keep the mark for another round"),
            ));
            props.push((
                "limit",
                prop("integer", "verify: most kinds to list (default 40)"),
            ));
        }
        "clock" => {
            props.push((
                "action",
                prop("string", "freeze, advance, resume or status"),
            ));
            props.push(("ms", prop("number", "Time to advance (ms)")));
        }
        "set_system" => {
            props.push(("high_contrast", prop("boolean", "High contrast")));
            props.push((
                "text_scale",
                prop("number", "Text size, 0.5 to 3 (1 = normal)"),
            ));
            props.push((
                "reduced_transparency",
                prop("boolean", "Reduced transparency"),
            ));
            props.push(("animations", prop("boolean", "System animations on or off")));
            props.push((
                "scale",
                prop("number", "Device pixels per dp, or null for the system's"),
            ));
            props.push(("orientation", prop("string", "portrait, landscape, reverse_portrait, reverse_landscape or unspecified (the sensor decides)")));
            props.push((
                "stress_rebuild",
                prop("boolean", "The app rebuilds its screen every frame"),
            ));
            props.push((
                "keyboard_inset",
                prop("number", "On-screen keyboard height in dp (0 hides it)"),
            ));
            props.push((
                "settle_check",
                prop("boolean", "Each frame drawn at rest is drawn again from scratch; a difference is a frame_not_settled fault"),
            ));
            props.push((
                "flat_damage",
                prop(
                    "boolean",
                    "Partial repaint of flat frames on or off (the next frame is drawn whole)",
                ),
            ));
        }
        "lifecycle" => {
            props.push((
                "action",
                prop(
                    "string",
                    "background, memory_warning, gpu_exhausted, close, list_state, save_state, restore_state or diff_state",
                ),
            ));
            props.push((
                "name",
                prop(
                    "string",
                    "save_state / restore_state: the capture's name (default \"last\")",
                ),
            ));
            props.push((
                "state",
                prop(
                    "object",
                    "restore_state: name to value, as list_state gives it (instead of name)",
                ),
            ));
            props.push((
                "from",
                prop("string", "diff_state: a saved capture (default \"last\")"),
            ));
            props.push((
                "to",
                prop(
                    "string",
                    "diff_state: another saved capture (default: the state now)",
                ),
            ));
            required.push("action");
        }
        "dialog_answer" => {
            props.push(("kind", prop("string", "open, save, pick or message")));
            props.push((
                "paths",
                array_of(text_item(), "Files chosen (empty: cancelled)"),
            ));
            props.push(("button", prop("string", "ok, cancel, yes or no")));
            required.push("kind");
        }
        "windows" => {
            props.push((
                "action",
                prop(
                    "string",
                    "list (default), tree, click, focus, capture, minimize, restore or close",
                ),
            ));
            props.push((
                "window",
                prop(
                    "integer",
                    "Window id from list (default: the only one open)",
                ),
            ));
            props.push((
                "expect_drawn",
                prop(
                    "boolean",
                    "capture: fail when the window shows one color only",
                ),
            ));
            props.push((
                "from",
                prop(
                    "string",
                    "capture: gpu (its next frame copied through the GPU), window (the system's window capture) or left out (gpu where offered)",
                ),
            ));
            props.push(("id", prop("integer", "Node id in that window")));
            props.push(("label", prop("string", "Node label in that window")));
        }
        "pointer" | "wheel" | "touch" | "drop_files" => {
            props.extend(target);
            props.push(("x", prop("number", "Horizontal position in dp")));
            props.push(("y", prop("number", "Vertical position in dp")));
            match name {
                "pointer" => {
                    props.push((
                        "action",
                        prop("string", "click (default), press, release or move"),
                    ));
                    props.push(("button", prop("string", "left (default), right or middle")));
                    props.push(("count", prop("integer", "Clicks: 1 (default), 2 or 3")));
                    props.push(("hold_ms", prop("number", "How long a click holds the button (default 120; 0: press and release at once)")));
                }
                "wheel" => {
                    props.push((
                        "dx",
                        prop("number", "Horizontal dp (negative scrolls right)"),
                    ));
                    props.push(("dy", prop("number", "Vertical dp (positive scrolls up)")));
                }
                "touch" => {
                    props.push((
                        "gesture",
                        prop("string", "tap (default), swipe, down, move, up or cancel"),
                    ));
                    props.push(("to", place("End of a swipe: {id}, {label} or {x, y}")));
                    props.push(("steps", prop("integer", "Moves of a swipe (default 8)")));
                    props.push(("finger", prop("integer", "Finger id (default 1)")));
                }
                _ => {
                    props.push((
                        "files",
                        array_of(
                            object_of(
                                vec![
                                    ("path", prop("string", "Path of a file")),
                                    ("name", prop("string", "File name")),
                                    ("base64", prop("string", "Contents, base64")),
                                ],
                                "A file",
                            ),
                            "[{path}] or [{name, base64}]",
                        ),
                    ));
                    props.push(("cancel", prop("boolean", "Leave without dropping")));
                    required.push("files");
                }
            }
        }
        "ime" => {
            props.extend(target);
            props.push(("composition", prop("string", "Text being composed")));
            props.push(("commit", prop("string", "Final text")));
        }
        "paste" => {
            props.extend(target);
            props.push(("text", prop("string", "Text to paste")));
            required.push("text");
        }
        "system_back" => {
            props.push((
                "progress",
                prop("number", "Predictive gesture progress, 0 to 1"),
            ));
            props.push(("cancel", prop("boolean", "Cancel the predictive gesture")));
        }
        "wait_for_idle" => {
            props.push((
                "quiet_frames",
                prop(
                    "integer",
                    "Frames in a row with nothing animating (default 2)",
                ),
            ));
            props.push((
                "max_frames",
                prop("integer", "Frames to wait (default 240, max 1200)"),
            ));
            props.push((
                "timeout_ms",
                prop(
                    "number",
                    "Time to wait in ms, instead of max_frames (at most 100000)",
                ),
            ));
        }
        "read_pixel" => {
            props.push(("x", prop("number", "Horizontal position in dp")));
            props.push(("y", prop("number", "Vertical position in dp")));
            props.push((
                "points",
                array_of(
                    object_of(
                        vec![
                            ("x", prop("number", "Horizontal position in dp")),
                            ("y", prop("number", "Vertical position in dp")),
                        ],
                        "A point",
                    ),
                    "Several points [{x, y}] (up to 256)",
                ),
            ));
        }
        "read_faults" => {
            props.push((
                "clear",
                prop("boolean", "Forget the faults and the hangs after reading"),
            ));
            props.push((
                "max_hang_ms",
                prop(
                    "number",
                    "Fail when the UI thread hung for longer than this (0: any hang)",
                ),
            ));
            props.push((
                "expect_none",
                prop("boolean", "Fail when there is any fault"),
            ));
            props.push((
                "ignore",
                array_of(text_item(), "Kinds that do not count for expect_none and are left out (e.g. [\"focused_subtree_rebuilt\"] in a stress test)"),
            ));
        }
        "read_platform_accessibility" => {
            props.push((
                "check",
                prop(
                    "boolean",
                    "Instead of the tree, compare it with what the widgets declared: nodes not sent, names changed, actions dropped, interactive nodes with no name or role, children out of order",
                ),
            ));
            props.push((
                "expect_clean",
                prop("boolean", "With check: fail when there is any difference"),
            ));
        }
        "read_feedback" => {
            props.push((
                "since",
                prop(
                    "integer",
                    "Only the requests after this seq (the last one already seen; default 0: all kept)",
                ),
            ));
        }
        "record" => {
            props.push(("action", prop("string", "start, stop or status (default)")));
            props.push((
                "agent",
                prop("boolean", "Also record this client's calls (default true)"),
            ));
        }
        _ => {}
    }
    // Every tool that acts on the UI can be tied to the structure the
    // client decided on.
    if crate::auth::tool_scope(name) == Some(crate::auth::Scope::Interact) {
        props.push((
            "if_revision",
            prop(
                "integer",
                if name == "run_script" {
                    "Run only if the UI structure is still at this revision (the number inspect_tree gave): checked before the first step. A stale one is refused with the current revision and what changed. A step can give its own"
                } else {
                    "Act only if the UI structure is still at this revision (the number inspect_tree gave). A stale one is refused, nothing done, with the current revision and what was mounted or unmounted since"
                },
            ),
        ));
    }
    Json::object([
        ("type", Json::str("object")),
        ("properties", Json::object(props)),
        // The schema is the whole contract: a field it does not name is
        // refused by `args::check_tool_arguments`.
        ("additionalProperties", Json::Bool(false)),
        (
            "required",
            Json::Array(required.into_iter().map(Json::str).collect()),
        ),
    ])
}

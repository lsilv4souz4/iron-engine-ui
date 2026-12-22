//! The tool tables (name, read-only flag, description) and their lookups.
//! Split out of `server.rs`; every public item keeps its
//! `iron_mcp::server` path.

/// Which tools exist and whether they change the app.
pub const TOOLS: [(&str, bool, &str); 17] = [
    (
        "focus",
        true,
        "Move keyboard focus to a node (by id or label).",
    ),
    (
        "click",
        true,
        "Activate a node (button, link, item) by id or label.",
    ),
    (
        "type",
        true,
        "Type text into the focused node, or into the node given by id/label; replace: true selects all first.",
    ),
    (
        "press_keys",
        true,
        "Press a key chord such as \"Enter\", \"Shift+Tab\", \"Ctrl+S\", \"Alt+F4\" or \"ArrowDown\" on the focused node, or on the node given by id/label.",
    ),
    (
        "scroll",
        true,
        "Scroll a node by pages: direction \"up\" or \"down\", pages (default 1).",
    ),
    (
        "select",
        true,
        "Select an item by its label (list, menu, tabs, segmented button).",
    ),
    (
        "navigate",
        true,
        "Open an app page by id (see the page resource).",
    ),
    (
        "run_command",
        true,
        "Run a command of the app's CommandRegistry by id.",
    ),
    (
        "read_value",
        false,
        "Read label, value and state of a node (passwords are masked).",
    ),
    (
        "wait_for_frame",
        false,
        "Wait for the next settled frame and return its number.",
    ),
    (
        "inspect_tree",
        false,
        "Inspector: the whole accessibility tree as indented text or JSON (format \"text\" or \"json\"), with orphan nodes marked and passwords masked. Each widget built by a constructor shows where the app created it (at file:line); created_in keeps only the widgets of one file. The answer carries revision (a last line \"revision N\", or a field in JSON): the number of this structure (which nodes exist, their roles and parents), new only when something was mounted, unmounted or moved; give it to a tool that acts as if_revision and the tool is refused, with what changed, if the UI is no longer this one. view timing answers what each component costs instead: the first call starts recording; after the steps, the next one gives, as JSON, last_frame (the components whose own time in the last frame passed floor_us, the slowest first: type, creation line, id, phase and milliseconds) and since_start (every kind of component by type, creation line and phase: count, own time, mean and the slowest one). Phases are layout, measure (text and height measures asked by the solver) and paint; a component's own time leaves out the components inside it. action stop ends the recording. view paint_check finds what the screen kept by mistake: after start, every frame of the main window is painted again from nothing and compared with the one on screen (place of each widget, shapes, texts, hit areas); read gives, as JSON, how many frames were compared and the ones that differ, with the widget, its creation line, what the screen has and what it should have. Each one is also a fault, stale_paint, in read_faults. Frames cost twice while it is on: do not measure times then. view functions, only in a build marked for it, answers which functions take the time: each one is marked where it starts and ends, and the answer has, the most own time first, its calls, own time, time with what it calls, mean, slowest call and calls that have not ended.",
    ),
    (
        "inspect_audit",
        false,
        "Inspector: accessibility and Material 3 audit (missing labels, targets under 48 dp, focus on hidden or disabled nodes, invalid ranges...), most severe first.",
    ),
    (
        "inspect_pick",
        false,
        "Inspector: the deepest visible node at a point (x, y in dp), with its path from the root, its audit findings and the revision of the structure it is in (see inspect_tree).",
    ),
    (
        "inspect_idle",
        false,
        "Inspector: idle check. action \"start\" records the work counters; \"stop\" lists every counter that moved since (an idle screen must list none).",
    ),
    (
        "observe_snapshot",
        false,
        "Observability: the iron-observe snapshot (frames, queues, jobs, issues, logs) plus the guardian leak report and the revision of the UI structure (see inspect_tree), as JSON.",
    ),
    (
        "observe_trace",
        false,
        "Observability: the recorded spans as Chrome trace JSON; save it and open it in ui.perfetto.dev (needs tracing on, see observe_control).",
    ),
    (
        "observe_control",
        true,
        "Observability: switch recording (enabled), span tracing (tracing) or clear the buffers (reset). All fields optional. While recording, a watch thread tells when the UI thread stops answering for longer than hang_ms (default 250): read_faults lists those hangs.",
    ),
];

/// Development tools added after [`TOOLS`]: capture, tests, environment and
/// debugging. Same shape: name, whether it changes the app, description.
pub const DEV_TOOLS: [(&str, bool, &str); 10] = [
    (
        "capture_screenshot",
        false,
        "Screenshot of the window, or of one node (id or label), as PNG; the note tells the size, the time to capture and to encode, and the bytes. baseline: a name keeps it for capture_compare (and writes a file in development sessions). scale (above 0, at most 1) shrinks it: a capture above about 4 Mpx is refused with the scale that fits.",
    ),
    (
        "capture_compare",
        false,
        "Compares the window (or a node) with a baseline kept by capture_screenshot: differing pixels, ratio and the box of the change. Fails above max_ratio (default 0). tolerance: per channel (default 2).",
    ),
    (
        "wait_for",
        false,
        "Waits, frame by frame, until a node (id or label) is in a state: present (default), absent, enabled, disabled, focused, checked, unchecked, selected, unselected, expanded, collapsed, invalid, valid; value: text the value must contain, value_equals: the whole value; role narrows the match; count: how many nodes match. max_frames default 120; timeout_ms is capped at 100000, below the 120 s a client waits.",
    ),
    (
        "assert",
        false,
        "Checks a node now (same conditions as wait_for). The result is an error when the check fails, with what was found.",
    ),
    (
        "run_script",
        true,
        "Runs steps in order, one per frame: steps [{tool, arguments}] (up to 500). wait_for steps wait; stop_on_error default true; state (as record gives it) is written back first. Each step passes the same authorization as a direct call. if_revision runs it only if the UI structure is still the one inspect_tree gave. atomic true makes it all or nothing: the app's named state (named signals and the navigation) is taken before the first step and written back if a step fails or the call is cancelled; unnamed state, secrets and effects outside the app are not undone.",
    ),
    (
        "set_environment",
        true,
        "Changes the run's environment: dark (bool), locale (pt-BR, en-US, de-DE, fr-FR, es-ES, ja-JP), rtl (bool), reduced_motion (bool). All optional.",
    ),
    (
        "resize_window",
        true,
        "Asks for a window client area of width x height dp (phones and the browser keep their size).",
    ),
    (
        "read_logs",
        false,
        "Recent logs and issues of the observer: min_level info|warn|error (default info), limit (default 100).",
    ),
    (
        "hover",
        true,
        "Moves the pointer over a node (id or label) or a point (x, y in dp) inside the window; a point outside it is refused, as pointer does.",
    ),
    (
        "drag",
        true,
        "Drags with the primary button from one node or point to another: from and to are {id}, {label} or {x, y}; steps of the move (default 8).",
    ),
];

/// Tools of a manual tester added after [`DEV_TOOLS`]: real
/// pointer, wheel, touch, input method, paste, dropped files, system back,
/// settling, pixels, faults and recording. Same shape.
pub const TESTER_TOOLS: [(&str, bool, &str); 11] = [
    (
        "pointer",
        true,
        "Real mouse input at a node (id or label) or a point (x, y in dp): action click (default), press, release or move; button left (default), right or middle; count 2 or 3 for double and triple clicks.",
    ),
    (
        "wheel",
        true,
        "A mouse wheel turn at a node or point: dx and dy in dp (positive dy scrolls up, negative dx scrolls right).",
    ),
    (
        "touch",
        true,
        "One finger through the touch path (48 dp targets, one-finger scroll): gesture tap (default) or swipe (to: {id}, {label} or {x, y}; steps default 8), or down, move, up, cancel for long presses and custom gestures (finger default 1).",
    ),
    (
        "ime",
        true,
        "Input method composition into the focused node (or the node given by id/label): composition shows text being composed, commit enters the final text. Either or both.",
    ),
    (
        "paste",
        true,
        "Pastes text with Ctrl+V through the system clipboard, into the focused node (or the node given by id/label); the clipboard gets its previous text back.",
    ),
    (
        "drop_files",
        true,
        "Drags files over a node or point and drops them: files [{path}] or, where there are no paths (the web), [{name, base64}]. cancel: true leaves without dropping.",
    ),
    (
        "system_back",
        true,
        "The system Back (Android Back, browser back): closes the open dialog, sheet or menu; with none open, runs the app's \"system.back\" command if it registered one (screen navigation). progress (0-1) previews the predictive gesture; cancel: true ends it.",
    ),
    (
        "wait_for_idle",
        false,
        "Waits, frame by frame, until nothing animates for quiet_frames frames in a row (default 2): the screen has settled. max_frames default 240.",
    ),
    (
        "read_pixel",
        false,
        "Colors (#rrggbbaa) of the window capture at x, y in dp, or at points [{x, y}].",
    ),
    (
        "read_faults",
        false,
        "Panics and page errors (uncaught exceptions, unhandled rejections) of this run, kept even with the observer off. clear: true forgets them; expect_none: true fails when there is any (a last step of a test script); ignore: [kinds] leaves those kinds out. Also hangs: each time the UI thread did not answer for longer than the limit while the watch was on (observe_control enabled, or a run with telemetry), with its duration, cause (stall: a handler did not return; late_frame: a frame took too long; blocking_work: work posted to the UI thread), what the loop was doing, the page, the operations started in it, the components that cost most and, on Windows, the stack of the UI thread taken while it hung (names of the app's functions need its .pdb next to the program). max_hang_ms fails the call when one was longer; hangs do not count for expect_none.",
    ),
    (
        "record",
        true,
        "Records a session: action start (agent: false skips this client's calls), stop (returns run_script steps: the user's clicks, keys, text, wheel and drags, and the agent's calls) or status. Text typed into passwords is never recorded.",
    ),
];

/// Tools for automated tests that replace manual ones:
/// performance budgets, a controllable clock, system situations, the app's
/// life cycle, scripted native dialogs and what the screen reader receives.
pub const AUTOMATION_TOOLS: [(&str, bool, &str); 10] = [
    (
        "read_metrics",
        false,
        "Every number the app knows about itself, read now, with OpenTelemetry names and units (process.cpu.time, process.memory.usage... and iron.* for what the standard has no name for): CPU, private and resident memory, threads, handles, GPU share and memory of the process, startup, frames, input latency, engine work, caches, allocations, queues. format summary (default) or otlp (the OTLP/JSON a collector takes); filter keeps the names that contain it. Shares (utilization) are since the previous reading.",
    ),
    (
        "diagnose",
        false,
        "What is wrong with the app now, worst first, for whoever will fix it: each finding has its evidence (metric, value, threshold), the source files where the cause usually is, the tools that narrow it down and the call that proves the fix. Says what could not be measured. include_info: true adds the notes.",
    ),
    (
        "compare_metrics",
        true,
        "Tells whether a change made the app better. action start (recording on and empty; do the steps), save (name: keeps the run; repeat the same steps 4 or more times), measure (name, optional filter and rounds: times single operations of the engine, signals, messages, building and laying out a screen, typing, and counts their allocations; finds what no frame time shows), compare (baseline, default the reference saved last, and candidate or the run being measured: metric by metric improved, regressed, unsure or within the noise, with the range the change lies in, the surest first; fail_on_regression: true makes it fail), list or delete (name). reference: true in save or measure keeps the set as it is, for example one per released version. Times measured on other cores, another build or another machine are told apart (times_do_not_compare) and never judged; repeat the runs in disturbed_runs. Counters are compared per frame drawn, or per second when nothing was drawn. Runs are kept next to the capture baselines, so they outlive a rebuild.",
    ),
    (
        "assert_perf",
        false,
        "Fails when the run so far breaks a budget: max_frame_ms_p95, max_frame_ms_max, max_jank, max_action_ms_p95, max_rss_mib, max_gpu_mib, max_cpu_percent (of one core), max_threads, max_gpu_busy_percent, as the system counts the process max_private_mib, max_gpu_dedicated_mib and max_gpu_utilization_percent (since the previous reading), max_cache_mib, and between two points max_rss_growth_mib, max_frames_since_mark and max_allocs_per_frame (mark: true records the first point). The answer says how many frames a percentile is made of. Needs recording on (observe_control enabled: true; reset: true before the steps to measure).",
    ),
    (
        "clock",
        true,
        "Controls time for animations and timers: action freeze (time stops), advance (ms: moves time forward, ticking animations in 1/60 s steps, and answers when done), resume, or status.",
    ),
    (
        "set_system",
        true,
        "System situations: high_contrast (bool), text_scale (0.5-3, 1 = normal), reduced_transparency (bool), animations (bool: the system setting, which wins over the app), stress_rebuild (bool: the app rebuilds its screen every frame, if it offers it), keyboard_inset (dp: an on-screen keyboard of that height; 0 hides it), flat_damage (bool: partial repaint of flat frames on or off; the next frame is drawn whole), settle_check (bool: every frame drawn at rest is drawn again from scratch and compared; a difference is a frame_not_settled fault in read_faults), scale (device pixels per dp; null goes back to the system), orientation (portrait or landscape: swaps the window where it can resize). All optional.",
    ),
    (
        "lifecycle",
        true,
        "The app's life: action background (goes to the background and comes back, as switching apps) memory_warning (the system asks to free memory) gpu_exhausted (the GPU fails for good: the error screen drawn without the GPU shows, and its Try again button starts the GPU again) or close (the user closes the main window: the app's close handler decides; the answer says whether the app exits or the window stays). The app's state: list_state (every named signal and dev slot, as text, and the navigation under @navigation when the app has a router: the screens open and the history), save_state (keeps it under name), restore_state (writes a saved capture, or a state object, back in one batch) and diff_state (what changed from a capture to another or to now, by name). A signal marked secret, such as the one a password field writes to, is never shown: it is named under kept_out.",
    ),
    (
        "dialog_answer",
        true,
        "Answers the next native dialog without showing it: kind open, save, pick or message; paths [..] for files (empty: cancelled); button ok, cancel, yes or no for messages. Answers queue up in order.",
    ),
    (
        "read_platform_accessibility",
        false,
        "What the system's screen reader (Narrator, VoiceOver, TalkBack, Orca) receives through the platform bridge: role, name, value, state and actions of each node, as text.",
    ),
    (
        "windows",
        true,
        "The app's other native windows (undocked panels, tool windows): action list, tree (window: its accessibility tree), click and focus a node of it (window, plus id or label), capture (its next frame as an image, copied through the GPU where offered, drawn offscreen while the window is minimized or hidden, else by the window capture; from picks one; expect_drawn fails on a window of one color), minimize, restore or close (as its title bar buttons). window may be left out when only one is open.",
    ),
];

/// Tools for typing key by key, the notices on screen and what the app hands
/// to the platform about text input and feedback.
pub const CHECK_TOOLS: [(&str, bool, &str); 4] = [
    (
        "type_keys",
        true,
        "Types text key by key as a keyboard does (key down with its text, key up), into the focused node or the node given by id/tag/label.",
    ),
    (
        "read_notices",
        false,
        "What the app tells the user right now: snackbars, toasts, banners, alerts and live regions (role, text and politeness).",
    ),
    (
        "read_text_input",
        false,
        "What the focused text field hands to the platform's keyboard, as JSON: the field's id, its caret box in dp and its traits (keyboard: text, number, decimal, phone, email, url, search or password; autofill hint; enter action; capitalization; autocorrect; multiline; secret). focused: false while no text field has the focus. Never the text itself.",
    ),
    (
        "read_feedback",
        false,
        "The feedback (haptics and interface sounds) the app asked for, as JSON: each request's seq, kind (tap, selection, toggle, long_press, success, warning, error, drag_start, drop, limit) and what became of its haptic and its sound (performed, disabled by the app's settings, unsupported by the platform, failed), oldest first, plus the settings and the total of the run. since: only the requests after that seq.",
    ),
];

/// Tools that show how the app is built inside: its reactive graph, its
/// conductors and background work, what causes what, and what it holds.
/// They read state the engine already keeps and answer without a frame.
pub const STRUCTURE_TOOLS: [(&str, bool, &str); 4] = [
    (
        "inspect_reactive",
        false,
        "Inspector: the reactive graph, as JSON. view summary (default: signals, computeds, effects, owners and nodes with no owner, and the places in the code that created the most nodes), nodes (the nodes themselves; filter by kind, at: part of file:line, name, owner, without_owner), trace (id or name of one node: where its value comes from and every computed and effect that reads it, up to depth links away, plus the owners that will free it) or owners (owners by where they were created and the largest ones; id opens one with its nodes and children). Ids are text.",
    ),
    (
        "inspect_conductors",
        false,
        "Inspector: concurrent work, as JSON. conductors (each live actor: mailbox backlog, capacity, largest backlog, times found full, messages dropped), tasks (the compute, I/O and real-time executors: threads, jobs queued and running, deepest queue, queue wait, panics, refusals; dedicated threads by name; cooperative queue; work stealing) and cancellation (jobs skipped because cancelled before they started, and jobs that went on running after their cancel, slowest kind first). findings names what needs attention. view narrows to one section (default summary: all).",
    ),
    (
        "observe_causality",
        false,
        "Observability: which write runs what. action start records; do the steps; read (without ending) or stop gives, as JSON, totals, chains (the write of a signal and each computed or effect it ran, how many times), the last events in order (each run with the sources that changed and the signals written behind them) and wasted (computeds that ran and gave an equal value, writes replaced before anything read them, effects run more than once in one flush). expect_no_waste: true makes it fail when there is any. status tells whether it is recording. Signals and nodes are named by where the code created them. view frames explains each frame instead: the recording cut at the end of every frame, with the operations whose answer the frame shows (a Resource load or a write from a worker: where the code started it, how it ended and, for a load, the milliseconds waiting for a worker, running and waiting for the UI thread), the signals each one wrote, the writes made directly on the UI thread and what ran because of them; operations that changed nothing on screen (still running, refused, cancelled, timed out) are listed apart. expect_finished: true makes read and stop fail when an operation has not ended, naming where it was started. view input needs no start: the last user actions (limit) on their way to the screen, each with its milliseconds by stage (queue in the system, handle, wait for the frame, layout, paint, submit, present), the slowest stage, how many actions waited for the same frame and whether the system generated it while a frame was being built.",
    ),
    (
        "inspect_cleanup",
        false,
        "Inspector: what the app holds and whether it gives it back. action report (default): the guardian's leases by label, deferred cleanups, orphans swept, recent failures, caches, plus the totals of the reactive graph. mark records everything held now (graph nodes and owners by place, leases, conductors, dedicated threads, background jobs, animations playing); verify, after a screen was opened and closed, lists what grew since the mark (expect_clean: true makes it fail; keep_mark: true keeps the mark for another round).",
    ),
];

/// Tools for the animations running in the app.
pub const ANIMATION_TOOLS: [(&str, bool, &str); 2] = [
    (
        "animation_list",
        false,
        "The animations the app registered (a MotionScope registers its own): id, name, kind, state (playing, paused, finished), time, duration, speed and labels, plus the global speed, as JSON. Finished ones only with include_finished: true.",
    ),
    (
        "animation_control",
        true,
        "Controls the animations of animation_list. action seek moves the playhead of one animation (id or name) to time (seconds), progress (0-1) or label, without firing the callbacks of what it skips; speed sets scale (1 = normal) of one animation or, with neither id nor name, of every animation of the app (global 0 stops everything without asking for frames; going back asks for one); pause and resume act on one animation or, with neither, on everything at once.",
    ),
];

/// Every tool: [`TOOLS`], [`DEV_TOOLS`], [`TESTER_TOOLS`], [`AUTOMATION_TOOLS`],
/// [`CHECK_TOOLS`], [`STRUCTURE_TOOLS`] then [`ANIMATION_TOOLS`].
pub fn all_tools() -> impl Iterator<Item = &'static (&'static str, bool, &'static str)> {
    TOOLS
        .iter()
        .chain(DEV_TOOLS.iter())
        .chain(TESTER_TOOLS.iter())
        .chain(AUTOMATION_TOOLS.iter())
        .chain(CHECK_TOOLS.iter())
        .chain(STRUCTURE_TOOLS.iter())
        .chain(ANIMATION_TOOLS.iter())
}

/// Read-only tools (the default allowlist).
pub fn read_only_tools() -> Vec<String> {
    all_tools()
        .filter(|(_, mutating, _)| !mutating)
        .map(|(name, _, _)| (*name).to_owned())
        .collect()
}

/// What a client may assume about a tool, as the MCP `annotations` say it.
/// Clients use these hints to decide what to approve by themselves, so each
/// one is written for the worst thing the tool can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolHints {
    /// The tool changes nothing in the app or on disk (`readOnlyHint`).
    pub read_only: bool,
    /// The tool can destroy what the user has: it can click any button, type
    /// into any field, drop files, or run a whole script of those
    /// (`destructiveHint`). Only meaningful when `read_only` is `false`.
    pub destructive: bool,
    /// Calling it again with the same arguments changes nothing more
    /// (`idempotentHint`). Only meaningful when `read_only` is `false`.
    pub idempotent: bool,
}

const READ: ToolHints = ToolHints {
    read_only: true,
    destructive: false,
    idempotent: true,
};
/// Changes the run, never the user's data, and does not repeat its effect.
const WRITE: ToolHints = ToolHints {
    read_only: false,
    destructive: false,
    idempotent: false,
};
/// Like [`WRITE`], and a second call leaves the same state.
const SETTING: ToolHints = ToolHints {
    read_only: false,
    destructive: false,
    idempotent: true,
};
/// Acts on the app as a user does: what it can destroy depends on the screen.
const ACT: ToolHints = ToolHints {
    read_only: false,
    destructive: true,
    idempotent: false,
};

/// The one table of hints, one row per tool of [`all_tools`] (a test keeps
/// the two in step). `capture_screenshot` is the only tool whose hint is not
/// `!mutating`: it counts as read-only for the allowlist, and writes a file
/// when it is given a `baseline`.
pub const TOOL_HINTS: &[(&str, ToolHints)] = &[
    ("focus", SETTING),
    ("click", ACT),
    ("type", ACT),
    ("press_keys", ACT),
    ("scroll", WRITE),
    ("select", ACT),
    ("navigate", ACT),
    ("run_command", ACT),
    ("read_value", READ),
    ("wait_for_frame", READ),
    ("inspect_tree", READ),
    ("inspect_audit", READ),
    ("inspect_pick", READ),
    ("inspect_idle", READ),
    ("observe_snapshot", READ),
    ("observe_trace", READ),
    ("observe_control", WRITE),
    ("capture_screenshot", SETTING),
    ("capture_compare", READ),
    ("wait_for", READ),
    ("assert", READ),
    ("run_script", ACT),
    ("set_environment", SETTING),
    ("resize_window", SETTING),
    ("read_logs", READ),
    ("hover", SETTING),
    ("drag", ACT),
    ("pointer", ACT),
    ("wheel", WRITE),
    ("touch", ACT),
    ("ime", ACT),
    ("paste", ACT),
    ("drop_files", ACT),
    ("system_back", ACT),
    ("wait_for_idle", READ),
    ("read_pixel", READ),
    ("read_faults", READ),
    ("record", WRITE),
    ("assert_perf", READ),
    ("read_metrics", READ),
    ("diagnose", READ),
    ("compare_metrics", WRITE),
    ("clock", WRITE),
    ("set_system", SETTING),
    ("lifecycle", WRITE),
    ("dialog_answer", ACT),
    ("read_platform_accessibility", READ),
    ("windows", ACT),
    ("type_keys", ACT),
    ("read_notices", READ),
    ("read_text_input", READ),
    ("read_feedback", READ),
    ("inspect_reactive", READ),
    ("inspect_conductors", READ),
    ("observe_causality", READ),
    ("inspect_cleanup", READ),
    ("animation_list", READ),
    ("animation_control", SETTING),
];

/// The hints of `tool` (`None` for a name that is not a tool).
pub fn tool_hints(tool: &str) -> Option<ToolHints> {
    TOOL_HINTS
        .iter()
        .find(|(name, _)| *name == tool)
        .map(|(_, hints)| *hints)
}

/// Whether this call changes the app or writes a file, which is what
/// `confirm_mutating` asks the user about: the tool's own flag, plus the
/// calls that write only when given some argument (`capture_screenshot` with
/// a `baseline` keeps a PNG on disk).
pub(crate) fn call_changes_app(tool: &str, mutating: bool, args: &crate::json::Json) -> bool {
    mutating || (tool == "capture_screenshot" && args.get("baseline").is_some())
}

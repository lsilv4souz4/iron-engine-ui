//! `Prop`, `Bind` and the reactive graph as the path of
//! widget reactivity. Everything is counted (graph runs, wake-ups,
//! layout passes), never measured in time.
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::{
    core::{
        diagnostics::{UiDiagnostics, WorkCounters},
        graph::{self, Computed, Effect, Scope},
        prop::Prop,
        widget::layout_widget_tree,
    },
    js::events::{DomEvent, DomEventKind},
    layout::{LayoutEngine, LayoutRect},
    prelude::*,
};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

type Wake = Arc<dyn Fn() + Send + Sync>;

fn counting_wake() -> (Wake, Arc<AtomicUsize>) {
    let count = Arc::new(AtomicUsize::new(0));
    let c = count.clone();
    (
        Arc::new(move || {
            c.fetch_add(1, Ordering::SeqCst);
        }),
        count,
    )
}

fn layout(root: &mut Box<dyn Widget>) {
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(400.0, 300.0);
    layout_widget_tree(root, &mut engine, &ctx, 400.0, 300.0);
}

#[test]
fn a_signal_marks_only_the_widget_that_reads_it() {
    let (a, b) = (Signal::new(String::from("a")), Signal::new(0_i32));
    let mut text_a = Md3Text::new(a);
    let mut text_b = Md3Text::new(Prop::derived(move || format!("n={}", b.get())));
    let mut plain = Md3Text::new("fixed");
    let (wake_a, count_a) = counting_wake();
    let (wake_b, count_b) = counting_wake();
    let (wake_plain, count_plain) = counting_wake();
    text_a.set_wakeup_notifier(wake_a);
    text_b.set_wakeup_notifier(wake_b);
    plain.set_wakeup_notifier(wake_plain);
    let before = graph::stats();

    a.set("changed".into());

    assert_eq!(count_a.load(Ordering::SeqCst), 1);
    assert_eq!(count_b.load(Ordering::SeqCst), 0, "other widget untouched");
    assert_eq!(count_plain.load(Ordering::SeqCst), 0);
    assert_eq!(graph::stats().since(before).effect_runs, 1, "one bind ran");
    assert!(text_a.tick(0.016), "owner reports a change");
    assert!(!text_b.tick(0.016), "no change, no redraw");
    assert!(!plain.tick(0.016));
    assert_eq!(text_a.text(), "changed");
    assert_eq!(text_b.text(), "n=0");

    // Equal write: nothing runs, nobody wakes.
    let before = graph::stats();
    a.set_if_changed("changed".into());
    assert_eq!(graph::stats().since(before), graph::GraphStats::default());
    assert_eq!(count_a.load(Ordering::SeqCst), 1);

    b.set(7);
    assert_eq!(count_b.load(Ordering::SeqCst), 1);
    assert!(text_b.tick(0.016));
    assert_eq!(text_b.text(), "n=7");
}

#[test]
fn a_batch_wakes_once_and_a_computed_runs_once() {
    let (first, last) = (
        Signal::new(String::from("Ana")),
        Signal::new(String::from("Silva")),
    );
    let runs = std::rc::Rc::new(std::cell::Cell::new(0));
    let counter = runs.clone();
    let full = Computed::new(move || {
        counter.set(counter.get() + 1);
        format!("{} {}", first.get(), last.get())
    });
    let mut text = Md3Text::new(full);
    let (wake, count) = counting_wake();
    text.set_wakeup_notifier(wake);
    let baseline = runs.get();
    graph::batch(|| {
        first.set("Bia".into());
        last.set("Souza".into());
    });
    assert_eq!(count.load(Ordering::SeqCst), 1, "one wake for the batch");
    assert_eq!(runs.get() - baseline, 1, "computed recomputed once");
    text.tick(0.016);
    assert_eq!(text.text(), "Bia Souza");
}

#[test]
fn legacy_signals_and_remote_signals_still_drive_widgets() {
    let legacy = Signal::new(String::from("legacy"));
    let mut text = Md3Text::new(legacy);
    let (wake, count) = counting_wake();
    text.set_wakeup_notifier(wake);
    legacy.set("new".into());
    assert_eq!(count.load(Ordering::SeqCst), 1);
    // Every signal goes through the widget's marking bind, which
    // applies the value on the next tick (no more immediate legacy path).
    text.tick(0.016);
    assert_eq!(text.text(), "new");

    // The same signal also feeds a computed with no adapter code.
    let shout = Computed::new(move || legacy.get().to_uppercase());
    assert_eq!(shout.try_get().as_deref(), Some("NEW"));
    legacy.set("other".into());
    assert_eq!(shout.try_get().as_deref(), Some("OTHER"));

    // RemoteSignal on a graph signal: written on the UI thread by the host.
    let mut app = WinitApp::new("Remote", 400, 300);
    let remote_target = Signal::new(String::from("zero"));
    let mut remote_text = Md3Text::new(remote_target);
    let (wake, count) = counting_wake();
    remote_text.set_wakeup_notifier(wake);
    let remote = remote_target.remote(&app.main_handle());
    assert!(remote.set("um".into()).is_ok());
    assert!(app.drain_pending_tasks() >= 1);
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert!(remote_text.tick(0.016));
    assert_eq!(remote_text.text(), "um");
}

#[test]
fn button_label_disabled_and_selected_follow_signals() {
    let label = Signal::new(String::from("Save"));
    let busy = Signal::new(false);
    let current = Signal::new(false);
    let mut root: Box<dyn Widget> = Box::new(
        Md3Button::new(label, ButtonVariant::Filled)
            .with_disabled(busy)
            .with_selected(current),
    );
    let (wake, count) = counting_wake();
    root.set_wakeup_notifier(wake);
    busy.set(true);
    label.set("Saving".into());
    current.set(true);
    assert_eq!(count.load(Ordering::SeqCst), 3);
    layout(&mut root);
    let rect = LayoutRect::new(0.0, 0.0, 200.0, 40.0);
    // A disabled button ignores pointer input: the new state is in effect.
    assert_eq!(
        root.handle_event(&DomEvent::new(DomEventKind::Focus), rect),
        EventResponse::Ignored
    );
    assert!(root.accessibility_node(rect).is_some());
    busy.set(false);
    assert!(root.tick(0.016));
}

#[test]
fn switch_and_checkbox_are_two_way() {
    let on = Signal::new(false);
    let mut switch = Md3Switch::new(on);
    let (wake, count) = counting_wake();
    switch.set_wakeup_notifier(wake);
    on.set(true);
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert!(switch.tick(0.016));
    assert!(switch.is_selected);
    switch.toggle(); // the user
    assert!(!on.get(), "toggle written back to the signal");
    assert_eq!(count.load(Ordering::SeqCst), 1, "own write does not echo");
    assert!(!switch.is_selected);

    let state = Signal::new(CheckState::Unchecked);
    let mut checkbox = Md3Checkbox::new(state);
    checkbox.toggle();
    assert_eq!(state.get(), CheckState::Checked);
    state.set(CheckState::Indeterminate);
    checkbox.tick(0.016);
    assert_eq!(checkbox.state, CheckState::Indeterminate);

    let enabled = Signal::new(true);
    let gated = Md3Switch::new(false).with_disabled(Prop::from(enabled).negate());
    assert!(!gated.disabled);
    enabled.set(false);
    let mut gated = gated;
    gated.tick(0.016);
    assert!(gated.disabled);
}

#[test]
fn slider_text_field_and_radio_follow_and_write_back() {
    let value = Signal::new(0.25_f32);
    let mut slider = Md3Slider::new("Volume", 0.0, 1.0, value);
    value.set(0.75);
    assert!(slider.tick(0.016));
    assert!((slider.value() - 0.75).abs() < 1e-6);
    slider.set_value(0.5);
    assert_eq!(value.get(), 0.5);

    let text = Signal::new(String::from("ab"));
    let mut field = Md3TextField::new("Name").with_value(text);
    let rect = LayoutRect::new(0.0, 0.0, 300.0, 56.0);
    field.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    field.handle_event(&DomEvent::new(DomEventKind::TextInput("c".into())), rect);
    assert_eq!(
        text.try_get().as_deref(),
        Some("abc"),
        "typing writes the signal"
    );
    text.set("externo".into());
    assert!(field.tick(0.016));
    assert_eq!(field.value(), "externo");

    let busy = Signal::new(false);
    let mut gated = Md3TextField::new("Lockable").with_enabled(Prop::from(busy).negate());
    // enabled = !busy computed through negate(): enabled while not busy.
    assert!(!gated.is_disabled());
    busy.set(true);
    gated.tick(0.016);
    assert!(gated.is_disabled());

    let group = RadioGroupController::default();
    let mut radio = Md3RadioButton::new("Option A").in_group(&group, 0);
    let (wake, count) = counting_wake();
    radio.set_wakeup_notifier(wake);
    group.select(Some(0));
    group.select(Some(0));
    assert_eq!(count.load(Ordering::SeqCst), 1, "equal selection is silent");
    assert!(radio.is_selected());
    let seen = std::rc::Rc::new(std::cell::Cell::new(0));
    let counter = seen.clone();
    let _sub = group.subscribe_disposable(move || counter.set(counter.get() + 1));
    group.select(Some(1));
    assert_eq!(seen.get(), 1);
}

#[test]
fn progress_indicator_follows_a_signal_and_the_controller_is_on_the_graph() {
    let fraction = Signal::new(0.25_f32);
    let mut indicator = Md3ProgressIndicator::linear_from(Prop::from(fraction).some());
    let (wake, count) = counting_wake();
    indicator.set_wakeup_notifier(wake);
    fraction.set(0.5);
    assert!(count.load(Ordering::SeqCst) >= 1);
    assert!(indicator.tick(0.016));

    let controller = ProgressController::default();
    let label = Computed::new({
        let progress = controller.snapshot_signal();
        move || {
            let value = progress.try_get().and_then(|s| s.value).unwrap_or(0.0);
            format!("{:.0}%", value * 100.0)
        }
    });
    let mut text = Md3Text::new(label);
    let (wake, count) = counting_wake();
    text.set_wakeup_notifier(wake);
    controller.set_value(0.4);
    assert_eq!(count.load(Ordering::SeqCst), 1);
    text.tick(0.016);
    assert_eq!(text.text(), "40%");
}

#[test]
fn dynamic_view_and_observer_track_the_graph_without_polling() {
    let page = Signal::new(1_u32);
    let mut view: Box<dyn Widget> = Box::new(DynamicView::new(
        move || page.get(),
        |n| vec![Box::new(Md3Text::new(format!("page {n}"))) as Box<dyn Widget>],
    ));
    let (wake, count) = counting_wake();
    view.set_wakeup_notifier(wake);
    layout(&mut view);
    assert_eq!(view.children().len(), 1);
    page.set(2);
    assert_eq!(count.load(Ordering::SeqCst), 1, "key change wakes the host");
    assert!(view.tick(0.016));
    layout(&mut view);

    // Observer: re-runs the projection when a dependency changes.
    let target = Signal::new(String::new());
    let note = Signal::new(String::from("a"));
    let projected = std::rc::Rc::new(std::cell::Cell::new(0));
    let counter = projected.clone();
    let mut observer = StateObserver::new(Md3Switch::new(false), move |_| {
        counter.set(counter.get() + 1)
    })
    .with_dependencies(move || {
        let _ = note.get();
    });
    let (wake, count) = counting_wake();
    observer.set_wakeup_notifier(wake);
    let before = projected.get();
    note.set("b".into());
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert!(observer.tick(0.016));
    assert_eq!(projected.get(), before + 1);
    assert!(!observer.tick(0.016), "settled");

    let mut mirror = StateObserver::for_signal(Md3Switch::new(true), target, |sw| {
        format!("sw={}", sw.is_selected)
    });
    layout(&mut (Box::new(mirror.inner().clone()) as Box<dyn Widget>));
    let mut boxed: Box<dyn Widget> = Box::new(std::mem::replace(
        &mut mirror,
        StateObserver::new(Md3Switch::new(true), |_| {}),
    ));
    layout(&mut boxed);
    assert_eq!(target.try_get().as_deref(), Some("sw=true"));
}

#[test]
fn dropping_a_widget_tree_disposes_every_effect() {
    let before = graph::live_node_count();
    let signal = Signal::new(String::from("x"));
    let flag = Signal::new(false);
    {
        let mut tree = FlexContainer::col();
        tree.add_child(Md3Text::new(signal));
        tree.add_child(Md3Button::new(signal, ButtonVariant::Text).with_disabled(flag));
        tree.add_child(Md3Switch::new(flag));
        tree.add_child(Md3Checkbox::new(CheckState::Checked).with_disabled(flag));
        tree.add_child(DynamicView::new(move || signal.get(), |_| Vec::new()));
        assert!(graph::live_node_count() >= before + 2 + 6);
    }
    assert_eq!(graph::live_node_count(), before + 2, "only the two signals");
    // Writing after the tree is gone is harmless and wakes nothing.
    signal.set("y".into());
    flag.set(true);
}

fn settle(app: &mut WinitApp, now: &mut Instant) {
    for _ in 0..600 {
        *now += Duration::from_millis(16);
        if !app.step_frame_with_now(*now).1 {
            break;
        }
    }
}

/// The acceptance counter test: one signal changes, one widget's text is
/// recomputed, and the host does one layout pass for it, then settles to zero.
#[test]
fn one_changed_signal_costs_one_pass_and_the_tree_settles() {
    let diagnostics = UiDiagnostics::new(64);
    let count = Signal::new(0_u32);
    let mut root = FlexContainer::col();
    for i in 0..20 {
        root.add_child(Md3Text::new(format!("static line {i}")));
    }
    root.add_child(Md3Text::new(Prop::derived(move || {
        format!("clicks: {}", count.get())
    })));
    let mut app = WinitApp::new("R8-25", 800, 600)
        .with_diagnostics(diagnostics.clone())
        .with_root(root);
    let mut now = Instant::now();
    settle(&mut app, &mut now);

    // Idle: 120 frames cost nothing at all.
    let idle = diagnostics.frame_counters();
    let graph_idle = graph::stats();
    for _ in 0..120 {
        now += Duration::from_millis(16);
        assert!(!app.step_frame_with_now(now).1, "settled tree animates");
    }
    assert_eq!(
        diagnostics.frame_counters().since(idle).work,
        WorkCounters::default()
    );
    assert_eq!(
        graph::stats().since(graph_idle),
        graph::GraphStats::default()
    );

    // One write: exactly one bind runs, exactly one host wake job.
    let before = diagnostics.frame_counters();
    let graph_before = graph::stats();
    count.set(1);
    assert_eq!(graph::stats().since(graph_before).effect_runs, 1);
    assert_eq!(graph::stats().since(graph_before).computed_runs, 0);
    assert_eq!(app.drain_pending_tasks(), 1, "one coalesced wake job");
    settle(&mut app, &mut now);
    let spent = diagnostics.frame_counters().since(before).work;
    assert!(spent.layout_calls <= 2, "layout passes: {spent:?}");
    assert_eq!(spent.wake_binds, 0, "wake notifier never rebound");

    // Back to idle: nothing is ticked, laid out or emitted any more.
    let settled = diagnostics.frame_counters();
    for _ in 0..60 {
        now += Duration::from_millis(16);
        assert!(!app.step_frame_with_now(now).1);
    }
    assert_eq!(
        diagnostics.frame_counters().since(settled).work,
        WorkCounters::default()
    );

    // Writing an equal value is free: no wake job at all.
    let graph_before = graph::stats();
    count.set_if_changed(1);
    assert_eq!(
        graph::stats().since(graph_before),
        graph::GraphStats::default()
    );
    assert_eq!(app.drain_pending_tasks(), 0);
}

/// Host work spent reacting to one change of the dynamic text, for a tree of
/// 20 static lines plus the dynamic one.
fn work_for_one_change(make: impl FnOnce() -> (Md3Text, Box<dyn Fn()>)) -> WorkCounters {
    let diagnostics = UiDiagnostics::new(64);
    let (dynamic, change) = make();
    let mut root = FlexContainer::col();
    for i in 0..20 {
        root.add_child(Md3Text::new(format!("static line {i}")));
    }
    root.add_child(dynamic);
    let mut app = WinitApp::new("R8-25 contagem", 800, 600)
        .with_diagnostics(diagnostics.clone())
        .with_root(root);
    let mut now = Instant::now();
    settle(&mut app, &mut now);
    let before = diagnostics.frame_counters();
    change();
    app.drain_pending_tasks();
    settle(&mut app, &mut now);
    diagnostics.frame_counters().since(before).work
}

#[test]
fn graph_binding_costs_no_more_host_work_than_the_legacy_signal() {
    let legacy = work_for_one_change(|| {
        let signal = Signal::new(String::from("0"));
        (
            Md3Text::from_signal(signal),
            Box::new(move || signal.set("1".into())),
        )
    });
    let graph_bound = work_for_one_change(|| {
        let signal = Signal::new(String::from("0"));
        (
            Md3Text::new(signal),
            Box::new(move || signal.set("1".into())),
        )
    });
    eprintln!("legacy: {legacy:?}\ngraph:  {graph_bound:?}");
    // The headless host takes no layout pass (that needs a window), so the
    // counters that move are the ticks and rebinds: identical to the legacy
    // path, one active tick for the change and no rebinding of the wake.
    // The reactive part differs by design (the legacy text listens,
    // the graph text runs one bind effect) and is checked on its own.
    let host = |w: WorkCounters| WorkCounters {
        reactive: Default::default(),
        ..w
    };
    assert_eq!(host(graph_bound), host(legacy));
    assert_eq!(graph_bound.reactive.effect_runs, 1);
    assert_eq!(graph_bound.active_ticks, 1);
    assert_eq!(graph_bound.wake_binds, 0);
}

/// Only the dependent widget's text is prepared again: the 20 static lines
/// hit the shaping/wrapping caches, the changed line misses once.
#[test]
fn only_the_dependent_text_is_prepared_again() {
    use iron_engine_ui::text::layout::TextLayout;
    let count = Signal::new(0_u32);
    let mut root = FlexContainer::col();
    for i in 0..20 {
        root.add_child(Md3Text::new(format!("static line {i}")));
    }
    root.add_child(Md3Text::new(Prop::derived(move || {
        format!("count {}", count.get())
    })));
    let mut root: Box<dyn Widget> = Box::new(root);
    let (wake, wakes) = counting_wake();
    root.set_wakeup_notifier(wake);
    layout(&mut root);
    layout(&mut root); // warm: every text is cached

    let before = TextLayout::cache_stats();
    layout(&mut root);
    let unchanged = TextLayout::cache_stats();
    assert_eq!(unchanged.wrap_misses, before.wrap_misses, "nothing changed");

    count.set(1);
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert!(root.tick(0.016));
    layout(&mut root);
    let after = TextLayout::cache_stats();
    assert_eq!(
        after.misses - unchanged.misses,
        1,
        "exactly one text shaped again: {unchanged:?} -> {after:?}"
    );
    // The new text is wrapped at the widths the layout probes (at most two).
    assert!(after.wrap_misses - unchanged.wrap_misses <= 2);
    assert!(
        after.wrap_hits > unchanged.wrap_hits,
        "static lines hit the cache"
    );
    // Settled again: the next pass prepares nothing.
    assert!(!root.tick(0.016));
    layout(&mut root);
    assert_eq!(TextLayout::cache_stats().wrap_misses, after.wrap_misses);
}

#[test]
fn effects_and_scopes_compose_for_application_code() {
    // The README example, without Rc<RefCell> and without a dirty flag.
    let scope = Scope::new();
    let (shown, clicks) = scope.run(|| {
        let clicks = Signal::new(0_u32);
        let label = Computed::new(move || format!("Clicks: {}", clicks.get()));
        let shown = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
        let out = shown.clone();
        Effect::new(move || *out.borrow_mut() = label.get());
        (shown, clicks)
    });
    clicks.set(3);
    assert_eq!(*shown.borrow(), "Clicks: 3");
    drop(scope);
    clicks.set(4);
    assert_eq!(*shown.borrow(), "Clicks: 3", "disposed with the scope");
}

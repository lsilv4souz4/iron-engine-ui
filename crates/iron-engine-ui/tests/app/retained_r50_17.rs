//! An observer that changes its widget before a layout takes part in
//! the retained contract. Before, the only way was `with_layout_update`, a
//! callback run on every layout that could read state no mark reaches (a
//! `Cell` a button wrote), so the observer was never clean and every page
//! holding one laid out and repainted on every frame. Now the inputs are
//! declared: signals (`with_layout_input`, applied once per change) and the
//! layout context (`with_layout_context`, applied when it changes), and both
//! mark the widget.
//!
//! Each observer alone settles to frames the paint cache skips whole; and
//! every change (a signal set by the app outside any event, the same request
//! written twice by a button, a new locale) is on the next frame exactly as a
//! twin window that paints everything from scratch draws it.
use iron_engine_ui::prelude::*;

use crate::retained_twin::Twin;

fn column() -> FlexContainer {
    let mut col = FlexContainer::col();
    col.style = col.style.with_padding_all(40.0).with_gap(12.0);
    col
}

/// A row whose width is a layout input read from `width`.
fn input_page(width: Signal<f32>) -> (FlexContainer, WidgetId) {
    let mut sample = FlexContainer::row();
    sample.style.height = CssValue::Dp(40.0);
    sample.add_child(Md3Text::new("R50 sample"));
    let id = sample.id();
    let observed = StateObserver::new(sample, |_| {}).with_layout_input(
        move || width.get(),
        |s, width| s.style.width = CssValue::Dp(width),
    );
    let mut col = column();
    col.add_child(observed);
    col.add_child(Md3Text::new("R50 below the observer"));
    (col, id)
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn an_observer_with_a_layout_input_at_rest_skips_its_frames() {
    Twin::new(|| input_page(Signal::new(120.0))).assert_rests("layout input");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_layout_input_set_outside_any_event_shows_on_the_next_frame() {
    let widths = std::cell::RefCell::new(Vec::new());
    let mut twin = Twin::new(|| {
        let width = Signal::new(120.0_f32);
        widths.borrow_mut().push(width);
        input_page(width)
    });
    let widths = widths.into_inner();
    let before = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
    assert!(
        (before.width - 120.0).abs() < 0.5,
        "first value applied: {before:?}"
    );
    // The shared twin keeps the fresh window's marks from reaching the live
    // window's caches: an input that marks nothing fails here.
    let idle = twin
        .live
        .root_widget()
        .is_some_and(|root| root.layout_clean() && root.tick_idle());
    assert!(idle, "the page rests before the input changes");
    twin.outside(&widths, |width| width.set(300.0));
    twin.frames(1);
    let after = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
    assert!(
        (after.width - 300.0).abs() < 0.5,
        "the input was applied on the next frame: {after:?}"
    );
    twin.compare("input changed (next frame)");
    twin.assert_same("input changed");
    twin.assert_rests("layout input after the change");
}

/// A button leaves a request in a signal; the observer applies it once per
/// write, also when the same request is written again.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_request_written_twice_by_a_button_applies_twice() {
    let buttons = std::cell::RefCell::new(Vec::new());
    let build = || {
        let request = Signal::new(None::<f32>);
        let mut sample = FlexContainer::row();
        sample.style.width = CssValue::Dp(100.0);
        sample.style.height = CssValue::Dp(40.0);
        sample.add_child(Md3Text::new("R50 sample"));
        let id = sample.id();
        let observed = StateObserver::new(sample, |_| {}).with_layout_input(
            move || request.get(),
            |s, grow| {
                if let (Some(grow), CssValue::Dp(width)) = (grow, &s.style.width) {
                    s.style.width = CssValue::Dp(width + grow);
                }
            },
        );
        let mut col = column();
        col.add_child(observed);
        let widen = Md3Button::new("R50 widen", ButtonVariant::Tonal)
            .with_on_click(move || request.set(Some(50.0)));
        buttons.borrow_mut().push(widen.id);
        col.add_child(widen);
        (col, id)
    };
    let mut twin = Twin::new(build);
    let button = buttons.borrow().first().copied();
    let button = twin.center_of(button);
    twin.click(button);
    twin.assert_same("first request");
    twin.click(button);
    twin.assert_same("same request again");
    let rect = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
    assert!(
        (rect.width - 200.0).abs() < 0.5,
        "each click applied once: {rect:?}"
    );
    twin.assert_rests("request after the clicks");
}

/// The layout context is a layout input: a new locale reaches the callback.
fn context_page() -> (FlexContainer, WidgetId) {
    let mut sample = FlexContainer::row();
    sample.style.height = CssValue::Dp(40.0);
    sample.add_child(Md3Text::new("R50 sample"));
    let id = sample.id();
    let observed = StateObserver::new(sample, |_| {}).with_layout_context(|s, ctx| {
        let wide = ctx.locale != iron_engine_ui::locale::Locale::PtBr;
        s.style.width = CssValue::Dp(if wide { 320.0 } else { 160.0 });
    });
    let mut col = column();
    col.add_child(observed);
    col.add_child(Md3Text::new("R50 below the observer"));
    (col, id)
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn an_observer_with_a_layout_context_rests_and_follows_the_locale() {
    let mut twin = Twin::new(context_page);
    twin.both(|app| {
        app.theme_manager_mut().set_locale_tag("pt-BR");
    });
    twin.assert_same("pt-BR set");
    twin.assert_rests("layout context");
    let before = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
    assert!((before.width - 160.0).abs() < 0.5, "pt-BR: {before:?}");
    twin.both(|app| {
        app.theme_manager_mut().set_locale_tag("en-US");
    });
    twin.assert_same("locale changed");
    let after = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
    assert!((after.width - 320.0).abs() < 0.5, "en-US: {after:?}");
    twin.assert_rests("layout context after the locale");
}

// Needs the `docking` feature of the facade.
#[cfg(feature = "docking")]
mod docking {
    use super::*;

    // Part B: the docking workspace takes part in the retained contract.
    // Before, it had no marks, so every frame of a page holding one laid the
    // workspace out again (its docked tree and floating windows were clean
    // since the sheets, the orchestrator above them never was).

    use iron_engine_ui::docking::{
        DockHistoryController, DockPersistenceController, DockTabGroup, DockWorkspaceView,
        PanelMetadata, PanelRegistry, WorkspaceStorage,
    };
    use iron_engine_ui::docking_model::{
        DockCommand, DockZone, PanelId, WorkspaceModel, WorkspaceSnapshot,
    };

    /// The factory layout is restored without touching the storage.
    struct NoStorage;
    impl WorkspaceStorage for NoStorage {
        fn save(&self, _: &WorkspaceSnapshot) -> Result<(), String> {
            Err("R50 without storage".into())
        }
        fn load(&self) -> Result<WorkspaceSnapshot, String> {
            Err("R50 without storage".into())
        }
    }

    type Controllers = std::cell::RefCell<Vec<(DockHistoryController, DockPersistenceController)>>;

    /// Two panels side by side and a floating window with a button, with a
    /// history and a persistence controller (collected per window).
    fn dock_page(controllers: &Controllers) -> (FlexContainer, WidgetId) {
        let mut registry = PanelRegistry::new();
        for (id, title) in [("r50_a", "R50 panel A"), ("r50_b", "R50 panel B")] {
            registry.register(
                PanelMetadata::new(PanelId::new(id), title),
                Box::new(Md3Text::new(format!("{title}: content"))),
            );
        }
        let mut model = WorkspaceModel::new();
        let _ = model.apply(DockCommand::DockPanel {
            source_panel: PanelId::new("r50_a"),
            target_group: None,
            zone: DockZone::CenterTab,
        });
        let _ = model.apply(DockCommand::DockPanel {
            source_panel: PanelId::new("r50_b"),
            target_group: model.find_panel_group(&PanelId::new("r50_a")).map(|g| g.id),
            zone: DockZone::Right,
        });
        let mut window_content = FlexContainer::col();
        window_content.add_child(Md3Text::new("R50 window"));
        window_content.add_child(Md3Button::new("R50 in the window", ButtonVariant::Tonal));
        let mut view = DockWorkspaceView::new(model, registry).with_floating_window(
            Md3InternalWindow::new("R50 floating", 24.0, 120.0, 260.0, 160.0)
                .with_panel_id(PanelId::new("r50_janela"))
                .with_child(window_content),
        );
        let history = DockHistoryController::new();
        let persistence = DockPersistenceController::new(NoStorage);
        assert!(view.attach_history(history.clone()).is_ok());
        assert!(view.attach_persistence(persistence.clone()).is_ok());
        // The status is shown, as an app shows it: its change wakes the host
        // (the controller's documented contract), the mark makes the workspace
        // at rest serve the request.
        let status = Md3Text::new(persistence.status_signal());
        controllers.borrow_mut().push((history, persistence));
        let id = view.id();
        let mut col = FlexContainer::col();
        col.style.width = CssValue::Percent(100.0);
        col.style.height = CssValue::Dp(360.0);
        col.add_child(view);
        col.add_child(status);
        (col, id)
    }

    /// Tab groups in the live window's docked tree (two side by side, one when
    /// both panels share a group).
    fn live_groups(twin: &Twin) -> usize {
        fn count(w: &dyn Widget) -> usize {
            usize::from(w.downcast_ref::<DockTabGroup>().is_some())
                + w.children()
                    .iter()
                    .map(|c| count(c.as_ref()))
                    .sum::<usize>()
        }
        twin.live.root_widget().map_or(0, count)
    }

    /// The live window's floating window: frame and minimized state.
    fn live_window(twin: &Twin) -> Option<(f32, f32, f32, f32, bool)> {
        twin.live
            .root_widget()
            .and_then(|root| root.children().first())
            .and_then(|w| w.downcast_ref::<DockWorkspaceView>())
            .and_then(|view| view.floating_windows.first())
            .map(|w| (w.x, w.y, w.width, w.height, w.is_minimized))
    }

    /// Puts both panels in one group, through the mounted workspace.
    fn merge_panels(view: &mut DockWorkspaceView) {
        let group = view
            .model
            .find_panel_group(&PanelId::new("r50_a"))
            .map(|g| g.id);
        let _ = view.model.apply(DockCommand::DockPanel {
            source_panel: PanelId::new("r50_b"),
            target_group: group,
            zone: DockZone::CenterTab,
        });
        view.rebuild_widget_tree();
    }

    fn rests_idle(twin: &Twin) -> bool {
        twin.live
            .root_widget()
            .is_some_and(|root| root.layout_clean() && root.tick_idle())
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
    fn a_workspace_with_a_floating_window_at_rest_skips_its_frames() {
        let controllers = Controllers::default();
        let mut twin = Twin::new(|| dock_page(&controllers));
        twin.assert_rests("docking workspace");
        assert_eq!(live_groups(&twin), 2);
    }

    /// Undo queued by a toolbar outside the workspace (no event reaches it): the
    /// controller marks the workspace, whose tick serves it on the next frame.
    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
    fn a_history_undo_queued_by_the_app_shows_on_the_next_frame() {
        let controllers = Controllers::default();
        let mut twin = Twin::new(|| dock_page(&controllers));
        twin.change_first::<DockWorkspaceView>(merge_panels);
        twin.assert_same("panels merged through the mounted workspace");
        assert_eq!(live_groups(&twin), 1, "merged");
        twin.assert_rests("workspace after the merge");
        assert!(rests_idle(&twin), "at rest before the undo");
        let histories: Vec<DockHistoryController> = controllers
            .borrow()
            .iter()
            .map(|(h, _)| h.clone())
            .collect();
        twin.outside(&histories, |history| {
            assert!(history.undo(), "there is a step to undo");
        });
        twin.frames(1);
        assert_eq!(
            live_groups(&twin),
            2,
            "the undo was served on the next frame"
        );
        twin.compare("undo (next frame)");
        twin.assert_same("undo");
        twin.assert_rests("workspace after the undo");
    }

    /// "Factory layout" asked by the app: served on the next frame.
    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
    fn a_factory_layout_queued_by_the_app_shows_on_the_next_frame() {
        let controllers = Controllers::default();
        let mut twin = Twin::new(|| dock_page(&controllers));
        twin.change_first::<DockWorkspaceView>(merge_panels);
        twin.assert_same("panels merged");
        twin.assert_rests("workspace after the merge");
        assert!(rests_idle(&twin), "at rest before the restore");
        let persistence: Vec<DockPersistenceController> = controllers
            .borrow()
            .iter()
            .map(|(_, p)| p.clone())
            .collect();
        twin.outside(&persistence, |p| {
            assert!(p.restore_factory(), "the factory layout is accepted");
        });
        twin.frames(1);
        assert_eq!(
            live_groups(&twin),
            2,
            "the factory layout is on the next frame: {:?}",
            persistence.first().map(DockPersistenceController::status)
        );
        twin.compare("factory layout (next frame)");
        twin.assert_same("factory layout");
        twin.assert_rests("workspace after the factory layout");
    }

    /// The keyboard moves, resizes, minimizes and restores the floating window
    /// (global shortcuts: the dispatch marks no event target).
    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
    fn keyboard_shortcuts_change_the_floating_window_on_the_next_frame() {
        let controllers = Controllers::default();
        let mut twin = Twin::new(|| dock_page(&controllers));
        let start = live_window(&twin);
        for (key, shift, alt, what) in [
            (39, false, true, "moved right"),
            (40, true, true, "taller"),
            (120, false, false, "minimized"),
            (120, false, false, "restored"),
        ] {
            twin.both(|app| {
                app.inject_key_with(key, shift, true, alt);
            });
            twin.assert_same(what);
            twin.assert_rests(what);
        }
        let end = live_window(&twin);
        assert_eq!(
            end.map(|w| (w.0, w.3, w.4)),
            start.map(|w| (w.0 + 16.0, w.3 + 16.0, false)),
            "the shortcuts changed the window: {start:?} -> {end:?}"
        );
    }

    /// A drag of the window's title bar moves it over the docked tree.
    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
    fn a_title_bar_drag_shows_on_the_next_frame() {
        let controllers = Controllers::default();
        let mut twin = Twin::new(|| dock_page(&controllers));
        let workspace = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
        let start = live_window(&twin);
        // The title bar of the window at (24, 120) in the workspace.
        let title = LogicalPoint::new(workspace.x + 24.0 + 60.0, workspace.y + 120.0 + 14.0);
        twin.both(|app| {
            app.pointer_moved(title);
            app.pointer_button(true, 0);
            app.pointer_moved(LogicalPoint::new(title.x + 60.0, title.y + 20.0));
        });
        twin.assert_same("title bar dragged");
        twin.both(|app| {
            app.pointer_moved(LogicalPoint::new(title.x + 120.0, title.y + 40.0));
            app.pointer_button(false, 0);
        });
        twin.assert_same("title bar released");
        let end = live_window(&twin);
        assert_ne!(start, end, "the window moved: {start:?} -> {end:?}");
        twin.assert_rests("workspace after the drag");
    }
}

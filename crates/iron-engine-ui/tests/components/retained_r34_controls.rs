//! Retained contract, batch `controls`. Each widget of the batch is built
//! inside a root column with representative content, settles clean and idle, and
//! an extra frame does no layout work; a public setter then makes the next frame
//! lay out again (or only repaint, for a visual-only change) and it settles again.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_ui::core::diagnostics::{UiDiagnostics, WorkCounters};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;

const W: f32 = 600.0;
const H: f32 = 400.0;

struct Host {
    app: WinitApp,
    diagnostics: UiDiagnostics,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let diagnostics = UiDiagnostics::new(64);
        let app = WinitApp::new("controls", W as u32, H as u32)
            .with_diagnostics(diagnostics.clone())
            .with_root(root);
        let mut host = Self {
            app,
            diagnostics,
            now: Instant::now(),
        };
        host.settle_frames();
        host
    }
    fn settle_frames(&mut self) {
        for _ in 0..80 {
            self.frame();
            if !self.step() {
                break;
            }
        }
        self.frame();
        self.step();
        self.frame();
    }
    fn step(&mut self) -> bool {
        self.now += Duration::from_millis(16);
        self.app.step_frame_with_now(self.now).1
    }
    fn frame(&mut self) {
        assert!(
            self.app.build_main_scene(W as u32, H as u32),
            "layout rejected"
        );
    }
    fn counters(&self) -> WorkCounters {
        self.diagnostics.frame_counters().work
    }
    fn assert_settled(&mut self, what: &str) {
        let clean = self.app.root_widget().map(|r| r.layout_clean());
        assert_eq!(clean, Some(true), "{what} never settles clean");
        let before = self.counters();
        for _ in 0..30 {
            assert!(!self.step(), "{what} keeps animating");
        }
        assert_eq!(
            self.counters().since(before).performed(),
            WorkCounters::default(),
            "idle steps of a settled {what}"
        );
        let before = self.counters();
        self.frame();
        let spent = self.counters().since(before);
        assert_eq!(spent.layout_calls, 0, "{what}: {spent:?}");
        assert_eq!(spent.layout.nodes_created, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.nodes_laid_out, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.measure_evals, 0, "{what}: {:?}", spent.layout);
    }
    /// Runs `change` on the widget `T` (the first child of the root column).
    fn change<T: Widget + 'static>(&mut self, change: impl FnOnce(&mut T)) {
        let root = self.app.root_widget_mut().expect("root");
        let column = root
            .as_any_mut()
            .downcast_mut::<FlexContainer>()
            .expect("column");
        let widget = column
            .children_mut()
            .first_mut()
            .and_then(|w| w.as_any_mut().downcast_mut::<T>())
            .expect("widget");
        change(widget);
    }
    /// After `change`, the next frame lays out again and the tree settles.
    fn expect_layout_then_settle(&mut self, what: &str) {
        let before = self.counters();
        self.frame();
        let spent = self.counters().since(before);
        assert!(
            spent.layout_calls > 0,
            "{what}: the change did not lay out again: {spent:?}"
        );
        self.settle_frames();
        self.assert_settled(what);
    }
}

fn column_of(child: impl Widget + 'static) -> FlexContainer {
    let mut column = FlexContainer::col();
    column.add_child(child);
    column
}

fn select() -> Md3Select {
    Md3Select::new("Country", ["Brazil", "Chile", "Peru"])
}

fn menu_items() -> Vec<Md3MenuItem> {
    vec![
        Md3MenuItem::new("cut", "Cut").with_shortcut("Ctrl+X"),
        Md3MenuItem::new("copy", "Copy"),
        Md3MenuItem::separator(),
        Md3MenuItem::new("paste", "Paste").disabled(),
    ]
}

fn autocomplete() -> Md3Autocomplete {
    Md3Autocomplete::new("Country")
        .with_delay_ms(0)
        .with_source(SuggestionSource::from_list(["Brazil", "Bolivia", "Chile"]))
}

fn event(kind: DomEventKind) -> DomEvent {
    DomEvent::new(kind)
}

// ---------------------------------------------------------------- Md3Select

#[test]
fn a_settled_select_is_clean_idle_and_lays_out_again_on_new_options() {
    let mut host = Host::new(column_of(select()));
    host.assert_settled("select");
    host.change::<Md3Select>(|s| s.set_options(["Brazil", "Chile", "Peru", "Uruguay"]));
    host.expect_layout_then_settle("select with new options");
}

#[test]
fn an_open_select_is_clean_idle_and_lays_out_again_when_it_closes() {
    let mut select = select();
    select.set_selected_index(Some(1)).unwrap();
    let mut host = Host::new(column_of(select));
    host.assert_settled("select with a value");
    host.change::<Md3Select>(|s| {
        s.handle_event(
            &event(DomEventKind::KeyDown {
                key_code: 40,
                ctrl: false,
                alt: false,
                shift: false,
            }),
            LayoutRect::new(0.0, 0.0, W, 56.0),
        );
        assert!(s.is_open());
    });
    host.expect_layout_then_settle("open select");
    host.change::<Md3Select>(|s| s.set_label("Nation"));
    host.expect_layout_then_settle("open select with a new label");
}

#[test]
fn a_select_opened_through_set_open_lays_out_again() {
    let mut host = Host::new(column_of(select()));
    host.assert_settled("select");
    // `set_open` marks the layout (the list grows the box).
    host.change::<Md3Select>(|s| s.set_open(true));
    host.expect_layout_then_settle("select opened by set_open");
}

// ----------------------------------------------------------- Md3Autocomplete

#[test]
fn a_settled_autocomplete_is_clean_and_idle() {
    let mut host = Host::new(column_of(autocomplete()));
    host.assert_settled("autocomplete");
}

#[test]
fn an_autocomplete_with_open_suggestions_settles_and_lays_out_again_when_it_accepts() {
    let mut host = Host::new(column_of(autocomplete()));
    host.assert_settled("autocomplete");
    host.change::<Md3Autocomplete>(|a| {
        let rect = LayoutRect::new(0.0, 0.0, W, 56.0);
        a.handle_event(&event(DomEventKind::Focus), rect);
        a.handle_event(&event(DomEventKind::TextInput("b".into())), rect);
        assert!(a.is_open(), "the suggestions opened");
    });
    host.settle_frames();
    host.assert_settled("autocomplete with open suggestions");
    host.change::<Md3Autocomplete>(|a| {
        assert!(a.accept(0));
    });
    host.expect_layout_then_settle("autocomplete after accepting");
}

// -------------------------------------------------------------- progress

#[test]
fn a_settled_determinate_linear_progress_is_clean_and_idle() {
    let mut host = Host::new(column_of(Md3LinearProgress::determined(0.4)));
    host.assert_settled("linear progress");
    host.change::<Md3LinearProgress>(|p| p.set_progress(Some(0.8)));
    host.settle_frames();
    host.assert_settled("linear progress at 80 %");
}

#[test]
fn an_indeterminate_linear_progress_animates_until_reduced_motion() {
    let mut host = Host::new(column_of(Md3LinearProgress::indeterminate()));
    assert!(host.step(), "an indeterminate bar keeps animating");
    host.app.theme_manager_mut().set_reduced_motion(true);
    host.settle_frames();
    host.assert_settled("linear progress under reduced motion");
}

#[test]
fn a_settled_circular_progress_is_clean_idle_and_lays_out_again_when_resized() {
    let mut host = Host::new(column_of(Md3CircularProgress::determined(0.5)));
    host.assert_settled("circular progress");
    // `set_size` marks the layout.
    host.change::<Md3CircularProgress>(|p| p.set_size(72.0));
    host.expect_layout_then_settle("resized circular progress");
}

#[test]
fn an_indeterminate_circular_progress_animates_until_reduced_motion() {
    let mut host = Host::new(column_of(Md3CircularProgress::indeterminate()));
    assert!(host.step(), "an indeterminate ring keeps animating");
    host.app.theme_manager_mut().set_reduced_motion(true);
    host.settle_frames();
    host.assert_settled("circular progress under reduced motion");
}

// ------------------------------------------------------------ Md3FileDropZone

#[test]
fn a_settled_file_drop_zone_is_clean_idle_and_lays_out_again_after_a_drop() {
    let mut host = Host::new(column_of(Md3FileDropZone::default()));
    host.assert_settled("file drop zone");
    host.change::<Md3FileDropZone>(|z| {
        use iron_engine_ui::core::drag_drop::{end_host_drag, start_host_drag};
        use iron_engine_ui::core::file_drop::FileDropBatcher;
        let rect = LayoutRect::new(0.0, 0.0, W, 120.0);
        // The files of the system arrive as a drag session's payload.
        let mut files = FileDropBatcher::default();
        files.push("C:/docs/report.pdf", LogicalPoint::new(10.0, 10.0));
        let batch = files.take().unwrap_or_default();
        assert!(start_host_drag(
            LogicalPoint::new(10.0, 10.0),
            batch.drag_start()
        ));
        let mut drop = event(DomEventKind::Drop);
        drop.client_x = 10.0;
        drop.client_y = 10.0;
        z.handle_event(&drop, rect);
        assert!(end_host_drag());
        assert_eq!(z.dropped_files().len(), 1);
    });
    host.expect_layout_then_settle("file drop zone after a drop");
}

#[test]
fn a_file_drop_zone_lays_out_again_when_a_file_is_added() {
    let mut host = Host::new(column_of(Md3FileDropZone::default()));
    host.assert_settled("file drop zone");
    host.change::<Md3FileDropZone>(|z| z.add_dropped_files(["a.txt".to_string()]));
    host.expect_layout_then_settle("file drop zone with a pushed file");
}

// ------------------------------------------------------------ Md3ContextMenu

fn open_menu() -> Md3ContextMenu {
    let mut menu = Md3ContextMenu::new(menu_items());
    menu.show(20.0, 20.0);
    menu
}

#[test]
fn an_open_context_menu_is_clean_idle_and_lays_out_again_with_new_items() {
    let mut host = Host::new(column_of(open_menu()));
    host.assert_settled("context menu");
    host.change::<Md3ContextMenu>(|m| {
        let mut items = menu_items();
        items.push(Md3MenuItem::new("delete", "Delete").destructive());
        m.set_items(items);
    });
    host.expect_layout_then_settle("context menu with a new item");
}

#[test]
fn a_context_menu_lays_out_again_when_resized_and_when_it_closes() {
    let mut host = Host::new(column_of(open_menu()));
    host.assert_settled("context menu");
    host.change::<Md3ContextMenu>(|m| m.set_width(320.0));
    host.expect_layout_then_settle("wider context menu");
    host.change::<Md3ContextMenu>(|m| m.dismiss());
    host.settle_frames();
    host.assert_settled("dismissed context menu");
}

// --------------------------------------------------------------- Md3Tooltip

#[test]
fn a_settled_tooltip_is_clean_idle_and_lays_out_again_when_shown() {
    let mut host = Host::new(column_of(Md3Tooltip::new("Save changes")));
    host.assert_settled("tooltip");
    host.change::<Md3Tooltip>(|t| t.show_at(40.0, 40.0));
    host.expect_layout_then_settle("shown tooltip");
    host.change::<Md3Tooltip>(|t| t.hide());
    host.expect_layout_then_settle("hidden tooltip");
}

#[test]
fn a_tooltip_lays_out_again_when_its_text_changes() {
    let mut host = Host::new(column_of(Md3Tooltip::new("Save")));
    host.assert_settled("tooltip");
    host.change::<Md3Tooltip>(|t| t.set_text("Save all pending changes"));
    host.expect_layout_then_settle("tooltip with a new text");
}

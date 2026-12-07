//! App requests: each test pins one library gap the app worked around.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(clippy::indexing_slicing)]

use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::css::flexbox::FlexDivStyle;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::widgets::{CardVariant, Md3Card, Md3Text};

// Padding and gap of a card are adjustable without rewriting its layout.
#[test]
fn s01_card_padding_and_gap() {
    let card = Md3Card::new(CardVariant::Filled)
        .with_padding(4.0)
        .with_gap(2.0);
    let style = card.layout_style();
    assert_eq!(style.padding_top, CssValue::Dp(4.0));
    assert_eq!(style.padding_left, CssValue::Dp(4.0));
    assert_eq!(style.gap_row, CssValue::Dp(2.0));
    // The rest of the default anatomy stays.
    assert_eq!(style.width, CssValue::Percent(100.0));
    // A custom style keeps its own fields; padding/gap still apply on top.
    let custom = Md3Card::default()
        .with_layout_style(FlexDivStyle::row())
        .with_gap(8.0);
    assert_eq!(custom.layout_style().gap_col, CssValue::Dp(8.0));
    assert_eq!(custom.layout_style().width, FlexDivStyle::row().width);
}

// A themed container with background, corners and children.
#[test]
fn s02_surface_container_with_children() {
    let card = Md3Card::surface(iron_engine_ui::design::ColorRole::SurfaceContainerHigh)
        .with_style(
            md3_design::app_style::StyleOverride::NONE
                .radii(md3_design::tokens::CornerRadius4::all(8.0)),
        )
        .with_child(Md3Text::new("a"));
    assert_eq!(card.variant(), CardVariant::Filled);
    assert_eq!(iron_engine_ui::core::widget::Widget::children(&card).len(), 1);
    let theme = ThemeManager::default();
    assert_eq!(
        card.container_color(&theme),
        theme.scheme().surface_container_high
    );
}

mod rebuild {
    use iron_engine_ui::core::interaction::{InteractionManager, WidgetHitBox};
    use iron_engine_ui::core::widget::RenderOutput;
    use iron_engine_ui::js::events::{DomEvent, DomEventKind};
    use iron_engine_ui::layout::LayoutEngine;
    use iron_engine_ui::prelude::gpu::*;
    use iron_engine_ui::prelude::*;
    use std::collections::HashMap;

    #[derive(Default)]
    pub struct Frame {
        engine: LayoutEngine,
        p: Vec<GpuPrimitiveInstance>,
        text: Vec<TextDrawCommand>,
        op: Vec<GpuPrimitiveInstance>,
        ot: Vec<TextDrawCommand>,
        pub scene: Vec<iron_engine_ui::render::PaintCommand>,
        pub hits: Vec<WidgetHitBox>,
        pub boxes: HashMap<WidgetId, LayoutRect>,
    }
    impl Frame {
        pub fn texts(&self) -> Vec<String> {
            self.text.iter().map(|t| t.text.to_string()).collect()
        }
        pub fn scene_has_texture_generation(&self, g: Option<u64>) -> bool {
            fn walk(c: &[iron_engine_ui::render::PaintCommand], g: Option<u64>) -> bool {
                c.iter().any(|c| match c {
                    iron_engine_ui::render::PaintCommand::ExternalTexture {
                        generation, ..
                    } => Some(*generation) == g,
                    iron_engine_ui::render::PaintCommand::Transform { commands, .. } => {
                        walk(commands, g)
                    }
                    _ => false,
                })
            }
            walk(&self.scene, g)
        }
        pub fn overlay_texts(&self) -> Vec<String> {
            self.ot.iter().map(|t| t.text.to_string()).collect()
        }
        pub fn draw(&mut self, root: &mut Box<dyn Widget>) {
            self.scene.clear();
            let mut out = RenderOutput::new(
                &mut self.p,
                &mut self.text,
                &mut self.op,
                &mut self.ot,
                &mut self.hits,
                &mut self.boxes,
            );
            out.scene = Some(&mut self.scene);
            render_widget_tree(
                root,
                &mut self.engine,
                &CssContext::new(400.0, 300.0),
                &ThemeManager::default(),
                400.0,
                300.0,
                &mut out,
            );
        }
        pub fn key(&self, root: &mut Box<dyn Widget>, m: &mut InteractionManager, key_code: u32) {
            m.dispatch_keyboard_event(
                &DomEvent::new(DomEventKind::KeyDown {
                    key_code,
                    ctrl: false,
                    shift: false,
                    alt: false,
                }),
                root,
                &self.hits,
                &self.boxes,
            );
        }
    }

    pub fn field(root: &dyn Widget) -> &Md3TextField {
        root.children()[0]
            .as_any()
            .downcast_ref::<Md3TextField>()
            .unwrap()
    }
}

fn keyed_form(value: &str) -> Box<dyn iron_engine_ui::core::widget::Widget> {
    use iron_engine_ui::prelude::*;
    keyed("form", || {
        Box::new(
            FlexContainer::col()
                .with_child(Md3TextField::new("Name").with_value(value.to_owned()))
                .with_child(Md3Button::new("Ok", ButtonVariant::Filled)),
        ) as Box<dyn Widget>
    })
}

// Rebuilding under the same key gives the same ids (all of them).
#[test]
fn s05_keyed_rebuild_keeps_ids() {
    use iron_engine_ui::prelude::*;
    let a = keyed_form("x");
    let b = keyed_form("y");
    let ids = |w: &dyn Widget| w.children().iter().map(|c| c.id()).collect::<Vec<_>>();
    assert_eq!(a.id(), b.id());
    assert_eq!(ids(a.as_ref()), ids(b.as_ref()));
    assert!(a.id().is_keyed());
    // Outside a scope the counter is used; another key gives other ids.
    assert!(!FlexContainer::col().id().is_keyed());
    let other = keyed("other", || FlexContainer::col().id());
    assert_ne!(other, a.id());
    assert_eq!(WidgetId::from_key("x"), WidgetId::from_key("x"));
    assert_ne!(WidgetId::from_key("x"), WidgetId::from_key("y"));
}

// A text field recreated per keystroke keeps focus and caret.
#[test]
fn s12_rebuilt_field_keeps_focus_and_caret() {
    use iron_engine_ui::core::interaction::InteractionManager;
    let mut root = keyed_form("abcd");
    let mut f = rebuild::Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    f.key(&mut root, &mut m, 9); // Tab focuses the field
    let field_id = rebuild::field(root.as_ref()).id;
    assert_eq!(m.focused_widget, Some(field_id));
    f.key(&mut root, &mut m, 37); // Left: caret 4 -> 3
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    assert_eq!(rebuild::field(root.as_ref()).cursor_pos(), 3);

    // The app rebuilds the screen (new instances, same key).
    root = keyed_form("abcd");
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    let rebuilt = rebuild::field(root.as_ref());
    assert_eq!(rebuilt.id, field_id);
    assert_eq!(m.focused_widget, Some(field_id));
    assert!(rebuilt.is_focused());
    assert_eq!(rebuilt.cursor_pos(), 3);
}

// The app rebuilds between the keystroke and the next paint (the
// rebuild runs in layout); the recreated field must take the caret after the
// typed letter, not the one from the last paint (text came out reversed).
#[test]
fn imm29_typing_with_a_rebuild_per_keystroke_keeps_the_order() {
    use iron_engine_ui::core::interaction::InteractionManager;
    use iron_engine_ui::js::events::{DomEvent, DomEventKind};
    let mut root = keyed_form("");
    let mut f = rebuild::Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    f.key(&mut root, &mut m, 9); // Tab focuses the field
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    let mut typed = String::new();
    for letter in ["p", "r", "a", "i", "a"] {
        m.dispatch_keyboard_event(
            &DomEvent::new(DomEventKind::TextInput(letter.to_owned())),
            &mut root,
            &f.hits,
            &f.boxes,
        );
        typed = rebuild::field(root.as_ref()).value().to_owned();
        // The app gets on_change and rebuilds with that value before painting.
        root = keyed_form(&typed);
        f.draw(&mut root);
        m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    }
    assert_eq!(typed, "praia");
    assert_eq!(rebuild::field(root.as_ref()).cursor_pos(), 5);
}

// Binding a Signal edits the value in place: no rebuild, caret stays.
#[test]
fn s12_signal_binding_avoids_rebuild() {
    use iron_engine_ui::core::interaction::InteractionManager;
    use iron_engine_ui::prelude::*;
    let text = Signal::new(String::from("ab"));
    let mut root: Box<dyn Widget> =
        Box::new(FlexContainer::col().with_child(Md3TextField::new("Name").with_value(text)));
    let mut f = rebuild::Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    f.key(&mut root, &mut m, 9);
    let id = rebuild::field(root.as_ref()).id;
    f.key(&mut root, &mut m, 37); // caret 2 -> 1
    text.set(String::from("abc")); // external change of the model
    f.draw(&mut root);
    let field = rebuild::field(root.as_ref());
    assert_eq!(field.id, id);
    assert_eq!(field.value(), "abc");
    assert_eq!(field.cursor_pos(), 1);
    assert!(field.is_focused());
}

// Alignment types come from the facade, no direct layout-engine dependency.
#[test]
fn s11_css_reexports_alignment_types() {
    use iron_engine_ui::css::{AlignItems, FlexWrap, JustifyContent};
    let mut style = FlexDivStyle::row();
    style.align_items = Some(AlignItems::Center);
    style.justify_content = Some(JustifyContent::SpaceBetween);
    let _wrap = FlexWrap::Wrap;
    assert_eq!(style.align_items, Some(AlignItems::Center));
}

// Public text measurement and ellipsis applied by layout in a narrow row.
#[test]
fn s10_measure_and_ellipsis_in_layout() {
    use iron_engine_ui::prelude::*;
    use iron_engine_ui::text::layout::TextLayout;
    let short = TextLayout::measure_size("abc", 14);
    let long = TextLayout::measure_size("abcabcabc", 14);
    assert!(short > 0.0 && long > short * 2.0);
    let style = iron_engine_ui::core::metrics::UiMetrics::default()
        .type_style(iron_engine_ui::core::metrics::TypeRole::BodyMedium);
    assert!(TextLayout::measure("abc", &style) > 0.0);

    let label =
        Md3Text::new("A very long video file name.mp4").with_overflow(TextOverflow::Ellipsis);
    let id = label.id();
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::new(FlexDivStyle::row().with_width(CssValue::Dp(120.0))).with_child(label),
    );
    let mut f = rebuild::Frame::default();
    f.draw(&mut root);
    let rect = f.boxes[&id];
    assert!(rect.width <= 120.0, "text box overflowed: {}", rect.width);
    assert!(f.texts().iter().any(|t| t.ends_with('…')));
}

// The modal reports its own dismissal and fits its height to the content.
#[test]
fn s06_modal_dismiss_reason_and_fitted_height() {
    use iron_engine_ui::core::interaction::InteractionManager;
    use iron_engine_ui::prelude::*;
    use iron_engine_ui::widgets::{Md3Modal, ModalController, ModalDismissReason};
    use std::{cell::RefCell, rc::Rc};
    let state = ModalController::new();
    let reasons = Rc::new(RefCell::new(Vec::new()));
    let seen = reasons.clone();
    let modal = Md3Modal::new(
        FlexContainer::col().with_child(Md3Button::new("Open", ButtonVariant::Filled)),
        FlexContainer::col().with_child(Md3Text::new("Short")),
        state.clone(),
    )
    .with_height_range(48.0, 250.0)
    .with_on_dismiss(move |r| seen.borrow_mut().push(r));
    let mut root: Box<dyn Widget> = Box::new(modal);
    let mut f = rebuild::Frame::default();
    let mut m = InteractionManager::new();
    state.open();
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    let modal = root.as_any().downcast_ref::<Md3Modal>().unwrap();
    let h = modal.dialog_height();
    assert!((48.0..120.0).contains(&h), "height not fitted: {h}");
    f.key(&mut root, &mut m, 27);
    assert!(!state.is_open());
    assert_eq!(*reasons.borrow(), vec![ModalDismissReason::Escape]);
    // Closing through the controller is not a dismissal.
    state.open();
    f.draw(&mut root);
    state.close();
    assert_eq!(reasons.borrow().len(), 1);
}

// Icon button tooltip, shown on keyboard focus too, with a shortcut.
#[test]
fn s07_icon_button_tooltip_on_focus() {
    use iron_engine_ui::core::interaction::InteractionManager;
    use iron_engine_ui::prelude::*;
    use iron_engine_ui::widgets::Md3IconButton;
    let button = Md3IconButton::new("", "Play").with_tooltip_shortcut("Play", "Space");
    assert_eq!(button.tooltip_text(), Some("Play (Space)"));
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(button));
    let mut f = rebuild::Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    assert!(!f.overlay_texts().iter().any(|t| t.contains("Play")));
    f.key(&mut root, &mut m, 9);
    f.draw(&mut root);
    assert!(
        f.overlay_texts().iter().any(|t| t == "Play (Space)"),
        "{:?}",
        f.overlay_texts()
    );
}

// An app texture rewritten in place (video) wakes and repaints the image
// once per new generation, and costs nothing while it does not change.
#[test]
fn s04_texture_image_repaints_on_new_generation() {
    use iron_engine_ui::prelude::*;
    use iron_engine_ui::render::TextureHandle;
    use iron_engine_ui::widgets::{ImageSource, Md3Image};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let texture = TextureHandle::create(2, 2, vec![255; 16]).unwrap();
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::col()
            .with_child(Md3Image::new(ImageSource::Texture(texture)).with_size(20.0, 20.0)),
    );
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    root.set_wakeup_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    let mut f = rebuild::Frame::default();
    f.draw(&mut root);
    root.tick(0.0);
    f.draw(&mut root);
    assert!(root.tick_idle(), "idle while the texture does not change");
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    texture.write(|px| px.fill(7)).unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "the update wakes the host");
    assert!(!root.tick_idle());
    assert!(root.tick(0.016));
    f.draw(&mut root);
    let generation = texture.generation();
    assert!(f.scene_has_texture_generation(generation));
    assert!(!root.tick(0.016));
    assert!(root.tick_idle(), "one repaint per generation");
    texture.release();
}

// The window scale factor reaches layout (CssContext) and paint
// (frame_scale_factor), and Canvas2D::for_frame rasters at it.
#[test]
fn s09_scale_factor_reaches_widgets_and_canvas() {
    use iron_engine_ui::core::widget::RenderOutput;
    use iron_engine_ui::css::values::frame_scale_factor;
    use iron_engine_ui::layout::LayoutEngine;
    use iron_engine_ui::prelude::*;
    use iron_engine_ui::render::Canvas2D;
    let ctx = CssContext::new(200.0, 100.0).with_scale_factor(2.5);
    assert_eq!(ctx.scale_factor, 2.5);
    assert_eq!(CssContext::new(1.0, 1.0).scale_factor, 1.0);
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col());
    let (mut p, mut t, mut op, mut ot, mut h, mut b) = Default::default();
    render_widget_tree(
        &mut root,
        &mut LayoutEngine::default(),
        &ctx,
        &ThemeManager::default(),
        200.0,
        100.0,
        &mut RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut h, &mut b),
    );
    assert_eq!(frame_scale_factor(), 2.5);
    assert_eq!(Canvas2D::for_frame(10.0, 4.0).size_px(), (25, 10));
}

// request_attention behind the platform trait (Unsupported off Windows)
// and native dialogs parented to the main window by default.
#[test]
fn s13_request_attention_and_dialog_owner() {
    use iron_engine_ui::core::conductor::{HeadlessHost, MainContext};
    use iron_engine_ui::platform::{self, NativeWindowQueries};
    use iron_engine_ui::services::FileDialogOptions;
    let stub = platform::stubs::UnsupportedPlatform::new("teste");
    assert!(stub.request_attention(42).unwrap_err().is_unsupported());
    let mut headless = HeadlessHost::new();
    assert!(!headless.request_attention());
    assert_eq!(headless.main_window_handle(), None);
    #[cfg(target_os = "windows")]
    assert!(platform::shared().window.request_attention(0).is_err());

    platform::set_main_window(Some(1234));
    assert_eq!(FileDialogOptions::new("Open").effective_owner(), Some(1234));
    let explicit = FileDialogOptions::new("Open").with_owner_handle(Some(77));
    assert_eq!(explicit.effective_owner(), Some(77));
    platform::set_main_window(None);
    assert_eq!(FileDialogOptions::new("Open").effective_owner(), None);
}

// A child that paints an external texture shows in fullscreen, also
// when the app rebuilds the view around the same (already active) controller.
#[test]
fn imm25_fullscreen_shows_external_texture_after_rebuild() {
    use iron_engine_ui::core::widget::RenderOutput;
    use iron_engine_ui::layout::LayoutEngine;
    use iron_engine_ui::prelude::*;
    use iron_engine_ui::render::{PaintCommand, TextureHandle};
    use iron_engine_ui::widgets::{FullscreenController, FullscreenView, ImageSource, Md3Image};

    /// Opacity of the first external texture in the final scene (the product
    /// of every enclosing `Transform`), with its rectangle.
    fn texture_in(commands: &[PaintCommand], opacity: f32) -> Option<(f32, LayoutRect)> {
        commands.iter().find_map(|c| match c {
            PaintCommand::ExternalTexture { rect, .. } => Some((opacity, *rect)),
            PaintCommand::Transform {
                commands,
                opacity: o,
                ..
            } => texture_in(commands, opacity * o),
            _ => None,
        })
    }

    let texture = TextureHandle::create(16, 9, vec![255; 16 * 9 * 4]).unwrap();
    let controller = FullscreenController::new();
    let build = || -> Box<dyn Widget> {
        Box::new(
            FlexContainer::new(
                FlexDivStyle::col()
                    .with_width(CssValue::Dp(200.0))
                    .with_height(CssValue::Dp(120.0)),
            )
            .with_child(FullscreenView::new(
                Md3Image::new(ImageSource::Texture(texture)).with_size(160.0, 90.0),
                controller.clone(),
            )),
        )
    };
    controller.enter();
    let mut root = build();
    root.tick(0.016);
    // The app rebuilds the tree: a new view, the same active controller.
    let mut root2 = build();
    for root in [&mut root, &mut root2] {
        let (mut p, mut t, mut op, mut ot) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut hits, mut boxes) = (Vec::new(), std::collections::HashMap::new());
        let (mut scene, mut overlay) = (Vec::new(), Vec::new());
        let mut out = RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut hits, &mut boxes);
        out.scene = Some(&mut scene);
        out.overlay_scene = Some(&mut overlay);
        render_widget_tree(
            root,
            &mut LayoutEngine::new(),
            &CssContext::new(400.0, 300.0),
            &ThemeManager::default(),
            400.0,
            300.0,
            &mut out,
        );
        scene.extend(overlay);
        let (opacity, rect) = texture_in(&scene, 1.0)
            .unwrap_or_else(|| panic!("texture in the final scene: {scene:?}"));
        assert_eq!(opacity, 1.0, "fully visible right after the rebuild");
        assert!(rect.width > 0.0 && rect.height > 0.0, "laid out: {rect:?}");
    }
    texture.release();
}

// The same on the real frame path of the host (paint cache, retained frames,
// overlay scene merged into the main one), as the editor runs it.
#[test]
fn imm25_fullscreen_texture_on_the_host_frame_path() {
    use iron_engine_ui::prelude::*;
    use iron_engine_ui::render::{PaintCommand, TextureHandle};
    #[cfg(target_arch = "wasm32")]
    use iron_engine_ui::time::Instant;
    use iron_engine_ui::widgets::{FullscreenController, FullscreenView, ImageSource, Md3Image};
    use std::time::Duration;
    #[cfg(not(target_arch = "wasm32"))]
    use std::time::Instant;

    fn texture_in(commands: &[PaintCommand], opacity: f32) -> Option<(f32, LayoutRect)> {
        commands.iter().find_map(|c| match c {
            PaintCommand::ExternalTexture { rect, .. } => Some((opacity, *rect)),
            PaintCommand::Transform {
                commands,
                opacity: o,
                ..
            } => texture_in(commands, opacity * o),
            _ => None,
        })
    }

    let texture = TextureHandle::create(16, 9, vec![255; 16 * 9 * 4]).unwrap();
    let controller = FullscreenController::new();
    let build = |controller: &FullscreenController| {
        FlexContainer::new(
            FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0)),
        )
        .with_child(
            FullscreenView::new(
                // The editor preview: fills its slot (grow, 100 % wide, no height).
                Md3Image::new(ImageSource::Texture(texture)).with_layout_style({
                    let mut s = FlexDivStyle::col().with_width(CssValue::Percent(100.0));
                    s.flex_grow = 1.0;
                    s.min_height = CssValue::Dp(0.0);
                    s
                }),
                controller.clone(),
            )
            .with_id(WidgetId::from_key("preview:tela-cheia"))
            .with_animated_reveal(false),
        )
    };
    let mut app = WinitApp::new("request handling", 600, 400).with_root(build(&controller));
    let mut now = Instant::now();
    assert!(app.build_main_scene(600, 400));
    controller.enter();
    for frame in 0..4 {
        // The editor rebuilds its tree around the same controller.
        app.set_root(build(&controller));
        now += Duration::from_millis(16);
        app.step_frame_with_now(now);
        assert!(app.build_main_scene(600, 400));
        let found = texture_in(app.scene_commands(), 1.0);
        let (opacity, rect) = found
            .unwrap_or_else(|| panic!("frame {frame}: no texture in {:#?}", app.scene_commands()));
        assert!(opacity > 0.99, "frame {frame}: opacity {opacity}");
        assert!(
            rect.height > 300.0,
            "frame {frame}: fills the window: {rect:?}"
        );
    }
    texture.release();
}

/// A field rebuilt on every `on_change` with
/// the value it reported, while the system keyboard composes (Android
/// preedit). The first letter came out twice ("ffilme").
fn keyed_form_reporting(
    value: &str,
    sink: std::rc::Rc<std::cell::RefCell<String>>,
) -> Box<dyn iron_engine_ui::core::widget::Widget> {
    use iron_engine_ui::prelude::*;
    keyed("form", || {
        Box::new(
            FlexContainer::col()
                .with_child(
                    Md3TextField::new("Name")
                        .with_value(value.to_owned())
                        .with_on_change(move |v| *sink.borrow_mut() = v.to_owned()),
                )
                .with_child(Md3Button::new("Ok", ButtonVariant::Filled)),
        ) as Box<dyn Widget>
    })
}

#[test]
fn imm_composing_with_a_rebuild_per_change_does_not_double_letters() {
    use iron_engine_ui::core::interaction::InteractionManager;
    use iron_engine_ui::js::events::{DomEvent, DomEventKind};
    let sink = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let mut root = keyed_form_reporting("", sink.clone());
    let mut f = rebuild::Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    f.key(&mut root, &mut m, 9);
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    let mut events: Vec<DomEventKind> = ["f", "fi", "fil", "film", "filme"]
        .iter()
        .map(|p| DomEventKind::ImePreedit((*p).to_owned(), Some((p.len(), p.len()))))
        .collect();
    events.push(DomEventKind::ImePreedit(String::new(), None));
    events.push(DomEventKind::TextInput("filme".to_owned()));
    for kind in events {
        m.dispatch_keyboard_event(&DomEvent::new(kind), &mut root, &f.hits, &f.boxes);
        // The app gets on_change and rebuilds with that value before painting.
        let value = sink.borrow().clone();
        root = keyed_form_reporting(&value, sink.clone());
        f.draw(&mut root);
        m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    }
    assert_eq!(rebuild::field(root.as_ref()).value(), "filme");
}

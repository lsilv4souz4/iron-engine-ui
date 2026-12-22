//! # Title bar
//!
//! `Md3TitleBar` is the main window's own title bar, drawn by the app in place
//! of the system one (`WinitApp::with_custom_title_bar(true)`). One row holds,
//! from the leading edge: an optional leading widget (app icon or menu
//! button), the title, a center slot (a search field, for example), trailing
//! actions and the window buttons.
//!
//! The title is a [`Prop`]: bind it to a signal and it changes in place.
//!
//! ## Window behaviour
//!
//! The empty area of the bar (anything that is not a button or another
//! interactive child, the title text included) moves the window:
//!
//! * pressing the primary button posts [`WindowRequest::StartDrag`];
//! * a second press within the double-click time posts
//!   [`WindowRequest::TitleBarDoubleClick`] instead. The host does what the
//!   system does there: on macOS it follows the "Double-click a window's
//!   title bar to" preference (zoom, minimize or nothing); elsewhere it
//!   maximizes or restores the window;
//! * the secondary button posts [`WindowRequest::ShowSystemMenu`] on Windows
//!   and Linux.
//!
//! The requests go to the queue of [`iron_engine_core::core::window_control`]; the
//! native host applies them. Window state (maximized, active, custom title
//! bar, leading inset) is read from [`window_chrome`] signals, so the
//! maximize button turns into "Restore" without rebuilding anything.
//!
//! ## Platforms
//!
//! * Windows, Linux and other desktops: minimize, maximize/restore and close
//!   buttons at the trailing edge, shown while the host reports a custom
//!   title bar. Under RTL the whole row mirrors, so on Windows the window
//!   buttons go to the left, as Windows itself does. The button symbols are
//!   drawn by the widget in the Windows caption style (a 10 dp box, 1 dp
//!   strokes on the physical pixel grid): a line, a plain square, two
//!   overlapping squares for restore, and an X.
//! * macOS: no own window buttons; the system draws its traffic lights over
//!   the leading edge, and the bar keeps [`WindowChrome::leading_inset`] free
//!   for them (72 dp when the host gives no value).
//! * Web, Android and iOS: a plain bar, with no window buttons and no window
//!   requests.
//!
//! ## Accessibility
//!
//! A `Toolbar` node named by `UiStrings::title_bar_label`. The window buttons
//! are named buttons (`minimize`, `maximize` or `restore`, `close`) in the tab
//! order, activated with Enter or Space. The inactive window dims the title to
//! `on_surface_variant`.
//!
//! [`window_chrome`]: iron_engine_core::core::window_control::window_chrome
//! [`WindowChrome::leading_inset`]: iron_engine_core::core::window_control::WindowChrome::leading_inset

use iron_engine_core::layout::engine::LayoutBoxes;

use iron_engine_core::layout::NodeId;
use md3_design::color::{Argb, DynamicScheme};
use md3_design::{ColorRole, TitleBarMetrics};

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained, RetainedContainer};
use iron_engine_core::core::graph::{DisposableSubscription, Signal};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::prop::Prop;
use iron_engine_core::core::reactive::WidgetWakeBinding;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    EventResponse, FlexContainer, TextDrawCommand, Widget, WidgetId,
};
use iron_engine_core::core::window_control::{
    request_window, set_maximize_button_rect, window_chrome, WindowRequest,
};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{frame_scale_factor, CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::time::{Duration, Instant};
use iron_platform::OsFamily;

use super::expressive_support::{is_activation_key, shape, state_layer, InteractionFlags};
use super::text::{Md3Text, TextOverflow};
use iron_controls::widget_kit::state_fade::{StateFade, StateMix};
use iron_controls::widget_kit::style::{OwnLook, StyleOverride, VariantMode};
use md3_design::app_style::{InteractionState, StyleSlot};

/// Built-in bar height, in dp. The bar itself reads the theme's `title_bar`
/// group, so another visual profile changes it.
pub const TITLE_BAR_HEIGHT: f32 = 40.0;
/// Built-in taller bar, for a bar that holds a search field or a tab row. The
/// bar itself reads the theme's `title_bar` group.
pub const TITLE_BAR_TALL_HEIGHT: f32 = 48.0;
/// Space kept for the macOS traffic lights when the host reports none, in dp.
pub const MACOS_TRAFFIC_LIGHTS_INSET: f32 = 72.0;
/// How far the back square of the restore glyph sits up and right, in dp.
const CAPTION_RESTORE_OFFSET: f32 = 2.0;
/// Two presses closer than this, in time and in dp, are a double click.
const DOUBLE_PRESS: Duration = Duration::from_millis(500);
const DOUBLE_PRESS_SLOP: f32 = 4.0;

/// What the bar shows and does on a platform family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Chrome {
    /// Own window buttons (Windows, Linux, other desktops).
    Buttons,
    /// System traffic lights at the leading edge (macOS).
    TrafficLights,
    /// No window to control (web, mobile).
    Plain,
}

impl Chrome {
    fn of(family: OsFamily) -> Self {
        match family {
            OsFamily::MacOs => Self::TrafficLights,
            OsFamily::Web | OsFamily::Android | OsFamily::Ios => Self::Plain,
            OsFamily::Windows | OsFamily::Linux | OsFamily::Other => Self::Buttons,
        }
    }
}

/// One window button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaptionKind {
    Minimize,
    Maximize,
    Close,
}

/// Title color role: dimmed while the window is inactive. Reads the thread's
/// window state; the bar re-applies it to the title when the state changes.
fn title_role() -> ColorRole {
    if window_chrome().active.get_untracked() {
        ColorRole::OnSurface
    } else {
        ColorRole::OnSurfaceVariant
    }
}

/// Subscriptions of a widget to window state signals: each change marks the
/// widget's own flags and wakes the host. Dropped with the widget.
#[derive(Default)]
struct ChromeWatch {
    subscriptions: Vec<DisposableSubscription>,
    bool_wakes: Vec<(Signal<bool>, WidgetWakeBinding)>,
    f32_wakes: Vec<(Signal<f32>, WidgetWakeBinding)>,
}

impl ChromeWatch {
    fn bool(&mut self, signal: Signal<bool>, flags: DirtyFlags, kinds: Dirty) {
        self.subscriptions
            .push(signal.subscribe_disposable(move || flags.mark(kinds)));
        self.bool_wakes.push((signal, WidgetWakeBinding::default()));
    }

    fn f32(&mut self, signal: Signal<f32>, flags: DirtyFlags, kinds: Dirty) {
        self.subscriptions
            .push(signal.subscribe_disposable(move || flags.mark(kinds)));
        self.f32_wakes.push((signal, WidgetWakeBinding::default()));
    }

    fn set_wake(&mut self, wake: &std::sync::Arc<dyn Fn() + Send + Sync>) {
        for (signal, binding) in &mut self.bool_wakes {
            binding.bind(signal, wake.clone());
        }
        for (signal, binding) in &mut self.f32_wakes {
            binding.bind(signal, wake.clone());
        }
    }
}

/// A window button: minimize, maximize/restore or close. Present on the
/// platforms with own buttons; zero-sized and inert while the host draws the
/// system title bar.
struct CaptionButton {
    id: WidgetId,
    kind: CaptionKind,
    /// Height asked by the bar; `None` follows the theme's bar height.
    height: Option<f32>,
    metrics: UiMetrics,
    visible: bool,
    flags: InteractionFlags,
    strings: &'static UiStrings,
    /// Per-instance changes over the theme's `ToolbarItem` slot.
    style: StyleOverride,
    /// Style of the current interaction state, and the change between states.
    fade: StateFade,
    retained: Retained,
    watch: ChromeWatch,
}

impl std::fmt::Debug for CaptionButton {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaptionButton")
            .field("kind", &self.kind)
            .field("visible", &self.visible)
            .finish_non_exhaustive()
    }
}

impl CaptionButton {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(kind: CaptionKind, height: Option<f32>) -> Self {
        let retained = Retained::new();
        let chrome = window_chrome();
        let mut watch = ChromeWatch::default();
        watch.bool(chrome.active, retained.handle(), Dirty::PAINT | Dirty::TEXT);
        watch.bool(
            chrome.custom_title_bar,
            retained.handle(),
            Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT,
        );
        if kind == CaptionKind::Maximize {
            watch.bool(
                chrome.maximized,
                retained.handle(),
                Dirty::PAINT | Dirty::TEXT,
            );
            watch.bool(chrome.maximize_hovered, retained.handle(), Dirty::PAINT);
        }
        Self {
            id: WidgetId::next(),
            kind,
            height,
            metrics: UiMetrics::default(),
            visible: chrome.custom_title_bar.get_untracked(),
            flags: InteractionFlags::default(),
            strings: UiStrings::of(Locale::default()),
            style: StyleOverride::NONE,
            fade: StateFade::default(),
            retained,
            watch,
        }
    }

    /// The theme's group for the bar and its window buttons.
    fn bar(&self) -> TitleBarMetrics {
        self.metrics.components().title_bar
    }

    /// The interaction state the style follows.
    fn interaction_state(&self) -> InteractionState {
        let mut flags = self.flags;
        flags.hovered = self.hovered();
        flags.interaction(false, InteractionState::REST)
    }

    /// What the button paints in a box `height` dp tall: its own fill and
    /// icon color, with the theme's `ToolbarItem` slot, the instance style
    /// and the state style on top.
    fn look(&self, theme: &ThemeManager, height: f32) -> (OwnLook, StateMix) {
        let (fill, content) = self.colors(theme.scheme());
        let slot = StyleSlot::ToolbarItem;
        let mix = self.fade.mix(theme, slot, &self.style, height, || {
            self.interaction_state()
        });
        let own = OwnLook {
            fill,
            border: None,
            elevation: md3_design::tokens::Elevation::Level0,
            radii: [0.0; 4],
            content,
        };
        // The close button lit in the error color keeps that fill.
        let mode = VariantMode::of(false, fill.a() > 0);
        (
            own.styled(theme, slot, &self.style, mode, height, &mix),
            mix,
        )
    }

    fn label(&self) -> &'static str {
        match self.kind {
            CaptionKind::Minimize => self.strings.minimize,
            CaptionKind::Maximize if window_chrome().maximized.get_untracked() => {
                self.strings.restore
            }
            CaptionKind::Maximize => self.strings.maximize,
            CaptionKind::Close => self.strings.close,
        }
    }

    fn request(&self) -> WindowRequest {
        match self.kind {
            CaptionKind::Minimize => WindowRequest::Minimize,
            CaptionKind::Maximize => WindowRequest::ToggleMaximize,
            CaptionKind::Close => WindowRequest::Close,
        }
    }

    fn hovered(&self) -> bool {
        self.flags.hovered
            || (self.kind == CaptionKind::Maximize
                && window_chrome().maximize_hovered.get_untracked())
    }

    /// Container fill and icon color.
    fn colors(&self, s: &DynamicScheme) -> (Argb, Argb) {
        let lit = self.hovered() || self.flags.pressed;
        if self.kind == CaptionKind::Close && lit {
            return (s.error, s.on_error);
        }
        let content = if window_chrome().active.get_untracked() {
            s.on_surface
        } else {
            s.on_surface_variant
        };
        (Argb::TRANSPARENT, content)
    }

    fn state_opacity(&self, levels: &md3_design::tokens::StateLayerOpacity) -> f32 {
        if self.kind == CaptionKind::Close && (self.hovered() || self.flags.pressed) {
            return 0.0;
        }
        let mut flags = self.flags;
        flags.hovered = self.hovered();
        flags.opacity_with(false, levels)
    }

    fn glyph(&self) -> CaptionGlyph {
        match self.kind {
            CaptionKind::Minimize => CaptionGlyph::Minimize,
            CaptionKind::Maximize if window_chrome().maximized.get_untracked() => {
                CaptionGlyph::Restore
            }
            CaptionKind::Maximize => CaptionGlyph::Maximize,
            CaptionKind::Close => CaptionGlyph::Close,
        }
    }
}

/// The drawn symbol of a window button, in the Windows caption style: thin
/// strokes in a 10 dp box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaptionGlyph {
    /// A horizontal line.
    Minimize,
    /// A plain square.
    Maximize,
    /// Two overlapping squares: the front one at the bottom left, the top and
    /// right edges of the back one peeking out.
    Restore,
    /// An X.
    Close,
}

/// Glyph box side and stroke width, in physical pixels at `scale`, and the
/// box's top-left corner centered in `rect` (logical dp) on the pixel grid.
fn glyph_grid(rect: LayoutRect, scale: f32, bar: TitleBarMetrics) -> (f32, f32, f32, f32) {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let side = (bar.caption_glyph * scale).round().max(4.0);
    let stroke = (bar.caption_stroke * scale).round().max(1.0);
    let x = ((rect.x + rect.width * 0.5) * scale - side * 0.5).round();
    let y = ((rect.y + rect.height * 0.5) * scale - side * 0.5).round();
    (x, y, side, stroke)
}

/// The straight-edged glyphs as filled rectangles in logical dp. Every edge
/// falls on a physical pixel boundary of `scale` and the stroke is a whole
/// number of pixels, so they stay crisp at 100, 150 and 200 %. The close
/// glyph is diagonal and comes from [`close_glyph_path`] instead.
fn caption_glyph_rects(
    glyph: CaptionGlyph,
    rect: LayoutRect,
    scale: f32,
    bar: TitleBarMetrics,
) -> Vec<LayoutRect> {
    let (x, y, side, stroke) = glyph_grid(rect, scale, bar);
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    // Physical pixels to a logical rectangle.
    let px = |x: f32, y: f32, w: f32, h: f32| {
        LayoutRect::new(x / scale, y / scale, w / scale, h / scale)
    };
    // The four edges of a square outline.
    let outline = |x: f32, y: f32, side: f32| {
        [
            px(x, y, side, stroke),
            px(x, y + side - stroke, side, stroke),
            px(x, y + stroke, stroke, side - 2.0 * stroke),
            px(x + side - stroke, y + stroke, stroke, side - 2.0 * stroke),
        ]
    };
    match glyph {
        CaptionGlyph::Minimize => {
            let middle = y + ((side - stroke) * 0.5).round();
            vec![px(x, middle, side, stroke)]
        }
        CaptionGlyph::Maximize => outline(x, y, side).to_vec(),
        CaptionGlyph::Restore => {
            let offset = (CAPTION_RESTORE_OFFSET * scale).round().max(stroke + 1.0);
            let front = side - offset;
            let mut rects = outline(x, y + offset, front).to_vec();
            // Back square: its top edge and its right edge, above and to the
            // right of the front one.
            rects.push(px(x + offset, y, side - offset, stroke));
            rects.push(px(x + side - stroke, y + stroke, stroke, front - stroke));
            rects
        }
        CaptionGlyph::Close => Vec::new(),
    }
}

/// Side, in dp, of the box the close glyph path is drawn in (1 path unit = 1 dp).
const CLOSE_PATH_BOX: u32 = 24;

/// The close glyph: an X as one outline (two bars of the caption stroke
/// width across the glyph box), in a [`CLOSE_PATH_BOX`] dp box whose top-left
/// corner is returned with it. Same box and stroke as the other glyphs.
fn close_glyph_path(rect: LayoutRect, scale: f32, bar: TitleBarMetrics) -> (String, f32, f32) {
    use std::fmt::Write as _;
    let (x, y, side, stroke) = glyph_grid(rect, scale, bar);
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let half_box = CLOSE_PATH_BOX as f32 * 0.5;
    // Box center in dp, and the X in path units (dp) around the path box center.
    let (cx, cy) = ((x + side * 0.5) / scale, (y + side * 0.5) / scale);
    let reach = side * 0.5 / scale;
    let half = stroke * 0.5 / scale;
    let d = half * std::f32::consts::FRAC_1_SQRT_2;
    // Arm tip centers sit so that the square ends stay inside the box.
    let tip = reach - d;
    let inner = half * std::f32::consts::SQRT_2;
    let c = half_box;
    let points = [
        (c + inner, c),
        (c + tip + d, c + tip - d),
        (c + tip - d, c + tip + d),
        (c, c + inner),
        (c - tip + d, c + tip + d),
        (c - tip - d, c + tip - d),
        (c - inner, c),
        (c - tip - d, c - tip + d),
        (c - tip + d, c - tip - d),
        (c, c - inner),
        (c + tip - d, c - tip - d),
        (c + tip + d, c - tip + d),
    ];
    let mut path = String::with_capacity(160);
    for (i, (px, py)) in points.iter().enumerate() {
        let _ = write!(path, "{}{px:.3} {py:.3}", if i == 0 { 'M' } else { 'L' });
    }
    path.push('Z');
    (path, cx - half_box, cy - half_box)
}

impl Drop for CaptionButton {
    fn drop(&mut self) {
        if self.kind == CaptionKind::Maximize {
            set_maximize_button_rect(self.id, None);
        }
    }
}

impl Widget for CaptionButton {
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.watch.set_wake(&wake);
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.strings = ctx.strings();
        self.metrics = ctx.ui_metrics;
        self.visible = window_chrome().custom_title_bar.get_untracked();
        if !self.visible {
            self.flags = InteractionFlags::default();
        }
        let state = self.interaction_state();
        if self
            .fade
            .sync(StyleSlot::ToolbarItem, &self.style, ctx, || state)
        {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        if let Some(reduced) = engine.reduced_motion {
            self.fade.set_reduced_motion(reduced);
        }
        let bar = self.bar();
        let width = if self.visible { bar.caption_width } else { 0.0 };
        let mut style = FlexDivStyle::center()
            .with_width(CssValue::Dp(width))
            .with_height(CssValue::Dp(self.height.unwrap_or(bar.height)));
        style.min_width = CssValue::Dp(width);
        style.flex_shrink = 0.0;
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn update_layout_boxes(&mut self, box_map: &LayoutBoxes) {
        if self.kind == CaptionKind::Maximize {
            let rect = box_map.get(&self.id).copied().filter(|_| self.visible);
            set_maximize_button_rect(self.id, rect);
        }
    }

    fn is_hit_testable(&self) -> bool {
        self.visible
    }

    fn is_focusable(&self) -> bool {
        self.visible
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if !self.visible {
            return;
        }
        let (look, mix) = self.look(theme, rect.height);
        let content = look.content;
        let (border, border_width) = look.border.unwrap_or((Argb::TRANSPARENT, 0.0));
        let mut primitive = shape(rect, clip, look.radii, look.fill, border, border_width);
        if look.elevation != md3_design::tokens::Elevation::Level0 {
            primitive = primitive.with_elevation(look.elevation);
        }
        primitive.state_color = state_layer(
            mix.layer_color(content),
            mix.layer_opacity(self.state_opacity(&theme.state_layers())),
        );
        instances.push(primitive);
        let glyph_clip = clip.intersect(rect);
        for bar in caption_glyph_rects(self.glyph(), rect, frame_scale_factor(), self.bar()) {
            instances.push(shape(
                bar,
                glyph_clip,
                [0.0; 4],
                content,
                Argb::TRANSPARENT,
                0.0,
            ));
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if !self.visible || self.glyph() != CaptionGlyph::Close {
            return;
        }
        let content = self.look(theme, rect.height).0.content;
        let (path, x, y) = close_glyph_path(rect, frame_scale_factor(), self.bar());
        out.push(TextDrawCommand::vector_path(
            path,
            x,
            y,
            CLOSE_PATH_BOX,
            content.to_linear_f32_rgba(),
            clip.intersect(rect).to_array(),
        ));
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if !self.visible {
            return EventResponse::Ignored;
        }
        if let Some(response) = self.flags.handle(event, rect, false) {
            if response != EventResponse::Ignored {
                self.retained.mark(Dirty::PAINT | Dirty::TEXT);
            }
            return response;
        }
        let inside = rect.contains_point(event.client_x, event.client_y);
        match event.kind {
            DomEventKind::PointerUp { .. } if self.flags.pressed => {
                self.flags.pressed = false;
                self.retained.mark(Dirty::PAINT | Dirty::TEXT);
                EventResponse::Consumed
            }
            DomEventKind::Click if inside => {
                request_window(self.request());
                EventResponse::Consumed
            }
            _ if is_activation_key(event) => {
                request_window(self.request());
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.fade.set_reduced_motion(reduced);
    }

    fn tick(&mut self, dt: f32) -> bool {
        let live = self.fade.is_styled().then(|| self.interaction_state());
        let fading = self.fade.tick(|| live.unwrap_or_default(), dt);
        if fading {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        fading
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        if !self.visible {
            return None;
        }
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Button, rect)
                .with_label(self.label())
                .with_focusable(true)
                .with_focused(self.flags.focused),
        )
    }
}

/// The app's own window title bar: leading widget, title, center slot,
/// trailing actions and window buttons.
///
/// ```ignore
/// let bar = Md3TitleBar::new("My App")
///     .with_leading(Md3IconButton::new("menu", "Menu"))
///     .with_center(Md3SearchBar::new("Search"))
///     .with_trailing(Md3IconButton::new("settings", "Settings"));
/// ```
pub struct Md3TitleBar {
    id: WidgetId,
    title: Prop<String>,
    leading: Option<Box<dyn Widget>>,
    center: Option<Box<dyn Widget>>,
    trailing: Vec<Box<dyn Widget>>,
    /// Height set with `with_height`; `None` follows the theme.
    height: Option<f32>,
    metrics: UiMetrics,
    family: OsFamily,
    rtl: bool,
    strings: &'static UiStrings,
    last_press: Option<(Instant, f32, f32)>,
    assembled: bool,
    /// Index of the title text among `children`.
    title_index: usize,
    children: Vec<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    /// Per-instance changes over the theme's `ToolbarItem` slot for the
    /// window buttons.
    style: StyleOverride,
    retained: RetainedContainer,
    watch: ChromeWatch,
}

impl std::fmt::Debug for Md3TitleBar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3TitleBar")
            .field("title", &self.title)
            .field("height", &self.height())
            .field("family", &self.family)
            .finish_non_exhaustive()
    }
}

impl Md3TitleBar {
    /// Creates a title bar with a title (fixed text or a signal), for the
    /// platform the app was built for.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(title: impl Into<Prop<String>>) -> Self {
        let retained = RetainedContainer::new();
        let chrome = window_chrome();
        let mut watch = ChromeWatch::default();
        watch.bool(chrome.custom_title_bar, retained.handle(), Dirty::LAYOUT);
        watch.f32(chrome.leading_inset, retained.handle(), Dirty::LAYOUT);
        watch.bool(chrome.active, retained.handle(), Dirty::LAYOUT);
        Self {
            id: WidgetId::next(),
            title: title.into(),
            leading: None,
            center: None,
            trailing: Vec::new(),
            height: None,
            metrics: UiMetrics::default(),
            family: iron_platform_detect::detect_family(),
            rtl: false,
            strings: UiStrings::of(Locale::default()),
            last_press: None,
            assembled: false,
            title_index: 0,
            children: Vec::new(),
            child_node_ids: Vec::new(),
            style: StyleOverride::NONE,
            retained,
            watch,
        }
    }

    with_id_builder!();

    /// Explicit changes over the theme's `ToolbarItem` slot for the window
    /// buttons of this bar.
    pub fn item_style(&self) -> &StyleOverride {
        &self.style
    }

    /// Per-instance style of the window buttons: what it sets replaces the
    /// theme's value for this bar only; the rest follows the theme.
    #[must_use]
    pub fn with_item_style(mut self, style: StyleOverride) -> Self {
        self.set_item_style(style);
        self
    }

    /// Changes the per-instance style of the window buttons and repaints
    /// them, only if it changed.
    pub fn set_item_style(&mut self, style: StyleOverride) {
        if self.style == style {
            return;
        }
        for child in &mut self.children {
            if let Some(button) = child.as_any_mut().downcast_mut::<CaptionButton>() {
                button.style = style;
                button
                    .retained
                    .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
            }
        }
        self.style = style;
    }

    /// Leading widget: the app icon or a menu button.
    pub fn with_leading(mut self, widget: impl Widget + 'static) -> Self {
        self.leading = Some(Box::new(widget));
        self
    }

    /// Widget centered in the free space of the bar (a search field, tabs).
    pub fn with_center(mut self, widget: impl Widget + 'static) -> Self {
        self.center = Some(Box::new(widget));
        self
    }

    /// Adds a trailing action, before the window buttons. Call it once per action.
    pub fn with_trailing(mut self, widget: impl Widget + 'static) -> Self {
        self.trailing.push(Box::new(widget));
        self
    }

    /// Bar height in dp, for a bar that needs a fixed one: the built-in
    /// taller height ([`TITLE_BAR_TALL_HEIGHT`]) suits a bar with a search
    /// field. Clamped to 32..=64. Without it the bar follows the theme's
    /// `title_bar` group.
    pub fn with_height(mut self, height: f32) -> Self {
        self.height = height.is_finite().then(|| height.clamp(32.0, 64.0));
        self
    }

    /// Lays the bar out for another platform family (tests, previews). By
    /// default it is the family the app was built for.
    pub fn with_platform(mut self, family: OsFamily) -> Self {
        self.family = family;
        self
    }

    /// Bar height in dp: the one set with `with_height`, else the theme's
    /// (as of the last layout).
    pub fn height(&self) -> f32 {
        self.height.unwrap_or(self.bar().height)
    }

    fn bar(&self) -> TitleBarMetrics {
        self.metrics.components().title_bar
    }

    /// Platform family the bar is laid out for.
    pub fn platform(&self) -> OsFamily {
        self.family
    }

    fn chrome(&self) -> Chrome {
        Chrome::of(self.family)
    }

    /// Points the title at the role of the window's current state.
    fn sync_title_color(&mut self) {
        let role = title_role();
        if let Some(title) = self
            .children
            .get_mut(self.title_index)
            .and_then(|c| c.as_any_mut().downcast_mut::<Md3Text>())
        {
            if title.color_role() != Some(role) {
                title.set_color_role(Some(role));
            }
            let margin = CssValue::Dp(self.metrics.components().title_bar.title_margin);
            title.style.margin_left = margin.clone();
            title.style.margin_right = margin;
        }
    }

    /// Mounts the regions once, in the first layout pass.
    fn assemble(&mut self) {
        if self.assembled {
            return;
        }
        self.assembled = true;
        let mut children: Vec<Box<dyn Widget>> = Vec::new();
        if let Some(leading) = self.leading.take() {
            children.push(leading);
        }
        self.title_index = children.len();
        let mut title = Md3Text::new(self.title.clone())
            .with_role(TypeRole::TitleSmall)
            .with_overflow(TextOverflow::Ellipsis)
            .with_color_role(title_role());
        title.style.flex_shrink = 1.0;
        title.style.min_width = CssValue::Dp(0.0);
        if let Some(flags) = title.dirty_flags().cloned() {
            self.watch
                .bool(window_chrome().active, flags, Dirty::PAINT | Dirty::TEXT);
        }
        children.push(Box::new(title));
        // The free space: centers the slot and pushes the rest to the end.
        let mut center = FlexContainer::new(
            FlexDivStyle::row()
                .with_flex_grow(1.0)
                .with_justify_content(iron_engine_core::layout::JustifyContent::Center)
                .with_align_items(iron_engine_core::layout::AlignItems::Center),
        );
        center.style.min_width = CssValue::Dp(0.0);
        center.style.flex_shrink = 1.0;
        if let Some(slot) = self.center.take() {
            center.add_child_box(slot);
        }
        children.push(Box::new(center));
        children.append(&mut self.trailing);
        if self.chrome() == Chrome::Buttons {
            for kind in [
                CaptionKind::Minimize,
                CaptionKind::Maximize,
                CaptionKind::Close,
            ] {
                let mut button = CaptionButton::new(kind, self.height);
                button.style = self.style;
                children.push(Box::new(button));
            }
        }
        self.children = children;
    }

    /// Space kept at the leading edge, in dp.
    fn leading_inset(&self) -> f32 {
        let chrome = window_chrome();
        if self.chrome() != Chrome::TrafficLights || !chrome.custom_title_bar.get_untracked() {
            return self.bar().edge_padding;
        }
        let inset = chrome.leading_inset.get_untracked();
        if inset.is_finite() && inset > 0.0 {
            inset
        } else {
            MACOS_TRAFFIC_LIGHTS_INSET
        }
    }

    fn flex_style(&self) -> FlexDivStyle {
        let inset = self.leading_inset();
        let (left, right) = if self.rtl { (0.0, inset) } else { (inset, 0.0) };
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(self.height()))
            .with_align_items(iron_engine_core::layout::AlignItems::Center)
            .with_padding(0.0, right, 0.0, left);
        style.flex_shrink = 0.0;
        style
    }

    /// A press of the primary button on the empty area: a drag, or the second
    /// press of a double click.
    fn primary_press(&mut self, x: f32, y: f32) {
        let now = Instant::now();
        let double = self.last_press.is_some_and(|(at, px, py)| {
            now.saturating_duration_since(at) <= DOUBLE_PRESS
                && (x - px).abs() <= DOUBLE_PRESS_SLOP
                && (y - py).abs() <= DOUBLE_PRESS_SLOP
        });
        if double {
            self.last_press = None;
            request_window(WindowRequest::TitleBarDoubleClick);
        } else {
            self.last_press = Some((now, x, y));
            request_window(WindowRequest::StartDrag);
        }
    }
}

impl Widget for Md3TitleBar {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.watch.set_wake(&wake);
        for child in &mut self.children {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        self.assemble();
        self.sync_title_color();
        self.strings = ctx.strings();
        self.rtl = ctx.is_rtl();
        let style = self.flex_style();
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_node_ids.clear();
        for child in &mut self.children {
            let child_node = child.laid_out(engine, ctx);
            self.child_node_ids.push(child_node);
        }
        let parent_node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(parent_node, &self.child_node_ids);
        self.retained
            .record(engine, start, parent_node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let fill = theme.scheme().surface_container;
        instances.push(shape(rect, clip, [0.0; 4], fill, Argb::TRANSPARENT, 0.0));
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if self.chrome() == Chrome::Plain {
            return EventResponse::Ignored;
        }
        let DomEventKind::PointerDown { x, y, button } = event.kind else {
            return EventResponse::Ignored;
        };
        if !rect.contains_point(x, y) {
            return EventResponse::Ignored;
        }
        match button {
            0 => {
                self.primary_press(x, y);
                EventResponse::Handled
            }
            2 if self.family != OsFamily::MacOs => {
                self.last_press = None;
                request_window(WindowRequest::ShowSystemMenu { x, y });
                EventResponse::Handled
            }
            _ => EventResponse::Ignored,
        }
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Toolbar, rect)
                .with_label(self.strings.title_bar_label),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::core::coords::LogicalPoint;
    use iron_engine_core::core::interaction::InteractionManager;
    use iron_engine_core::core::theme::TextDirection;
    use iron_engine_core::core::widget::{render_widget_tree, tick_child, RenderOutput};
    use iron_engine_core::core::window_control::{take_window_requests, WindowChrome};
    use iron_engine_core::core::WidgetHitBox;

    const WIDTH: f32 = 900.0;
    const BAR: TitleBarMetrics = md3_design::ComponentMetrics::MATERIAL3.title_bar;

    /// A window without a host: lays the bar out and routes pointer events
    /// through the same interaction manager the host uses.
    struct Window {
        root: Box<dyn Widget>,
        engine: LayoutEngine,
        theme: ThemeManager,
        hits: Vec<WidgetHitBox>,
        boxes: LayoutBoxes,
        input: InteractionManager,
    }

    impl Window {
        fn new(bar: Md3TitleBar) -> Self {
            Self::with_direction(bar, false)
        }

        fn with_direction(bar: Md3TitleBar, rtl: bool) -> Self {
            let mut theme = ThemeManager::default();
            theme.set_locale_tag("en-US");
            theme.set_text_direction(if rtl {
                TextDirection::Rtl
            } else {
                TextDirection::Ltr
            });
            let mut window = Self {
                root: Box::new(bar),
                engine: LayoutEngine::new(),
                theme,
                hits: Vec::new(),
                boxes: LayoutBoxes::default(),
                input: InteractionManager::new(),
            };
            window.frame();
            window
        }

        fn frame(&mut self) {
            for _ in 0..2 {
                self.hits.clear();
                let ctx = CssContext::new(WIDTH, 600.0).with_ui_metrics(self.theme.ui_metrics());
                render_widget_tree(
                    &mut self.root,
                    &mut self.engine,
                    &ctx,
                    &self.theme,
                    WIDTH,
                    600.0,
                    &mut RenderOutput::new(
                        &mut Vec::new(),
                        &mut Vec::new(),
                        &mut Vec::new(),
                        &mut Vec::new(),
                        &mut self.hits,
                        &mut self.boxes,
                    ),
                );
            }
            self.root.update_layout_boxes(&self.boxes);
        }

        fn press(&mut self, x: f32, y: f32, button: u8) {
            let at = LogicalPoint::new(x, y);
            self.input
                .on_pointer_down(at, button, &self.hits, &mut self.root, &self.boxes);
            self.input
                .on_pointer_up(at, button, &self.hits, &mut self.root, &self.boxes);
        }

        fn bar(&self) -> Option<&Md3TitleBar> {
            self.root.as_any().downcast_ref::<Md3TitleBar>()
        }

        fn captions(&self) -> Vec<(CaptionKind, WidgetId, LayoutRect)> {
            self.bar()
                .map(|bar| {
                    bar.children
                        .iter()
                        .filter_map(|c| c.as_any().downcast_ref::<CaptionButton>())
                        .filter(|c| c.visible)
                        .map(|c| (c.kind, c.id, self.rect(c.id)))
                        .collect()
                })
                .unwrap_or_default()
        }

        fn caption(&self, kind: CaptionKind) -> Option<(WidgetId, LayoutRect)> {
            self.captions()
                .into_iter()
                .find(|(k, _, _)| *k == kind)
                .map(|(_, id, rect)| (id, rect))
        }

        fn rect(&self, id: WidgetId) -> LayoutRect {
            self.boxes.get(&id).copied().unwrap_or_default()
        }

        fn title_rect(&self) -> LayoutRect {
            self.bar()
                .and_then(|bar| {
                    bar.children
                        .iter()
                        .find(|c| c.as_any().downcast_ref::<Md3Text>().is_some())
                        .map(|c| self.rect(c.id()))
                })
                .unwrap_or_default()
        }

        fn label_of(&self, id: WidgetId) -> Option<String> {
            let bar = self.bar()?;
            bar.children
                .iter()
                .find(|c| c.id() == id)
                .and_then(|c| c.accessibility_node(self.rect(id)))
                .and_then(|node| node.label)
        }
    }

    fn custom_chrome() -> WindowChrome {
        let chrome = window_chrome();
        chrome.custom_title_bar.set(true);
        chrome
    }

    fn center(rect: LayoutRect) -> (f32, f32) {
        (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5)
    }

    #[test]
    fn pressing_the_empty_area_or_the_title_starts_a_drag() {
        custom_chrome();
        let mut window = Window::new(Md3TitleBar::new("Document").with_platform(OsFamily::Windows));
        take_window_requests();
        window.press(WIDTH * 0.5, 20.0, 0);
        assert_eq!(take_window_requests(), vec![WindowRequest::StartDrag]);
        let title = window.title_rect();
        assert!(title.height > 0.0, "title laid out: {title:?}");
        // Without system fonts the text measures 0 wide: aim at its start.
        let (x, y) = (title.x + (title.width * 0.5).max(1.0), title.y + 1.0);
        let target = InteractionManager::hit_test(&window.hits, LogicalPoint::new(x, y));
        assert_eq!(
            target.map(|hit| hit.id),
            window.bar().map(Widget::id),
            "the title is not a hit target of its own"
        );
        // Far enough in time from the first press: not a double click.
        if let Some(bar) = window.root.as_any_mut().downcast_mut::<Md3TitleBar>() {
            bar.last_press = None;
        }
        window.press(x, y, 0);
        assert_eq!(take_window_requests(), vec![WindowRequest::StartDrag]);
    }

    #[test]
    fn double_click_on_the_empty_area_asks_for_the_system_action() {
        custom_chrome();
        // The host maps it: the macOS preference (zoom, minimize, nothing),
        // maximize/restore elsewhere.
        for family in [OsFamily::Windows, OsFamily::MacOs, OsFamily::Linux] {
            let mut window = Window::new(Md3TitleBar::new("Document").with_platform(family));
            take_window_requests();
            window.press(400.0, 20.0, 0);
            window.press(401.0, 20.0, 0);
            assert_eq!(
                take_window_requests(),
                vec![WindowRequest::StartDrag, WindowRequest::TitleBarDoubleClick],
                "{family:?}"
            );
        }
    }

    #[test]
    fn caption_glyphs_are_plain_squares_and_lines_on_the_pixel_grid() {
        let rect = LayoutRect::new(500.3, 0.0, BAR.caption_width, TITLE_BAR_HEIGHT);
        for scale in [1.0_f32, 1.25, 1.5, 2.0] {
            let on_grid = |v: f32| ((v * scale) - (v * scale).round()).abs() < 1e-3;
            let stroke = (BAR.caption_stroke * scale).round().max(1.0) / scale;
            for glyph in [
                CaptionGlyph::Minimize,
                CaptionGlyph::Maximize,
                CaptionGlyph::Restore,
            ] {
                let bars = caption_glyph_rects(glyph, rect, scale, BAR);
                assert!(!bars.is_empty(), "{glyph:?}");
                for bar in &bars {
                    assert!(
                        on_grid(bar.x)
                            && on_grid(bar.y)
                            && on_grid(bar.width)
                            && on_grid(bar.height),
                        "{glyph:?} at {scale}: {bar:?} off the pixel grid"
                    );
                    assert!(
                        (bar.width.min(bar.height) - stroke).abs() < 1e-3,
                        "{glyph:?} at {scale}: every bar is one stroke thick: {bar:?}"
                    );
                }
            }
            // Maximize: one square, the same stroke on all four sides (the
            // Material crop_square has a thicker left edge).
            let square = caption_glyph_rects(CaptionGlyph::Maximize, rect, scale, BAR);
            assert_eq!(square.len(), 4);
            let left = square.iter().map(|r| r.x).fold(f32::MAX, f32::min);
            let right = square
                .iter()
                .map(|r| r.x + r.width)
                .fold(f32::MIN, f32::max);
            let top = square.iter().map(|r| r.y).fold(f32::MAX, f32::min);
            let bottom = square
                .iter()
                .map(|r| r.y + r.height)
                .fold(f32::MIN, f32::max);
            let side = (BAR.caption_glyph * scale).round() / scale;
            assert!((right - left - side).abs() < 1e-3 && (bottom - top - side).abs() < 1e-3);
            let center = rect.x + rect.width * 0.5;
            assert!(((left + right) * 0.5 - center).abs() <= 0.5 / scale + 1e-3);
            // Restore: a front square (4 edges) and the back one's top and
            // right edges, up and to the right.
            let restore = caption_glyph_rects(CaptionGlyph::Restore, rect, scale, BAR);
            assert_eq!(restore.len(), 6);
            let front_top = restore[0].y;
            let back_top = restore[4];
            assert!(back_top.y < front_top && back_top.x > restore[0].x);
            let back_right = restore[5];
            assert!(back_right.x + back_right.width > restore[3].x + restore[3].width);
            // Minimize: one line in the middle.
            let line = caption_glyph_rects(CaptionGlyph::Minimize, rect, scale, BAR);
            assert_eq!(line.len(), 1);
            assert!((line[0].width - side).abs() < 1e-3);
        }
        assert!(caption_glyph_rects(CaptionGlyph::Close, rect, 1.0, BAR).is_empty());
        let (path, x, y) = close_glyph_path(rect, 2.0, BAR);
        assert!(path.starts_with('M') && path.ends_with('Z'), "{path}");
        assert_eq!(path.matches('L').count(), 11, "one 12-point X outline");
        assert!((x + CLOSE_PATH_BOX as f32 * 0.5 - (rect.x + rect.width * 0.5)).abs() < 0.5);
        assert!((y + CLOSE_PATH_BOX as f32 * 0.5 - (rect.y + rect.height * 0.5)).abs() < 0.5);
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "reads per-thread state; every wasm test shares one thread"
    )]
    fn maximize_button_draws_restore_while_maximized() -> Result<(), String> {
        let chrome = custom_chrome();
        let window = Window::new(Md3TitleBar::new("Document").with_platform(OsFamily::Windows));
        let button = window
            .bar()
            .and_then(|bar| {
                bar.children
                    .iter()
                    .filter_map(|c| c.as_any().downcast_ref::<CaptionButton>())
                    .find(|c| c.kind == CaptionKind::Maximize)
            })
            .ok_or("maximize button missing")?;
        let rect = LayoutRect::new(0.0, 0.0, BAR.caption_width, TITLE_BAR_HEIGHT);
        let theme = ThemeManager::default();
        let mut instances = Vec::new();
        button.render(rect, rect, &theme, &mut instances);
        assert_eq!(instances.len(), 1 + 4, "container and a plain square");
        let mut text = Vec::new();
        button.render_text(rect, rect, &theme, &mut text);
        assert!(text.is_empty(), "no font icon");
        chrome.maximized.set(true);
        instances.clear();
        button.render(rect, rect, &theme, &mut instances);
        assert_eq!(instances.len(), 1 + 6, "container and two squares");
        chrome.maximized.set(false);
        Ok(())
    }

    #[test]
    fn a_window_button_fades_to_the_state_style_of_the_toolbar_item_slot() {
        use md3_design::app_style::{FillRole, StateKind, StatePatch};
        custom_chrome();
        let rect = LayoutRect::new(0.0, 0.0, BAR.caption_width, 40.0);
        let button = |theme: &ThemeManager| {
            let mut button = CaptionButton::new(CaptionKind::Minimize, None);
            let ctx = CssContext::new(WIDTH, 600.0).with_styled_states(theme.styled_state_slots());
            button.layout(&mut LayoutEngine::new(), &ctx);
            button
        };
        let paint = |button: &CaptionButton, theme: &ThemeManager| {
            let mut out = Vec::new();
            button.render(rect, rect, theme, &mut out);
            out
        };
        let hover = DomEvent::pointer_move(4.0, 4.0);
        let leave = DomEvent::pointer_move(-50.0, -50.0);

        // No patch for the slot: the same paint as under a theme that styles
        // another slot, at rest, hovered and pressed.
        let plain = ThemeManager::default();
        let mut other = ThemeManager::default();
        other.set_slot_state(
            StyleSlot::Card,
            StateKind::Hovered,
            StatePatch::NONE.fill(FillRole::Error),
        );
        let (mut a, mut b) = (button(&plain), button(&other));
        for event in [
            None,
            Some(hover.clone()),
            Some(DomEvent::pointer_down(4.0, 4.0, 0)),
        ] {
            if let Some(event) = &event {
                a.handle_event(event, rect);
                b.handle_event(event, rect);
            }
            a.tick(0.016);
            b.tick(0.016);
            assert!(!a.fade.is_styled() && !b.fade.is_styled());
            assert_eq!(paint(&a, &plain), paint(&b, &other));
        }

        // A hover patch fades in, settles and goes away with the pointer.
        let probe = Argb::from_rgb(1, 200, 99);
        let mut theme = ThemeManager::default();
        theme.set_slot_state(
            StyleSlot::ToolbarItem,
            StateKind::Hovered,
            StatePatch::NONE.fill_color(probe),
        );
        let shows = |button: &CaptionButton| {
            paint(button, &theme)
                .iter()
                .any(|p| p.bg_color == probe.to_linear_f32_rgba())
        };
        let mut button = button(&theme);
        let rest = paint(&button, &theme);
        assert!(!rest.is_empty() && !shows(&button));
        button.handle_event(&hover, rect);
        assert!(button.tick(0.016), "the fade asks for frames");
        assert!(
            !shows(&button),
            "the patch does not show on the first frame"
        );
        assert_ne!(paint(&button, &theme), rest);
        for _ in 0..240 {
            button.tick(0.016);
        }
        assert!(!button.tick(0.016), "the fade settles");
        assert_eq!(
            paint(&button, &theme)[0].bg_color,
            probe.to_linear_f32_rgba(),
            "the container takes the patch fill"
        );
        button.handle_event(&leave, rect);
        for _ in 0..240 {
            button.tick(0.016);
        }
        assert_eq!(paint(&button, &theme), rest);
    }

    #[test]
    fn right_click_on_the_empty_area_asks_for_the_system_menu() {
        custom_chrome();
        let mut window = Window::new(Md3TitleBar::new("Document").with_platform(OsFamily::Linux));
        take_window_requests();
        window.press(400.0, 20.0, 2);
        assert_eq!(
            take_window_requests(),
            vec![WindowRequest::ShowSystemMenu { x: 400.0, y: 20.0 }]
        );
    }

    #[test]
    fn window_buttons_post_their_requests() -> Result<(), String> {
        custom_chrome();
        let mut window = Window::new(Md3TitleBar::new("Document").with_platform(OsFamily::Windows));
        take_window_requests();
        for (kind, request) in [
            (CaptionKind::Minimize, WindowRequest::Minimize),
            (CaptionKind::Maximize, WindowRequest::ToggleMaximize),
            (CaptionKind::Close, WindowRequest::Close),
        ] {
            let (_, rect) = window.caption(kind).ok_or(format!("{kind:?} missing"))?;
            let (x, y) = center(rect);
            window.press(x, y, 0);
            assert_eq!(take_window_requests(), vec![request], "{kind:?}");
        }
        Ok(())
    }

    #[test]
    fn window_buttons_activate_from_the_keyboard() {
        custom_chrome();
        let mut button = CaptionButton::new(CaptionKind::Close, None);
        take_window_requests();
        let enter = DomEvent::new(DomEventKind::KeyDown {
            key_code: iron_engine_core::core::keyboard::KeyCode::Enter.vk(),
            shift: false,
            ctrl: false,
            alt: false,
        });
        let rect = LayoutRect::new(0.0, 0.0, BAR.caption_width, TITLE_BAR_HEIGHT);
        assert_eq!(button.handle_event(&enter, rect), EventResponse::Consumed);
        assert_eq!(take_window_requests(), vec![WindowRequest::Close]);
        assert!(button.is_focusable());
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "reads per-thread state; every wasm test shares one thread"
    )]
    fn maximize_button_name_follows_the_maximized_signal() -> Result<(), String> {
        let chrome = custom_chrome();
        let window = Window::new(Md3TitleBar::new("Document").with_platform(OsFamily::Windows));
        let (id, _) = window
            .caption(CaptionKind::Maximize)
            .ok_or("maximize button missing")?;
        assert_eq!(window.label_of(id).as_deref(), Some("Maximize"));
        chrome.maximized.set(true);
        assert_eq!(window.label_of(id).as_deref(), Some("Restore"));
        chrome.maximized.set(false);
        assert_eq!(window.label_of(id).as_deref(), Some("Maximize"));
        Ok(())
    }

    #[test]
    fn maximizing_marks_only_paint_on_the_button() -> Result<(), String> {
        let chrome = custom_chrome();
        let window = Window::new(Md3TitleBar::new("Document").with_platform(OsFamily::Windows));
        let button = window
            .bar()
            .and_then(|bar| {
                bar.children
                    .iter()
                    .filter_map(|c| c.as_any().downcast_ref::<CaptionButton>())
                    .find(|c| c.kind == CaptionKind::Maximize)
            })
            .ok_or("maximize button missing")?;
        button.retained.flags().clear(Dirty::ALL);
        chrome.maximized.set(true);
        assert!(button.retained.flags().is_dirty(Dirty::PAINT));
        assert!(!button.retained.flags().is_dirty(Dirty::LAYOUT));
        Ok(())
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "reads per-thread state; every wasm test shares one thread"
    )]
    fn buttons_stay_hidden_while_the_system_draws_the_title_bar() {
        let window = Window::new(Md3TitleBar::new("Document").with_platform(OsFamily::Windows));
        assert!(window.captions().is_empty());
        assert_eq!(
            iron_engine_core::core::window_control::maximize_button_rect(),
            None
        );
    }

    #[test]
    fn maximize_button_publishes_its_rect_for_snap_layouts() {
        custom_chrome();
        let window = Window::new(Md3TitleBar::new("Document").with_platform(OsFamily::Windows));
        let rect = window.caption(CaptionKind::Maximize).map(|(_, r)| r);
        assert!(rect.is_some());
        assert_eq!(
            iron_engine_core::core::window_control::maximize_button_rect(),
            rect
        );
    }

    #[test]
    fn windows_layout_puts_the_buttons_at_the_trailing_edge() {
        custom_chrome();
        let window = Window::new(Md3TitleBar::new("Document").with_platform(OsFamily::Windows));
        let captions = window.captions();
        let kinds: Vec<CaptionKind> = captions.iter().map(|c| c.0).collect();
        assert_eq!(
            kinds,
            vec![
                CaptionKind::Minimize,
                CaptionKind::Maximize,
                CaptionKind::Close
            ]
        );
        let xs: Vec<f32> = captions.iter().map(|c| c.2.x).collect();
        assert!(xs.windows(2).all(|w| w[0] < w[1]), "{xs:?}");
        let close = captions[2].2;
        assert!((close.x + close.width - WIDTH).abs() < 0.5, "{close:?}");
        assert!((close.height - TITLE_BAR_HEIGHT).abs() < 0.5);
        assert!(window.title_rect().x < xs[0]);
    }

    #[test]
    fn rtl_mirrors_the_row_and_moves_windows_buttons_to_the_left() {
        custom_chrome();
        let window = Window::with_direction(
            Md3TitleBar::new("Document").with_platform(OsFamily::Windows),
            true,
        );
        let captions = window.captions();
        assert_eq!(captions.len(), 3);
        let close = captions[2].2;
        let minimize = captions[0].2;
        assert!(close.x.abs() < 0.5, "close at the left edge: {close:?}");
        assert!(minimize.x > close.x, "minimize after close: {minimize:?}");
        let title = window.title_rect();
        assert!(title.x > minimize.x, "title on the right: {title:?}");
    }

    #[test]
    fn macos_layout_has_no_buttons_and_keeps_the_traffic_lights_inset() {
        custom_chrome();
        let window = Window::new(Md3TitleBar::new("Document").with_platform(OsFamily::MacOs));
        assert!(window.captions().is_empty());
        let title = window.title_rect();
        assert!(
            title.x >= MACOS_TRAFFIC_LIGHTS_INSET + BAR.title_margin - 0.5,
            "title clear of the traffic lights: {title:?}"
        );
    }

    #[test]
    fn macos_uses_the_inset_reported_by_the_host() {
        let chrome = custom_chrome();
        chrome.leading_inset.set(90.0);
        let window = Window::new(Md3TitleBar::new("Document").with_platform(OsFamily::MacOs));
        assert!(window.title_rect().x >= 90.0 + BAR.title_margin - 0.5);
    }

    #[test]
    fn web_and_mobile_get_a_plain_bar() {
        custom_chrome();
        for family in [OsFamily::Web, OsFamily::Android, OsFamily::Ios] {
            let mut window = Window::new(Md3TitleBar::new("Document").with_platform(family));
            assert!(window.captions().is_empty(), "{family:?}");
            take_window_requests();
            window.press(400.0, 20.0, 0);
            window.press(400.0, 20.0, 0);
            window.press(400.0, 20.0, 2);
            assert!(take_window_requests().is_empty(), "{family:?}");
        }
    }

    #[test]
    fn taller_bar_and_accessible_toolbar() -> Result<(), String> {
        custom_chrome();
        let window = Window::new(
            Md3TitleBar::new("Document")
                .with_platform(OsFamily::Windows)
                .with_height(TITLE_BAR_TALL_HEIGHT),
        );
        let bar = window.bar().ok_or("bar missing")?;
        let rect = window.rect(bar.id());
        assert!(
            (rect.height - TITLE_BAR_TALL_HEIGHT).abs() < 0.5,
            "{rect:?}"
        );
        let node = bar.accessibility_node(rect);
        assert_eq!(
            node.as_ref().map(|n| n.role),
            Some(AccessibilityRole::Toolbar)
        );
        assert_eq!(
            node.and_then(|n| n.label).as_deref(),
            Some(UiStrings::of(Locale::EnUs).title_bar_label)
        );
        Ok(())
    }

    #[test]
    fn inactive_window_dims_the_title() {
        let chrome = window_chrome();
        let scheme = *ThemeManager::default().scheme();
        assert_eq!(title_role().color(&scheme), scheme.on_surface);
        chrome.active.set(false);
        assert_eq!(title_role().color(&scheme), scheme.on_surface_variant);
    }

    #[test]
    fn idle_bar_does_no_work() {
        custom_chrome();
        let mut window = Window::new(Md3TitleBar::new("Document").with_platform(OsFamily::Windows));
        window.frame();
        assert!(!tick_child(window.root.as_mut(), 0.016), "nothing animates");
        assert!(window.root.tick_idle(), "settled after one tick");
        assert!(!tick_child(window.root.as_mut(), 0.016));
    }
}

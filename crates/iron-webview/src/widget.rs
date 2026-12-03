//! `Md3WebView`: the widget that reserves a rectangle for an embedded page.
//!
//! It paints a surface with a status line (loading, error, unsupported). The
//! native page is drawn by the OS above it; on every frame the widget records
//! where it was painted and [`crate::after_frame`] moves the page there. A
//! frame in which the widget is not painted (other page, scrolled out,
//! collapsed) hides the page.

use crate::WebView;
use iron_components::widgets::text::Md3Text;
use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};
use iron_engine_core::core::graph::{Owner, Signal};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::layout::NodeId;
use iron_engine_core::locale::{fill, Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

/// Embedded web page (mode 2). See the crate documentation.
pub struct Md3WebView {
    id: WidgetId,
    view: WebView,
    height: CssValue,
    /// Owns `status`: the signal is freed with the widget.
    _owner: Owner,
    status: Signal<String>,
    children: Vec<Box<dyn Widget>>,
    strings: &'static UiStrings,
    shared_strings: std::rc::Rc<std::cell::Cell<&'static UiStrings>>,
    label: Option<String>,
    /// The label's source when it is a signal or a computed value.
    label_bind: Option<iron_engine_core::core::prop::Bind<String>>,
    /// Retained layout and tick scheduling state.
    retained: RetainedContainer,
    _subscriptions: Vec<iron_engine_core::core::reactive::DisposableSubscription>,
}

impl std::fmt::Debug for Md3WebView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3WebView")
            .field("id", &self.id)
            .field("view", &self.view)
            .finish_non_exhaustive()
    }
}

impl Md3WebView {
    /// Widget for `view`, 100% wide and 400 dp tall by default.
    pub fn new(view: WebView) -> Self {
        let owner = Owner::new();
        let status = Signal::new_in(&owner, String::new());
        let text = Md3Text::from_signal(status);
        let strings = std::rc::Rc::new(std::cell::Cell::new(UiStrings::of(Locale::default())));
        // The status follows the engine's signals without polling.
        let update = {
            let (view, status, strings) = (view.clone(), status, strings.clone());
            std::rc::Rc::new(move || status_for(&view, strings.get(), &status))
        };
        let subscriptions = vec![
            {
                let u = update.clone();
                view.loading().subscribe_disposable(move || u())
            },
            {
                let u = update.clone();
                view.error().subscribe_disposable(move || u())
            },
        ];
        update();
        Self {
            id: WidgetId::next(),
            view,
            height: CssValue::Dp(400.0),
            _owner: owner,
            status,
            children: vec![Box::new(text)],
            strings: UiStrings::of(Locale::default()),
            shared_strings: strings,
            label: None,
            label_bind: None,
            retained: RetainedContainer::new(),
            _subscriptions: subscriptions,
        }
    }

    /// Height of the page area (`CssValue::Percent(100.0)` to fill).
    pub fn with_height(mut self, height: CssValue) -> Self {
        self.height = height;
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        self
    }

    /// Accessible name (defaults to the page title, then the localized web
    /// page label): a fixed text or a signal the view follows.
    pub fn with_label(
        mut self,
        label: impl Into<iron_engine_core::core::prop::Prop<String>>,
    ) -> Self {
        let (label, bind) = label.into().into_parts();
        self.label = Some(label);
        self.label_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self.retained.mark(Dirty::PAINT);
        self
    }

    /// The handle (navigate, events, policy).
    pub fn view(&self) -> &WebView {
        &self.view
    }

    /// Text shown under the page while it is not on screen.
    pub fn status_text(&self) -> String {
        self.status.get()
    }

    fn sync_status(&self) {
        self.shared_strings.set(self.strings);
        status_for(&self.view, self.strings, &self.status);
    }

    /// Message for a navigation refused by the policy, in the UI language.
    pub fn blocked_message(&self, url: &str) -> String {
        fill(self.strings.webview_blocked, &[url])
    }
}

fn status_for(view: &WebView, strings: &'static UiStrings, status: &Signal<String>) {
    let text = if !crate::is_supported() {
        strings.webview_unavailable.to_owned()
    } else if let Some(error) = view.error().get() {
        if error.contains("WebView2 Runtime") {
            strings.webview_runtime_missing.to_owned()
        } else {
            error
        }
    } else if view.loading().get() || !view.is_started() {
        strings.webview_loading.to_owned()
    } else {
        String::new()
    };
    status.set_if_changed(text);
}

impl Drop for Md3WebView {
    fn drop(&mut self) {
        self.view.note_detached();
    }
}

impl Widget for Md3WebView {
    fn id(&self) -> WidgetId {
        self.id
    }

    iron_engine_core::retained_container!(retained, children);

    /// System Back walks the page's own history first, as a browser
    /// tab does, while the page is on screen; then the app decides (closes
    /// the screen, pops its route).
    fn dismiss_active_modal(&mut self) -> bool {
        if self.view.is_shown() && self.view.can_go_back() {
            self.view.go_back();
            return true;
        }
        false
    }

    /// The Back gesture previews a page that can go back; a cancelled
    /// gesture (`None`) changes nothing.
    fn predictive_back(&mut self, progress: Option<f32>) -> bool {
        progress.is_some() && self.view.is_shown() && self.view.can_go_back()
    }

    // `render` reports where the page was painted on every frame (the
    // native page follows it), so the surface is painted every frame.
    fn retains_paint(&self) -> bool {
        false
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.strings = ctx.strings();
        self.sync_status();
        let style = FlexDivStyle::center()
            .with_width(CssValue::Percent(100.0))
            .with_height(self.height.clone())
            .with_padding_all(16.0);
        // The status text is a child with its own marks (it follows the
        // view's signals); the height is in the style.
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let children: Vec<NodeId> = self
            .children
            .iter_mut()
            .map(|child| child.layout(engine, ctx))
            .collect();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &children);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.view.note_paint(rect.to_array(), clip.to_array());
        let scheme = theme.scheme();
        out.push(GpuPrimitiveInstance {
            bounds: rect.to_array(),
            clip_bounds: clip.to_array(),
            corner_radii: [12.0; 4],
            bg_color: scheme.surface_container_high.to_linear_f32_rgba(),
            border_color: scheme.outline_variant.to_linear_f32_rgba(),
            notch_data: [0.0, 0.0, 1.0, 0.0],
            ..Default::default()
        });
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn tick(&mut self, dt: f32) -> bool {
        if let Some(label) = self
            .label_bind
            .as_ref()
            .and_then(iron_engine_core::core::prop::Bind::take)
        {
            self.label = Some(label);
        }
        let mut active = false;
        for child in &mut self.children {
            active |= iron_engine_core::core::widget::tick_child(child.as_mut(), dt);
        }
        active
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        iron_engine_core::core::prop::Bind::wake(self.label_bind.as_ref(), &wake);
        for child in &mut self.children {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let title = self.view.title().get();
        let label = self.label.clone().unwrap_or_else(|| {
            if title.is_empty() {
                self.strings.webview_label.to_owned()
            } else {
                title
            }
        });
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
                .with_label(label)
                .with_value(self.view.url().get())
                .with_busy(self.view.loading().get()),
        )
    }
}

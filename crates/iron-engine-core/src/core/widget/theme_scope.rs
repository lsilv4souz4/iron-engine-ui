//! # Theme per subtree
//!
//! [`ThemeScope`] gives one part of the screen a theme of its own: a dark
//! panel in a light app, a brand-colored banner, a high-contrast area, a
//! denser toolbar. It works like Compose `MaterialTheme { }`, Flutter
//! `Theme(data:)` or CSS custom properties set on an element: everything
//! inside lays out and paints with the scope's theme, including text, icons,
//! state layers, the focus ring and the menus and popovers opened from
//! inside; everything outside is untouched.
//!
//! ## How the subtree gets the theme
//!
//! - **Layout.** The scope lays its child out with a [`CssContext`] whose
//!   metrics (text scale, density), state layers and glass come from the
//!   derived theme. Widgets read those from the context, as at the root.
//! - **Paint.** The paint walk asks every widget for
//!   [`Widget::scoped_theme`]; the scope answers its derived theme, which the
//!   walk hands to the scope's descendants instead of the window theme. The
//!   central focus ring looks the theme up the same way.
//! - **Cache.** The derived theme ([`ThemeManager::derive`]) is built once
//!   and kept with the [`revision`](ThemeManager::revision) of the theme it
//!   came from. It is built again only when that theme or the override
//!   changes: frames at rest regenerate nothing and allocate nothing.
//! - **Reactive.** The override is a [`Prop`]: a signal that changes marks
//!   the scope and its descendants (and nothing outside) for layout and
//!   paint, so only that subtree is laid out and painted again.
//!
//! Accessibility is unaffected: the scope has no semantic node and no hit
//! box; its child is reported as usual.

use crate::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::*;
use crate::core::dirty::RetainedContainer;
use crate::core::prop::{Bind, HostWake, Prop};
use crate::core::theme::ThemeOverride;
use md3_design::DerivedFade;

iron_thread_store::thread_store! {
    /// Theme in force for the layout walk at this point: the window theme
    /// (set by `render_widget_tree`), replaced by each scope for its child.
    static LAYOUT_THEME: RefCell<Option<Rc<ThemeManager>>> = const { RefCell::new(None) };
    /// Shared copies of the window themes painted lately on this thread,
    /// one per revision, so a frame at rest clones nothing.
    static FRAME_THEMES: RefCell<Vec<Rc<ThemeManager>>> = const { RefCell::new(Vec::new()) };
    /// Live scopes on this thread; without any, frames keep no theme copy.
    static LIVE_SCOPES: Cell<usize> = const { Cell::new(0) };
}

/// Window themes kept at once (several windows with different themes).
const FRAME_THEME_SLOTS: usize = 4;

/// `render_widget_tree`: the window theme is the one the layout walk starts
/// with. Copies it only when its revision was not seen lately, and not at all
/// while no [`ThemeScope`] exists.
pub(crate) fn begin_layout_frame(theme: &ThemeManager) {
    if LIVE_SCOPES.with(Cell::get) == 0 {
        LAYOUT_THEME.with(|t| t.borrow_mut().take());
        FRAME_THEMES.with(|f| f.borrow_mut().clear());
        return;
    }
    let shared = FRAME_THEMES.with(|frames| {
        let mut frames = frames.borrow_mut();
        let revision = theme.revision();
        if let Some(found) = frames.iter().find(|t| t.revision() == revision) {
            return found.clone();
        }
        if frames.len() >= FRAME_THEME_SLOTS {
            frames.remove(0);
        }
        let fresh = Rc::new(theme.clone());
        frames.push(fresh.clone());
        fresh
    });
    LAYOUT_THEME.with(|t| *t.borrow_mut() = Some(shared));
}

/// The theme in force for the layout walk; `None` outside a frame.
fn layout_theme() -> Option<Rc<ThemeManager>> {
    LAYOUT_THEME.with(|t| t.borrow().clone())
}

/// Puts `theme` in force for the layout walk until dropped; `None` changes nothing.
struct LayoutThemeGuard(Option<Option<Rc<ThemeManager>>>);

impl LayoutThemeGuard {
    fn enter(theme: Option<Rc<ThemeManager>>) -> Self {
        Self(theme.map(|theme| LAYOUT_THEME.with(|t| t.borrow_mut().replace(theme))))
    }
}

impl Drop for LayoutThemeGuard {
    fn drop(&mut self) {
        if let Some(previous) = self.0.take() {
            LAYOUT_THEME.with(|t| *t.borrow_mut() = previous);
        }
    }
}

/// The theme the widget `id` paints with: `theme` with the
/// [`Widget::scoped_theme`] of every widget on the way from `root` down to
/// `id` (the widget included) applied. `None` when no widget on the way
/// changes it (or `id` is not in the tree): `theme` itself. Hosts use it for
/// what they paint on behalf of a widget, such as the focus ring.
pub fn scoped_theme_of(
    root: &dyn Widget,
    id: WidgetId,
    theme: &ThemeManager,
) -> Option<Rc<ThemeManager>> {
    fn walk(
        widget: &dyn Widget,
        id: WidgetId,
        inherited: &ThemeManager,
        scoped: Option<Rc<ThemeManager>>,
    ) -> Option<Option<Rc<ThemeManager>>> {
        let scoped = widget.scoped_theme(inherited).or(scoped);
        if widget.id() == id {
            return Some(scoped);
        }
        let current = scoped.as_deref().unwrap_or(inherited);
        let mut found = None;
        widget.visit_semantic_children(&mut |child| {
            found = walk(child, id, current, scoped.clone());
            if found.is_some() {
                std::ops::ControlFlow::Break(())
            } else {
                std::ops::ControlFlow::Continue(())
            }
        });
        found
    }
    walk(root, id, theme, None).flatten()
}

/// A subtree with a theme of its own (see the `theme_scope` module docs).
///
/// ```
/// use iron_engine_core::core::graph::Signal;
/// use iron_engine_core::core::theme::{ThemeManager, ThemeOverride};
/// use iron_engine_core::core::widget::{FlexContainer, ThemeScope, Widget};
///
/// // A dark panel inside a light app, toggled by a signal.
/// let dark = Signal::new(true);
/// let panel = ThemeScope::new(
///     iron_engine_core::core::prop::Prop::derived(move || {
///         ThemeOverride::default().with_dark(dark.get())
///     }),
///     FlexContainer::col(),
/// );
/// let app = ThemeManager::default();
/// let theme = panel.scoped_theme(&app);
/// assert!(theme.is_some_and(|t| t.is_dark()));
/// ```
#[derive(Debug)]
pub struct ThemeScope {
    id: WidgetId,
    style: FlexDivStyle,
    child: [Box<dyn Widget>; 1],
    changes: ThemeOverride,
    bind: Option<Bind<ThemeOverride>>,
    retained: RetainedContainer,
    /// The derived theme and the revision of the theme it came from.
    derived: RefCell<Option<(u64, Rc<ThemeManager>)>>,
    /// Takes a change of colors at the pace of the theme above.
    fade: RefCell<DerivedFade>,
}

impl ThemeScope {
    /// `child` lays out and paints with the inherited theme changed by
    /// `changes`: a fixed [`ThemeOverride`], a `Signal`, a `Computed` or a
    /// [`Prop::derived`] closure.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(changes: impl Into<Prop<ThemeOverride>>, child: impl Widget + 'static) -> Self {
        Self::new_boxed(changes, Box::new(child))
    }

    /// [`ThemeScope::new`] for an already boxed child.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new_boxed(changes: impl Into<Prop<ThemeOverride>>, child: Box<dyn Widget>) -> Self {
        let retained = RetainedContainer::new();
        let (changes, bind) = changes.into().into_parts();
        let bind = bind.map(|b| b.marking(retained.handle(), Dirty::LAYOUT | Dirty::PAINT));
        LIVE_SCOPES.with(|n| n.set(n.get() + 1));
        Self {
            id: WidgetId::next(),
            style: FlexDivStyle::col(),
            child: [child],
            changes,
            bind,
            retained,
            derived: RefCell::new(None),
            fade: RefCell::default(),
        }
    }

    /// Fixed id (for example `WidgetId::from_key`).
    pub fn with_id(mut self, id: WidgetId) -> Self {
        self.id = id;
        self
    }

    /// Style of the scope's own box (a column by default, sized by its
    /// child). Give it `flex_grow` when the scope must fill its parent the
    /// way the child would.
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.style = style;
        self
    }

    /// Old name of [`with_layout_style`](Self::with_layout_style).
    #[deprecated(since = "0.2.1", note = "use `with_layout_style`")]
    pub fn with_style(self, style: FlexDivStyle) -> Self {
        self.with_layout_style(style)
    }

    /// The override in force.
    pub fn changes(&self) -> &ThemeOverride {
        &self.changes
    }

    /// Replaces a fixed override (a bound one keeps following its source on
    /// the next change). Lays out and paints the subtree again.
    pub fn set_changes(&mut self, changes: ThemeOverride) {
        if self.changes != changes {
            self.changes = changes;
            self.changed();
        }
    }

    /// The child.
    pub fn child(&self) -> &dyn Widget {
        self.child[0].as_ref()
    }

    /// The child, mutable.
    pub fn child_mut(&mut self) -> &mut dyn Widget {
        self.child[0].as_mut()
    }

    /// The override changed: forget the derived theme and mark this scope
    /// and every descendant, whose retained paint used the old colors.
    fn changed(&mut self) {
        self.derived.replace(None);
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        walk_semantic(self.child[0].as_ref(), &mut |widget| {
            if let Some(flags) = widget.dirty_flags() {
                flags.mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
            }
        });
    }

    /// The derived theme for `parent` (the cached one when `parent` is
    /// `None`, outside a frame). `None` for an empty override.
    fn resolve(&self, parent: Option<&ThemeManager>) -> Option<Rc<ThemeManager>> {
        if self.changes.is_empty() {
            return None;
        }
        if let Some((revision, theme)) = self.derived.borrow().as_ref() {
            if parent.is_none_or(|p| p.revision() == *revision) {
                return Some(theme.clone());
            }
        }
        let fallback;
        let parent = match parent {
            Some(parent) => parent,
            None => {
                fallback = ThemeManager::default();
                &fallback
            }
        };
        let mut theme = parent.derive(&self.changes);
        {
            let before = self.derived.borrow();
            let before = before.as_ref().map(|(_, theme)| theme.scheme());
            self.fade.borrow_mut().follow(parent, &mut theme, before);
        }
        let theme = Rc::new(theme);
        *self.derived.borrow_mut() = Some((parent.revision(), theme.clone()));
        Some(theme)
    }
}

impl Drop for ThemeScope {
    fn drop(&mut self) {
        // `try_with`: the slot may be gone while the thread shuts down.
        let _ = LIVE_SCOPES.try_with(|n| n.set(n.get().saturating_sub(1)));
    }
}

impl Widget for ThemeScope {
    crate::retained_container!(retained, child);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn paints_self(&self) -> bool {
        false
    }

    fn paint_subtree_cacheable(&self) -> bool {
        true
    }

    fn scoped_theme(&self, inherited: &ThemeManager) -> Option<Rc<ThemeManager>> {
        self.resolve(Some(inherited))
    }

    fn set_wakeup_notifier(&mut self, wakeup: HostWake) {
        Bind::wake(self.bind.as_ref(), &wakeup);
        self.child[0].set_wakeup_notifier(wakeup);
    }

    fn tick(&mut self, dt: f32) -> bool {
        let active = tick_child(self.child[0].as_mut(), dt);
        if !active {
            self.retained.flags().settle_tick();
        }
        active
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        if Bind::sync(self.bind.as_ref(), &mut self.changes) {
            self.changed();
        }
        let parent = layout_theme();
        let theme = self.resolve(parent.as_deref());
        let inner = match theme.as_deref() {
            Some(theme) => ctx
                .with_ui_metrics(theme.ui_metrics())
                .with_glass_slots(theme.glass_slots())
                .with_scroll_edges(theme.scroll_edges())
                .with_state_layers(theme.state_layers())
                .with_motion(theme.motion())
                .with_effects(theme.interaction_effects())
                .with_styled_states(theme.styled_state_slots()),
            None => *ctx,
        };
        let key = RetainedContainer::children_key(&self.child);
        if self.retained.clean(&self.child) {
            if let Some(node) = self.retained.recall(engine, &inner, &self.style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let child_node = {
            let _theme = LayoutThemeGuard::enter(theme);
            self.child[0].laid_out(engine, &inner)
        };
        let node = engine
            .create_flex_node(&self.style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &[child_node]);
        self.retained
            .record(engine, start, node, &inner, &self.style, key)
    }

    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        // Subtrees laid out here (popover content) see the scope's theme.
        let theme = self.resolve(None);
        let _theme = LayoutThemeGuard::enter(theme);
        self.child[0].prepare_layout(boxes)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let _ = (rect, clip, theme, instances);
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.child
    }

    fn visit_semantic_children<'a>(
        &'a self,
        visit: &mut dyn FnMut(&'a dyn Widget) -> std::ops::ControlFlow<()>,
    ) {
        let _ = visit(self.child[0].as_ref());
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.child
    }
}

#[cfg(test)]
mod style_scope_tests {
    use super::*;
    use crate::core::theme::{
        CornerRole, ElevationConfig, ElevationLevel, FillRole, MaterialKind, StyleSlot,
        SurfaceGroup, SurfacePatch,
    };
    use crate::core::widget::FlexContainer;

    fn card_in(scope: &ThemeScope, app: &ThemeManager) -> crate::core::theme::ResolvedSlot {
        match scope.scoped_theme(app) {
            Some(t) => t.slot(StyleSlot::Card, 80.0),
            None => app.slot(StyleSlot::Card, 80.0),
        }
    }

    #[test]
    fn scope_with_patches_in_two_groups_applies_both() {
        let app = ThemeManager::default();
        let changes = ThemeOverride::default()
            .with_surface_in(
                SurfaceGroup::Container,
                SurfacePatch::default().with_fill(FillRole::Scrim),
            )
            .with_surface_in(
                SurfaceGroup::Field,
                SurfacePatch::default().with_border_width(3.0),
            );
        let scope = ThemeScope::new(changes, FlexContainer::col());
        let inside = scope
            .scoped_theme(&app)
            .unwrap_or_else(|| Rc::new(app.clone()));
        assert_eq!(
            inside.slot(StyleSlot::Card, 80.0).fill,
            inside.scheme().scrim
        );
        assert_eq!(
            inside.slot(StyleSlot::TextField, 56.0).border.map(|b| b.1),
            Some(3.0)
        );
        assert_ne!(app.slot(StyleSlot::Card, 80.0).fill, inside.scheme().scrim);
    }

    #[test]
    fn scope_overrides_corner_border_fill_material_and_elevation_only_inside() {
        let app = ThemeManager::default();
        let outside = app.slot(StyleSlot::Card, 80.0);
        let changes = ThemeOverride::default()
            .with_corner(CornerRole::Medium, 30.0)
            .with_surface_in(
                SurfaceGroup::Container,
                SurfacePatch::default()
                    .with_fill(FillRole::Scrim)
                    .with_border(crate::core::theme::BorderRole::Primary, 3.0)
                    .with_material(MaterialKind::Outline)
                    .with_elevation(ElevationLevel::Level4),
            );
        let scope = ThemeScope::new(changes, FlexContainer::col());
        let inside = card_in(&scope, &app);
        assert_eq!(inside.radii.top_left, 30.0);
        assert_eq!(inside.border.map(|b| b.1), Some(3.0));
        assert_eq!(inside.material, MaterialKind::Outline);
        assert_eq!(inside.elevation, ElevationLevel::Level4);
        // The app and a scope that changes nothing keep today's look.
        assert_eq!(app.slot(StyleSlot::Card, 80.0), outside);
        assert_eq!(outside.radii.top_left, 12.0);
        let plain = ThemeScope::new(ThemeOverride::default(), FlexContainer::col());
        assert_eq!(card_in(&plain, &app), outside);
        // The fill role only changed inside.
        let fill = ThemeScope::new(
            ThemeOverride::default()
                .with_surface(SurfacePatch::default().with_fill(FillRole::Scrim)),
            FlexContainer::col(),
        );
        assert_ne!(card_in(&fill, &app).fill, outside.fill);
        let flat = ThemeScope::new(
            ThemeOverride::default()
                .with_elevation(ElevationConfig::default().with_shadow_strength(0.0)),
            FlexContainer::col(),
        );
        assert!(flat
            .scoped_theme(&app)
            .is_some_and(|t| t.tokens().elevation.shadow_strength == 0.0));
        assert_eq!(app.tokens().elevation.shadow_strength, 1.0);
    }
}

#[cfg(test)]
mod deprecated_names {
    use super::*;
    use crate::core::widget::FlexContainer;
    use crate::css::values::CssValue;

    #[test]
    #[allow(deprecated)]
    fn with_style_is_with_layout_style() {
        let style = FlexDivStyle::row().with_width(CssValue::Px(123.0));
        let old = ThemeScope::new(ThemeOverride::default(), FlexContainer::col())
            .with_style(style.clone());
        assert_eq!(old.style, style);
    }
}

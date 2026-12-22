//! Rendering, layout, lookup and dispatch over the widget tree.

use super::*;
use crate::layout::engine::LayoutBoxes;

/// Collection of rendering output buffers (SDF primitives, text commands and hit boxes).
pub struct RenderOutput<'a> {
    /// Native optimization: retain flat paint for trees without ordered effects.
    /// False by default so custom hosts can always request a complete scene.
    pub ordered_effects_only: bool,
    /// Primitives of the main scene, when collected.
    pub scene: Option<&'a mut Vec<crate::scene::PaintCommand>>,
    /// Commands of the overlay scene, when collected.
    pub overlay_scene: Option<&'a mut Vec<crate::scene::PaintCommand>>,
    /// SDF primitive instances.
    pub instances: &'a mut Vec<GpuPrimitiveInstance>,
    /// Text draw commands.
    pub text_commands: &'a mut Vec<TextDrawCommand>,
    /// SDF primitive instances of the overlay.
    pub overlay_instances: &'a mut Vec<GpuPrimitiveInstance>,
    /// Text draw commands of the overlay.
    pub overlay_text: &'a mut Vec<TextDrawCommand>,
    /// Hit boxes, in paint order.
    pub hit_boxes: &'a mut Vec<WidgetHitBox>,
    /// Layout rectangle of each widget.
    pub box_map: &'a mut LayoutBoxes,
    /// Retained paint of the previous frame; `None` paints every widget.
    pub paint_cache: Option<&'a mut crate::core::paint_cache::PaintCache>,
    /// Raised paint of the open stacking contexts of this walk.
    raised: RaisedStack,
}

impl<'a> RenderOutput<'a> {
    /// Creates an output over the given buffers, with the optional parts disabled.
    pub fn new(
        instances: &'a mut Vec<GpuPrimitiveInstance>,
        text_commands: &'a mut Vec<TextDrawCommand>,
        overlay_instances: &'a mut Vec<GpuPrimitiveInstance>,
        overlay_text: &'a mut Vec<TextDrawCommand>,
        hit_boxes: &'a mut Vec<WidgetHitBox>,
        box_map: &'a mut LayoutBoxes,
    ) -> Self {
        Self {
            ordered_effects_only: false,
            scene: None,
            overlay_scene: None,
            instances,
            text_commands,
            overlay_instances,
            overlay_text,
            hit_boxes,
            box_map,
            paint_cache: None,
            raised: RaisedStack::default(),
        }
    }
}

impl<'a> std::fmt::Debug for RenderOutput<'a> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderOutput")
            .field("instances_len", &self.instances.len())
            .field("text_commands_len", &self.text_commands.len())
            .field("overlay_instances_len", &self.overlay_instances.len())
            .field("overlay_text_len", &self.overlay_text.len())
            .field("hit_boxes_len", &self.hit_boxes.len())
            .finish()
    }
}

impl RenderOutput<'_> {
    /// Exchanges the raised-paint buffers of this walk with `stack`. A walk
    /// without a paint cache calls it before the walk (to borrow the buffers
    /// of the last one) and again after it (to give them back), so painting
    /// every frame does not allocate them again.
    pub fn swap_raised(&mut self, stack: &mut RaisedStack) {
        std::mem::swap(&mut self.raised, stack);
    }

    /// Exchanges the raised-paint buffers with the paint cache's, so a
    /// window that repaints reuses them frame to frame. A no-op without a cache.
    fn swap_raised_with_cache(&mut self) {
        if let Some(cache) = self.paint_cache.as_deref_mut() {
            std::mem::swap(&mut self.raised, &mut cache.raised);
        }
    }

    /// Opens a stacking context: raised paint emitted until the matching
    /// [`RenderOutput::raised_leave`] waits for it.
    fn raised_enter(&mut self) {
        let stack = &mut self.raised;
        let depth = stack.depth;
        if stack.levels.len() <= depth {
            stack.levels.push(RaisedPaint::default());
        }
        if let Some(level) = stack.levels.get_mut(depth) {
            level.instances.clear();
            level.text.clear();
            level.scene.clear();
        }
        stack.depth = depth + 1;
    }

    /// Closes the innermost stacking context and draws what was raised in it
    /// at the current end of the base layer, in the order it was emitted.
    fn raised_leave(&mut self) {
        let Some(depth) = self.raised.depth.checked_sub(1) else {
            return;
        };
        self.raised.depth = depth;
        let Some(level) = self.raised.levels.get_mut(depth) else {
            return;
        };
        self.instances.append(&mut level.instances);
        self.text_commands.append(&mut level.text);
        match &mut self.scene {
            Some(scene) => scene.append(&mut level.scene),
            None => level.scene.clear(),
        }
    }
}

/// An open stacking context of a walk, closed when the guard drops: the paint
/// raised inside it is drawn at the end of the base layer. It stands in for
/// the [`RenderOutput`] it borrows. A stacking context that is not one (`open`
/// false) costs nothing.
pub(crate) struct RaisedScope<'o, 'a> {
    output: &'o mut RenderOutput<'a>,
    open: bool,
}

impl<'o, 'a> RaisedScope<'o, 'a> {
    /// Opens a context when `open`. Every walk opens one at its root, so a
    /// nested walk (an embedded subtree) never hands its raised paint to the
    /// walk around it.
    pub(crate) fn new(output: &'o mut RenderOutput<'a>, open: bool) -> Self {
        if open {
            output.raised_enter();
        }
        Self { output, open }
    }
}

impl<'a> std::ops::Deref for RaisedScope<'_, 'a> {
    type Target = RenderOutput<'a>;
    fn deref(&self) -> &Self::Target {
        self.output
    }
}

impl std::ops::DerefMut for RaisedScope<'_, '_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.output
    }
}

impl Drop for RaisedScope<'_, '_> {
    fn drop(&mut self) {
        if self.open {
            self.output.raised_leave();
        }
    }
}

/// Animation scheduler. Advances `widget` by `dt` and returns whether it (or
/// a descendant) is still animating. An idle widget ([`Widget::tick_idle`]) is not even
/// visited; one that returns `false` stays idle until the next mark. Containers
/// and the host call this instead of `tick` directly.
pub fn tick_child(widget: &mut dyn Widget, dt: f32) -> bool {
    if widget.tick_idle() {
        crate::core::dirty::note_tick(true);
        return false;
    }
    crate::core::dirty::note_tick(false);
    let tracking = crate::core::dirty::tick_owner_tracking();
    let notes = if tracking {
        crate::core::dirty::tick_owner_notes()
    } else {
        0
    };
    let active = if md3_design::motion::trace::enabled() {
        let previous = md3_design::motion::trace::enter_owner(widget.widget_type_name());
        let active = widget.tick(dt);
        md3_design::motion::trace::restore_owner(previous);
        active
    } else {
        widget.tick(dt)
    };
    if tracking && active && crate::core::dirty::tick_owner_notes() == notes {
        crate::core::dirty::note_tick_owner(crate::core::telemetry::short_type_name(
            widget.widget_type_name(),
        ));
    }
    if let Some(flags) = widget.dirty_flags() {
        // A tick may have moved the widget's visual state (even the one that
        // ends the animation), so its retained paint is stale.
        if widget.paints_self() {
            flags.mark_ticked();
        }
        if !active {
            flags.settle_tick();
        }
    }
    active
}

/// Whether `target` is the widget `id` itself or one of `children` (its
/// owned children, [`Widget::children`]) or their descendants. The test a
/// widget makes before acting on an event that walks the whole tree, such as
/// the wheel ([`crate::core::scroll_controller::WheelClaim`]).
pub fn subtree_owns(id: WidgetId, children: &[Box<dyn Widget>], target: WidgetId) -> bool {
    fn walk(children: &[Box<dyn Widget>], target: WidgetId) -> bool {
        children
            .iter()
            .any(|c| c.id() == target || walk(c.children(), target))
    }
    target == id || walk(children, target)
}

/// Finds a mounted widget by id, including detached semantic children such
/// as MDI windows. Depth-first, no allocation beyond the traversal.
pub fn find_widget(root: &dyn Widget, id: WidgetId) -> Option<&dyn Widget> {
    if root.id() == id {
        return Some(root);
    }
    let mut found = None;
    root.visit_semantic_children(&mut |child| {
        found = find_widget(child, id);
        if found.is_some() {
            std::ops::ControlFlow::Break(())
        } else {
            std::ops::ControlFlow::Continue(())
        }
    });
    found
}

/// Like [`find_widget`], but also through the owned children
/// ([`Widget::children`]) that the semantic tree hides, such as the base of
/// an open modal (covered by it, yet still mounted). Answers "is this widget
/// still in the tree?"; it walks more than [`find_widget`], so callers on a
/// hot path try that one first.
pub fn find_mounted_widget(root: &dyn Widget, id: WidgetId) -> Option<&dyn Widget> {
    if root.id() == id {
        return Some(root);
    }
    let mut found = None;
    root.visit_semantic_children(&mut |child| {
        found = find_mounted_widget(child, id);
        if found.is_some() {
            std::ops::ControlFlow::Break(())
        } else {
            std::ops::ControlFlow::Continue(())
        }
    });
    if found.is_some() {
        return found;
    }
    // Owned children the semantic walk did not show (matched by id, so a
    // transparent wrapper that yields its inner widget counts as shown).
    let owned = root.children();
    let mut index = 0;
    let mut same = true;
    root.visit_semantic_children(&mut |child| {
        same = owned.get(index).is_some_and(|o| o.id() == child.id());
        index += 1;
        if same {
            std::ops::ControlFlow::Continue(())
        } else {
            std::ops::ControlFlow::Break(())
        }
    });
    if same && index == owned.len() {
        return None;
    }
    owned
        .iter()
        .filter(|child| {
            let hidden = child.id();
            !any_semantic_child(root, &mut |shown| shown.id() == hidden)
        })
        .find_map(|child| find_mounted_widget(child.as_ref(), id))
}
/// Takes the descendant `id` out of `root`, leaving `placeholder()` in its
/// slot, so a rebuild can move the widget (with its running animations and
/// state) into the new tree. Depth-first over the owned children
/// ([`Widget::children_mut`]); `root` itself is never taken, and detached
/// semantic children that [`find_widget`] reaches are not either. `None`
/// when no owned descendant has that id; `placeholder` runs only on a hit.
#[cfg_attr(feature = "inspector", track_caller)]
pub fn take_widget(
    root: &mut dyn Widget,
    id: WidgetId,
    placeholder: impl FnOnce() -> Box<dyn Widget>,
) -> Option<Box<dyn Widget>> {
    take_widget_if(root, id, |_| true, placeholder)
}

/// Like [`take_widget`], but only when `accept` holds for the widget found
/// with that id (for example `|w| w.as_any().is::<MyWidget>()`). When the id
/// is found and `accept` refuses it, the tree is left untouched and the
/// search stops (ids are unique).
pub fn take_widget_if(
    root: &mut dyn Widget,
    id: WidgetId,
    accept: impl Fn(&dyn Widget) -> bool,
    placeholder: impl FnOnce() -> Box<dyn Widget>,
) -> Option<Box<dyn Widget>> {
    let slot = owned_slot(root, id)?;
    if !accept(slot.as_ref()) {
        return None;
    }
    Some(std::mem::replace(slot, placeholder()))
}

/// The owned slot holding descendant `id` of `parent`, depth-first.
fn owned_slot(parent: &mut dyn Widget, id: WidgetId) -> Option<&mut Box<dyn Widget>> {
    for child in parent.children_mut() {
        if child.id() == id {
            return Some(child);
        }
        if let Some(found) = owned_slot(child.as_mut(), id) {
            return Some(found);
        }
    }
    None
}

/// Pre-order walk of `widget` and its semantic descendants, without the `Vec`
/// that `semantic_children` allocates at every node.
pub fn walk_semantic<'a>(widget: &'a dyn Widget, visit: &mut dyn FnMut(&'a dyn Widget)) {
    visit(widget);
    widget.visit_semantic_children(&mut |child| {
        walk_semantic(child, visit);
        std::ops::ControlFlow::Continue(())
    });
}
/// True when `predicate` holds for some semantic child; stops at the first.
pub(super) fn any_semantic_child<W: Widget + ?Sized>(
    widget: &W,
    predicate: &mut dyn FnMut(&dyn Widget) -> bool,
) -> bool {
    let mut any = false;
    widget.visit_semantic_children(&mut |child| {
        any = predicate(child);
        if any {
            std::ops::ControlFlow::Break(())
        } else {
            std::ops::ControlFlow::Continue(())
        }
    });
    any
}

/// Lays out the tree for the given screen size, renders it into `output`, and returns the root layout node.
pub fn render_widget_tree(
    root: &mut Box<dyn Widget>,
    engine: &mut LayoutEngine,
    ctx: &CssContext,
    theme: &ThemeManager,
    screen_width: f32,
    screen_height: f32,
    output: &mut RenderOutput<'_>,
) -> NodeId {
    let size = (screen_width, screen_height);
    let node = render_window(root, engine, ctx, theme, size, output);
    // Only what is kept between frames can be old.
    #[cfg(feature = "inspector")]
    if super::paint_check::checking() && output.paint_cache.is_some() {
        super::paint_check::check(root.as_ref(), node, engine, theme, size, output);
    }
    node
}

fn render_window(
    root: &mut Box<dyn Widget>,
    engine: &mut LayoutEngine,
    ctx: &CssContext,
    theme: &ThemeManager,
    (screen_width, screen_height): (f32, f32),
    output: &mut RenderOutput<'_>,
) -> NodeId {
    // Widgets painting without a CssContext read the window scale here.
    crate::css::values::set_frame_scale_factor(ctx.scale_factor);
    // The theme's family/weight/optical sizing drive the text shaper. A
    // change bumps the font revision, so the layout below is measured again.
    crate::text::layout::TextLayout::set_font_settings(theme.font_settings());
    let reduced = theme.reduced_motion();
    engine.reduced_motion = Some(reduced);
    // The behavior under reduced motion (short fade or jump) the
    // components of this thread read; a plain store, nothing per widget.
    crate::core::animation::set_reduced_motion_policy(theme.reduced_motion_policy());
    // The policy is a global signal, pushed to the tree when it changes or
    // when widgets were mounted since the last push, not on every frame.
    if engine.motion_push_needed(reduced) {
        root.set_reduced_motion(reduced);
        crate::core::dirty::invalidate_ticks();
    }

    // Theme scopes inside derive their theme from this one in layout.
    super::begin_layout_frame(theme);
    let ctx = ctx
        .with_ui_metrics(theme.ui_metrics())
        .with_direction(theme.text_direction())
        .with_glass_slots(theme.glass_slots())
        .with_scroll_edges(theme.scroll_edges())
        .with_state_layers(theme.state_layers())
        .with_motion(theme.motion())
        .with_effects(theme.interaction_effects())
        .with_styled_states(theme.styled_state_slots())
        .with_locale(crate::locale::Locale::of_theme(theme))
        // Safe areas and keyboard for `env()` and the viewport units.
        .with_env(engine.css_env(screen_width, screen_height));
    // A paint-only frame. Every widget is retained and clean, and the
    // engine still holds the converged layout for this size and context: nothing
    // below can have moved, so the layout traversals (layout, geometry map,
    // prepare, boxes) are skipped and only paint walks the tree.
    let reused = if root.layout_clean() {
        engine.reuse_frame(&ctx, screen_width, screen_height)
    } else {
        None
    };
    engine.last_layout_ms = 0.0;
    engine.last_layout_parts = crate::layout::LayoutParts::default();
    let root_node = match reused {
        Some(node) => {
            engine.stabilization = crate::layout::engine::LayoutStabilization {
                solves: 0,
                converged: true,
                failure: None,
            };
            node
        }
        None => {
            let started = crate::time::Instant::now();
            let node = layout_widget_tree(root, engine, &ctx, screen_width, screen_height);
            engine.last_layout_ms = started.elapsed().as_secs_f64() * 1000.0;
            if engine.stabilization.converged {
                engine.record_frame(node, &ctx);
            }
            node
        }
    };
    if !engine.stabilization.converged {
        output.instances.clear();
        output.text_commands.clear();
        output.overlay_instances.clear();
        output.overlay_text.clear();
        output.hit_boxes.clear();
        output.box_map.clear();
        crate::core::interaction::outside_press::clear_root(root.id());
        if let Some(scene) = &mut output.scene {
            scene.clear();
        }
        if let Some(scene) = &mut output.overlay_scene {
            scene.clear();
        }
        if let Some(cache) = output.paint_cache.as_deref_mut() {
            cache.invalidate();
        }
        return root_node;
    }

    // When no widget was marked since the last paint and the layout was
    // reused, the buffers of the previous frame are still exact: nothing is
    // walked, generated or copied.
    let screen = [screen_width.to_bits(), screen_height.to_bits()];
    let epoch = crate::core::paint_cache::PaintEpoch {
        theme_revision: theme.revision(),
        engine: engine.id(),
        flat: true,
    };
    // Marks are counted per thread; a window whose own tree saw none
    // of them (another window on the thread changed) is still at rest.
    let marks_now = crate::core::dirty::marks();
    let window_at_rest = match (reused, output.paint_cache.as_deref()) {
        (Some(node), Some(cache)) => {
            let origin = Point { x: 0.0, y: 0.0 };
            engine.get_layout_rect(node, origin).is_some_and(|rect| {
                let screen_rect = LayoutRect::new(0.0, 0.0, screen_width, screen_height);
                let root_clean = root.dirty_flags().is_some_and(|f| !f.subtree_dirty());
                cache.window_at_rest(root.id(), rect, screen_rect, root_clean)
            })
        }
        _ => false,
    };
    // Why the previous frame cannot be reused (counted below, only
    // when the frame is not skipped).
    let repaint = output.paint_cache.as_deref().and_then(|cache| {
        cache.repaint_reason(epoch, screen, marks_now, reused.is_none(), window_at_rest)
    });
    if let (Some(node), Some(cache)) = (reused, output.paint_cache.as_deref_mut()) {
        let marks_settled = window_at_rest || cache.marks_after() == marks_now;
        if let Some(last) = cache.frame_valid(epoch, screen, marks_settled, true) {
            let scene_len = output.scene.as_ref().map(|s| s.len());
            let overlay_len = output.overlay_scene.as_ref().map(|s| s.len());
            if last.root_node == node && last.scene_intact(scene_len, overlay_len) {
                output.overlay_instances.truncate(last.overlay_instances);
                output.overlay_text.truncate(last.overlay_text);
                // An ordered frame keeps the commands it left in the
                // scenes; a flat frame never uses them.
                if !last.ordered {
                    if let Some(scene) = &mut output.scene {
                        scene.clear();
                    }
                    if let Some(scene) = &mut output.overlay_scene {
                        scene.clear();
                    }
                }
                cache.note_frame_skipped();
                return node;
            }
        }
    }
    if let (Some(reason), Some(cache)) = (repaint, output.paint_cache.as_deref_mut()) {
        cache.note_repaint(reason);
    }

    // Query AFTER layout: DynamicView may have mounted an effect this frame.
    let ordered = !output.ordered_effects_only || root.requires_ordered_paint();
    // Ordered scenes keep the full paint path; only flat frames retain paint.
    let flat_cache = output.paint_cache.is_some() && !ordered;
    match output.paint_cache.as_deref_mut() {
        Some(cache) if !ordered => {
            cache.begin(
                epoch,
                output.instances,
                output.text_commands,
                output.hit_boxes,
            );
        }
        Some(cache) => {
            cache.invalidate();
            output.instances.clear();
            output.text_commands.clear();
        }
        None => {
            output.instances.clear();
            output.text_commands.clear();
        }
    }
    output.overlay_instances.clear();
    output.overlay_text.clear();
    output.hit_boxes.clear();
    output.box_map.clear();
    if let Some(scene) = &mut output.scene {
        scene.clear();
    }
    if let Some(scene) = &mut output.overlay_scene {
        scene.clear();
    }

    let inactive_scene = if ordered { None } else { output.scene.take() };
    let inactive_overlays = if ordered {
        None
    } else {
        output.overlay_scene.take()
    };
    walk_window(
        root.as_ref(),
        root_node,
        engine,
        theme,
        (screen_width, screen_height),
        output,
        flat_cache,
    );
    if !ordered {
        output.scene = inactive_scene;
        output.overlay_scene = inactive_overlays;
    }
    if let Some(scene) = &mut output.scene {
        crate::scene::paint::resolve_geometry(scene, theme);
    }
    if let Some(scene) = &mut output.overlay_scene {
        crate::scene::paint::resolve_geometry(scene, theme);
    }
    let last = crate::core::paint_cache::LastFrame {
        root_node,
        screen,
        overlay_instances: output.overlay_instances.len(),
        overlay_text: output.overlay_text.len(),
        ordered,
        scene: output.scene.as_ref().map_or(0, |s| s.len()),
        overlay_scene: output.overlay_scene.as_ref().map_or(0, |s| s.len()),
    };
    if let Some(cache) = output.paint_cache.as_deref_mut() {
        if flat_cache {
            cache.finish(last, crate::core::dirty::marks());
        } else if output.scene.is_some() && output.overlay_scene.is_some() {
            // An ordered frame is reused whole too (see
            // `PaintCache::finish_ordered`); only with both scenes, where its
            // commands are kept.
            cache.finish_ordered(epoch, last, crate::core::dirty::marks());
        }
    }
    // A frame was really painted (skipped frames returned above): age the text caches.
    crate::text::layout::TextLayout::end_frame();
    root_node
}

/// The paint walk of a whole window over the layout the engine holds, into
/// empty buffers.
pub(super) fn walk_window(
    root: &dyn Widget,
    root_node: NodeId,
    engine: &LayoutEngine,
    theme: &ThemeManager,
    (screen_width, screen_height): (f32, f32),
    output: &mut RenderOutput<'_>,
    retained: bool,
) {
    let screen_rect = LayoutRect::new(0.0, 0.0, screen_width, screen_height);
    // One numbered paint pass per real walk; a widget the walk
    // never reaches (culled by its parent) reads as not visible afterwards.
    FLOATING_OVERLAY.with(|f| f.set(false));
    MODAL_OVERLAYS.with(|m| m.borrow_mut().clear());
    crate::core::visibility::begin_paint_pass(engine.id());
    // The outside-press watches are rebuilt by every walk, like the hit boxes.
    crate::core::interaction::outside_press::begin_walk(root.id());
    // The window is the outermost stacking context: what is raised
    // outside any other lands at the end of the base layer.
    // The buffers of the stack live in the paint cache between frames.
    output.swap_raised_with_cache();
    {
        let mut window = RaisedScope::new(&mut *output, true);
        render_widget_recursive(
            root,
            root_node,
            engine,
            Point { x: 0.0, y: 0.0 },
            (screen_rect, screen_rect),
            theme,
            &mut window,
            PaintLink::default(),
        );
    }
    output.swap_raised_with_cache();
    crate::core::visibility::end_paint_pass();
    crate::core::interaction::outside_press::end_walk();
    raise_modal_overlays(output);
    let flag = theme.corner_geometry().shader_flag();
    // With retained paint the base instances were fixed when generated (copied
    // ones already carry the flag), so only the overlay is walked.
    let fix_base = !retained;
    let base: &mut [GpuPrimitiveInstance] = if fix_base { output.instances } else { &mut [] };
    for instance in base.iter_mut().chain(output.overlay_instances.iter_mut()) {
        instance.inherit_corner_geometry(flag);
    }
}

/// Resolve a complete tree without painting or advancing time. Also used for MDI subtrees.
pub fn layout_widget_tree(
    root: &mut Box<dyn Widget>,
    engine: &mut LayoutEngine,
    ctx: &CssContext,
    screen_width: f32,
    screen_height: f32,
) -> NodeId {
    layout_widget_tree_in(root, engine, ctx, screen_width, screen_height, false)
}

iron_thread_store::thread_store! {
    static LAYOUT_RUN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The layout run of this thread. It changes at every layout of a
/// tree ([`layout_widget_tree_in`], once per host frame and window); the
/// passes of one run (the fixed point of `prepare_layout`, up to 16) share
/// it. A widget that must do something at most once per frame (mount one
/// staggered block) compares runs, not wall-clock gaps: a gap says nothing
/// about frames on a loaded machine or in a long layout.
pub fn layout_run() -> u64 {
    LAYOUT_RUN.with(std::cell::Cell::get)
}

iron_thread_store::thread_store! {
    /// The root whose layout runs now on this thread (the outermost one: an
    /// MDI subtree laid out inside keeps its window's root).
    static LAYOUT_ROOT: std::cell::Cell<Option<WidgetId>> = const { std::cell::Cell::new(None) };
}

/// The root whose layout ([`layout_widget_tree_in`]) runs now on this
/// thread, if any: the window a request made during the layout belongs to
/// (a deferred focus request is kept for that window's layouts).
pub(crate) fn layout_root() -> Option<WidgetId> {
    LAYOUT_ROOT.with(std::cell::Cell::get)
}

/// Marks `root` as the root being laid out until dropped, unless an outer
/// layout already marked its own.
struct LayoutRootScope(Option<WidgetId>);

impl LayoutRootScope {
    fn enter(root: WidgetId) -> Self {
        let outer = LAYOUT_ROOT.with(|r| {
            let outer = r.get();
            if outer.is_none() {
                r.set(Some(root));
            }
            outer
        });
        Self(outer)
    }
}

impl Drop for LayoutRootScope {
    fn drop(&mut self) {
        LAYOUT_ROOT.with(|r| r.set(self.0));
    }
}

/// Starts a new layout run without a layout: for code that drives
/// `prepare_layout` itself (tests, headless hosts).
pub fn begin_layout_run() {
    LAYOUT_RUN.with(|run| run.set(run.get().wrapping_add(1)));
}

/// [`layout_widget_tree`] where the root sits in a column of exactly
/// `screen_width × screen_height` when `fill` is set, as the only child of its
/// slot: it stretches across and a growing root (`flex_grow`) fills the
/// height, instead of collapsing to its content height (a fullscreen child).
pub fn layout_widget_tree_in(
    root: &mut Box<dyn Widget>,
    engine: &mut LayoutEngine,
    ctx: &CssContext,
    screen_width: f32,
    screen_height: f32,
    fill: bool,
) -> NodeId {
    begin_layout_run();
    let _root_scope = LayoutRootScope::enter(root.id());
    let mut root_node;
    // The engine's map, with the room the last layout left in it.
    let mut geometry = std::mem::take(&mut engine.geometry);
    let mut clock = crate::layout::engine::PartClock::start();
    engine.stabilization = crate::layout::engine::LayoutStabilization::default();
    engine.embedded.clear();
    engine.set_direction(ctx.is_rtl());
    // Gone if this layout fails: the map it leaves is no longer whole.
    let mut collected = engine.collected.take();
    loop {
        engine.still_contents = 0;
        moved_boxes::forget();
        engine.begin_pass(Some(ctx.ui_metrics));
        root_node = root.laid_out(engine, ctx);
        // The system areas pad the slot the root sits in, so every
        // rectangle below (paint, hit test, accessibility) comes out offset.
        let [top, right, bottom, left] = if engine.covers_safe_area() {
            [0.0; 4]
        } else {
            engine.safe_area()
        };
        let padded = top + right + bottom + left > 0.0;
        // A root container that scrolls its excess (`Overflow::Auto`,
        // the default) is capped at the frame: what used to be cut by the
        // window edge now scrolls inside the root. Its children keep their
        // sizes; only the root box stops at the frame.
        {
            let scrolls = root
                .as_any()
                .downcast_ref::<FlexContainer>()
                .is_some_and(|c| {
                    matches!(
                        c.style.overflow,
                        crate::layout::Overflow::Auto | crate::layout::Overflow::Scroll
                    )
                });
            if scrolls {
                if let Some(mut style) = engine.node_style(root_node) {
                    let cap = |current: crate::layout::Length, limit: f32| match current {
                        crate::layout::Length::Points(v) if v <= limit => current,
                        _ => crate::layout::Length::Points(limit.max(0.0)),
                    };
                    style.max_size.width = cap(style.max_size.width, screen_width - left - right);
                    style.max_size.height =
                        cap(style.max_size.height, screen_height - top - bottom);
                    let _ = engine.set_style(root_node, style);
                }
            }
        }
        let target = if fill || padded {
            let mut style = crate::css::flexbox::FlexDivStyle::col()
                .with_width(crate::css::values::CssValue::Px(screen_width))
                .with_height(crate::css::values::CssValue::Px(screen_height));
            if !fill {
                // Like a root on its own: content size, not stretched.
                style.align_items = Some(crate::layout::AlignItems::FlexStart);
            }
            if padded {
                style.padding_top = crate::css::values::CssValue::Px(top);
                style.padding_right = crate::css::values::CssValue::Px(right);
                style.padding_bottom = crate::css::values::CssValue::Px(bottom);
                style.padding_left = crate::css::values::CssValue::Px(left);
            }
            let slot = engine
                .create_flex_node(&style, ctx)
                .unwrap_or_else(|_| engine.fallback_leaf_node());
            let _ = engine.set_children(slot, &[root_node]);
            slot
        } else {
            root_node
        };
        engine.stabilization.solves += 1;
        clock.end(|parts| &mut parts.build);
        if engine
            .compute_layout(target, screen_width, screen_height)
            .is_err()
        {
            engine.stabilization.failure = Some(crate::layout::engine::LayoutFailure::Computation);
            engine.geometry = geometry;
            return root_node;
        }
        clock.end(|parts| &mut parts.solve);
        // What the last layout left holds but for what changed since. Not in
        // a second pass: a widget laid out in the first one has not been
        // handed its box, and here it is no longer among those laid out.
        let last = collected
            .take()
            .filter(|_| engine.stabilization.solves == 1);
        let since = last.as_ref().map(moved_boxes::Collected::run);
        let moved = last.and_then(|last| {
            moved_boxes::move_boxes(root.as_ref(), root_node, engine, &mut geometry, last)
        });
        if moved.is_some() {
            engine.note_boxes_moved();
        }
        collected = Some(moved.unwrap_or_else(|| {
            geometry.clear();
            let mut found = moved_boxes::Collected::new(root.id(), root_node, engine);
            collect_layout_geometry(
                root.as_ref(),
                root_node,
                engine,
                Point { x: 0.0, y: 0.0 },
                &mut geometry,
                &mut found,
                since,
                false,
            );
            found
        }));
        clock.end(|parts| &mut parts.geometry);
        let settled = !root.prepare_layout(&geometry);
        clock.end(|parts| &mut parts.prepare);
        if settled {
            engine.stabilization.converged = true;
            break;
        }
        // Bounded fixed point inside ONE host call; no intermediate frame is painted.
        if engine.stabilization.solves >= 16 {
            engine.stabilization.failure = Some(crate::layout::engine::LayoutFailure::PassLimit);
            engine.geometry = geometry;
            return root_node;
        }
    }
    root.update_layout_boxes(&geometry);
    clock.end(|parts| &mut parts.boxes);
    engine.last_layout_parts = clock.parts();
    engine.embedded.clear();
    root.collect_layout_diagnostics(&mut engine.embedded);
    engine.geometry = geometry;
    engine.collected = collected;

    root_node
}

/// The boxes of `widget` and below. What nothing happened to since the layout
/// `since` is not visited after it (see [`moved_boxes`]).
#[allow(clippy::too_many_arguments)]
fn collect_layout_geometry(
    widget: &dyn Widget,
    node: NodeId,
    engine: &mut LayoutEngine,
    origin: Point,
    boxes: &mut LayoutBoxes,
    found: &mut moved_boxes::Collected,
    since: Option<u32>,
    shared: bool,
) {
    let rect = engine.get_layout_rect(node, origin).unwrap_or_default();
    found.visit(widget);
    if boxes.insert(widget.id(), rect).is_some() && !shared {
        report_duplicate_id(widget.id());
    }
    let (shift_x, shift_y) = widget.child_paint_offset();
    for (index, child) in widget.children().iter().enumerate() {
        let wrapped = shares_node(widget, child.as_ref());
        let (node, origin) = if wrapped {
            (node, origin)
        } else {
            let Some(node) = engine.child_at(node, index) else {
                report_layout_children_mismatch(widget, index);
                break;
            };
            (
                node,
                Point {
                    x: rect.x + shift_x,
                    y: rect.y + shift_y,
                },
            )
        };
        if let Some(since) = since.filter(|_| !wrapped) {
            moved_boxes::pass_over(child.as_ref(), node, since, engine);
        }
        let child = child.as_ref();
        collect_layout_geometry(child, node, engine, origin, boxes, found, since, wrapped);
    }
}

iron_thread_store::thread_store! {
    static PAINT_CULLING: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Whether the paint walk skips drawing a widget whose box, with a
/// margin for what a widget draws around it, is wholly outside its clip. On
/// by default; per thread, as a window's widgets live on one.
///
/// Off, every widget draws as before, shown or not. That is for telling
/// whether something missing on screen was left out by this (a widget that
/// draws far from its own box and should say so with
/// [`Widget::renders_out_of_sight`]), and for tests that read what a page
/// builds rather than what shows.
pub fn set_paint_culling(on: bool) {
    PAINT_CULLING.with(|c| c.set(on));
}

/// Whether [`set_paint_culling`] is on.
pub fn paint_culling() -> bool {
    PAINT_CULLING.with(std::cell::Cell::get)
}

/// How far outside its own box a widget may draw and still be seen: shadows,
/// focus rings, outlines, badges. A widget whose box is farther than this
/// from its clip is not asked to draw.
const PAINT_MARGIN: f32 = 96.0;

/// Whether nothing of a widget at `rect` can show under `clip`: the clip is
/// empty (an ancestor that clips its children is itself out of sight), or
/// `rect`, grown by [`PAINT_MARGIN`], is wholly outside it. False for a box
/// that is not a number anywhere: when in doubt, draw.
fn outside_clip(rect: LayoutRect, clip: LayoutRect) -> bool {
    clip.is_empty()
        || rect.x - PAINT_MARGIN >= clip.x + clip.width
        || rect.x + rect.width + PAINT_MARGIN <= clip.x
        || rect.y - PAINT_MARGIN >= clip.y + clip.height
        || rect.y + rect.height + PAINT_MARGIN <= clip.y
}

/// Whether `child` is the inner widget of a transparent wrapper: it reports
/// the wrapper's id, and the wrapper's layout node is the child's own (see
/// [`Widget::visit_children`]), so walks reuse that node and origin instead
/// of descending to the node's first child.
pub(super) fn shares_node(widget: &dyn Widget, child: &dyn Widget) -> bool {
    child.id() == widget.id()
}

/// Distinct repeated ids reported; past it, the remaining ones go unreported
/// so a list built with one repeated literal does not push real faults out
/// of the bounded fault log.
const DUPLICATE_REPORTS: usize = 8;

/// Records a `layout_children_mismatch` fault once per widget type:
/// the widget has more children than its layout node, so the children from
/// `index` on get no box (and the earlier ones may sit in boxes meant for
/// other nodes). Geometry is matched by position: the node a widget returns
/// from `layout` must hold one child node per child widget, in order;
/// decoration nodes go after them, or the widget uses padding instead.
fn report_layout_children_mismatch(widget: &dyn Widget, index: usize) {
    static SEEN: std::sync::Mutex<Option<std::collections::HashSet<&'static str>>> =
        std::sync::Mutex::new(None);
    let name = widget.widget_type_name();
    let first = SEEN
        .lock()
        .map(|mut seen| seen.get_or_insert_with(Default::default).insert(name))
        .unwrap_or(false);
    if first {
        #[cfg(debug_assertions)]
        eprintln!("iron: {name} has more children than layout nodes (from child {index})");
        iron_engine_runtime::observe::record_fault(
            "layout_children_mismatch",
            format!(
                "{name} #{} has {} children but its layout node has {index}: children are matched to layout nodes by position, so from child {index} on they get no box; return one node per child, in order",
                widget.id().0,
                widget.children().len()
            ),
        );
    }
}

/// Records a `duplicate_widget_id` fault the first time `id` is seen twice
/// in one tree (the walk repeats every frame; one report is enough), for the
/// first [`DUPLICATE_REPORTS`] ids.
fn report_duplicate_id(id: WidgetId) {
    static SEEN: std::sync::Mutex<Option<std::collections::HashSet<u64>>> =
        std::sync::Mutex::new(None);
    let first = SEEN
        .lock()
        .map(|mut seen| {
            let seen = seen.get_or_insert_with(Default::default);
            seen.len() < DUPLICATE_REPORTS && seen.insert(id.0)
        })
        .unwrap_or(false);
    if first {
        #[cfg(debug_assertions)]
        eprintln!("iron: duplicate widget id {} in one tree", id.0);
        iron_engine_runtime::observe::record_fault(
            "duplicate_widget_id",
            format!(
                "two widgets of one tree share id {}: focus, hover, capture and accessibility mix them up; give each its own id (another keyed key, or WidgetId::next)",
                id.0
            ),
        );
    }
}

/// What a widget is painted under.
#[derive(Clone, Copy, Default)]
pub(crate) struct PaintLink<'a> {
    /// Marks of the nearest retained widget above.
    flags: Option<&'a DirtyFlags>,
    /// Something above is transformed or composited as a group.
    transformed: bool,
    /// Whose record in the paint cache is the one of the widget right above.
    above: Option<crate::core::paint_cache::Owner>,
}

// The link to the parent is threaded with the walk, next to the clip.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_widget_recursive(
    widget: &dyn Widget,
    node: NodeId,
    engine: &LayoutEngine,
    origin: Point,
    clipping: (LayoutRect, LayoutRect),
    theme: &ThemeManager,
    output: &mut RenderOutput<'_>,
    link: PaintLink<'_>,
) -> bool {
    #[cfg(feature = "inspector")]
    {
        use super::timing;
        if timing::recording() {
            return timing::scope(
                timing::Phase::Paint,
                || (widget.id(), widget.widget_type_name()),
                || {
                    render_widget_untimed(
                        widget, node, engine, origin, clipping, theme, output, link,
                    )
                },
            );
        }
    }
    render_widget_untimed(widget, node, engine, origin, clipping, theme, output, link)
}

/// [`render_widget_recursive`] without the time of the component recorded.
#[allow(clippy::too_many_arguments)]
fn render_widget_untimed(
    widget: &dyn Widget,
    node: NodeId,
    engine: &LayoutEngine,
    origin: Point,
    clipping: (LayoutRect, LayoutRect),
    theme: &ThemeManager,
    output: &mut RenderOutput<'_>,
    link: PaintLink<'_>,
) -> bool {
    let paint_flags = widget.dirty_flags();
    engine.note_painted(paint_flags.is_some_and(|f| f.is_dirty(Dirty::PAINT | Dirty::TEXT)));
    let (clip, viewport) = clipping;
    let rect = engine
        .get_layout_rect(node, origin)
        .unwrap_or(LayoutRect::new(0.0, 0.0, 0.0, 0.0));
    let matrix = widget.paint_transform(rect);
    let effects = widget.paint_effects();
    let opacity = widget.paint_opacity();
    let opacity = if opacity.is_finite() {
        opacity.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let projection = widget.paint_projection(rect);
    let moved = matrix != crate::scene::Affine2::IDENTITY || opacity < 1.0;
    let transformed = moved || projection.is_some();
    let widget_clip = child_clip(widget, matrix, rect, clip);
    // Marks below this widget tell the nearest retained ancestor, and a
    // clean subtree painted whole last frame, in the same place, is copied
    // whole (instances, text, hit boxes, rectangles) without walking it.
    let PaintLink {
        flags: parent_flags,
        transformed: transformed_above,
        above,
    } = link;
    let id = widget.id();
    let level = match above {
        Some((above, level)) if above == id => level.saturating_add(1),
        _ => 0,
    };
    let owner = (id, level);
    // An effect group is composited as a whole, like a transform:
    // its subtree is never copied piecemeal from the flat paint cache.
    let under_transform = transformed_above || transformed || effects.is_some();
    if let (Some(flags), Some(parent)) = (paint_flags, parent_flags) {
        flags.link_parent(parent);
    }
    let subtree_cacheable =
        !under_transform && output.scene.is_none() && output.overlay_scene.is_none();
    if subtree_cacheable && paint_flags.is_some_and(|f| !f.subtree_dirty()) {
        if let Some(cache) = output.paint_cache.as_deref_mut() {
            if let Some(entry) = cache.reusable_subtree(owner, rect, clip) {
                cache.copy_subtree(
                    owner,
                    entry,
                    output.instances,
                    output.text_commands,
                    output.hit_boxes,
                    output.box_map,
                );
                return true;
            }
            // Out of sight before and after a move (a scroll): nothing in it
            // drew and nothing will, so only its boxes move.
            if let Some((entry, bounds)) = cache.quiet_subtree(owner, rect) {
                if paint_culling() && outside_clip(bounds, clip) {
                    cache.move_subtree(
                        owner,
                        entry,
                        (rect, bounds, clip),
                        output.hit_boxes,
                        output.box_map,
                    );
                    return true;
                }
            }
        }
    }
    if let Some(flags) = paint_flags {
        flags.enter_paint();
    }
    // A theme scope paints itself and its subtree with its own theme.
    let scoped = widget.scoped_theme(theme);
    let theme = scoped.as_deref().unwrap_or(theme);
    let box_start = output
        .paint_cache
        .as_deref()
        .map_or(0, crate::core::paint_cache::PaintCache::box_log_len);
    let drawn_start = output
        .paint_cache
        .as_deref()
        .map_or(0, crate::core::paint_cache::PaintCache::drawn);
    let hit_start = output.hit_boxes.len();
    let watch_start = crate::core::interaction::outside_press::walk_len();
    // A transformed subtree records its boxes in a map of its own,
    // merged back once transformed, instead of snapshotting every key above.
    let outer_boxes = transformed.then(|| std::mem::take(&mut *output.box_map));
    let scene_start = output.scene.as_ref().map_or(0, |s| s.len());
    let overlay_start = output.overlay_scene.as_ref().map_or(0, |s| s.len());

    if widget.is_hit_testable() {
        output.hit_boxes.push(WidgetHitBox {
            geometry: None,
            id: widget.id(),
            rect,
            clip,
            z_layer: widget.z_layer(),
            is_focusable: widget.is_focusable(),
        });
    }

    output.box_map.insert(widget.id(), rect);
    if let Some(cache) = output.paint_cache.as_deref_mut() {
        cache.log_box(widget.id(), rect);
    }

    let p_start = output.instances.len();
    let t_start = output.text_commands.len();
    let (subtree_instances, subtree_text) = (p_start, t_start);
    // A clean retained widget in a flat frame copies what it drew last
    // frame (same rectangle, clip, theme and layout pass) instead of drawing again.
    let retainable =
        !transformed && output.scene.is_none() && paint_flags.is_some() && widget.retains_paint();
    // A widget wholly outside its clip draws nothing that shows, so
    // it is not asked to draw: scrolling a long page costs what is near the
    // viewport, not the page. It is still walked (children may reach out of
    // its box, and overlays, boxes and hit boxes are as before). Not under a
    // transform, where the box is not where the widget ends up, and not a
    // widget that asked to be drawn anyway (`Widget::renders_out_of_sight`).
    let culled = !under_transform
        && outside_clip(rect, clip)
        && paint_culling()
        && !widget.renders_out_of_sight();
    let mut reused = culled;
    if culled {
        // Count the widgets paint culling skipped.
        if let Some(cache) = output.paint_cache.as_deref_mut() {
            cache.note_culled();
        }
    }
    if !culled && retainable && !paint_flags.is_some_and(|f| f.is_dirty(Dirty::PAINT | Dirty::TEXT))
    {
        if let Some(cache) = output.paint_cache.as_deref_mut() {
            if let Some((instances, text)) = cache.reusable(owner, rect, clip) {
                cache.copy_range((output.instances, instances), (output.text_commands, text));
                reused = true;
            }
        }
    }
    if !culled {
        if let Some(cache) = output.paint_cache.as_deref_mut() {
            cache.note_drawn();
        }
    }
    if !reused {
        widget.render(rect, clip, theme, output.instances);
        widget.render_text(rect, clip, theme, output.text_commands);
        if let Some(cache) = output.paint_cache.as_deref_mut() {
            cache.note_rendered();
        }
    }
    if let Some(flags) = paint_flags {
        flags.clear(Dirty::PAINT | Dirty::TEXT);
    }
    // What was not drawn has nothing to copy next time.
    if retainable && !culled {
        if let Some(cache) = output.paint_cache.as_deref_mut() {
            cache.record(
                owner,
                rect,
                clip,
                p_start..output.instances.len(),
                t_start..output.text_commands.len(),
                !reused,
            );
        }
    }
    // Reused paint already carries the flag it was stamped with. The flag is
    // the one of the theme the widget paints with (its scope's), with or
    // without a cache: the stamp at the end of the walk only fills what is
    // still unset.
    let corner = (!reused).then(|| theme.corner_geometry().shader_flag());
    finish_paint(
        corner,
        output.instances.get_mut(p_start..).unwrap_or_default(),
        output.text_commands.get(t_start..).unwrap_or_default(),
        output.scene.as_deref_mut(),
        |scene, instances, text| {
            widget.ordered_paint(rect, clip, theme, instances, text, false, scene);
        },
    );

    // A stacking context collects the raised paint of its subtree and
    // draws it after the subtree (CSS: transforms, opacity and effect
    // groups make one too, so raised paint is composited with them).
    let stacking = widget.is_stacking_context() || transformed || effects.is_some();
    let mut scope = RaisedScope::new(&mut *output, stacking);
    // Index the layout children instead of cloning their Vec per node.
    let (shift_x, shift_y) = widget.child_paint_offset();
    let mut children_cacheable = true;
    for (index, child) in widget.children().iter().enumerate() {
        let (child_node, child_origin) = if shares_node(widget, child.as_ref()) {
            (node, origin)
        } else {
            let Some(child_node) = engine.child_at(node, index) else {
                children_cacheable = false;
                break;
            };
            (
                child_node,
                Point {
                    x: rect.x + shift_x,
                    y: rect.y + shift_y,
                },
            )
        };
        children_cacheable &= render_widget_recursive(
            child.as_ref(),
            child_node,
            engine,
            child_origin,
            (widget_clip, viewport),
            theme,
            &mut scope,
            PaintLink {
                flags: paint_flags.or(parent_flags),
                transformed: under_transform,
                above: Some(owner),
            },
        );
    }

    let raised_end = (scope.instances.len(), scope.text_commands.len());
    drop(scope);
    let own_raised = emit_raised(widget, rect, clip, theme, output, stacking);
    // Raised paint left for an ancestor, or drawn now from state that is
    // not part of the retained paint, is not copied with the subtree.
    let no_raised =
        !own_raised && raised_end == (output.instances.len(), output.text_commands.len());

    // Top post-render layer (drawn over all children and text of the base layer)
    let overlay_clip = if widget.overlay_uses_window_viewport() {
        if widget_clip.width > 0.0 && widget_clip.height > 0.0 {
            viewport
        } else {
            widget_clip
        }
    } else {
        clip
    };
    let p_start = output.overlay_instances.len();
    let t_start = output.overlay_text.len();
    let s_start = output.overlay_scene.as_ref().map_or(0, |s| s.len());
    widget.render_overlay(rect, overlay_clip, theme, output.overlay_instances);
    widget.render_overlay_text(rect, overlay_clip, theme, output.overlay_text);
    note_floating_overlay(
        rect,
        output.overlay_instances.get(p_start..).unwrap_or_default(),
        output.overlay_text.get(t_start..).unwrap_or_default(),
    );
    // The overlay takes the corner geometry of the scope it is painted in;
    // the stamp at the end of the walk only fills what is still unset.
    finish_paint(
        Some(theme.corner_geometry().shader_flag()),
        output
            .overlay_instances
            .get_mut(p_start..)
            .unwrap_or_default(),
        output.overlay_text.get(t_start..).unwrap_or_default(),
        output.overlay_scene.as_deref_mut(),
        |scene, instances, text| {
            widget.ordered_paint(rect, overlay_clip, theme, instances, text, true, scene);
        },
    );
    let overlay_marks = (output.hit_boxes.len(), output.box_map.len());
    let overlay_watches = crate::core::interaction::outside_press::walk_len();
    #[cfg(debug_assertions)]
    let check = crate::core::keyboard::begin_focus_parts_check();
    widget.collect_overlay_hit_boxes(rect, overlay_clip, output.hit_boxes, output.box_map);
    #[cfg(debug_assertions)]
    check.finish(
        widget,
        output.hit_boxes.get(overlay_marks.0..).unwrap_or_default(),
    );
    // An outside-press watch is registered by the walk: a subtree that
    // holds one is never copied from the paint cache (the copy would drop it).
    let watched = crate::core::interaction::outside_press::walk_len() != overlay_watches;
    let above_modals = widget.overlay_above_modals();
    if widget.overlay_is_modal() || above_modals {
        MODAL_OVERLAYS.with(|m| {
            m.borrow_mut().push(ModalSpan {
                // Above every modal: last in the raise order.
                order: if above_modals {
                    u64::MAX
                } else {
                    widget.modal_stamp()
                },
                instances: p_start..output.overlay_instances.len(),
                text: t_start..output.overlay_text.len(),
                scene: s_start..output.overlay_scene.as_ref().map_or(0, |s| s.len()),
                hits: overlay_marks.0..output.hit_boxes.len(),
            });
        });
    }
    let no_overlay = p_start == output.overlay_instances.len()
        && t_start == output.overlay_text.len()
        && overlay_marks == (output.hit_boxes.len(), output.box_map.len())
        && !watched;
    let subtree_whole = subtree_cacheable
        && retainable
        && children_cacheable
        && no_overlay
        && no_raised
        && (widget.children().is_empty() || widget.paint_subtree_cacheable());
    if subtree_whole {
        if let Some(cache) = output.paint_cache.as_deref_mut() {
            cache.record_subtree(
                owner,
                rect,
                clip,
                subtree_instances..output.instances.len(),
                subtree_text..output.text_commands.len(),
                (hit_start, output.hit_boxes),
                box_start..cache.box_log_len(),
                drawn_start,
            );
        }
    }
    // The base paint of the widget and its children (not its
    // overlays) becomes one effect group, inside its transform scope.
    if let (Some(effects), Some(scene)) = (effects, &mut output.scene) {
        if !effects.is_identity() && scene.len() > scene_start {
            let commands = scene.drain(scene_start..).collect();
            scene.push(crate::scene::PaintCommand::Effects {
                rect,
                effects: effects.clone(),
                commands,
            });
        }
    }
    if let Some(outer) = outer_boxes {
        let place = projection.unwrap_or_default().then(matrix);
        transform_geometry(
            place,
            clip,
            output.hit_boxes.get_mut(hit_start..).unwrap_or_default(),
            output.box_map,
            None,
        );
        crate::core::interaction::outside_press::transform_since(watch_start, place);
        let inner = std::mem::replace(&mut *output.box_map, outer);
        output.box_map.extend(inner);
        for (scene, start) in [
            (&mut output.scene, scene_start),
            (&mut output.overlay_scene, overlay_start),
        ] {
            if let Some(scene) = scene {
                let mut commands: Vec<_> = scene.drain(start..).collect();
                if projection.is_some() && !commands.is_empty() {
                    commands = vec![crate::scene::PaintCommand::Effects {
                        rect,
                        effects: std::sync::Arc::new(crate::scene::GroupEffects {
                            projection,
                            ..Default::default()
                        }),
                        commands,
                    }];
                }
                scene.push(crate::scene::PaintCommand::Transform {
                    matrix,
                    clip,
                    opacity,
                    commands,
                });
            }
        }
    }
    subtree_whole
}

/// Raised paint ([`Widget::render_raised`]) of one stacking context,
/// waiting for the end of its subtree.
#[derive(Debug, Default)]
struct RaisedPaint {
    instances: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    scene: Vec<crate::scene::PaintCommand>,
}

/// The open stacking contexts of a walk, innermost last. The levels keep
/// their buffers (`depth` says how many are open), and a window keeps the
/// stack in its paint cache between frames, so raising paint does not
/// allocate at rest. A walk without a paint cache (an embedded subtree, a
/// panel painted by the host) lends its own with
/// [`RenderOutput::swap_raised`].
#[derive(Debug, Default)]
pub struct RaisedStack {
    depth: usize,
    levels: Vec<RaisedPaint>,
}

/// Appends the paint of one widget to an ordered scene.
type OrderPaint =
    fn(&mut Vec<crate::scene::PaintCommand>, &[GpuPrimitiveInstance], &[TextDrawCommand]);

/// What every paint path does after a widget drew `instances` and `text`
/// (the part it added): stamps the corner geometry the cache needs (`corner`
/// is the flag, `None` when it is stamped elsewhere) and, when the frame
/// keeps an ordered scene, appends the paint to it through `order`.
fn finish_paint(
    corner: Option<f32>,
    instances: &mut [GpuPrimitiveInstance],
    text: &[TextDrawCommand],
    scene: Option<&mut Vec<crate::scene::PaintCommand>>,
    order: impl FnOnce(
        &mut Vec<crate::scene::PaintCommand>,
        &[GpuPrimitiveInstance],
        &[TextDrawCommand],
    ),
) {
    if let Some(flag) = corner {
        for instance in instances.iter_mut() {
            instance.inherit_corner_geometry(flag);
        }
    }
    if let Some(scene) = scene {
        order(scene, instances, text);
    }
}

/// Draws the raised paint of `widget`: at the current end of the base layer
/// when it is a stacking context itself (or none is open), else into the
/// innermost open one. Returns whether it raised anything.
fn emit_raised(
    widget: &dyn Widget,
    rect: LayoutRect,
    clip: LayoutRect,
    theme: &ThemeManager,
    output: &mut RenderOutput<'_>,
    stacking: bool,
) -> bool {
    let corner = Some(theme.corner_geometry().shader_flag());
    let open = if stacking {
        None
    } else {
        output
            .raised
            .depth
            .checked_sub(1)
            .filter(|d| *d < output.raised.levels.len())
    };
    let append: OrderPaint = crate::scene::paint::append_paint;
    let Some(depth) = open else {
        let (p, t) = (output.instances.len(), output.text_commands.len());
        if let Some(scene) = output.scene.as_deref_mut() {
            widget.raised_materials(rect, clip, theme, scene);
        }
        widget.render_raised(rect, clip, theme, output.instances);
        widget.render_raised_text(rect, clip, theme, output.text_commands);
        let raised = (p, t) != (output.instances.len(), output.text_commands.len());
        if raised {
            finish_paint(
                corner,
                output.instances.get_mut(p..).unwrap_or_default(),
                output.text_commands.get(t..).unwrap_or_default(),
                output.scene.as_deref_mut(),
                append,
            );
        }
        return raised;
    };
    let ordered = output.scene.is_some();
    let Some(level) = output.raised.levels.get_mut(depth) else {
        return false;
    };
    let (p, t) = (level.instances.len(), level.text.len());
    if ordered {
        widget.raised_materials(rect, clip, theme, &mut level.scene);
    }
    widget.render_raised(rect, clip, theme, &mut level.instances);
    widget.render_raised_text(rect, clip, theme, &mut level.text);
    let raised = (p, t) != (level.instances.len(), level.text.len());
    if raised {
        finish_paint(
            corner,
            level.instances.get_mut(p..).unwrap_or_default(),
            level.text.get(t..).unwrap_or_default(),
            ordered.then_some(&mut level.scene),
            append,
        );
    }
    raised
}

/// The clip of the children of `widget`, in the space they are laid out in.
///
/// A widget that does not clip lets them paint past its box (a shadow, a
/// glow) also while it is transformed: the clip from above goes through the
/// inverse of `matrix`, and the transform scope cuts exactly by it later.
pub(crate) fn child_clip(
    widget: &dyn Widget,
    matrix: crate::scene::Affine2,
    rect: LayoutRect,
    clip: LayoutRect,
) -> LayoutRect {
    match (
        matrix == crate::scene::Affine2::IDENTITY,
        widget.clips_children(),
    ) {
        (true, true) => clip.intersect(rect),
        (true, false) => clip,
        (false, true) => rect,
        (false, false) => crate::scene::Projective2::from(matrix)
            .inverse()
            .and_then(|back| back.bounds(clip))
            .unwrap_or(rect),
    }
}

/// Places the hit boxes `hits` of a panel painted through `matrix` (a dialog
/// that grows out of a button): the pointer and the focus ring find it where
/// it is drawn. The panel maps its events back with
/// [`DomEvent::through`](crate::js::events::DomEvent::through).
pub fn place_hit_boxes(matrix: crate::scene::Affine2, clip: LayoutRect, hits: &mut [WidgetHitBox]) {
    if matrix != crate::scene::Affine2::IDENTITY {
        transform_geometry(matrix.into(), clip, hits, &mut LayoutBoxes::default(), None);
    }
}

pub(crate) fn transform_geometry(
    place: crate::scene::Projective2,
    clip: LayoutRect,
    hits: &mut [WidgetHitBox],
    boxes: &mut LayoutBoxes,
    // Boxes to leave untouched; None transforms every box in `boxes`.
    existing: Option<&std::collections::HashSet<WidgetId>>,
) {
    for hit in hits {
        let geometry = hit
            .geometry
            .get_or_insert_with(|| crate::core::interaction::HitGeometry {
                matrix: Default::default(),
                clips: Vec::new(),
            });
        geometry.matrix = geometry.matrix.then(place);
        for c in &mut geometry.clips {
            c.transform = c.transform.then(place);
        }
        geometry.clips.push(crate::scene::TransformClip {
            rect: clip,
            transform: Default::default(),
        });
        if geometry.matrix.inverse().is_none() || geometry.clips.len() > 32 {
            hit.clip = LayoutRect::default();
        }
    }
    for (id, rect) in boxes {
        if !existing.is_some_and(|existing| existing.contains(id)) {
            *rect = place
                .inverse()
                .and_then(|_| place.bounds(*rect))
                .unwrap_or_default();
        }
    }
}

/// Helper to dispatch a DOM event downward through the widget tree.
pub fn dispatch_event_to_tree(
    root: &mut Box<dyn Widget>,
    node: NodeId,
    engine: &LayoutEngine,
    origin: Point,
    event: &DomEvent,
) -> EventResponse {
    let rect = engine.get_layout_rect(node, origin).unwrap_or_default();
    let (shift_x, shift_y) = root.child_paint_offset();
    let root_id = root.id();
    let children = root.children_mut();

    let mut response = EventResponse::Ignored;
    for (index, child) in children.iter_mut().enumerate() {
        let (child_node, child_origin) = if child.id() == root_id {
            (node, origin)
        } else {
            let Some(child_node) = engine.child_at(node, index) else {
                break;
            };
            (
                child_node,
                Point {
                    x: rect.x + shift_x,
                    y: rect.y + shift_y,
                },
            )
        };
        let res = dispatch_event_to_tree(child, child_node, engine, child_origin, event);
        if res == EventResponse::Consumed {
            return EventResponse::Consumed;
        }
        if res == EventResponse::Handled {
            response = EventResponse::Handled;
        }
    }

    let root_res = root.handle_event(event, rect);
    if root_res == EventResponse::Consumed {
        EventResponse::Consumed
    } else if root_res == EventResponse::Handled || response == EventResponse::Handled {
        EventResponse::Handled
    } else {
        EventResponse::Ignored
    }
}

iron_thread_store::thread_store! {
    static FLOATING_OVERLAY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Overlay output of the open modals painted in the current walk.
    static MODAL_OVERLAYS: std::cell::RefCell<Vec<ModalSpan>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// What one open modal ([`Widget::overlay_is_modal`]) added to the overlay
/// buffers. Spans of different modals never overlap: a widget's overlay is
/// emitted after its whole subtree.
struct ModalSpan {
    order: u64,
    instances: std::ops::Range<usize>,
    text: std::ops::Range<usize>,
    scene: std::ops::Range<usize>,
    hits: std::ops::Range<usize>,
}

/// Moves `spans` (disjoint) to the end of `items`, in the order given, each
/// keeping its own order inside.
fn move_to_end<T>(items: &mut Vec<T>, spans: &[std::ops::Range<usize>]) {
    let mut slot: Vec<Option<T>> = items.drain(..).map(Some).collect();
    let mut moved = Vec::new();
    for span in spans {
        for item in slot.get_mut(span.clone()).into_iter().flatten() {
            if let Some(v) = item.take() {
                moved.push(v);
            }
        }
    }
    items.extend(slot.into_iter().flatten());
    items.extend(moved);
}

/// Open modals sit above every non-modal overlay, the last opened on top
/// ([`Widget::modal_stamp`]). Their overlay paint moves to the end of the
/// overlay buffers in open order, and their hit boxes are lifted, modal by
/// modal, above everything below them. Hit boxes keep their indices: the
/// paint cache copies them by range.
fn raise_modal_overlays(output: &mut RenderOutput<'_>) {
    let mut spans = MODAL_OVERLAYS.with(|m| std::mem::take(&mut *m.borrow_mut()));
    if spans.is_empty() {
        return;
    }
    spans.sort_by_key(|s| s.order);
    let ranges =
        |f: fn(&ModalSpan) -> std::ops::Range<usize>| -> Vec<_> { spans.iter().map(f).collect() };
    move_to_end(output.overlay_instances, &ranges(|s| s.instances.clone()));
    move_to_end(output.overlay_text, &ranges(|s| s.text.clone()));
    if let Some(scene) = output.overlay_scene.as_deref_mut() {
        move_to_end(scene, &ranges(|s| s.scene.clone()));
    }
    let hits = &mut *output.hit_boxes;
    let in_any = |i: usize| spans.iter().any(|s| s.hits.contains(&i));
    let mut floor = hits
        .iter()
        .enumerate()
        .filter(|(i, _)| !in_any(*i))
        .map(|(_, h)| h.z_layer)
        .max();
    for span in &spans {
        let Some(slice) = hits.get_mut(span.hits.clone()) else {
            continue;
        };
        let Some(low) = slice.iter().map(|h| h.z_layer).min() else {
            continue;
        };
        let lift = floor.map_or(0, |f| f.saturating_add(1).saturating_sub(low));
        for hit in slice.iter_mut() {
            hit.z_layer = hit.z_layer.saturating_add(lift);
        }
        floor = slice.iter().map(|h| h.z_layer).max().max(floor);
    }
}

/// Overlay content drawn outside the widget that drew it (a popover panel, a
/// menu, a tooltip) floats above the page. Decorations kept inside their own
/// widget, such as overlay scrollbars, do not count.
fn note_floating_overlay(
    rect: LayoutRect,
    instances: &[GpuPrimitiveInstance],
    text: &[TextDrawCommand],
) {
    if instances.is_empty() && text.is_empty() {
        return;
    }
    const SLACK: f32 = 1.0;
    let (x0, y0) = (rect.x - SLACK, rect.y - SLACK);
    let (x1, y1) = (rect.x + rect.width + SLACK, rect.y + rect.height + SLACK);
    let outside_box = |b: [f32; 4]| b[0] < x0 || b[1] < y0 || b[0] + b[2] > x1 || b[1] + b[3] > y1;
    let floating = instances.iter().any(|i| outside_box(i.bounds))
        || text
            .iter()
            .any(|t| t.x < x0 || t.x > x1 || t.baseline_y < y0 || t.baseline_y > y1);
    if floating {
        FLOATING_OVERLAY.with(|f| f.set(true));
    }
}

/// `true` when the last frame painted on this thread had overlay content
/// outside the widget that drew it: an open popover, menu, tooltip or
/// dropdown floating above the page. In-place overlay decorations (such as
/// scrollbars) do not count. A frame reused without a paint walk keeps the
/// previous answer. Hosts use it to hide native child pages (WebView), which
/// would otherwise cover the floating content.
pub fn floating_overlay_painted() -> bool {
    FLOATING_OVERLAY.with(std::cell::Cell::get)
}

#[cfg(test)]
mod take_widget_tests {
    use super::*;

    #[cfg_attr(feature = "inspector", track_caller)]
    fn leaf() -> FlexContainer {
        FlexContainer::new(FlexDivStyle::default())
    }

    #[test]
    fn take_widget_moves_a_nested_child_out_and_leaves_the_placeholder() {
        let inner = leaf();
        let wanted = inner.id();
        let middle = leaf().with_child(inner);
        let mut root = leaf().with_child(leaf()).with_child(middle);
        let root_id = root.id();
        let mut made = None;
        let taken = take_widget(&mut root, wanted, || {
            let stand_in = leaf();
            made = Some(stand_in.id());
            Box::new(stand_in)
        });
        assert_eq!(taken.map(|w| w.id()), Some(wanted));
        assert!(find_widget(&root, wanted).is_none());
        assert!(made.is_some_and(|stand_in| find_widget(&root, stand_in).is_some()));
        // The root itself and absent ids are not taken; no placeholder is built.
        assert!(take_widget(&mut root, root_id, || Box::new(leaf())).is_none());
        assert!(take_widget(&mut root, wanted, || Box::new(leaf())).is_none());
    }

    #[test]
    fn take_widget_if_leaves_a_refused_widget_in_place() {
        let inner = leaf();
        let wanted = inner.id();
        let mut root = leaf().with_child(inner);
        assert!(take_widget_if(&mut root, wanted, |_| false, || Box::new(leaf())).is_none());
        assert!(find_widget(&root, wanted).is_some());
        let taken = take_widget_if(
            &mut root,
            wanted,
            |w| w.as_any().is::<FlexContainer>(),
            || Box::new(leaf()),
        );
        assert_eq!(taken.map(|w| w.id()), Some(wanted));
    }
}

#[cfg(test)]
mod env_tests {
    use super::*;
    use crate::css::values::CssValue;

    struct Frame {
        engine: LayoutEngine,
        boxes: LayoutBoxes,
    }

    impl Frame {
        fn draw(&mut self, root: &mut Box<dyn Widget>) {
            let (mut p, mut t, mut op, mut ot, mut hits) =
                (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
            self.boxes.clear();
            let mut output =
                RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut hits, &mut self.boxes);
            let ctx = CssContext::new(400.0, 800.0);
            render_widget_tree(
                root,
                &mut self.engine,
                &ctx,
                &ThemeManager::default(),
                400.0,
                800.0,
                &mut output,
            );
        }
        fn height(&self, id: WidgetId) -> Option<f32> {
            self.boxes.get(&id).map(|r| r.height)
        }
    }

    /// Two widgets of one tree with the same id are a fault (focus,
    /// hover, capture and accessibility would mix them up); it is reported
    /// once, not on every frame.
    #[test]
    fn a_repeated_widget_id_in_a_tree_is_a_fault_reported_once() {
        let same = WidgetId(0x0BAD_1D00);
        let mut col = FlexContainer::col();
        col.add_child(FlexContainer::col().with_id(same));
        col.add_child(FlexContainer::col().with_id(same));
        let mut root: Box<dyn Widget> = Box::new(col);
        let mut frame = Frame {
            engine: LayoutEngine::new(),
            boxes: LayoutBoxes::default(),
        };
        let mine = || {
            iron_engine_runtime::observe::faults()
                .into_iter()
                .filter(|f| f.kind == "duplicate_widget_id" && f.message.contains("195894528"))
                .count()
        };
        frame.draw(&mut root);
        assert_eq!(mine(), 1, "the repeated id is reported");
        frame.draw(&mut root);
        assert_eq!(mine(), 1, "and only once");
    }

    /// A transparent wrapper: its child's id and layout node are its own.
    #[derive(Debug)]
    struct Wrapper(Vec<Box<dyn Widget>>);

    impl Widget for Wrapper {
        fn id(&self) -> WidgetId {
            self.0.first().map_or(WidgetId(0), |c| c.id())
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            match self.0.first_mut() {
                Some(child) => child.laid_out(engine, ctx),
                None => engine.fallback_leaf_node(),
            }
        }
        fn render(
            &self,
            _: LayoutRect,
            _: LayoutRect,
            _: &ThemeManager,
            _: &mut Vec<GpuPrimitiveInstance>,
        ) {
        }
        fn children(&self) -> &[Box<dyn Widget>] {
            &self.0
        }
        fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
            &mut self.0
        }
    }

    /// A wrapper sharing its child's id and node is walked as one widget:
    /// the child keeps its own box (not its first child's), its children
    /// keep theirs, and the shared id is no duplicate.
    #[test]
    fn a_wrapper_sharing_its_childs_node_keeps_every_box() {
        let inner_id = WidgetId(0x0BAD_1D01);
        let leaf_id = WidgetId(0x0BAD_1D02);
        let mut inner = FlexContainer::col().with_id(inner_id);
        inner.style = inner.style.with_padding_all(10.0);
        let mut leaf = FlexContainer::col().with_id(leaf_id);
        leaf.style.height = CssValue::Dp(20.0);
        inner.add_child(leaf);
        let mut col = FlexContainer::col();
        col.add_child(Wrapper(vec![Box::new(inner)]));
        let mut root: Box<dyn Widget> = Box::new(col);
        let mut frame = Frame {
            engine: LayoutEngine::new(),
            boxes: LayoutBoxes::default(),
        };
        frame.draw(&mut root);
        let inner_box = frame.boxes.get(&inner_id).copied().unwrap_or_default();
        let leaf_box = frame.boxes.get(&leaf_id).copied().unwrap_or_default();
        assert_eq!(inner_box.height, 40.0, "{inner_box:?}");
        assert_eq!((leaf_box.y, leaf_box.height), (10.0, 20.0), "{leaf_box:?}");
        let duplicate = iron_engine_runtime::observe::faults()
            .into_iter()
            .any(|f| f.kind == "duplicate_widget_id" && f.message.contains("195894529"));
        assert!(!duplicate, "the wrapper and its child are one widget");
    }

    /// Hand-written ids (`WidgetId(n)` below 2^32) and counted ids live in
    /// separate ranges, so a literal id never equals one the counter gives.
    #[test]
    fn counted_ids_never_meet_hand_written_ones() {
        let id = WidgetId::next();
        assert!(id.0 >= WidgetId::FIRST_COUNTED, "{id:?}");
        assert!(!id.is_keyed());
    }

    /// `env()` and the viewport units reach the layout from the
    /// engine's safe areas and keyboard; a keyboard change lays out again
    /// only the subtree that read them, the rest keeps its retained layout.
    #[test]
    fn env_units_follow_the_engine_and_relayout_only_their_subtree() -> Result<(), String> {
        let parse = |s: &str| CssValue::parse(s).map_err(|e| e.to_string());
        let mut dynamic = FlexContainer::col();
        dynamic.style.height = parse("calc(100dvh - 2 * 16px)")?;
        dynamic.style.flex_shrink = 0.0;
        let dynamic_id = dynamic.id();
        let mut top = FlexContainer::col();
        top.style.height = parse("env(safe-area-inset-top)")?;
        top.style.flex_shrink = 0.0;
        let top_id = top.id();
        // An independent subtree: a column of fixed boxes.
        let mut still = FlexContainer::col();
        for _ in 0..4 {
            let mut leaf = FlexContainer::col();
            leaf.style.height = CssValue::Dp(10.0);
            still.add_child(leaf);
        }
        let still_id = still.id();
        let mut column = FlexContainer::col();
        column.add_child(top);
        column.add_child(still);
        let mut root_column = FlexContainer::row();
        root_column.add_child(column);
        root_column.add_child(dynamic);
        let mut root: Box<dyn Widget> = Box::new(root_column);
        let mut f = Frame {
            engine: LayoutEngine::new(),
            boxes: LayoutBoxes::default(),
        };
        f.engine.set_safe_area([24.0, 0.0, 48.0, 0.0]);
        f.draw(&mut root);
        f.draw(&mut root);
        assert_eq!(f.height(top_id), Some(24.0));
        assert_eq!(f.height(dynamic_id), Some(800.0 - 24.0 - 48.0 - 32.0));
        assert_eq!(f.height(still_id), Some(40.0));

        let before = f.engine.stats();
        f.engine.set_keyboard_inset(300.0);
        f.draw(&mut root);
        let spent = f.engine.stats().since(before);
        assert_eq!(f.height(dynamic_id), Some(800.0 - 24.0 - 300.0 - 32.0));
        assert_eq!(f.height(top_id), Some(24.0));
        // The keyboard-free subtree (the fixed column) was reused whole.
        assert!(spent.subtrees_reused >= 1, "{spent:?}");
        assert!(spent.nodes_skipped >= 5, "{spent:?}");

        // At rest: nothing is laid out again.
        f.draw(&mut root);
        let rest = f.engine.stats();
        f.draw(&mut root);
        let idle = f.engine.stats().since(rest);
        assert_eq!((idle.solves, idle.nodes_changed), (0, 0), "{idle:?}");

        f.engine.set_keyboard_inset(0.0);
        f.draw(&mut root);
        assert_eq!(f.height(dynamic_id), Some(800.0 - 24.0 - 48.0 - 32.0));
        Ok(())
    }

    #[test]
    fn the_shown_keyboard_height_is_kept_until_the_viewport_changes() {
        let mut engine = LayoutEngine::new();
        engine.set_keyboard_inset(280.0);
        assert_eq!(engine.css_env(400.0, 800.0).keyboard_shown_height, 280.0);
        engine.set_keyboard_inset(0.0);
        let env = engine.css_env(400.0, 800.0);
        assert_eq!(
            (env.keyboard_height, env.keyboard_shown_height),
            (0.0, 280.0)
        );
        // A rotation forgets it.
        assert_eq!(engine.css_env(800.0, 400.0).keyboard_shown_height, 0.0);
    }
}

#[cfg(test)]
mod culled_count_tests {
    use super::*;
    use crate::css::values::CssValue;

    /// Renders a tall column through the real walk with a paint cache
    /// and returns (widgets culled by the cache's stats, boxes outside the
    /// clip by the same rule).
    fn paint(culling: bool) -> (u64, u64) {
        let mut col = FlexContainer::col();
        for _ in 0..30 {
            let mut leaf = FlexContainer::col();
            leaf.style.width = CssValue::Dp(400.0);
            leaf.style.height = CssValue::Dp(100.0);
            leaf.style.flex_shrink = 0.0;
            col.add_child(leaf);
        }
        let mut root: Box<dyn Widget> = Box::new(col);
        let mut engine = LayoutEngine::new();
        let mut boxes: LayoutBoxes = LayoutBoxes::default();
        let (mut p, mut t, mut op, mut ot, mut hits) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut cache = crate::core::paint_cache::PaintCache::new();
        let before = cache.stats();
        set_paint_culling(culling);
        {
            let mut output =
                RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut hits, &mut boxes);
            output.paint_cache = Some(&mut cache);
            render_widget_tree(
                &mut root,
                &mut engine,
                &CssContext::new(400.0, 800.0),
                &ThemeManager::default(),
                400.0,
                800.0,
                &mut output,
            );
        }
        set_paint_culling(true);
        let screen = LayoutRect::new(0.0, 0.0, 400.0, 800.0);
        let outside = boxes.values().filter(|r| outside_clip(**r, screen)).count();
        (cache.stats().since(before).widgets_culled, outside as u64)
    }

    #[test]
    fn widgets_culled_counts_exactly_the_widgets_left_out() {
        let (culled, outside) = paint(true);
        assert!(outside > 0, "the tree must reach past the clip");
        assert_eq!(culled, outside);
        assert_eq!(paint(false).0, 0, "nothing is culled with culling off");
    }
}

/// The ring a widget names for a focusable `id` that it paints but that is
/// not a widget of its own (a toast inside the toast host): the first widget
/// of the tree that answers [`Widget::focus_ring_of`] for `id`, asked with
/// the theme of the scope it sits in.
pub fn find_focus_ring_of(
    root: &dyn Widget,
    id: WidgetId,
    rect: LayoutRect,
    theme: &ThemeManager,
) -> Option<FocusRing> {
    find_focus_ring_scoped(root, id, rect, theme).map(|(ring, _)| ring)
}

/// [`find_focus_ring_of`] with the theme scope the answering widget sits in
/// (`None` when it is the window's theme), so the host can paint the stroke
/// with the same colors. Every widget on the way down applies its
/// [`Widget::scoped_theme`], as painting does.
pub fn find_focus_ring_scoped(
    root: &dyn Widget,
    id: WidgetId,
    rect: LayoutRect,
    theme: &ThemeManager,
) -> Option<(FocusRing, Option<std::rc::Rc<ThemeManager>>)> {
    fn walk(
        widget: &dyn Widget,
        id: WidgetId,
        rect: LayoutRect,
        inherited: &ThemeManager,
        scoped: Option<std::rc::Rc<ThemeManager>>,
    ) -> Option<(FocusRing, Option<std::rc::Rc<ThemeManager>>)> {
        let scoped = widget.scoped_theme(inherited).or(scoped);
        let current = scoped.as_deref().unwrap_or(inherited);
        if let Some(ring) = widget.focus_ring_of(id, rect, current) {
            return Some((ring, scoped));
        }
        let mut found = None;
        widget.visit_semantic_children(&mut |child| {
            found = walk(child, id, rect, current, scoped.clone());
            if found.is_some() {
                std::ops::ControlFlow::Break(())
            } else {
                std::ops::ControlFlow::Continue(())
            }
        });
        found
    }
    walk(root, id, rect, theme, None)
}

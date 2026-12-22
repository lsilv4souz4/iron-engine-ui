//! Structure of `Md3CommandPalette` and the widget implementation.

use super::*;
use iron_engine_core::layout::engine::LayoutBoxes;

/// Command palette. See the module.
///
/// ```
/// use iron_components::widgets::command_palette::{Command, CommandRegistry, Md3CommandPalette};
/// use iron_engine_core::core::widget::FlexContainer;
/// let registry = CommandRegistry::new();
/// registry.register(Command::new("file.save", "Salvar")).ok();
/// let mut palette = Md3CommandPalette::new(FlexContainer::col(), registry);
/// palette.open();
/// palette.set_query("slv");
/// assert_eq!(palette.results().len(), 1);
/// ```
pub struct Md3CommandPalette {
    pub(super) modal: Md3Modal,
    pub(super) controller: ModalController,
    pub(super) registry: CommandRegistry,
    pub(super) sources: Vec<Rc<dyn PaletteSource>>,
    pub(super) state: Rc<RefCell<PaletteState>>,
    pub(super) open_chords: Vec<KeyChord>,
    pub(super) platform: KeyPlatform,
    pub(super) input_id: WidgetId,
    pub(super) list_id: WidgetId,
    pub(super) was_open: bool,
    pub(super) announced: Option<usize>,
    pub(super) on_run: Option<RunCallback>,
    pub(super) list_height: f32,
    /// Label and placeholder of the field instead of the locale's.
    pub(super) field_text: Option<(String, String)>,
    pub(super) strings: &'static UiStrings,
}

impl std::fmt::Debug for Md3CommandPalette {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3CommandPalette")
            .field("open", &self.is_open())
            .field("registry", &self.registry)
            .field("sources", &self.sources.len())
            .field("open_chords", &self.open_chords)
            .finish_non_exhaustive()
    }
}

impl Widget for Md3CommandPalette {
    fn id(&self) -> WidgetId {
        self.modal.id()
    }
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.modal.paint_effects()
    }
    fn cursor_at(
        &self,
        point: ::iron_engine_core::core::coords::LogicalPoint,
        rect: ::iron_engine_core::layout::engine::LayoutRect,
    ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
        self.modal.cursor_at(point, rect)
    }
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        self.modal.dirty_flags()
    }
    fn retained_layout(&self) -> bool {
        self.modal.retained_layout()
    }
    fn layout_clean(&self) -> bool {
        self.modal.layout_clean()
    }
    /// The palette wraps the whole app, so the root is idle only when
    /// it is: nothing waits for `sync` (an open or close, a query to run
    /// again, a list or active row to push, an activation) and the modal is
    /// idle. Every one of those is left by an event or a setter, which mark
    /// the modal (the controller through the modal's own watch).
    fn tick_idle(&self) -> bool {
        let pending = {
            let state = self.state.borrow();
            state.requery || state.list_stale || state.active_stale || state.activate.is_some()
        };
        // Closed, `sync` leaves the query for the next open.
        self.controller.is_open() == self.was_open
            && !(self.was_open && pending)
            && self.modal.tick_idle()
    }
    fn requires_ordered_paint(&self) -> bool {
        self.modal.requires_ordered_paint()
    }
    fn request_keyboard_reveal(&mut self, target: WidgetId) -> bool {
        self.modal.request_keyboard_reveal(target)
    }
    fn active_capture_widget(&self) -> Option<WidgetId> {
        self.modal.active_capture_widget()
    }
    fn dismiss_active_modal(&mut self) -> bool {
        let dismissed = self.modal.dismiss_active_modal();
        self.sync();
        dismissed
    }
    fn predictive_back(&mut self, progress: Option<f32>) -> bool {
        self.modal.predictive_back(progress)
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        self.strings = ctx.strings();
        self.sync_row_height(ctx.ui_metrics.components().palette.row);
        // The modal title and the list label follow the locale (only if they changed).
        let title = self.strings.palette_title;
        self.modal.set_title(title);
        let list_label = self.strings.palette_label;
        let list = self.list_id;
        with_widget(&mut self.modal, list, &mut |w| {
            if let Some(list) = w.as_any_mut().downcast_mut::<VirtualList>() {
                list.set_label(list_label);
            }
        });
        // The field label and placeholder follow the locale; rewritten only if changed.
        let (label, placeholder) = match &self.field_text {
            Some((label, placeholder)) => (label.clone(), placeholder.clone()),
            None => (
                self.strings.command_field_label.to_owned(),
                self.strings.palette_placeholder.to_owned(),
            ),
        };
        let input = self.input_id;
        with_widget(&mut self.modal, input, &mut |w| {
            if let Some(input) = w.as_any_mut().downcast_mut::<PaletteInput>() {
                if input.field.label() != label {
                    input.field.set_label(label.clone());
                }
                if input.field.placeholder() != placeholder {
                    input.field.set_placeholder(placeholder.clone());
                }
            }
        });
        self.sync();
        self.modal.laid_out(engine, ctx)
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.modal.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.modal.children_mut()
    }
    fn visit_children_mut<'a>(&'a mut self, visit: &mut dyn FnMut(&'a mut (dyn Widget + 'static))) {
        self.modal.visit_children_mut(visit);
    }
    fn semantic_children(&self) -> Vec<&dyn Widget> {
        self.modal.semantic_children()
    }
    fn keyboard_focus_scope(&self) -> Option<KeyboardFocusScope> {
        self.modal.keyboard_focus_scope()
    }
    fn overlay_uses_window_viewport(&self) -> bool {
        true
    }
    fn overlay_is_modal(&self) -> bool {
        self.modal.overlay_is_modal()
    }
    fn modal_stamp(&self) -> u64 {
        self.modal.modal_stamp()
    }
    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        self.modal.accessibility_node(rect)
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.modal.render(rect, clip, theme, out);
    }
    #[allow(clippy::too_many_arguments)]
    fn ordered_paint(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        self.modal
            .ordered_paint(rect, clip, theme, primitives, text, overlay, out);
    }
    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.modal.render_overlay(rect, clip, theme, out);
    }
    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        self.modal.render_overlay_text(rect, clip, theme, out);
    }
    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        boxes: &mut LayoutBoxes,
    ) {
        self.modal
            .collect_overlay_hit_boxes(rect, clip, hits, boxes);
    }
    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        self.modal.update_layout_boxes(boxes);
    }
    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        self.modal.prepare_layout(boxes)
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        let response = self.modal.dispatch_event_to_target(target, event, rect);
        if self.sync() && response == EventResponse::Ignored {
            return EventResponse::Handled;
        }
        response
    }
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let response = self.modal.handle_event(event, rect);
        self.sync();
        response
    }
    fn handle_global_shortcut(&mut self, event: &DomEvent, boxes: &LayoutBoxes) -> EventResponse {
        if !self.is_open() {
            if self.opens(event) {
                self.open();
                return EventResponse::Consumed;
            }
            // Global shortcuts (iron_engine_core::core::interaction): the
            // wrapped content (menu bar accelerators, window shortcuts) comes
            // before the commands' own shortcuts, so a chord in both
            // registries runs the menu item.
            let response = self.modal.handle_global_shortcut(event, boxes);
            if response != EventResponse::Ignored {
                return response;
            }
            if let Some(id) = self.registry.resolve_shortcut(event) {
                if self.registry.run(&id) {
                    if let Some(cb) = &self.on_run {
                        if let Some(command) = self.registry.get(&id) {
                            let mut item = CommandRegistry::item(
                                &Entry {
                                    title: PreparedText::default(),
                                    keywords: Vec::new(),
                                    command,
                                },
                                0,
                                self.platform,
                            );
                            item.source = 0;
                            cb(&item);
                        }
                    }
                    return EventResponse::Consumed;
                }
            }
            return EventResponse::Ignored;
        }
        self.modal.handle_global_shortcut(event, boxes)
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.modal.set_reduced_motion(reduced);
    }
    fn tick(&mut self, dt: f32) -> bool {
        let changed = self.sync();
        self.modal.tick(dt) | changed
    }
    fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.modal.set_wakeup_notifier(wakeup);
    }
    fn collect_layout_diagnostics(
        &self,
        out: &mut Vec<(
            WidgetId,
            iron_engine_core::layout::engine::LayoutStabilization,
        )>,
    ) {
        self.modal.collect_layout_diagnostics(out);
    }
}

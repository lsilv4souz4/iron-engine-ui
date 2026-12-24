//! In-app inspector (feature `inspector`).
//!
//! Shortcuts (Ctrl+Shift on Windows and Linux, Cmd+Shift on macOS):
//! - **I** turns it on and off;
//! - **P** pins the highlighted widget (or releases it);
//! - **arrows** walk the widget tree (up: parent; down: first child;
//!   left and right: siblings) and pin the result;
//! - **M** switches the panel: Elements, Tree, Performance;
//! - **L** switches the layer: none, layout boxes, focus order,
//!   contrast, repaint.
//!
//! When off, it costs one `bool` read per frame and per pointer movement,
//! and the semantic tree is still not built.

use super::*;
use crate::inspector::{
    audit_tree, check_contrast, AuditReport, ContrastIssue, FrameSummary, IdleReport, Rect,
    Severity, Snapshot, WidgetTree,
};
use iron_engine_core::core::accessibility::AccessibilityTree;
use iron_engine_core::core::diagnostics::FrameCounters;
use iron_engine_core::layout::engine::LayoutBoxes;

/// Panel shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InspectorPanel {
    /// Highlighted widget: kind, role, rectangle, states, track, findings.
    #[default]
    Elements,
    /// Slice of the widget tree around the highlighted one.
    Tree,
    /// Frame times, work of the last frame and animation owners.
    Performance,
}

impl InspectorPanel {
    fn next(self) -> Self {
        match self {
            Self::Elements => Self::Tree,
            Self::Tree => Self::Performance,
            Self::Performance => Self::Elements,
        }
    }
    fn title(self) -> &'static str {
        match self {
            Self::Elements => "Elements",
            Self::Tree => "Tree",
            Self::Performance => "Performance",
        }
    }
}

/// Layer drawn over the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InspectorOverlay {
    /// Only the highlight and the error outlines.
    #[default]
    None,
    /// Outline of every positioned widget, colored by depth.
    LayoutBoxes,
    /// Tab order number on every focusable node.
    FocusOrder,
    /// Texts below the minimum contrast (WCAG AA), with the measured ratio.
    Contrast,
    /// Widgets whose paint was generated again in the last frame.
    Repaint,
}

impl InspectorOverlay {
    fn next(self) -> Self {
        match self {
            Self::None => Self::LayoutBoxes,
            Self::LayoutBoxes => Self::FocusOrder,
            Self::FocusOrder => Self::Contrast,
            Self::Contrast => Self::Repaint,
            Self::Repaint => Self::None,
        }
    }
    fn title(self) -> &'static str {
        match self {
            Self::None => "no layer",
            Self::LayoutBoxes => "layout boxes",
            Self::FocusOrder => "focus order",
            Self::Contrast => "contrast",
            Self::Repaint => "repaint",
        }
    }
}

/// State of the main window's inspector.
#[derive(Debug, Default)]
pub(super) struct InspectorState {
    pub(super) enabled: bool,
    pub(super) panel: InspectorPanel,
    pub(super) overlay: InspectorOverlay,
    pub(super) snapshot: Snapshot,
    pub(super) widgets: WidgetTree,
    pub(super) report: AuditReport,
    pub(super) contrast: Vec<ContrastIssue>,
    pub(super) repainted: Vec<u64>,
    pub(super) frames: Vec<f32>,
    pub(super) summary: FrameSummary,
    pub(super) last_counters: Option<FrameCounters>,
    pub(super) last_work: Option<IdleReport>,
    pub(super) tick_owners: Vec<&'static str>,
    /// Widget under the cursor in the last frame.
    pub(super) hover: Option<u64>,
    /// Pinned widget; it takes priority over the `hover`.
    pub(super) pinned: Option<u64>,
    /// The inspector turned on the registry of animation owners (without telemetry).
    pub(super) owns_tick_tracking: bool,
}

/// Per-frame limits, so a huge screen does not weigh it down.
const MAX_ERROR_OUTLINES: usize = 200;
const MAX_LAYOUT_BOXES: usize = 3_000;
const MAX_FOCUS_BADGES: usize = 300;
const MAX_NODE_FINDINGS: usize = 4;
const TIMELINE_FRAMES: usize = 60;
const TREE_LINES: usize = 14;

const PANEL_WIDTH: f32 = 400.0;
const PANEL_MARGIN: f32 = 12.0;
const PANEL_PADDING: f32 = 12.0;
const LINE_HEIGHT: f32 = 18.0;
const TEXT_SIZE: u32 = 12;
const TITLE_SIZE: u32 = 13;
const CHART_HEIGHT: f32 = 48.0;
/// Scale of the frame chart: 33.3 ms (two frames at 60 Hz) at the top.
const CHART_MAX_MS: f32 = 1000.0 / 30.0;

fn rect_array(r: Rect) -> [f32; 4] {
    [r.x, r.y, r.width, r.height]
}

/// Buffers of the scene already painted, before the inspector draws.
pub(super) struct SceneView<'a> {
    pub(super) instances: [&'a [GpuPrimitiveInstance]; 2],
    pub(super) texts: [&'a [TextDrawCommand]; 2],
    pub(super) repainted: Vec<u64>,
}

impl InspectorState {
    /// The widget the panel describes.
    pub(super) fn target(&self) -> Option<u64> {
        self.pinned.or(self.hover)
    }

    fn pick(&self, point: LogicalPoint) -> Option<u64> {
        self.widgets
            .pick(point.x, point.y)
            .map(|r| r.id)
            .or_else(|| self.snapshot.pick(point.x, point.y).map(|n| n.id))
    }

    /// New snapshot from this frame's tree.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn refresh(
        &mut self,
        tree: &AccessibilityTree,
        root: &dyn Widget,
        boxes: &LayoutBoxes,
        cursor: LogicalPoint,
        scene: SceneView<'_>,
        base: [f32; 3],
        diagnostics: Option<&UiDiagnostics>,
    ) {
        self.snapshot = Snapshot::capture(tree);
        self.widgets = WidgetTree::capture(root, boxes);
        self.report = audit_tree(tree, None, crate::inspector::project_audit_config());
        self.hover = self.pick(cursor);
        if self
            .pinned
            .is_some_and(|id| self.widgets.find(id).is_none())
        {
            self.pinned = None;
        }
        self.repainted = scene.repainted;
        self.contrast = contrast_issues(scene.instances, scene.texts, base);
        if let Some(d) = diagnostics {
            let frames = d.frame_snapshot();
            let tail = frames.len().saturating_sub(TIMELINE_FRAMES);
            self.frames = frames
                .get(tail..)
                .unwrap_or(&[])
                .iter()
                .filter_map(|f| {
                    f.scene_built
                        .map(|b| b.saturating_duration_since(f.started).as_secs_f32() * 1000.0)
                })
                .collect();
            self.summary = FrameSummary::from_ms(&self.frames);
            let now = d.frame_counters();
            self.last_work = self
                .last_counters
                .map(|prev| IdleReport::between(prev, now));
            self.last_counters = Some(now);
        }
    }

    /// The pointer moved: returns whether the highlighted widget changed (asks for a frame).
    pub(super) fn pointer_moved(&mut self, point: LogicalPoint) -> bool {
        if !self.enabled || self.pinned.is_some() {
            return false;
        }
        let hover = self.pick(point);
        let changed = hover != self.hover;
        self.hover = hover;
        changed
    }

    /// Walks the widget tree from the highlighted one and pins the result.
    pub(super) fn navigate(&mut self, key: &winit::keyboard::NamedKey) -> bool {
        use winit::keyboard::NamedKey as K;
        let Some(from) = self
            .target()
            .or_else(|| self.widgets.rows.first().map(|r| r.id))
        else {
            return false;
        };
        let to = match key {
            K::ArrowUp => self.widgets.parent(from),
            K::ArrowDown => self.widgets.first_child(from),
            K::ArrowLeft => self.widgets.prev_sibling(from),
            K::ArrowRight => self.widgets.next_sibling(from),
            _ => return false,
        };
        self.pinned = Some(to.unwrap_or(from));
        true
    }
}

fn contrast_issues(
    instances: [&[GpuPrimitiveInstance]; 2],
    texts: [&[TextDrawCommand]; 2],
    base: [f32; 3],
) -> Vec<ContrastIssue> {
    // The samples are the core's, as the MCP audit reads them.
    let s = iron_engine_core::inspector::SceneSamples::from_scene(instances, texts, base);
    check_contrast(&s.texts, &s.painted, s.base)
}

/// Inspector colors, taken from the theme to follow light and dark.
struct Palette {
    accent: [f32; 4],
    accent_fill: [f32; 4],
    error: [f32; 4],
    panel: [f32; 4],
    text: [f32; 4],
    muted: [f32; 4],
    depth: [[f32; 4]; 3],
    repaint: [f32; 4],
    badge: [f32; 4],
    on_badge: [f32; 4],
}

impl Palette {
    fn from_theme(theme: &ThemeManager) -> Self {
        let s = theme.scheme();
        Self {
            accent: s.primary.to_linear_f32_rgba(),
            accent_fill: s.primary.with_alpha(48).to_linear_f32_rgba(),
            error: s.error.to_linear_f32_rgba(),
            panel: s.inverse_surface.with_alpha(242).to_linear_f32_rgba(),
            text: s.inverse_on_surface.to_linear_f32_rgba(),
            muted: s.inverse_on_surface.with_alpha(200).to_linear_f32_rgba(),
            depth: [
                s.primary.with_alpha(150).to_linear_f32_rgba(),
                s.tertiary.with_alpha(150).to_linear_f32_rgba(),
                s.secondary.with_alpha(150).to_linear_f32_rgba(),
            ],
            repaint: s.tertiary.with_alpha(80).to_linear_f32_rgba(),
            badge: s.primary.to_linear_f32_rgba(),
            on_badge: s.on_primary.to_linear_f32_rgba(),
        }
    }
}

fn outline(
    rect: [f32; 4],
    clip: [f32; 4],
    color: [f32; 4],
    fill: [f32; 4],
    width: f32,
) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds: rect,
        clip_bounds: clip,
        corner_radii: [2.0; 4], // geometry: inspector outline
        bg_color: fill,
        border_color: color,
        notch_data: [0.0, 0.0, width, 0.0],
        ..Default::default()
    }
}

fn solid(rect: [f32; 4], clip: [f32; 4], color: [f32; 4], radius: f32) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds: rect,
        clip_bounds: clip,
        corner_radii: [radius; 4],
        bg_color: color,
        border_color: color,
        ..Default::default()
    }
}

/// Text short enough to fit on one line of the panel.
fn clip_text(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Lines of the panel (text, highlight).
pub(super) fn panel_lines(state: &InspectorState) -> Vec<(String, bool)> {
    let mut lines: Vec<(String, bool)> = Vec::new();
    let pinned = if state.pinned.is_some() {
        " · pinned"
    } else {
        ""
    };
    lines.push((
        format!(
            "Inspector · {} · {}{pinned}",
            state.panel.title(),
            state.overlay.title()
        ),
        true,
    ));
    lines.push((
        "Ctrl/Cmd+Shift: I exit · P pin · arrows · M panel · L layer".to_owned(),
        false,
    ));
    match state.panel {
        InspectorPanel::Elements => elements_lines(state, &mut lines),
        InspectorPanel::Tree => tree_lines(state, &mut lines),
        InspectorPanel::Performance => performance_lines(state, &mut lines),
    }
    lines
}

fn elements_lines(state: &InspectorState, lines: &mut Vec<(String, bool)>) {
    lines.push((
        format!(
            "{} widgets · {} nodes · {} errors · {} warnings · {} contrast",
            state.widgets.rows.len(),
            state.snapshot.nodes.len(),
            state.report.count(Severity::Error),
            state.report.count(Severity::Warning),
            state.contrast.len()
        ),
        false,
    ));
    let Some(id) = state.target() else {
        lines.push(("Hover over an element.".to_owned(), false));
        return;
    };
    let widget = state.widgets.find(id);
    let node = state.snapshot.find(id);
    let type_name = widget.map_or("?", |w| w.type_name);
    let role = node.map(|n| format!(" · {}", n.role)).unwrap_or_default();
    let label = node
        .and_then(|n| n.label.as_deref())
        .map(|l| format!(" \"{}\"", clip_text(l, 28)))
        .unwrap_or_default();
    lines.push((format!("{type_name} #{id}{role}{label}"), true));
    let bounds = widget.and_then(|w| w.bounds).or(node.map(|n| n.bounds));
    if let Some(b) = bounds {
        lines.push((
            format!(
                "x {:.0}  y {:.0}  ·  {:.0} × {:.0} dp",
                b.x, b.y, b.width, b.height
            ),
            false,
        ));
    }
    if let Some(w) = widget {
        let mut facts = vec![format!("{} children", w.children)];
        facts.push(
            if w.retained {
                "layout retained"
            } else {
                "rebuilt every frame"
            }
            .to_owned(),
        );
        if w.dirty_layout {
            facts.push("layout pending".to_owned());
        }
        if w.dirty_paint {
            facts.push("paint pending".to_owned());
        }
        if state.repainted.contains(&id) {
            facts.push("repainted".to_owned());
        }
        lines.push((facts.join(" · "), false));
    }
    if let Some(n) = node {
        if let Some(value) = &n.value {
            lines.push((format!("value: {}", clip_text(value, 44)), false));
        }
        let mut states = Vec::new();
        for (flag, name) in [
            (n.focusable, "focusable"),
            (n.focused, "focused"),
            (n.disabled, "disabled"),
            (n.hidden, "hidden"),
        ] {
            if flag {
                states.push(name);
            }
        }
        if !states.is_empty() {
            lines.push((states.join(" · "), false));
        }
    } else {
        lines.push((
            "no accessibility node (container or decoration)".to_owned(),
            false,
        ));
    }
    let path: Vec<&str> = state.widgets.path(id).iter().map(|r| r.type_name).collect();
    let tail = path.len().saturating_sub(4);
    let prefix = if tail > 0 { "… › " } else { "" };
    lines.push((
        format!("{prefix}{}", path.get(tail..).unwrap_or(&[]).join(" › ")),
        false,
    ));
    let findings: Vec<_> = state
        .report
        .findings
        .iter()
        .filter(|f| f.node == id)
        .collect();
    for f in findings.iter().take(MAX_NODE_FINDINGS) {
        lines.push((
            format!(
                "[{}] {}: {}",
                f.severity.as_str(),
                f.rule.code(),
                clip_text(&f.message, 40)
            ),
            false,
        ));
    }
    if findings.len() > MAX_NODE_FINDINGS {
        lines.push((
            format!("… and {} more", findings.len() - MAX_NODE_FINDINGS),
            false,
        ));
    }
}

fn tree_lines(state: &InspectorState, lines: &mut Vec<(String, bool)>) {
    let target = state.target();
    let rows = state.widgets.window(target, TREE_LINES);
    if rows.is_empty() {
        lines.push(("Empty tree.".to_owned(), false));
        return;
    }
    let min_depth = rows.iter().map(|r| r.depth).min().unwrap_or(0);
    for r in rows {
        let mark = if Some(r.id) == target { "▸ " } else { "  " };
        let indent = "  ".repeat((r.depth - min_depth).min(12));
        let flags = format!(
            "{}{}",
            if r.dirty_layout { " ·L" } else { "" },
            if state.repainted.contains(&r.id) {
                " ·P"
            } else {
                ""
            }
        );
        lines.push((
            format!("{mark}{indent}{} #{}{flags}", r.type_name, r.id),
            Some(r.id) == target,
        ));
    }
    lines.push((
        "▸ highlighted · L layout pending · P repainted".to_owned(),
        false,
    ));
}

fn performance_lines(state: &InspectorState, lines: &mut Vec<(String, bool)>) {
    if state.last_counters.is_none() {
        lines.push((
            "No UiDiagnostics: use WinitApp::with_diagnostics.".to_owned(),
            false,
        ));
        return;
    }
    lines.push((
        "CPU per frame (start until the scene is ready)".to_owned(),
        true,
    ));
    lines.push((state.summary.line(), false));
    match &state.last_work {
        Some(work) if !work.is_idle() => {
            let parts: Vec<String> = work
                .moved
                .iter()
                .take(6)
                .map(|(n, v)| format!("{n} +{v}"))
                .collect();
            lines.push((
                "Work since the inspector's previous frame:".to_owned(),
                true,
            ));
            lines.push((clip_text(&parts.join(" · "), 64), false));
        }
        Some(_) => lines.push(("No work since the previous frame.".to_owned(), false)),
        None => {}
    }
    lines.push((
        format!(
            "{} widgets repainted in the last frame",
            state.repainted.len()
        ),
        false,
    ));
    if state.tick_owners.is_empty() {
        lines.push(("No animation keeping frames.".to_owned(), false));
    } else {
        lines.push((
            format!("Animating: {}", state.tick_owners.join(", ")),
            false,
        ));
    }
}

fn paint_overlay(
    state: &InspectorState,
    palette: &Palette,
    clip: [f32; 4],
    instances: &mut Vec<GpuPrimitiveInstance>,
    text: &mut Vec<TextDrawCommand>,
) {
    let transparent = [0.0; 4];
    match state.overlay {
        InspectorOverlay::None => {}
        InspectorOverlay::LayoutBoxes => {
            for r in state.widgets.rows.iter().take(MAX_LAYOUT_BOXES) {
                if let Some(b) = r.bounds.filter(|b| b.width > 0.0 && b.height > 0.0) {
                    let color = palette
                        .depth
                        .get(r.depth % palette.depth.len())
                        .copied()
                        .unwrap_or(palette.accent);
                    instances.push(outline(rect_array(b), clip, color, transparent, 1.0));
                }
            }
        }
        InspectorOverlay::FocusOrder => {
            let focusable = state
                .snapshot
                .nodes
                .iter()
                .filter(|n| n.focusable && !n.hidden && !n.disabled && !n.orphan)
                .take(MAX_FOCUS_BADGES);
            for (i, n) in focusable.enumerate() {
                let b = n.bounds;
                instances.push(outline(
                    rect_array(b),
                    clip,
                    palette.accent,
                    transparent,
                    1.0,
                ));
                let badge = [b.x - 4.0, b.y - 4.0, 24.0, 18.0];
                instances.push(solid(badge, clip, palette.badge, 9.0));
                text.push(TextDrawCommand::text(
                    format!("{}", i + 1).as_str(),
                    b.x + 1.0,
                    b.y + 9.0,
                    11,
                    palette.on_badge,
                    badge,
                ));
            }
        }
        InspectorOverlay::Contrast => {
            for issue in &state.contrast {
                let r = issue.sample.rect;
                instances.push(outline(
                    rect_array(r),
                    clip,
                    palette.error,
                    transparent,
                    1.5,
                ));
                text.push(TextDrawCommand::text(
                    format!("{:.1}:1", issue.ratio).as_str(),
                    r.x,
                    r.y - 2.0,
                    10,
                    palette.error,
                    clip,
                ));
            }
        }
        InspectorOverlay::Repaint => {
            for id in &state.repainted {
                if let Some(b) = state
                    .widgets
                    .find(*id)
                    .and_then(|w| w.bounds)
                    .filter(|b| b.width > 0.0 && b.height > 0.0)
                {
                    instances.push(outline(
                        rect_array(b),
                        clip,
                        palette.repaint,
                        palette.repaint,
                        1.0,
                    ));
                }
            }
        }
    }
}

/// Draws layers, highlight and panel on top of everything.
pub(super) fn paint(
    state: &InspectorState,
    theme: &ThemeManager,
    viewport: LayoutRect,
    cursor: LogicalPoint,
    instances: &mut Vec<GpuPrimitiveInstance>,
    text: &mut Vec<TextDrawCommand>,
) {
    let palette = Palette::from_theme(theme);
    let clip = viewport.to_array();
    let transparent = [0.0; 4];
    paint_overlay(state, &palette, clip, instances, text);

    let mut error_nodes: Vec<u64> = state
        .report
        .findings
        .iter()
        .filter(|f| f.severity == Severity::Error)
        .map(|f| f.node)
        .collect();
    error_nodes.sort_unstable();
    error_nodes.dedup();
    for id in error_nodes.into_iter().take(MAX_ERROR_OUTLINES) {
        if let Some(n) = state.snapshot.find(id) {
            let b = n.bounds;
            if b.width > 0.0 && b.height > 0.0 {
                instances.push(outline(
                    rect_array(b),
                    clip,
                    palette.error,
                    transparent,
                    1.0,
                ));
            }
        }
    }

    if let Some(id) = state.target() {
        let bounds = state
            .widgets
            .find(id)
            .and_then(|w| w.bounds)
            .or_else(|| state.snapshot.find(id).map(|n| n.bounds));
        if let Some(b) = bounds {
            instances.push(outline(
                [b.x, b.y, b.width.max(1.0), b.height.max(1.0)],
                clip,
                palette.accent,
                palette.accent_fill,
                2.0,
            ));
        }
    }

    let lines = panel_lines(state);
    let chart = state.panel == InspectorPanel::Performance && !state.frames.is_empty();
    let chart_space = if chart {
        CHART_HEIGHT + PANEL_PADDING
    } else {
        0.0
    };
    let height = PANEL_PADDING * 2.0 + LINE_HEIGHT * lines.len() as f32 + chart_space;
    let width = PANEL_WIDTH
        .min(viewport.width - PANEL_MARGIN * 2.0)
        .max(120.0);
    let x = viewport.x + viewport.width - width - PANEL_MARGIN;
    let top = viewport.y + PANEL_MARGIN;
    // Dodges the cursor: with the pointer over the panel, it moves down.
    let over = cursor.x >= x && cursor.y >= top && cursor.y <= top + height;
    let y = if over {
        (viewport.y + viewport.height - height - PANEL_MARGIN).max(top)
    } else {
        top
    };
    instances.push(solid([x, y, width, height], clip, palette.panel, 12.0));
    let text_clip = [x + PANEL_PADDING, y, width - PANEL_PADDING * 2.0, height];
    let lines_len = lines.len();
    for (i, (line, strong)) in lines.into_iter().enumerate() {
        let baseline = y + PANEL_PADDING + LINE_HEIGHT * (i as f32) + 13.0;
        let (size, color) = if strong {
            (TITLE_SIZE, palette.text)
        } else {
            (TEXT_SIZE, palette.muted)
        };
        let mut cmd = TextDrawCommand::text(
            line.as_str(),
            x + PANEL_PADDING,
            baseline,
            size,
            color,
            text_clip,
        );
        if strong {
            cmd = cmd.with_weight(600);
        }
        text.push(cmd);
    }
    if chart {
        let area_x = x + PANEL_PADDING;
        let area_w = width - PANEL_PADDING * 2.0;
        let area_y = y + PANEL_PADDING + LINE_HEIGHT * lines_len as f32 + PANEL_PADDING * 0.5;
        let bar_w = area_w / TIMELINE_FRAMES as f32;
        let budget_y =
            area_y + CHART_HEIGHT * (1.0 - crate::inspector::FRAME_BUDGET_MS / CHART_MAX_MS);
        instances.push(solid(
            [area_x, budget_y, area_w, 1.0],
            clip,
            palette.muted,
            0.0,
        ));
        for (i, ms) in state.frames.iter().enumerate() {
            let h = (ms / CHART_MAX_MS).clamp(0.02, 1.0) * CHART_HEIGHT;
            let color = if *ms > crate::inspector::FRAME_BUDGET_MS {
                palette.error
            } else {
                palette.accent
            };
            instances.push(solid(
                [
                    area_x + bar_w * i as f32,
                    area_y + CHART_HEIGHT - h,
                    (bar_w - 1.0).max(1.0),
                    h,
                ],
                clip,
                color,
                0.0,
            ));
        }
    }
}

impl WinitApp {
    /// Turns the inspector on at startup (feature `inspector`).
    pub fn with_inspector(mut self, enabled: bool) -> Self {
        self.set_inspector_enabled(enabled);
        self
    }

    /// Turns the inspector on or off and asks for a frame.
    pub fn set_inspector_enabled(&mut self, enabled: bool) {
        if self.inspector.enabled == enabled {
            return;
        }
        if enabled {
            self.inspector.enabled = true;
            if self.telemetry.is_none() {
                iron_engine_core::core::dirty::set_tick_owner_tracking(true);
                self.inspector.owns_tick_tracking = true;
            }
        } else {
            if self.inspector.owns_tick_tracking && self.telemetry.is_none() {
                iron_engine_core::core::dirty::set_tick_owner_tracking(false);
            }
            self.inspector = InspectorState::default();
        }
        self.inspector_redraw();
    }

    fn inspector_redraw(&mut self) {
        if let Some(win) = &self.window {
            request_redraw(win.as_ref(), &self.diagnostics);
        }
    }

    /// Stores the animation owners of this step (called by the telemetry).
    pub(super) fn inspector_note_tick_owners(&mut self, owners: &[&'static str]) {
        if self.inspector.enabled && !owners.is_empty() {
            self.inspector.tick_owners = owners.to_vec();
        }
    }

    /// Whether the inspector is on.
    pub fn inspector_enabled(&self) -> bool {
        self.inspector.enabled
    }

    /// Semantic snapshot of the last frame with the inspector on.
    pub fn inspector_snapshot(&self) -> &Snapshot {
        &self.inspector.snapshot
    }

    /// Widget tree of the last frame with the inspector on.
    pub fn inspector_widgets(&self) -> &WidgetTree {
        &self.inspector.widgets
    }

    /// Audit of the last frame with the inspector on.
    pub fn inspector_report(&self) -> &AuditReport {
        &self.inspector.report
    }

    /// Texts below the minimum contrast in the last frame.
    pub fn inspector_contrast(&self) -> &[ContrastIssue] {
        &self.inspector.contrast
    }

    /// Widgets repainted in the last frame, before the inspector.
    pub fn inspector_repainted(&self) -> &[u64] {
        &self.inspector.repainted
    }

    /// Summary of the frame times (with `UiDiagnostics`).
    pub fn inspector_frames(&self) -> FrameSummary {
        self.inspector.summary
    }

    /// Lines of the current panel, as drawn (for tests and tools).
    pub fn inspector_panel_text(&self) -> Vec<String> {
        panel_lines(&self.inspector)
            .into_iter()
            .map(|(line, _)| line)
            .collect()
    }

    /// Widget the panel describes (pinned or under the cursor).
    pub fn inspector_target(&self) -> Option<u64> {
        self.inspector.target()
    }

    /// Current panel.
    pub fn inspector_panel(&self) -> InspectorPanel {
        self.inspector.panel
    }

    /// Switches the panel.
    pub fn set_inspector_panel(&mut self, panel: InspectorPanel) {
        self.inspector.panel = panel;
        self.inspector_redraw();
    }

    /// Current layer.
    pub fn inspector_overlay(&self) -> InspectorOverlay {
        self.inspector.overlay
    }

    /// Switches the layer.
    pub fn set_inspector_overlay(&mut self, overlay: InspectorOverlay) {
        self.inspector.overlay = overlay;
        self.inspector_redraw();
    }

    /// Pins the widget under the cursor, or releases the one that was pinned.
    pub fn inspector_toggle_pin(&mut self) {
        self.inspector.pinned = match self.inspector.pinned {
            Some(_) => None,
            None => self.inspector.hover,
        };
        self.inspector_redraw();
    }

    /// Pins a widget by id (`None` releases).
    pub fn inspector_select(&mut self, id: Option<u64>) {
        self.inspector.pinned = id;
        self.inspector_redraw();
    }

    /// Inspector shortcuts: returns `true` when the key was the inspector's.
    pub(super) fn inspector_shortcut(&mut self, key: &winit::keyboard::Key) -> bool {
        let mods = self.event_modifiers();
        if !(mods.ctrl && mods.shift) {
            return false;
        }
        let handled = match key {
            winit::keyboard::Key::Character(s) => match s.to_ascii_lowercase().as_str() {
                "i" => {
                    let enabled = !self.inspector.enabled;
                    self.set_inspector_enabled(enabled);
                    return true;
                }
                "p" if self.inspector.enabled => {
                    self.inspector_toggle_pin();
                    return true;
                }
                "m" if self.inspector.enabled => {
                    self.inspector.panel = self.inspector.panel.next();
                    true
                }
                "l" if self.inspector.enabled => {
                    self.inspector.overlay = self.inspector.overlay.next();
                    true
                }
                _ => false,
            },
            winit::keyboard::Key::Named(named) if self.inspector.enabled => {
                self.inspector.navigate(named)
            }
            _ => false,
        };
        if handled {
            self.inspector_redraw();
        }
        handled
    }
}

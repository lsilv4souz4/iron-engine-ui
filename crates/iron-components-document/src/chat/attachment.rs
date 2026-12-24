//! # Attachment card
//!
//! `Md3Attachment` shows one [`AttachmentInfo`]: a 48 dp preview (an image
//! thumbnail through `Md3Image`, a video poster frame when given, else an icon
//! chosen by MIME type or extension), the name, the size formatted in the
//! locale ([`format_file_size`]: "1,2 MB" in pt-BR, "1,2 Mo" in French) and,
//! while uploading, a `Md3LinearProgress` with "Cancel upload".
//!
//! Actions are icon buttons that appear when their callback is set: Open
//! (`attachment_open`), Download (`attachment_download`), Cancel while
//! uploading (`attachment_cancel`) and, in draft mode (inside a composer),
//! Remove (`attachment_remove`).
//!
//! Progress comes from `AttachmentInfo::progress` or, live, from
//! [`with_progress`](Md3Attachment::with_progress) (a `Prop<Option<f32>>`):
//! a change repaints the bar only. Each quarter reached (25 %, 50 %, 75 %,
//! 100 %) is announced politely, and the node's value carries the percentage.
//!
//! Accessibility: a `Group` named by the file name, valued by the size (or
//! the percentage while uploading); the buttons are in the tab order.
//!
//! Zero work at rest: nothing ticks; progress changes arrive through the bind.

use iron_engine_core::layout::engine::LayoutBoxes;
use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::color::Argb;

use iron_engine_core::core::accessibility::{
    announce, AccessibilityRole, AccessibleLive, AccessibleNode,
};
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, NumberFormat};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::model::{format_file_size, AttachmentInfo, AttachmentKind};
use iron_controls::extras::Md3LinearProgress;
use iron_controls::icon_button::Md3IconButton;
use iron_controls::image::{Fit, Md3Image};
use iron_controls::text::{Md3Text, TextOverflow};
use iron_controls::widget_kit::expressive_support::shape;
use iron_controls::widget_kit::primitives::Md3Icon;

type IdCallback = Rc<dyn Fn(&str)>;

/// A card for one attachment (see the module).
pub struct Md3Attachment {
    /// The widest the attachment gets.
    max_width: iron_engine_core::css::MaxWidth,
    id: WidgetId,
    info: AttachmentInfo,
    progress: Option<f32>,
    progress_bind: Option<Bind<Option<f32>>>,
    /// Last quarter announced (0..=4).
    announced_quarter: Option<u8>,
    draft: bool,
    on_open: Option<IdCallback>,
    on_download: Option<IdCallback>,
    on_cancel: Option<IdCallback>,
    on_remove: Option<IdCallback>,
    locale: Option<Locale>,
    size_text: String,
    /// The metrics of the theme, from the last layout.
    metrics: UiMetrics,
    assembled: bool,
    /// The progress bar is mounted (uploading when assembled).
    mounted_uploading: bool,
    preview_rect: LayoutRect,
    children: Vec<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    retained: RetainedContainer,
}

impl std::fmt::Debug for Md3Attachment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Attachment")
            .field("id", &self.id)
            .field("info", &self.info)
            .field("progress", &self.progress)
            .field("draft", &self.draft)
            .finish_non_exhaustive()
    }
}

impl Md3Attachment {
    /// A card for `info`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(info: AttachmentInfo) -> Self {
        Self {
            max_width: iron_engine_core::css::MaxWidth::dp(360.0),
            id: WidgetId::next(),
            progress: info.progress,
            info,
            progress_bind: None,
            announced_quarter: None,
            draft: false,
            on_open: None,
            on_download: None,
            on_cancel: None,
            on_remove: None,
            locale: None,
            size_text: String::new(),
            metrics: UiMetrics::default(),
            assembled: false,
            mounted_uploading: false,
            preview_rect: LayoutRect::default(),
            children: Vec::new(),
            child_node_ids: Vec::new(),
            retained: RetainedContainer::new(),
        }
    }

    with_id_builder!();

    with_max_width_builder!(
        /// The widest the attachment gets, in dp. The default is 360;
        /// `None` lets it take all the room its container gives.
        field max_width
    );

    /// Live upload progress (0..=1 while uploading, `None` when done); a
    /// signal updates the bar in place.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_progress(mut self, progress: impl Into<Prop<Option<f32>>>) -> Self {
        let (initial, bind) = progress.into().into_parts();
        self.progress = initial.map(clamp_progress);
        self.progress_bind =
            bind.map(|bind| bind.marking(self.retained.flags().clone(), Dirty::LAYOUT));
        self
    }

    /// Draft mode: the attachment sits in a composer and offers Remove.
    pub fn with_draft(mut self, draft: bool) -> Self {
        self.draft = draft;
        self
    }

    /// Open action, called with the attachment id.
    pub fn with_on_open(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.on_open = Some(Rc::new(callback));
        self
    }

    /// Download action, called with the attachment id.
    pub fn with_on_download(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.on_download = Some(Rc::new(callback));
        self
    }

    /// Cancel action while uploading, called with the attachment id.
    pub fn with_on_cancel(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.on_cancel = Some(Rc::new(callback));
        self
    }

    /// Remove action in draft mode, called with the attachment id.
    pub fn with_on_remove(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.on_remove = Some(Rc::new(callback));
        self
    }

    /// The attachment shown.
    pub fn info(&self) -> &AttachmentInfo {
        &self.info
    }

    /// Upload progress now (`None` when not uploading).
    pub fn progress(&self) -> Option<f32> {
        self.progress
    }

    /// The size as shown ("1,2 MB"), resolved in layout.
    pub fn size_text(&self) -> &str {
        &self.size_text
    }

    fn uploading(&self) -> bool {
        self.progress.is_some()
    }

    /// The preview is an icon (no image to show).
    fn icon_preview(&self) -> bool {
        self.info.preview.is_none() || self.info.kind() == AttachmentKind::File
    }

    fn percent_text(&self, progress: f32) -> String {
        NumberFormat::percent(self.locale.unwrap_or_default()).format(f64::from(progress))
    }

    fn action(icon: &'static str, label: &str, callback: &IdCallback, id: &str) -> Box<dyn Widget> {
        let callback = callback.clone();
        let id = id.to_owned();
        Box::new(
            Md3IconButton::new(icon, label)
                .with_symbol(icon)
                .with_tooltip(label)
                .with_on_click(move || callback(&id)),
        )
    }

    fn preview(&self) -> Box<dyn Widget> {
        let side = self.metrics.components().chat.attachment_preview;
        if let (false, Some(source)) = (self.icon_preview(), self.info.preview.as_ref()) {
            return Box::new(
                Md3Image::new(source.as_ref().clone())
                    .with_size(side, side)
                    .with_fit(Fit::Cover)
                    .decorative(),
            );
        }
        let icon = self.info.icon();
        let symbol = match md3_icons::find_symbol(icon) {
            Some(symbol) => Md3Icon::from_symbol(symbol),
            None => Md3Icon::from_path(""),
        };
        let side = self.metrics.components().chat.attachment_preview;
        let mut square = FlexContainer::row().with_child(
            symbol
                .with_size(24.0)
                .with_color_role(md3_design::ColorRole::OnSecondaryContainer),
        );
        square.style = FlexDivStyle::center()
            .with_width(CssValue::Dp(side))
            .with_height(CssValue::Dp(side));
        square.style.flex_shrink = 0.0;
        Box::new(square)
    }

    /// Mounts preview, texts, bar and actions (again after a language change
    /// or when the upload starts or ends).
    fn assemble(&mut self) {
        if self.assembled {
            return;
        }
        self.assembled = true;
        self.mounted_uploading = self.uploading();
        let strings = self.locale.unwrap_or_default().strings();
        let mut texts = FlexContainer::col();
        texts.style = FlexDivStyle::col().with_gap(2.0).with_flex_grow(1.0);
        texts.style.flex_shrink = 1.0;
        texts.style.min_width = CssValue::Dp(0.0);
        texts.add_child(
            Md3Text::new(self.info.name.clone())
                .with_role(TypeRole::TitleSmall)
                .with_overflow(TextOverflow::Ellipsis),
        );
        if !self.size_text.is_empty() {
            texts.add_child(
                Md3Text::new(self.size_text.clone())
                    .with_role(TypeRole::BodySmall)
                    .with_color_role(md3_design::ColorRole::OnSurfaceVariant),
            );
        }
        if let Some(progress) = self.progress {
            texts.add_child(Md3LinearProgress::determined(progress));
        }
        let mut actions = FlexContainer::row();
        actions.style =
            FlexDivStyle::row().with_align_items(iron_engine_core::layout::AlignItems::Center);
        actions.style.flex_shrink = 0.0;
        let id = self.info.id.as_str();
        if self.uploading() {
            if let Some(cb) = &self.on_cancel {
                actions.add_child_box(Self::action("close", strings.attachment_cancel, cb, id));
            }
        } else {
            if let Some(cb) = &self.on_open {
                actions.add_child_box(Self::action("open_in_new", strings.attachment_open, cb, id));
            }
            if let Some(cb) = &self.on_download {
                actions.add_child_box(Self::action(
                    "download",
                    strings.attachment_download,
                    cb,
                    id,
                ));
            }
        }
        if self.draft {
            if let Some(cb) = &self.on_remove {
                actions.add_child_box(Self::action("delete", strings.attachment_remove, cb, id));
            }
        }
        self.children = vec![self.preview(), Box::new(texts), Box::new(actions)];
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Applies a new progress value: moves the bar, announces each quarter,
    /// and remounts when the upload starts or ends.
    pub(super) fn set_progress(&mut self, progress: Option<f32>) {
        let progress = progress.map(clamp_progress);
        if progress == self.progress {
            return;
        }
        let finished = self.progress.is_some() && progress.is_none();
        self.progress = progress;
        if self.uploading() != self.mounted_uploading {
            self.assembled = false;
        } else if let Some(value) = progress {
            if let Some(bar) = self.progress_bar_mut() {
                bar.set_progress(Some(value));
            }
            self.retained.mark(Dirty::PAINT);
        }
        let reached = match progress {
            Some(value) => Some((value * 4.0).floor() as u8),
            None if finished => Some(4),
            None => None,
        };
        if let Some(quarter) = reached {
            if self.announced_quarter.is_none_or(|q| quarter > q) {
                self.announced_quarter = Some(quarter);
                let text = format!(
                    "{}: {}",
                    self.info.name,
                    self.percent_text(f32::from(quarter) * 0.25)
                );
                announce(text, AccessibleLive::Polite);
            }
        }
        if finished {
            self.announced_quarter = None;
        }
    }

    fn progress_bar_mut(&mut self) -> Option<&mut Md3LinearProgress> {
        self.children
            .get_mut(1)?
            .children_mut()
            .iter_mut()
            .find_map(|c| c.as_any_mut().downcast_mut::<Md3LinearProgress>())
    }

    fn flex_style(&self) -> FlexDivStyle {
        let mut style = FlexDivStyle::row()
            .with_gap(12.0)
            .with_padding_all(8.0)
            .with_align_items(iron_engine_core::layout::AlignItems::Center);
        self.max_width.apply(&mut style);
        style.min_width = CssValue::Dp(0.0);
        style.flex_shrink = 1.0;
        style
    }
}

fn clamp_progress(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

impl Widget for Md3Attachment {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        !self.progress_bind.as_ref().is_some_and(Bind::has_pending)
            && self.retained.clean(&self.children)
    }

    fn tick_idle(&self) -> bool {
        self.retained.idle(&self.children)
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.progress_bind.as_ref(), &wake);
        for child in &mut self.children {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        if self.metrics.components().chat != ctx.ui_metrics.components().chat {
            // The preview is sized when mounted: mount it again for the new theme.
            self.assembled = false;
        }
        self.metrics = ctx.ui_metrics;
        if self.locale != Some(ctx.locale) {
            self.locale = Some(ctx.locale);
            self.size_text = self
                .info
                .size
                .map(|bytes| format_file_size(bytes, ctx.locale))
                .unwrap_or_default();
            self.assembled = false;
        }
        if let Some(progress) = self.progress_bind.as_ref().and_then(Bind::take) {
            self.set_progress(progress);
        }
        self.assemble();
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
            let node = child.laid_out(engine, ctx);
            self.child_node_ids.push(node);
        }
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &self.child_node_ids);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let scheme = theme.scheme();
        out.push(shape(
            rect,
            clip,
            iron_controls::widget_kit::style::corners(
                theme,
                md3_design::tokens::CornerRole::Medium,
                0.0,
            ),
            scheme.surface_container_highest,
            Argb::TRANSPARENT,
            0.0,
        ));
        // Tonal square behind an icon preview.
        if self.icon_preview() && self.preview_rect.width > 0.0 {
            out.push(shape(
                self.preview_rect,
                clip,
                [8.0; 4],
                scheme.secondary_container,
                Argb::TRANSPARENT,
                0.0,
            ));
        }
    }

    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        self.preview_rect = self
            .children
            .first()
            .and_then(|c| boxes.get(&c.id()).copied())
            .unwrap_or_default();
        for child in &mut self.children {
            child.update_layout_boxes(boxes);
        }
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let value = match self.progress {
            Some(progress) => self.percent_text(progress),
            None => self.size_text.clone(),
        };
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
                .with_label(self.info.name.clone())
                .with_value(value)
                .with_busy(self.uploading()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::core::accessibility::take_announcements;
    use iron_engine_core::core::graph::Signal;
    use iron_engine_core::core::widget::tick_child;
    use iron_engine_core::js::events::DomEvent;
    use std::cell::RefCell;

    fn lay_out(card: &mut Md3Attachment, locale: Locale) {
        let mut engine = LayoutEngine::new();
        card.layout(
            &mut engine,
            &CssContext::new(400.0, 300.0).with_locale(locale),
        );
    }

    fn buttons(card: &Md3Attachment) -> Vec<String> {
        card.children
            .get(2)
            .map(|row| {
                row.children()
                    .iter()
                    .filter_map(|b| b.accessibility_node(LayoutRect::default()))
                    .filter_map(|n| n.label)
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn chat_attachment_size_is_formatted_in_the_locale() {
        assert_eq!(format_file_size(1_258_291, Locale::PtBr), "1,2 MB");
        assert_eq!(format_file_size(1_258_291, Locale::EnUs), "1.2 MB");
        assert_eq!(format_file_size(512, Locale::PtBr), "512 B");
        assert_eq!(format_file_size(2048, Locale::EnUs), "2 KB");
        // The unit symbols come from the language's table.
        assert_eq!(format_file_size(1_258_291, Locale::FrFr), "1,2 Mo");
        assert_eq!(format_file_size(512, Locale::FrFr), "512 o");
        assert_eq!(format_file_size(2048, Locale::FrFr), "2 Ko");
        assert_eq!(format_file_size(3 << 30, Locale::FrFr), "3 Go");
        assert_eq!(format_file_size(3 << 30, Locale::DeDe), "3 GB");
        assert_eq!(format_file_size(2 << 40, Locale::EnUs), "2 TB");
        assert_eq!(format_file_size(3 << 39, Locale::FrFr), "1,5 To");
        assert_eq!(
            format_file_size(2048 << 40, Locale::EnUs),
            "2,048 TB",
            "above a petabyte stays in terabytes"
        );
        let mut card =
            Md3Attachment::new(AttachmentInfo::new("a1", "relatorio.pdf").with_size(1_258_291));
        lay_out(&mut card, Locale::PtBr);
        assert_eq!(card.size_text(), "1,2 MB");
        let node = card.accessibility_node(LayoutRect::default());
        assert_eq!(
            node.as_ref().and_then(|n| n.label.clone()).as_deref(),
            Some("relatorio.pdf")
        );
        assert_eq!(node.and_then(|n| n.value).as_deref(), Some("1,2 MB"));
        lay_out(&mut card, Locale::EnUs);
        assert_eq!(card.size_text(), "1.2 MB");
    }

    #[test]
    fn chat_attachment_icon_and_kind_by_mime_or_extension() {
        let kind = |name: &str| AttachmentInfo::new("x", name).kind();
        assert_eq!(kind("photo.JPG"), AttachmentKind::Image);
        assert_eq!(kind("clip.mp4"), AttachmentKind::Video);
        assert_eq!(kind("nota.pdf"), AttachmentKind::File);
        assert_eq!(
            AttachmentInfo::new("x", "nota.pdf").icon(),
            "picture_as_pdf"
        );
        assert_eq!(AttachmentInfo::new("x", "dados.xlsx").icon(), "table_chart");
        assert_eq!(AttachmentInfo::new("x", "semnome").icon(), "draft");
        assert_eq!(
            AttachmentInfo::new("x", "blob")
                .with_mime("image/png")
                .kind(),
            AttachmentKind::Image
        );
        assert_eq!(
            AttachmentInfo::new("x", "voz")
                .with_mime("audio/ogg")
                .icon(),
            "audio_file"
        );
        for name in [
            "a.pdf", "a.zip", "a.mp3", "a.xlsx", "a.pptx", "a.rs", "a.txt", "a", "a.png", "a.mov",
        ] {
            let icon = AttachmentInfo::new("x", name).icon();
            assert!(md3_icons::find_symbol(icon).is_some(), "{icon}");
        }
    }

    #[test]
    fn chat_attachment_progress_is_announced_by_quarters() {
        let _ = take_announcements();
        let progress = Signal::new(Some(0.1_f32));
        let mut card =
            Md3Attachment::new(AttachmentInfo::new("a1", "video.mp4").with_size(10_000_000))
                .with_progress(progress)
                .with_on_cancel(|_| {});
        lay_out(&mut card, Locale::EnUs);
        assert_eq!(card.progress(), Some(0.1));
        assert_eq!(buttons(&card), ["Cancel upload"]);
        let node = card.accessibility_node(LayoutRect::default());
        assert_eq!(
            node.as_ref().and_then(|n| n.value.clone()).as_deref(),
            Some("10%")
        );
        assert!(node.is_some_and(|n| n.busy));

        progress.set(Some(0.3));
        lay_out(&mut card, Locale::EnUs);
        progress.set(Some(0.4));
        lay_out(&mut card, Locale::EnUs);
        progress.set(Some(0.55));
        lay_out(&mut card, Locale::EnUs);
        assert_eq!(
            card.progress_bar_mut().and_then(|b| b.progress()),
            Some(0.55)
        );
        progress.set(None);
        lay_out(&mut card, Locale::EnUs);
        let said: Vec<String> = take_announcements().into_iter().map(|a| a.text).collect();
        assert_eq!(
            said,
            ["video.mp4: 25%", "video.mp4: 50%", "video.mp4: 100%"]
        );
        assert!(
            card.progress_bar_mut().is_none(),
            "the bar leaves when done"
        );
        // The remounted parts settle in one tick; then nothing works.
        let _ = tick_child(&mut card, 1.0 / 60.0);
        assert!(!tick_child(&mut card, 1.0 / 60.0));
        assert!(card.tick_idle());
    }

    #[test]
    fn chat_attachment_actions_call_back_with_the_id() {
        let calls = Rc::new(RefCell::new(Vec::<String>::new()));
        let log = |tag: &'static str| {
            let calls = calls.clone();
            move |id: &str| calls.borrow_mut().push(format!("{tag}:{id}"))
        };
        let mut card = Md3Attachment::new(AttachmentInfo::new("a9", "nota.pdf"))
            .with_draft(true)
            .with_on_open(log("open"))
            .with_on_download(log("download"))
            .with_on_remove(log("remove"));
        lay_out(&mut card, Locale::PtBr);
        assert_eq!(buttons(&card), ["Abrir", "Baixar", "Remover anexo"]);
        let ids: Vec<WidgetId> = card.children[2].children().iter().map(|b| b.id()).collect();
        for id in ids {
            card.dispatch_event_to_target(
                id,
                &DomEvent::click(5.0, 5.0),
                LayoutRect::new(0.0, 0.0, 48.0, 48.0),
            );
        }
        assert_eq!(*calls.borrow(), ["open:a9", "download:a9", "remove:a9"]);
    }

    #[test]
    fn chat_attachment_tick_is_false_at_rest() {
        let mut card = Md3Attachment::new(AttachmentInfo::new("a1", "photo.png").with_size(2048));
        lay_out(&mut card, Locale::EnUs);
        assert!(!tick_child(&mut card, 1.0 / 60.0));
        assert!(card.tick_idle());
    }
}

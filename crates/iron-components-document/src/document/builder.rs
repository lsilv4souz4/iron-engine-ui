//! Constructors and configuration (`with_*`) of `Md3DocumentEditor`.

use super::*;
use crate::rich_text::reread_if_changed;

impl Md3DocumentEditor {
    /// Creates an empty document.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new() -> Self {
        Self::from_model(DocumentModel::new())
    }

    with_id_builder!();
    iron_controls::text_input_builders!(field input_traits);
    /// Creates the widget from a ready [`DocumentModel`].
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_model(model: DocumentModel) -> Self {
        let mut style = FlexDivStyle::col();
        style.width = CssValue::Percent(100.0);
        style.height = CssValue::Dp(480.0);
        style.min_height = CssValue::Dp(160.0);
        style.flex_shrink = 0.0;
        Self {
            id: WidgetId::next(),
            model,
            anchor: RichPos::default(),
            caret: RichPos::default(),
            sticky_x: None,
            typing_style: None,
            focused: false,
            fresh: true,
            dragging: false,
            suppress_click: false,
            preedit: None,
            scroll_y: 0.0,
            scroll_x: 0.0,
            wrap: true,
            readonly: false,
            style,
            metrics: UiMetrics::default(),
            strings: UiStrings::of(Locale::default()),
            rtl: false,
            cache: RefCell::default(),
            find: FindBar::default(),
            matches: Vec::new(),
            blink: CaretBlink::new(),
            wake: None,
            flags: Retained::new(),
            view: Cell::new(LayoutRect::new(0.0, 0.0, 800.0, 480.0)),
            ime_area: Cell::new(None),
            input_traits: iron_controls::widget_kit::text_input::TextInputOverrides::NONE,
            visible: Cell::new((0, 0)),
            on_change: None,
            node_ids: RefCell::default(),
            resolver: None,
            images: RefCell::default(),
            painted_images: RefCell::default(),
            tab_released: false,
            tables: RefCell::default(),
            a11y_text: RefCell::default(),
            policy: ContentPolicy::default(),
            import: None,
        }
    }
    /// Creates the widget from rich text.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_rich_text(doc: RichText) -> Self {
        Self::from_model(DocumentModel::from_rich_text(doc))
    }
    /// One paragraph per line.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_plain_text(text: &str) -> Self {
        Self::from_model(DocumentModel::from_plain_text(text))
    }
    /// Creates the widget from Markdown.
    ///
    /// **HTML written inside the Markdown is kept as source text**, whatever
    /// the content policy says about HTML: the user edits the source, so
    /// opening and saving ([`to_markdown`](Self::to_markdown)) must give the
    /// same HTML back, the allowed and the not allowed alike. HTML blocks and
    /// comments are raw blocks (shown as written, not editable inside), and
    /// inline HTML stays in the text of its paragraph. The editor therefore
    /// always reads Markdown with [`HtmlMode::Text`]; the other rules of the
    /// [`ContentPolicy`] (the link and image rules, the extended autolink)
    /// apply as they do everywhere. A preview that shows the HTML uses the
    /// policy of the component that draws it, with all of its HTML rules
    /// ([`Md3Markdown::with_content_policy`](crate::rich_text::Md3Markdown::with_content_policy)).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_markdown(markdown: &str) -> Self {
        let policy = ContentPolicy::default();
        let mut this = Self::from_rich_text(read_markdown(markdown, &policy));
        this.import = Some((Import::Markdown(markdown.to_owned()), this.model.revision()));
        this
    }
    /// Creates the widget from HTML (read with the link rule of the content
    /// policy, which is the safe default until
    /// [`with_content_policy`](Self::with_content_policy) changes it).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_html(html: &str) -> Self {
        let mut this = Self::from_rich_text(RichText::from_html(html));
        this.import = Some((Import::Html(html.to_owned()), this.model.revision()));
        this
    }
    /// The rules for what an import lets through (links, images, extended
    /// autolink; see [`ContentPolicy`] and [`from_markdown`](Self::from_markdown)
    /// for HTML inside Markdown). The default is the safe policy. Call it right
    /// after [`from_markdown`](Self::from_markdown) or
    /// [`from_html`](Self::from_html): the document is read again with the new
    /// policy.
    pub fn with_content_policy(mut self, policy: ContentPolicy) -> Self {
        self.set_content_policy(policy);
        self
    }
    /// Changes the content policy. If the document is still as it was imported,
    /// it is read again with the new policy (once, and only if the result
    /// differs: the same policy again does nothing). After the user edits it,
    /// the policy only applies to later imports: the edits are never
    /// discarded.
    pub fn set_content_policy(&mut self, policy: ContentPolicy) {
        if self.policy == policy {
            return;
        }
        self.policy = policy;
        let Some((import, revision)) = self.import.take() else {
            return;
        };
        if self.model.revision() != revision {
            // Edited since the import: keep the work; no re-read from now on.
            return;
        }
        let current = self.model.to_rich_text();
        let next = reread_if_changed(true, &current, || match &import {
            Import::Markdown(md) => read_markdown(md, &self.policy),
            Import::Html(html) => RichText::from_html_with_policy(html, &self.policy),
        });
        match next {
            Some(doc) => {
                let model = DocumentModel::from_rich_text(doc);
                let revision = model.revision();
                self.replace_model(model);
                self.import = Some((import, revision));
            }
            None => self.import = Some((import, revision)),
        }
    }
    /// The content policy in use.
    pub fn content_policy(&self) -> &ContentPolicy {
        &self.policy
    }
    /// Sets the height of the document.
    pub fn with_height(mut self, height: CssValue) -> Self {
        self.style.height = height;
        self
    }
    /// Automatic line wrapping (default: on). Without it, Shift+wheel and
    /// horizontal wheels scroll sideways.
    pub fn with_word_wrap(mut self, wrap: bool) -> Self {
        self.wrap = wrap;
        self
    }
    /// Sets whether the document is read-only.
    pub fn with_readonly(mut self, readonly: bool) -> Self {
        self.readonly = readonly;
        self
    }
    /// Called after every change to the text or the styles.
    pub fn with_on_change(mut self, f: impl FnMut(&DocumentModel) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }
}

/// Markdown as the editor reads it: HTML inside it stays source text (see
/// [`Md3DocumentEditor::from_markdown`]); every other rule is the policy's.
fn read_markdown(markdown: &str, policy: &ContentPolicy) -> RichText {
    RichText::from_markdown_with_policy(markdown, &policy.clone().with_html_mode(HtmlMode::Text))
}

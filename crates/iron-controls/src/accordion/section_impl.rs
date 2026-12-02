//! Implementation of `ExpansionSection`: assembly, animation and accessibility.

use super::*;

impl ExpansionSection {
    // Shared with iron-components.
    #[doc(hidden)]
    pub fn new(look: ExpansionLook, title: String, child: Box<dyn Widget>) -> Self {
        let body_id = WidgetId::next();
        let header = ExpansionHeader::new(look, title.clone(), body_id);
        let header_id = header.id;
        let body = ExpansionBody {
            id: body_id,
            label: title.clone(),
            region: true,
            padding: look.body_padding(),
            children: vec![child],
            child_nodes: Vec::new(),
            retained: RetainedContainer::new(),
        };
        Self {
            id: WidgetId::next(),
            look,
            header_id,
            body_id,
            title,
            two_line: false,
            toggleable: true,
            disabled: false,
            grouped: false,
            divider: false,
            expanded: false,
            height: ExpressiveSpring::new(0.0, SpringPreset::DefaultSpatial, SPRING_REST),
            chevron: ExpressiveSpring::new(0.0, SpringPreset::FastSpatial, SPRING_REST),
            content_height: 0.0,
            measured: false,
            natural: true,
            pending: None,
            on_toggle: None,
            expanded_bind: None,
            children: vec![Box::new(header), Box::new(body)],
            child_nodes: Vec::new(),
            retained: RetainedContainer::new(),
        }
    }

    pub(super) fn header_mut(&mut self) -> Option<&mut ExpansionHeader> {
        self.children
            .first_mut()
            .and_then(|c| c.as_mut().downcast_mut::<ExpansionHeader>())
    }

    pub(super) fn body_mut(&mut self) -> Option<&mut ExpansionBody> {
        self.children
            .get_mut(1)
            .and_then(|c| c.as_mut().downcast_mut::<ExpansionBody>())
    }

    // Shared with iron-components.
    #[doc(hidden)]
    pub fn with_supporting(mut self, text: Option<String>) -> Self {
        self.two_line = text.is_some();
        if let Some(header) = self.header_mut() {
            header.supporting = text;
        }
        self
    }

    // Shared with iron-components.
    #[doc(hidden)]
    pub fn with_leading_icon(mut self, name: Option<&str>) -> Self {
        let symbol = name.and_then(md3_icons::find_symbol).map(|s| s.codepoint);
        if let Some(header) = self.header_mut() {
            header.leading = symbol;
        }
        self
    }

    // Shared with iron-components.
    #[doc(hidden)]
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        if let Some(header) = self.header_mut() {
            header.disabled = disabled;
        }
        self
    }

    /// A section that does not toggle is always open and has no chevron.
    // Shared with iron-components.
    #[doc(hidden)]
    pub fn with_toggleable(mut self, toggleable: bool) -> Self {
        self.toggleable = toggleable;
        if let Some(header) = self.header_mut() {
            header.toggleable = toggleable;
        }
        if let Some(body) = self.body_mut() {
            body.region = toggleable;
        }
        if !toggleable {
            self.snap_expanded(true);
        }
        self
    }

    // Shared with iron-components.
    #[doc(hidden)]
    pub fn with_actions(mut self, actions: Vec<Box<dyn Widget>>) -> Self {
        if let Some(header) = self.header_mut() {
            header.actions.extend(actions);
            header.retained.mark(Dirty::LAYOUT);
        }
        self
    }

    pub(crate) fn grouped(mut self, divider: bool) -> Self {
        self.grouped = true;
        self.divider = divider;
        if let Some(header) = self.header_mut() {
            header.in_group = true;
        }
        self
    }

    // Shared with iron-components.
    #[doc(hidden)]
    pub fn with_expanded_prop(mut self, expanded: Prop<bool>) -> Self {
        let (value, bind) = expanded.into_parts();
        self.expanded_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::LAYOUT));
        self.snap_expanded(value);
        self
    }

    // Shared with iron-components.
    #[doc(hidden)]
    pub fn with_on_toggle(mut self, callback: Rc<dyn Fn(bool)>) -> Self {
        self.on_toggle = Some(callback);
        self
    }

    // Shared with iron-components.
    #[doc(hidden)]
    pub fn header_id(&self) -> WidgetId {
        self.header_id
    }

    // Shared with iron-components.
    #[doc(hidden)]
    pub fn body_id(&self) -> WidgetId {
        self.body_id
    }

    // Shared with iron-components.
    #[doc(hidden)]
    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    pub(crate) fn is_disabled(&self) -> bool {
        self.disabled
    }

    // Shared with iron-components.
    #[doc(hidden)]
    pub fn is_animating(&self) -> bool {
        self.height.is_active() || self.chevron.is_active()
    }

    /// Height of the body measured at its natural size (0 before the first
    /// measurement).
    // Shared with iron-components.
    #[doc(hidden)]
    pub fn content_height(&self) -> f32 {
        self.content_height
    }

    /// Current body height (animated).
    pub(crate) fn body_height(&self) -> f32 {
        self.content_height * self.progress()
    }

    pub(super) fn progress(&self) -> f32 {
        self.height.value().clamp(0.0, 1.0)
    }

    pub(super) fn body_visible(&self) -> bool {
        self.expanded || self.height.is_active() || self.height.value() > 0.0
    }

    pub(super) fn visible_len(&self) -> usize {
        if self.body_visible() {
            self.children.len()
        } else {
            self.children.len().min(1)
        }
    }

    pub(super) fn visible(&self) -> &[Box<dyn Widget>] {
        self.children.get(..self.visible_len()).unwrap_or_default()
    }

    pub(super) fn sync_header(&mut self) {
        let (expanded, chevron) = (self.expanded, self.chevron.value());
        if let Some(header) = self.header_mut() {
            header.set_motion(expanded, chevron);
        }
    }

    /// Sets the state without animation (construction).
    pub(super) fn snap_expanded(&mut self, expanded: bool) {
        let expanded = expanded || !self.toggleable;
        self.expanded = expanded;
        let target = if expanded { 1.0 } else { 0.0 };
        self.height.snap_to(target);
        self.chevron.snap_to(target);
        self.measured = false;
        self.sync_header();
        self.retained.mark(Dirty::LAYOUT);
    }

    /// Animates to `expanded`; no callback. True when the state changed.
    pub(crate) fn apply_expanded(&mut self, expanded: bool) -> bool {
        let expanded = expanded || !self.toggleable;
        if expanded == self.expanded {
            return false;
        }
        self.expanded = expanded;
        let target = if expanded { 1.0 } else { 0.0 };
        if expanded {
            // Content may have changed while hidden: measure again.
            self.measured = false;
        }
        self.height.set_target(target);
        self.chevron.set_target(target);
        self.sync_header();
        self.retained.mark(Dirty::LAYOUT);
        true
    }

    /// Programmatic change: animates and updates a writable bound signal,
    /// without calling `on_toggle`.
    // Shared with iron-components.
    #[doc(hidden)]
    pub fn set_expanded(&mut self, expanded: bool) {
        if self.apply_expanded(expanded) {
            if let Some(bind) = &self.expanded_bind {
                bind.write(self.expanded);
            }
        }
    }

    /// User toggle of a standalone section.
    pub(super) fn user_toggle(&mut self) {
        if self.disabled || !self.toggleable {
            return;
        }
        let next = !self.expanded;
        self.set_expanded(next);
        if let Some(cb) = &self.on_toggle {
            cb(next);
        }
    }

    pub(crate) fn take_pending(&mut self) -> Option<HeaderAction> {
        self.pending.take()
    }

    pub(super) fn sync_props(&mut self) -> bool {
        match self.expanded_bind.as_ref().and_then(Bind::take) {
            Some(value) => self.apply_expanded(value),
            None => false,
        }
    }

    pub(super) fn surface(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
    ) -> Option<GpuPrimitiveInstance> {
        let s = theme.scheme();
        let radius = [self.look.radius(); 4];
        match self.look {
            ExpansionLook::ListItem if self.divider => Some(shape(
                LayoutRect::new(rect.x, rect.y + rect.height - 1.0, rect.width, 1.0),
                clip,
                [0.0; 4],
                s.outline_variant,
                Argb::TRANSPARENT,
                0.0,
            )),
            ExpansionLook::ListItem | ExpansionLook::Disclosure => None,
            ExpansionLook::Panel => Some(shape(
                rect,
                clip,
                radius,
                s.surface_container,
                Argb::TRANSPARENT,
                0.0,
            )),
            ExpansionLook::Fieldset => {
                let header = self.look.header_height(&theme.ui_metrics(), self.two_line);
                let top = (header * 0.5).min(rect.height);
                let border = if self.disabled {
                    disabled_content_with(s.on_surface, &theme.state_layers())
                } else {
                    s.outline_variant
                };
                Some(shape(
                    LayoutRect::new(rect.x, rect.y + top, rect.width, rect.height - top),
                    clip,
                    radius,
                    Argb::TRANSPARENT,
                    border,
                    1.0,
                ))
            }
            ExpansionLook::Card => {
                let elevation = Elevation::Level1;
                Some(
                    GpuPrimitiveInstance {
                        bounds: rect.to_array(),
                        clip_bounds: clip.to_array(),
                        corner_radii: radius,
                        bg_color: s.surface_container_low.to_linear_f32_rgba(),
                        ..Default::default()
                    }
                    .with_elevation(elevation),
                )
            }
        }
    }
}

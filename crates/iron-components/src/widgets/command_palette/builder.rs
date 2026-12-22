//! Constructors of `Md3CommandPalette`.

use super::*;

impl Md3CommandPalette {
    /// Palette over `base` (the page), with `registry` as the first source.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(base: impl Widget + 'static, registry: CommandRegistry) -> Self {
        Self::build(Box::new(base), registry, 360.0)
    }

    #[cfg_attr(feature = "inspector", track_caller)]
    pub(super) fn build(
        base: Box<dyn Widget>,
        registry: CommandRegistry,
        list_height: f32,
    ) -> Self {
        let row = UiMetrics::default().components().palette.row;
        let state = Rc::new(RefCell::new(PaletteState {
            page: (list_height / row).floor().max(1.0) as usize,
            row,
            ..PaletteState::default()
        }));
        // Constructor defaults use the default locale: the field label, placeholder, list
        // name and title do not follow the locale at runtime.
        let pt = UiStrings::of(Locale::default());
        let field = Md3TextField::new(pt.command_field_label)
            .with_leading_icon(md3_icons::Md3IconPaths::SEARCH);
        let mut field = field;
        field.set_placeholder(pt.palette_placeholder.to_owned());
        let input = PaletteInput {
            field,
            state: state.clone(),
        };
        let input_id = input.id();
        let activate = state.clone();
        let list = VirtualList::new(
            PaletteProvider {
                state: state.clone(),
            },
            ItemExtent::Fixed(row),
        )
        .with_height(list_height)
        .with_label(pt.palette_label)
        .with_roles(AccessibilityRole::ListBox, AccessibilityRole::ListBoxOption)
        .with_focusable(false)
        .with_on_activate(move |index| {
            iron_engine_core::core::reentrancy::with_mut(
                &activate,
                "command_palette.activate",
                |s| {
                    s.activate = Some(index);
                },
            );
        });
        let list_id = list.id();
        state.borrow_mut().list_id = Some(list_id);
        let mut content =
            FlexContainer::new(FlexDivStyle::col().with_width(CssValue::Percent(100.0)));
        content.style.gap_row = CssValue::Dp(8.0);
        content.add_child(input);
        content.add_child(list);
        let controller = ModalController::new();
        let modal = Md3Modal::with_base_box(base, content, controller.clone())
            .with_title(pt.palette_title)
            .with_size(640.0, list_height + 120.0)
            .with_top_offset(Some(72.0))
            .with_light_dismiss(true)
            .with_close_button(false);
        let sources: Vec<Rc<dyn PaletteSource>> = vec![Rc::new(registry.clone())];
        Self {
            modal,
            controller,
            registry,
            sources,
            state,
            open_chords: vec![
                KeyChord::new(KeyCode::K).ctrl(),
                KeyChord::new(KeyCode::P).ctrl().shift(),
            ],
            platform: iron_engine_core::core::keyboard::key_platform(),
            input_id,
            list_id,
            was_open: false,
            announced: None,
            on_run: None,
            list_height,
            field_text: None,
            strings: pt,
        }
    }

    /// Label and placeholder of the search field, for an app whose palette
    /// mostly finds pages; the locale's texts stay the default.
    pub fn with_field_text(
        mut self,
        label: impl Into<String>,
        placeholder: impl Into<String>,
    ) -> Self {
        self.field_text = Some((label.into(), placeholder.into()));
        self
    }
    /// Rebuilds the list area with another height (dp): call it first.
    pub fn with_list_height(self, height: f32) -> Self {
        let height = if height.is_finite() {
            height.max(self.state.borrow().row)
        } else {
            360.0
        };
        let Self {
            mut modal,
            registry,
            sources,
            open_chords,
            platform,
            on_run,
            state,
            ..
        } = self;
        let shortcut_style = state.borrow().shortcut_style;
        let base = modal.take_base();
        let mut palette = Self::build(base, registry, height);
        palette.state.borrow_mut().shortcut_style = shortcut_style;
        palette.sources = sources;
        palette.open_chords = open_chords;
        palette.platform = platform;
        palette.on_run = on_run;
        palette
    }
}

impl Md3CommandPalette {
    /// Takes the theme's row height: the list items and the rows per page
    /// follow it (only if it changed).
    pub(super) fn sync_row_height(&mut self, row: f32) {
        {
            let mut state = self.state.borrow_mut();
            if state.row == row {
                return;
            }
            state.row = row;
            state.page = (self.list_height / row).floor().max(1.0) as usize;
        }
        let list = self.list_id;
        with_widget(&mut self.modal, list, &mut |w| {
            if let Some(list) = w.as_any_mut().downcast_mut::<VirtualList>() {
                list.set_fixed_extent(row);
            }
        });
    }
}

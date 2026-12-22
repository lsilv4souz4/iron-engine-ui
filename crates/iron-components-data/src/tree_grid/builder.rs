//! Constructors and configuration (`with_*`) of `Md3TreeGrid`.

use super::*;
use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::prop::{Bind, Prop};

impl Md3TreeGrid {
    /// Treegrid with `columns`; the column with id `tree_column` is the tree one
    /// (the first, if the id does not exist).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(
        columns: Vec<Column>,
        tree_column: &str,
        provider: impl TreeProvider + 'static,
    ) -> Self {
        Self::from_box(columns, tree_column, Box::new(provider))
    }

    with_id_builder!();

    /// Like [`Md3TreeGrid::new`], with the provider already boxed.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_box(
        columns: Vec<Column>,
        tree_column: &str,
        provider: Box<dyn TreeProvider>,
    ) -> Self {
        let metrics = UiMetrics::default();
        let tree = columns
            .iter()
            .position(|c| c.id == tree_column)
            .unwrap_or(0);
        let header_ids = columns.iter().map(|_| WidgetId::next()).collect();
        let cols = GridCols {
            columns,
            tree,
            auto_widths: Vec::new(),
            locale: Locale::default(),
            calendar: CalendarLocale::for_locale(Locale::default()),
            h: None,
            variable: None,
            page: None,
            editing: None,
        };
        let shared = Rc::new(RefCell::new(TreeShared::new(provider, metrics)));
        let mut grid = Self {
            id: WidgetId::next(),
            style: FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Dp(400.0)),
            content: Vec::new(),
            shared,
            cols: Rc::new(RefCell::new(cols)),
            sort: None,
            row_nav: false,
            on_header: false,
            focus_col: tree,
            hovered: None,
            item_style: iron_controls::widget_kit::style::StyleOverride::NONE,
            rows_fade: iron_controls::widget_kit::state_fade::ItemFade::default(),
            type_ahead: TypeAhead::default(),
            header_ids,
            row_ids: HashMap::new(),
            cell_ids: HashMap::new(),
            col_rects: Vec::new(),
            header_rect: LayoutRect::default(),
            label: "Treegrid".to_owned(),
            label_bind: None,
            metrics,
            row_height: metrics.row_height(52.0, 20.0, 16.0),
            header_height: metrics.row_height(56.0, 20.0, 18.0),
            reduced: false,
            wake: None,
            on_expand: None,
            on_select: None,
            on_activate: None,
            on_check: None,
            retained: RetainedContainer::new(),
            row_height_mode: None,
            touch: false,
            paginated: None,
            paginator_changes: 0,
            anchor: None,
            expanded_bind: None,
            expanded_written: Vec::new(),
            h_drag: None,
            drop: None,
            drag: None,
            suppress_click: false,
            filters: Vec::new(),
            editing: None,
            on_cell_edit: None,
            grid_rect: LayoutRect::default(),
            editor_rect: None,
            editor_follow: false,
        };
        grid.shared.borrow_mut().refresh();
        grid.rebuild(0.0);
        grid
    }

    // ------------------------------------------------------------ builders

    /// Accessible name of the grid, announced by screen readers: a fixed
    /// text or a signal the grid follows.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        self.label = label;
        self.label_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self
    }

    /// Grid height (dp). Default 400.
    pub fn with_height(mut self, height: f32) -> Self {
        self.style.height = CssValue::Dp(height);
        self
    }

    /// APG treegrid row mode (focus moves by rows, not cells).
    pub fn with_row_navigation(mut self, rows: bool) -> Self {
        self.row_nav = rows;
        self
    }

    /// Node selection mode: none, one at a time, or several.
    pub fn with_selection(self, selection: TreeSelection) -> Self {
        self.shared.borrow_mut().selection = selection;
        self
    }

    /// Tri-state checkbox in the tree column.
    pub fn with_checkboxes(self, checkboxes: bool) -> Self {
        self.shared.borrow_mut().checkboxes = checkboxes;
        self
    }

    /// Vertical level guides in the tree column.
    pub fn with_guide_lines(self, guides: bool) -> Self {
        self.shared.borrow_mut().guides = guides;
        self
    }

    /// Locale for number and date formatting (and the calendar).
    pub fn with_locale(mut self, locale: Locale) -> Self {
        {
            let mut cols = self.cols.borrow_mut();
            cols.locale = locale;
            cols.calendar = CalendarLocale::for_locale(locale);
        }
        self.invalidate_rows();
        self
    }

    /// Expanded nodes: a list, or a writable signal that receives the user's
    /// expansions (as in `Md3TreeView`). A list is applied once; a signal is
    /// applied now and again on each change of its value.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_expanded(mut self, expanded: impl Into<Prop<Vec<NodeId>>>) -> Self {
        let (value, bind) = expanded.into().into_parts();
        self.expanded_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::LAYOUT));
        if let Some(wake) = &self.wake {
            Bind::wake(self.expanded_bind.as_ref(), wake);
        }
        self.apply_expanded(&value);
        self
    }

    /// Initial sort (among siblings) by the column with id `column`.
    pub fn with_sort(mut self, column: &str, direction: SortDirection) -> Self {
        let c = self
            .cols
            .borrow()
            .columns
            .iter()
            .position(|col| col.id == column);
        if let Some(c) = c {
            self.apply_sort(Some((c, direction)));
        }
        self
    }

    /// Called when a node opens or closes, with the node and whether it ended up expanded.
    pub fn with_on_expand(mut self, callback: impl Fn(NodeId, bool) + 'static) -> Self {
        self.on_expand = Some(Rc::new(callback));
        self
    }

    /// Called when the selection of a node changes, with the node and the new state.
    pub fn with_on_select(mut self, callback: impl Fn(NodeId, bool) + 'static) -> Self {
        self.on_select = Some(Rc::new(callback));
        self
    }

    /// Alias of [`with_on_select`](Self::with_on_select) (naming convention).
    pub fn with_on_change(self, callback: impl Fn(NodeId, bool) + 'static) -> Self {
        self.with_on_select(callback)
    }

    /// Enter on a row (without a handler, Enter toggles expansion).
    pub fn with_on_activate(mut self, callback: impl Fn(NodeId) + 'static) -> Self {
        self.on_activate = Some(Rc::new(callback));
        self
    }

    /// Called when the checkbox of a node changes, with the new state.
    pub fn with_on_check(mut self, callback: impl Fn(NodeId, CheckState) + 'static) -> Self {
        self.on_check = Some(Rc::new(callback));
        self
    }
}

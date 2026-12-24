//! # UI Accessibility and Semantics (Task 24)
//!
//! Provides abstractions for exposing the interface's semantic tree to screen
//! readers and assistive technologies (roles, labels, states and actions).

use crate::geometry::LayoutRect;
use crate::id::WidgetId;

/// The single table of accessibility roles. One row per role; a row
/// with a missing or misordered column does not compile, so a role cannot be
/// added half-way. The enum, the name, the ARIA role, the native role and the
/// properties all come from here, and the hosts read them instead of keeping
/// their own `match` over the roles.
///
/// Columns, in this order:
///
/// - `short`: short name in text (MCP, telemetry, tests).
/// - `aria`: WAI-ARIA role, or `None` for plain text with no role.
/// - `native`: [`NativeRole`], the platform-neutral native role.
/// - `activatable`: accepts the native click/activation action.
/// - `named_by_content`: the accessible name is the node's own text.
/// - `checked_style`: a toggle state is published as checked, not pressed.
/// - `live`: live region the role is by default (`None` when it is not one).
macro_rules! accessibility_roles {
    ($(
        $(#[$meta:meta])*
        $variant:ident {
            short: $short:literal,
            aria: $aria:expr,
            native: $native:ident,
            activatable: $activatable:literal,
            named_by_content: $named:literal,
            checked_style: $checked:literal,
            live: $live:expr,
        }
    ),+ $(,)?) => {
        /// Accessible semantic roles inspired by the W3C ARIA standard and native APIs (UI Automation / NSAccessibility / AT-SPI).
        ///
        /// The enum is `#[non_exhaustive]` so that new roles do not
        /// break consumers; an external `match` needs a `_` arm.
        ///
        /// Generated from one table (see the macro that declares it);
        /// every role carries its name, ARIA role, native role and properties.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        #[non_exhaustive]
        pub enum AccessibilityRole {
            $(
                $(#[$meta])*
                $variant,
            )+
        }

        impl AccessibilityRole {
            /// Every role, in declaration order.
            pub const ALL: &'static [AccessibilityRole] = &[$(Self::$variant),+];

            /// Finds the role for a name typed by a user or read from an older log:
            /// the table name or the previous `Debug` name (the variant name), in any
            /// case, ignoring spaces, `_` and `-`. `None` when no role has that name.
            pub fn from_name(name: &str) -> Option<Self> {
                let key = name_key(name);
                Self::ALL.iter().copied().find(|role| {
                    name_key(role.short()) == key || name_key(role.previous_name()) == key
                })
            }

            /// The name the role had before the table: its variant name, which is what
            /// `{:?}` printed. Still accepted by [`Self::from_name`].
            fn previous_name(self) -> &'static str {
                match self {
                    $(Self::$variant => stringify!($variant),)+
                }
            }

            /// Short name of the role in text (MCP, telemetry, tests).
            pub fn short(self) -> &'static str {
                match self {
                    $(Self::$variant => $short,)+
                }
            }

            /// WAI-ARIA role, or `None` for plain text that has no role.
            pub fn aria(self) -> Option<&'static str> {
                match self {
                    $(Self::$variant => $aria,)+
                }
            }

            /// Native role the hosts convert to the platform's own.
            pub fn native(self) -> NativeRole {
                match self {
                    $(Self::$variant => NativeRole::$native,)+
                }
            }

            /// Roles that accept the native click/activation action.
            pub fn is_activatable(self) -> bool {
                match self {
                    $(Self::$variant => $activatable,)+
                }
            }

            /// Roles whose name is their own text (read in place), not a label.
            pub fn is_named_by_content(self) -> bool {
                match self {
                    $(Self::$variant => $named,)+
                }
            }

            /// Roles whose toggle state is published as checked (`aria-checked`),
            /// not as pressed.
            pub fn is_checked_style(self) -> bool {
                match self {
                    $(Self::$variant => $checked,)+
                }
            }

            /// Live region the role is by default: `Alert` is assertive and
            /// `Status` polite; any other role is not a live region.
            pub fn default_live(self) -> Option<AccessibleLive> {
                match self {
                    $(Self::$variant => $live,)+
                }
            }
        }
    };
}

/// Native role of the role table, independent of any accessibility library
/// (`iron-engine-core` does not know AccessKit). A host converts it with a `match`
/// that has no wildcard arm, so a new native role does not compile until
/// every host knows how to convert it. The enum is not `#[non_exhaustive]`
/// on purpose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NativeRole {
    /// `Window`.
    Window,
    /// `Dialog`.
    Dialog,
    /// `Button`.
    Button,
    /// `CheckBox`.
    CheckBox,
    /// `RadioButton`.
    RadioButton,
    /// `Switch`.
    Switch,
    /// `TextInput`.
    TextInput,
    /// `Tab`.
    Tab,
    /// `TabList`.
    TabList,
    /// `TabPanel`.
    TabPanel,
    /// `Splitter`.
    Splitter,
    /// `Menu`.
    Menu,
    /// `MenuItem`.
    MenuItem,
    /// `List`.
    List,
    /// `ListItem`.
    ListItem,
    /// `Label`.
    Label,
    /// `ProgressIndicator`.
    ProgressIndicator,
    /// `Slider`.
    Slider,
    /// `Group`.
    Group,
    /// `RadioGroup`.
    RadioGroup,
    /// `Heading`.
    Heading,
    /// `Link`.
    Link,
    /// `Image`.
    Image,
    /// `ComboBox`.
    ComboBox,
    /// `ListBox`.
    ListBox,
    /// `ListBoxOption`.
    ListBoxOption,
    /// `Toolbar`.
    Toolbar,
    /// `Tooltip`.
    Tooltip,
    /// `Alert`.
    Alert,
    /// `Status`.
    Status,
    /// `Grid`.
    Grid,
    /// `GridCell`.
    GridCell,
    /// `ScrollBar`.
    ScrollBar,
    /// `Navigation`.
    Navigation,
    /// `Table`.
    Table,
    /// `Row`.
    Row,
    /// `Cell`.
    Cell,
    /// `ColumnHeader`.
    ColumnHeader,
    /// `RowHeader`.
    RowHeader,
    /// `Tree`.
    Tree,
    /// `TreeItem`.
    TreeItem,
    /// `TreeGrid`.
    TreeGrid,
    /// `SpinButton`.
    SpinButton,
    /// `Meter`.
    Meter,
    /// `MenuBar`.
    MenuBar,
    /// `MenuItemCheckBox`.
    MenuItemCheckBox,
    /// `MenuItemRadio`.
    MenuItemRadio,
}

/// Key used to compare role names: no case, spaces, `_` or `-`.
fn name_key(name: &str) -> String {
    name.trim()
        .chars()
        .filter(|c| !matches!(c, '_' | '-' | ' '))
        .flat_map(char::to_lowercase)
        .collect()
}

accessibility_roles! {
    /// Top-level window.
    Window {
        short: "Window",
        // ARIA has no window role. The web page is the window, so no
        // role is published (it used to be an extra generic group).
        aria: None,
        native: Window,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Modal or non-modal dialog.
    Dialog {
        short: "Dialog",
        aria: Some("dialog"),
        native: Dialog,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Button.
    Button {
        short: "Button",
        aria: Some("button"),
        native: Button,
        activatable: true,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Checkbox.
    CheckBox {
        short: "CheckBox",
        aria: Some("checkbox"),
        native: CheckBox,
        activatable: true,
        named_by_content: false,
        checked_style: true,
        live: None,
    },
    /// Radio button.
    RadioButton {
        short: "RadioButton",
        aria: Some("radio"),
        native: RadioButton,
        activatable: true,
        named_by_content: false,
        checked_style: true,
        live: None,
    },
    /// On/off switch.
    Switch {
        short: "Switch",
        aria: Some("switch"),
        // The Android class is a toggle button.
        native: Switch,
        activatable: true,
        named_by_content: false,
        checked_style: true,
        live: None,
    },
    /// Text field.
    TextField {
        short: "TextField",
        aria: Some("textbox"),
        native: TextInput,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Tab.
    Tab {
        short: "Tab",
        aria: Some("tab"),
        native: Tab,
        activatable: true,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Tab list.
    TabList {
        short: "TabList",
        aria: Some("tablist"),
        native: TabList,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Tab panel.
    TabPanel {
        short: "TabPanel",
        aria: Some("tabpanel"),
        native: TabPanel,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Resizable divider between areas.
    Splitter {
        short: "Splitter",
        aria: Some("separator"),
        // Same native role as Separator today.
        native: Splitter,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Menu.
    Menu {
        short: "Menu",
        aria: Some("menu"),
        native: Menu,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Menu item.
    MenuItem {
        short: "MenuItem",
        aria: Some("menuitem"),
        native: MenuItem,
        activatable: true,
        named_by_content: false,
        checked_style: true,
        live: None,
    },
    /// List.
    List {
        short: "List",
        aria: Some("list"),
        native: List,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// List item.
    ListItem {
        short: "ListItem",
        aria: Some("listitem"),
        native: ListItem,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Static, non-interactive text.
    StaticText {
        short: "StaticText",
        aria: None,
        native: Label,
        activatable: false,
        named_by_content: true,
        checked_style: false,
        live: None,
    },
    /// Progress bar.
    ProgressBar {
        short: "ProgressBar",
        aria: Some("progressbar"),
        native: ProgressIndicator,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Value slider.
    Slider {
        short: "Slider",
        aria: Some("slider"),
        native: Slider,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Logical grouping of widgets.
    Group {
        short: "Group",
        aria: Some("group"),
        native: Group,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Group of exclusive options (radios, single-select segmented button).
    RadioGroup {
        short: "RadioGroup",
        aria: Some("radiogroup"),
        native: RadioGroup,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Section heading; the level goes in [`AccessibleNode::level`].
    Heading {
        short: "Heading",
        aria: Some("heading"),
        native: Heading,
        activatable: false,
        named_by_content: true,
        checked_style: false,
        live: None,
    },
    /// Hyperlink.
    Link {
        short: "Link",
        aria: Some("link"),
        native: Link,
        activatable: true,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Image.
    Image {
        short: "Image",
        aria: Some("img"),
        native: Image,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Field that opens a list of options (Md3Select).
    ComboBox {
        short: "ComboBox",
        aria: Some("combobox"),
        native: ComboBox,
        activatable: true,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// List box (selection combobox).
    ListBox {
        short: "ListBox",
        aria: Some("listbox"),
        native: ListBox,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Option of a `ListBox` (the name avoids a collision with `std::option::Option`).
    ListBoxOption {
        short: "ListBoxOption",
        aria: Some("option"),
        native: ListBoxOption,
        activatable: true,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Toolbar.
    Toolbar {
        short: "Toolbar",
        aria: Some("toolbar"),
        native: Toolbar,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Tooltip.
    Tooltip {
        short: "Tooltip",
        aria: Some("tooltip"),
        native: Tooltip,
        activatable: false,
        named_by_content: true,
        checked_style: false,
        live: None,
    },
    /// Assertive live region (errors, urgent warnings).
    Alert {
        short: "Alert",
        aria: Some("alert"),
        native: Alert,
        activatable: false,
        named_by_content: true,
        checked_style: false,
        live: Some(AccessibleLive::Assertive),
    },
    /// Polite live region (snackbar, status).
    Status {
        short: "Status",
        aria: Some("status"),
        native: Status,
        activatable: false,
        named_by_content: true,
        checked_style: false,
        live: Some(AccessibleLive::Polite),
    },
    /// Data grid.
    Grid {
        short: "Grid",
        aria: Some("grid"),
        native: Grid,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Cell of a grid.
    GridCell {
        short: "GridCell",
        aria: Some("gridcell"),
        native: GridCell,
        activatable: true,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Scroll bar.
    ScrollBar {
        short: "ScrollBar",
        aria: Some("scrollbar"),
        native: ScrollBar,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Grouping of navigation destinations (bar, rail, drawer).
    Navigation {
        short: "Navigation",
        aria: Some("navigation"),
        native: Navigation,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Static table (not interactive cell by cell).
    Table {
        short: "Table",
        aria: Some("table"),
        native: Table,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Row of a `Table`, `Grid` or `TreeGrid`.
    Row {
        short: "Row",
        aria: Some("row"),
        native: Row,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Cell of a `Table`.
    Cell {
        short: "Cell",
        aria: Some("cell"),
        native: Cell,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Column header (may carry [`AccessibleNode::sort`]).
    ColumnHeader {
        short: "ColumnHeader",
        aria: Some("columnheader"),
        native: ColumnHeader,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Row header.
    RowHeader {
        short: "RowHeader",
        aria: Some("rowheader"),
        native: RowHeader,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Hierarchical tree (APG treeview).
    Tree {
        short: "Tree",
        aria: Some("tree"),
        native: Tree,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Node of a `Tree`; the level goes in [`AccessibleNode::level`].
    TreeItem {
        short: "TreeItem",
        aria: Some("treeitem"),
        native: TreeItem,
        activatable: true,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Grid whose first column expands like a tree.
    TreeGrid {
        short: "TreeGrid",
        aria: Some("treegrid"),
        native: TreeGrid,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Numeric field with a step (APG spinbutton).
    SpinButton {
        short: "SpinButton",
        aria: Some("spinbutton"),
        native: SpinButton,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Scalar measurement within a known range (not progress).
    Meter {
        short: "Meter",
        aria: Some("meter"),
        // Narrator and TalkBack read a meter as a progress bar.
        native: Meter,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Button that shows/hides a section (accordion, disclosure).
    Disclosure {
        short: "Disclosure",
        // ARIA has no disclosure role: a button with `aria-expanded`.
        aria: Some("button"),
        // Published as a plain button. UI Automation
        // already saw a button for the AccessKit disclosure triangle, so Windows is
        // unchanged; Android gets `android.widget.Button` instead of a generic view.
        native: Button,
        activatable: true,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Horizontal menu bar.
    MenuBar {
        short: "MenuBar",
        aria: Some("menubar"),
        native: MenuBar,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
    /// Menu item that toggles (`toggled`).
    MenuItemCheckBox {
        short: "MenuItemCheckBox",
        aria: Some("menuitemcheckbox"),
        native: MenuItemCheckBox,
        activatable: true,
        named_by_content: false,
        checked_style: true,
        live: None,
    },
    /// Menu item that is exclusive within its group (`toggled`).
    MenuItemRadio {
        short: "MenuItemRadio",
        aria: Some("menuitemradio"),
        native: MenuItemRadio,
        activatable: true,
        named_by_content: false,
        checked_style: true,
        live: None,
    },
    /// Non-focusable divider between groups (ARIA `separator`).
    Separator {
        short: "Separator",
        aria: Some("separator"),
        // Same native role as Splitter today.
        native: Splitter,
        activatable: false,
        named_by_content: false,
        checked_style: false,
        live: None,
    },
}

/// Sort order of a column header (`aria-sort`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessibleSort {
    /// Ascending order.
    Ascending,
    /// Descending order.
    Descending,
    /// Some other sort order.
    Other,
}

/// Current item of a set (`aria-current`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessibleCurrent {
    /// Current, with no specific type.
    True,
    /// Current page.
    Page,
    /// Current step.
    Step,
    /// Current location.
    Location,
    /// Current date.
    Date,
    /// Current time.
    Time,
}

/// Declared orientation of a composite (`aria-orientation`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessibleOrientation {
    /// Horizontal orientation.
    Horizontal,
    /// Vertical orientation.
    Vertical,
}

/// Kind of popup the node opens (`aria-haspopup`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessibleHasPopup {
    /// Opens a menu.
    Menu,
    /// Opens a list box.
    ListBox,
    /// Opens a tree.
    Tree,
    /// Opens a grid.
    Grid,
    /// Opens a dialog.
    Dialog,
}

/// Typed toggle state. Replaces the old convention
/// of inferring the state from `value == "checked"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessibleToggled {
    /// Unchecked.
    False,
    /// Checked.
    True,
    /// Mixed (indeterminate) state.
    Mixed,
}

impl From<bool> for AccessibleToggled {
    fn from(value: bool) -> Self {
        if value {
            Self::True
        } else {
            Self::False
        }
    }
}

/// Politeness of a live region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessibleLive {
    /// No announcement.
    Off,
    /// Polite announcement, when the reader is idle.
    Polite,
    /// Immediate announcement, interrupting the current speech.
    Assertive,
}

/// Direction-homogeneous run with logical grapheme offsets and local advances.
#[derive(Debug, Clone, PartialEq)]
pub struct AccessibleTextRunGeometry {
    /// Identifier of the widget that owns the fragment.
    pub id: WidgetId,
    /// Text of the fragment.
    pub value: String,
    /// Logical offset, in graphemes, of the start of the fragment.
    pub start: usize,
    /// Rectangle of the fragment in layout coordinates.
    pub bounds: LayoutRect,
    /// Local positions of each grapheme of the fragment.
    pub positions: Vec<f32>,
    /// Local widths of each grapheme of the fragment.
    pub widths: Vec<f32>,
    /// True if the fragment is right-to-left.
    pub rtl: bool,
    /// Affine transform applied to the fragment.
    pub transform: crate::geometry::Affine2,
}
/// Accessible node exposed by a component for navigation and screen readers.
#[derive(Debug, Clone, PartialEq)]
pub struct AccessibleText {
    /// Widget of the main text run.
    pub run: WidgetId,
    /// Already redacted for passwords. Indices address selectable graphemes.
    pub value: String,
    /// Index of the grapheme where the selection starts (anchor).
    pub anchor: usize,
    /// Index of the grapheme where the focus is (caret).
    pub focus: usize,
    /// True if the text cannot be edited.
    pub readonly: bool,
    /// Stable IDs for visual lines. Empty means a single-line run in `run`.
    pub line_runs: Vec<WidgetId>,
    /// Geometric fragments of the text, by direction.
    pub geometry: Vec<AccessibleTextRunGeometry>,
    /// Caret affinity at the anchor.
    pub anchor_affinity: crate::caret::CaretAffinity,
    /// Caret affinity at the focus.
    pub focus_affinity: crate::caret::CaretAffinity,
}
impl AccessibleText {
    /// Native fragments split bidi direction while legacy runs() retain line IDs.
    pub fn native_runs(&self) -> Vec<(WidgetId, String, usize)> {
        if self.geometry.is_empty() {
            self.runs()
        } else {
            self.geometry
                .iter()
                .map(|g| (g.id, g.value.clone(), g.start))
                .collect()
        }
    }
    /// Applies an affine matrix to all geometry fragments.
    pub fn transform_geometry(&mut self, matrix: crate::geometry::Affine2) {
        for run in &mut self.geometry {
            run.transform = run.transform.then(matrix);
        }
    }
    /// (stable run ID, value including hard break, global grapheme offset).
    pub fn runs(&self) -> Vec<(WidgetId, String, usize)> {
        if self.line_runs.is_empty() {
            return vec![(self.run, self.value.clone(), 0)];
        }
        let mut lines: Vec<_> = self
            .value
            .split_inclusive('\n')
            .map(str::to_owned)
            .collect();
        if lines.is_empty() || self.value.ends_with('\n') {
            lines.push(String::new());
        }
        if lines.len() != self.line_runs.len() {
            return Vec::new();
        }
        let mut offset = 0;
        self.line_runs
            .iter()
            .zip(lines)
            .map(|(id, value)| {
                let start = offset;
                offset += crate::grapheme_count(&value);
                (*id, value, start)
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
/// Node of a widget's accessibility tree.
pub struct AccessibleNode {
    /// Identifier of the widget.
    pub id: WidgetId,
    /// Semantic role of the node.
    pub role: AccessibilityRole,
    /// Label announced by the screen reader.
    pub label: Option<String>,
    /// Current textual value.
    pub value: Option<String>,
    /// Whether the node can receive focus.
    pub is_focusable: bool,
    /// Whether the node has focus.
    pub is_focused: bool,
    /// Whether the node is disabled.
    pub is_disabled: bool,
    /// Rectangle of the node in the layout.
    pub bounds: LayoutRect,
    /// Optional complementary description.
    pub description: Option<String>,
    /// Whether the content is a password and must be hidden.
    pub is_password: bool,
    /// Whether the node's value is invalid.
    pub is_invalid: bool,
    /// A composite retains keyboard focus while exposing its active child.
    pub active_descendant: Option<WidgetId>,
    /// Selection state, when applicable.
    pub selected: Option<bool>,
    /// Text data, for editable nodes.
    pub text: Option<AccessibleText>,
    /// Typed toggle state (checkbox, switch, filter chip).
    pub toggled: Option<AccessibleToggled>,
    /// Open popup/list (combobox, menu button).
    pub expanded: Option<bool>,
    /// Live region: the reader announces changes of name/value.
    pub live: Option<AccessibleLive>,
    /// Hierarchical level (1..=6 for headings).
    pub level: Option<usize>,
    /// Numeric range (slider, progress): the reader announces value, minimum and
    /// maximum, and the native increment and decrement actions use the step.
    pub range: Option<AccessibleRange>,
    /// Sort order of a column header.
    pub sort: Option<AccessibleSort>,
    /// Current item of a set (page, step, date...).
    pub current: Option<AccessibleCurrent>,
    /// 1-based position within the set (`aria-posinset`).
    pub pos_in_set: Option<usize>,
    /// Size of the set (`aria-setsize`).
    pub set_size: Option<usize>,
    /// List, tree or grid that accepts multiple selection.
    pub multiselectable: bool,
    /// Required field.
    pub required: bool,
    /// 0-based row of the cell or row (the web mirror adds 1).
    pub row_index: Option<usize>,
    /// 0-based column of the cell (the web mirror adds 1).
    pub column_index: Option<usize>,
    /// Number of rows the node spans in the grid.
    pub row_span: Option<usize>,
    /// Number of columns the node spans in the grid.
    pub column_span: Option<usize>,
    /// Nodes this one controls (`aria-controls`).
    pub controls: Vec<WidgetId>,
    /// Kind of popup opened by the node.
    pub has_popup: Option<AccessibleHasPopup>,
    /// Multi-line text field.
    pub multiline: bool,
    /// Busy region (`aria-busy`): the content is loading.
    pub busy: bool,
    /// Modal dialog (`aria-modal`): the rest of the tree becomes inert.
    pub modal: bool,
    /// Declared orientation (`aria-orientation`). `None` lets the
    /// web mirror infer it from the shape for slider, scroll bar, divider and
    /// progress.
    pub orientation: Option<AccessibleOrientation>,
    /// Outside the exposed tree (`aria-hidden`).
    pub hidden: bool,
    /// Mounted, but scrolled wholly out of the area that shows it
    /// (a list row, a tab, a grid cell past the edge). `bounds` is then its
    /// real place, outside that area, so assistive technology can scroll it
    /// into view; see [`within`](Self::within).
    pub offscreen: bool,
    /// Keyboard shortcut of the item (`aria-keyshortcuts`).
    pub key_shortcuts: Option<String>,
    /// Takes the activate action although its role does not (a list
    /// item with a click handler). See [`AccessibleNode::activates`].
    pub activatable: bool,
    /// The address a link leads to (`/plates?page=2`). The web
    /// mirror makes the element a real `<a href>`, so the browser's own
    /// link actions (open in a new tab, copy the address) work on it.
    pub link_url: Option<String>,
    /// The node scrolls its content: offsets and how far they go.
    /// The native bridge publishes them and offers the scroll actions
    /// ([`SemanticAction::ScrollUp`], [`SemanticAction::ScrollDown`]).
    pub scroll: Option<AccessibleScroll>,
    /// For a node a widget returns from `virtual_accessibility_nodes`: the
    /// other virtual node of that widget it sits inside (an option inside
    /// its section group, the group inside the list box). `None`, or an id
    /// the widget did not return in the same call, puts it directly under
    /// the widget's own node; a cycle falls back the same way. Ignored on
    /// any other node.
    pub virtual_parent: Option<WidgetId>,
}

/// Scroll position of a scrolling node, in dp: the offsets go from 0
/// to their maximum (`0` on an axis that does not scroll).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AccessibleScroll {
    /// Horizontal offset.
    pub x: f32,
    /// Largest horizontal offset.
    pub x_max: f32,
    /// Vertical offset.
    pub y: f32,
    /// Largest vertical offset.
    pub y_max: f32,
}

impl AccessibleScroll {
    /// The node can scroll back up (or left).
    pub fn can_scroll_back(&self) -> bool {
        self.y > 0.0 || self.x > 0.0
    }
    /// The node can scroll further down (or right).
    pub fn can_scroll_forward(&self) -> bool {
        self.y < self.y_max || self.x < self.x_max
    }
}

/// Numeric value with bounds, for roles such as `Slider` and `ProgressBar`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AccessibleRange {
    /// Current value of the range.
    pub value: f64,
    /// Minimum value of the range: infinite (`f64::NEG_INFINITY`)
    /// when the range has no minimum; the bridges then publish none.
    pub min: f64,
    /// Maximum value of the range; infinite when it has none (see `min`).
    pub max: f64,
    /// Step of the increment and decrement actions; `None` uses 1% of the range.
    pub step: Option<f64>,
}

impl AccessibleRange {
    /// The minimum, when the range has one (a finite value).
    pub fn min_bound(&self) -> Option<f64> {
        self.min.is_finite().then_some(self.min)
    }
    /// The maximum, when the range has one (a finite value).
    pub fn max_bound(&self) -> Option<f64> {
        self.max.is_finite().then_some(self.max)
    }
    /// Creates a range with value, minimum and maximum.
    pub fn new(value: f64, min: f64, max: f64) -> Self {
        Self {
            value,
            min,
            max,
            step: None,
        }
    }
    /// Sets the step of the range.
    pub fn with_step(mut self, step: f64) -> Self {
        self.step = (step.is_finite() && step > 0.0).then_some(step);
        self
    }
    /// Effective step: the declared one or 1% of the range.
    pub fn effective_step(&self) -> f64 {
        self.step.unwrap_or_else(|| {
            let step = ((self.max - self.min) / 100.0).abs();
            // An unbounded range steps by one.
            if step.is_finite() {
                step
            } else {
                1.0
            }
        })
    }
    /// Value after `steps` steps (negative decrements), clamped to the range.
    pub fn stepped(&self, steps: f64) -> f64 {
        let (lo, hi) = if self.min <= self.max {
            (self.min, self.max)
        } else {
            (self.max, self.min)
        };
        (self.value + steps * self.effective_step()).clamp(lo, hi)
    }
}

impl AccessibleNode {
    /// Creates a node with id, role and rectangle; the other fields start empty.
    pub fn new(id: WidgetId, role: AccessibilityRole, bounds: LayoutRect) -> Self {
        Self {
            id,
            role,
            label: None,
            value: None,
            is_focusable: false,
            is_focused: false,
            is_disabled: false,
            bounds,
            description: None,
            is_password: false,
            is_invalid: false,
            active_descendant: None,
            selected: None,
            text: None,
            toggled: None,
            expanded: None,
            live: None,
            level: None,
            range: None,
            sort: None,
            current: None,
            pos_in_set: None,
            set_size: None,
            multiselectable: false,
            required: false,
            row_index: None,
            column_index: None,
            row_span: None,
            column_span: None,
            controls: Vec::new(),
            has_popup: None,
            multiline: false,
            busy: false,
            modal: false,
            orientation: None,
            hidden: false,
            offscreen: false,
            key_shortcuts: None,
            activatable: false,
            link_url: None,
            scroll: None,
            virtual_parent: None,
        }
    }

    /// Nests this virtual node inside `parent`, another virtual node of the
    /// same widget (see [`AccessibleNode::virtual_parent`]).
    pub fn with_virtual_parent(mut self, parent: WidgetId) -> Self {
        self.virtual_parent = Some(parent);
        self
    }

    /// The node scrolls (see [`AccessibleNode::scroll`]).
    pub fn with_scroll(mut self, scroll: AccessibleScroll) -> Self {
        self.scroll = Some(scroll);
        self
    }

    /// The address the link leads to (see [`AccessibleNode::link_url`]).
    pub fn with_link_url(mut self, url: Option<String>) -> Self {
        self.link_url = url.filter(|u| !u.is_empty());
        self
    }

    /// 1-based position `pos` in a set of `size` items.
    pub fn with_position(mut self, pos: usize, size: usize) -> Self {
        self.pos_in_set = Some(pos);
        self.set_size = Some(size);
        self
    }
    /// Sets the column sort order (`aria-sort`).
    pub fn with_sort(mut self, sort: AccessibleSort) -> Self {
        self.sort = Some(sort);
        self
    }
    /// Sets the current item (`aria-current`).
    pub fn with_current(mut self, current: AccessibleCurrent) -> Self {
        self.current = Some(current);
        self
    }
    /// Sets whether the node accepts multiple selection.
    pub fn with_multiselectable(mut self, multiselectable: bool) -> Self {
        self.multiselectable = multiselectable;
        self
    }
    /// Sets whether the field is required.
    pub fn with_required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }
    /// 0-based row and column.
    pub fn with_cell(mut self, row: usize, column: usize) -> Self {
        self.row_index = Some(row);
        self.column_index = Some(column);
        self
    }
    /// Sets how many rows and columns the node spans in the grid.
    pub fn with_span(mut self, rows: usize, columns: usize) -> Self {
        self.row_span = Some(rows);
        self.column_span = Some(columns);
        self
    }
    /// Sets the widgets this node controls.
    pub fn with_controls(mut self, controls: Vec<WidgetId>) -> Self {
        self.controls = controls;
        self
    }
    /// Sets the kind of popup the node opens.
    pub fn with_has_popup(mut self, popup: AccessibleHasPopup) -> Self {
        self.has_popup = Some(popup);
        self
    }
    /// Marks the region as busy (`aria-busy`).
    pub fn with_busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }
    /// Modal dialog (`aria-modal`).
    pub fn with_modal(mut self, modal: bool) -> Self {
        self.modal = modal;
        self
    }
    /// Declared orientation (`aria-orientation`).
    pub fn with_orientation(mut self, orientation: AccessibleOrientation) -> Self {
        self.orientation = Some(orientation);
        self
    }
    /// Places the node in `viewport`, the area that shows it (a
    /// scroll area, a list's window). Its bounds become the visible part of
    /// its rectangle; when no part shows, it keeps its real rectangle and is
    /// marked [`offscreen`](Self::offscreen). Every widget that clips the
    /// nodes of its items calls this, instead of intersecting the rectangles
    /// itself: an intersection left the hidden items with no area, a focus
    /// ring nowhere and no place to scroll to.
    pub fn within(mut self, viewport: LayoutRect) -> Self {
        let r = self.bounds;
        if r.width <= 0.0 || r.height <= 0.0 {
            return self;
        }
        let visible = r.intersect(viewport);
        if visible.width > 0.0 && visible.height > 0.0 {
            self.bounds = visible;
            self.offscreen = false;
            let finger = cut_parts::finger(self.id, r);
            cut_parts::note(self.id, visible, r, [1.0; 2], finger);
        } else {
            self.offscreen = true;
        }
        self
    }
    /// The whole rectangle of the node: `bounds`, plus the part its viewport
    /// cuts off ([`within`](Self::within)). The cut part is remembered by
    /// thread, for the inspector's auditor; without the `inspector` feature
    /// this is always `bounds`.
    pub fn whole_bounds(&self) -> LayoutRect {
        cut_parts::whole(self.id, self.bounds).unwrap_or(self.bounds)
    }
    /// Declares the area a finger reaches for a part whose presses the
    /// component handles itself, when it is not `bounds`: `drawn` is the box
    /// that is seen and aimed at, `finger` the box where a finger's press goes
    /// to the part while all of it shows. The component's own hit test and
    /// this declaration use the same rectangles. Remembered like the cut part
    /// of [`whole_bounds`](Self::whole_bounds), for the inspector's auditor:
    /// assistive technology keeps `bounds`, and without the `inspector`
    /// feature this does nothing.
    pub fn with_finger_area(self, drawn: LayoutRect, finger: LayoutRect) -> Self {
        let scale = cut_parts::scale(self.id, self.bounds);
        let whole = self.whole_bounds();
        cut_parts::note(self.id, self.bounds, whole, scale, Some([drawn, finger]));
        self
    }
    /// What [`with_finger_area`](Self::with_finger_area) declared: the drawn
    /// box and the finger's box.
    pub fn finger_area(&self) -> Option<(LayoutRect, LayoutRect)> {
        cut_parts::finger(self.id, self.bounds).map(|[drawn, finger]| (drawn, finger))
    }
    /// The scroll position in the units of `bounds`: under a transform that
    /// scales the node, `scroll` stays in the node's own dp. The scale is
    /// remembered like the cut part of [`whole_bounds`](Self::whole_bounds).
    pub fn scroll_in_window(&self) -> Option<AccessibleScroll> {
        let [x, y] = cut_parts::scale(self.id, self.bounds);
        self.scroll.map(|s| AccessibleScroll {
            x: s.x * x,
            x_max: s.x_max * x,
            y: s.y * y,
            y_max: s.y_max * y,
        })
    }
    /// Takes the node's rectangles and its text geometry through `matrix`.
    pub fn transform_geometry(&mut self, matrix: crate::geometry::Affine2) {
        let whole = self.whole_bounds();
        let before = self.bounds;
        let cut = whole != before;
        self.bounds = matrix.bounds(before);
        let grown = |after: f32, before: f32| if before > 0.0 { after / before } else { 1.0 };
        let [x, y] = cut_parts::scale(self.id, before);
        let scale = [
            x * grown(self.bounds.width, before.width),
            y * grown(self.bounds.height, before.height),
        ];
        let finger = cut_parts::finger(self.id, before);
        if cut || finger.is_some() || (self.scroll.is_some() && scale != [1.0; 2]) {
            let finger = finger.map(|areas| areas.map(|r| matrix.bounds(r)));
            cut_parts::note(self.id, self.bounds, matrix.bounds(whole), scale, finger);
        }
        if let Some(text) = &mut self.text {
            text.transform_geometry(matrix);
        }
    }
    /// Hides the node from assistive technology (`aria-hidden`).
    pub fn with_hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }
    /// Sets whether the field accepts multiple lines.
    pub fn with_multiline(mut self, multiline: bool) -> Self {
        self.multiline = multiline;
        self
    }

    /// Sets the range of values.
    pub fn with_range(mut self, range: AccessibleRange) -> Self {
        self.range = Some(range);
        self
    }

    /// Sets the selection state.
    pub fn with_selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }
    /// Sets the toggle state.
    pub fn with_toggled(mut self, toggled: impl Into<AccessibleToggled>) -> Self {
        self.toggled = Some(toggled.into());
        self
    }
    /// Sets whether the node is expanded.
    pub fn with_expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }
    /// Sets the politeness of a live region.
    pub fn with_live(mut self, live: AccessibleLive) -> Self {
        self.live = Some(live);
        self
    }
    /// Sets the hierarchical level, for example of headings.
    pub fn with_level(mut self, level: usize) -> Self {
        self.level = Some(level);
        self
    }

    /// Sets the label.
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// Keyboard shortcut (`aria-keyshortcuts`).
    pub fn with_key_shortcuts(mut self, shortcuts: Option<String>) -> Self {
        self.key_shortcuts = shortcuts;
        self
    }
    /// The node takes the activate action (screen reader double tap,
    /// MCP `click`) even when its role is not activatable.
    pub fn with_activatable(mut self, activatable: bool) -> Self {
        self.activatable = activatable;
        self
    }
    /// Whether the activate action reaches the node: an activatable role or
    /// [`with_activatable`](Self::with_activatable).
    pub fn activates(&self) -> bool {
        self.activatable || self.role.is_activatable()
    }
    /// Where an activation of this node lands, given the box `rect`
    /// of the widget that receives it: the middle of what the node says it
    /// is, when that point lies in the box (an open select's header, not
    /// the list grown under it); else the middle of the box. Every path that
    /// clicks a node for assistive technology (AccessKit, the web, the MCP)
    /// uses it.
    pub fn activation_point(&self, rect: LayoutRect) -> (f32, f32) {
        let b = self.bounds;
        let (x, y) = (b.x + b.width * 0.5, b.y + b.height * 0.5);
        if b.width > 0.0 && b.height > 0.0 && rect.contains_point(x, y) {
            (x, y)
        } else {
            (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5)
        }
    }
    /// Sets the complementary description.
    pub fn with_description(mut self, description: Option<String>) -> Self {
        self.description = description;
        self
    }
    /// Marks the field as a password.
    pub fn with_password(mut self, password: bool) -> Self {
        self.is_password = password;
        self
    }
    /// Marks the value as invalid.
    pub fn with_invalid(mut self, invalid: bool) -> Self {
        self.is_invalid = invalid;
        self
    }

    /// Sets the textual value.
    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// Sets whether the node can receive focus.
    pub fn with_focusable(mut self, focusable: bool) -> Self {
        self.is_focusable = focusable;
        self
    }

    /// Sets whether the node has focus.
    pub fn with_focused(mut self, focused: bool) -> Self {
        self.is_focused = focused;
        self
    }

    /// Sets whether the node is disabled.
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.is_disabled = disabled;
        self
    }
}

/// What only the inspector reads of a node, kept beside it: the whole
/// rectangle of one its viewport cuts, and the finger area a part declares.
#[cfg(feature = "inspector")]
mod cut_parts {
    use super::{LayoutRect, WidgetId};
    use std::collections::HashMap;

    /// Nodes remembered before the ids that are gone are dropped.
    const MOST: usize = 4096;

    #[derive(Clone, Copy)]
    struct Note {
        visible: LayoutRect,
        whole: LayoutRect,
        /// Window units per dp of the node, on each axis.
        scale: [f32; 2],
        /// Drawn box and finger's box the component declared.
        finger: Option<[LayoutRect; 2]>,
        /// Tree being built when the note was taken.
        tree: u64,
    }

    #[derive(Default)]
    struct Book {
        notes: HashMap<WidgetId, Note>,
        tree: u64,
        /// Size at which the notes of older trees are dropped.
        limit: usize,
    }

    iron_thread_store::thread_store! {
        static BOOK: std::cell::RefCell<Option<Book>> = const { std::cell::RefCell::new(None) };
    }

    /// A new tree starts: it notes its cut nodes again as it is built.
    pub(super) fn new_tree() {
        let _ = BOOK.try_with(|book| {
            if let Some(book) = book.borrow_mut().as_mut() {
                book.tree = book.tree.wrapping_add(1);
            }
        });
    }

    /// Notes that `visible` is what shows of `whole`; forgets a node that
    /// shows whole at its own size and declares no finger area.
    pub(super) fn note(
        id: WidgetId,
        visible: LayoutRect,
        whole: LayoutRect,
        scale: [f32; 2],
        finger: Option<[LayoutRect; 2]>,
    ) {
        let _ = BOOK.try_with(|book| {
            let mut book = book.borrow_mut();
            if visible == whole && scale == [1.0; 2] && finger.is_none() {
                if let Some(book) = book.as_mut() {
                    book.notes.remove(&id);
                }
                return;
            }
            let book = book.get_or_insert_with(Book::default);
            let tree = book.tree;
            if book.notes.len() >= book.limit.max(MOST) && !book.notes.contains_key(&id) {
                // The tree being built and the one before it stay whole.
                book.notes.retain(|_, n| tree.wrapping_sub(n.tree) <= 1);
                book.limit = book.notes.len().saturating_mul(2);
            }
            let note = Note {
                visible,
                whole,
                scale,
                finger,
                tree,
            };
            book.notes.insert(id, note);
        });
    }

    /// The note of a node that shows at `bounds`. One taken for another
    /// place of the node is out of date and does not count.
    fn read(id: WidgetId, bounds: LayoutRect) -> Option<Note> {
        BOOK.try_with(|book| {
            let book = book.borrow();
            let note = book.as_ref()?.notes.get(&id)?;
            (note.visible == bounds).then_some(*note)
        })
        .ok()
        .flatten()
    }

    pub(super) fn whole(id: WidgetId, bounds: LayoutRect) -> Option<LayoutRect> {
        read(id, bounds).map(|n| n.whole)
    }

    pub(super) fn scale(id: WidgetId, bounds: LayoutRect) -> [f32; 2] {
        read(id, bounds).map_or([1.0; 2], |n| n.scale)
    }

    pub(super) fn finger(id: WidgetId, bounds: LayoutRect) -> Option<[LayoutRect; 2]> {
        read(id, bounds)?.finger
    }
}

#[cfg(not(feature = "inspector"))]
mod cut_parts {
    use super::{LayoutRect, WidgetId};

    pub(super) fn new_tree() {}

    pub(super) fn note(
        _: WidgetId,
        _: LayoutRect,
        _: LayoutRect,
        _: [f32; 2],
        _: Option<[LayoutRect; 2]>,
    ) {
    }

    pub(super) fn finger(_: WidgetId, _: LayoutRect) -> Option<[LayoutRect; 2]> {
        None
    }

    pub(super) fn scale(_: WidgetId, _: LayoutRect) -> [f32; 2] {
        [1.0; 2]
    }

    pub(super) fn whole(_: WidgetId, _: LayoutRect) -> Option<LayoutRect> {
        None
    }
}

/// Accessible semantic tree representing the full component hierarchy for assistive technologies.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AccessibilityTree {
    /// Root node of the tree, if any.
    pub root: Option<AccessibleNode>,
    /// Nodes indexed by widget id.
    pub nodes: std::collections::HashMap<WidgetId, AccessibleNode>,
    /// Children of each widget, in insertion order.
    pub children: std::collections::HashMap<WidgetId, Vec<WidgetId>>,
    /// Semantic children without their own layout/widget; actions route to this owner.
    pub virtual_owners: std::collections::HashMap<WidgetId, WidgetId>,
}

impl AccessibilityTree {
    /// Creates an empty tree.
    pub fn new() -> Self {
        cut_parts::new_tree();
        Self::default()
    }

    /// Inserts a node, linking it to the parent when given.
    pub fn insert_node(&mut self, node: AccessibleNode, parent_id: Option<WidgetId>) {
        let id = node.id;
        self.nodes.insert(id, node);
        if let Some(pid) = parent_id {
            self.children.entry(pid).or_default().push(id);
        } else if self.root.is_none() {
            if let Some(n) = self.nodes.get(&id) {
                self.root = Some(n.clone());
            }
        }
    }

    /// Number of nodes in the tree.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Returns the focused node, if any.
    pub fn find_focused(&self) -> Option<&AccessibleNode> {
        self.nodes.values().find(|n| n.is_focused)
    }
    /// Applies the runtime focus, marking the given widget as focused.
    pub fn apply_runtime_focus(&mut self, focus: Option<WidgetId>) {
        for node in self.nodes.values_mut() {
            node.is_focused = Some(node.id) == focus && node.is_focusable && !node.is_disabled;
        }
        if let Some(root) = &mut self.root {
            if let Some(node) = self.nodes.get(&root.id) {
                *root = node.clone();
            }
        }
    }
}

/// A message requested by [`announce`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Announcement {
    /// Text to be announced.
    pub text: String,
    /// Politeness of the announcement.
    pub live: AccessibleLive,
}

/// Messages kept in the queue between two frames; the oldest are dropped.
pub const ANNOUNCE_CAPACITY: usize = 8;

/// Fixed id of the hidden `Status` node that hosts insert in order to announce.
pub const ANNOUNCER_NODE_ID: WidgetId = WidgetId(u64::MAX - 0xA11);

iron_thread_store::thread_store! {
    static ANNOUNCEMENTS: std::cell::RefCell<std::collections::VecDeque<Announcement>> =
        const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
}

/// Asks the screen reader to read `text` without moving focus. The queue is
/// per thread (the UI's), limited to [`ANNOUNCE_CAPACITY`]; the host drains it
/// every frame with an [`Announcer`]. `AccessibleLive::Off` and empty text are
/// ignored.
pub fn announce(text: impl Into<String>, live: AccessibleLive) {
    let text = text.into();
    if live == AccessibleLive::Off || text.trim().is_empty() {
        return;
    }
    ANNOUNCEMENTS.with(|queue| {
        let mut queue = queue.borrow_mut();
        while queue.len() >= ANNOUNCE_CAPACITY {
            queue.pop_front();
        }
        queue.push_back(Announcement { text, live });
    });
}

/// Messages pending on this thread.
pub fn pending_announcements() -> usize {
    ANNOUNCEMENTS.with(|queue| queue.borrow().len())
}

/// Takes out the pending messages. With no messages, it does not allocate.
pub fn take_announcements() -> Vec<Announcement> {
    ANNOUNCEMENTS.with(|queue| {
        let mut queue = queue.borrow_mut();
        if queue.is_empty() {
            Vec::new()
        } else {
            queue.drain(..).collect()
        }
    })
}

/// Host state for announcing: keeps the last message and publishes it in a hidden
/// `Status` node with a fixed id ([`ANNOUNCER_NODE_ID`]). A counter toggles an
/// invisible marker in the text, so that the same repeated phrase is read
/// again (the reader only reacts to a change).
#[derive(Debug, Clone, Default)]
pub struct Announcer {
    current: Option<Announcement>,
    counter: u64,
}

impl Announcer {
    /// Creates an announcer with no pending announcements.
    pub fn new() -> Self {
        Self::default()
    }

    /// Drains the thread's queue; returns `true` if a new message arrived. The
    /// messages of the same frame are joined; an assertive one makes the batch
    /// assertive. With no messages, it does not allocate.
    pub fn drain(&mut self) -> bool {
        let batch = take_announcements();
        if batch.is_empty() {
            return false;
        }
        let live = if batch.iter().any(|a| a.live == AccessibleLive::Assertive) {
            AccessibleLive::Assertive
        } else {
            AccessibleLive::Polite
        };
        let text = batch
            .into_iter()
            .map(|a| a.text)
            .collect::<Vec<_>>()
            .join(". ");
        self.counter = self.counter.wrapping_add(1);
        self.current = Some(Announcement { text, live });
        true
    }

    /// Last message published.
    pub fn current(&self) -> Option<&Announcement> {
        self.current.as_ref()
    }

    /// Messages drained so far.
    pub fn count(&self) -> u64 {
        self.counter
    }

    /// Hidden `Status` node (empty rectangle) with the last message.
    pub fn node(&self) -> Option<AccessibleNode> {
        let message = self.current.as_ref()?;
        let mut label = message.text.clone();
        if self.counter % 2 == 1 {
            label.push('\u{200B}');
        }
        Some(
            AccessibleNode::new(
                ANNOUNCER_NODE_ID,
                AccessibilityRole::Status,
                LayoutRect::default(),
            )
            .with_live(message.live)
            .with_label(label),
        )
    }

    /// Inserts the announcement node as a child of the root of `tree`.
    pub fn apply(&self, tree: &mut AccessibilityTree) {
        let (Some(node), Some(root)) = (self.node(), tree.root.as_ref().map(|r| r.id)) else {
            return;
        };
        let children = tree.children.entry(root).or_default();
        if !children.contains(&ANNOUNCER_NODE_ID) {
            children.push(ANNOUNCER_NODE_ID);
        }
        tree.nodes.insert(ANNOUNCER_NODE_ID, node);
    }
}

/// Semantic action requested by an assistive technology or by a DOM mirror
/// independent of any native adapter. Hosts without AccessKit
/// (browser) deliver these actions to the engine; the engine remains the single
/// source of truth. `iron_engine_core::core::semantic_dispatch::dispatch_semantic_action`
/// delivers it.
///
/// Non-exhaustive: new actions may be added, so a `match` on it
/// needs a wildcard arm.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum SemanticAction {
    /// Moves keyboard focus to the node (if focusable).
    Focus(WidgetId),
    /// Activates the node (click/activation), like AccessKit's `Action::Click`.
    Click(WidgetId),
    /// One step up on a numeric range.
    Increment(WidgetId),
    /// One step down on a numeric range.
    Decrement(WidgetId),
    /// Absolute numeric value on a range.
    SetNumeric(WidgetId, f64),
    /// New text for an editable field (on a numeric range, a number as text).
    SetValue(WidgetId, String),
    /// Expands a collapsed node (accordion section, tree item, sheet
    /// handle), like AccessKit's `Action::Expand`. Nothing happens when the
    /// node is already expanded or not expandable.
    Expand(WidgetId),
    /// Collapses an expanded node, like AccessKit's
    /// `Action::Collapse`. Nothing happens when it is already collapsed.
    Collapse(WidgetId),
    /// Scrolls a scrolling node (one with
    /// [`AccessibleNode::scroll`]) back by a page, like AccessKit's
    /// `Action::ScrollUp`.
    ScrollUp(WidgetId),
    /// Scrolls a scrolling node forward by a page
    /// (`Action::ScrollDown`).
    ScrollDown(WidgetId),
    /// Scrolls the views around the node until it is in sight
    /// (`Action::ScrollIntoView`), as keyboard focus does.
    ScrollIntoView(WidgetId),
}

impl SemanticAction {
    /// Target node of the action.
    pub fn target(&self) -> WidgetId {
        match self {
            Self::Focus(id)
            | Self::Click(id)
            | Self::Increment(id)
            | Self::Decrement(id)
            | Self::SetNumeric(id, _)
            | Self::SetValue(id, _)
            | Self::Expand(id)
            | Self::Collapse(id)
            | Self::ScrollUp(id)
            | Self::ScrollDown(id)
            | Self::ScrollIntoView(id) => *id,
        }
    }
}

#[cfg(test)]
mod role_table_tests {
    use super::*;

    #[test]
    fn the_table_lists_every_role_once_with_its_own_name() {
        assert_eq!(AccessibilityRole::ALL.len(), 49);
        let mut names: Vec<_> = AccessibilityRole::ALL.iter().map(|r| r.short()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), AccessibilityRole::ALL.len());
        for role in AccessibilityRole::ALL {
            assert_eq!(role.short(), format!("{role:?}"));
        }
    }

    #[test]
    fn from_name_accepts_the_table_name_and_the_previous_debug_name_in_any_case() {
        for role in AccessibilityRole::ALL {
            let short = role.short();
            let previous = format!("{role:?}");
            for name in [
                short.to_owned(),
                short.to_uppercase(),
                short.to_lowercase(),
                format!(" {short} "),
                previous.clone(),
                previous.to_uppercase(),
                previous.to_lowercase(),
            ] {
                assert_eq!(AccessibilityRole::from_name(&name), Some(*role), "{name:?}");
            }
        }
        assert_eq!(AccessibilityRole::from_name("no such role"), None);
        assert_eq!(AccessibilityRole::from_name(""), None);
    }

    #[test]
    fn only_plain_text_and_the_window_have_no_aria_role() {
        for role in AccessibilityRole::ALL {
            assert_eq!(
                role.aria().is_none(),
                matches!(
                    role,
                    AccessibilityRole::StaticText | AccessibilityRole::Window
                ),
                "{role:?}"
            );
        }
    }

    #[test]
    fn live_regions_are_alert_and_status() {
        for role in AccessibilityRole::ALL {
            let expected = match role {
                AccessibilityRole::Alert => Some(AccessibleLive::Assertive),
                AccessibilityRole::Status => Some(AccessibleLive::Polite),
                _ => None,
            };
            assert_eq!(role.default_live(), expected, "{role:?}");
        }
    }

    #[test]
    fn roles_differ_in_how_they_activate_are_named_and_toggle() {
        use AccessibilityRole as R;
        let having = |property: fn(R) -> bool| {
            let mut roles: Vec<_> = R::ALL.iter().copied().filter(|r| property(*r)).collect();
            roles.sort_by_key(|r| r.short());
            roles
        };
        assert_eq!(
            having(R::is_activatable),
            [
                R::Button,
                R::CheckBox,
                R::ComboBox,
                R::Disclosure,
                R::GridCell,
                R::Link,
                R::ListBoxOption,
                R::MenuItem,
                R::MenuItemCheckBox,
                R::MenuItemRadio,
                R::RadioButton,
                R::Switch,
                R::Tab,
                R::TreeItem,
            ]
        );
        assert_eq!(
            having(R::is_named_by_content),
            [R::Alert, R::Heading, R::StaticText, R::Status, R::Tooltip]
        );
        assert_eq!(
            having(R::is_checked_style),
            [
                R::CheckBox,
                R::MenuItem,
                R::MenuItemCheckBox,
                R::MenuItemRadio,
                R::RadioButton,
                R::Switch,
            ]
        );
    }

    #[test]
    fn a_role_name_may_be_split_into_words() {
        for name in ["list box option", "List_Box-Option", "listboxoption"] {
            assert_eq!(
                AccessibilityRole::from_name(name),
                Some(AccessibilityRole::ListBoxOption),
                "{name:?}"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Affine2;

    const BOX: LayoutRect = LayoutRect::new(10.0, 20.0, 40.0, 30.0);

    fn node(id: u64) -> AccessibleNode {
        AccessibleNode::new(WidgetId(id), AccessibilityRole::Group, BOX)
    }

    fn text(value: &str, lines: &[u64]) -> AccessibleText {
        AccessibleText {
            run: WidgetId(1),
            value: value.to_owned(),
            anchor: 0,
            focus: 0,
            readonly: false,
            line_runs: lines.iter().copied().map(WidgetId).collect(),
            geometry: Vec::new(),
            anchor_affinity: Default::default(),
            focus_affinity: Default::default(),
        }
    }

    #[test]
    fn a_node_inserted_under_a_parent_is_its_last_child() {
        let mut tree = AccessibilityTree::new();
        assert_eq!((tree.node_count(), tree.root.is_none()), (0, true));
        tree.insert_node(node(1), None);
        tree.insert_node(node(2), Some(WidgetId(1)));
        tree.insert_node(node(3), Some(WidgetId(1)));
        tree.insert_node(node(4), Some(WidgetId(3)));
        assert_eq!(tree.node_count(), 4);
        assert_eq!(tree.root.as_ref().map(|n| n.id), Some(WidgetId(1)));
        assert_eq!(
            tree.children.get(&WidgetId(1)),
            Some(&vec![WidgetId(2), WidgetId(3)])
        );
        assert_eq!(tree.children.get(&WidgetId(3)), Some(&vec![WidgetId(4)]));
        assert_eq!(tree.children.len(), 2);
        assert_eq!(tree.nodes.get(&WidgetId(4)), Some(&node(4)));
    }

    #[test]
    fn the_first_node_without_a_parent_stays_the_root() {
        let mut tree = AccessibilityTree::new();
        tree.insert_node(node(5), Some(WidgetId(9)));
        assert_eq!(tree.root, None, "a child is never the root");
        tree.insert_node(node(9), None);
        tree.insert_node(node(7), None);
        assert_eq!(tree.root, Some(node(9)));
        assert_eq!(tree.node_count(), 3);
    }

    #[test]
    fn runtime_focus_marks_only_the_given_node_if_it_takes_focus() {
        let mut tree = AccessibilityTree::new();
        tree.insert_node(node(1).with_focusable(true), None);
        tree.insert_node(
            node(2).with_focusable(true).with_focused(true),
            Some(WidgetId(1)),
        );
        tree.insert_node(
            node(3).with_focusable(true).with_disabled(true),
            Some(WidgetId(1)),
        );
        tree.insert_node(node(4), Some(WidgetId(1)));
        let focused = |tree: &AccessibilityTree| tree.find_focused().map(|n| n.id);
        assert_eq!(focused(&tree), Some(WidgetId(2)));

        tree.apply_runtime_focus(Some(WidgetId(1)));
        assert_eq!(focused(&tree), Some(WidgetId(1)));
        // The copy kept as the root follows.
        assert!(tree.root.as_ref().is_some_and(|n| n.is_focused));

        for refused in [Some(WidgetId(3)), Some(WidgetId(4)), None] {
            tree.apply_runtime_focus(refused);
            assert_eq!(focused(&tree), None, "{refused:?}");
            assert!(tree.root.as_ref().is_some_and(|n| !n.is_focused));
        }
    }

    #[test]
    fn a_text_without_line_ids_is_one_run() {
        assert_eq!(
            text("a\nb", &[]).runs(),
            vec![(WidgetId(1), "a\nb".to_owned(), 0)]
        );
    }

    #[test]
    fn lines_start_at_their_offset_in_graphemes() {
        // An "e" with a combining accent is one grapheme.
        assert_eq!(
            text("ab\ne\u{301}c\n", &[7, 8, 9]).runs(),
            vec![
                (WidgetId(7), "ab\n".to_owned(), 0),
                (WidgetId(8), "e\u{301}c\n".to_owned(), 3),
                (WidgetId(9), String::new(), 6),
            ]
        );
        assert_eq!(
            text("ab\nc", &[7, 8]).runs(),
            vec![
                (WidgetId(7), "ab\n".to_owned(), 0),
                (WidgetId(8), "c".to_owned(), 3),
            ]
        );
        assert_eq!(text("", &[7]).runs(), vec![(WidgetId(7), String::new(), 0)]);
        // Line ids that do not match the text say nothing.
        assert_eq!(text("ab\nc", &[7]).runs(), vec![]);
    }

    #[test]
    fn native_runs_come_from_the_geometry_when_there_is_one() {
        let mut text = text("ab\nc", &[7, 8]);
        assert_eq!(text.native_runs(), text.runs());
        text.geometry.push(AccessibleTextRunGeometry {
            id: WidgetId(30),
            value: "b".to_owned(),
            start: 1,
            bounds: BOX,
            positions: vec![0.0],
            widths: vec![8.0],
            rtl: false,
            transform: Affine2::translation(1.0, 2.0),
        });
        assert_eq!(text.native_runs(), vec![(WidgetId(30), "b".to_owned(), 1)]);
        // The new matrix applies after the one of the fragment.
        text.transform_geometry(Affine2::scale(3.0, 5.0));
        assert_eq!(
            text.geometry[0].transform,
            Affine2([3.0, 0.0, 0.0, 5.0, 3.0, 10.0])
        );
    }

    #[test]
    fn a_scrolling_node_knows_which_way_it_can_still_go() {
        let at = |x, y| {
            let scroll = AccessibleScroll {
                x,
                x_max: 50.0,
                y,
                y_max: 90.0,
            };
            (scroll.can_scroll_back(), scroll.can_scroll_forward())
        };
        assert_eq!(at(0.0, 0.0), (false, true));
        assert_eq!(at(50.0, 90.0), (true, false));
        // One axis is enough.
        assert_eq!(at(0.0, 90.0), (true, true));
        assert_eq!(at(50.0, 0.0), (true, true));
        let still = AccessibleScroll::default();
        assert!(!still.can_scroll_back() && !still.can_scroll_forward());
    }

    #[test]
    fn a_range_steps_by_its_step_and_stops_at_its_bounds() {
        let range = AccessibleRange::new(30.0, 10.0, 60.0);
        assert_eq!(range.effective_step(), 0.5, "1% of 50");
        assert_eq!(range.stepped(4.0), 32.0);
        let range = range.with_step(7.0);
        assert_eq!(range.effective_step(), 7.0);
        assert_eq!(range.stepped(-2.0), 16.0);
        assert_eq!((range.stepped(-3.0), range.stepped(5.0)), (10.0, 60.0));
        // Bounds given the other way round still hold.
        let reversed = AccessibleRange::new(30.0, 60.0, 10.0);
        assert_eq!(reversed.effective_step(), 0.5);
        assert_eq!(
            (reversed.stepped(-90.0), reversed.stepped(90.0)),
            (10.0, 60.0)
        );
    }

    #[test]
    fn a_step_that_goes_nowhere_is_ignored() {
        for step in [0.0, -2.0, f64::NAN, f64::INFINITY] {
            let range = AccessibleRange::new(3.0, 0.0, 200.0).with_step(step);
            assert_eq!(range.step, None, "{step}");
            assert_eq!(range.effective_step(), 2.0, "{step}");
        }
    }

    #[test]
    fn a_range_without_a_bound_reports_none_and_steps_by_one() {
        let range = AccessibleRange::new(3.0, -4.0, f64::INFINITY);
        assert_eq!((range.min_bound(), range.max_bound()), (Some(-4.0), None));
        assert_eq!(range.stepped(2.0), 5.0);
        let range = AccessibleRange::new(3.0, f64::NEG_INFINITY, 8.0);
        assert_eq!((range.min_bound(), range.max_bound()), (None, Some(8.0)));
    }

    #[test]
    fn a_node_partly_in_view_shows_only_its_visible_part() {
        let mut half = node(1);
        half.offscreen = true;
        let half = half.within(LayoutRect::new(0.0, 0.0, 30.0, 35.0));
        assert_eq!(half.bounds, LayoutRect::new(10.0, 20.0, 20.0, 15.0));
        assert!(!half.offscreen);
    }

    #[test]
    fn a_node_out_of_view_keeps_its_place_and_is_offscreen() {
        // Past the right edge, past the bottom edge, and only touching it.
        for viewport in [
            LayoutRect::new(0.0, 0.0, 5.0, 100.0),
            LayoutRect::new(0.0, 0.0, 100.0, 5.0),
            LayoutRect::new(0.0, 0.0, 100.0, 20.0),
            LayoutRect::new(0.0, 0.0, 10.0, 100.0),
        ] {
            let away = node(1).within(viewport);
            assert!(away.offscreen, "{viewport:?}");
            assert_eq!(away.bounds, BOX, "{viewport:?}");
        }
        // A node with no area has nothing to clip.
        for (width, height) in [(0.0, 5.0), (5.0, 0.0)] {
            let mut empty = node(1);
            empty.bounds = LayoutRect::new(500.0, 500.0, width, height);
            assert_eq!(empty.clone().within(BOX), empty);
        }
    }

    #[test]
    fn an_activation_lands_in_the_middle_of_the_node_or_of_the_widget() {
        let widget = LayoutRect::new(0.0, 0.0, 100.0, 80.0);
        assert_eq!(node(1).activation_point(widget), (30.0, 35.0));
        // The middle of the node is outside the widget.
        let other = LayoutRect::new(200.0, 100.0, 30.0, 10.0);
        assert_eq!(node(1).activation_point(other), (215.0, 105.0));
        for (width, height) in [(0.0, 5.0), (5.0, 0.0)] {
            let mut empty = node(1);
            empty.bounds = LayoutRect::new(1.0, 2.0, width, height);
            assert_eq!(empty.activation_point(widget), (50.0, 40.0));
        }
    }

    #[test]
    fn a_node_activates_by_its_role_or_when_asked_to() {
        assert!(!node(1).activates());
        assert!(node(1).with_activatable(true).activates());
        let button = AccessibleNode::new(WidgetId(1), AccessibilityRole::Button, BOX);
        assert!(button.activates());
    }

    /// Each builder changes its own fields and no other.
    #[test]
    fn a_builder_sets_only_its_own_fields() {
        fn check(built: AccessibleNode, set: impl FnOnce(&mut AccessibleNode)) {
            let mut want = node(1);
            assert_ne!(built, want, "the builder changed nothing");
            set(&mut want);
            assert_eq!(built, want);
        }
        let n = || node(1);
        check(n().with_virtual_parent(WidgetId(6)), |w| {
            w.virtual_parent = Some(WidgetId(6));
        });
        let scroll = AccessibleScroll {
            x: 1.0,
            x_max: 2.0,
            y: 3.0,
            y_max: 4.0,
        };
        check(n().with_scroll(scroll), |w| w.scroll = Some(scroll));
        check(n().with_link_url(Some("/a".into())), |w| {
            w.link_url = Some("/a".into());
        });
        check(n().with_position(3, 9), |w| {
            (w.pos_in_set, w.set_size) = (Some(3), Some(9));
        });
        check(n().with_sort(AccessibleSort::Descending), |w| {
            w.sort = Some(AccessibleSort::Descending);
        });
        check(n().with_current(AccessibleCurrent::Step), |w| {
            w.current = Some(AccessibleCurrent::Step);
        });
        check(n().with_multiselectable(true), |w| w.multiselectable = true);
        check(n().with_required(true), |w| w.required = true);
        check(n().with_cell(4, 7), |w| {
            (w.row_index, w.column_index) = (Some(4), Some(7));
        });
        check(n().with_span(2, 5), |w| {
            (w.row_span, w.column_span) = (Some(2), Some(5));
        });
        check(n().with_controls(vec![WidgetId(8)]), |w| {
            w.controls = vec![WidgetId(8)];
        });
        check(n().with_has_popup(AccessibleHasPopup::Tree), |w| {
            w.has_popup = Some(AccessibleHasPopup::Tree);
        });
        check(n().with_busy(true), |w| w.busy = true);
        check(n().with_modal(true), |w| w.modal = true);
        check(n().with_orientation(AccessibleOrientation::Vertical), |w| {
            w.orientation = Some(AccessibleOrientation::Vertical);
        });
        check(n().with_hidden(true), |w| w.hidden = true);
        check(n().with_multiline(true), |w| w.multiline = true);
        let range = AccessibleRange::new(1.0, 0.0, 2.0);
        check(n().with_range(range), |w| w.range = Some(range));
        check(n().with_selected(false), |w| w.selected = Some(false));
        check(n().with_toggled(true), |w| {
            w.toggled = Some(AccessibleToggled::True);
        });
        check(n().with_toggled(false), |w| {
            w.toggled = Some(AccessibleToggled::False);
        });
        check(n().with_expanded(false), |w| w.expanded = Some(false));
        check(n().with_live(AccessibleLive::Polite), |w| {
            w.live = Some(AccessibleLive::Polite);
        });
        check(n().with_level(2), |w| w.level = Some(2));
        check(n().with_label("name"), |w| w.label = Some("name".into()));
        check(n().with_key_shortcuts(Some("Ctrl+K".into())), |w| {
            w.key_shortcuts = Some("Ctrl+K".into());
        });
        check(n().with_activatable(true), |w| w.activatable = true);
        check(n().with_description(Some("more".into())), |w| {
            w.description = Some("more".into());
        });
        check(n().with_password(true), |w| w.is_password = true);
        check(n().with_invalid(true), |w| w.is_invalid = true);
        check(n().with_value("5"), |w| w.value = Some("5".into()));
        check(n().with_focusable(true), |w| w.is_focusable = true);
        check(n().with_focused(true), |w| w.is_focused = true);
        check(n().with_disabled(true), |w| w.is_disabled = true);
        // An empty address is no address.
        assert_eq!(n().with_link_url(Some(String::new())), n());
    }

    #[test]
    fn announcements_wait_in_order_until_they_are_taken() {
        announce("saved", AccessibleLive::Polite);
        announce("failed", AccessibleLive::Assertive);
        announce("unheard", AccessibleLive::Off);
        announce("  ", AccessibleLive::Polite);
        assert_eq!(pending_announcements(), 2);
        let said = |text: &str, live| Announcement {
            text: text.to_owned(),
            live,
        };
        assert_eq!(
            take_announcements(),
            vec![
                said("saved", AccessibleLive::Polite),
                said("failed", AccessibleLive::Assertive),
            ]
        );
        assert_eq!(pending_announcements(), 0);
        assert_eq!(take_announcements(), vec![]);
    }

    #[test]
    fn a_full_announcement_queue_forgets_the_oldest() {
        for n in 1..=10 {
            announce(n.to_string(), AccessibleLive::Polite);
        }
        let kept: Vec<_> = take_announcements().into_iter().map(|a| a.text).collect();
        assert_eq!(kept, ["3", "4", "5", "6", "7", "8", "9", "10"]);
    }

    #[test]
    fn the_announcer_joins_a_batch_and_marks_a_repeated_phrase() {
        let mut announcer = Announcer::new();
        assert!(!announcer.drain());
        assert_eq!((announcer.count(), announcer.node()), (0, None));

        announce("one", AccessibleLive::Polite);
        announce("two", AccessibleLive::Assertive);
        assert!(announcer.drain());
        assert_eq!(
            announcer.current(),
            Some(&Announcement {
                text: "one. two".to_owned(),
                live: AccessibleLive::Assertive,
            })
        );
        assert_eq!(announcer.count(), 1);
        let published = |a: &Announcer| a.node().map(|n| (n.id, n.role, n.live, n.label));
        assert_eq!(
            published(&announcer),
            Some((
                ANNOUNCER_NODE_ID,
                AccessibilityRole::Status,
                Some(AccessibleLive::Assertive),
                Some("one. two\u{200B}".to_owned()),
            ))
        );

        announce("one. two", AccessibleLive::Polite);
        assert!(announcer.drain());
        assert!(!announcer.drain(), "nothing new");
        assert_eq!(announcer.count(), 2);
        assert_eq!(
            published(&announcer),
            Some((
                ANNOUNCER_NODE_ID,
                AccessibilityRole::Status,
                Some(AccessibleLive::Polite),
                Some("one. two".to_owned()),
            ))
        );
    }

    #[test]
    fn the_announcement_node_is_one_child_of_the_root() {
        let mut announcer = Announcer::new();
        let mut tree = AccessibilityTree::new();
        tree.insert_node(node(1), None);
        tree.insert_node(node(2), Some(WidgetId(1)));
        announcer.apply(&mut tree);
        assert_eq!(tree.node_count(), 2, "nothing to say yet");

        announce("hello", AccessibleLive::Polite);
        announcer.drain();
        let mut rootless = AccessibilityTree::new();
        announcer.apply(&mut rootless);
        assert_eq!(rootless.node_count(), 0);

        // Applied twice, still one child.
        announcer.apply(&mut tree);
        announcer.apply(&mut tree);
        assert_eq!(
            tree.nodes.get(&ANNOUNCER_NODE_ID),
            announcer.node().as_ref()
        );
        assert_eq!(
            tree.children.get(&WidgetId(1)),
            Some(&vec![WidgetId(2), ANNOUNCER_NODE_ID])
        );
    }

    #[test]
    fn the_announcer_id_is_a_fixed_number_near_the_top() {
        assert_eq!(ANNOUNCER_NODE_ID, WidgetId(0xFFFF_FFFF_FFFF_F5EE));
    }

    #[test]
    fn every_semantic_action_names_its_target() {
        use SemanticAction as A;
        for (n, action) in [
            A::Focus as fn(WidgetId) -> A,
            A::Click,
            A::Increment,
            A::Decrement,
            |id| A::SetNumeric(id, 1.5),
            |id| A::SetValue(id, "x".to_owned()),
            A::Expand,
            A::Collapse,
            A::ScrollUp,
            A::ScrollDown,
            A::ScrollIntoView,
        ]
        .into_iter()
        .enumerate()
        {
            let id = WidgetId(40 + n as u64);
            assert_eq!(action(id).target(), id, "{:?}", action(id));
        }
    }
}

#[cfg(all(test, feature = "inspector"))]
mod cut_part_tests {
    use super::*;

    fn row(id: u64, y: f32) -> AccessibleNode {
        AccessibleNode::new(
            WidgetId(id),
            AccessibilityRole::ListItem,
            LayoutRect::new(0.0, y, 100.0, 52.0),
        )
    }

    /// A row half out of its list keeps its real size beside the visible
    /// part, through a transform too, and loses it once it shows whole.
    #[test]
    fn a_cut_node_remembers_its_whole_rectangle() {
        let list = LayoutRect::new(0.0, 0.0, 100.0, 200.0);
        let mut cut = row(901, 180.0).within(list);
        assert_eq!(cut.bounds, LayoutRect::new(0.0, 180.0, 100.0, 20.0));
        assert_eq!(cut.whole_bounds(), LayoutRect::new(0.0, 180.0, 100.0, 52.0));
        cut.transform_geometry(crate::geometry::Affine2::translation(5.0, 7.0));
        assert_eq!(cut.bounds, LayoutRect::new(5.0, 187.0, 100.0, 20.0));
        assert_eq!(cut.whole_bounds(), LayoutRect::new(5.0, 187.0, 100.0, 52.0));
        // Scrolled in: nothing is cut, and the old note does not count.
        let shown = row(901, 100.0).within(list);
        assert_eq!(shown.whole_bounds(), shown.bounds);
        // Scrolled wholly out: the node keeps its real rectangle.
        let out = row(902, 300.0).within(list);
        assert!(out.offscreen);
        assert_eq!(out.whole_bounds(), out.bounds);
    }

    /// The finger area goes with the node through its viewport and a
    /// transform, whichever comes first, and only for the place it was
    /// declared at.
    #[test]
    fn a_part_keeps_the_finger_area_it_declares() {
        let list = LayoutRect::new(0.0, 0.0, 100.0, 200.0);
        let drawn = LayoutRect::new(0.0, 180.0, 100.0, 52.0);
        let finger = LayoutRect::new(0.0, 170.0, 100.0, 72.0);
        let before = row(904, 180.0).with_finger_area(drawn, finger).within(list);
        assert_eq!(before.finger_area(), Some((drawn, finger)));
        assert_eq!(before.whole_bounds(), drawn);
        let mut after = row(905, 180.0).within(list).with_finger_area(drawn, finger);
        assert_eq!(after.finger_area(), Some((drawn, finger)));
        assert_eq!(after.whole_bounds(), drawn);
        after.transform_geometry(crate::geometry::Affine2::translation(5.0, 7.0));
        let moved = |r: LayoutRect| LayoutRect::new(r.x + 5.0, r.y + 7.0, r.width, r.height);
        assert_eq!(after.finger_area(), Some((moved(drawn), moved(finger))));
        assert_eq!(row(905, 40.0).finger_area(), None);
        assert_eq!(row(906, 180.0).finger_area(), None);
    }

    /// A tree with more cut nodes than the book usually holds keeps them all;
    /// what older trees noted goes.
    #[cfg(feature = "inspector")]
    #[test]
    fn a_large_tree_keeps_every_cut_node() {
        let list = LayoutRect::new(0.0, 0.0, 100.0, 200.0);
        let build = |first: u64| {
            let _tree = AccessibilityTree::new();
            (first..first + 3000)
                .map(|id| row(id, 180.0).within(list))
                .collect::<Vec<_>>()
        };
        let whole = |n: &AccessibleNode| n.whole_bounds().height == 52.0;
        let old = build(100_000);
        build(200_000);
        let last = build(300_000);
        assert!(last.iter().all(whole));
        assert!(!old.iter().any(whole), "gone two trees ago");
    }

    /// Under a transform the scroll range is measured in the window too.
    #[cfg(feature = "inspector")]
    #[test]
    fn a_scaled_scroll_area_reaches_further() {
        let mut area = row(903, 0.0);
        area.scroll = Some(AccessibleScroll {
            y: 10.0,
            y_max: 500.0,
            ..Default::default()
        });
        assert_eq!(area.scroll_in_window(), area.scroll);
        area.transform_geometry(crate::geometry::Affine2::scale(3.0, 2.0));
        let scaled = area.scroll_in_window().unwrap_or_default();
        assert_eq!((scaled.y, scaled.y_max), (20.0, 1000.0));
        assert_eq!(area.scroll.unwrap_or_default().y_max, 500.0);
    }
}

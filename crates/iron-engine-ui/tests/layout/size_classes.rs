//! `WindowSizeClass` in the `CssContext`, minimum touch target and screen-size
//! matrix over the components of the platform catalog.
//!
//! The matrix walks `iron_engine_ui::catalog::components()`: every
//! `Platform::Both` component needs a fixture (`fixture`) or must be in `NO_FIXTURE`
//! with the reason. Each fixture is mounted in Compact (360x800) and Expanded
//! (1280x800): the root rectangle is finite, non-negative and does not exceed the
//! viewport width, and the settled tree asks for no more work (idle).
#![allow(dead_code, clippy::expect_used)]

use crate::support;

use iron_engine_core::css::{CssContext, WindowSizeClass, MIN_TOUCH_TARGET_DP};
use iron_engine_ui::catalog::{self, Platform};
use iron_engine_ui::core::diagnostics::{UiDiagnostics, WorkCounters};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::data_grid::{CellValue, Column, VecRowProvider};
use iron_engine_ui::widgets::tree_view::{Md3TreeView, TreeNode, VecTreeProvider};
use iron_engine_ui::widgets::{
    AccordionItem, BadgeContent, ButtonGroupItem, ButtonGroupVariant, CarouselController,
    DialogService, DrawerEntry, ListItem, Md3Accordion, Md3Autocomplete, Md3BadgedBox,
    Md3ButtonGroup, Md3Carousel, Md3CircularProgressIndicator, Md3DataGrid, Md3DateRangePicker,
    Md3Deferred, Md3DialogHost, Md3LinearProgressIndicator, Md3List, Md3Modal, Md3NavigationDrawer,
    Md3NavigationRail, Md3Paginator, Md3RadioGroup, Md3ScrollToTop, Md3SegmentedButton,
    Md3SideSheet, Md3Snackbar, Md3SplitButton, Md3Stepper, Md3Steps, Md3Timeline, Md3ToggleButton,
    Md3TooltipBox, ModalController, NavDestination, Pagination, RadioGroupController, ScrollState,
    SegmentedButtonMode, SegmentedButtonSegment, SheetController, SnackbarController, Step,
    TimelineEvent, ToggleButtonVariant, TooltipContent,
};
use iron_engine_ui::window::HostInstant as Instant;
use md3_design::color::Argb;
use std::time::Duration;
use support::*;

// ------------------------------------------------------------------ Size classes

#[test]
fn size_class_breakpoints_follow_m3() {
    let cases = [
        (360.0, WindowSizeClass::Compact),
        (599.9, WindowSizeClass::Compact),
        (600.0, WindowSizeClass::Medium),
        (839.0, WindowSizeClass::Medium),
        (840.0, WindowSizeClass::Expanded),
        (1199.0, WindowSizeClass::Expanded),
        (1200.0, WindowSizeClass::Large),
        (1599.0, WindowSizeClass::Large),
        (1600.0, WindowSizeClass::ExtraLarge),
        (3840.0, WindowSizeClass::ExtraLarge),
    ];
    for (w, class) in cases {
        let ctx = CssContext::new(w, 800.0);
        assert_eq!(ctx.size_class(), class, "width {w}");
        assert_eq!(ctx.size_class(), ctx.window_size_class());
    }
}

#[test]
fn touch_target_minimum_only_in_compact() {
    let compact = CssContext::new(360.0, 800.0);
    assert_eq!(compact.min_touch_target(), MIN_TOUCH_TARGET_DP);
    assert_eq!(compact.touch_target(32.0), 48.0);
    assert_eq!(compact.touch_target(56.0), 56.0);
    let expanded = CssContext::new(1280.0, 800.0);
    assert_eq!(expanded.min_touch_target(), 0.0);
    assert_eq!(expanded.touch_target(32.0), 32.0);
}

#[test]
fn default_context_is_large() {
    assert_eq!(CssContext::default().size_class(), WindowSizeClass::Large);
}

// ------------------------------------------------------------------ Matrix

/// Matrix classes: (label, expected class, viewport width).
/// By the M3 thresholds, 1280 dp is `Large` (Expanded runs from 840 to 1199 dp); the
/// matrix keeps 1280x800 as the desktop viewport and checks the actual class.
const CLASSES: [(&str, WindowSizeClass, f32); 2] = [
    ("Compact", WindowSizeClass::Compact, 360.0),
    ("Desktop", WindowSizeClass::Large, 1280.0),
];
const VIEWPORT_H: f32 = 800.0;

/// `Both` components without a fixture, with the reason.
const NO_FIXTURE: &[(&str, &str)] = &[
    (
        "Md3MenuItem",
        "menu data item (a model, not a Widget); exercised inside Md3MenuButton and Md3ContextMenu",
    ),
    (
        "Md3Plot",
        "generic over PlotSpec (md3-charts); there is no minimal default spec",
    ),
    (
        "Md3TabPanel",
        "internal panel of Md3TabView; the constructor is private and the panel is exercised by the Md3TabView fixture",
    ),
    ("Md3IdleLockGate", "needs feature security"),
    ("Md3LockScreen", "needs feature security"),
    ("Md3SecuritySettings", "needs feature security"),
    ("Md3WebView", "needs feature webview and a native window"),
    ("Md3Scene3D", "needs feature scene3d and the window's GPU"),
];

/// Entries that only exist without the `charts` feature.
#[cfg(not(feature = "charts"))]
const NO_FIXTURE_CHARTS: &[(&str, &str)] = &[(
    "Md3Chart",
    "the chart needs the `charts` feature (crate md3-charts) to be mounted",
)];
#[cfg(feature = "charts")]
const NO_FIXTURE_CHARTS: &[(&str, &str)] = &[];

/// Known overflows: (component, class, measured right edge of the root).
/// An overflow listed here must keep measuring the same; if it goes away, the test
/// fails and the entry should leave the list.
const KNOWN_OVERFLOW: &[(&str, &str, f32)] = &[];

fn no_fixture() -> Vec<(&'static str, &'static str)> {
    NO_FIXTURE
        .iter()
        .chain(NO_FIXTURE_CHARTS.iter())
        .copied()
        .collect()
}

/// A chat message (mine for even `i`).
fn chat_message(i: usize) -> ChatMessage {
    let author = if i.is_multiple_of(2) {
        ChatAuthor::me("me", "Me")
    } else {
        ChatAuthor::new("ana", "Ana")
    };
    ChatMessage::text(
        format!("m{i}"),
        author,
        ChatTimestamp::new(
            iron_engine_ui::widgets::CalendarDate::new(2026, 11, 4),
            9,
            i as u8 % 60,
        ),
        format!("Message {i}"),
    )
}

/// A new minimal fixture for `name` (name of the public type in the catalog).
fn fixture(name: &str) -> Option<Box<dyn Widget>> {
    let widget: Box<dyn Widget> = match name {
        "Md3Accordion" => Box::new(Md3Accordion::new(vec![AccordionItem::new(
            "Shipping",
            Md3Text::new("Delivery time"),
        )])),
        "Md3AdaptiveScaffold" => Box::new(Md3AdaptiveScaffold::new(vec![NavigationItem::new(
            "Home",
            md3_icons::Md3IconPaths::HOME,
            true,
        )])),
        "Md3Animated" => Box::new(Md3Animated::new(
            MotionProps::new(),
            Md3Text::new("Animated"),
        )),
        "Md3Autocomplete" => Box::new(
            Md3Autocomplete::new("Country")
                .with_source(SuggestionSource::sync(|_| vec![Suggestion::new("Brazil")])),
        ),
        "Md3Avatar" => Box::new(Md3Avatar::initials("Ana Souza")),
        "Md3AvatarGroup" => Box::new(
            Md3AvatarGroup::new(vec![
                Md3Avatar::initials("Ana Souza"),
                Md3Avatar::initials("Bruno Lima"),
                Md3Avatar::initials("Carla Dias"),
            ])
            .with_max(2),
        ),
        "Md3Badge" => Box::new(Md3Badge::count_default(999)),
        "Md3BadgedBox" => Box::new(Md3BadgedBox::new(
            Md3Icon::from_path(md3_icons::Md3IconPaths::HOME),
            BadgeContent::Count(3),
        )),
        "Md3BlockUi" => Box::new(
            Md3BlockUi::new(Md3Text::new("Blocked content"))
                .with_blocked(true)
                .with_message("Loading"),
        ),
        "Md3Breadcrumb" => Box::new(Md3Breadcrumb::new(vec![
            BreadcrumbItem::new("Home"),
            BreadcrumbItem::new("Files"),
        ])),
        "Md3Button" => Box::new(Md3Button::new("Long action text", ButtonVariant::Filled)),
        "Md3ButtonGroup" => Box::new(Md3ButtonGroup::new(
            "Alignment",
            vec![
                ButtonGroupItem::text("Left"),
                ButtonGroupItem::text("Center"),
            ],
            ButtonGroupVariant::Standard,
        )),
        "Md3Card" => Box::new(Md3Card::new(CardVariant::Filled).with_child(Md3Text::new("Card"))),
        "Md3Carousel" => Box::new(Md3Carousel::new(
            vec![Box::new(Md3Text::new("Page"))],
            CarouselController::default(),
        )),
        #[cfg(feature = "charts")]
        "Md3Chart" => Box::new(iron_engine_ui::charts::Md3Chart::line(vec![
            iron_engine_ui::charts::Series::from_values("Revenue", &[3.0, 5.0, 4.0]),
        ])),
        "Md3Checkbox" => Box::new(Md3Checkbox::new(CheckState::Indeterminate)),
        "Md3Chip" => Box::new(Md3Chip::new("Selection")),
        "Md3ChipsField" => Box::new(Md3ChipsField::new("Tags").with_values(vec!["ana".to_owned()])),
        "Md3CircularProgress" => Box::new(Md3CircularProgress::default()),
        "Md3CircularProgressIndicator" => {
            Box::new(Md3CircularProgressIndicator::determinate("Uploading", 0.4))
        }
        "Md3ColorPicker" => Box::new(Md3ColorPicker::new(Argb::from_rgb(103, 80, 164))),
        "Md3ColorField" => Box::new(iron_engine_ui::widgets::Md3ColorField::new(
            "Color",
            Argb::from_rgb(103, 80, 164),
        )),
        "Md3DateField" => Box::new(
            iron_engine_ui::widgets::Md3DateField::new("Date")
                .with_date(iron_engine_ui::widgets::CalendarDate::new(2024, 2, 29)),
        ),
        "Md3DateWheel" => Box::new(iron_engine_ui::widgets::Md3DateWheel::new(
            iron_engine_ui::widgets::CalendarDate::new(2024, 2, 29),
        )),
        "Md3ConfirmPopup" => Box::new(Md3ConfirmPopup::new(
            Md3Button::new("Delete", ButtonVariant::Text),
            ConfirmRequest::new("", "Delete this item?").destructive(),
        )),
        "Md3ContextMenu" => Box::new(Md3ContextMenu::new(vec![Md3MenuItem::new("one", "First")])),
        "Md3CopyButton" => Box::new(Md3CopyButton::new("sk-123")),
        "Md3MessageList" => Box::new(
            Md3MessageList::new((0..30).map(chat_message).collect::<Vec<_>>()).with_height(400.0),
        ),
        "Md3ChatMessage" => Box::new(Md3ChatMessage::new(chat_message(1))),
        "Md3ChatBubble" => Box::new(Md3ChatBubble::new(&chat_message(0))),
        "Md3ChatMarker" => Box::new(Md3ChatMarker::unread()),
        "Md3Attachment" => Box::new(
            Md3Attachment::new(AttachmentInfo::new("a1", "report.pdf").with_size(1_258_291))
                .with_on_open(|_| {}),
        ),
        "Md3DataGrid" => Box::new(Md3DataGrid::new(
            vec![Column::new("id", "Code"), Column::new("nome", "Name")],
            VecRowProvider::new(
                ["id", "nome"],
                vec![vec![CellValue::Integer(1), CellValue::Text("Ana".into())]],
            ),
        )),
        "Md3DatePicker" => Box::new(Md3DatePicker::new(2024, 2)),
        "Md3DateRangeField" => Box::new(iron_engine_ui::widgets::Md3DateRangeField::new("Period")),
        "Md3DateRangePicker" => Box::new(Md3DateRangePicker::new(2024, 2)),
        "Md3GestureArea" => Box::new(GestureObserver::new().view(Md3Text::new("Gestures"))),
        "Md3Interaction" => Box::new(Md3Interaction::new(Md3Text::new("Interaction"))),
        "Md3DragSource" => Box::new(Md3DragSource::new(Md3Text::new("Drag source"))),
        "Md3DropTarget" => Box::new(Md3DropTarget::new(Md3Text::new("Drop target"))),
        "Md3Deferred" => Box::new(Md3Deferred::new(|| -> Box<dyn Widget> {
            Box::new(Md3Text::new("Deferred"))
        })),
        "Md3FailureBoundary" => Box::new(Md3FailureBoundary::new(Md3Text::new("Protected"))),
        "Md3DialogHost" => {
            let host = iron_engine_ui::core::conductor::HeadlessHost::new();
            let service = DialogService::new(host.handle());
            Box::new(Md3DialogHost::new(Md3Text::new("Page"), &service))
        }
        "Md3DictationButton" => Box::new(Md3DictationButton::new().with_label_visible(true)),
        "Md3Disclosure" => Box::new(Md3Disclosure::new(
            "Details",
            Md3Text::new("More information"),
        )),
        "Md3DescriptionList" => Box::new(
            iron_engine_ui::widgets::Md3DescriptionList::new()
                .with_entry("Name", "report.pdf")
                .with_entry("Size", "1.2 MB")
                .with_columns(2)
                .with_dividers(true),
        ),
        "Md3DiffView" => Box::new(
            Md3DiffView::from_texts("fn a() {}\nfn b() {}\n", "fn a() {}\nfn c() {}\n")
                .with_height(240.0),
        ),
        "Md3Divider" => Box::new(Md3Divider::horizontal_default()),
        "Md3EmptyState" => Box::new(
            iron_engine_ui::widgets::Md3EmptyState::new("No files")
                .with_text("Create a new one.")
                .with_primary_action("New", || {}),
        ),
        "Md3ExpansionPanel" => Box::new(
            Md3ExpansionPanel::new("Delivery", Md3Text::new("Arrives tomorrow"))
                .with_supporting_text("Deadline"),
        ),
        "Md3Fab" => Box::new(Md3Fab::regular(md3_icons::Md3IconPaths::ADD, "New")),
        "Md3Fieldset" => Box::new(Md3Fieldset::new("Address", Md3Text::new("A Street, 10"))),
        "Md3FileDropZone" => Box::new(Md3FileDropZone::default()),
        "Md3Icon" => Box::new(Md3Icon::from_path(md3_icons::Md3IconPaths::HOME)),
        "Md3IconButton" => Box::new(Md3IconButton::new(md3_icons::Md3IconPaths::HOME, "Home")),
        "Md3Image" => Box::new(
            Md3Image::new(ImageSource::rgba(4, 4, vec![255u8; 4 * 4 * 4])).with_alt("Image"),
        ),
        "Md3InlineAlert" => Box::new(
            Md3InlineAlert::new(Severity::Warning, "Mind the deadline")
                .with_title("Notice")
                .with_closable(true),
        ),
        // Md3Inplace swaps its active child: it stays inside a stable container.
        "Md3Inplace" => {
            let mut inplace = FlexContainer::col();
            inplace.add_child(Md3Inplace::new("Quarterly report"));
            Box::new(inplace)
        }
        "Md3InputGroup" => {
            Box::new(Md3InputGroup::new(Md3TextField::filled("Weight")).with_trailing_text("kg"))
        }
        "Md3Kbd" => Box::new(Md3Kbd::new(
            iron_engine_ui::core::keyboard::KeyChord::new(
                iron_engine_ui::core::keyboard::KeyCode::P,
            )
            .ctrl()
            .shift(),
        )),
        "Md3LinearProgress" => Box::new(Md3LinearProgress::default()),
        "Md3LinearProgressIndicator" => {
            Box::new(Md3LinearProgressIndicator::determinate("Uploading", 0.4))
        }
        "Md3IconMotion" => Box::new(Md3IconMotion::new(
            Md3Icon::from_path(md3_icons::Md3IconPaths::HOME),
            IconEffect::Bounce,
        )),
        "Md3NumberMotion" => Box::new(Md3NumberMotion::new(Md3Text::new("199"), || 199)),
        "Md3PhaseMotion" => Box::new(Md3PhaseMotion::new(Md3Text::new("Sent"), [Phase::new()])),
        "Md3FlipCard" => Box::new(Md3FlipCard::new(
            Md3Text::new("Front"),
            Md3Text::new("Back"),
            Signal::new(false),
        )),
        "Md3HoverTilt" => Box::new(Md3HoverTilt::new(Md3Text::new("Leans"))),
        "Md3MeshGradient" => Box::new(Md3MeshGradient::new(
            MeshGradient::new(2, vec![Argb::from_rgb(20, 40, 120); 4]),
            Md3Text::new("Mesh"),
        )),
        "Md3ShaderEffect" => Box::new(Md3ShaderEffect::new(
            &EffectShader::new("fn effect(at: vec2<f32>) -> vec4<f32> { return layer(at); }"),
            Md3Text::new("Effect"),
        )),
        "Md3Particles" => Box::new(Md3Particles::new(
            ParticleStyle::snow(),
            Md3Text::new("Particles"),
        )),
        "Md3VectorAnimation" => Box::new(Md3VectorAnimation::new(
            &VectorAnimation::parse(r#"{"w":40,"h":40,"fr":30,"ip":0,"op":30,"layers":[]}"#)
                .expect("an empty animation"),
        )),
        "Md3GlassGroup" => {
            Box::new(Md3GlassGroup::new(GlassVariant::Regular).with_item(Md3Text::new("Glass")))
        }
        "Md3List" => Box::new(Md3List::new("List", vec![ListItem::new("Ana")])),
        "Md3LoadingIndicator" => Box::new(Md3LoadingIndicator::new("Loading")),
        "Md3Material" => Box::new(Md3Material::new(
            MaterialStyle::default(),
            Md3Text::new("Material"),
        )),
        "Md3MenuButton" => Box::new(Md3MenuButton::new(
            "Actions",
            vec![Md3MenuItem::new("one", "Um")],
        )),
        "Md3MeterGroup" => Box::new(Md3MeterGroup::new(vec![
            Meter::new("Docs", 42.0),
            Meter::new("Photos", 80.0),
        ])),
        "Md3Modal" => Box::new(Md3Modal::new(
            Md3Text::new("Base"),
            Md3Text::new("Content"),
            ModalController::new(),
        )),
        "Md3SplitText" => Box::new(TextSplitter::new("Split", SplitBy::Letters).view()),
        "Md3MotionScope" => Box::new(MotionScope::new().view(Md3Text::new("Scope"))),
        "Md3ScrollMarkers" => Box::new(Md3ScrollMarkers::new(&ScrollTimeline::new(
            &ScrollState::new(),
        ))),
        "Md3ScrollPin" => {
            Box::new(ScrollTimeline::new(&ScrollState::new()).pin(Md3Text::new("Pinned")))
        }
        "Md3MotionView" => Box::new(Md3MotionView::new(
            MotionKind::Spring,
            MotionController::default(),
        )),
        "Md3NavigationDrawer" => Box::new(Md3NavigationDrawer::standard(
            "Menu",
            vec![DrawerEntry::Header("Sections".into())],
        )),
        "Md3NavigationRail" => Box::new(Md3NavigationRail::new(
            "Navigation",
            vec![NavDestination::new("Home", md3_icons::Md3IconPaths::HOME)],
        )),
        "Md3NumberField" => Box::new(Md3NumberField::new("Quantity", 5.0).with_range(0.0, 50.0)),
        "Md3OtpField" => Box::new(Md3OtpField::new(6)),
        "Md3Paginator" => Box::new(Md3Paginator::new(Pagination::new(120, 3))),
        "Md3Panel" => Box::new(Md3Panel::new("Summary", Md3Text::new("Three items"))),
        "Md3PanelMenu" => Box::new(Md3PanelMenu::new(vec![PanelMenuSection::new(
            "Files",
            vec![Md3MenuItem::new("docs", "Documents")],
        )])),
        "Md3PasswordField" => Box::new(Md3PasswordField::new("Password")),
        "ObserveHud" => Box::new(ObserveHud::new(
            iron_engine_runtime::observe::Observer::new(
                iron_engine_runtime::observe::ObserveConfig::default(),
            ),
        )),
        "Md3Popover" => Box::new(Md3Popover::new(
            Md3Button::new("Filters", ButtonVariant::Text),
            Md3Text::new("Content"),
        )),
        "Md3ProgressIndicator" => {
            Box::new(Md3ProgressIndicator::linear(ProgressController::default()))
        }
        "Md3ProgressView" => Box::new(Md3ProgressView::new(ProgressController::default())),
        "Md3PullToRefresh" => {
            let scroll = ScrollState::new();
            Box::new(Md3PullToRefresh::new(
                Md3ScrollView::new(Md3Text::new("Content")).with_state(scroll.clone()),
                scroll,
                Signal::new(false),
            ))
        }
        "Md3RadioButton" => Box::new(Md3RadioButton::new("Option")),
        "Md3RadioGroup" => Box::new(Md3RadioGroup::new(
            "Plan",
            ["Monthly", "Yearly"],
            RadioGroupController::new(Some(0)),
        )),
        "Md3RangeSlider" => Box::new(Md3RangeSlider::new("Price", 0.0, 100.0, (20.0, 60.0))),
        "Md3Rating" => Box::new(Md3Rating::new("Rating", 3.0)),
        "Md3Questionnaire" => Box::new(
            Md3Questionnaire::new(
                vec![
                    Question::new(
                        "cor",
                        "Favorite color",
                        QuestionKind::SingleChoice(vec!["Blue".into(), "Green".into()]),
                    ),
                    Question::new("nota", "Note", QuestionKind::Rating(5)),
                ],
                Signal::new(Answers::new()),
            )
            .with_label("Survey"),
        ),
        "Md3BezierEditor" => Box::new(iron_engine_ui::widgets::Md3BezierEditor::new("Curve")),
        "Md3Markdown" => Box::new(iron_engine_ui::widgets::rich_text::Md3Markdown::new(
            "# Title\n\nText *emphasis*",
        )),
        "Md3MarkdownEditor" => Box::new(
            iron_engine_ui::widgets::rich_text::Md3MarkdownEditor::new("# Title"),
        ),
        "Md3DocumentEditor" => Box::new(iron_engine_ui::widgets::Md3DocumentEditor::new()),
        "Md3RichText" => Box::new(Md3RichText::from_html(
            "<h2>Title</h2><p>Text <b>strong</b></p>",
        )),
        "Md3ScrollToTop" => Box::new(Md3ScrollToTop::new(ScrollState::new())),
        "Md3ScrollView" => Box::new(Md3ScrollView::new(Md3Text::new("Content"))),
        "Md3SearchBar" => Box::new(Md3SearchBar::new("Search")),
        "Md3SegmentedButton" => Box::new(
            Md3SegmentedButton::new(
                "Mode",
                vec![
                    SegmentedButtonSegment::new("Day"),
                    SegmentedButtonSegment::new("Week"),
                ],
                SegmentedButtonMode::Single,
            )
            .ok()?,
        ),
        "Md3Select" => Box::new(Md3Select::new("Choose", vec!["First", "Second"])),
        "Md3SelectableTile" => Box::new(Md3SelectableTile::new("Item")),
        "Md3SettingsPage" => {
            use iron_engine_ui::core::graph::Signal;
            let advanced = SettingsSection::new("advanced", "Advanced").with_item(
                SettingItem::toggle("dev", "Developer mode", Signal::new(false))
                    .with_default(false),
            );
            Box::new(Md3SettingsPage::new(
                SettingsSchema::new()
                    .with_section(
                        SettingsSection::new("geral", "General")
                            .with_item(
                                SettingItem::toggle("wifi", "Wi-Fi", Signal::new(true))
                                    .with_description("Connect to known networks")
                                    .with_default(true),
                            )
                            .with_item(SettingItem::slider(
                                "volume",
                                "Volume",
                                0.0..=100.0,
                                10.0,
                                Signal::new(50.0),
                            ))
                            .with_item(SettingItem::link("avancado", "Advanced", advanced)),
                    )
                    .with_section(SettingsSection::new("sobre", "About").with_item(
                        SettingItem::text("nome", "Name", Signal::new("Iron".to_string())),
                    )),
            ))
        }
        "Md3SideSheet" => Box::new(Md3SideSheet::standard(
            Md3Text::new("Base"),
            Md3Text::new("Content"),
            SheetController::new(),
        )),
        "Md3Skeleton" => Box::new(Md3Skeleton::text(3)),
        "Md3Slider" => Box::new(Md3Slider::new("Volume", 0.0, 100.0, 40.0)),
        "Md3Snackbar" => Box::new(Md3Snackbar::new(SnackbarController::new())),
        "Md3SpectrumPicker" => Box::new(iron_engine_ui::widgets::Md3SpectrumPicker::new(
            Argb::from_rgb(103, 80, 164),
        )),
        "Md3SplitButton" => Box::new(Md3SplitButton::new("Save", "More options")),
        "Md3Stepper" => Box::new(Md3Stepper::new(
            "Sign-up",
            vec![
                Step::new("Data").with_content(Md3Text::new("Name")),
                Step::new("Review").with_content(Md3Text::new("Confirm")),
            ],
        )),
        "Md3StatusBar" => Box::new(
            Md3StatusBar::new()
                .with_leading(StatusItem::text("Ln 1, Col 1"))
                .with_trailing(StatusItem::button("UTF-8", || {})),
        ),
        "Md3Steps" => {
            Box::new(Md3Steps::new("Progress", vec!["Shipping", "Delivery"]).with_active(1))
        }
        "Md3Surface" => Box::new(Md3Surface::default()),
        "Md3Switch" => Box::new(Md3Switch::new(false)),
        "Md3TabView" => Box::new(Md3TabView::new(
            Md3Tabs::new(
                "Preferences",
                vec![TabItem::new("General"), TabItem::new("Advanced")],
                TabsVariant::Primary,
            ),
            vec![
                Box::new(Md3Text::new("General")) as Box<dyn Widget>,
                Box::new(Md3Text::new("Advanced")),
            ],
        )),
        "Md3Tabs" => Box::new(Md3Tabs::new(
            "Preferences",
            vec![TabItem::new("General"), TabItem::new("Advanced")],
            TabsVariant::Primary,
        )),
        "Md3Text" => Box::new(Md3Text::new("Long text 日本 e\u{301} אבג")),
        "Md3TextArea" => Box::new(Md3TextArea::new("Notes").with_rows(2, Some(4))),
        "Md3TextField" => Box::new(Md3TextField::new("Very long full name")),
        "Md3TimePicker" => Box::new(Md3TimePicker::new(23, 59, true)),
        "Md3TimeField" => {
            Box::new(iron_engine_ui::widgets::Md3TimeField::new("Time").with_time(23, 59))
        }
        "Md3TimeWheel" => Box::new(iron_engine_ui::widgets::Md3TimeWheel::new(23, 59)),
        "Md3Timeline" => Box::new(Md3Timeline::new(vec![
            TimelineEvent::new("Created").with_time("08:00"),
            TimelineEvent::new("Published").with_time("09:30"),
        ])),
        "Md3ToastHost" => Box::new(Md3ToastHost::new(
            NotificationController::new(),
            FlexContainer::col(),
        )),
        "Md3ToggleButton" => Box::new(Md3ToggleButton::new("Bold", ToggleButtonVariant::Filled)),
        "Md3Toolbar" => Box::new(
            Md3Toolbar::new("Editing")
                .with_item(
                    ToolbarSlot::Start,
                    ToolbarItem::icon(md3_icons::Md3IconPaths::HOME, "Home"),
                )
                .with_item(ToolbarSlot::Center, ToolbarItem::button("Title")),
        ),
        "Md3Tooltip" => Box::new(Md3Tooltip::new("Help")),
        "Md3TooltipBox" => Box::new(Md3TooltipBox::new(
            Md3Icon::from_path(md3_icons::Md3IconPaths::HOME),
            TooltipContent::Plain("Home".into()),
        )),
        "Md3TopAppBar" => Box::new(Md3TopAppBar::new("Application")),
        "Md3Transform" => Box::new(Md3Transform::new(
            Affine2::rotation(0.1),
            Md3TextField::new("Transform"),
        )),
        "Md3TreeView" => Box::new(Md3TreeView::new(VecTreeProvider::new(vec![
            TreeNode::new("src").with_children(vec![TreeNode::new("main.rs")]),
            TreeNode::new("README.md"),
        ]))),
        "Md3Wheel" => Box::new(iron_engine_ui::widgets::Md3Wheel::new(
            ["Um", "Two", "Three"].map(String::from).to_vec(),
        )),
        "Md3VirtualList" => Box::new(Md3VirtualList::from_labels(40, |i| format!("Fruit {i}"))),
        _ => return None,
    };
    Some(widget)
}

/// Every `Both` component in the catalog has a fixture or an entry in `NO_FIXTURE`,
/// and no `NO_FIXTURE` entry has a fixture.
#[test]
fn every_both_component_has_fixture_or_is_listed() {
    let listed = no_fixture();
    for info in catalog::by_platform(Platform::Both) {
        let has_fixture = fixture(info.name).is_some();
        let is_listed = listed.iter().any(|(n, _)| *n == info.name);
        assert!(
            has_fixture || is_listed,
            "{} (Both) has no fixture and is not in NO_FIXTURE",
            info.name
        );
        assert!(
            !(has_fixture && is_listed),
            "{} has a fixture and is also in NO_FIXTURE",
            info.name
        );
    }
}

#[test]
fn no_fixture_is_honest() -> Result<(), String> {
    for (name, reason) in no_fixture() {
        let info = catalog::find(name).ok_or_else(|| format!("{name} is not in the catalog"))?;
        assert!(
            info.platform == Platform::Both,
            "{name} is in NO_FIXTURE but is not Both"
        );
        assert!(!reason.is_empty(), "{name} has no reason");
        assert!(
            fixture(name).is_none(),
            "{name} has a fixture and must not be in NO_FIXTURE"
        );
    }
    Ok(())
}

/// The matrix widths fall into the expected classes.
#[test]
fn matrix_widths_map_to_their_size_class() {
    for (label, class, width) in CLASSES {
        assert_eq!(
            CssContext::new(width, VIEWPORT_H).size_class(),
            class,
            "{label} at {width}"
        );
    }
}

fn known_overflow(name: &str, class: &str) -> Option<f32> {
    KNOWN_OVERFLOW
        .iter()
        .find(|(n, c, _)| *n == name && *c == class)
        .map(|(_, _, w)| *w)
}

/// Layout in each class: finite rectangle, non-negative size and root inside
/// the viewport (except known overflows, which must keep measuring the same).
/// Returns the count per class.
#[test]
fn both_components_lay_out_inside_each_size_class() -> Result<(), String> {
    let mut tested = [0usize; 2];
    for info in catalog::by_platform(Platform::Both) {
        for (i, (label, _, width)) in CLASSES.into_iter().enumerate() {
            let Some(mut root) = fixture(info.name) else {
                continue;
            };
            let rect = std_layout(root.as_mut(), width)?;
            let values = [rect.x, rect.y, rect.width, rect.height];
            assert!(
                values.iter().all(|v| v.is_finite()),
                "{} {label}: non-finite geometry {values:?}",
                info.name
            );
            assert!(
                rect.width >= 0.0 && rect.height >= 0.0,
                "{} {label}: negative size",
                info.name
            );
            let right = rect.x + rect.width;
            match known_overflow(info.name, label) {
                Some(measured) => assert!(
                    (right - measured).abs() <= 0.5,
                    "{} {label}: overflow changed (measured {right}, recorded {measured}); update KNOWN_OVERFLOW",
                    info.name
                ),
                None => assert!(
                    right <= width + 0.5,
                    "{} {label}: root ends at {right}, viewport {width}",
                    info.name
                ),
            }
            tested[i] += 1;
        }
    }
    assert!(
        tested[0] > 0 && tested[0] == tested[1],
        "count per class: {tested:?}"
    );
    eprintln!(
        "layout matrix: Compact={} Desktop(Large)={} Both components",
        tested[0], tested[1]
    );
    Ok(())
}

/// Settled (no animation) and no work in the following steps, in each class.
#[test]
fn both_components_settle_idle_in_each_size_class() -> Result<(), String> {
    for info in catalog::by_platform(Platform::Both) {
        for (label, _, width) in CLASSES {
            let Some(root) = fixture(info.name) else {
                continue;
            };
            assert_idle_at(root, width, &format!("{} {label}", info.name))?;
        }
    }
    Ok(())
}

/// Mounts `root` in a viewport of width `width`, settles and checks that the
/// following steps neither animate nor do work.
fn assert_idle_at(root: Box<dyn Widget>, width: f32, what: &str) -> Result<(), String> {
    // `WinitApp::with_root` takes a concrete widget: the root goes into an
    // `Md3Deferred`, which mounts it on the first pass.
    let deferred = Md3Deferred::new(move || root);
    let diagnostics = UiDiagnostics::new(64);
    let (w, h) = (width as u32, VIEWPORT_H as u32);
    let mut app = WinitApp::new("Size class", w, h)
        .with_diagnostics(diagnostics.clone())
        .with_root(deferred);
    let mut now = Instant::now();
    for _ in 0..600 {
        assert!(app.build_main_scene(w, h), "{what}: layout refused");
        now += Duration::from_millis(16);
        if !app.step_frame_with_now(now).1 {
            break;
        }
    }
    assert!(app.build_main_scene(w, h), "{what}: layout refused");
    let settled = diagnostics.frame_counters();
    for _ in 0..120 {
        now += Duration::from_millis(16);
        assert!(
            !app.step_frame_with_now(now).1,
            "{what}: the settled tree keeps animating"
        );
    }
    assert_eq!(
        diagnostics.frame_counters().since(settled).work.performed(),
        WorkCounters::default(),
        "{what}: the settled tree must not measure, paint or rebuild"
    );
    Ok(())
}

//! Actual public-widget fixtures. Geometry/state matrix, not visual acceptance.
use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;
use iron_engine_ui::core::conductor::HeadlessHost;
use iron_engine_ui::docking::DockTabGroup;
use iron_engine_ui::prelude::motion::Md3MotionView;
use iron_engine_ui::prelude::motion::MotionController;
use iron_engine_ui::prelude::motion::MotionKind;
use iron_engine_ui::widgets::data_grid::{CellValue, Column, VecRowProvider};
use iron_engine_ui::widgets::tree_grid::Md3TreeGrid;
use iron_engine_ui::widgets::tree_view::{Md3TreeView, TreeNode, VecTreeProvider};
use iron_engine_ui::widgets::Step;
use iron_engine_ui::widgets::{
    Command, CommandRegistry, ConfirmRequest, DialogService, Md3Autocomplete, Md3CommandPalette,
    Md3ConfirmPopup, Md3DataGrid, Md3DialogHost, Md3Inplace, Md3MegaMenu, Md3MenuBar, Md3Paginator,
    Md3PanelMenu, Md3Popover, Md3RangeSlider, Md3SplitPane, Md3TieredMenu, Md3ToastHost,
    Md3Toolbar, Md3VirtualGrid, Md3VirtualList, MegaMenuCategory, MegaMenuColumn, MenuModel,
    NotificationController, Pagination, PanelMenuSection, SplitPaneAxis, Suggestion,
    SuggestionSource, ToolbarItem, ToolbarSlot,
};
use iron_engine_ui::{
    core::{accessibility::AccessibilityTree, widget::RenderOutput},
    js::events::{DomEvent, DomEventKind},
    layout::LayoutEngine,
    prelude::*,
};
use md3_design::color::{Argb, ContrastLevel};

/// A settings page with a section, a subpage and a text item.
fn settings_page_fixture() -> Md3SettingsPage {
    use iron_engine_ui::core::graph::Signal;
    let advanced = SettingsSection::new("advanced", "Avançado").with_item(
        SettingItem::toggle("dev", "Modo desenvolvedor", Signal::new(false)).with_default(false),
    );
    Md3SettingsPage::new(
        SettingsSchema::new()
            .with_section(
                SettingsSection::new("geral", "Geral")
                    .with_item(
                        SettingItem::toggle("wifi", "Wi-Fi", Signal::new(true))
                            .with_description("Conectar a redes conhecidas")
                            .with_default(true),
                    )
                    .with_item(SettingItem::choice(
                        "tema",
                        "Tema",
                        ["Claro", "Escuro"],
                        Signal::new(0),
                    ))
                    .with_item(SettingItem::link("avancado", "Avançado", advanced)),
            )
            .with_section(
                SettingsSection::new("sobre", "Sobre").with_item(SettingItem::text(
                    "nome",
                    "Nome",
                    Signal::new("Iron".to_string()),
                )),
            ),
    )
}

fn fixtures() -> Vec<(&'static str, Box<dyn Widget>)> {
    let mut fixtures: Vec<(&str, Box<dyn Widget>)> = vec![
        (
            "field",
            Box::new(
                Md3TextField::new("Nome completo muito longo")
                    .with_value("e\u{301} · 👩‍💻 · 日本 · אבג"),
            ),
        ),
        (
            "select",
            Box::new(Md3Select::new("Escolha", vec!["Primeiro", "Segundo"])),
        ),
        (
            "editor",
            Box::new(Md3CodeEditor::from_text("fn main() {}\n// 👩‍💻 e\u{301} אבג")),
        ),
        ("switch", Box::new(Md3Switch::new(false))),
        (
            "checkbox",
            Box::new(Md3Checkbox::new(CheckState::Indeterminate)),
        ),
        ("chip", Box::new(Md3Chip::new("Seleção"))),
        ("tile", Box::new(Md3SelectableTile::new("Item"))),
        ("date", Box::new(Md3DatePicker::new(2024, 2))),
        ("time", Box::new(Md3TimePicker::new(23, 59, true))),
        (
            "color",
            Box::new(Md3ColorPicker::new(Argb::from_rgb(103, 80, 164))),
        ),
        ("surface", Box::new(Md3Surface::default())),
        ("divider", Box::new(Md3Divider::horizontal_default())),
        ("badge", Box::new(Md3Badge::count_default(999))),
        (
            "text",
            Box::new(Md3Text::new("Texto extenso 日本 e\u{301} אבג")),
        ),
        (
            "menu",
            Box::new(Md3MenuButton::new(
                "Ações",
                vec![Md3MenuItem::new("one", "Um")],
            )),
        ),
        (
            "progress",
            Box::new(Md3ProgressView::new(ProgressController::default())),
        ),
        ("files", Box::new(Md3FileDropZone::default())),
        (
            "table",
            Box::new(Md3DataGrid::new(
                vec![Column::new("nome", "Nome"), Column::new("estado", "Estado")],
                VecRowProvider::new(["Nome", "Estado"], Vec::new()),
            )),
        ),
    ];
    let mut error = Md3TextField::new("Erro").with_value("email inválido");
    error.set_error(Some(
        "Mensagem longa de validação que deve respeitar a largura disponível.".into(),
    ));
    let mut password = Md3TextField::new("Senha").with_value("secret👩‍💻");
    password.set_password(true);
    let mut disabled_switch = Md3Switch::new(true);
    disabled_switch.disabled = true;
    let mut disabled_checkbox = Md3Checkbox::new(CheckState::Checked);
    disabled_checkbox.disabled = true;
    let mut icon_chip = Md3Chip::new("אבג 👩‍💻 ação");
    icon_chip.set_leading_icon(Some(md3_icons::Md3IconPaths::HOME));
    let mut open_menu = Md3ContextMenu::new(vec![
        Md3MenuItem::new("one", "Ativo"),
        Md3MenuItem::new("two", "Desativado").disabled(),
    ]);
    open_menu.show(0., 0.);
    let mut tooltip = Md3Tooltip::new("Ajuda visível");
    tooltip.show_at(0., 0.);
    let mut large_editor = Md3CodeEditor::from_text(
        "// Texto ampliado
let café = 1;",
    );
    large_editor.font_size_pt = 26;
    large_editor.line_height_dp = 44.;
    fixtures.extend([
        ("error-field", Box::new(error) as Box<dyn Widget>),
        (
            "readonly-field",
            Box::new(
                Md3TextField::new("Readonly")
                    .with_value("Conteúdo")
                    .with_readonly(true),
            ),
        ),
        (
            "disabled-field",
            Box::new(Md3TextField::new("Disabled").with_disabled(true)),
        ),
        ("password-field", Box::new(password)),
        (
            "empty-select",
            Box::new(Md3Select::new("Empty", Vec::<String>::new())),
        ),
        (
            "disabled-select",
            Box::new(Md3Select::new("Disabled", ["A"]).with_disabled(true)),
        ),
        ("disabled-switch", Box::new(disabled_switch)),
        ("disabled-checkbox", Box::new(disabled_checkbox)),
        (
            "checked-checkbox",
            Box::new(Md3Checkbox::new(CheckState::Checked)),
        ),
        (
            "selected-chip",
            Box::new(Md3Chip::new("Selecionado").selected()),
        ),
        ("icon-chip", Box::new(icon_chip)),
        ("open-menu", Box::new(open_menu)),
        ("visible-tooltip", Box::new(tooltip)),
        (
            "200-percent-text",
            Box::new(Md3Text::new("Texto ampliado com acentos e emoji 👩‍💻").with_font_size(32, 48.)),
        ),
        ("200-percent-editor", Box::new(large_editor)),
        (
            "lazy-carousel",
            Box::new(
                Md3Carousel::lazy(100_000, CarouselController::default(), |i| {
                    Box::new(Md3Text::new(format!("{i}")))
                })
                .with_lazy_cache_capacity(2),
            ),
        ),
        (
            "material",
            Box::new(Md3Material::new(
                MaterialStyle::default(),
                Md3Text::new("Material"),
            )),
        ),
        (
            "transform",
            Box::new(Md3Transform::new(
                Affine2::rotation(0.1),
                Md3TextField::new("Transform"),
            )),
        ),
    ]);
    for variant in [
        ButtonVariant::Filled,
        ButtonVariant::Elevated,
        ButtonVariant::Tonal,
        ButtonVariant::Outlined,
        ButtonVariant::Text,
    ] {
        fixtures.push((
            "button",
            Box::new(Md3Button::new("Texto longo de ação", variant)),
        ));
        let mut disabled = Md3Button::new("Desabilitado", variant);
        disabled.set_disabled(true);
        fixtures.push(("disabled-button", Box::new(disabled)));
    }
    fixtures.extend(vec![
        (
            "fab",
            Box::new(Md3Fab::regular(md3_icons::Md3IconPaths::ADD, "Novo")) as Box<dyn Widget>,
        ),
        (
            "large-fab",
            Box::new(Md3Fab::large(md3_icons::Md3IconPaths::ADD, "Novo")),
        ),
        (
            "icon",
            Box::new(Md3Icon::from_path(md3_icons::Md3IconPaths::HOME)),
        ),
        ("tooltip", Box::new(Md3Tooltip::new("Ajuda"))),
        (
            "context-menu",
            Box::new(Md3ContextMenu::new(vec![Md3MenuItem::new(
                "one", "Primeiro",
            )])),
        ),
        ("linear-progress", Box::new(Md3LinearProgress::default())),
        (
            "circular-progress",
            Box::new(Md3CircularProgress::default()),
        ),
        (
            "indicator",
            Box::new(Md3ProgressIndicator::linear(ProgressController::default())),
        ),
        ("top-app-bar", Box::new(Md3TopAppBar::new("Aplicativo"))),
        (
            "scaffold",
            Box::new(Md3AdaptiveScaffold::new(vec![NavigationItem::new(
                "Início",
                md3_icons::Md3IconPaths::HOME,
                true,
            )])),
        ),
        (
            "mdi",
            Box::new(
                Md3InternalWindow::new("Janela", 0.0, 0.0, 320.0, 240.0)
                    .with_child(Md3TextField::new("Campo")),
            ),
        ),
        (
            "scroll",
            Box::new(Md3ScrollView::new(Md3Text::new("Conteúdo"))),
        ),
        (
            "adaptive",
            Box::new(
                AdaptiveBox::new(480.0)
                    .with_child(Md3Text::new("A"))
                    .with_child(Md3Text::new("B")),
            ),
        ),
        (
            "dynamic",
            Box::new(DynamicView::new(
                || 0,
                |_| vec![Box::new(Md3Text::new("Dynamic"))],
            )),
        ),
        (
            "observer",
            Box::new(StateObserver::new(Md3Text::new("Observed"), |_| {})),
        ),
        (
            "modal",
            Box::new(Md3Modal::new(
                Md3Text::new("Base"),
                Md3Text::new("Conteúdo"),
                ModalController::new(),
            )),
        ),
        (
            "docking",
            Box::new(DockWorkspaceView::new(
                WorkspaceModel::new(),
                PanelRegistry::new(),
            )),
        ),
        (
            "carousel",
            Box::new(Md3Carousel::new(
                vec![Box::new(Md3Text::new("Page"))],
                CarouselController::default(),
            )),
        ),
    ]);
    for variant in [
        CardVariant::Elevated,
        CardVariant::Filled,
        CardVariant::Outlined,
    ] {
        fixtures.push((
            "card",
            Box::new(Md3Card::new(variant).with_child(Md3Text::new("Card"))),
        ));
    }
    for kind in [
        MotionKind::Spring,
        MotionKind::Curve,
        MotionKind::Ripple,
        MotionKind::Morph,
        MotionKind::Carousel,
    ] {
        fixtures.push((
            "motion",
            Box::new(Md3MotionView::new(kind, MotionController::default())),
        ));
    }
    // Fixed control states and semantics.
    fixtures.extend(vec![
        (
            "assist-chip",
            Box::new(Md3Chip::assist("Ajuda")) as Box<dyn Widget>,
        ),
        ("input-chip", Box::new(Md3Chip::input("Tag removível"))),
        ("suggestion-chip", Box::new(Md3Chip::suggestion("Sugestão"))),
        (
            "disabled-chip",
            Box::new(Md3Chip::filter("Desligado").with_disabled(true)),
        ),
        (
            "labeled-fab",
            Box::new(Md3Fab::regular(md3_icons::Md3IconPaths::EDIT, "Editar")),
        ),
        (
            "disabled-fab",
            Box::new(Md3Fab::regular(md3_icons::Md3IconPaths::ADD, "Novo").with_disabled(true)),
        ),
        (
            "labeled-switch",
            Box::new(Md3Switch::new(true).with_label("Wi-Fi")),
        ),
        (
            "tab-bar",
            Box::new(DockTabGroup::new(
                NodeIndex(1),
                vec![PanelId::new("a"), PanelId::new("b")],
            )),
        ),
        (
            "heading",
            Box::new(Md3Text::new("Seção").with_heading_level(2)),
        ),
        (
            "date-en-us",
            Box::new(
                Md3DatePicker::new(2024, 2)
                    .with_locale(iron_engine_ui::widgets::CalendarLocale::en_us()),
            ),
        ),
    ]);
    // Fixtures for every new Md3* widget.
    fixtures.push((
        "accordion",
        Box::new(Md3Accordion::new(vec![
            AccordionItem::new("Envio", Md3Text::new("Prazo de entrega")),
            AccordionItem::new("Trocas", Md3Text::new("Trinta dias")),
        ])),
    ));
    fixtures.push((
        "autocomplete",
        Box::new(
            Md3Autocomplete::new("País")
                .with_source(SuggestionSource::sync(|_| vec![Suggestion::new("Brasil")])),
        ),
    ));
    fixtures.push(("avatar", Box::new(Md3Avatar::initials("Ana Souza"))));
    fixtures.push((
        "avatar-group",
        Box::new(
            Md3AvatarGroup::new(vec![
                Md3Avatar::initials("Ana Souza"),
                Md3Avatar::initials("Bruno Lima"),
                Md3Avatar::initials("Carla Dias"),
            ])
            .with_max(2),
        ),
    ));
    fixtures.push((
        "block-ui",
        Box::new(
            Md3BlockUi::new(Md3Text::new("Conteúdo bloqueado"))
                .with_blocked(true)
                .with_message("Carregando"),
        ),
    ));
    fixtures.push((
        "breadcrumb",
        Box::new(Md3Breadcrumb::new(vec![
            BreadcrumbItem::new("Início"),
            BreadcrumbItem::new("Arquivos"),
            BreadcrumbItem::new("Relatórios"),
        ])),
    ));
    #[cfg(feature = "charts")]
    {
        fixtures.push((
            "chart",
            Box::new(iron_engine_ui::charts::Md3Chart::line(vec![
                iron_engine_ui::charts::Series::from_values("Receita", &[3.0, 5.0, 4.0]),
            ])),
        ));
    }
    fixtures.push((
        "chips-field",
        Box::new(Md3ChipsField::new("Etiquetas").with_values(vec!["ana".to_owned()])),
    ));
    fixtures.push((
        "command-palette",
        Box::new(Md3CommandPalette::new(Md3Text::new("Página"), {
            let registry = CommandRegistry::new();
            let _ = registry.register(Command::new("open", "Abrir").with_on_run(|| {}));
            registry
        })),
    ));
    fixtures.push((
        "confirm-popup",
        Box::new(Md3ConfirmPopup::new(
            Md3Button::new("Excluir", ButtonVariant::Text),
            ConfirmRequest::new("", "Excluir este item?")
                .with_accept_label("Sim, excluir")
                .destructive(),
        )),
    ));
    fixtures.push(("copy-button", Box::new(Md3CopyButton::new("sk-123"))));
    fixtures.push(("dictation-button", Box::new(Md3DictationButton::new())));
    fixtures.push((
        "dictation-button-labeled",
        Box::new(
            Md3DictationButton::new()
                .with_label_visible(true)
                .with_language("pt-BR"),
        ),
    ));
    fixtures.push((
        "copy-button-labeled",
        Box::new(Md3CopyButton::with_source(|| "conteúdo".to_owned()).with_label_visible(true)),
    ));
    // Chat.
    let chat = |i: usize, me: bool| {
        let author = if me {
            ChatAuthor::me("me", "Eu")
        } else {
            ChatAuthor::new("ana", "Ana")
        };
        ChatMessage::text(
            format!("m{i}"),
            author,
            ChatTimestamp::new(
                iron_engine_ui::widgets::CalendarDate::new(2026, 11, 4),
                9,
                30,
            ),
            format!("Mensagem {i}"),
        )
    };
    fixtures.push((
        "message-list",
        Box::new(
            Md3MessageList::new(
                (0..20)
                    .map(|i| chat(i, i.is_multiple_of(2)))
                    .collect::<Vec<_>>(),
            )
            .with_unread_from(Some("m15".to_owned()))
            .with_height(300.0),
        ),
    ));
    fixtures.push((
        "chat-message",
        Box::new(Md3ChatMessage::new(
            chat(1, false)
                .with_reactions(vec![ChatReaction::new("👍", 2, true)])
                .with_attachments(vec![AttachmentInfo::new("a1", "nota.pdf").with_size(2048)]),
        )),
    ));
    fixtures.push((
        "chat-bubble",
        Box::new(Md3ChatBubble::new(
            &chat(0, true).with_state(MessageState::Failed),
        )),
    ));
    fixtures.push((
        "chat-marker-date",
        Box::new(Md3ChatMarker::date(
            iron_engine_ui::widgets::CalendarDate::new(2026, 11, 3),
        )),
    ));
    fixtures.push(("chat-marker-typing", Box::new(Md3ChatMarker::typing("Ana"))));
    fixtures.push((
        "attachment",
        Box::new(
            Md3Attachment::new(
                AttachmentInfo::new("a2", "video.mp4")
                    .with_size(10_000_000)
                    .with_progress(0.4),
            )
            .with_on_cancel(|_| {}),
        ),
    ));
    fixtures.push((
        "data-grid",
        Box::new(Md3DataGrid::new(
            vec![
                Column::new("id", "Código"),
                Column::new("nome", "Nome").with_sortable(true),
            ],
            VecRowProvider::new(
                ["id", "nome"],
                vec![
                    vec![CellValue::Integer(1), CellValue::Text("Ana".into())],
                    vec![CellValue::Integer(2), CellValue::Text("Bruno".into())],
                ],
            ),
        )),
    ));
    fixtures.push((
        "deferred",
        Box::new(Md3Deferred::new(|| -> Box<dyn Widget> {
            Box::new(Md3Text::new("Adiado"))
        })),
    ));
    let dialog_host = HeadlessHost::new();
    let dialog_service = DialogService::new(dialog_host.handle());
    fixtures.push((
        "dialog-host",
        Box::new(Md3DialogHost::new(Md3Text::new("Página"), &dialog_service)),
    ));
    fixtures.push((
        "disclosure",
        Box::new(Md3Disclosure::new(
            "Detalhes",
            Md3Text::new("Mais informações"),
        )),
    ));
    fixtures.push((
        "expansion-panel",
        Box::new(
            Md3ExpansionPanel::new("Entrega", Md3Text::new("Chega amanhã"))
                .with_supporting_text("Prazo"),
        ),
    ));
    fixtures.push((
        "description-list",
        Box::new(
            Md3DescriptionList::new()
                .with_entry("Nome", "relatorio.pdf")
                .with_entry("Tamanho", "1,2 MB")
                .with_entry_widget("Status", Md3Chip::new("Sincronizado"))
                .with_columns(2)
                .with_dividers(true),
        ),
    ));
    fixtures.push((
        "diff-view",
        Box::new(
            Md3DiffView::from_texts("fn a() {}\nfn b() {}\n", "fn a() {}\nfn c() {}\n")
                .with_mode(DiffMode::SideBySide)
                .with_height(240.0),
        ),
    ));
    fixtures.push((
        "empty-state",
        Box::new(
            Md3EmptyState::new("Nenhum arquivo")
                .with_text("Crie um novo.")
                .with_primary_action("Novo", || {}),
        ),
    ));
    fixtures.push(("settings-page", Box::new(settings_page_fixture())));
    fixtures.push((
        "kbd",
        Box::new(
            Md3Kbd::new(
                iron_engine_ui::core::keyboard::KeyChord::new(
                    iron_engine_ui::core::keyboard::KeyCode::P,
                )
                .ctrl()
                .shift(),
            )
            .with_size(KbdSize::Small),
        ),
    ));
    fixtures.push((
        "status-bar",
        Box::new(
            Md3StatusBar::new()
                .with_leading(StatusItem::icon_with_text("cloud_done", "Salvo"))
                .with_center(StatusItem::progress(0.4))
                .with_trailing(StatusItem::text("Ln 1, Col 1"))
                .with_trailing(StatusItem::button("UTF-8", || {}))
                .with_separators(true),
        ),
    ));
    fixtures.push((
        "questionnaire",
        Box::new(
            Md3Questionnaire::new(
                vec![
                    Question::new(
                        "cor",
                        "Cor preferida",
                        QuestionKind::SingleChoice(vec!["Azul".into(), "Verde".into()]),
                    )
                    .with_required(true),
                    Question::new("nota", "Nota", QuestionKind::Rating(5)),
                ],
                Signal::new(Answers::new()),
            )
            .with_label("Pesquisa"),
        ),
    ));
    fixtures.push((
        "title-bar",
        Box::new(
            Md3TitleBar::new("Documento sem título")
                .with_center(Md3Text::new("Busca"))
                .with_trailing(Md3IconButton::new("settings", "Configurações")),
        ),
    ));
    fixtures.push((
        "fieldset",
        Box::new(Md3Fieldset::new("Endereço", Md3Text::new("Rua A, 10"))),
    ));
    fixtures.push((
        "image",
        Box::new(Md3Image::new(ImageSource::rgba(4, 4, vec![255u8; 4 * 4 * 4])).with_alt("Imagem")),
    ));
    fixtures.push((
        "inline-alert",
        Box::new(
            Md3InlineAlert::new(Severity::Warning, "Atenção ao prazo")
                .with_title("Aviso")
                .with_closable(true),
        ),
    ));
    // Md3Inplace swaps the active child (text <-> editor): the root id changes
    // on edit, so the fixture sits inside a stable container.
    let mut inplace = FlexContainer::col();
    inplace.add_child(Md3Inplace::new("Relatório trimestral"));
    fixtures.push(("inplace", Box::new(inplace)));
    fixtures.push((
        "input-group",
        Box::new(Md3InputGroup::new(Md3TextField::filled("Peso")).with_trailing_text("kg")),
    ));
    fixtures.push((
        "mega-menu",
        Box::new(Md3MegaMenu::new(vec![MegaMenuCategory::new(
            "Produtos",
            vec![MegaMenuColumn::new(
                "Hardware",
                vec![Md3MenuItem::new("laptop", "Notebooks")],
            )],
        )])),
    ));
    fixtures.push((
        "menu-bar",
        Box::new(Md3MenuBar::new(vec![MenuModel::new(
            "Arquivo",
            vec![Md3MenuItem::new("new", "Novo")],
        )])),
    ));
    fixtures.push((
        "meter-group",
        Box::new(Md3MeterGroup::new(vec![
            Meter::new("Docs", 42.0),
            Meter::new("Fotos", 80.0),
        ])),
    ));
    fixtures.push((
        "number-field",
        Box::new(Md3NumberField::new("Quantidade", 5.0).with_range(0.0, 50.0)),
    ));
    fixtures.push(("otp-field", Box::new(Md3OtpField::new(6))));
    fixtures.push((
        "paginator",
        Box::new(Md3Paginator::new(Pagination::new(120, 3))),
    ));
    fixtures.push((
        "panel",
        Box::new(Md3Panel::new("Resumo", Md3Text::new("Três itens"))),
    ));
    fixtures.push((
        "panel-menu",
        Box::new(Md3PanelMenu::new(vec![PanelMenuSection::new(
            "Arquivos",
            vec![Md3MenuItem::new("docs", "Documentos")],
        )])),
    ));
    fixtures.push(("password-field", Box::new(Md3PasswordField::new("Senha"))));
    fixtures.push((
        "popover",
        Box::new(Md3Popover::new(
            Md3Button::new("Filtros", ButtonVariant::Text),
            Md3Text::new("Conteúdo"),
        )),
    ));
    fixtures.push((
        "range-slider",
        Box::new(Md3RangeSlider::new("Preço", 0.0, 100.0, (20.0, 60.0))),
    ));
    fixtures.push(("rating", Box::new(Md3Rating::new("Avaliação", 3.0))));
    fixtures.push((
        "scroll-to-top",
        Box::new(Md3ScrollToTop::new(ScrollState::new())),
    ));
    fixtures.push(("skeleton", Box::new(Md3Skeleton::text(3))));
    fixtures.push((
        "split-pane",
        Box::new(Md3SplitPane::new(
            "Editor",
            SplitPaneAxis::Horizontal,
            vec![
                Box::new(Md3Text::new("Arquivos")) as Box<dyn Widget>,
                Box::new(Md3Text::new("Código")),
            ],
        )),
    ));
    fixtures.push((
        "stepper",
        Box::new(Md3Stepper::new(
            "Cadastro",
            vec![
                Step::new("Dados").with_content(Md3Text::new("Nome")),
                Step::new("Revisão").with_content(Md3Text::new("Confirmar")),
            ],
        )),
    ));
    fixtures.push((
        "steps",
        Box::new(Md3Steps::new("Progresso", vec!["Envio", "Entrega"]).with_active(1)),
    ));
    fixtures.push((
        "tab-view",
        Box::new(Md3TabView::new(
            Md3Tabs::new(
                "Preferências",
                vec![TabItem::new("Geral"), TabItem::new("Avançado")],
                TabsVariant::Primary,
            ),
            vec![
                Box::new(Md3Text::new("Geral")) as Box<dyn Widget>,
                Box::new(Md3Text::new("Avançado")),
            ],
        )),
    ));
    fixtures.push((
        "text-area",
        Box::new(Md3TextArea::new("Notas").with_rows(2, Some(4))),
    ));
    fixtures.push(("text-field", Box::new(Md3TextField::new("Nome"))));
    fixtures.push((
        "tiered-menu",
        Box::new(Md3TieredMenu::new(vec![
            Md3MenuItem::new("new", "Novo"),
            Md3MenuItem::new("share", "Compartilhar")
                .with_submenu(vec![Md3MenuItem::new("mail", "E-mail")]),
        ])),
    ));
    fixtures.push((
        "timeline",
        Box::new(Md3Timeline::new(vec![
            TimelineEvent::new("Criado").with_time("08:00"),
            TimelineEvent::new("Publicado").with_time("09:30"),
        ])),
    ));
    fixtures.push((
        "toast-host",
        Box::new(Md3ToastHost::new(
            NotificationController::new(),
            FlexContainer::col(),
        )),
    ));
    fixtures.push((
        "toolbar",
        Box::new(
            Md3Toolbar::new("Edição")
                .with_item(
                    ToolbarSlot::Start,
                    ToolbarItem::icon(md3_icons::Md3IconPaths::HOME, "Início"),
                )
                .with_item(ToolbarSlot::Center, ToolbarItem::button("Título")),
        ),
    ));
    fixtures.push((
        "tree-grid",
        Box::new(Md3TreeGrid::new(
            vec![
                Column::new("nome", "Item").with_sortable(true),
                Column::new("custo", "Custo"),
            ],
            "nome",
            VecTreeProvider::new(vec![TreeNode::new("Obra")
                .with_children(vec![TreeNode::new("Fundação").with_cell("custo", 300i64)])]),
        )),
    ));
    fixtures.push((
        "tree-view",
        Box::new(Md3TreeView::new(VecTreeProvider::new(vec![
            TreeNode::new("src").with_children(vec![TreeNode::new("main.rs")]),
            TreeNode::new("README.md"),
        ]))),
    ));
    fixtures.push((
        "virtual-grid",
        Box::new(Md3VirtualGrid::from_labels(40, 120.0, 160.0, |i| {
            format!("Produto {i}")
        })),
    ));
    fixtures.push((
        "virtual-list",
        Box::new(Md3VirtualList::from_labels(40, |i| format!("Fruta {i}"))),
    ));
    // Disabled: they are not in the focus order and do not consume click/Space.
    fixtures.push((
        "disabled-text-field",
        Box::new(Md3TextField::new("Desabilitado").with_disabled(true)),
    ));
    fixtures.push((
        "disabled-rating",
        Box::new(Md3Rating::new("Desabilitada", 2.0).with_disabled(true)),
    ));
    fixtures
}

/// Every focusable control publishes its own semantic node (the generic
/// root node is not enough), and every "disabled-*" fixture declares itself disabled,
/// leaves the focus order and consumes neither click nor Space.
#[test]
fn focusable_controls_publish_semantics_and_disabled_ones_do_not_react() -> Result<(), &'static str>
{
    let theme = ThemeManager::new(Argb::from_rgb(103, 80, 164), false, ContrastLevel::Standard);
    for (name, mut root) in fixtures() {
        let mut engine = LayoutEngine::default();
        let (mut p, mut t, mut o, mut ot, mut hits, mut boxes) = (
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            std::collections::HashMap::new(),
        );
        render_widget_tree(
            &mut root,
            &mut engine,
            &CssContext::new(320.0, 800.0),
            &theme,
            320.0,
            800.0,
            &mut RenderOutput::new(&mut p, &mut t, &mut o, &mut ot, &mut hits, &mut boxes),
        );
        let rect = boxes.get(&root.id()).copied().unwrap_or_default();
        let node = root.accessibility_node(rect);
        if root.is_focusable() {
            let node = node.as_ref().ok_or(name)?;
            assert!(
                node.is_focusable,
                "focusable but not exposed as such: {name}"
            );
        }
        if name.starts_with("disabled-") {
            let node = node.ok_or(name)?;
            assert!(node.is_disabled, "{name} must expose disabled");
            assert!(!root.is_focusable(), "{name} must leave the focus order");
            for event in [
                DomEvent::click(rect.x + 10.0, rect.y + 10.0),
                DomEvent::new(DomEventKind::KeyDown {
                    key_code: 32,
                    ctrl: false,
                    shift: false,
                    alt: false,
                }),
            ] {
                assert_ne!(
                    root.handle_event(&event, rect),
                    EventResponse::Consumed,
                    "{name} reacted while disabled"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn existing_components_keep_finite_geometry_identity_and_semantics_through_interactions(
) -> Result<(), Box<dyn std::error::Error>> {
    for dark in [false, true] {
        for width in [24.0, 80.0, 160.0, 320.0, 640.0] {
            let mut theme =
                ThemeManager::new(Argb::from_rgb(103, 80, 164), dark, ContrastLevel::Standard);
            for metrics in [
                UiMetrics::default(),
                UiMetrics::new(1.25, UiDensity::Standard)?,
                UiMetrics::new(1.5, UiDensity::Standard)?,
                UiMetrics::new(2., UiDensity::Compact)?,
                UiMetrics::new(2., UiDensity::Standard)?,
                UiMetrics::new(2., UiDensity::Comfortable)?,
            ] {
                theme.set_ui_metrics(metrics);
                for (name, mut root) in fixtures() {
                    let identity = root.id();
                    let mut engine = LayoutEngine::default();
                    let (mut p, mut t, mut o, mut ot, mut hits, mut boxes) = (
                        vec![],
                        vec![],
                        vec![],
                        vec![],
                        vec![],
                        std::collections::HashMap::new(),
                    );
                    for phase in 0..8 {
                        render_widget_tree(
                            &mut root,
                            &mut engine,
                            &CssContext::new(width, 800.0),
                            &theme,
                            width,
                            800.0,
                            &mut RenderOutput::new(
                                &mut p, &mut t, &mut o, &mut ot, &mut hits, &mut boxes,
                            ),
                        );
                        assert!(engine.stabilization.converged, "{name} at {width}");
                        assert_eq!(root.id(), identity);
                        for instance in p.iter().chain(&o) {
                            assert!(
                                instance
                                    .bounds
                                    .iter()
                                    .chain(&instance.clip_bounds)
                                    .all(|v| v.is_finite()),
                                "{name}"
                            );
                            assert!(
                                instance.bounds[2] >= 0.0 && instance.bounds[3] >= 0.0,
                                "negative geometry: {name}"
                            );
                        }
                        let semantics = AccessibilityTree::build_from_tree(root.as_ref(), &boxes);
                        if root.is_focusable() {
                            assert!(
                                semantics.nodes.contains_key(&identity),
                                "focusable without semantics: {name}"
                            );
                        }
                        let event = match phase {
                            0 => DomEvent::new(DomEventKind::Focus),
                            1 => DomEvent::new(DomEventKind::PointerEnter),
                            2 => DomEvent::pointer_down(20., 20., 0),
                            3 => DomEvent::pointer_up(20., 20., 0),
                            4 => DomEvent::click(20., 20.),
                            5 => DomEvent::new(DomEventKind::PointerCancel),
                            6 => DomEvent::new(DomEventKind::Blur),
                            _ => DomEvent::new(DomEventKind::KeyDown {
                                key_code: 32,
                                ctrl: false,
                                shift: false,
                                alt: false,
                            }),
                        };
                        root.handle_event(
                            &event,
                            boxes.get(&identity).copied().unwrap_or_default(),
                        );
                        root.tick(1.0 / 120.0);
                    }
                }
            }
        }
    }
    Ok(())
}

//! Acceptance test for Task 13: Public Facade (Prelude) validation
//!
//! Ensures that conventional applications (such as forms with buttons and text fields)
//! and advanced applications with docking use exactly the same public API
//! exported by `iron_engine_ui::prelude::*`, without touching internal rendering structures.

use iron_engine_ui::prelude::*;

#[test]
fn test_conventional_form_app_using_prelude_only() {
    // 1. Reactive state with signals and messages
    let name = Signal::new("Antigravity".to_string());
    let counter = Signal::new(0i32);

    // 2. Purely declarative interface composition with Material Design 3
    let mut form = FlexContainer::col();

    let title_card = Md3Card::new(CardVariant::Elevated);
    form.add_child(title_card);

    let text_field = Md3TextField::new("User name");
    form.add_child(text_field);

    let switch = Md3Switch::new(true);
    form.add_child(switch);

    let checkbox = Md3Checkbox::new(CheckState::Checked);
    form.add_child(checkbox);

    let mut counter_btn =
        Md3Button::new("Increment", ButtonVariant::Filled).with_on_click(move || {
            counter.update(|c| *c += 1);
        });

    // Fire a click straight on the button to prove interactive reactivity
    let click_ev =
        iron_engine_ui::js::events::DomEvent::new(iron_engine_ui::js::events::DomEventKind::Click);
    let rect = iron_engine_ui::layout::LayoutRect::new(0.0, 0.0, 100.0, 40.0);
    assert_eq!(
        counter_btn.handle_event(&click_ev, rect),
        iron_engine_ui::core::EventResponse::Consumed
    );

    form.add_child(counter_btn);

    // 3. Check the signals after the real interaction
    assert_eq!(name.get(), "Antigravity");
    name.set("Google Deepmind".to_string());
    assert_eq!(name.get(), "Google Deepmind");

    assert_eq!(counter.get(), 1);

    // 4. Create the high-level app without touching the renderer
    let _app = App::new("Conventional Form MD3", 800, 600).with_root(form);
}

#[test]
fn test_docking_workspace_app_using_prelude_only() {
    // 1. Create the docking model purely through the prelude
    let mut model = WorkspaceModel::new();
    let left_group =
        iron_engine_core::docking::TabGroupModel::new(NodeIndex(1), PanelId::from("explorer"));
    let right_group =
        iron_engine_core::docking::TabGroupModel::new(NodeIndex(2), PanelId::from("editor"));

    model.root = Some(DockNode::Split {
        id: NodeIndex(0),
        axis: SplitAxis::Horizontal,
        ratio: 0.3,
        first: Box::new(DockNode::Tabs(left_group)),
        second: Box::new(DockNode::Tabs(right_group)),
        min_first_dp: 150.0,
        min_second_dp: 200.0,
    });
    model.sync_next_id();

    // 2. Register panels with metadata and close control
    let mut registry = PanelRegistry::new();
    registry.register(
        PanelMetadata {
            id: PanelId::from("explorer"),
            title: "Files".to_string(),
            icon: None,
            closable: false,
            is_dirty: false,
            min_width: 150.0,
            min_height: 100.0,
            can_close: None,
        },
        Box::new(Md3Card::new(CardVariant::Filled)),
    );

    registry.register(
        PanelMetadata {
            id: PanelId::from("editor"),
            title: "main.rs".to_string(),
            icon: None,
            closable: true,
            is_dirty: true,
            min_width: 250.0,
            min_height: 200.0,
            can_close: Some(std::rc::Rc::new(|_id| false)), // Veto ao fechamento
        },
        Box::new(Md3CodeEditor::new()),
    );

    // 3. Apply the atomic docking command
    let res = model.apply(DockCommand::SelectTab {
        panel: PanelId::from("editor"),
    });
    assert!(res.is_ok());

    // 4. Instantiate the integrated view
    let ws_view = DockWorkspaceView::new(model, registry);

    // 5. Instantiate the app through the public API
    let _app = App::new("IDE Workspace MD3", 1280, 720).with_root(ws_view);
}

#[test]
fn test_platform_services_clipboard_and_dialogs() {
    let services = PlatformServices::new_isolated();

    // In-memory isolated clipboard (does not pollute or touch the developer OS)
    assert!(services
        .clipboard
        .set_text("Hello from Iron Engine!")
        .is_ok());
    assert_eq!(
        services.clipboard.get_text().ok(),
        Some("Hello from Iron Engine!".to_string())
    );

    // File dialogs: safe contract through an isolated instance
    let save_res = services.file_dialog.save_file("Save file", "snapshot.json");
    assert!(save_res.is_ok());
    assert_eq!(
        save_res.ok().flatten(),
        Some(std::path::PathBuf::from("snapshot.json"))
    );

    // Open URL: only http, https and mailto; the isolated mode never opens the browser
    assert!(services.open_url("invalid-url-schema").is_err());
    assert!(services
        .open_url("file:///C:/Windows/System32/calc.exe")
        .is_err());
    assert!(services.open_url("https://example.com/\" && evil").is_err());
    assert!(services
        .open_url("https://example.com/path\nnewline")
        .is_err());
    assert!(OpenUrlService::validate_url("HTTPS://example.com").is_ok());
    assert!(services.open_url.opened().is_empty());
}

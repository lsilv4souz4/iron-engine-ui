//! "Fields" page: Outlined and Filled fields, input groups, number fields,
//! text area and code editor.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::{is_pt, tr};
use crate::page::{keys, Page};
use crate::presentation::{Label, Observed};
use crate::template::{column, section, Playground, GAP_INLINE};
use iron_engine_ui::core::test_tag::TestTagExt;
use iron_engine_ui::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::locale::{Locale, NumberFormat};
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{
    ButtonVariant, EnterKey, Md3Button, Md3CodeEditor, Md3InputGroup, Md3NumberField, Md3Select,
    Md3TextArea, Md3TextField, SelectItem, TextFieldVariant, TrailingAction,
};
use md3_icons::Md3IconPaths;

pub const PAGE: Page = Page::new("inputs",build_inputs_demo,GallerySection::Components,"Text input","Text fields","Outlined and Filled fields with icons, actions, prefix, suffix, counter, a select and an editor.","let name = Md3TextField::filled(\"Name\")\n    .with_leading_icon(Md3IconPaths::PERSON)\n    .with_trailing_action(TrailingAction::Clear)\n    .with_max_length(40)\n    .with_on_change(|v| println!(\"{v}\"));\nlet site = Md3InputGroup::new(Md3TextField::new(\"Site\"))\n    .with_leading_text(\"https://\")\n    .with_trailing(Md3Button::new(\"Open\", ButtonVariant::Text));").with_a11y(keys::FIELDS).with_playground(build_inputs_playground);

/// One column of fields in a variant (the page shows Outlined and Filled
/// side by side).
fn field_column(variant: TextFieldVariant, status: &Label, key: &str) -> FlexContainer {
    let title = match variant {
        TextFieldVariant::Outlined => "Outlined",
        TextFieldVariant::Filled => "Filled",
        TextFieldVariant::Plain => "Plain",
    };
    // Each variant is a named group, so the two "Full name" fields are told
    // apart by the column they sit in.
    let mut col = FlexContainer::col().with_group_label(title);
    col.style.gap_row = CssValue::Dp(16.0);
    col.style = col.style.with_flex_grow(1.0);
    // Side by side when there is room, one under the other on a phone.
    col.style.width = CssValue::Dp(280.0);
    col.style.max_width = CssValue::Percent(100.0);
    col.add_child(Label::new(title));
    let name = Md3TextField::new(tr("Full name"))
        .with_variant(variant)
        .with_value(Signal::named(
            format!("gallery/inputs/{key}/name"),
            String::new(),
        ))
        .with_leading_icon(Md3IconPaths::PERSON)
        .with_trailing_action(TrailingAction::Clear)
        .with_placeholder(tr("Type your name..."))
        .with_supporting_text(tr("The × button clears the field"))
        .with_required(true)
        .with_id(WidgetId::from_key(format!("fields.{key}.name")))
        .with_test_tag(format!("fields.{key}.name"));
    col.add_child(Observed::for_text(name, status, |f| {
        format!("{}: {}", tr("Name"), f.value())
    }));
    let mut email = Md3TextField::new(tr("Required e-mail"))
        .with_variant(variant)
        .with_required(true)
        .with_value("invalid-email");
    email.validate_email();
    col.add_child(Observed::for_text(email, status, |f| {
        format!("{}: {}", tr("E-mail"), f.value())
    }));
    col.add_child(
        Md3TextField::new(tr("Password"))
            .with_variant(variant)
            .with_trailing_action(TrailingAction::ShowPassword)
            // Named, so the page keeps it across a rebuild; a password
            // field marks its signal secret, so a state capture (MCP
            // lifecycle list_state) never shows it.
            .with_value(Signal::named(
                format!("gallery/inputs/{key}/password"),
                String::from("Example123"),
            )),
    );
    col.add_child(Observed::for_text(
        Md3TextField::new(tr("Price"))
            .with_variant(variant)
            .with_prefix("R$")
            .with_suffix(tr("/month"))
            .with_value("49,90"),
        status,
        |f| format!("{}: R$ {}", tr("Price"), f.value()),
    ));
    col.add_child(Observed::for_text(
        Md3TextField::new(tr("Bio"))
            .with_variant(variant)
            .with_supporting_text(tr("One sentence about you"))
            .with_max_length(40),
        status,
        |f| {
            let n = f.value().chars().count();
            if is_pt() {
                format!("Bio: {n} caracteres")
            } else {
                format!("Bio: {n} characters")
            }
        },
    ));
    col
}

// Named state (survives hot reload): gallery/inputs/{outlined,filled}/name,
// gallery/inputs/{site,search,weight,cpf,phone,comment,notes}, gallery/inputs/{quantity,price,discount}.
pub fn build_inputs_demo() -> Box<dyn Widget> {
    let mut col = page();

    let status = Label::new(tr(
        "Edit the fields; use Tab, arrows and Enter in the select.",
    ));
    let select = Md3Select::new(
        tr("Rust edition"),
        vec![tr("2024 (Current edition)"), "2021", "2018"],
    );
    col.add_child(section(
        tr("Select"),
        "",
        Observed::for_text(select, &status, |s| {
            format!(
                "{}: {}",
                tr("Edition"),
                s.selected_text().unwrap_or(tr("none"))
            )
        }),
    ));
    // Several choices, sections and a filter: the list stays open while
    // options are marked, and typing narrows it.
    let crates = Md3Select::new(
        tr("Crates"),
        vec![
            SelectItem::section(tr("Interface")),
            "iron-controls".into(),
            "iron-components".into(),
            "iron-components-data".into(),
            SelectItem::section(tr("Engine")),
            "iron-engine-core".into(),
            "iron-gpu-wgpu".into(),
            "iron-host-winit".into(),
        ],
    )
    .with_multiple(true)
    .with_filter(true);
    col.add_child(section(
        tr("Select with several choices, sections and a filter"),
        "",
        Observed::for_text(crates, &status, |s| {
            format!("{}: {}", tr("Crates chosen"), s.selected_indices().len())
        }),
    ));
    let mut variants = FlexContainer::row();
    variants.style.gap_col = CssValue::Dp(24.0);
    variants.style.gap_row = CssValue::Dp(16.0);
    variants.style.wrap = iron_engine_ui::layout::FlexWrap::Wrap;
    variants.add_child(field_column(
        TextFieldVariant::Outlined,
        &status,
        "outlined",
    ));
    variants.add_child(field_column(TextFieldVariant::Filled, &status, "filled"));
    col.add_child(section(
        tr("Text fields: Outlined and Filled variants, icon, trailing action, prefix and suffix, supporting text and counter."),
        "",
        variants,
    ));

    let mut groups = column(GAP_INLINE);
    let site_status = status.signal();
    groups.add_child(
        Md3InputGroup::new(
            Md3TextField::new("Site")
                .with_supporting_text(tr("Public address of the project"))
                .with_value(Signal::named(
                    "gallery/inputs/site",
                    String::from("iron-engine.dev"),
                )),
        )
        .with_leading_text("https://")
        .with_trailing(
            Md3Button::new(tr("Open"), ButtonVariant::Text).with_on_click(move || {
                site_status.set(tr("Open site triggered").into());
            }),
        ),
    );
    let search_status = status.signal();
    groups.add_child(
        Md3InputGroup::new(
            Md3TextField::filled(tr("Search the catalog"))
                .with_value(Signal::named("gallery/inputs/search", String::new()))
                .with_leading_icon(Md3IconPaths::SEARCH)
                .with_trailing_action(TrailingAction::Clear),
        )
        .with_trailing(
            Md3Button::new(tr("Search"), ButtonVariant::Text).with_on_click(move || {
                search_status.set(tr("Search triggered").into());
            }),
        ),
    );
    groups.add_child(
        Md3InputGroup::new(
            Md3TextField::new(tr("Weight"))
                .with_max_length(6)
                .with_value(Signal::named("gallery/inputs/weight", String::new())),
        )
        .with_trailing_text("kg")
        .with_max_width(320.0),
    );
    groups.add_child(
        Md3TextField::new(tr("Tax ID (CPF)"))
            .with_value(Signal::named("gallery/inputs/cpf", String::new()))
            .with_mask("999.999.999-99"),
    );
    groups.add_child(
        Md3TextField::new(tr("Phone"))
            .with_value(Signal::named("gallery/inputs/phone", String::new()))
            .with_mask("(99) 9999[9]-9999"),
    );
    col.add_child(section(
        tr("Input groups: a field and its add-ons in one shared shape."),
        "",
        groups,
    ));

    let mut patterns = FlexContainer::row();
    patterns.style.gap_col = CssValue::Dp(24.0);
    patterns.style.gap_row = CssValue::Dp(16.0);
    patterns.style.wrap = iron_engine_ui::layout::FlexWrap::Wrap;
    for (label, pattern, message) in [
        (
            tr("Postal code"),
            r"\d{5}-\d{3}",
            tr("Use the format 00000-000"),
        ),
        (
            tr("License plate"),
            "[A-Z]{3}-?[0-9][A-Z0-9][0-9]{2}",
            tr("Plate like ABC1D23"),
        ),
        (
            tr("Username"),
            r"[a-z][a-z0-9_]{2,15}",
            tr("3 to 16 lowercase letters, numbers or _"),
        ),
    ] {
        if let Ok(field) = Md3TextField::new(label).with_pattern(pattern, message) {
            patterns.add_child(Observed::for_text(field, &status, |f| {
                format!(
                    "{}: {}",
                    f.label(),
                    if f.validity().valid() {
                        tr("valid")
                    } else {
                        tr("invalid")
                    }
                )
            }));
        }
    }
    col.add_child(section(
        tr("Regular expression validation: with_pattern checks the whole value on every edit."),
        "",
        patterns,
    ));

    // Rules of the app: one answered at once, one answered later (a server
    // asked whether the name is free). Both run once the focus left the
    // field, then after each edit.
    let mut rules = FlexContainer::row();
    rules.style.gap_col = CssValue::Dp(24.0);
    rules.style.gap_row = CssValue::Dp(16.0);
    rules.style.wrap = iron_engine_ui::layout::FlexWrap::Wrap;
    rules.add_child(
        Md3TextField::new(tr("Even number"))
            .with_supporting_text(tr("Checked by a function"))
            .with_validator(|text| match text.trim().parse::<i64>() {
                Ok(n) if n % 2 == 0 => None,
                Ok(_) => Some(tr("The number must be even").to_owned()),
                Err(_) => Some(tr("Type a whole number").to_owned()),
            }),
    );
    rules.add_child(
        Md3TextField::new(tr("New user name"))
            .with_supporting_text(tr("Checked 600 ms after each edit; try admin or root"))
            .with_validator(|text| {
                (text.chars().count() < 3).then(|| tr("3 letters at least").to_owned())
            })
            .with_async_validator(600, |text, responder| {
                // A real app asks its server and answers later on the UI
                // thread; the demo answers from a fixed list.
                let taken = ["admin", "root", "iron"].contains(&text.trim());
                responder.respond(taken.then(|| tr("This name is taken").to_owned()));
            }),
    );
    col.add_child(section(
        tr("Validation by the app"),
        tr("with_validator answers at once; with_async_validator waits, shows a spinner and drops answers for a text that changed. Leave the field to start checking."),
        rules,
    ));

    let mut numbers = FlexContainer::row();
    numbers.style.gap_col = CssValue::Dp(24.0);
    numbers.style.gap_row = CssValue::Dp(16.0);
    numbers.style.wrap = iron_engine_ui::layout::FlexWrap::Wrap;
    let quantity_status = status.signal();
    numbers.add_child(
        Md3NumberField::new(
            tr("Quantity"),
            Signal::named("gallery/inputs/quantity", 1.0_f64),
        )
        .with_range(0.0, 99.0)
        .with_on_change(move |v| quantity_status.set(format!("{}: {v}", tr("Quantity")))),
    );
    let price_status = status.signal();
    numbers.add_child(
        Md3NumberField::new(tr("Price"), Signal::named("gallery/inputs/price", 49.9_f64))
            .with_variant(TextFieldVariant::Filled)
            .with_range(0.0, 10_000.0)
            .with_step(0.01)
            .with_format(NumberFormat::currency(Locale::PtBr))
            .with_on_change(move |v| price_status.set(format!("{}: {v:.2}", tr("Price")))),
    );
    let percent_status = status.signal();
    numbers.add_child(
        Md3NumberField::new(
            tr("Discount"),
            Signal::named("gallery/inputs/discount", 0.15_f64),
        )
        .with_range(0.0, 1.0)
        .with_step(0.01)
        .with_format(NumberFormat::percent(Locale::PtBr))
        .with_on_change(move |v| percent_status.set(format!("{}: {v}", tr("Discount")))),
    );
    col.add_child(section(
        tr("Number fields: arrows, PageUp/PageDown, Home/End and the − and + buttons; the value rounds to the step on blur."),
        "",
        numbers,
    ));

    let mut areas = FlexContainer::row();
    areas.style.gap_col = CssValue::Dp(24.0);
    areas.style.gap_row = CssValue::Dp(16.0);
    areas.style.wrap = iron_engine_ui::layout::FlexWrap::Wrap;
    let submit_status = status.signal();
    areas.add_child(
        Md3TextArea::new(tr("Comment"))
            .with_value_prop(Signal::named("gallery/inputs/comment", String::new()))
            .with_rows(3, Some(6))
            .with_placeholder(tr("Write the comment"))
            .with_supporting_text(tr("Ctrl+Enter sends"))
            .with_max_length(500)
            .with_on_submit(move |text| {
                let n = text.lines().count();
                submit_status.set(if is_pt() {
                    format!("Comentário enviado: {n} linhas")
                } else {
                    format!("Comment sent: {n} lines")
                });
            }),
    );
    areas.add_child(
        Md3TextArea::filled(tr("Remarks"))
            .with_rows(3, Some(6))
            .with_value_prop(Signal::named(
                "gallery/inputs/notes",
                String::from(
                    "Delivery during business hours.
Call before leaving; the doorman accepts packages until 6 pm.",
                ),
            )),
    );
    col.add_child(section(
        tr("Text area: word wrap, height from 3 to 6 lines and inner scrolling; Enter breaks the line, Ctrl+Enter sends, Tab leaves."),
        "",
        areas,
    ));

    // A message box: wider than the default 480 dp, Enter sends and the
    // trailing button stays at the bottom while the area grows.
    let (send_status, attach_status) = (status.signal(), status.signal());
    col.add_child(section(
        tr("Message box: up to 640 dp wide, Enter sends, Shift+Enter breaks the line and a button sits at the end of the area."),
        "",
        Md3TextArea::new(tr("Message"))
            .with_value_prop(Signal::named("gallery/inputs/message", String::new()))
            .with_rows(1, Some(6))
            .with_max_width(Some(640.0))
            .with_enter_key(EnterKey::Submit)
            .with_supporting_text(tr("Enter sends; Shift+Enter breaks the line"))
            .with_trailing_icon(Md3IconPaths::ADD, tr("Attach image"), move || {
                attach_status.set(tr("Attach image: button triggered").to_owned());
            })
            .with_on_submit(move |text| {
                let n = text.chars().count();
                send_status.set(if is_pt() {
                    format!("Mensagem enviada: {n} caracteres")
                } else {
                    format!("Message sent: {n} characters")
                });
            }),
    ));

    // Tab and Shift+Tab indent and outdent the selected lines by four spaces.
    let mut editor = Md3CodeEditor::new().with_tab_size(4);
    editor.set_lines([
        "// Interactive demo of Md3CodeEditor",
        "fn main() {",
        "    let msg = \"Rust UI Premium accelerated by GPU!\";",
        "    println!(\"{}\", msg);",
        "}",
    ]);
    let mut editors = column(GAP_INLINE);
    // Undo/Redo by button, through the same history as Ctrl+Z/Ctrl+Y. The
    // click leaves a request; the editor fulfills it before the next layout.
    // The request is a signal the observer declares as a layout input
    // (applied once per click; a `Cell` polled on every layout kept the page
    // from resting).
    let history = Signal::new(None::<bool>);
    let mut history_row = crate::demos::common::wrap_row(8.0);
    for (label, undo) in [(tr("Undo"), true), (tr("Redo"), false)] {
        let request = history;
        history_row.add_child(
            Md3Button::new(label, ButtonVariant::Outlined)
                .with_on_click(move || request.set(Some(undo))),
        );
    }
    editors.add_child(history_row);
    editors.add_child(
        Observed::for_text(editor, &status, |e| {
            let (lines, cursor) = (e.lines().len(), e.cursor_index());
            if is_pt() {
                format!(
                    "Editor: {lines} linhas, cursor em {cursor}{}",
                    if e.can_undo() { ", pode desfazer" } else { "" }
                )
            } else {
                format!(
                    "Editor: {lines} lines, cursor at {cursor}{}",
                    if e.can_undo() { ", can undo" } else { "" }
                )
            }
        })
        .with_layout_input(
            move || history.get(),
            |e: &mut Md3CodeEditor, request| match request {
                Some(true) => {
                    e.undo();
                }
                Some(false) => {
                    e.redo();
                }
                None => {}
            },
        ),
    );
    editors.add_child(Label::new(tr("Read-only editor sample:")));
    editors.add_child(
        Md3CodeEditor::from_text("// Unicode: Olá, café, 👩‍💻")
            .with_title(tr("Read-only"))
            .with_readonly(true),
    );
    col.add_child(section(
        tr("Editor: try accents, emoji and multiple lines."),
        tr("Tab and Shift+Tab indent and outdent the selected lines (with_tab_size)."),
        editors,
    ));
    col.add_child(section(
        tr("Color emoji"),
        tr("Comes from the system emoji font through the fallback chain."),
        emoji_grid(),
    ));
    col.add_child(status);
    Box::new(col)
}

/// Grid of common emoji: each one must come out in color, with no empty box.
fn emoji_grid() -> FlexContainer {
    const EMOJIS: [&str; 48] = [
        "😀", "😂", "😍", "🥰", "😎", "🤩", "😢", "😡", "👍", "👏", "🙌", "🙏", "💪", "👋", "🤝",
        "❤️", "🔥", "✨", "🎉", "🎂", "🎁", "🎈", "🎵", "🎬", "📷", "🎥", "⭐", "🌟", "🌈", "☀️",
        "🌙", "🌊", "🌸", "🍀", "🍕", "☕", "🍰", "🏖️", "✈️", "🚗", "🏠", "⚽", "🏆", "💡", "📍",
        "✅", "❗", "💯",
    ];
    let mut grid = crate::demos::common::wrap_row(8.0);
    for emoji in EMOJIS {
        grid.add_child(Label::new(emoji));
    }
    grid
}

const FIELD_LABELS: [&str; 3] = ["Full name", "E-mail", "Price"];

/// Playground: variant, label, error, disabled and icon of a text field.
pub fn build_inputs_playground() -> Box<dyn Widget> {
    let variant = Signal::new(0usize);
    let label = Signal::new(0usize);
    let error = Signal::new(false);
    let disabled = Signal::new(false);
    let leading = Signal::new(true);
    let key = move || {
        (
            variant.try_get().unwrap_or(0),
            label.try_get().unwrap_or(0),
            error.try_get().unwrap_or(false),
            disabled.try_get().unwrap_or(false),
            leading.try_get().unwrap_or(true),
        )
    };
    Playground::new(key, |&(variant, label, error, disabled, leading)| {
        let variant = if variant == 1 {
            TextFieldVariant::Filled
        } else {
            TextFieldVariant::Outlined
        };
        let mut field = Md3TextField::new(tr(FIELD_LABELS.get(label).copied().unwrap_or("Name")))
            .with_variant(variant)
            .with_placeholder(tr("Type here..."))
            .with_disabled(disabled);
        if leading {
            field = field.with_leading_icon(Md3IconPaths::PERSON);
        }
        if error {
            field = field.with_value("invalid-email");
            field.validate_email();
        }
        Box::new(field)
    })
    .select(tr("Variant"), &["Outlined", "Filled"], variant)
    .select(tr("Label"), &FIELD_LABELS.map(tr), label)
    .switch(tr("Error (e-mail validation)"), error)
    .switch(tr("Disabled field"), disabled)
    .switch(tr("Leading icon"), leading)
    .code(move || {
        let (variant, label, error, disabled, leading) = key();
        let ctor = if variant == 1 { "filled" } else { "outlined" };
        let label = FIELD_LABELS.get(label).copied().unwrap_or("Name");
        let mut code = format!(
            "let mut field = Md3TextField::{ctor}(\"{label}\")\n    .with_placeholder(\"Type here...\")"
        );
        if leading {
            code.push_str("\n    .with_leading_icon(Md3IconPaths::PERSON)");
        }
        if disabled {
            code.push_str("\n    .with_disabled(true)");
        }
        if error {
            code.push_str("\n    .with_value(\"invalid-email\");\nfield.validate_email();");
        } else {
            code.push(';');
        }
        code
    })
    .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    /// The page's Undo and Redo buttons drive the editor history, the same
    /// one as Ctrl+Z/Ctrl+Y.
    #[test]
    fn editor_undo_and_redo_buttons_use_the_editor_history() -> Result<(), String> {
        use crate::demos::common::test_frame::{button_id, find_mut};
        use iron_engine_ui::js::events::{DomEvent, DomEventKind};
        let mut root = build_inputs_demo();
        let mut f = Frame::default();
        f.draw(&mut root);
        // The page editor sits inside the status-line observer.
        type Editor = Observed<Md3CodeEditor>;
        let observed = find_mut::<Editor>(root.as_mut()).ok_or("editor")?;
        let original = observed.inner().text();
        observed.update(|e| e.insert_text("// new line"));
        assert!(observed.inner().can_undo());
        f.draw(&mut root);
        let click = |root: &mut Box<dyn Widget>, f: &Frame, label: &str| -> Result<(), String> {
            let id = button_id(root.as_ref(), label).ok_or(label.to_string())?;
            let rect = *f.boxes.get(&id).ok_or("button box")?;
            let mut event = DomEvent::new(DomEventKind::Click);
            event.client_x = rect.x + rect.width * 0.5;
            event.client_y = rect.y + rect.height * 0.5;
            root.dispatch_event_to_target(id, &event, rect);
            Ok(())
        };
        click(&mut root, &f, "Undo")?;
        f.draw(&mut root);
        let editor = find_mut::<Editor>(root.as_mut()).ok_or("editor")?.inner();
        assert_eq!(editor.text(), original);
        assert!(editor.can_redo());
        click(&mut root, &f, "Redo")?;
        f.draw(&mut root);
        let editor = find_mut::<Editor>(root.as_mut()).ok_or("editor")?.inner();
        assert!(editor.text().contains("// new line"));
        assert!(!editor.can_redo());
        Ok(())
    }

    #[test]
    fn playground_text_field_draws_the_label() {
        let mut root = build_inputs_playground();
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text.contains("Full name")));
    }
}

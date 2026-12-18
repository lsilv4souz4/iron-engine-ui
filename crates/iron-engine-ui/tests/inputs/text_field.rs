//! Unified text field (`Md3TextField` with Outlined and
//! Filled variants, leading icon, trailing action, prefix/suffix, support text, counter)
//! and `Md3InputGroup`. `Md3TextField` remains as an alias.

use crate::support;
use crate::support::widgets::focus;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::widget::FlexContainer;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::text::edit::InputFilter;
use iron_engine_ui::widgets::{
    ButtonVariant, Md3Button, Md3InputGroup, Md3TextField, TextFieldVariant, TrailingAction,
};
use md3_icons::Md3IconPaths;

fn blur(w: &mut dyn Widget, r: LayoutRect) {
    w.handle_event(&DomEvent::new(DomEventKind::Blur), r);
}

fn texts(field: &dyn Widget, r: LayoutRect) -> Vec<TextDrawCommand> {
    paint(field, r).1
}

fn find_text<'a>(cmds: &'a [TextDrawCommand], text: &str) -> Option<&'a TextDrawCommand> {
    cmds.iter().find(|c| c.text.as_str() == text)
}

/// Height of the Filled active indicator: the full-width bar at the bottom.
fn indicator_height(field: &Md3TextField, r: LayoutRect) -> Option<f32> {
    let body = field.body_rect(r);
    paint(field, r)
        .0
        .iter()
        .filter(|i| {
            i.bounds[0] == body.x
                && i.bounds[2] == body.width
                && (i.bounds[1] + i.bounds[3] - (body.y + body.height)).abs() < 0.01
                && i.bounds[3] <= 4.0
        })
        .map(|i| i.bounds[3])
        .next()
}

#[test]
fn outlined_alias_keeps_the_old_field() -> Result<(), String> {
    // The old name is the new field with the Outlined variant.
    let mut old: Md3TextField = Md3TextField::new("Name");
    let r = std_layout(&mut old, 320.0)?;
    assert_eq!(old.variant(), TextFieldVariant::Outlined);
    let new = Md3TextField::outlined("Name");
    assert_eq!(new.variant(), TextFieldVariant::Outlined);
    // Same anatomy as before: an 8 dp label slot above a 56 dp body.
    assert_eq!(r.height, 64.0);
    let (prims, _) = paint(&old, r);
    assert_eq!(prims[0].bounds, [0.0, 8.0, 320.0, 56.0]);
    assert_eq!(prims[0].corner_radii, [4.0; 4]);
    assert!(
        prims[0].notch_data[1] > prims[0].notch_data[0],
        "notch kept"
    );
    Ok(())
}

#[test]
fn filled_container_and_type_roles() -> Result<(), String> {
    let theme = ThemeManager::default();
    let mut f = Md3TextField::filled("E-mail").with_supporting_text("Use o e-mail do trabalho");
    let r = std_layout(&mut f, 320.0)?;
    // 56 dp body (label inside) + the 20 dp supporting row.
    assert_eq!(r.height, 56.0 + 20.0);
    let (prims, text) = paint_with(&f, r, &theme);
    let container = &prims[0];
    assert_eq!(container.bounds, [0.0, 0.0, 320.0, 56.0]);
    assert_eq!(container.corner_radii, [4.0, 4.0, 0.0, 0.0]);
    assert_eq!(
        container.bg_color,
        theme
            .scheme()
            .surface_container_highest
            .to_linear_f32_rgba()
    );
    assert_eq!(indicator_height(&f, r), Some(1.0));
    let metrics = UiMetrics::default();
    // Resting label inside the empty Filled field: BodyLarge.
    let label = find_text(&text, "E-mail").ok_or("label")?;
    assert_eq!(label.size_pt, metrics.type_style(TypeRole::BodyLarge).size);
    let support = find_text(&text, "Use o e-mail do trabalho").ok_or("support")?;
    assert_eq!(
        support.size_pt,
        metrics.type_style(TypeRole::BodySmall).size
    );
    // Typed text floats the label: BodySmall; the value is BodyLarge.
    focus(&mut f, r);
    KeyDsl::send(&mut f, r, &KeyDsl::type_text("ana"));
    settle(&mut f).ok_or("settle")?;
    let text = texts(&f, r);
    let label = find_text(&text, "E-mail").ok_or("label")?;
    assert_eq!(label.size_pt, metrics.type_style(TypeRole::BodySmall).size);
    let value = find_text(&text, "ana").ok_or("value")?;
    assert_eq!(value.size_pt, metrics.type_style(TypeRole::BodyLarge).size);
    assert!(label.baseline_y < value.baseline_y, "label above the value");
    Ok(())
}

#[test]
fn filled_indicator_thickens_on_focus_by_spring() -> Result<(), String> {
    let mut f = Md3TextField::filled("Name");
    let r = std_layout(&mut f, 320.0)?;
    assert_eq!(indicator_height(&f, r), Some(1.0));
    focus(&mut f, r);
    assert!(!f.tick_idle(), "the spring needs ticks");
    assert!(f.tick(FRAME));
    let mid = indicator_height(&f, r).ok_or("indicator")?;
    assert!(mid > 1.0 && mid < 2.0, "in between after one frame: {mid}");
    settle(&mut f).ok_or("settle")?;
    assert_eq!(indicator_height(&f, r), Some(2.0));
    assert!(!f.tick(FRAME));
    blur(&mut f, r);
    settle(&mut f).ok_or("settle")?;
    assert_eq!(indicator_height(&f, r), Some(1.0));
    // Reduced motion jumps.
    f.set_reduced_motion(true);
    focus(&mut f, r);
    assert!(!f.tick(FRAME));
    assert_eq!(indicator_height(&f, r), Some(2.0));
    Ok(())
}

#[test]
fn on_change_once_per_key_submit_on_enter_and_counter() -> Result<(), String> {
    let changes = Rc::new(RefCell::new(Vec::<String>::new()));
    let submits = Rc::new(RefCell::new(Vec::<String>::new()));
    let (c, s) = (changes.clone(), submits.clone());
    let mut f = Md3TextField::filled("Code")
        .with_max_length(5)
        .with_on_change(move |v| c.borrow_mut().push(v.to_owned()))
        .with_on_submit(move |v| s.borrow_mut().push(v.to_owned()));
    let r = std_layout(&mut f, 320.0)?;
    assert_eq!(f.counter_text().as_deref(), Some("0/5"));
    focus(&mut f, r);
    for (i, ch) in ["a", "b", "c"].iter().enumerate() {
        KeyDsl::send(&mut f, r, &KeyDsl::type_text(ch));
        assert_eq!(changes.borrow().len(), i + 1, "one on_change per key");
    }
    assert_eq!(f.counter_text().as_deref(), Some("3/5"));
    assert!(find_text(&texts(&f, r), "3/5").is_some(), "counter painted");
    // The limit cuts the input; a key with no room changes nothing.
    KeyDsl::send(&mut f, r, &KeyDsl::type_text("defg"));
    assert_eq!(f.value(), "abcde");
    assert_eq!(changes.borrow().len(), 5);
    assert_eq!(f.counter_text().as_deref(), Some("5/5"));
    assert!(!f.paste_text("xyz"), "no room to paste");
    f.handle_event(&key(ENTER), r);
    assert_eq!(*submits.borrow(), ["abcde"]);
    f.handle_event(&key(BACKSPACE), r);
    assert_eq!(f.counter_text().as_deref(), Some("4/5"));
    assert_eq!(changes.borrow().len(), 6);
    Ok(())
}

#[test]
fn clear_action_and_escape() -> Result<(), String> {
    let changes = Rc::new(RefCell::new(0));
    let c = changes.clone();
    let mut f = Md3TextField::new("Busca")
        .with_trailing_action(TrailingAction::Clear)
        .with_on_change(move |_| *c.borrow_mut() += 1);
    let r = std_layout(&mut f, 320.0)?;
    assert!(!f.trailing_visible(), "hidden while empty");
    assert!(A11yQuery::of_widget(&f, r).by_label("Clear text").is_none());
    focus(&mut f, r);
    KeyDsl::send(&mut f, r, &KeyDsl::type_text("rust"));
    assert!(f.trailing_visible());
    let q = A11yQuery::of_widget(&f, r);
    let button = q.by_label("Clear text").ok_or("virtual button")?;
    assert_eq!(button.role, AccessibilityRole::Button);
    q.assert_tree_valid()?;
    // Click on the 48 dp target.
    let (x, y) = center(f.trailing_rect(r));
    assert_eq!(click(&mut f, r, x, y), EventResponse::Consumed);
    assert_eq!(f.value(), "");
    assert_eq!(*changes.borrow(), 5, "4 keys + 1 clear");
    assert!(f.is_focused());
    // Undo brings it back. Escape keeps the text and bubbles
    // (closes a modal, for example); it cleared the text before.
    f.handle_event(&KeyDsl::press("Ctrl+Z")?, r);
    assert_eq!(f.value(), "rust");
    assert_eq!(f.handle_event(&key(ESCAPE), r), EventResponse::Ignored);
    assert_eq!(f.value(), "rust");
    // Without a Clear action Escape never clears.
    let mut plain = Md3TextField::new("Name").with_value("x");
    focus(&mut plain, r);
    assert_eq!(plain.handle_event(&key(ESCAPE), r), EventResponse::Ignored);
    assert_eq!(plain.value(), "x");
    Ok(())
}

#[test]
fn show_password_and_custom_icon_actions() -> Result<(), String> {
    let mut f = Md3TextField::filled("Senha")
        .with_trailing_action(TrailingAction::ShowPassword)
        .with_value("abc");
    let r = std_layout(&mut f, 320.0)?;
    assert!(f.is_password());
    assert!(find_text(&texts(&f, r), "•••").is_some());
    let (x, y) = center(f.trailing_rect(r));
    click(&mut f, r, x, y);
    assert!(f.shows_password());
    assert!(find_text(&texts(&f, r), "abc").is_some());
    let q = A11yQuery::of_widget(&f, r);
    assert!(q.by_label("Hide password").is_some());
    // Assistive technology activates the virtual button.
    let id = f.trailing_action_id();
    f.handle_event(
        &DomEvent::new(DomEventKind::AccessibilityItem {
            target: id,
            activate: true,
        }),
        r,
    );
    assert!(!f.shows_password());

    let (clicks, sink) = counter();
    let mut search = Md3TextField::new("Busca").with_trailing_icon(
        Md3IconPaths::SEARCH,
        "Pesquisar",
        move || sink.set(sink.get() + 1),
    );
    let r = std_layout(&mut search, 320.0)?;
    let (x, y) = center(search.trailing_rect(r));
    click(&mut search, r, x, y);
    assert_eq!(clicks.get(), 1);
    assert!(A11yQuery::of_widget(&search, r)
        .by_label("Pesquisar")
        .is_some());
    Ok(())
}

#[test]
fn leading_icon_prefix_and_suffix_place_the_text() -> Result<(), String> {
    let mut f = Md3TextField::new("Valor")
        .with_leading_icon(Md3IconPaths::SEARCH)
        .with_prefix("R$")
        .with_suffix("/month")
        .with_value("120");
    let r = std_layout(&mut f, 320.0)?;
    let text = texts(&f, r);
    let icon = text
        .iter()
        .find(|c| c.icon_path == Some(Md3IconPaths::SEARCH))
        .ok_or("leading icon")?;
    assert_eq!(icon.x, 12.0);
    let prefix = find_text(&text, "R$").ok_or("prefix")?;
    assert_eq!(prefix.x, 52.0, "prefix after the 52 dp icon inset");
    let value = find_text(&text, "120").ok_or("value")?;
    assert!(value.x > prefix.x + 8.0, "value after the prefix");
    let suffix = find_text(&text, "/month").ok_or("suffix")?;
    assert!(suffix.x > value.x && suffix.x < 320.0 - 16.0);
    let metrics = UiMetrics::default();
    for t in [prefix, suffix, value] {
        assert_eq!(t.size_pt, metrics.type_style(TypeRole::BodyLarge).size);
    }
    // Filled: the affixes show only with the label floated.
    let mut filled = Md3TextField::filled("Peso").with_suffix("kg");
    let r = std_layout(&mut filled, 320.0)?;
    assert!(find_text(&texts(&filled, r), "kg").is_none());
    focus(&mut filled, r);
    assert!(find_text(&texts(&filled, r), "kg").is_some());
    Ok(())
}

#[test]
fn accessibility_label_description_invalid_required() -> Result<(), String> {
    let mut f = Md3TextField::filled("E-mail")
        .with_required(true)
        .with_supporting_text("Required");
    let r = std_layout(&mut f, 320.0)?;
    let q = A11yQuery::of_widget(&f, r);
    let node = q.by_role(AccessibilityRole::TextField)[0];
    assert_eq!(node.label.as_deref(), Some("E-mail"));
    assert_eq!(node.description.as_deref(), Some("Required"));
    assert!(node.required);
    assert!(!node.is_invalid);
    // Validation error replaces the supporting text and marks invalid.
    focus(&mut f, r);
    f.handle_event(&key(ENTER), r);
    let q = A11yQuery::of_widget(&f, r);
    let node = q.by_role(AccessibilityRole::TextField)[0];
    assert_eq!(node.description.as_deref(), Some("Fill in this field"));
    assert!(node.is_invalid);
    q.assert_tree_valid()
}

#[test]
fn input_filter_passes_through() -> Result<(), String> {
    let mut f = Md3TextField::filled("CEP")
        .with_max_length(8)
        .with_input_filter(InputFilter::chars(|c| c.is_ascii_digit()));
    let r = std_layout(&mut f, 320.0)?;
    focus(&mut f, r);
    KeyDsl::send(&mut f, r, &KeyDsl::type_text("01a3"));
    assert_eq!(f.value(), "013");
    assert_eq!(f.counter_text().as_deref(), Some("3/8"));
    Ok(())
}

fn states() -> Vec<(&'static str, Md3TextField)> {
    let mut error = Md3TextField::new("Erro").with_required(true);
    error.validate_email();
    let mut disabled = Md3TextField::new("Off").with_value("x");
    disabled.set_disabled(true);
    vec![
        ("empty", Md3TextField::new("Name")),
        (
            "preenchido",
            Md3TextField::new("Name").with_value("Ana Maria"),
        ),
        ("erro", error),
        ("desabilitado", disabled),
        (
            "completo",
            Md3TextField::new("Price")
                .with_leading_icon(Md3IconPaths::SEARCH)
                .with_trailing_action(TrailingAction::Clear)
                .with_prefix("R$")
                .with_suffix("un")
                .with_supporting_text("Apoio")
                .with_max_length(10)
                .with_value("12"),
        ),
    ]
}

#[test]
fn matrix_states_density_and_text_scale() -> Result<(), String> {
    for case in matrix() {
        for variant in [TextFieldVariant::Outlined, TextFieldVariant::Filled] {
            for (name, field) in states() {
                for focused in [false, true] {
                    let mut f = field.clone().with_variant(variant);
                    let r = layout(&mut f, 320.0, case.metrics)?;
                    if focused {
                        focus(&mut f, r);
                    }
                    let what = format!("{name} {variant:?} focado={focused} {case:?}");
                    let body = f.body_rect(r);
                    assert!(body.y + body.height <= r.y + r.height + 0.01, "{what}");
                    let line = case.metrics.text_height(24.0);
                    assert!(body.height >= line, "{what}: body fits the input line");
                    let (_, text) = paint(&f, r);
                    for t in text.iter().filter(|t| t.icon_path.is_none()) {
                        assert!(
                            t.baseline_y <= r.y + r.height + 0.01 && t.baseline_y > r.y,
                            "{what}: '{}' outside",
                            t.text.as_str()
                        );
                    }
                    if let Some(value) = find_text(&text, f.value()) {
                        if variant == TextFieldVariant::Filled && !f.label().is_empty() {
                            let label =
                                find_text(&text, f.label()).ok_or(format!("{what}: label"))?;
                            assert!(
                                label.baseline_y + 2.0 < value.baseline_y,
                                "{what}: label over value"
                            );
                        }
                        assert!(value.baseline_y <= body.y + body.height, "{what}");
                    }
                    assert_idle(&mut f, r).map_err(|e| format!("{what}: {e}"))?;
                }
            }
        }
    }
    Ok(())
}

#[test]
fn focused_field_with_idle_caret_settles() -> Result<(), String> {
    for mut f in [Md3TextField::new("A"), Md3TextField::filled("B")] {
        let r = std_layout(&mut f, 320.0)?;
        focus(&mut f, r);
        KeyDsl::send(&mut f, r, &KeyDsl::type_text("abc"));
        assert_idle(&mut f, r)?;
        assert!(f.tick_idle(), "no timer without a host, springs at rest");
    }
    Ok(())
}

fn group_page() -> Md3InputGroup {
    Md3InputGroup::new(
        Md3TextField::new("Site")
            .with_supporting_text("Public address")
            .with_max_length(30),
    )
    .with_leading_text("https://")
    .with_trailing(Md3Button::new("Abrir", ButtonVariant::Text))
}

#[test]
fn input_group_shares_the_outer_shape() -> Result<(), String> {
    let theme = ThemeManager::default();
    let mut root: Box<dyn Widget> = Box::new(group_page());
    let frame = Frame::draw(&mut root, 480.0, 200.0);
    let group = root.downcast_ref::<Md3InputGroup>().ok_or("group")?;
    let field = group.field().ok_or("field")?;
    let group_rect = *frame.boxes.get(&group.id()).ok_or("group box")?;
    let field_rect = *frame.boxes.get(&field.id).ok_or("field box")?;
    // One shared outline over the whole row (the field paints none).
    let outlines: Vec<_> = frame
        .instances
        .iter()
        .filter(|i| i.border_width() > 0.0)
        .collect();
    assert_eq!(outlines.len(), 1, "one shared outline");
    assert_eq!(outlines[0].bounds[0], group_rect.x);
    assert_eq!(outlines[0].bounds[2], group_rect.width);
    assert_eq!(outlines[0].bounds[3], 56.0);
    assert!(
        field_rect.x > group_rect.x + 40.0,
        "addon before the field: {group_rect:?} {field_rect:?} {:?}",
        frame.boxes.values().collect::<Vec<_>>()
    );
    assert_eq!(field_rect.height, 56.0, "field body only");
    // Dividers on the part boundaries.
    let divider = theme.scheme().outline_variant.to_linear_f32_rgba();
    let dividers = frame
        .instances
        .iter()
        .filter(|i| i.bg_color == divider && i.bounds[2] == 1.0)
        .count();
    assert_eq!(
        dividers,
        2,
        "{:?}",
        frame.boxes.values().collect::<Vec<_>>()
    );
    // Supporting text and counter under the group.
    let support = find_text(&frame.text, "Public address").ok_or("support")?;
    assert!(support.baseline_y > group_rect.y + 56.0);
    assert!(find_text(&frame.text, "0/30").is_some());
    let addon = find_text(&frame.text, "https://").ok_or("addon")?;
    let label = find_text(&frame.text, "Site").ok_or("label")?;
    assert!(label.x > addon.x, "label inside the field body");
    // Semantics: a Group named by the field, the text field and the button.
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    q.assert_tree_valid()?;
    assert_eq!(
        q.by_role(AccessibilityRole::Group)[0].label.as_deref(),
        Some("Site")
    );
    assert_eq!(q.by_role(AccessibilityRole::TextField).len(), 1);
    assert!(q.by_label("Abrir").is_some());
    // Filled group: container + indicator, no outline.
    let mut filled: Box<dyn Widget> =
        Box::new(Md3InputGroup::new(Md3TextField::filled("Peso")).with_trailing_text("kg"));
    let frame = Frame::draw(&mut filled, 480.0, 200.0);
    assert!(frame.instances.iter().all(|i| i.border_width() == 0.0));
    assert!(frame
        .instances
        .iter()
        .any(|i| i.corner_radii == [4.0, 4.0, 0.0, 0.0]
            && i.bg_color
                == theme
                    .scheme()
                    .surface_container_highest
                    .to_linear_f32_rgba()));
    Ok(())
}

#[test]
fn input_group_field_edits_and_settles() -> Result<(), String> {
    let changes = Rc::new(RefCell::new(0));
    let c = changes.clone();
    let mut group = Md3InputGroup::new(
        Md3TextField::new("Busca").with_on_change(move |_| *c.borrow_mut() += 1),
    )
    .with_trailing(Md3Button::new("Ir", ButtonVariant::Text));
    let r = std_layout(&mut group, 400.0)?;
    let field = group.field_mut().ok_or("field")?;
    let fr = LayoutRect::new(r.x, r.y, 300.0, 56.0);
    focus(field, fr);
    KeyDsl::send(field, fr, &KeyDsl::type_text("ok"));
    assert_eq!(*changes.borrow(), 2);
    assert_idle(&mut group, r)
}

/// "Fields" page: both variants, icons, prefix/suffix, counter and groups.
fn fields_page() -> Box<dyn Widget> {
    let mut col = FlexContainer::col();
    col.style.gap_row = iron_engine_ui::css::values::CssValue::Dp(16.0);
    col.add_child(
        Md3TextField::new("Nome completo")
            .with_leading_icon(Md3IconPaths::PERSON)
            .with_trailing_action(TrailingAction::Clear)
            .with_supporting_text("Como aparece no documento")
            .with_value("Ana Souza"),
    );
    col.add_child(
        Md3TextField::filled("Price")
            .with_prefix("R$")
            .with_suffix("/month")
            .with_max_length(10)
            .with_value("49,90"),
    );
    col.add_child(
        Md3TextField::filled("Senha")
            .with_trailing_action(TrailingAction::ShowPassword)
            .with_value("segredo"),
    );
    col.add_child(group_page());
    Box::new(col)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn fields_page_snapshot_and_idle() -> Result<(), String> {
    let mut root = fields_page();
    let frame = snapshot_page("r9_fields", &mut root, 400.0, 480.0)?;
    A11yQuery::of_frame(root.as_ref(), &frame).assert_tree_valid()?;
    settle(root.as_mut()).ok_or("page settles")?;
    assert!(!root.tick(FRAME));
    Ok(())
}

/// The non-icon text commands of a field painted in `r`.
fn label_commands(field: &Md3TextField, r: LayoutRect) -> Vec<TextDrawCommand> {
    texts(field, r)
        .into_iter()
        .filter(|c| c.icon_path.is_none())
        .collect()
}

/// IMM-V9: the floating label of an outlined field is one line, cut with
/// an ellipsis inside the 16 dp padding of each side, and the notch it
/// cuts in the outline never passes the field (`Buscar na biblioteca`
/// in a 140 dp field at text scale 2.0 used to wrap onto the outline).
#[test]
fn imm_v9_floating_label_is_one_line_in_a_narrow_field() -> Result<(), String> {
    use iron_engine_ui::text::layout::TextLayout;
    let label = "Buscar na biblioteca";
    for (scale, width) in [(2.0_f32, 140.0_f32), (1.0, 100.0), (1.0, 40.0)] {
        let metrics = UiMetrics::new(scale, UiDensity::Standard).map_err(|e| e.to_string())?;
        let style = metrics.type_style(TypeRole::BodySmall);
        let mut f = Md3TextField::new(label);
        let r = layout(&mut f, width, metrics)?;
        let what = format!("scale {scale}, {width} dp");
        // The slot above the body holds one line, whatever the label.
        let body = f.body_rect(r);
        assert_eq!(body.y - r.y, metrics.text_height(8.0), "{what}: slot");
        assert_eq!(
            r.height,
            metrics.text_height(8.0) + body.height,
            "{what}: height"
        );

        let commands = label_commands(&f, r);
        assert!(commands.len() <= 1, "{what}: one label line {commands:?}");
        let inner = (r.x + 16.0, r.x + r.width - 16.0);
        if let Some(line) = commands.first() {
            assert!(
                line.text.as_str().ends_with('…'),
                "{what}: cut: {}",
                line.text
            );
            assert!(
                label.starts_with(line.text.as_str().trim_end_matches('…')),
                "{what}: a prefix of the label"
            );
            let painted =
                TextLayout::shape_weighted(line.text.as_str(), style.size, style.weight).width;
            assert!(
                line.x >= inner.0 && line.x + painted <= inner.1 + 0.01,
                "{what}: label {}..{} inside {inner:?}",
                line.x,
                line.x + painted
            );
            assert!(
                line.baseline_y < body.y + style.size as f32,
                "{what}: on the outline"
            );
        }

        let outline = paint(&f, r).0[0];
        let [start, end, ..] = outline.notch_data;
        assert!(
            end - start <= r.width - 24.0,
            "{what}: notch {start}..{end}"
        );
        if end > start {
            assert!(
                start >= r.x + 12.0 && end <= r.x + r.width - 12.0,
                "{what}: notch {start}..{end} inside the field"
            );
        }
    }
    Ok(())
}

/// IMM-V9: the resting label inside a Filled field follows the same rule:
/// one line, cut with an ellipsis before the trailing padding.
#[test]
fn imm_v9_resting_label_is_one_line() -> Result<(), String> {
    use iron_engine_ui::text::layout::TextLayout;
    let metrics = UiMetrics::new(2.0, UiDensity::Standard).map_err(|e| e.to_string())?;
    let style = metrics.type_style(TypeRole::BodyLarge);
    let mut f = Md3TextField::filled("Buscar na biblioteca");
    let r = layout(&mut f, 140.0, metrics)?;
    let commands = label_commands(&f, r);
    assert_eq!(commands.len(), 1, "{commands:?}");
    let line = &commands[0];
    assert!(line.text.as_str().ends_with('…'), "{}", line.text);
    let painted = TextLayout::shape_weighted(line.text.as_str(), line.size_pt, style.weight).width;
    assert!(line.x >= r.x + 16.0);
    assert!(line.x + painted <= r.x + r.width - 16.0 + 0.01);
    Ok(())
}

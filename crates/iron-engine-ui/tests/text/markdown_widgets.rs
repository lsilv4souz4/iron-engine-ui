//! `Md3Markdown` (preview), `Md3MarkdownEditor`
//! (synchronized code + preview, command bar, layout
//! modes), GFM round trip and Tab focus in rich text with links.

use crate::support;
use iron_engine_ui::layout::engine::LayoutBoxes;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::core::widget::find_widget;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::rich_text::{Block, Md3RichText, RichText, Span};
use iron_engine_ui::widgets::{ButtonVariant, Md3Button, Md3IconButton};

const WIDTH: f32 = 1000.0;
const HEIGHT: f32 = 700.0;

fn rect(width: f32, height: f32) -> LayoutRect {
    LayoutRect::new(0.0, 0.0, width, height)
}

fn tiny_image() -> ImageSource {
    ImageSource::Rgba {
        width: 1,
        height: 1,
        bytes: Arc::from(vec![0u8, 0, 0, 255]),
    }
}

fn child_ids(w: &dyn Widget) -> Vec<WidgetId> {
    w.children().iter().map(|c| c.id()).collect()
}

// ------------------------------------------------------------ Md3Markdown

#[test]
fn markdown_splits_text_and_table_children() -> Result<(), String> {
    let md = "Antes.\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\nDepois.";
    let preview = Md3Markdown::new(md);
    let n = preview.children().len();
    assert!(n >= 3, "text, table and text become children: {n}");
    assert_eq!(preview.markdown(), md);
    assert!(!preview.content().blocks.is_empty());
    Ok(())
}

#[test]
fn image_child_appears_only_when_resolver_returns_some() -> Result<(), String> {
    let md = "Legenda\n\n![logo](logo.png)\n";
    let without = Md3Markdown::new(md);
    let none_count = without.children().len();
    let with = Md3Markdown::new(md).with_image_resolver(|_| Some(tiny_image()));
    let some_count = with.children().len();
    assert!(
        some_count > none_count,
        "with a resolver the image becomes a child ({none_count} -> {some_count})"
    );
    let unresolved = Md3Markdown::new(md).with_image_resolver(|_| None);
    assert_eq!(unresolved.children().len(), none_count);
    Ok(())
}

#[test]
fn set_markdown_with_same_text_does_not_rebuild() -> Result<(), String> {
    let md = "# Título\n\nparágrafo com **negrito**";
    let mut preview = Md3Markdown::new(md);
    let before = child_ids(&preview);
    preview.set_markdown(md);
    assert_eq!(child_ids(&preview), before, "same text: children untouched");
    preview.set_markdown("# Outro\n\ntexto novo");
    assert_eq!(preview.markdown(), "# Outro\n\ntexto novo");
    Ok(())
}

// ------------------------------------------------- Md3MarkdownEditor: commands

fn select_in_source(ed: &mut Md3MarkdownEditor, from: usize, to: usize) -> Result<(), String> {
    let code = ed.editor_mut().ok_or("no code editor")?;
    code.selection_anchor = Some(from);
    code.cursor_line = 0;
    code.cursor_col = to;
    Ok(())
}

#[test]
fn bold_command_changes_source_and_preview() -> Result<(), String> {
    let mut ed = Md3MarkdownEditor::new("hello world");
    select_in_source(&mut ed, 0, 5)?;
    ed.apply(MarkdownCommand::Bold);
    assert_eq!(ed.text(), "**hello** world");
    let preview = ed.preview().ok_or("no preview")?;
    assert_eq!(preview.markdown(), "**hello** world");
    let bold = preview
        .content()
        .blocks
        .iter()
        .flat_map(|b| b.spans.iter())
        .any(|s| s.text.contains("hello") && s.style.is_bold());
    assert!(bold, "the preview shows the bold span");
    Ok(())
}

#[test]
fn set_text_updates_preview_and_fires_on_change() -> Result<(), String> {
    let seen: Rc<RefCell<Vec<String>>> = Rc::default();
    let sink = seen.clone();
    let mut ed = Md3MarkdownEditor::new("antes").with_on_change(move |t| {
        sink.borrow_mut().push(t.to_owned());
    });
    ed.set_text("# Depois");
    assert_eq!(ed.preview().ok_or("no preview")?.markdown(), "# Depois");
    assert_eq!(seen.borrow().as_slice(), ["# Depois".to_owned()]);
    Ok(())
}

#[test]
fn typing_in_source_updates_preview_through_dispatch() -> Result<(), String> {
    let seen: Rc<RefCell<Vec<String>>> = Rc::default();
    let sink = seen.clone();
    let mut root = Md3MarkdownEditor::new("").with_on_change(move |t| {
        sink.borrow_mut().push(t.to_owned());
    });
    let editor_id = root.editor().ok_or("no editor")?.id;
    let area = rect(WIDTH, HEIGHT);
    root.dispatch_event_to_target(editor_id, &DomEvent::new(DomEventKind::Focus), area);
    for event in KeyDsl::type_text("# Título") {
        root.dispatch_event_to_target(editor_id, &event, area);
    }
    let text = root.text();
    assert_eq!(text, "# Título");
    assert_eq!(root.preview().ok_or("no preview")?.markdown(), text);
    assert!(seen.borrow().last().is_some_and(|t| t == "# Título"));
    Ok(())
}

// --------------------------------------------- Md3MarkdownEditor: layout

fn boxes_for(id: WidgetId, width: f32) -> LayoutBoxes {
    let mut boxes = LayoutBoxes::default();
    boxes.insert(id, LayoutRect::new(0.0, 0.0, width, 420.0));
    boxes
}

fn apply_width(ed: &mut Md3MarkdownEditor, width: f32) {
    let boxes = boxes_for(ed.id(), width);
    ed.prepare_layout(&boxes);
    ed.update_layout_boxes(&boxes);
}

#[test]
fn compact_width_toggles_between_source_and_preview() -> Result<(), String> {
    let mut ed = Md3MarkdownEditor::new("# A");
    apply_width(&mut ed, 400.0);
    assert!(ed.is_source_visible());
    assert!(!ed.is_preview_visible(), "compact: starts on the code");
    ed.toggle_preview();
    assert!(ed.is_preview_visible());
    assert!(!ed.is_source_visible());
    ed.toggle_preview();
    assert!(ed.is_source_visible());
    Ok(())
}

#[test]
fn wide_auto_layout_shows_both_panes() -> Result<(), String> {
    let mut ed = Md3MarkdownEditor::new("# A");
    apply_width(&mut ed, 800.0);
    assert!(ed.is_source_visible());
    assert!(ed.is_preview_visible());
    Ok(())
}

#[test]
fn side_by_side_shows_both_even_when_compact() -> Result<(), String> {
    let mut ed = Md3MarkdownEditor::new("# A").with_layout(MarkdownLayout::SideBySide);
    apply_width(&mut ed, 400.0);
    assert!(ed.is_source_visible());
    assert!(ed.is_preview_visible());
    Ok(())
}

#[test]
fn wheel_on_source_scrolls_preview() -> Result<(), String> {
    let long: String = (0..300)
        .map(|i| format!("Parágrafo {i} com texto suficiente para a rolagem.\n\n"))
        .collect();
    let mut root: Box<dyn Widget> = Box::new(Md3MarkdownEditor::new(&long));
    let frame = Frame::draw(&mut root, WIDTH, HEIGHT);
    let editor_id = root
        .as_any()
        .downcast_ref::<Md3MarkdownEditor>()
        .and_then(|ed| ed.editor())
        .map(|e| e.id)
        .ok_or("no editor")?;
    let editor_rect = *frame.boxes.get(&editor_id).ok_or("editor without a box")?;
    let (cx, cy) = center(editor_rect);
    let wheel = DomEvent::with_coords(
        DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: -400.0,
        },
        cx,
        cy,
    );
    // Two rounds: the first gives extents to the preview, the second
    // triggers the sync with the scroll already known.
    for _ in 0..2 {
        root.dispatch_event_to_target(editor_id, &wheel, editor_rect);
        let _ = Frame::draw(&mut root, WIDTH, HEIGHT);
    }
    root.dispatch_event_to_target(editor_id, &wheel, editor_rect);
    let ed = root
        .as_any()
        .downcast_ref::<Md3MarkdownEditor>()
        .ok_or("wrong type")?;
    assert!(ed.preview_scroll() > 0.0, "the preview follows the code");
    Ok(())
}

// ------------------------------------------------------ round trip GFM

#[test]
fn gfm_table_and_task_list_round_trip() -> Result<(), String> {
    let md =
        "- [x] feito\n- [ ] pendente\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n~~riscado~~ texto\n";
    let doc = RichText::from_markdown(md);
    let out = doc.to_markdown();
    let again = RichText::from_markdown(&out);
    assert_eq!(
        doc, again,
        "exportar e reimportar preserva o documento:\n{out}"
    );
    assert_eq!(again.to_markdown(), out, "the export is stable");
    Ok(())
}

// -------------------------------------------------------- Tab in rich text

fn linked_doc() -> RichText {
    RichText::from_blocks([
        Block::paragraph([
            Span::new("Veja "),
            Span::new("primeiro").link("https://one.example/"),
        ]),
        Block::paragraph([
            Span::new("e "),
            Span::new("segundo").link("https://two.example/"),
        ]),
    ])
}

fn rich_focused_link(root: &dyn Widget, id: WidgetId) -> Option<usize> {
    find_widget(root, id)?
        .as_any()
        .downcast_ref::<Md3RichText>()
        .and_then(Md3RichText::focused_link)
}

#[test]
fn tab_moves_between_rich_text_links_then_to_next_widget() -> Result<(), String> {
    let rich = Md3RichText::new(linked_doc());
    let rich_id = rich.id();
    let mut column = FlexContainer::col();
    column.style.width = CssValue::Percent(100.0);
    column.add_child(rich);
    let next = Md3Button::new("Depois".to_owned(), ButtonVariant::Text);
    let next_id = next.id();
    column.add_child(next);
    let mut root: Box<dyn Widget> = Box::new(column);
    let frame = Frame::draw(&mut root, WIDTH, HEIGHT);

    let mut im = InteractionManager::new();
    let tab = || {
        DomEvent::new(DomEventKind::KeyDown {
            key_code: TAB,
            shift: false,
            ctrl: false,
            alt: false,
        })
    };

    // Initial focus in the rich text (through the real manager, which calls Focus).
    im.set_keyboard_focus(Some(rich_id), &mut root, &frame.boxes);
    assert_eq!(im.focused_widget, Some(rich_id));
    assert_eq!(rich_focused_link(root.as_ref(), rich_id), None);

    im.dispatch_keyboard_event(&tab(), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(rich_focused_link(root.as_ref(), rich_id), Some(0));
    assert_eq!(im.focused_widget, Some(rich_id), "Tab enters the links");
    im.dispatch_keyboard_event(&tab(), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(rich_focused_link(root.as_ref(), rich_id), Some(1));
    assert_eq!(im.focused_widget, Some(rich_id), "still inside the text");

    im.dispatch_keyboard_event(&tab(), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(
        im.focused_widget,
        Some(next_id),
        "the next Tab leaves the text"
    );
    Ok(())
}

#[test]
fn rich_text_with_links_wants_tab_and_plain_one_does_not() -> Result<(), String> {
    let linked = Md3RichText::new(linked_doc());
    assert!(linked.wants_tab());
    let plain = Md3RichText::new(RichText::from_blocks([Block::paragraph([Span::new(
        "no links",
    )])]));
    assert!(!plain.wants_tab());
    Ok(())
}

// ------------------------------------------------- GitHub alerts

#[test]
fn markdown_alert_draws_a_box_with_border_icon_and_title_and_names_its_type() -> Result<(), String>
{
    use iron_engine_ui::core::accessibility::AccessibilityRole;
    let md = "Antes.\n\n> [!WARNING]\n> Cuidado com isso.\n\nDepois.";
    let mut root: Box<dyn Widget> = Box::new(Md3Markdown::new(md));
    let mut theme = ThemeManager::default();
    for dark in [false, true] {
        theme.set_dark_mode(dark);
        let frame = Frame::draw_with(&mut root, WIDTH, HEIGHT, &theme);
        assert!(
            frame.text.iter().any(|t| t.text == "Warning"),
            "localized title"
        );
        let warning = md3_icons::find_symbol("warning").ok_or("symbol")?;
        assert!(
            frame
                .text
                .iter()
                .any(|t| t.material_symbol.map(|s| s.0) == Some(warning.codepoint)),
            "alert icon"
        );
        let border = MarkdownAlert::Warning
            .color_role()
            .color(theme.scheme())
            .to_linear_f32_rgba();
        assert!(
            frame
                .instances
                .iter()
                .any(|p| p.bg_color == border && p.bounds[2] <= 4.5 && p.bounds[3] > 16.0),
            "left border in the role color (dark: {dark})"
        );
        let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
        let groups = a11y.by_role(AccessibilityRole::Group);
        assert!(
            groups.iter().any(|n| n.label.as_deref() == Some("Warning")),
            "the alert group states the type"
        );
    }
    let r = rect(WIDTH, HEIGHT);
    assert_idle(root.as_mut(), r)?;
    Ok(())
}

#[test]
fn markdown_alert_title_follows_the_interface_language() -> Result<(), String> {
    use iron_engine_ui::layout::LayoutEngine;
    use iron_engine_ui::locale::Locale;
    let mut md = Md3Markdown::new("> [!tip]\n> Use atalhos.");
    let r = rect(WIDTH, 100.0);
    let mut engine = LayoutEngine::new();
    md.layout(
        &mut engine,
        &CssContext::new(WIDTH, HEIGHT).with_locale(Locale::PtBr),
    );
    let alert = md.children().first().ok_or("no child")?;
    assert_eq!(
        alert.accessibility_node(r).and_then(|n| n.label).as_deref(),
        Some("Dica")
    );
    md.layout(
        &mut engine,
        &CssContext::new(WIDTH, HEIGHT).with_locale(Locale::EnUs),
    );
    let alert = md.children().first().ok_or("no child")?;
    assert_eq!(
        alert.accessibility_node(r).and_then(|n| n.label).as_deref(),
        Some("Tip")
    );
    Ok(())
}

// --------------------------------- Header of the code blocks

fn icon_buttons(w: &dyn Widget, out: &mut Vec<WidgetId>) {
    if w.as_any().is::<Md3IconButton>() {
        out.push(w.id());
    }
    for c in w.children() {
        icon_buttons(c.as_ref(), out);
    }
}

fn icon_button(root: &dyn Widget, id: WidgetId) -> Option<&Md3IconButton> {
    find_widget(root, id).and_then(|w| w.as_any().downcast_ref::<Md3IconButton>())
}

#[test]
fn code_copy_header_shows_the_language_and_copies_with_confirmation() -> Result<(), String> {
    use iron_engine_ui::core::accessibility::take_announcements;
    use iron_engine_ui::services::{install_widget_clipboard, widget_clipboard, ClipboardService};
    let md = "```rust\nfn main() {}\n```\n\nTexto.\n\n```\nsem linguagem\n```";
    // Default: no header.
    let mut none = Vec::new();
    icon_buttons(&Md3Markdown::new(md), &mut none);
    assert!(none.is_empty(), "without with_code_copy there is no button");

    let mut root: Box<dyn Widget> = Box::new(Md3Markdown::new(md).with_code_copy(true));
    let frame = Frame::draw(&mut root, WIDTH, HEIGHT);
    let mut ids = Vec::new();
    icon_buttons(root.as_ref(), &mut ids);
    assert_eq!(ids.len(), 2, "one button per code block");
    for (n, id) in ids.iter().enumerate() {
        let b = icon_button(root.as_ref(), *id).ok_or("button")?;
        // Two blocks, so each button says which one it copies.
        assert_eq!(b.accessible_name, format!("Copy code {} of 2", n + 1));
        assert!(b.is_focusable(), "keyboard focus");
        let r = frame.boxes.get(id).ok_or("button box")?;
        assert!(r.width >= 48.0 && r.height >= 48.0, "48 dp target: {r:?}");
    }
    assert_eq!(
        frame.text.iter().filter(|t| t.text == "rust").count(),
        1,
        "label only on the block with a language"
    );
    A11yQuery::of_frame(root.as_ref(), &frame).assert_tree_valid()?;

    install_widget_clipboard(ClipboardService::new_isolated());
    let _ = take_announcements();
    // Pointer on the first button.
    let r = frame.boxes[&ids[0]];
    let (x, y) = (r.x + r.width * 0.5, r.y + r.height * 0.5);
    root.dispatch_event_to_target(ids[0], &DomEvent::pointer_down(x, y, 0), r);
    root.dispatch_event_to_target(ids[0], &DomEvent::pointer_up(x, y, 0), r);
    root.dispatch_event_to_target(ids[0], &DomEvent::click(x, y), r);
    assert_eq!(
        widget_clipboard().get_text().ok().as_deref(),
        Some("fn main() {}")
    );
    let said: Vec<String> = take_announcements().into_iter().map(|a| a.text).collect();
    assert_eq!(said, ["Code copied"], "confirmation announced");
    assert_eq!(
        icon_button(root.as_ref(), ids[0]).map(|b| b.icon),
        Some("check")
    );
    // Keyboard (Enter) on the second: the first goes back to the copy icon.
    let r = frame.boxes[&ids[1]];
    root.dispatch_event_to_target(ids[1], &key(13), r);
    assert_eq!(
        widget_clipboard().get_text().ok().as_deref(),
        Some("sem linguagem")
    );
    assert_eq!(
        icon_button(root.as_ref(), ids[0]).map(|b| b.icon),
        Some("content_copy")
    );
    assert_eq!(
        icon_button(root.as_ref(), ids[1]).map(|b| b.icon),
        Some("check")
    );
    let r = rect(WIDTH, HEIGHT);
    assert_idle(root.as_mut(), r)?;
    Ok(())
}

/// A rule alone has nothing to select or read: no Tab stop and no node.
#[test]
fn a_rule_alone_is_not_a_tab_stop() -> Result<(), String> {
    let area = rect(400.0, 40.0);
    let rule = Md3RichText::new(RichText {
        blocks: vec![Block::rule()],
    });
    assert!(!rule.is_focusable());
    assert!(rule.accessibility_node(area).is_none());
    let word = Md3RichText::new(RichText::plain("word"));
    assert!(word.is_focusable());
    assert!(word.accessibility_node(area).is_some());

    let md = "| a |\n|---|\n| 1 |\n\n---\n\n![x](y)";
    let mut root: Box<dyn Widget> =
        Box::new(Md3Markdown::new(md).with_image_resolver(|_| Some(tiny_image())));
    Frame::draw(&mut root, WIDTH, HEIGHT);
    let frame = Frame::draw(&mut root, WIDTH, HEIGHT);
    use iron_engine_ui::core::accessibility::AccessibilityTreeBuild as _;
    let tree = iron_engine_ui::core::accessibility::AccessibilityTree::build_from_tree(
        root.as_ref(),
        &frame.boxes,
    );
    let empty = tree
        .nodes
        .values()
        .filter(|n| n.is_focusable && n.value.as_deref() == Some(""))
        .count();
    assert_eq!(empty, 0);
    Ok(())
}

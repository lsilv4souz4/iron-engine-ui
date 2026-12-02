//! Layout fields in declarative screens, JSON and TOML.
//! Each field is validated, built and laid out; invalid values give errors
//! with the field's path.

use crate::support::Frame;
use iron_engine_ui::core::theme::{TextDirection, ThemeManager};
use iron_engine_ui::declarative::{load_str, Format, ScreenLoadError, Session};
use iron_engine_ui::layout::LayoutRect;

fn screen(direction: &str) -> String {
    format!(
        r#"{{"version": 1, "root": {{"type": "column", "children": [
  {{"type": "row", "id": "row", "width": 300, "height": 100, "gap": 0,
    "padding": {{"start": 20}}, "align_items": "start", "direction": "{direction}",
    "children": [
      {{"type": "column", "id": "gone", "width": 50, "height": 10, "display": "none"}},
      {{"type": "column", "id": "a", "width": "25%", "height": 10, "align_self": "end"}},
      {{"type": "column", "id": "b", "basis": 30, "grow": 1, "shrink": 0, "height": 10,
        "margin": {{"start": 10}}}},
      {{"type": "column", "id": "c", "position": "absolute", "inset": {{"top": 5, "end": 5}},
        "width": 10, "aspect_ratio": 1}}
    ]}},
  {{"type": "text", "id": "t", "text": "x", "width": 120, "margin": {{"horizontal": 8}}}}
]}}}}"#
    )
}

struct Laid {
    session: Session,
    frame: Frame,
}

impl Laid {
    fn new(json: &str, direction: TextDirection) -> Result<Self, String> {
        let session = load_str(json, Format::Json)
            .map(Session::new)
            .map_err(|e| e.to_string())?;
        let mut root = session.root_widget();
        let mut theme = ThemeManager::default();
        theme.set_text_direction(direction);
        let frame = Frame::draw_with(&mut root, 400.0, 400.0, &theme);
        Ok(Self { session, frame })
    }

    fn rect(&self, id: &str) -> Result<LayoutRect, String> {
        let widget = self
            .session
            .node_widget(id)
            .ok_or_else(|| format!("no widget for `{id}`"))?;
        self.frame
            .boxes
            .get(&widget)
            .copied()
            .ok_or_else(|| format!("`{id}` was not laid out"))
    }

    /// `[x, y, width, height]` of `id`, relative to the row.
    fn in_row(&self, id: &str) -> Result<[f32; 4], String> {
        let row = self.rect("row")?;
        let r = self.rect(id)?;
        Ok([r.x - row.x, r.y - row.y, r.width, r.height])
    }
}

#[test]
fn every_layout_field_is_built_and_laid_out() -> Result<(), String> {
    let laid = Laid::new(&screen("inherit"), TextDirection::Ltr)?;
    let row = laid.rect("row")?;
    assert_eq!((row.width, row.height), (300.0, 100.0));
    assert_eq!(laid.in_row("gone")?[2..], [0.0, 0.0], "display: none");
    // 25% of the 280 dp content box, at the end of the cross axis.
    assert_eq!(laid.in_row("a")?, [20.0, 90.0, 70.0, 10.0]);
    // basis 30 + the free 170 dp, after a 10 dp start margin.
    assert_eq!(laid.in_row("b")?, [100.0, 0.0, 200.0, 10.0]);
    // Absolute, 5 dp from the top and the end side, square by aspect ratio.
    assert_eq!(laid.in_row("c")?, [285.0, 5.0, 10.0, 10.0]);
    let text = laid.rect("t")?;
    assert!(
        text.width <= 120.0,
        "the text sits in a 120 dp box: {text:?}"
    );
    assert_eq!(text.x - laid.rect("row")?.x, 8.0, "horizontal margin");
    Ok(())
}

#[test]
fn the_layout_mirrors_in_rtl() -> Result<(), String> {
    for (json, direction) in [
        (screen("rtl"), TextDirection::Ltr),
        (screen("inherit"), TextDirection::Rtl),
    ] {
        let laid = Laid::new(&json, direction)?;
        assert_eq!(laid.in_row("a")?, [210.0, 90.0, 70.0, 10.0]);
        assert_eq!(laid.in_row("b")?, [0.0, 0.0, 200.0, 10.0]);
        assert_eq!(laid.in_row("c")?, [5.0, 5.0, 10.0, 10.0]);
    }
    Ok(())
}

fn errors(json: &str) -> Vec<String> {
    match load_str(json, Format::Json) {
        Err(ScreenLoadError::Schema(errors)) => errors.iter().map(|e| e.to_string()).collect(),
        other => vec![format!("expected schema errors, got {other:?}")],
    }
}

#[test]
fn invalid_layout_values_are_reported_with_their_path() {
    let found = errors(
        r#"{"root": {"type": "column", "children": [
      {"type": "column", "width": true, "align_items": "middle",
       "padding": {"diagonal": 4}, "aspect_ratio": 0, "grow": -1,
       "margin": "lots", "display": "hidden"}
    ]}}"#,
    );
    let expect = [
        "root.children[0].width: expected a number (dp) or a length",
        "root.children[0].align_items: unknown value `middle`",
        "root.children[0].padding.diagonal: unknown key",
        "root.children[0].aspect_ratio: must be above zero",
        "root.children[0].grow: must not be negative",
        "root.children[0].margin: not a length",
        "root.children[0].display: unknown value `hidden`",
    ];
    for prefix in expect {
        assert!(
            found.iter().any(|e| e.starts_with(prefix)),
            "missing `{prefix}` in {found:#?}"
        );
    }
}

#[test]
fn toml_gives_the_same_layout() -> Result<(), String> {
    let toml = r#"
version = 1
[root]
type = "row"
width = "50%"
justify_content = "space_between"
wrap = "wrap"
padding = { horizontal = 16, start = 24 }
"#;
    let json = r#"{"version": 1, "root": {"type": "row", "width": "50%",
      "justify_content": "space_between", "wrap": "wrap",
      "padding": {"horizontal": 16, "start": 24}}}"#;
    let from_toml = load_str(toml, Format::Toml).map_err(|e| e.to_string())?;
    let from_json = load_str(json, Format::Json).map_err(|e| e.to_string())?;
    assert_eq!(from_toml, from_json);
    let layout = &from_json.pages[0].root.layout;
    assert!(layout.padding.as_ref().is_some_and(|p| p.start.is_some()));
    Ok(())
}

/// A numeric `padding` works on any component, a card puts its
/// padding and alignment inside its surface, and a growing scroll view stays
/// within its parent instead of growing to its content.
#[test]
fn padding_cards_and_scroll_views_take_their_layout() -> Result<(), String> {
    let json = r#"{"version": 1, "root": {"type": "column", "id": "page", "height": 300,
      "children": [
        {"type": "text", "id": "t", "text": "x", "padding": 16},
        {"type": "card", "id": "c", "padding": 20, "align_items": "center",
         "children": [{"type": "column", "id": "inside", "width": 40, "height": 10}]},
        {"type": "scroll", "id": "s", "grow": 1, "children": [
          {"type": "column", "id": "tall", "height": 1000}]}
      ]}}"#;
    let laid = Laid::new(json, TextDirection::Ltr)?;
    let page = laid.rect("page")?;
    let text = laid.rect("t")?;
    assert_eq!(text.x - page.x, 16.0, "padding around the text");
    let card = laid.rect("c")?;
    let inside = laid.rect("inside")?;
    assert!(inside.x - card.x >= 20.0, "padding inside the card");
    let centred = (inside.x + inside.width / 2.0) - (card.x + card.width / 2.0);
    assert!(
        centred.abs() <= 1.0,
        "align_items reaches the card's children"
    );
    let scroll = laid.rect("s")?;
    assert!(
        scroll.y + scroll.height <= page.y + page.height + 0.5,
        "the scroll view stays inside its 300 dp parent: {scroll:?}"
    );
    Ok(())
}

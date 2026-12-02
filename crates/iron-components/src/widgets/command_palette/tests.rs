//! Unit tests of the palette's shortcut style.

use super::*;

fn registry() -> CommandRegistry {
    let registry = CommandRegistry::new();
    let commands = [
        Command::new("file.save", "Save").with_shortcut(KeyChord::new(KeyCode::S).ctrl()),
        Command::new("view.palette", "Palette")
            .with_shortcut(KeyChord::new(KeyCode::P).ctrl().shift()),
        Command::new("help.about", "About"),
    ];
    for command in commands {
        assert!(registry.register(command).is_ok());
    }
    registry
}

/// Opens the palette and builds every result row the way the results list
/// does (through its provider), then lays each row out once. Returns the
/// number of item rows and the sorted caps of each mounted `Md3Kbd`.
fn mounted(palette: Md3CommandPalette) -> (Md3CommandPalette, usize, Vec<Vec<&'static str>>) {
    let mut palette = palette;
    palette.open();
    let mut provider = PaletteProvider {
        state: palette.state.clone(),
    };
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(1000.0, 800.0);
    let mut items = 0;
    let mut caps = Vec::new();
    for index in 0..provider.len() {
        if !provider.is_disabled(index) {
            items += 1;
        }
        let mut row = provider.build(index);
        row.layout(&mut engine, &ctx);
        for child in row.children() {
            if let Some(kbd) = child.as_any().downcast_ref::<Md3Kbd>() {
                caps.push(kbd.caps());
            }
        }
    }
    caps.sort();
    (palette, items, caps)
}

#[test]
fn command_palette_shortcut_style_defaults_to_text_without_keycaps() {
    let palette =
        Md3CommandPalette::new(FlexContainer::col(), registry()).with_platform(KeyPlatform::Other);
    assert_eq!(palette.shortcut_style(), ShortcutStyle::Text);
    let (palette, items, caps) = mounted(palette);
    assert_eq!(items, 3);
    assert!(caps.is_empty(), "no Md3Kbd by default: {caps:?}");
    // The items still carry the shortcut text the row paints.
    let texts: Vec<Option<String>> = palette.results().into_iter().map(|i| i.shortcut).collect();
    assert!(texts.contains(&Some("Ctrl+S".to_string())), "{texts:?}");
}

#[test]
fn command_palette_kbd_style_mounts_md3kbd_per_shortcut() {
    let palette = Md3CommandPalette::new(FlexContainer::col(), registry())
        .with_platform(KeyPlatform::Other)
        .with_shortcut_style(ShortcutStyle::Kbd)
        .with_list_height(400.0);
    assert_eq!(palette.shortcut_style(), ShortcutStyle::Kbd);
    let (_, items, caps) = mounted(palette);
    assert_eq!(items, 3);
    // Two commands have a shortcut; "About" has none and gets no keycaps.
    assert_eq!(caps, vec![vec!["Ctrl", "S"], vec!["Ctrl", "Shift", "P"]]);
}

#[test]
fn command_palette_kbd_style_follows_the_mac_platform() {
    let palette = Md3CommandPalette::new(FlexContainer::col(), registry())
        .with_platform(KeyPlatform::Mac)
        .with_shortcut_style(ShortcutStyle::Kbd);
    let (_, items, caps) = mounted(palette);
    assert_eq!(items, 3);
    assert_eq!(caps, vec![vec!["⇧", "⌘", "P"], vec!["⌘", "S"]]);
}

#[test]
fn command_palette_chord_from_text_reads_both_platforms() {
    for chord in [
        KeyChord::new(KeyCode::P).ctrl().shift(),
        KeyChord::new(KeyCode::F4).alt(),
        KeyChord::new(KeyCode::ArrowLeft).ctrl().alt().shift(),
        KeyChord::new(KeyCode::Enter),
    ] {
        for platform in [KeyPlatform::Other, KeyPlatform::Mac] {
            assert_eq!(
                chord_from_text(&chord.display(platform)),
                Some(chord),
                "{platform:?}"
            );
        }
    }
    assert_eq!(chord_from_text("Ctrl+Banana"), None);
    assert_eq!(chord_from_text("⌘"), None);
}

/// A row the results list keeps across a re-query (same key, new position)
/// paints the item of its key, not whatever now sits at its old index.
#[test]
fn command_palette_kept_row_follows_its_key_after_a_requery() {
    let mut palette =
        Md3CommandPalette::new(FlexContainer::col(), registry()).with_platform(KeyPlatform::Other);
    palette.open();
    let mut provider = PaletteProvider {
        state: palette.state.clone(),
    };
    let about = (0..provider.len())
        .find(|&i| {
            matches!(
                palette.state.borrow().rows.get(i),
                Some(PaletteRow::Item(item)) if item.title == "About"
            )
        })
        .ok_or("row About")
        .unwrap_or(0);
    let row = provider.build(about);
    // A re-query moves "About" to the front; the list keeps the row by key.
    {
        let mut state = palette.state.borrow_mut();
        let moved = state.rows.remove(about);
        let key = state.keys.remove(about);
        state.rows.insert(0, moved);
        state.keys.insert(0, key);
    }
    let theme = ThemeManager::default();
    let rect = LayoutRect::new(0.0, 0.0, 400.0, 48.0);
    let mut out = Vec::new();
    row.render_text(rect, rect, &theme, &mut out);
    let texts: Vec<String> = out.iter().map(|c| c.text.to_string()).collect();
    assert!(texts.iter().any(|t| t == "About"), "{texts:?}");
}

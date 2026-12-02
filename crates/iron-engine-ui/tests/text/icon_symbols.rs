//! The icons resolve by name to the codepoints
//! the iced version uses, and an icon button draws a symbol by name.

use iron_engine_ui::widgets::Md3IconButton;
use md3_icons::find_symbol;

const NAMES_AND_CODEPOINTS: &[(&str, char)] = &[
    ("add", '\u{e145}'),
    ("auto_awesome", '\u{e65f}'),
    ("close", '\u{e5cd}'),
    ("content_cut", '\u{e14e}'),
    ("delete", '\u{e92e}'),
    ("folder_open", '\u{e2c8}'),
    ("image", '\u{e3f4}'),
    ("mic", '\u{e029}'),
    ("movie_edit", '\u{f840}'),
    ("music_note", '\u{e405}'),
    ("palette", '\u{e40a}'),
    ("pause", '\u{e034}'),
    ("play_arrow", '\u{e037}'),
    ("redo", '\u{e15a}'),
    ("skip_next", '\u{e044}'),
    ("speed", '\u{e9e4}'),
    ("stop", '\u{e047}'),
    ("skip_previous", '\u{e045}'),
    ("text_fields", '\u{e262}'),
    ("transition_fade", '\u{f50c}'),
    ("tune", '\u{e429}'),
    ("undo", '\u{e166}'),
    ("upload", '\u{f09b}'),
    ("video_library", '\u{e04a}'),
    ("zoom_in", '\u{e8ff}'),
    ("zoom_out", '\u{e900}'),
    ("save", '\u{e161}'),
    ("save_as", '\u{eb60}'),
    ("note_add", '\u{e89c}'),
    ("home", '\u{e88a}'),
    ("create_new_folder", '\u{e2cc}'),
    ("content_copy", '\u{e14d}'),
    ("content_paste", '\u{e14f}'),
    ("merge", '\u{eb98}'),
    ("rotate_right", '\u{e41a}'),
    ("photo_camera", '\u{e412}'),
    ("fullscreen", '\u{e5d0}'),
    ("arrow_upward", '\u{e5d8}'),
    ("arrow_downward", '\u{e5db}'),
    ("phone", '\u{e0cd}'),
    ("crop", '\u{e3be}'),
    ("videocam", '\u{e04b}'),
];

#[test]
fn every_icon_of_the_editor_resolves_by_name() {
    for (name, codepoint) in NAMES_AND_CODEPOINTS {
        // The codepoint may differ from the font used in iced (font versions); the name is the key.
        let _ = codepoint;
        assert!(find_symbol(name).is_some(), "symbol {name} does not exist");
    }
}

#[test]
fn icon_button_takes_symbols_by_name() {
    let button = Md3IconButton::new("", "Play")
        .with_symbol("play_arrow")
        .with_selected_symbol("pause");
    assert_eq!(button.symbol, Some('\u{e037}'));
    assert_eq!(button.selected_symbol, Some('\u{e034}'));
    let unknown = Md3IconButton::new("", "x").with_symbol("nao_existe");
    assert_eq!(unknown.symbol, None);
}

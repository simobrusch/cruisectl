use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::*;

fn event(code: KeyCode, modifiers: KeyModifiers) -> Option<Key> {
    Key::from_event(KeyEvent::new(code, modifiers))
}

fn typed(text: &str) -> Option<Key> {
    parse_sequence(text).ok()?.first().copied()
}

#[test]
fn shifted_letters_are_the_same_with_or_without_shift() {
    for (letter, modifiers) in [
        ('G', KeyModifiers::NONE),
        ('G', KeyModifiers::SHIFT),
        ('g', KeyModifiers::SHIFT),
    ] {
        assert_eq!(event(KeyCode::Char(letter), modifiers), typed("G"));
    }
    assert_eq!(event(KeyCode::Char('?'), KeyModifiers::SHIFT), typed("?"));
}

#[test]
fn ctrl_letters_ignore_case() {
    let modifiers = KeyModifiers::CONTROL | KeyModifiers::SHIFT;
    assert_eq!(event(KeyCode::Char('D'), modifiers), typed("ctrl+d"));
    assert_eq!(typed("ctrl+D"), typed("ctrl+d"));
}

#[test]
fn characters_typed_with_alt_gr_are_plain_characters() {
    let alt_gr = KeyModifiers::CONTROL | KeyModifiers::ALT;
    for c in [']', '[', '\\', '@', '€'] {
        assert_eq!(
            event(KeyCode::Char(c), alt_gr),
            typed(&c.to_string()),
            "{c}"
        );
    }
    assert_ne!(event(KeyCode::Char('d'), alt_gr), typed("d"));
    assert_ne!(event(KeyCode::Char(' '), alt_gr), typed("space"));
}

#[test]
fn ctrl_alt_q_is_not_reserved() {
    let modifiers = KeyModifiers::CONTROL | KeyModifiers::ALT;
    let key = event(KeyCode::Char('q'), modifiers);
    assert!(key.is_some_and(|key| !key.is_reserved()));
}

#[test]
fn ctrl_4_from_older_terminals_is_ctrl_backslash() {
    // They send the same byte for both, and crossterm reports Ctrl+4.
    let key = event(KeyCode::Char('4'), KeyModifiers::CONTROL);
    assert_eq!(key, typed("ctrl+\\"));
    assert!(key.is_some_and(Key::is_reserved));
    assert_ne!(event(KeyCode::Char('4'), KeyModifiers::NONE), key);
}

#[test]
fn a_close_misspelling_is_suggested() {
    for (wrong, meant) in [
        ("ecs", "esc"),
        ("dwon", "down"),
        ("lfet", "left"),
        ("ctrl+entr", "ctrl+enter"),
        ("pageup", "pgup"),
    ] {
        assert_eq!(
            parse_sequence(wrong),
            Err(format!(r#""{wrong}" isn't a key. Did you mean "{meant}"?"#))
        );
    }
}

#[test]
fn an_unsupported_key_lists_the_names() {
    for wrong in ["f1", "backspace", "ctrl+f1", "hyper+f1"] {
        assert_eq!(
            parse_sequence(wrong),
            Err(format!(
                "\"{wrong}\" isn't a key. Use a character or one of: \
                 enter, esc, tab, space, up, down, left, right, \
                 pgup, pgdn, home, end, shift+tab."
            ))
        );
    }
}

#[test]
fn modifiers_change_the_key() {
    assert_ne!(event(KeyCode::Char('j'), KeyModifiers::CONTROL), typed("j"));
    assert_ne!(event(KeyCode::Char('j'), KeyModifiers::ALT), typed("j"));
    assert_eq!(event(KeyCode::Char('j'), KeyModifiers::ALT), typed("alt+j"));
}

#[test]
fn releases_are_ignored_and_repeats_count() {
    let key = |kind| {
        let code = KeyCode::Char('j');
        Key::from_event(KeyEvent::new_with_kind(code, KeyModifiers::NONE, kind))
    };
    assert_eq!(key(KeyEventKind::Release), None);
    assert_eq!(key(KeyEventKind::Repeat), typed("j"));
}

#[test]
fn unsupported_keys_are_ignored() {
    assert_eq!(event(KeyCode::F(1), KeyModifiers::NONE), None);
}

#[test]
fn named_keys_match_their_events() {
    for (name, code) in [
        ("enter", KeyCode::Enter),
        ("Esc", KeyCode::Esc),
        ("tab", KeyCode::Tab),
        ("space", KeyCode::Char(' ')),
        ("up", KeyCode::Up),
        ("down", KeyCode::Down),
        ("left", KeyCode::Left),
        ("right", KeyCode::Right),
        ("pgup", KeyCode::PageUp),
        ("PgDn", KeyCode::PageDown),
        ("home", KeyCode::Home),
        ("end", KeyCode::End),
        ("shift+tab", KeyCode::BackTab),
    ] {
        assert_eq!(event(code, KeyModifiers::NONE), typed(name), "{name}");
    }
}

#[test]
fn plus_is_a_key_too() {
    assert_eq!(
        event(KeyCode::Char('+'), KeyModifiers::CONTROL),
        typed("ctrl++")
    );
    assert!(typed("+").is_some());
}

#[test]
fn keys_are_shown_shortly() {
    for (setting, shown) in [
        ("j", "j"),
        ("G", "G"),
        ("g g", "gg"),
        ("] c", "]c"),
        ("ctrl+d", "Ctrl+d"),
        ("ctrl+w h", "Ctrl+w h"),
        ("alt+x", "Alt+x"),
        ("enter", "Enter"),
        ("esc", "Esc"),
        ("tab", "Tab"),
        ("space", "Space"),
        ("g space", "g Space"),
        ("down", "Down"),
        ("pgup", "PgUp"),
        ("shift+tab", "Shift+Tab"),
    ] {
        let keys = parse_sequence(setting).expect(setting);
        assert_eq!(display(&keys), shown, "{setting}");
    }
}

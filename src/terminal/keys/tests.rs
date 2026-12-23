use super::*;

const ALT: Held = Held::ALT;
const CTRL: Held = Held::CTRL;
const SHIFT: Held = Held::SHIFT;

fn key(name: KeyName, held: Held) -> Key {
    Key {
        held,
        ..Key::new(name)
    }
}

fn typed(character: char, held: Held) -> Key {
    key(KeyName::Character(character), held)
}

fn up(key: Key) -> Key {
    Key {
        press: Press::Up,
        ..key
    }
}

fn repeated(key: Key) -> Key {
    Key {
        press: Press::Repeat,
        ..key
    }
}

fn on_keypad(name: KeyName) -> Key {
    Key {
        keypad: true,
        ..Key::new(name)
    }
}

fn encoded(key: Key, modes: Modes) -> String {
    String::from_utf8(encode_key(key, modes)).expect("text")
}

fn old(key: Key) -> String {
    encoded(key, Modes::default())
}

fn kitty(keyboard: u8, key: Key) -> String {
    let modes = Modes {
        keyboard,
        application_cursor: true,
        ..Modes::default()
    };
    encoded(key, modes)
}

#[test]
fn text_stays_text() {
    assert_eq!(old(typed('a', Held::default())), "a");
    assert_eq!(old(typed('Ä', SHIFT)), "Ä");
    assert_eq!(old(typed('世', Held::default())), "世");
    assert_eq!(old(typed('x', ALT)), "\x1bx");
}

#[test]
fn control_characters_have_their_bytes() {
    let expected = [
        ('c', "\x03"),
        ('C', "\x03"),
        ('z', "\x1a"),
        (' ', "\0"),
        ('@', "\0"),
        ('2', "\0"),
        ('[', "\x1b"),
        ('3', "\x1b"),
        ('\\', "\x1c"),
        (']', "\x1d"),
        ('^', "\x1e"),
        ('_', "\x1f"),
        ('/', "\x1f"),
        ('?', "\x7f"),
        ('8', "\x7f"),
        ('1', "1"),
        ('ä', "ä"),
    ];
    for (character, bytes) in expected {
        assert_eq!(old(typed(character, CTRL)), bytes, "{character}");
    }
    assert_eq!(old(typed('c', CTRL.with(ALT))), "\x1b\x03");
}

#[test]
fn what_crossterm_calls_a_digit_is_the_sign_again() {
    for (digit, byte, sign) in [
        ('4', 0x1c, '\\'),
        ('5', 0x1d, ']'),
        ('6', 0x1e, '^'),
        ('7', 0x1f, '_'),
    ] {
        assert_eq!(encode_key(typed(digit, CTRL), Modes::default()), [byte]);
        let number = u32::from(sign);
        assert_eq!(kitty(1, typed(digit, CTRL)), format!("\x1b[{number};5u"));
    }
}

#[test]
fn keys_with_a_name_look_like_those_of_xterm() {
    use KeyName::*;
    let expected = [
        (Up, "\x1b[A", "\x1b[1;5A"),
        (Down, "\x1b[B", "\x1b[1;5B"),
        (Right, "\x1b[C", "\x1b[1;5C"),
        (Left, "\x1b[D", "\x1b[1;5D"),
        (Home, "\x1b[H", "\x1b[1;5H"),
        (End, "\x1b[F", "\x1b[1;5F"),
        (Insert, "\x1b[2~", "\x1b[2;5~"),
        (Delete, "\x1b[3~", "\x1b[3;5~"),
        (PageUp, "\x1b[5~", "\x1b[5;5~"),
        (PageDown, "\x1b[6~", "\x1b[6;5~"),
        (Function(1), "\x1bOP", "\x1b[1;5P"),
        (Function(2), "\x1bOQ", "\x1b[1;5Q"),
        (Function(3), "\x1bOR", "\x1b[1;5R"),
        (Function(4), "\x1bOS", "\x1b[1;5S"),
        (Function(5), "\x1b[15~", "\x1b[15;5~"),
        (Function(6), "\x1b[17~", "\x1b[17;5~"),
        (Function(10), "\x1b[21~", "\x1b[21;5~"),
        (Function(11), "\x1b[23~", "\x1b[23;5~"),
        (Function(12), "\x1b[24~", "\x1b[24;5~"),
        (Function(13), "\x1b[1;2P", "\x1b[1;6P"),
        (Function(24), "\x1b[24;2~", "\x1b[24;6~"),
        (Enter, "\r", "\r"),
        (Tab, "\t", "\t"),
        (Backspace, "\x7f", "\x08"),
        (Escape, "\x1b", "\x1b"),
    ];
    for (name, plain, with_ctrl) in expected {
        assert_eq!(old(key(name, Held::default())), plain, "{name:?}");
        assert_eq!(old(key(name, CTRL)), with_ctrl, "Ctrl+{name:?}");
    }
    assert_eq!(old(key(Tab, SHIFT)), "\x1b[Z");
    assert_eq!(old(key(Enter, SHIFT)), "\r");
    assert_eq!(old(key(Enter, ALT)), "\x1b\r");
    assert_eq!(old(key(Backspace, ALT)), "\x1b\x7f");
    assert_eq!(old(key(Escape, ALT)), "\x1b\x1b");
}

#[test]
fn arrow_keys_follow_the_mode_of_the_program() {
    let modes = Modes {
        application_cursor: true,
        ..Modes::default()
    };

    assert_eq!(encoded(Key::new(KeyName::Up), modes), "\x1bOA");
    assert_eq!(encoded(Key::new(KeyName::Home), modes), "\x1bOH");
    assert_eq!(encoded(key(KeyName::Up, SHIFT), modes), "\x1b[1;2A");
}

#[test]
fn the_number_block_follows_the_mode_of_the_program() {
    let modes = Modes {
        application_keypad: true,
        ..Modes::default()
    };
    let signs = [
        ('0', 'p'),
        ('9', 'y'),
        ('*', 'j'),
        ('+', 'k'),
        (',', 'l'),
        ('-', 'm'),
        ('.', 'n'),
        ('/', 'o'),
        ('=', 'X'),
    ];
    for (character, sign) in signs {
        let key = on_keypad(KeyName::Character(character));
        assert_eq!(encoded(key, modes), format!("\x1bO{sign}"));
        assert_eq!(old(key), character.to_string());
    }
    assert_eq!(encoded(on_keypad(KeyName::Enter), modes), "\x1bOM");
    assert_eq!(encoded(Key::new(KeyName::Enter), modes), "\r");
    assert_eq!(encoded(on_keypad(KeyName::Character('a')), modes), "a");
}

#[test]
fn enter_can_be_two_characters() {
    let modes = Modes {
        new_line: true,
        ..Modes::default()
    };

    assert_eq!(encoded(Key::new(KeyName::Enter), modes), "\r\n");
}

#[test]
fn a_release_is_nothing_without_kittys_protocol() {
    assert_eq!(old(up(typed('a', Held::default()))), "");
    assert_eq!(old(repeated(typed('a', Held::default()))), "a");
}

#[test]
fn distinct_keys_only_change_what_was_unclear() {
    let none = Held::default();
    assert_eq!(kitty(1, typed('a', none)), "a");
    assert_eq!(kitty(1, typed('A', SHIFT)), "A");
    assert_eq!(kitty(1, typed('c', CTRL)), "\x1b[99;5u");
    assert_eq!(kitty(1, typed('C', CTRL.with(SHIFT))), "\x1b[99;6u");
    assert_eq!(kitty(1, typed('a', ALT)), "\x1b[97;3u");
    assert_eq!(kitty(1, typed('a', Held::SUPER)), "\x1b[97;9u");
    assert_eq!(kitty(1, key(KeyName::Escape, none)), "\x1b[27u");
    assert_eq!(kitty(1, key(KeyName::Enter, none)), "\r");
    assert_eq!(kitty(1, key(KeyName::Enter, SHIFT)), "\x1b[13;2u");
    assert_eq!(kitty(1, key(KeyName::Tab, SHIFT)), "\x1b[9;2u");
    assert_eq!(kitty(1, key(KeyName::Backspace, CTRL)), "\x1b[127;5u");
    assert_eq!(kitty(1, key(KeyName::Up, none)), "\x1b[A");
    assert_eq!(kitty(1, key(KeyName::Up, ALT)), "\x1b[1;3A");
    assert_eq!(kitty(1, key(KeyName::Function(1), none)), "\x1b[P");
    assert_eq!(kitty(1, key(KeyName::Function(3), none)), "\x1b[13~");
    assert_eq!(kitty(1, key(KeyName::Function(3), CTRL)), "\x1b[13;5~");
    assert_eq!(kitty(1, key(KeyName::Function(13), none)), "\x1b[57376u");
    assert_eq!(kitty(1, key(KeyName::Delete, none)), "\x1b[3~");
}

#[test]
fn releases_and_repeats_come_only_if_asked_for() {
    let a = typed('a', Held::default());
    let arrow = Key::new(KeyName::Up);
    let enter = Key::new(KeyName::Enter);

    assert_eq!(kitty(1, up(arrow)), "");
    assert_eq!(kitty(1, repeated(arrow)), "\x1b[A");
    assert_eq!(kitty(3, up(arrow)), "\x1b[1;1:3A");
    assert_eq!(kitty(3, repeated(arrow)), "\x1b[1;1:2A");
    assert_eq!(kitty(2, arrow), "\x1bOA");
    assert_eq!(kitty(2, repeated(arrow)), "\x1b[1;1:2A");
    assert_eq!(kitty(3, up(Key::new(KeyName::Delete))), "\x1b[3;1:3~");
    assert_eq!(kitty(3, a), "a");
    assert_eq!(kitty(3, repeated(a)), "a");
    assert_eq!(kitty(3, up(a)), "\x1b[97;1:3u");
    assert_eq!(kitty(3, up(enter)), "");
    assert_eq!(kitty(11, up(enter)), "\x1b[13;1:3u");
}

#[test]
fn without_distinct_keys_the_old_forms_stay() {
    assert_eq!(kitty(4, typed('c', CTRL)), "\x03");
    assert_eq!(kitty(4, key(KeyName::Enter, SHIFT)), "\r");
    assert_eq!(kitty(4, Key::new(KeyName::Escape)), "\x1b");
}

#[test]
fn all_keys_can_come_as_numbers_with_their_text() {
    let none = Held::default();
    assert_eq!(kitty(9, typed('a', none)), "\x1b[97u");
    assert_eq!(kitty(9, typed('A', SHIFT)), "\x1b[97;2u");
    assert_eq!(kitty(13, typed('A', SHIFT)), "\x1b[97:65;2u");
    assert_eq!(kitty(9, key(KeyName::Enter, none)), "\x1b[13u");
    assert_eq!(kitty(25, typed('a', none)), "\x1b[97;;97u");
    assert_eq!(kitty(29, typed('A', SHIFT)), "\x1b[97:65;2;65u");
    assert_eq!(kitty(25, typed('a', CTRL)), "\x1b[97;5u");
    assert_eq!(kitty(27, up(typed('a', none))), "\x1b[97;1:3u");
    assert_eq!(kitty(9, on_keypad(KeyName::Character('5'))), "\x1b[57404u");
    assert_eq!(kitty(9, on_keypad(KeyName::Enter)), "\x1b[57414u");
    for (sign, number) in ['.', '/', '*', '-', '+'].into_iter().zip(57_409..) {
        let key = on_keypad(KeyName::Character(sign));
        assert_eq!(kitty(9, key), format!("\x1b[{number}u"));
    }
    assert_eq!(kitty(9, on_keypad(KeyName::Character('='))), "\x1b[57415u");
}

#[test]
fn events_become_keys() {
    let event = |code, modifiers| Key::from_event(KeyEvent::new(code, modifiers), false);

    let expected = Some(typed('C', CTRL.with(SHIFT)));
    let modifiers = KeyModifiers::CONTROL | KeyModifiers::SHIFT;
    assert_eq!(event(KeyCode::Char('C'), modifiers), expected);
    let back = event(KeyCode::BackTab, KeyModifiers::NONE);
    assert_eq!(back, Some(key(KeyName::Tab, SHIFT)));
    assert_eq!(event(KeyCode::CapsLock, KeyModifiers::NONE), None);
    assert_eq!(event(KeyCode::F(25), KeyModifiers::NONE), None);
    let released = KeyEvent {
        kind: KeyEventKind::Release,
        state: KeyEventState::KEYPAD,
        ..KeyEvent::from(KeyCode::Enter)
    };
    assert_eq!(
        Key::from_event(released, true),
        Some(up(on_keypad(KeyName::Enter)))
    );
}

#[test]
fn every_named_key_is_known() {
    let codes = [
        KeyCode::Enter,
        KeyCode::Tab,
        KeyCode::Backspace,
        KeyCode::Esc,
        KeyCode::Insert,
        KeyCode::Delete,
        KeyCode::Left,
        KeyCode::Right,
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::Home,
        KeyCode::End,
        KeyCode::PageUp,
        KeyCode::PageDown,
        KeyCode::F(24),
    ];
    let bytes = codes.map(|code| {
        let key = Key::from_event(KeyEvent::from(code), false).expect("a key");
        old(key)
    });
    for (index, one) in bytes.iter().enumerate() {
        assert!(!one.is_empty() && !bytes[..index].contains(one), "{one:?}");
    }
}

#[test]
fn alt_gr_types_a_sign_unless_the_terminal_is_exact() {
    let both = KeyModifiers::CONTROL | KeyModifiers::ALT;
    let event = |c, is_exact| Key::from_event(KeyEvent::new(KeyCode::Char(c), both), is_exact);

    for sign in [']', '@', '€', '²', 'µ', 'ą', 'é'] {
        assert_eq!(event(sign, false), Some(typed(sign, Held::default())));
        assert_eq!(event(sign, true), Some(typed(sign, CTRL.with(ALT))));
    }
    for letter in ['q', '7', ' '] {
        assert_eq!(event(letter, false), Some(typed(letter, CTRL.with(ALT))));
    }
}

#[test]
fn keys_that_the_old_form_does_not_know_are_not_sent() {
    let event = |modifiers| {
        let event = KeyEvent::new(KeyCode::Char('a'), modifiers);
        Key::from_event(event, true).expect("a key")
    };
    for (modifiers, number) in [
        (KeyModifiers::SUPER, 9),
        (KeyModifiers::HYPER, 17),
        (KeyModifiers::META, 33),
    ] {
        assert_eq!(old(event(modifiers)), "");
        assert_eq!(old(event(modifiers | KeyModifiers::CONTROL)), "");
        assert_eq!(kitty(1, event(modifiers)), format!("\x1b[97;{number}u"));
    }
    assert_eq!(old(key(KeyName::Up, Held::SUPER)), "");
}

#[test]
fn with_num_lock_the_number_block_types_digits() {
    let modes = Modes {
        application_keypad: true,
        ..Modes::default()
    };
    let event = KeyEvent {
        state: KeyEventState::KEYPAD | KeyEventState::NUM_LOCK,
        ..KeyEvent::from(KeyCode::Char('7'))
    };

    let key = Key::from_event(event, true).expect("a key");

    assert_eq!(encoded(key, modes), "7");
    assert_eq!(encoded(on_keypad(KeyName::Character('7')), modes), "\x1bOw");
}

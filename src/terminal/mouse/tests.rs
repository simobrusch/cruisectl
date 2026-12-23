use super::*;

const SCREEN: Size = Size {
    columns: 80,
    rows: 24,
};
const LARGE: Size = Size {
    columns: u16::MAX,
    rows: u16::MAX,
};

fn input(action: MouseAction) -> MouseInput {
    MouseInput {
        action,
        column: 4,
        row: 2,
        held: Held::default(),
    }
}

fn modes(mouse: MouseEvents, mouse_format: MouseFormat) -> Modes {
    Modes {
        mouse,
        mouse_format,
        ..Modes::default()
    }
}

fn digits(action: MouseAction) -> Option<String> {
    let modes = modes(MouseEvents::All, MouseFormat::Digits);
    encode_mouse(input(action), modes, SCREEN).map(|bytes| String::from_utf8(bytes).expect("text"))
}

#[test]
fn every_action_has_its_number() {
    use MouseAction::*;
    let expected = [
        (Press(Button::Left), "\x1b[<0;5;3M"),
        (Press(Button::Middle), "\x1b[<1;5;3M"),
        (Release(Button::Right), "\x1b[<2;5;3m"),
        (Drag(Button::Left), "\x1b[<32;5;3M"),
        (Move, "\x1b[<35;5;3M"),
        (WheelUp, "\x1b[<64;5;3M"),
        (WheelDown, "\x1b[<65;5;3M"),
        (WheelLeft, "\x1b[<66;5;3M"),
        (WheelRight, "\x1b[<67;5;3M"),
    ];
    for (action, bytes) in expected {
        assert_eq!(digits(action).as_deref(), Some(bytes), "{action:?}");
    }
}

#[test]
fn keys_held_down_are_added() {
    let held = Held::SHIFT.with(Held::ALT).with(Held::CTRL);
    let click = MouseInput {
        held,
        ..input(MouseAction::Press(Button::Left))
    };

    let bytes = encode_mouse(
        click,
        modes(MouseEvents::Clicks, MouseFormat::Digits),
        SCREEN,
    );

    assert_eq!(bytes.as_deref(), Some(&b"\x1b[<28;5;3M"[..]));
}

#[test]
fn a_program_only_gets_what_it_asked_for() {
    let actions = [
        MouseAction::Press(Button::Left),
        MouseAction::Drag(Button::Left),
        MouseAction::Move,
    ];
    let expected = [
        (MouseEvents::None, [false, false, false]),
        (MouseEvents::Clicks, [true, false, false]),
        (MouseEvents::ClicksAndDrags, [true, true, false]),
        (MouseEvents::All, [true, true, true]),
    ];
    for (events, told) in expected {
        let modes = modes(events, MouseFormat::Digits);
        let is_told = |action| encode_mouse(input(action), modes, SCREEN).is_some();
        assert_eq!(actions.map(is_told), told, "{events:?}");
    }
}

#[test]
fn the_old_forms_end_where_their_numbers_do() {
    let click = |column, format| {
        let click = MouseInput {
            column,
            ..input(MouseAction::Press(Button::Left))
        };
        encode_mouse(click, modes(MouseEvents::Clicks, format), LARGE)
    };

    let bytes = |column| click(column, MouseFormat::Bytes);
    assert_eq!(bytes(4).as_deref(), Some(&b"\x1b[M %#"[..]));
    assert_eq!(bytes(222).as_deref(), Some(&b"\x1b[M \xff#"[..]));
    assert_eq!(bytes(223), None);
    let characters = |column| click(column, MouseFormat::Characters);
    assert_eq!(
        characters(223).as_deref(),
        Some("\x1b[M \u{100}#".as_bytes())
    );
    assert_eq!(
        characters(2_014).as_deref(),
        Some("\x1b[M \u{7ff}#".as_bytes())
    );
    assert_eq!(characters(2_015), None);
    assert_eq!(characters(u16::MAX), None);
}

#[test]
fn the_old_forms_do_not_name_the_released_button() {
    let release = input(MouseAction::Release(Button::Right));

    let bytes = encode_mouse(
        release,
        modes(MouseEvents::Clicks, MouseFormat::Bytes),
        SCREEN,
    );

    assert_eq!(bytes.as_deref(), Some(&b"\x1b[M#%#"[..]));
}

#[test]
fn the_wheel_moves_through_a_pager_with_arrow_keys() {
    let pager = Modes {
        alternate_screen: true,
        wheel_as_arrows: true,
        application_cursor: true,
        ..Modes::default()
    };
    let wheel = |action, modes| encode_mouse(input(action), modes, SCREEN);

    let up = wheel(MouseAction::WheelUp, pager);
    assert_eq!(up.as_deref(), Some(&b"\x1bOA\x1bOA\x1bOA"[..]));
    let down = wheel(MouseAction::WheelDown, pager);
    assert_eq!(down.as_deref(), Some(&b"\x1bOB\x1bOB\x1bOB"[..]));
    let shell = Modes {
        alternate_screen: false,
        ..pager
    };
    assert_eq!(wheel(MouseAction::WheelUp, shell), None);
    let off = Modes {
        wheel_as_arrows: false,
        ..pager
    };
    assert_eq!(wheel(MouseAction::WheelUp, off), None);
    assert_eq!(wheel(MouseAction::Press(Button::Left), pager), None);
}

#[test]
fn a_place_outside_is_brought_to_the_edge() {
    let far = |action| MouseInput {
        column: u16::MAX,
        row: 24,
        ..input(action)
    };
    let modes = modes(MouseEvents::All, MouseFormat::Digits);

    let bytes = encode_mouse(far(MouseAction::Drag(Button::Left)), modes, SCREEN);
    assert_eq!(bytes.as_deref(), Some(&b"\x1b[<32;80;24M"[..]));
}

#[test]
fn a_release_is_told_even_where_a_click_has_no_form() {
    let release = MouseInput {
        column: 500,
        row: 300,
        ..input(MouseAction::Release(Button::Left))
    };

    let bytes = encode_mouse(
        release,
        modes(MouseEvents::Clicks, MouseFormat::Bytes),
        LARGE,
    );

    assert_eq!(bytes.as_deref(), Some(&b"\x1b[M#\xff\xff"[..]));
}

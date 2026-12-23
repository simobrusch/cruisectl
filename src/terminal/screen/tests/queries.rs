//! What a program gets to hear when it asks, and what never.

use super::*;
use base64::Engine;

use crate::terminal::filter::BASE64;
use crate::terminal::{Blocked, MAX_PASTE, Status};

fn colors() -> Colors {
    Colors {
        foreground: Some(Rgb(1, 2, 3)),
        background: Some(Rgb(4, 5, 6)),
        cursor: None,
        indexed: [(1, Rgb(255, 0, 16))].into(),
    }
}

/// All that a screen of 40x4 answers.
fn answer(output: &str) -> String {
    let mut screen = screen(40, 4);
    screen.set_colors(colors());
    match &screen.feed(output.as_bytes())[..] {
        [] => String::new(),
        [Effect::Answer(bytes)] => String::from_utf8(bytes.clone()).expect("text"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn questions_about_the_terminal_are_answered() {
    let version = env!("CARGO_PKG_VERSION");
    let expected = [
        ("\x1b[c", "\x1b[?6c"),
        ("\x1b[>c", "\x1b[>0;2600;1c"),
        ("\x1b[5n", "\x1b[0n"),
        ("\r\nab\x1b[6n", "\x1b[2;3R"),
        ("\x1b[18t", "\x1b[8;4;40t"),
        ("\x1b[?2004$p", "\x1b[?2004;2$y"),
        ("\x1b[?2026$p", "\x1b[?2026;2$y"),
        (
            "\x1b[?2026h\x1b[5n\x1b[?2026$p\x1b[?2026l\x1b[?2026$p",
            "\x1b[0n\x1b[?2026;1$y\x1b[?2026;2$y",
        ),
        ("\x1b[?7777$p", "\x1b[?7777;0$y"),
        ("\x1b[4$p", "\x1b[4;2$y"),
        ("\x1b[?u", "\x1b[?0u"),
        ("\x1b[>5u\x1b[?u", "\x1b[?5u"),
        ("\x1b[>q", &format!("\x1bP>|cruisectl {version}\x1b\\")),
        (
            "\x1b]7501;?\x1b\\",
            "\x1b]7501;?:states=idle,working,done,blocked,error\
             :kinds=permission,question,auth\x1b\\",
        ),
    ];
    for (question, reply) in expected {
        assert_eq!(answer(question), reply, "{question:?}");
    }
}

#[test]
fn colors_are_those_of_the_user_or_of_the_program() {
    let foreground = "\x1b]10;rgb:0101/0202/0303\x07";
    assert_eq!(answer("\x1b]10;?\x07"), foreground);
    assert_eq!(
        answer("\x1b]11;?\x1b\\"),
        "\x1b]11;rgb:0404/0505/0606\x1b\\"
    );
    assert_eq!(answer("\x1b]4;1;?\x07"), "\x1b]4;1;rgb:ffff/0000/1010\x07");
    assert_eq!(
        answer("\x1b]11;#ffffff\x07\x1b]11;?\x07\x1b]11;#000000\x07"),
        "\x1b]11;rgb:ffff/ffff/ffff\x07"
    );
}

#[test]
fn answers_come_in_the_order_of_the_questions() {
    let all = answer("\x1b]10;?\x07\x1b[>q\x1b[?u\x1b[c");

    let places = ["\x1b]10;", "\x1bP>|", "\x1b[?0u", "\x1b[?6c"].map(|part| all.find(part));
    assert!(places.is_sorted() && places[0].is_some(), "{all:?}");
}

#[test]
fn text_of_the_program_is_never_an_answer() {
    let silent = [
        "\x1b]2;reboot\x07\x1b[21t",
        "\x1b]2;reboot\x07\x1b[20t",
        "\x1b]1;reboot\x07\x1b]2;?\x07",
        "\x1b]52;c;cmVib290\x07\x1b]52;c;?\x07",
        "\x1b]50;?\x07\x1bP$qm\x1b\\\x1bP+q544e\x1b\\",
        "\x1b]12;?\x07\x1b]4;2;?\x07",
        "\x1b[14t\x1b[16t\x1b[?996n\x1b[=c\x1b[?4m\x05",
        "\x1b]99;p=?;\x07\x1b_Ga=q,i=1;AAAA\x1b\\",
        "\x1b]7501;state=idle\x07",
        "\x1b[?1u\x1b[?0u",
    ];
    for output in silent {
        let effects = after("").feed(output.as_bytes());
        let answers = |effect: &Effect| matches!(effect, Effect::Answer(_));
        assert!(!effects.iter().any(answers), "{output:?}: {effects:?}");
    }
}

#[test]
fn everything_else_becomes_an_effect() {
    let effects = |output: &str| after("").feed(output.as_bytes());

    assert_eq!(effects("\x07\x07"), [Effect::Bell]);
    assert_eq!(
        effects("\x1b]9;Done\x07"),
        [Effect::Attention("Done".into())]
    );
    let copy = Effect::CopyRequest("reboot".into());
    assert_eq!(effects("\x1b]52;c;cmVib290\x07"), [copy]);
    let report = |status| {
        Effect::Report(Report {
            id: String::new(),
            status,
            message: String::new(),
        })
    };
    let blocked = report(Status::Blocked(Blocked::Permission));
    assert_eq!(
        effects("\x1b]7501;state=blocked:kind=permission\x1b\\"),
        [blocked]
    );
    assert_eq!(effects("\x1bc"), [report(Status::Clear)]);
}

#[test]
fn an_update_that_stays_open_is_told_until_it_ends() {
    let mut screen = after("\x1b[?2026h");
    let told = |number| {
        [Effect::Answer(
            format!("\x1b[?2026;{number}$y").into_bytes(),
        )]
    };

    assert_eq!(screen.feed(b"\x1b[?2026$p"), told(1));
    screen.end_update();
    assert_eq!(screen.feed(b"\x1b[?2026$p"), told(2));
}

#[test]
fn a_text_for_the_clipboard_may_be_as_long_as_a_pasted_one() {
    let effects = |length: usize| {
        let text = BASE64.encode("x".repeat(length));
        after("").feed(format!("\x1b]52;c;{text}\x07").as_bytes())
    };

    let longest = Effect::CopyRequest("x".repeat(MAX_PASTE));
    assert_eq!(effects(MAX_PASTE), [longest]);
    assert_eq!(effects(MAX_PASTE + 1), [Effect::CopyTooLong]);
    assert_eq!(effects(3 * MAX_PASTE), [Effect::CopyTooLong]);
}

#[test]
fn a_prompt_clears_the_status_of_what_ran_before() {
    let mut screen = after("\x1b]7501;state=working:id=a\x07");
    let clear = [Effect::Report(Report::clear_all())];

    assert_eq!(screen.feed(b"\x1b]133;C\x07\x1b]133;B\x07"), []);
    assert_eq!(screen.feed(b"\x1b]133;D;0\x07\x1b]133;A;cl=m\x07"), clear);
    assert_eq!(screen.feed(b"\x1b]133;A\x07"), []);
    screen.feed(b"\x1b]7501;state=error\x07\x1b]7501;state=clear:id=b\x07");
    assert_eq!(screen.feed(b"\x1b]133;A\x07"), clear);
}

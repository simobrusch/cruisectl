use super::*;
use crate::terminal::keyboard::SetHow;
use crate::terminal::report::{Blocked, Status};

const SIZE: Size = Size {
    columns: 80,
    rows: 24,
};

/// What the emulator gets as one text, and the orders between.
#[derive(Debug, Default, PartialEq)]
struct Passed {
    safe: Vec<u8>,
    longest: usize,
    orders: Vec<Order>,
}

impl Passed {
    fn text(&self) -> &str {
        std::str::from_utf8(&self.safe).expect("only whole characters")
    }
}

fn pass_in(inputs: &[&[u8]]) -> Passed {
    let mut filter = Filter::new(SIZE);
    let mut passed = Passed::default();
    for input in inputs {
        filter.feed(input, &mut |piece| match piece {
            Piece::Safe(bytes) => {
                passed.safe.extend_from_slice(bytes);
                passed.longest = passed.longest.max(bytes.len());
            }
            Piece::Accent(accent) => {
                let mut bytes = [0; 4];
                passed
                    .safe
                    .extend_from_slice(accent.encode_utf8(&mut bytes).as_bytes());
            }
            Piece::Order(Order::Repeat { count, .. }) => {
                passed.safe.extend(format!("\x1b[{count}b").bytes());
            }
            Piece::Order(order) => passed.orders.push(order),
        });
    }
    passed
}

fn pass(input: impl AsRef<[u8]>) -> Passed {
    pass_in(&[input.as_ref()])
}

fn assert_same(input: &str) {
    assert_eq!(pass(input).text(), input);
}

fn assert_nothing(input: impl AsRef<[u8]>) {
    assert_eq!(pass(input), Passed::default());
}

#[test]
fn text_and_known_sequences_stay_as_they_are() {
    assert_same("Hello, wörld 世界 e\u{301}\r\n\t\x08\x07");
    assert_same("\x1b[1;38:2::1:2:3mred\x1b[m\x1b[2J\x1b[H\x1b[?25l\x1b[?1049h");
    assert_same("\x1b7\x1b8\x1b(0qqq\x1b(B\x1bM\x1b=\x1b>\x1b[2 q\x1b[!p");
}

#[test]
fn an_unfinished_text_is_not_kept_beyond_its_limit() {
    let mut filter = Filter::new(SIZE);
    let mut passed = 0;
    filter.feed(b"\x1b]0;", &mut |_| passed += 1);
    for _ in 0..1_000 {
        filter.feed(&[b'x'; 1_000], &mut |_| passed += 1);
    }

    assert_eq!(passed, 0);
    assert!(filter.sequence.capacity() <= 2 * MAX_TEXT);
}

#[test]
fn a_text_that_is_too_long_is_ignored_up_to_its_end() {
    let long = "x".repeat(MAX_TEXT);

    assert_eq!(pass(format!("\x1b]0;{long}\x07after")).text(), "after");
    assert_eq!(pass(format!("\x1b]0;{long}\x1b\\after")).text(), "after");
    assert_eq!(pass(format!("\x1b_{long}\x1b\\after")).text(), "after");
}

#[test]
fn a_command_has_a_limit_too() {
    let numbers = "1;".repeat(MAX_COMMAND);

    assert_eq!(pass(format!("\x1b[{numbers}mafter")).text(), "after");
}

#[test]
fn a_title_is_cut_to_one_kibibyte_without_cutting_a_character() {
    let passed = pass(format!("\x1b]0;{}\x07", "ä".repeat(3_000)));

    assert_eq!(passed.text(), format!("\x1b]2;{}\x07", "ä".repeat(512)));
}

#[test]
fn signs_that_turn_or_hide_text_are_removed() {
    assert_eq!(pass("a\u{202e}b\u{200b}c\u{e0100}").text(), "abc");
    assert_eq!(pass("\x1b]2;a\u{202e}b\x07").text(), "\x1b]2;ab\x07");
}

#[test]
fn only_links_to_the_web_are_links() {
    let link = |address: &str| pass(format!("\x1b]8;id=1;{address}\x1b\\")).orders;
    let is_link = |address: &str| link(address) == [Order::Link(Some(address.to_owned()))];

    assert!(is_link("https://example.com/a;b"));
    assert!(is_link("http://example.com/"));
    for address in [
        "",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "https:example",
        "x",
    ] {
        assert_eq!(link(address), [Order::Link(None)], "{address}");
    }
    assert_eq!(link("https://example.com/\u{202e}a"), [Order::Link(None)]);
    assert_eq!(link("https://example.com/a b"), [Order::Link(None)]);
}

#[test]
fn a_link_has_at_most_two_kibibytes() {
    let link = |length: usize| {
        let address = format!("https://x.example/{}", "x".repeat(length - 18));
        pass(format!("\x1b]8;;{address}\x07")).orders
    };

    assert!(matches!(&link(2_048)[..], [Order::Link(Some(_))]));
    assert_eq!(link(2_049), [Order::Link(None)]);
}

#[test]
fn a_repeat_is_at_most_one_line() {
    assert_eq!(pass("x\x1b[65535b").text(), "x\x1b[80b");
    assert_eq!(pass("x\x1b[99999999999b").text(), "x\x1b[80b");
    assert_eq!(pass("x\x1b[b\x1b[3b").text(), "x\x1b[1b\x1b[3b");
}

#[test]
fn an_accent_is_never_repeated() {
    assert_eq!(pass("e\u{301}\x1b[100b").text(), "e\u{301}");
    assert_eq!(pass("\x1b[100b").text(), "");
}

#[test]
fn jumps_over_tabs_are_at_most_one_line() {
    assert_eq!(pass("\x1b[65535I\x1b[65535Z").text(), "\x1b[80I\x1b[80Z");
}

#[test]
fn the_emulator_never_gets_more_than_four_kibibytes_at_once() {
    let text = pass("x".repeat(100_000));
    let colors = pass("\x1b[38;2;1;2;3mword ".repeat(5_000));

    assert_eq!(text.safe.len(), 100_000);
    assert!(text.longest <= MAX_PIECE && colors.longest <= MAX_PIECE);
}

#[test]
fn a_split_changes_nothing() {
    let input = "wörld 世界\u{301} 👩\u{200d}👧\x1b[1;31mred\x1b[?25;2026;1h\x1b]2;tïtle\x1b\\\
        \x1b]8;;https://example.com\x07link\x1b]8;;\x07\x1bPq#0\x1b\\end\x1b[5b"
        .as_bytes();
    let whole = pass(input);

    for size in 1..input.len() {
        let parts: Vec<_> = input.chunks(size).collect();
        let passed = pass_in(&parts);
        assert_eq!(passed.text(), whole.text(), "pieces of {size}");
        assert_eq!(passed.orders, whole.orders, "pieces of {size}");
    }
}

#[test]
fn broken_characters_become_replacements() {
    assert_eq!(pass(b"a\xffb").text(), "a\u{fffd}b");
    assert_eq!(pass(b"a\xe4\xb8b").text(), "a\u{fffd}b");
    assert_eq!(pass(b"a\xe4\xb8\x1b[mb").text(), "a\u{fffd}\x1b[mb");
    assert_eq!(pass(b"\xe4\xc3\xa4").text(), "\u{fffd}ä");
    assert_eq!(pass(b"\xf0\x90\xe4\xb8\x96").text(), "\u{fffd}世");
}

#[test]
fn old_control_characters_are_nothing() {
    assert_eq!(pass(b"a\x9b31mb\x00\x05\x7f").text(), "a31mb");
    assert_eq!(pass("a\u{9b}31mb").text(), "a31mb");
}

#[test]
fn control_characters_inside_a_sequence_come_first() {
    assert_eq!(pass("\x1b[3\n1m\x1b\r7").text(), "\n\x1b[31m\r\x1b7");
}

#[test]
fn a_cancelled_sequence_does_nothing() {
    assert_eq!(pass("\x1b[3\x18a\x1b]2;title\x1ab").text(), "ab");
    assert_eq!(pass("\x1b[3\x1b[1m").text(), "\x1b[1m");
}

#[test]
fn commands_in_the_wrong_order_are_dropped() {
    assert_nothing("\x1b[1$2p\x1b[1?2h\x1b[ 1q");
}

#[test]
fn unknown_texts_and_sequences_are_dropped() {
    assert_nothing("\x1bPq#0;2;0;0;0\x07\x1b\\");
    assert_nothing("\x1b_Gf=24;AAAA\x1b\\\x1b^private\x1b\\\x1bXstart\x1b\\");
    assert_nothing("\x1b]7;file:///home\x07\x1b]133;C\x07\x1b]1;icon\x07\x1b]\x07\x1b%G\x1b#8");
    assert_nothing(b"\x1b]2;\xff\x07");
}

#[test]
fn questions_for_title_and_clipboard_are_not_passed_on() {
    assert_nothing("\x1b]52;c;?\x07\x1bP+q544e\x1b\\\x1bP$qm\x1b\\");
    // The emulator ignores a question for the title.
    assert_same("\x1b[21t");
}

#[test]
fn an_update_is_found_among_other_modes() {
    let passed = pass("\x1b[?25;2026l\x1b[?2026h");

    assert_eq!(passed.text(), "\x1b[?25l");
    assert_eq!(passed.orders, [Order::Update(false), Order::Update(true)]);
}

#[test]
fn orders_for_the_keyboard_are_ours() {
    use KeyboardOrder::*;
    let passed = pass("\x1b[>1u\x1b[>u\x1b[<u\x1b[<3u\x1b[=5;2u\x1b[=2;3u\x1b[=255u\x1b[?u\x1b[u");

    let expected = [
        Push(1),
        Push(0),
        Pop(1),
        Pop(3),
        Set(5, SetHow::Add),
        Set(2, SetHow::Remove),
        Set(31, SetHow::Replace),
        Tell,
    ];
    assert_eq!(passed.orders, expected.map(Order::Keyboard));
    assert_eq!(passed.text(), "\x1b[u");
}

#[test]
fn reset_version_and_status_are_ours() {
    let passed = pass("\x1bc\x1b[>q\x1b[>0q\x1b]7501;?\x1b\\\x1b]7501;state=blocked:kind=auth\x07");

    let report = Report {
        id: String::new(),
        status: Status::Blocked(Blocked::Login),
        message: String::new(),
    };
    let expected = [
        Order::Reset,
        Order::TellVersion,
        Order::TellVersion,
        Order::TellStatusSupport,
        Order::Report(report),
    ];
    assert_eq!(passed.orders, expected);
    assert_eq!(passed.text(), "");
}

#[test]
fn what_cleaning_removes_is_never_passed_on() {
    for c in '\u{80}'..=char::MAX {
        // The others only stay in some places, which is checked in the cells.
        if !can_stay(c) {
            assert_eq!(pass(format!("a{c}b")).text(), "ab", "{c:?}");
        }
    }
}

#[test]
fn a_long_text_for_the_clipboard_takes_no_memory_afterwards() {
    let mut filter = Filter::new(SIZE);
    let mut most = 0;
    filter.feed(b"\x1b]52;c;", &mut |_| {});
    for _ in 0..3_000 {
        filter.feed(&[b'x'; 1_000], &mut |_| {});
        most = most.max(filter.sequence.len());
    }
    assert_eq!(most, MAX_COPY);

    filter.feed(b"\x07\x1b]0;", &mut |_| {});

    assert!(filter.sequence.capacity() <= MAX_TEXT);
}

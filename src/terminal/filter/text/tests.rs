use super::*;

fn order(text: &str) -> Option<Order> {
    match read(text.as_bytes(), &mut String::new()) {
        Some(Meaning::Order(order)) => Some(order),
        Some(Meaning::Safe(text)) => panic!("{text} was passed on"),
        None => None,
    }
}

fn notice(text: &str) -> Option<String> {
    match order(text)? {
        Order::Attention(text) => Some(text),
        other => panic!("{other:?}"),
    }
}

fn copy(text: &str) -> Option<String> {
    match order(text)? {
        Order::Copy(Copied::Text(text)) => Some(text),
        other => panic!("{other:?}"),
    }
}

#[test]
fn colors_are_passed_on_only_as_numbers() {
    let mut none = String::new();
    for text in ["4;1;rgb:ff/00/00", "10;?", "11;#ffffff", "104", "112"] {
        let expected = Some(Meaning::Safe(text.to_owned()));
        assert_eq!(read(text.as_bytes(), &mut none), expected);
    }
    assert_eq!(read(b"4;1;$(reboot)", &mut none), None);
    assert_eq!(read(&b"4;1;".repeat(300), &mut none), None);
}

#[test]
fn all_three_kinds_of_notification_ask_for_attention() {
    assert_eq!(
        notice("9;12 tests; all passed").as_deref(),
        Some("12 tests; all passed")
    );
    assert_eq!(notice("9;Tests passed").as_deref(), Some("Tests passed"));
    assert_eq!(
        notice("777;notify;Build;All; good").as_deref(),
        Some("Build: All; good")
    );
    assert_eq!(notice("99;i=1;Hello").as_deref(), Some("Hello"));
    assert_eq!(notice("99;e=1;SGVsbG8=").as_deref(), Some("Hello"));
}

#[test]
fn progress_and_empty_notifications_are_none() {
    for text in [
        "9;4;1;50",
        "9;1;100",
        "9;9;C:\\",
        "9;4",
        "9;",
        "777;other;a;b",
        "777",
        "99;;",
        "99;x",
    ] {
        assert_eq!(notice(text), None, "{text}");
    }
    for part in ["?", "close", "icon", "buttons", "alive"] {
        assert_eq!(notice(&format!("99;p={part};text")), None, "{part}");
    }
    assert_eq!(notice("99;e=1;%"), None);
}

#[test]
fn a_notification_in_parts_is_put_together() {
    let mut kept = String::new();

    assert_eq!(read(b"99;i=1:d=0;Build", &mut kept), None);
    assert_eq!(read(b"99;i=1:d=0; 7", &mut kept), None);
    let whole = read(b"99;i=1:p=body;failed", &mut kept);

    let expected = Order::Attention("Build 7: failed".to_owned());
    assert_eq!(whole, Some(Meaning::Order(expected)));
    assert_eq!(kept, "");
}

#[test]
fn a_notification_stays_short_and_clean() {
    let mut kept = String::new();
    for _ in 0..100 {
        read(
            format!("99;d=0;{}", "ä".repeat(3_000)).as_bytes(),
            &mut kept,
        );
    }

    assert!(kept.len() <= MAX_TITLE);
    assert_eq!(
        notice(&format!("9;{}", "x".repeat(5_000))).map(|text| text.len()),
        Some(1024)
    );
    assert_eq!(notice("9;a\u{202e}b").as_deref(), Some("ab"));
    assert_eq!(notice("99;e=1;YRtbMm1i").as_deref(), Some("a[2mb"));
}

#[test]
fn a_program_may_offer_a_text_for_the_clipboard() {
    assert_eq!(copy("52;c;SGVsbG8=").as_deref(), Some("Hello"));
    assert_eq!(copy("52;;SGVsbG8").as_deref(), Some("Hello"));
    // `a`, a tab, `b`, a line break, `c` and an escape
    assert_eq!(copy("52;c;YQliCmMb").as_deref(), Some("a\tb\nc"));
    for text in ["52;c;?", "52;c;", "52;c;!", "52;c", "52;c;/w=="] {
        assert_eq!(copy(text), None, "{text}");
    }
}

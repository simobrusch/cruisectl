use super::*;
use crate::domain::LineKind;

fn texts(raw: &str) -> Vec<String> {
    log_lines(raw.as_bytes())
        .into_iter()
        .map(|line| line.text)
        .collect()
}

#[test]
fn time_kind_and_text_are_taken_apart() {
    let raw = "\u{feff}2026-12-22T19:51:43.6841990Z ##[group]Run make\n\
        2026-12-22T19:51:43.6842000Z make\r\n\
        2026-12-22T19:51:43.6842001Z ##[endgroup]\n\
        2026-12-22T19:51:44.0000000Z ##[command]/usr/bin/git version\n\
        2026-12-22T19:51:44.0000000Z ##[debug]a\n\
        2026-12-22T19:51:44.0000000Z ##[notice]b\n\
        2026-12-22T19:51:44.0000000Z ##[warning]c\n\
        2026-12-22T19:51:44.0000000Z ##[error]d\n\
        2026-12-22T19:51:44.0000000Z ##[start-action display=x;id=y]\n\
        2026-12-22T19:51:44.0000000Z ##[end-action id=y;outcome=failure]\n\
        2026-12-22T19:51:44.0000000Z ##[other]e\n\
        2026-12-22T19:51:44.0000000Z\n\
        no time\n";
    let lines = log_lines(raw.as_bytes());
    let found: Vec<_> = lines.iter().map(|l| (l.kind, l.text.as_str())).collect();
    assert_eq!(
        found,
        [
            (LineKind::Group, "Run make"),
            (LineKind::Plain, "make"),
            (LineKind::GroupEnd, ""),
            (LineKind::Command, "/usr/bin/git version"),
            (LineKind::Debug, "a"),
            (LineKind::Notice, "b"),
            (LineKind::Warning, "c"),
            (LineKind::Error, "d"),
            (LineKind::Action, "start-action display=x;id=y"),
            (LineKind::Action, "end-action id=y;outcome=failure"),
            (LineKind::Plain, "##[other]e"),
            (LineKind::Plain, ""),
            (LineKind::Plain, "no time"),
        ]
    );
    let first = lines[0].at.expect("a time");
    assert_eq!(first.to_string(), "2026-12-22T19:51:43.684199Z");
    assert!(lines[11].at.is_some());
    assert_eq!(lines[12].at, None);
}

#[test]
fn a_time_in_the_text_stays_there() {
    for text in ["2026-99-22T19:51:43.6841990Z x", "2026-12-22 build", "12Z"] {
        let lines = log_lines(text.as_bytes());
        assert_eq!((lines[0].at, lines[0].text.as_str()), (None, text));
    }
    assert_eq!(texts(""), [] as [&str; 0]);
    assert_eq!(texts("a\n\nb"), ["a", "", "b"]);
}

#[test]
fn escape_codes_never_survive() {
    for (raw, text) in [
        ("\u{1b}[31;1merror\u{1b}[0m: x", "error: x"),
        ("\u{1b}[38;5;196mred\u{1b}[K", "red"),
        ("\u{1b}[?25lhidden cursor\u{1b}[?25h", "hidden cursor"),
        ("\u{1b}]0;title\u{7}text", "text"),
        (
            "\u{1b}]8;;https://x.test\u{1b}\\link\u{1b}]8;;\u{1b}\\",
            "link",
        ),
        ("\u{1b}Pq#0\u{1b}\\picture", "picture"),
        ("\u{1b}(Bplain\u{1b}=", "plain"),
        ("\u{9b}31mred\u{9d}0;t\u{9c}", "red"),
        // Broken ones hide nothing that could be text.
        ("\u{1b}]0;no end", "0;no end"),
        ("\u{1b}[31\u{1b}[1mx", "x"),
        ("\u{1b}[12é", "é"),
        ("\u{1b}\u{1b}[1mx\u{1b}", "x"),
        ("\u{1b}é", "é"),
        ("a\u{202e}b\u{200b}c\u{0}d\u{7f}\u{85}e", "abcd e"),
        ("a\tb", "a    b"),
        ("50 %\r100 %\r", "100 %"),
        ("50 %\r \r", "50 %"),
        ("\r", ""),
    ] {
        assert_eq!(texts(raw), [text], "{raw:?}");
    }
    let marked = log_lines(b"2026-12-22T19:51:43.6841990Z \x1b[31m##[error]x");
    assert_eq!(
        (marked[0].kind, marked[0].text.as_str()),
        (LineKind::Error, "x")
    );
    assert_eq!(
        texts("\u{1b}[1m2026-12-22T19:51:43Z x"),
        ["2026-12-22T19:51:43Z x"]
    );
}

#[test]
fn broken_bytes_become_question_marks() {
    assert_eq!(log_lines(b"a\xff\xfeb")[0].text, "a\u{fffd}\u{fffd}b");
}

#[test]
fn a_long_log_keeps_its_end_and_says_so() {
    let raw: String = (1..=MAX_LINES + 7).map(|n| format!("{n}\n")).collect();
    let lines = log_lines(raw.as_bytes());
    assert_eq!(lines.len(), MAX_LINES + 1);
    assert_eq!(lines[0].kind, LineKind::Cut);
    assert_eq!(lines[0].text, "The first 7 lines are left out.");
    assert_eq!(lines[1].text, "8");
    assert_eq!(lines[MAX_LINES].text, (MAX_LINES + 7).to_string());

    let fits = log_lines("x\n".repeat(MAX_LINES).as_bytes());
    assert_eq!(fits.len(), MAX_LINES);
    assert_eq!(fits[0].kind, LineKind::Plain);
}

#[test]
fn a_long_line_is_cut_and_says_so() {
    let fits = "é".repeat(MAX_CHARS);
    assert_eq!(texts(&fits).concat(), fits);
    assert_eq!(texts(&format!("{fits}é")), [format!("{fits}{CUT_MARK}")]);
    // So many codes that no text was reached.
    let codes = format!("{}end", "\u{1b}[31m".repeat(1_000_000));
    assert_eq!(texts(&codes), [CUT_MARK]);
}

#[test]
fn many_codes_take_no_long_time() {
    for code in [
        "\u{1b}]",
        "\u{1b}]\u{7}",
        "\u{1b}]\u{1b}\\",
        "\u{9d}\u{9c}",
        "\u{1b}[m",
    ] {
        let start = std::time::Instant::now();
        let line = code.repeat(60_000 / code.len()) + "\n";
        log_lines(line.repeat(100).as_bytes());
        let took = start.elapsed();
        assert!(took.as_secs() < 10, "{code:?} {took:?}");
    }
}

#[test]
fn a_long_line_with_a_time_in_front_says_that_it_is_cut() {
    let start = "2026-12-22T19:51:43.6841990Z ";
    // Codes that end where the reader stops looking.
    let codes = "\u{1b}[31m".repeat(MAX_BYTES / 5) + "x";
    let raw = format!("{start}{codes}more");
    let text = &log_lines(raw.as_bytes())[0].text;
    assert_eq!(*text, format!("x{CUT_MARK}"));
}

#[test]
fn progress_shows_what_was_written_last() {
    let lines = log_lines(b"2026-12-22T19:51:43Z ##[error]10 %\rerror: disk full\r\n");
    assert_eq!(
        (lines[0].kind, lines[0].text.as_str()),
        (LineKind::Error, "error: disk full")
    );
    let long = "50 %\r".repeat(50_000) + "done";
    assert_eq!(texts(&long), ["done"]);
}

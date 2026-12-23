use super::scalar::{Plain, plain};

#[test]
fn numbers_are_written_like_github_does() {
    for (text, number) in [
        ("3.10", "3.1"),
        ("1.0", "1"),
        ("1.", "1"),
        (".5", "0.5"),
        ("-.5", "-0.5"),
        ("+7", "7"),
        ("010", "10"),
        ("0", "0"),
        ("-0", "-0"),
        ("0x10", "16"),
        ("0xFFFFFFFF", "-1"),
        ("0o17", "15"),
        ("1e3", "1000"),
        ("1E+3", "1000"),
        ("0.30000000000000004", "0.3"),
        ("0.0001", "0.0001"),
        ("0.00001", "1E-05"),
        ("123456789012345", "123456789012345"),
        ("1234567890123456", "1.23456789012346E+15"),
        ("999999999999999.5", "1E+15"),
        ("1e400", "Infinity"),
        ("5e-324", "4.94065645841247E-324"),
        (".inf", "Infinity"),
        ("-.INF", "-Infinity"),
        (".NaN", "NaN"),
    ] {
        assert_eq!(plain(text), Plain::Number(number.into()), "{text}");
    }
}

#[test]
fn other_words_stay_as_they_are() {
    for text in [
        "yes",
        "on",
        "tRUE",
        "nULL",
        "2026-12-22",
        "12:30:45",
        "1_000",
        "1.2.3",
        "0x",
        "0o8",
        "-0x1",
        "1e",
        "e1",
        ".",
        "-",
        "+-1",
        "inf",
        "nan",
        "infinity",
        "1 000",
        "v1",
    ] {
        assert_eq!(plain(text), Plain::Text, "{text}");
    }
    assert_eq!(plain("0x100000000"), Plain::TooLarge);
    assert_eq!(plain("NULL"), Plain::Null);
    assert_eq!(plain("False"), Plain::Yes(false));
}

use super::*;

/// Families, keys, flags, hearts and people, as in real titles.
const EMOJI: [&str; 10] = [
    "👨‍👩‍👧‍👦",
    "❤️",
    "❤️‍🔥",
    "🏳️‍🌈",
    "👩🏽‍💻",
    "🤷‍♀️",
    "🐈‍⬛",
    "1️⃣ #️⃣ *️⃣",
    "☎︎ ☎️",
    "🏃‍♀️‍➡️",
];
/// Persian, Sinhala and Malayalam.
const SPELLING: [&str; 3] = ["می‌خواهم", "ශ්‍රී", "ന്‍"];

#[test]
fn what_looks_like_nothing_goes() {
    // All of `Default_Ignorable_Code_Point` in DerivedCoreProperties.txt.
    let ignorable = [
        '\u{ad}'..='\u{ad}',
        '\u{34f}'..='\u{34f}',
        '\u{61c}'..='\u{61c}',
        '\u{115f}'..='\u{1160}',
        '\u{17b4}'..='\u{17b5}',
        '\u{180b}'..='\u{180f}',
        '\u{200b}'..='\u{200f}',
        '\u{202a}'..='\u{202e}',
        '\u{2060}'..='\u{206f}',
        '\u{3164}'..='\u{3164}',
        '\u{fe00}'..='\u{fe0f}',
        '\u{feff}'..='\u{feff}',
        '\u{ffa0}'..='\u{ffa0}',
        '\u{fff0}'..='\u{fff8}',
        '\u{1bca0}'..='\u{1bca3}',
        '\u{1d173}'..='\u{1d17a}',
        '\u{e0000}'..='\u{e0fff}',
    ];
    for c in ignorable.into_iter().flatten() {
        assert_eq!(clean(&format!("a{c}b")), "ab", "{c:?}");
    }
}

#[test]
fn emoji_and_the_spelling_of_all_languages_stay() {
    for text in EMOJI.iter().chain(&SPELLING) {
        assert_eq!(&clean(text), text);
        assert_eq!(&show_hidden(text), text);
        assert!(text.chars().all(can_stay));
    }
}

#[test]
fn a_joiner_or_a_look_without_use_goes() {
    for (text, expected) in [
        ("👩\u{200d}", "👩"),
        ("👩\u{200d}a", "👩a"),
        ("a\u{200d}👩", "a👩"),
        ("👩\u{200d}\u{200d}👧", "👩\u{200d}👧"),
        ("❤\u{fe0f}\u{fe0f}\u{fe0f}", "❤\u{fe0f}"),
        ("1\u{fe0f}", "1"),
        ("世\u{fe0f}", "世"),
        ("می\u{200c}\u{200c}\u{200c}خ", "می\u{200c}خ"),
        ("\u{fe0f}\u{200d}", ""),
    ] {
        assert_eq!(clean(text), expected, "{text:?}");
    }
}

#[test]
fn hidden_characters_can_be_shown_by_their_number() {
    let shown = show_hidden("a\u{202e}b\u{ad}\u{2028}\u{e0041}\tc\n\u{1b}❤️");

    assert_eq!(shown, "a<U+202E>b<U+00AD><U+2028><U+E0041>\tc\n<U+001B>❤️");
}

#[test]
fn only_what_depends_on_others_can_stay_and_go() {
    for c in [
        'a',
        'é',
        '世',
        '\u{fe0f}',
        '\u{200d}',
        '\u{200c}',
        '\u{e0067}',
    ] {
        assert!(can_stay(c), "{c:?}");
    }
    for c in [
        '\n',
        '\u{1b}',
        '\u{2028}',
        '\u{202e}',
        '\u{115f}',
        '\u{e0100}',
        '\u{fe00}',
    ] {
        assert!(!can_stay(c), "{c:?}");
    }
}

#[test]
fn the_start_is_the_one_of_the_whole_text() {
    let texts = [
        "",
        " \r\n\t",
        "one two",
        "\r\n  a\r\nb\r\r\nc\n\rd  e  ",
        "\u{3000}日本\u{200b}語 e\u{301}\u{202e}x",
        "1\u{fe0f}\u{20e3} ❤\u{fe0f} ❤\u{fe0f}\r\n 👩\u{200d}👧 a\u{200d}b",
        &format!("a{}{} b", FLAGS[0], FLAGS[1]),
    ];
    for text in texts {
        let whole = clean(text);
        let all = whole.trim().chars().count();
        for chars in 0..all + 3 {
            let start = clean_start(text, chars);
            assert!(whole.starts_with(&start), "{start:?} of {whole:?}");
            let count = start.trim().chars().count();
            assert!(count >= chars.min(all), "{chars}: {start:?} of {whole:?}");
        }
        assert_eq!(clean_start(text, usize::MAX), whole);
    }
    assert_eq!(clean_start(&"a".repeat(1000), 10), "a".repeat(10));
    assert_eq!(clean_start(&format!("  {}", "a b".repeat(99)), 4), "  a ba");
}

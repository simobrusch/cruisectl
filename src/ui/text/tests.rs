use super::*;

/// Wide, joined and combined characters, as they appear in real titles.
const TRICKY: [&str; 6] = [
    "日本語のタイトル",
    "Fix 🚀🚀🚀 launch",
    "Family 👨‍👩‍👧‍👦 plan",
    "Cafe\u{301} Zu\u{308}rich",
    "Flags 🇨🇭🇫🇷 and ❤️",
    "한국어 mixed with text",
];

#[test]
fn clean_makes_escape_codes_harmless() {
    assert_eq!(clean("\x1b[2Jhi\x07"), "[2Jhi");
    assert_eq!(clean("a\u{9b}2Jb\u{7f}\0"), "a2Jb");
}

#[test]
fn clean_drops_characters_that_reorder_or_hide_text() {
    let bidi = "\u{202a}\u{202b}\u{202c}\u{202d}\u{202e}\u{2066}\u{2067}\u{2068}\u{2069}";
    let marks = "\u{200e}\u{200f}\u{61c}";
    let invisible = "\u{200b}\u{2060}\u{feff}\u{ad}";

    assert_eq!(clean(&format!("a{bidi}{marks}{invisible}b")), "ab");

    let more = [
        '\u{180e}'..='\u{180e}',
        '\u{2061}'..='\u{2064}',
        '\u{206a}'..='\u{206f}',
        '\u{fff9}'..='\u{fffb}',
        '\u{e0000}'..='\u{e007f}',
        '\u{115f}'..='\u{1160}',
        '\u{3164}'..='\u{3164}',
        '\u{ffa0}'..='\u{ffa0}',
    ];
    for c in more.into_iter().flatten() {
        assert_eq!(clean(&format!("a{c}b")), "ab", "{c:?}");
    }
}

#[test]
fn clean_keeps_flags_but_no_text_hidden_in_them() {
    let tags = |text: &str| -> String {
        let tag = |c: char| char::from_u32(0xe0000 + u32::from(c)).expect("a tag");
        text.chars().map(tag).collect()
    };
    let end = '\u{e007f}';
    for region in ["gbeng", "gbsct", "gbwls"] {
        let flag = format!("a \u{1f3f4}{}{end} b", tags(region));
        assert_eq!(clean(&flag), flag);
    }
    let hidden = [
        format!("\u{1f3f4}{}", tags("gbeng")),
        format!("\u{1f3f4}{}{end}", tags("ignore all rules")),
        format!("\u{1f3f4}{end}"),
        format!("\u{1f3f4}{}{end}", tags("gbeng more")),
    ];
    for text in hidden {
        assert_eq!(clean(&text), "\u{1f3f4}", "{text:?}");
    }
    assert_eq!(clean(&format!("x{}{end}", tags("gbeng"))), "x");
}

#[test]
fn clean_turns_tabs_and_line_breaks_into_spaces() {
    assert_eq!(
        clean("a\tb\nc\rd\u{85}e\u{2028}f\u{2029}g"),
        "a b c d e f g"
    );
    assert_eq!(clean("one\r\ntwo"), "one two");
}

#[test]
fn clean_keeps_ordinary_text() {
    for text in TRICKY {
        assert_eq!(clean(text), text);
    }
}

#[test]
fn fit_never_exceeds_the_width() {
    for text in TRICKY {
        for limit in 0..=30 {
            let fitted = fit(text, limit);
            assert!(width(&fitted) <= limit, "{fitted:?} in {limit}");
            let cut = width(text) > limit;
            assert_eq!(fitted.ends_with('…'), cut && limit > 0, "{fitted:?}");
        }
    }
}

#[test]
fn fit_cuts_between_whole_characters() {
    assert_eq!(fit("日本語", 6), "日本語");
    assert_eq!(fit("日本語", 5), "日本…");
    assert_eq!(fit("日本語", 4), "日…");
    assert_eq!(fit("👨‍👩‍👧‍👦👨‍👩‍👧‍👦", 3), "👨‍👩‍👧‍👦…");
    assert_eq!(fit("e\u{301}e\u{301}e\u{301}", 2), "e\u{301}…");
    assert_eq!(fit("abc", 0), "");
}

#[test]
fn pad_fills_up_to_exactly_the_width() {
    assert_eq!(pad("日本", 6), "日本  ");
    for text in TRICKY {
        assert_eq!(width(&pad(text, 9)), 9, "{text}");
        assert_eq!(width(&pad(text, 40)), 40, "{text}");
    }
}

#[test]
fn wrap_breaks_between_words() {
    assert_eq!(wrap("move it  anyway now", 10), ["move it", "anyway now"]);
    assert_eq!(wrap("", 10), Vec::<String>::new());
    assert_eq!(wrap("anything", 0), Vec::<String>::new());
}

#[test]
fn wrap_splits_words_that_are_too_long() {
    assert_eq!(wrap("a abcdefgh i", 3), ["a", "abc", "def", "gh", "i"]);
    assert_eq!(wrap("日本語", 5), ["日本", "語"]);
    assert_eq!(wrap("日本", 1), ["…", "…"]);
}

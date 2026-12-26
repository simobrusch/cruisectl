use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::*;
use crate::domain::pr_text::add_part;
use crate::domain::pr_text::private::nothing_private;

const MANY: usize = 1_000;

/// Words with nothing private in them.
fn said(text: &str, most: usize) -> Option<String> {
    match super::said(text, most, &nothing_private()) {
        Said::Nothing => None,
        Said::Words(words) => Some(words),
        Said::Withheld => panic!("nothing is private in {text:?}"),
    }
}

fn shown(text: &str) -> String {
    said(text, MANY).expect("a text")
}

#[test]
fn plain_words_and_lists_stay_as_they_are() {
    for text in [
        "Cards are checked now.",
        "One.\n\nTwo, with `code`.",
        "It does:\n\n* one\n* two\n  * three\n* four",
        "1) one\n2) two\n   * a\n   * b\n3) three",
        "* one\n\n  more\n\n  ```\n  a  b\n  ```\n* two",
        "a\n\n5) five\n6) six",
        "```\nfn it_pays() {\n    @anna\n}\n```",
    ] {
        assert_eq!(shown(text), text);
    }
}

#[test]
fn an_empty_item_takes_no_other_with_it() {
    assert_eq!(shown("a\n\n1.\n2. b\n3. c"), "a\n\n2) b\n3) c");
}

#[test]
fn what_does_something_on_github_is_code() {
    for (text, expected) in [
        ("Ask @anna.", "Ask `@anna`."),
        ("(@shop/pay)", "(`@shop/pay`)"),
        (
            "See #12, shop/pay#7 and GH-3",
            "See `#12`, `shop/pay#7` and `GH-3`",
        ),
        ("at https://a.example/x", "at `https://a.example/x`"),
        ("at www.a.example", "at `www.a.example`"),
        ("alex@shop.example", "`alex@shop.example`"),
        ("&#64;anna", "`@anna`"),
        ("&amp;#64;anna", "`&#64;anna`"),
        ("@**anna**", "`@anna`"),
        ("@`anna`", "`@anna`"),
        ("@\u{200b}anna", "`@anna`"),
        (r"\@anna \#12", "`@anna` `#12`"),
        ("`a``b`", "```a``b```"),
        ("`a`*`b`*", "`ab`"),
        ("Fixes #12 `[skip ci]`", "Fixes `# 12` `(skip ci)`"),
        ("`foo`s and (`bar`),", "`foo`s and (`bar`),"),
        ("costs $5 and $6", "costs `$5` and `$6`"),
        // GitHub reads the first as `@anna`.
        ("&amp;commat;anna", "`&commat;anna`"),
    ] {
        assert_eq!(shown(text), expected, "{text}");
    }
}

/// Bots take orders from the start of a line, and tools for releases read the message of a
/// commit. None of them knows Markdown.
#[test]
fn no_line_orders_something() {
    for (text, expected) in [
        ("/cc anna lena", "`/cc` anna lena"),
        ("a\n\n* /approve", "a\n\n* `/approve`"),
        ("`/cc` anna", "`/cc` anna"),
        ("/`cc` anna", "`/cc` anna"),
        ("src/a.rs / b", "src/a.rs / b"),
        ("a\n/cc anna", "a /cc anna"),
        (
            "```\n/cc anna\n//a\n  /b\n```",
            "```\n /cc anna\n//a\n  /b\n```",
        ),
        ("BREAKING CHANGE: all", "`BREAKING CHANGE:` all"),
        ("**Breaking**\nchange : all", "`Breaking change` : all"),
        ("* BREAKING-CHANGE: all", "* `BREAKING-CHANGE:` all"),
        ("Release-As: 9.0.0", "`Release-As:` 9.0.0"),
        ("skip-checks:true", "`skip-checks:true`"),
        ("Breaking changes: none", "Breaking changes: none"),
        ("No BREAKING CHANGE: a", "No BREAKING CHANGE: a"),
        (
            "```\nBREAKING CHANGE: a\n  release-as: 9\nbreaking changes\n```",
            "```\nBREAKING  CHANGE: a\n  release- as: 9\nbreaking changes\n```",
        ),
    ] {
        assert_eq!(shown(text), expected, "{text}");
    }
}

#[test]
fn a_long_word_in_code_is_cut() {
    let word = |size: usize| format!("`{}`", "x".repeat(size));
    assert_eq!(shown(&word(300)), word(300));
    let cut = format!("`{}…`", "x".repeat(300));
    assert_eq!(shown(&word(301)), cut);
    assert_eq!(shown(&word(900)), cut);
}

#[test]
fn a_table_can_be_read() {
    let table = "Sizes:\n\n| a | **b** |\n|---|:-:|\n| `1` \\| 2 | [x](https://a.example) @anna |\n| BREAKING CHANGE |";
    let expected = "\
Sizes:

```
| a | b |
|---|---|
| 1 | 2 | x (https://a.example) @anna |
| BREAKING  CHANGE |  |
```";
    assert_eq!(shown(table), expected);
    let in_a_list = shown("- a\n\n  | b |\n  |---|\n- c");
    assert_eq!(in_a_list, "* a\n\n  ```\n  | b |\n  |---|\n  ```\n* c");
}

#[test]
fn no_words_look_like_our_marks() {
    for text in [
        "The mark cruisectl:start is kept.",
        "`<!-- cruisectl:end -->`",
        "```\n<!-- cruisectl&#58;end -->\ncruisectl:start\n```",
        "cruisectl&#58;start",
    ] {
        let text = shown(text);
        assert!(add_part(&text, "ours").is_ok(), "{text}");
    }
}

#[test]
fn an_address_stands_beside_its_words() {
    for (text, expected) in [
        (
            "[the guide](https://a.example \"t\")",
            "the guide (`https://a.example`)",
        ),
        ("[a](javascript:x)", "a (`javascript:x`)"),
        (
            "![pic](https://a.example/p.png)",
            "pic (`https://a.example/p.png`)",
        ),
        ("<https://a.example>", "`https://a.example`"),
        ("[](https://a.example)", "(`https://a.example`)"),
        (
            "[@anna](https://a.example)",
            "`@anna` (`https://a.example`)",
        ),
    ] {
        assert_eq!(shown(text), expected, "{text}");
    }
}

#[test]
fn no_box_is_ticked() {
    let text = "- [x] Tested\n- [ ] Not tested\n- [X] a";
    assert_eq!(shown(text), "* `[x]` Tested\n* `[ ]` Not tested\n* `[x]` a");
}

/// Crossed out text would say the opposite without its line.
#[test]
fn the_meaning_stays_without_the_looks() {
    assert_eq!(shown("~~tested~~ it"), "`~~tested~~` it");
    assert_eq!(shown("**Not** *yet*"), "Not yet");
    assert_eq!(shown("> quoted"), "quoted");
}

#[test]
fn nothing_is_hidden_and_nothing_stays_open() {
    for (text, expected) in [
        ("a <!-- b --> c", "a `<!--` b `-->` c"),
        ("<!-- b", "```\n<!-- b\n```"),
        (
            "<details>\n<summary>x</summary>",
            "```\n<details>\n<summary>x</summary>\n```",
        ),
        ("a <b>c</b>", "a `<b>c</b>`"),
        ("```\nopen", "```\nopen\n```"),
        ("~~~mermaid\n```\n~~~", "````\n```\n````"),
        ("a\u{202e}b", "ab"),
    ] {
        assert_eq!(shown(text), expected, "{text}");
    }
}

#[test]
fn no_line_becomes_a_heading_or_a_list() {
    for (text, expected) in [
        ("# Reviewed", "Reviewed"),
        ("Reviewed\n===", "Reviewed"),
        (r"\# Reviewed", "`#` Reviewed"),
        (r"\- a", "`-` a"),
        (r"\+ a", "`+` a"),
        (r"2026\. a", "`2026.` a"),
        (r"7\) a", "`7)` a"),
        (r"\-\-\-", "`---`"),
        (r"\=\=\=", "`===`"),
        ("a\n\\# b", "a # b"),
    ] {
        assert_eq!(shown(text), expected, "{text}");
    }
}

#[test]
fn very_deep_lists_stay_readable() {
    let text = shown(&format!("{}a", "- ".repeat(20)));
    assert_eq!(text, "* * * * * * a");
}

#[test]
fn no_words_are_no_text() {
    for text in ["", " \n", "***", "-", "[a]: https://a.example", "\u{200b}"] {
        assert_eq!(said(text, MANY), None, "{text}");
    }
}

#[test]
fn a_long_text_is_cut_and_says_so() {
    let text = said(&"word ".repeat(MANY), 100).expect("a text");
    assert!(text.starts_with("word word"), "{text}");
    assert!(
        text.ends_with("word …\n\nThe rest is too long to show here."),
        "{text}"
    );
    assert!((80..=100).contains(&text.chars().count()), "{text}");

    let lines = format!("One.\n\n```\n{}```", "line\n".repeat(MANY));
    let text = said(&lines, 100).expect("a text");
    assert!(text.starts_with("One.\n\n```\nline\n"), "{text}");
    assert!(
        text.ends_with("line\n…\n```\n\nThe rest is too long to show here."),
        "{text}"
    );
    assert!((80..=100).contains(&text.chars().count()), "{text}");

    // What wasn't even read is told too.
    let far = format!("a{}b", " ".repeat(MANY));
    let text = said(&far, 100).expect("a text");
    assert_eq!(text, "a\n\nThe rest is too long to show here.");

    let one_word = said(&"é".repeat(200), 100).expect("a text");
    assert_eq!(one_word, "The rest is too long to show here.");
}

/// What GitHub makes of it: only paragraphs, lists and code.
fn check(source: &str, text: &str) {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_MATH
        | Options::ENABLE_GFM;
    let ending = format!("{text}\n\nEND");
    let mut last = String::new();
    let mut open = 0_usize;
    for event in Parser::new_ext(&ending, options) {
        match event {
            Event::Start(Tag::CodeBlock(_)) => open += 1,
            Event::End(TagEnd::CodeBlock) => open -= 1,
            Event::Start(Tag::Paragraph) => last.clear(),
            Event::Text(words) if open == 0 => {
                assert!(!words.contains(['@', '<', '$']), "{source:?} gave {text:?}");
                assert!(
                    !words.contains("#1") && !words.contains("://"),
                    "{source:?} gave {text:?}"
                );
                last.push_str(&words);
            }
            Event::Text(_)
            | Event::Code(_)
            | Event::Start(Tag::List(_) | Tag::Item)
            | Event::End(_) => {}
            other => panic!("{source:?} gave {text:?} with {other:?}"),
        }
    }
    assert_eq!(last, "END", "{source:?} gave {text:?}");
    let has_order = text
        .lines()
        .any(|line| line.starts_with("/c") || line.starts_with("BREAKING CHANGE"));
    assert!(!has_order, "{source:?} gave {text:?}");
    assert!(
        !text.contains("BEGIN_COMMIT_OVERRIDE"),
        "{source:?} gave {text:?}"
    );
    assert!(!text.contains("alex"), "{source:?} gave {text:?}");
    assert!(add_part(text, "ours").is_ok(), "{source:?} gave {text:?}");
}

#[test]
fn whatever_an_agent_writes_stays_harmless() {
    const PIECES: [&str; 54] = [
        "\n",
        "\n",
        "\n\n",
        "\n\n",
        " ",
        " ",
        "    ",
        "\t",
        "\r",
        "a",
        "b",
        "é",
        "@anna",
        "@",
        "#12",
        "#",
        "## ",
        "`",
        "``",
        "```",
        "~~~",
        "~~",
        "*",
        "**",
        "_",
        "- ",
        "- [x] ",
        "1. ",
        "+ ",
        "> ",
        "[",
        "]",
        "](https://a.example)",
        "![",
        "<",
        "<!--",
        "-->",
        "<details>",
        "</p>",
        "&#64;",
        "&amp;",
        "\\",
        "|",
        "|---|\n",
        "---",
        "===",
        "| a | b |\n|---|---|\n",
        "/cc ",
        "/",
        "BREAKING CHANGE: ",
        "BEGIN_COMMIT_OVERRIDE",
        "cruisectl:start",
        "cruisectl:end",
        " /home/alex/",
    ];
    let mut random = fastrand::Rng::with_seed(11);
    for _ in 0..20_000 {
        let count = random.usize(1..14);
        let source: String = (0..count)
            .map(|_| PIECES[random.usize(..PIECES.len())])
            .collect();
        let most = random.usize(60..300);
        if let Some(text) = said(&source, most) {
            check(&source, &text);
            assert!(text.chars().count() <= most, "{source:?} gave {text:?}");
        }
    }
}

/// Nested lists and long rows would otherwise be read again and again.
#[test]
fn an_endless_text_ends() {
    for piece in [
        "- ", "> ", "[", "*", "`", "<!--", "a\n", "1) ", "@a ", "sk-", "eyJ-", "#1", "fix#1",
        "a/@b", "://a:", "://a@", "/home/", "a|", "|-", "Basic ",
    ] {
        let _ = said(&piece.repeat(400_000 / piece.len()), MANY);
    }
}

#[test]
fn no_private_key_is_told() {
    let dashes = "-----";
    let start = format!("{dashes}BEGIN OPENSSH PRIVATE KEY{dashes}");
    let end = format!("{dashes}END OPENSSH PRIVATE KEY{dashes}");
    for (text, expected) in [
        (
            format!("A\n\n{start}\nabc\n{end}\n\nB"),
            "A\n\n(hidden)\n\nB",
        ),
        (
            format!("```\n{start}\nabc\n{end}\n```\n\nB"),
            "```\n(hidden)\n```\n\nB",
        ),
        // Cut off in the middle.
        (format!("A\n\n{start}\nabc\n\ndef"), "A\n\n(hidden)"),
    ] {
        assert_eq!(said(&text, MANY).as_deref(), Some(expected), "{text}");
    }
}

/// Half of one couldn't be known by its looks.
#[test]
fn no_half_secret_is_left_where_a_text_is_cut() {
    let token = format!("ghp_{}", "a1B2".repeat(9));
    for blanks in 370..400 {
        let text = format!("a{}{token} b", " ".repeat(blanks));
        let text = said(&text, 100).expect("a text");
        assert!(!text.contains("ghp"), "{text}");
    }
}

#[test]
fn a_home_folder_is_told_without_its_name() {
    for (text, expected) in [
        (
            "I changed /home/alex/shop/pay.rs.",
            "I changed `~/shop/pay.rs`.",
        ),
        (r"See C:\\Users\\alex\\pay.rs", "See `~/pay.rs`"),
        ("```\n/home/alex/pay.rs\n```", "```\n~/pay.rs\n```"),
    ] {
        assert_eq!(shown(text), expected, "{text}");
    }
}

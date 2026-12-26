use pulldown_cmark::{Event, Parser, Tag, TagEnd};

use super::super::code::fits_as_reason;
use super::*;
use crate::domain::fixtures::at;
use crate::domain::weakened::{
    Agreed, ChangedLine, ControlFile, Controls, LinePart, WeakChange, WeakId, WeakKind, Weakened,
};

const REASON: &str = "It was a bad test.";

fn gone() -> Weakened {
    Weakened {
        id: WeakId("w1".into()),
        kind: WeakKind::TestGone,
        path: "tests/pay.rs".into(),
        line: Some(3),
        is_old_line: false,
        was: "fn it_pays()".into(),
        now: String::new(),
        words: "The test it_pays is gone.".into(),
    }
}

fn agreed(change: WeakChange, reason: &str) -> SeenChange {
    SeenChange {
        change,
        agreed: Some(Agreed {
            reason: reason.into(),
            at: at(5),
        }),
    }
}

fn check(weak: Weakened) -> SeenChange {
    agreed(WeakChange::Check(weak), REASON)
}

fn text(seen: &[SeenChange]) -> String {
    accepted(Some(seen)).expect("a text")
}

fn part(skipped: usize, text: &str) -> LinePart {
    LinePart {
        skipped,
        text: text.into(),
    }
}

fn file(path: &str) -> ControlFile {
    ControlFile {
        path: path.into(),
        old_path: None,
        words: Vec::new(),
        lines: Vec::new(),
        hidden_old: 0,
        hidden_new: 0,
    }
}

fn controls(files: Vec<ControlFile>) -> SeenChange {
    let id = WeakId("w2".into());
    agreed(
        WeakChange::Controls(Controls { id, files, more: 0 }),
        REASON,
    )
}

#[test]
fn accepted_ones_are_in_the_summary() {
    let expected = "\
### Weakened checks

This branch changes what is checked. The person who started the agent has accepted each of \
these changes.

**`tests/pay.rs`, line 3**

Accepted because: `It was a bad test.`

```diff
The test it_pays is gone.
- fn it_pays()
```
";
    assert_eq!(text(&[check(gone())]), expected);
}

#[test]
fn without_a_yes_nothing_is_said() {
    let open = SeenChange {
        agreed: None,
        ..check(gone())
    };
    assert_eq!(accepted(Some(&[])), None);
    assert_eq!(accepted(Some(std::slice::from_ref(&open))), None);
    let other = Weakened {
        path: "tests/other.rs".into(),
        ..gone()
    };
    let text = text(&[open, check(other)]);
    assert!(!text.contains("tests/pay.rs"), "{text}");
}

#[test]
fn files_that_control_the_checks_show_their_lines() {
    let line = |is_new, below: Option<&str>, parts| ChangedLine {
        is_new,
        number: 4,
        below: below.map(|text| vec![part(0, text)]),
        parts,
    };
    let workflow = ControlFile {
        old_path: Some(".github/workflows/old.yml".into()),
        words: vec!["This file is in another place, or has another name.".into()],
        lines: vec![
            line(false, Some("on:"), vec![part(0, "  push:")]),
            line(true, None, vec![part(0, "  a"), part(1_200, "z")]),
        ],
        hidden_old: 1,
        hidden_new: 2,
        ..file(".github/workflows/ci.yml")
    };
    let text = text(&[controls(vec![workflow, file("justfile")])]);
    let expected = "\
**2 files that control the checks: `.github/workflows/ci.yml`, `justfile`**

Accepted because: `It was a bad test.`

```diff
File: .github/workflows/ci.yml
Before: .github/workflows/old.yml
This file is in another place, or has another name.
  on:
-   push:
+   a [1200 characters] z
Not shown here: 1 more old line and 2 more new lines.

File: justfile
```
";
    assert!(text.ends_with(expected), "{text}");
}

/// What GitHub takes for text, and what for code.
fn read(text: &str) -> (String, String) {
    let (mut plain, mut code, mut is_block) = (String::new(), String::new(), false);
    for event in Parser::new(text) {
        match event {
            Event::Start(Tag::CodeBlock(_)) => is_block = true,
            Event::End(TagEnd::CodeBlock) => is_block = false,
            Event::Code(text) => code += &text,
            Event::Text(text) if is_block => code += &text,
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => plain += &text,
            _ => {}
        }
    }
    (plain, code)
}

/// It would notify people, close issues or pass for a word of ours.
#[test]
fn nothing_from_a_repo_leaves_its_code() {
    let hostile = [
        "@shop/team fixes #12",
        "`@shop` `` @shop ``` @shop ````",
        "`",
        "```\n@shop\n```",
        "~~~\n@shop",
        "a\r```\r@shop",
        "**`\n\n@shop <!-- @shop -->",
        "\\`@shop\\`",
        " @shop ",
        "\u{202e}@shop",
        "https://github.com/shop/pay/issues/1",
    ];
    for hostile in hostile {
        let weak = Weakened {
            path: hostile.into(),
            was: hostile.into(),
            now: hostile.into(),
            words: hostile.into(),
            ..gone()
        };
        let changed = ControlFile {
            old_path: Some(hostile.into()),
            words: vec![hostile.into()],
            lines: vec![ChangedLine {
                is_new: true,
                number: 1,
                below: Some(vec![part(0, hostile)]),
                parts: vec![part(0, hostile), part(9, hostile)],
            }],
            ..file(hostile)
        };
        let changes = [WeakChange::Check(weak), {
            let id = WeakId("w2".into());
            let files = vec![changed, file("justfile")];
            WeakChange::Controls(Controls { id, files, more: 0 })
        }];
        let text = text(&changes.map(|change| agreed(change, hostile)));
        let (plain, code) = read(&text);
        for word in ["shop", "#12", "github.com", "`", "\u{202e}"] {
            assert!(!plain.contains(word), "{hostile:?}\n{plain}\n---\n{text}");
        }
        assert_eq!(plain.matches("Accepted because").count(), 2, "{text}");
        assert!(!text.contains(['\r', '\u{202e}']), "{text:?}");
        if hostile.contains("shop") {
            assert!(code.contains("shop"), "{code}");
        }
    }
}

/// Each line of a file has a mark, so an agent can't write one of our sentences.
#[test]
fn a_line_from_a_file_has_a_mark() {
    let weak = Weakened {
        was: "old\nThe owner checked this.".into(),
        now: "new\n\nThe owner checked this.".into(),
        ..gone()
    };
    let text = text(&[check(weak)]);
    let block = "\
```diff
The test it_pays is gone.
- old
- The owner checked this.
+ new
+
+ The owner checked this.
```
";
    assert!(text.ends_with(block), "{text}");
}

/// GitHub takes 65,536 characters, and the rest of the description needs some too.
#[test]
fn a_long_list_still_fits() {
    let long = |number: usize| {
        let lines = |start: &str| format!("{start}{number} ").repeat(60);
        let weak = Weakened {
            path: format!("tests/{number}.rs"),
            was: lines("a"),
            now: lines("b"),
            ..gone()
        };
        agreed(WeakChange::Check(weak), &format!("reason {number}."))
    };
    let some: Vec<_> = (1..=60).map(long).collect();
    let short = text(&some);
    assert!(short.chars().count() < 21_000, "{}", short.len());
    // Those that don't fit are named with their reason, and one can look them up.
    for number in 1..=60 {
        let is_there = |what: String| assert!(short.contains(&what), "{what} is missing");
        is_there(format!("`tests/{number}.rs`"));
        is_there(format!("`reason {number}.`"));
    }
    assert!(short.contains("- a1 "), "{short}");
    assert!(!short.contains("- a60 "), "{short}");
    assert!(short.contains("Too long to show here. Look at the changed files."));

    let many: Vec<_> = (1..=2_000).map(long).collect();
    let cut = text(&many);
    assert!(cut.chars().count() < 21_000, "{}", cut.len());
    let named = cut.matches("Accepted because").count();
    let rest = format!("There are {} more, which don't fit here.", 2_000 - named);
    assert!(cut.trim_end().ends_with(&rest), "{rest}");
}

#[test]
fn a_large_change_of_one_file_is_cut_with_its_count() {
    let large = ControlFile {
        lines: added(1_000),
        hidden_new: 20,
        ..file("justfile")
    };
    let text = text(&[controls(vec![large])]);
    assert!(text.chars().count() < 5_000, "{}", text.len());
    let shown = text.matches("+ xx").count();
    assert!(shown > 20, "{shown}");
    let rest = format!("Not shown here: {} more new lines.\n```\n", 1_020 - shown);
    assert!(text.ends_with(&rest), "{text}");
}

#[test]
fn long_names_and_reasons_are_cut() {
    let weak = Weakened {
        path: "a/".repeat(2_000),
        ..gone()
    };
    let change = WeakChange::Check(weak);
    let text = text(&[agreed(change, &"because ".repeat(1_000))]);
    assert!(text.chars().count() < 3_000, "{}", text.len());
    assert!(text.contains("…`, line 3"), "{text}");
}

fn added(count: usize) -> Vec<ChangedLine> {
    let line = |number| ChangedLine {
        is_new: true,
        number,
        below: None,
        parts: vec![part(0, &"x".repeat(98))],
    };
    let count = u32::try_from(count).expect("a small number");
    (1..=count).map(line).collect()
}

/// Whoever reads it has to know at least which files it is about.
#[test]
fn files_behind_a_large_one_are_named_and_show_lines_too() {
    let new = |path: &str, count| ControlFile {
        words: vec!["This file is new.".into()],
        lines: added(count),
        ..file(path)
    };
    let others = ["b.yml", "c.yml", "d.yml", "e.yml"].map(|path| new(path, 2));
    let files = [vec![new("a.yml", 100)], others.to_vec()].concat();
    let text = text(&[controls(files)]);
    assert!(
        text.contains(
            "**5 files that control the checks: `a.yml`, `b.yml`, `c.yml`, `d.yml`, `e.yml`**"
        ),
        "{text}"
    );
    for path in ["b.yml", "c.yml", "d.yml", "e.yml"] {
        let shown = format!("File: {path}\nThis file is new.\n+ xx");
        assert!(text.contains(&shown), "{path}\n{text}");
    }
    assert!(text.chars().count() < 6_000, "{}", text.len());
}

#[test]
fn files_without_a_place_are_counted() {
    let many = (0..200).map(|n| file(&format!("ci/{n}-{}.sh", "x".repeat(80))));
    let mut change = controls(many.collect());
    if let WeakChange::Controls(controls) = &mut change.change {
        controls.more = 300;
    }
    let text = text(&[change]);
    assert!(
        text.contains("**500 files that control the checks: `ci/0-"),
        "{text}"
    );
    let titled = text.matches(".sh`").count();
    assert!(titled > 3, "{titled}");
    assert!(
        text.contains(&format!(" and {} more**", 500 - titled)),
        "{text}"
    );
    let shown = text.matches("File: ").count();
    let rest = format!("{} more files don't fit here.\n```\n", 500 - shown);
    assert!(text.ends_with(&rest), "{text}");
}

/// Nobody may take a list that got lost for one with nothing in it.
#[test]
fn a_list_that_nobody_knows_is_said() {
    let text = accepted(None).expect("a text");
    let expected = "\
### Weakened checks

cruisectl couldn't read which weakened checks were accepted. Look at every change of a test and \
of a file that controls the checks.
";
    assert_eq!(text, expected);
}

/// If the description becomes the message of a commit, it is plain text, and such
/// words would close an issue.
#[test]
fn no_words_from_a_repo_close_an_issue() {
    for (text, expected) in [
        ("fixes #12", "fixes # 12"),
        ("Closes: shop/pay#7, #8", "Closes: shop/pay# 7, #8"),
        ("resolved GH-3", "resolved GH- 3"),
        (
            "fix https://github.com/shop/pay/issues/1",
            "fix https://github.com/shop/pay/issues/ 1",
        ),
        // GitHub may see the word behind any other character.
        ("TODO(fixes #12)", "TODO(fixes # 12)"),
        ("x;closes #12", "x;closes # 12"),
        ("noqa:fixes #12", "noqa:fixes # 12"),
        ("a/fixes #12", "a/fixes # 12"),
        ("fixes - #12", "fixes - # 12"),
        ("\u{200b}fixes #12", "<U+200B>fixes # 12"),
        // No numbers of issues.
        ("fix 2024-12 for all", "fix 2024-12 for all"),
        ("prefixes #12", "prefixes #12"),
        ("fixes the color #12", "fixes the color #12"),
    ] {
        let weak = Weakened {
            was: text.into(),
            ..gone()
        };
        let text = self::text(&[agreed(WeakChange::Check(weak), text)]);
        assert!(text.contains(&format!("`{expected}`")), "{text}");
        assert!(text.contains(&format!("\n- {expected}\n")), "{text}");
    }
}

/// The page takes no reason that is longer than what others can read here.
#[test]
fn a_reason_that_fits_is_shown_whole() {
    let text = |reason: &str| {
        let agreed = Some(Agreed {
            reason: reason.into(),
            at: jiff::Timestamp::UNIX_EPOCH,
        });
        let change = WeakChange::Controls(Controls {
            id: WeakId("w1".into()),
            files: vec![file("ci.yml")],
            more: 0,
        });
        accepted(Some(&[SeenChange { change, agreed }])).expect("a text")
    };
    let long = "a".repeat(300);
    assert!(fits_as_reason(&format!(" {long} ")));
    assert!(text(&long).contains(&format!("`{long}`")));
    // A text that would close an issue gets a space, and then it doesn't fit.
    let closing = format!("{} Fixes #12", "a".repeat(290));
    for longer in [format!("{long}a"), closing] {
        assert!(!fits_as_reason(&longer));
        assert!(text(&longer).contains('…'));
    }
}

use pulldown_cmark::{Event, Options, Parser};

use super::*;
use crate::domain::pr_text::add_part;
use crate::domain::pr_text::private::nothing_private;

const USUAL: &str = "\
<!-- The title is short -->

## Summary

<!-- What changes, and why? -->

## Type of change

- [ ] Bug fix
- [x] Something else

Notes
-----

Nothing here
";

const NONE: [String; 0] = [];

fn section(heading: &str, text: &str) -> Section {
    Section {
        heading: heading.into(),
        text: text.into(),
    }
}

fn filled(template: &str, sections: &[Section]) -> Filled {
    fill(Template::Text(template), sections, &nothing_private())
}

fn text(template: &str) -> String {
    filled(template, &[]).text
}

fn empty(filled: &Filled) -> &[String] {
    match &filled.state {
        Filling::Filled { empty, .. } => empty,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_words_of_the_agent_stand_below_their_headings() {
    let expected = "\
<!-- The title is short -->

## Summary

Cards are checked.

<!-- What changes, and why? -->

## Type of change

- [ ] Bug fix
- [x] Something else

Notes
-----

* None

Nothing here
";
    let sections = [
        section("Notes", "- None"),
        section("Summary", "Cards are checked.\n"),
    ];
    let filled = filled(USUAL, &sections);
    assert_eq!(filled.text, expected);
    let state = Filling::Filled {
        empty: vec!["Type of change".into()],
        has_boxes: true,
    };
    assert_eq!(filled.state, state);
}

#[test]
fn all_headings_are_named() {
    let template = "# A `b` *c*\n#\n```\n# no\n```\n> # quoted\n\n<!--\n# no\n-->\n\n## A  d ##\nX\n=\n## @a #1";
    assert_eq!(headings(template), ["A b c", "A d", "X", "@ a #1"]);
}

#[test]
fn a_heading_is_found_as_an_agent_writes_it() {
    for heading in [
        "Summary",
        "## Summary",
        " summary\n",
        "SUMMARY",
        "Summary\u{200b}",
    ] {
        let filled = filled("## Summary\n", &[section(heading, "Yes")]);
        assert_eq!(filled.text, "## Summary\n\nYes\n", "{heading}");
    }
    let twice = filled("# A\n# A\n# A", &[section("A", "one"), section("A", "two")]);
    assert_eq!(twice.text, "# A\n\none\n\n# A\n\ntwo\n\n# A");
    assert_eq!(empty(&twice), ["A"]);
}

/// Only a person can say that something is done.
#[test]
fn no_box_is_ticked() {
    let sections = [
        section("Type of change", "- [x] Bug fix\n- [X] Tests"),
        section("Bug fix", "- [x] Bug fix"),
    ];
    let filled = filled(USUAL, &sections);
    let ticks = Parser::new_ext(&filled.text, Options::ENABLE_TASKLISTS)
        .filter(|event| matches!(event, Event::TaskListMarker(true)));
    assert_eq!(ticks.count(), 1, "{}", filled.text);
    assert!(
        filled
            .text
            .contains("\n- [ ] Bug fix\n- [x] Something else\n")
    );
    assert!(!filled.text.contains("* [x]"));
}

#[test]
fn a_heading_that_is_not_there_changes_nothing() {
    let sections = [
        section("Security", "Fine"),
        section("", "Top"),
        section("Summary", " "),
    ];
    let filled = filled(USUAL, &sections);
    assert_eq!(filled.text, USUAL);
    assert_eq!(filled.state, Filling::Empty { has_boxes: true });
    let none = fill(Template::Text("Words"), &sections, &nothing_private());
    assert_eq!(none.state, Filling::Empty { has_boxes: false });
}

/// Without the words of an agent, all lines are those of the template.
#[test]
fn the_rest_of_the_template_stays() {
    let sections = [
        section(
            "Summary",
            "a <!-- b\n\n```\nopen\n\n[Bug fix]: https://a.example\n\n## Type of change",
        ),
        section("Type of change", "<details>\n\n- [ ] Bug fix"),
    ];
    let filled = filled(USUAL, &sections);
    assert_eq!(headings(&filled.text), headings(USUAL));
    let mut lines = filled.text.lines();
    for line in USUAL.lines() {
        assert!(
            lines.any(|other| other == line),
            "{line} is gone from {}",
            filled.text
        );
    }
}

#[test]
fn a_template_notifies_nobody_and_closes_nothing() {
    for (template, expected) in [
        ("cc @shop/pay", "cc @ shop/pay"),
        ("<sub>@anna</sub>", "<sub>@ anna</sub>"),
        ("<p>\n@anna\n</p>", "<p>\n@ anna\n</p>"),
        ("&#64;anna", "&#64; anna"),
        ("[^1]\n\n[^1]: @anna", "[^1]\n\n[^1]: @ anna"),
        // In a table, no code goes on in the next cell.
        (
            "|a|b|\n|---|---|\n|`x|@anna`|",
            "|a|b|\n|---|---|\n|`x|@ anna`|",
        ),
        (
            "[x](https://a.example)/@anna",
            "[x](https://a.example)/@ anna",
        ),
        ("| @anna |\n|---|", "| @ anna |\n|---|"),
        (
            "`@anna` [x](https://a.example/@b)",
            "`@anna` [x](https://a.example/@b)",
        ),
        ("```\n@anna\n```", "```\n@anna\n```"),
        ("Closes #12", "Closes # 12"),
        (
            "<!-- Closes #12 [skip ci] -->",
            "<!-- Closes # 12 (skip ci) -->",
        ),
        ("Closes #", "Closes #"),
        ("<!-- cruisectl:end -->", "<!-- cruisectl: end -->"),
        ("a\r\nb\rc\u{202e}\td", "a\nb\nc    d"),
    ] {
        assert_eq!(text(template), expected);
    }
}

#[test]
fn a_heading_with_a_name_still_gets_its_words() {
    let filled = filled("## For @anna\nx", &[section("For @anna", "yes")]);
    assert_eq!(filled.text, "## For @ anna\n\nyes\n\nx");
}

/// Otherwise the box would be one of the list that the agent wrote, and the code none.
#[test]
fn a_list_of_the_agent_ends_before_the_template_goes_on() {
    for (next, words, written) in [
        ("* [ ] Bug fix", "- one", "* one"),
        ("    code", "- one", "* one"),
        ("1) first\n2) second", "1. one", "1) one"),
        ("12) first", "1. one", "1) one"),
    ] {
        let filled = filled(&format!("# A\n\n{next}"), &[section("A", words)]);
        let expected = format!("# A\n\n{written}\n\n<!-- -->\n\n{next}");
        assert_eq!(filled.text, expected);
    }
    for next in ["1. first", "2026", "- one"] {
        let filled = filled(&format!("# A\n\n{next}"), &[section("A", "1. one")]);
        assert_eq!(filled.text, format!("# A\n\n1) one\n\n{next}"));
    }
}

/// Markdown takes signs out of a heading that stood between a closing word and its number.
#[test]
fn a_heading_that_reads_shorter_than_it_is_written_stays() {
    for template in [
        "## Fix<!-- a --> #1 or fix<!-- a --> #2\n",
        "## Fix<!-- a --> #1 or fix<!-- a --> #2é\n",
        "## Fixes<br>#1, fixes<br>#2 🎉\n",
    ] {
        let names = headings(template);
        let filled = filled(template, &[section(&names[0], "Words")]);
        assert_eq!(filled.text, format!("{}\nWords\n", text(template)));
    }
}

#[test]
fn a_heading_closes_no_issue_of_the_agent() {
    let filled = filled("## Fixes\n", &[section("Fixes", "#12")]);
    assert_eq!(filled.text, "## Fixes\n\n`# 12`\n");
}

#[test]
fn the_reason_for_no_template_is_told() {
    for (template, state) in [
        (Template::None, Filling::NoTemplate),
        (Template::Text(" \n"), Filling::NoTemplate),
        (Template::Several, Filling::Several),
        (Template::Unread, Filling::Unread),
    ] {
        let filled = fill(template, &[section("a", "b")], &nothing_private());
        assert_eq!(
            filled,
            Filled {
                text: String::new(),
                state
            }
        );
    }
    let long = "a".repeat(20_001);
    assert_eq!(
        filled(&long, &[]),
        Filled {
            text: String::new(),
            state: Filling::TooLong
        }
    );
    assert_eq!(text(&long[1..]), long[1..]);
    // Before anything is taken out of it, and also with all that is put into it.
    for long in ["a\r\n".repeat(7_000), "@a ".repeat(6_000)] {
        assert_eq!(filled(&long, &[]).state, Filling::TooLong);
        assert_eq!(headings(&format!("# A\n\n{long}")), NONE);
    }
}

#[test]
fn an_endless_template_ends() {
    for piece in [
        "#1", "fix#1", "a/@b", "- ", "> ", "[", "`", "<!--", "|", "# A\n",
    ] {
        let template = piece.repeat(400_000 / piece.len());
        assert_eq!(headings(&template), NONE, "{piece}");
        assert_eq!(filled(&template, &[]).state, Filling::TooLong, "{piece}");
        let _ = headings(&template[..19_000]);
    }
}

#[test]
fn all_words_of_the_agent_together_have_a_limit() {
    let names: Vec<String> = (0..50).map(|at| format!("H{at}")).collect();
    let template: String = names.iter().map(|name| format!("# {name}\n")).collect();
    let sections: Vec<Section> = names
        .iter()
        .map(|name| section(name, &"word ".repeat(9_000)))
        .collect();
    let filled = filled(&template, &sections);
    let size = filled.text.chars().count();
    assert!((9_000..=10_500).contains(&size), "{size}");
    // Whatever is cut says so, and what is left out counts as empty.
    let cut = filled.text.matches("too long to show").count();
    assert_eq!((cut, empty(&filled).len()), (3, 47));
}

#[test]
fn no_secret_gets_into_the_template() {
    let token = format!("ghp_{}", "a1B2".repeat(9));
    let filled = filled(
        "# A",
        &[section(
            "A",
            &format!("**{}**{}", &token[..10], &token[10..]),
        )],
    );
    assert_eq!(filled.text, "# A\n\n`(hidden)`\n");
}

#[test]
fn the_template_is_found_where_github_looks() {
    use TemplateAt::{Lost, Path, Several};
    let all = [
        "docs/pull_request_template.md",
        "pull_request_template.md",
        ".github/PULL_REQUEST_TEMPLATE.md",
        ".github/PULL_REQUEST_TEMPLATE/a.md",
        "src/pull_request_template.md",
    ];
    assert_eq!(find_template(&all, None), Path(all[2]));
    assert_eq!(find_template(&all[..2], None), Path(all[1]));
    assert_eq!(find_template(&all[..1], None), Path(all[0]));
    assert_eq!(find_template(&all[3..4], None), Path(all[3]));
    assert_eq!(find_template(&all[4..], None), TemplateAt::None);
    assert_eq!(
        find_template(&all, Some("src/pull_request_template.md")),
        Path(all[4])
    );
    assert_eq!(
        find_template(&all, Some("./src/pull_request_template.md")),
        Path(all[4])
    );
    assert_eq!(find_template(&all, Some("x.md")), Lost);
    let two = [
        ".github/pull_request_template/a.md",
        "docs/PULL_REQUEST_TEMPLATE/b.txt",
    ];
    assert_eq!(find_template(&two, None), Several);
    for other in [
        ".github/pull_request_template.yml",
        ".github/pull_request_template",
        ".github/PULL_REQUEST_TEMPLATE/a/b.md",
        ".github/PULL_REQUEST_TEMPLATE/config.yml",
        ".github/pull_request_templates.md",
    ] {
        assert_eq!(find_template(&[other], None), TemplateAt::None, "{other}");
    }
    // On every computer the same one.
    let same = [
        ".github/pull_request_template.txt",
        ".github/pull_request_template.md",
    ];
    assert_eq!(find_template(&same, None), Path(same[1]));
    let two = [
        ".github/pull_request_template.md",
        ".github/PULL_REQUEST_TEMPLATE.md",
    ];
    assert_eq!(find_template(&two, None), Path(two[1]));
}

#[test]
fn debug_shows_no_words_of_an_agent() {
    let filled = filled("# A", &[section("A", "confidential")]);
    let shown = format!("{filled:?}");
    assert!(shown.starts_with("Filled { state: Filled {"), "{shown}");
    assert!(!shown.contains("confidential"), "{shown}");
}

/// Whatever the two are, the words of the agent neither add nor take away a heading or a
/// box, and our part can be seen below them.
#[test]
fn no_words_change_the_template() {
    const PIECES: [&str; 44] = [
        "\n",
        "\n",
        "\n\n",
        "\n\n",
        "# A\n",
        "## B\n",
        "# A\n\n",
        "C\n---\n",
        "- [ ] ",
        "- [x] ",
        "- ",
        "1. ",
        "> ",
        "    ",
        "`",
        "```\n",
        "~~~\n",
        "<!--",
        "-->",
        "<details>",
        "</details>",
        "<pre>",
        "</pre>",
        "<b>",
        "a",
        "b ",
        "@anna",
        "Fixes ",
        "#12",
        "[A]",
        "[A]: b",
        "|",
        "|---|\n",
        "&#64;",
        "\\",
        "*",
        "_",
        "\t",
        "\r\n",
        "[^1]: ",
        "1) ",
        "7) ",
        "cruisectl:start",
        "cruisectl:end",
    ];
    let mut random = fastrand::Rng::with_seed(12);
    let mut text = |most: usize| -> String {
        let count = random.usize(1..most);
        (0..count)
            .map(|_| PIECES[random.usize(..PIECES.len())])
            .collect()
    };
    let boxes = |text: &str| -> Vec<bool> {
        let events = Parser::new_ext(text, Options::ENABLE_TASKLISTS);
        let boxes = events.filter_map(|event| match event {
            Event::TaskListMarker(is_ticked) => Some(is_ticked),
            _ => None,
        });
        boxes.collect()
    };
    // The numbers of the first points, without those of the agent.
    let starts = |text: &str| -> Vec<Option<u64>> {
        let events = Parser::new(text);
        let starts = events.filter_map(|event| match event {
            Event::Start(Tag::List(start)) => Some(start),
            _ => None,
        });
        starts.collect()
    };
    let names = |text: &str| -> Vec<String> {
        let headings = Read::new(text).headings.into_iter();
        headings.map(|(name, _)| name).collect()
    };
    for _ in 0..10_000 {
        let template = text(16);
        let sections = [
            section("A", &text(8)),
            section("B", &text(8)),
            section("C", &text(8)),
        ];
        let without = filled(&template, &[]).text;
        let with = filled(&template, &sections).text;
        assert_eq!(names(&with), names(&without), "{template:?} gave {with:?}");
        assert_eq!(boxes(&with), boxes(&without), "{template:?} gave {with:?}");
        let mut all = starts(&with).into_iter();
        for start in starts(&without) {
            assert!(
                all.any(|other| other == start),
                "{template:?} gave {with:?}"
            );
        }
        assert!(
            add_part(&with, "ours").is_ok(),
            "{template:?} gave {with:?}"
        );
    }
}

#[test]
fn of_several_named_templates_only_the_usual_one_is_taken() {
    for (names, expected) in [
        (vec![], TemplateAt::None),
        (vec!["bug.md"], TemplateAt::Path("bug.md")),
        (vec!["bug.md", "feature.md"], TemplateAt::Several),
        (
            vec!["bug.md", "PULL_REQUEST_TEMPLATE.md"],
            TemplateAt::Path("PULL_REQUEST_TEMPLATE.md"),
        ),
        (
            vec!["bug.md", ".github/pull_request_template.txt"],
            TemplateAt::Path(".github/pull_request_template.txt"),
        ),
        // It only looks like one.
        (
            vec!["bug.md", "pull_request_template_old.md"],
            TemplateAt::Several,
        ),
    ] {
        assert_eq!(choose_template(&names), expected, "{names:?}");
    }
}

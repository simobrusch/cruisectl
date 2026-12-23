use super::*;

fn section(level: u8, title: &str, text: &str) -> Section {
    let (title, text) = (title.into(), text.into());
    Section { level, title, text }
}

fn empty_in(template: &str, text: &str) -> Vec<String> {
    let template = sections(template);
    let names = empty(&template, text);
    names.into_iter().map(str::to_string).collect()
}

#[test]
fn headings_are_sections() {
    let text = "before\n# A `b` *c* <!-- d -->\n\ne\n### F ###\n<!-- g -->\nh\n\nI\n---\nj";

    let found = sections(text);

    let expected = [
        section(1, "A b c", "e"),
        section(3, "F", "h"),
        section(2, "I", "j"),
    ];
    assert_eq!(found, expected);
}

#[test]
fn a_heading_in_code_a_hint_a_list_or_a_quote_is_none() {
    let text = "# A\n```\n# b\n```\n<!--\n# c\n-->\n- # d\n\n> # e\n\n#\n";

    let titles: Vec<_> = sections(text).into_iter().map(|s| s.title).collect();

    assert_eq!(titles, ["A"]);
}

#[test]
fn an_empty_section_is_named() {
    let template = "## Who\n<!-- a person -->\n## What\n## Why\n";

    assert_eq!(empty_in(template, template), ["Who", "What", "Why"]);
    let text = "## Who\nA buyer\n## What\n<!-- pay -->\n\n## Why\n\n";
    assert_eq!(empty_in(template, text), ["What", "Why"]);
}

#[test]
fn what_the_template_said_is_nothing() {
    let template = "## Story\nAs a\nI want\n## Criteria\n- [ ]\n- [ ] Tested\n1.\n\n---\n";

    assert_eq!(empty_in(template, template), ["Story", "Criteria"]);
    // Ticked, doubled and moved, but nothing new.
    let text = "## Story\n  As a  \n## Criteria\n* [x] Tested\n- [ ]\n- [ ] \n-\n> \n1.\n***\n";
    assert_eq!(empty_in(template, text), ["Story", "Criteria"]);
    let text = "## Story\nAs a buyer\n## Criteria\n- [ ] Paid\n";
    assert_eq!(empty_in(template, text), [""; 0]);
}

#[test]
fn a_heading_stands_for_those_below_it() {
    let template = "# Story\n## Who\n## Why\n# Notes\n";

    assert_eq!(empty_in(template, template), ["Who", "Why", "Notes"]);
}

#[test]
fn a_removed_section_and_an_added_one_are_not_named() {
    let template = "## A\n## B\n";

    assert_eq!(empty_in(template, "## B\n## C\n"), ["B"]);
}

#[test]
fn sections_with_one_title_share_what_the_template_said() {
    let template = "## A\none\n## A\ntwo\n";

    assert_eq!(empty_in(template, "## A\ntwo\n## A\none\n"), ["A", "A"]);
    assert_eq!(empty_in(template, "## A\nthree\n## A\ntwo\n"), ["A"]);
    // One was removed.
    assert_eq!(empty_in(template, "## A\ntwo\n"), ["A"]);
}

#[test]
fn a_number_is_something() {
    let template = "## Points\n\n## Steps\n1.\n";

    assert_eq!(
        empty_in(template, "## Points\n5.\n## Steps\n1.\n"),
        ["Steps"]
    );
    assert_eq!(
        empty_in(template, "## Points\n5\n## Steps\n1. Pay\n"),
        [""; 0]
    );
}

#[test]
fn text_below_a_heading_without_a_title_belongs_to_the_one_before() {
    let template = "## Who\n## Why\n";

    assert_eq!(
        empty_in(template, "## Who\n#\nA buyer\n## Why\n##\n"),
        ["Why"]
    );
}

/// Markdown makes a heading of a line above `---`.
#[test]
fn a_line_across_the_page_makes_no_section_of_the_text_above() {
    let template = "## Who\n## Why\n";
    assert_eq!(
        empty_in(template, "## Who\nA buyer\n---\n## Why\n"),
        ["Why"]
    );

    // Unless the template has such a heading.
    let template = "Who\n---\nWhy\n---\n";
    assert_eq!(empty_in(template, "Who\n---\nWhy\n---\nMoney\n"), ["Who"]);
}

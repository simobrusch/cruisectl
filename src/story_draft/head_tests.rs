use super::*;

/// The mistake in a head with these lines, which start at line 2.
fn mistake(lines: &str) -> (usize, String) {
    let text = format!("---\n{lines}\n---\nbody\n");
    let head = split(&text);
    assert_eq!(head.text, "body\n", "{lines}");
    let [mistake] = head.mistakes.try_into().expect("one mistake");
    assert!(!mistake.serious);
    (mistake.line, mistake.message)
}

#[test]
fn the_head_is_read() {
    let text =
        "---\ntitle: \"[Billing] \"\n\n# a note\nlabels: api, 'web'\nepic: PAY-7\n---\n# A\n";

    let head = split(text);

    assert_eq!(head.title, "[Billing] ");
    assert_eq!(head.labels, ["api", "web"]);
    assert_eq!(head.epic, Some(StoryKey("PAY-7".into())));
    assert_eq!((head.text, head.first_line), ("# A\n", 8));
    assert_eq!(head.mistakes, []);
}

#[test]
fn other_ways_to_write_it_work() {
    let head = split("---  \nlabels: [api, \"web\"]\ntitle: Say \"hi\": now\nepic:\n---");

    assert_eq!(head.labels, ["api", "web"]);
    assert_eq!(head.title, "Say \"hi\": now");
    assert_eq!((head.epic, head.text), (None, ""));
}

#[test]
fn a_text_without_a_head_stays_as_it_is() {
    for text in [
        "",
        "# A\n---\ntitle: b\n---\n",
        "\n---\n---\n",
        "----\na\n----\n",
        // Lines across the page.
        "---\n# A\nb: c\n---\nd\n",
        "---\n---\n",
        "---\nb: c\nd\n---\n",
        "---\nhttps://example.com\n---\n",
        "---\nSee also: d\n---\n",
        "---\nb: c\n\ntitle: d\n",
        "---",
    ] {
        let head = split(text);

        assert_eq!((head.text, head.first_line), (text, 1));
        assert_eq!((head.title.as_str(), head.mistakes), ("", vec![]));
    }
}

#[test]
fn keys_count_in_any_case() {
    let head = split("---\nTitle: a\nLABELS: api\nEpic: PAY-7\n---\n");

    assert_eq!((&*head.title, &head.labels[..]), ("a", &["api".into()][..]));
    assert!(head.epic.is_some() && head.mistakes.is_empty());
    let twice = "\"Title\" is there twice. The first one counts.";
    assert_eq!(mistake("title: a\nTitle: b"), (3, twice.into()));
}

#[test]
fn a_head_without_a_known_key_is_a_mistake_and_stays() {
    let text = "---\n\nlabel: api\nkind-of: b\nempty:\n---\nbody\n";

    let head = split(text);

    assert_eq!((head.text, head.first_line), (text, 1));
    let [mistake] = &head.mistakes[..] else {
        panic!("{:?}", head.mistakes);
    };
    assert_eq!(mistake.line, 3);
    let message = "No key up to the next --- is known, so all of it is part of the text. Use \
                   title, labels or epic.";
    assert_eq!(mistake.message, message);
}

#[test]
fn a_mistake_is_named_with_its_line() {
    let unknown = "\"label\" is not known here. Use title, labels or epic.";
    assert_eq!(mistake("title: a\nlabel: b"), (3, unknown.into()));
    let form = "Write \"key: value\", such as \"labels: api, web\".";
    assert_eq!(mistake("labels:\n  - api"), (3, form.into()));
    assert_eq!(mistake("title\nepic: PAY-7"), (2, form.into()));
    let twice = "\"title\" is there twice. The first one counts.";
    assert_eq!(mistake("title: a\ntitle: b"), (3, twice.into()));
    let label = "The label \"two words\" has a space, which Jira doesn't allow.";
    assert_eq!(mistake("labels: two words"), (2, label.into()));
    let epic = "\"seven\" is not the key of an epic, such as PAY-7.";
    assert_eq!(mistake("epic: seven"), (2, epic.into()));
}

#[test]
fn a_mistake_costs_only_its_line() {
    let head = split("---\nlabels: a b, web\nsize: 3\ntitle: x\ntitle: y\n---\nbody");

    assert_eq!((head.title.as_str(), head.text), ("x", "body"));
    assert_eq!(head.labels, ["web"]);
    let lines: Vec<_> = head.mistakes.iter().map(|m| m.line).collect();
    assert_eq!(lines, [2, 3, 5]);
}

#[test]
fn a_head_that_is_not_closed_is_text() {
    let text = "---\ntitle: a\n\n# A\n";

    let head = split(text);

    assert_eq!((head.text, head.first_line, &*head.title), (text, 1, ""));
    let [mistake] = &head.mistakes[..] else {
        panic!("{:?}", head.mistakes);
    };
    assert_eq!(mistake.line, 1);
    let message = "The head that starts here needs another line with --- at its end.";
    assert_eq!(mistake.message, message);
}

#[test]
fn keys_of_epics_are_recognized() {
    for (key, good) in [
        ("PAY-7", true),
        ("A_B2-10", true),
        ("PAY-", false),
        ("-7", false),
        ("7A-1", false),
        ("PAY-7x", false),
        ("PAY 7-1", false),
    ] {
        let text = format!("---\nepic: {key}\n---\n");
        assert_eq!(split(&text).epic.is_some(), good, "{key}");
    }
}

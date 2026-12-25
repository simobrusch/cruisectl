use pulldown_cmark::{Event, Options, Parser};

use super::*;

fn with_part(text: &str, part: &str) -> String {
    add_part(text, part).expect("a place")
}

/// Everything that people can see, without the looks.
fn seen(text: &str) -> String {
    let events = Parser::new_ext(text, Options::ENABLE_TASKLISTS);
    let words = events.filter_map(|event| match event {
        Event::Text(words) | Event::Code(words) => Some(words.to_string()),
        Event::Html(_) | Event::InlineHtml(_) => None,
        _ => Some("\n".into()),
    });
    words.collect()
}

#[test]
fn our_part_stands_at_the_end() {
    let ours = format!("{START}\n\npart\n\n{END}\n");
    for (text, gap) in [
        ("", ""),
        ("Yes", "\n\n"),
        ("Yes  \r\n", "\n"),
        ("Yes\n\n", ""),
        ("Yes\r\n\r\n\r\n", ""),
        ("Yes\n \n", ""),
        ("\n", "\n"),
    ] {
        assert_eq!(with_part(text, " part\n\n"), format!("{text}{gap}{ours}"));
    }
}

/// Whatever is open at the end of a template would swallow our part.
#[test]
fn an_open_template_hides_nothing() {
    for above in [
        "<!-- open",
        "```\nopen",
        "~~~",
        "<details>\n\nopen",
        "<DETAILS open><summary>a</summary>",
        "<details>\n<!-- </details> -->",
        "</details><details>",
        "<pre>\nopen",
        "<script>",
        "<![CDATA[",
        "<?a",
    ] {
        let text = with_part(above, "Written by an agent");
        assert!(text.starts_with(START), "{text}");
        assert!(text.ends_with(above), "{text}");
        assert!(seen(&text).contains("Written by an agent"), "{text}");
        assert_eq!(own_part(&text), Ok("Written by an agent"));
    }
    for above in [
        "<details>a</details>",
        "`<details>`",
        "<!-- <details> -->",
        "<details>\n\n</details>",
        "```\n<details>\n```",
        "<!-- a -->",
        "- a\n\n  ```\n  b",
        "    code",
        "| a |\n|---|",
    ] {
        assert!(with_part(above, "x").starts_with(above), "{above}");
    }
}

#[test]
fn text_of_the_user_survives() {
    let before = with_part("Mine\r\n", "one");
    let edited = before.replace("Mine\n", "Mine, @anna  \r\nFixes #12") + "\r\nAfter\r\n";
    let after = replace_part(&edited, "two").expect("a place");
    assert_eq!(after, edited.replace("\none\n", "\ntwo\n"));
    assert_eq!(own_part(&after), Ok("two"));
}

#[test]
fn a_page_that_was_edited_in_a_browser_still_has_our_part() {
    let part = "---\n\nStory: x\n\n```\na\n```";
    let text = with_part("Mine", part).replace('\n', "\r\n");
    let read = own_part(&text).expect("a part");
    assert_eq!(read, part.replace('\n', "\r\n"));
    assert_eq!(part_hash(read), part_hash(part));
    let after = replace_part(&text, "two").expect("a place");
    assert!(
        after.starts_with(&format!("Mine\r\n\r\n{START}")),
        "{after:?}"
    );
}

#[test]
fn without_its_marks_nothing_is_written() {
    let whole = with_part("a", "b");
    for (text, why) in [
        ("a".to_string(), PartMissing::Gone),
        (String::new(), PartMissing::Gone),
        (whole.replace(START, ""), PartMissing::Damaged),
        (whole.replace(END, ""), PartMissing::Damaged),
        (format!("{whole}{whole}"), PartMissing::Doubled),
        (format!("{whole}\n{END}"), PartMissing::Doubled),
        (format!("{START}\n{whole}"), PartMissing::Doubled),
        (
            whole.replace(END, &format!("{END} and more")),
            PartMissing::Damaged,
        ),
        (format!("{END}\n{START}"), PartMissing::Damaged),
        // Whoever moved it into a line of theirs has changed it.
        (
            whole.replace(START, &format!("see {START}")),
            PartMissing::Damaged,
        ),
        (
            whole.replace(START, &START.replace(" -->", "")),
            PartMissing::Damaged,
        ),
    ] {
        assert_eq!(own_part(&text), Err(why), "{text}");
        assert_eq!(replace_part(&text, "c"), Err(why), "{text}");
    }
}

#[test]
fn a_part_can_not_end_itself() {
    let part = format!("```\n{END}\n{START}\n```");
    let whole = with_part("a", &part);
    let read = own_part(&whole).expect("one part");
    assert_eq!(part_hash(read), part_hash(&part));
    let again = replace_part(&whole, &part).expect("a place");
    assert_eq!(again, whole);
}

#[test]
fn nobody_gets_a_second_part() {
    let whole = with_part("a", "b");
    assert_eq!(add_part(&whole, "c"), Err(PartMissing::Doubled));
    assert_eq!(add_part(END, "c"), Err(PartMissing::Damaged));
}

#[test]
fn a_hash_tells_two_parts_apart() {
    assert_ne!(part_hash("a"), part_hash("b"));
    assert_eq!(part_hash("a\r\nb\n"), part_hash("a\nb"));
    let hash = part_hash("a").0.expect("a hash");
    assert_eq!(
        hash,
        "ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb"
    );
}

#[test]
fn a_text_that_github_would_refuse_is_not_written() {
    let whole = with_part(&"é".repeat(65_000), "b");
    assert_eq!(
        replace_part(&whole, &"c".repeat(1_000)),
        Err(PartMissing::TooLong)
    );
    let long = "a".repeat(65_500);
    assert_eq!(add_part(&long, "b"), Err(PartMissing::TooLong));
    let fits = replace_part(&whole, &"c".repeat(300)).expect("a place");
    assert!(fits.chars().count() <= 65_536);
}

#[test]
fn each_reason_is_a_sentence() {
    let whys = [
        PartMissing::Gone,
        PartMissing::Doubled,
        PartMissing::Damaged,
        PartMissing::TooLong,
    ];
    for (at, why) in whys.iter().enumerate() {
        let text = why.to_string();
        assert!(
            text.contains("cruisectl's part") && text.ends_with('.'),
            "{text}"
        );
        assert!(
            whys[..at].iter().all(|other| other.to_string() != text),
            "{text}"
        );
    }
}

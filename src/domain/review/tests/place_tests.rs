//! Where a finding is, and whether it is there at all.

use super::*;

fn place_of(case: &Case, path: Value, line: Value) -> Option<Place> {
    let mut one = finding(line, LEAK);
    one["path"] = path;
    let review = case.review(&found(vec![one]));
    assert!(review.findings[0].starts_round(), "it still counts");
    review.findings[0].place.clone()
}

fn place(path: &str, line: Option<u32>, found: Found) -> Place {
    Place {
        path: path.into(),
        line,
        found,
    }
}

#[test]
fn a_finding_without_a_place_is_marked() {
    let case = Case::new();
    let cases = [
        (json!(PAY), json!(5), Found::Yes),
        (json!(PAY), json!(6), Found::NoLine),
        (json!(PAY), json!(null), Found::Yes),
        (json!("src/made_up.rs"), json!(5), Found::NoFile),
        (json!("src/made_up.rs"), json!(null), Found::NoFile),
    ];
    for (path, line, found) in cases {
        let number = line
            .as_u64()
            .map(|line| u32::try_from(line).expect("small"));
        let expected = place(path.as_str().expect("path"), number, found);
        assert_eq!(place_of(&case, path, line), Some(expected));
    }
    assert_eq!(place_of(&case, json!(null), json!(5)), None);
    assert_eq!(place_of(&case, json!(" "), json!(5)), None);
}

#[test]
fn a_line_that_can_not_be_one_is_not_there() {
    for line in [json!(0), json!(-1), json!(2.5), json!(4_294_967_298_u64)] {
        let found = place_of(&Case::new(), json!(PAY), line.clone());
        assert_eq!(found, Some(place(PAY, None, Found::NoLine)), "{line}");
    }
}

#[test]
fn a_file_that_nobody_could_read_is_not_called_wrong() {
    let case = Case {
        changes: vec![
            file("big.json", Some(Text::TooLarge("1a2b".into()))),
            file("logo.png", Some(Text::NotText("3c4d".into()))),
            file("latest", Some(Text::Link("../releases/2".into()))),
            file("vendor", Some(Text::Submodule("5e6f".into()))),
            file("gone.rs", None),
        ],
        ..Case::new()
    };
    let cases = [
        ("big.json", Some(7), Found::Unread),
        ("logo.png", Some(1), Found::Unread),
        ("latest", Some(1), Found::Unread),
        ("vendor", Some(1), Found::Unread),
        ("big.json", None, Found::Yes),
        // A deleted file has no lines any more.
        ("gone.rs", Some(1), Found::NoLine),
        ("gone.rs", None, Found::Yes),
    ];
    for (path, line, found) in cases {
        let of_answer = place_of(&case, json!(path), json!(line));
        assert_eq!(of_answer, Some(place(path, line, found)), "{path}");
    }
}

#[test]
fn a_path_from_the_folder_is_the_same_path() {
    let found = place_of(&Case::new(), json!("./src/pay.rs"), json!(1));
    assert_eq!(found, Some(place(PAY, Some(1), Found::Yes)));

    let answer = with("/criteria/1/proof/path", json!("./src/pay.rs"));
    let review = Case::new().review(&answer);
    let target = Target::Change {
        path: PAY.into(),
        line: 3,
    };
    assert_eq!(review.criteria[1].proposal.target, Some(target));
}

#[test]
fn a_path_that_does_not_exist_is_safe_to_keep() {
    let long = format!("src/\u{1b}[2J\n{}", "a".repeat(100_000));

    let found = place_of(&Case::new(), json!(long), json!(1)).expect("place");

    assert_eq!(found.found, Found::NoFile);
    assert!(found.path.starts_with("src/[2J a"), "{}", found.path);
    assert!(found.path.chars().count() < 1_000);
}

/// A repo may have a file with a strange name, which only its exact name opens.
#[test]
fn the_path_of_a_changed_file_stays_exact() {
    let strange = "src/a\u{200b}b.rs";
    let case = Case {
        changes: vec![file(strange, Some(Text::Whole("one\n".into())))],
        ..Case::new()
    };

    let found = place_of(&case, json!(strange), json!(1));

    assert_eq!(found, Some(place(strange, Some(1), Found::Yes)));
}

#[test]
fn the_old_name_of_a_renamed_file_leads_to_the_new_one() {
    let renamed = |now: Option<Text>| FilePair {
        old_path: Some("src/old.rs".into()),
        ..file(PAY, now)
    };
    let case = Case {
        changes: vec![renamed(Some(Text::Whole(CODE.into())))],
        ..Case::new()
    };
    let found = place_of(&case, json!("src/old.rs"), json!(2));
    assert_eq!(found, Some(place(PAY, Some(2), Found::Yes)));

    // There can be a new file with the old name.
    let new = file("src/old.rs", Some(Text::Whole("one\n".into())));
    for changes in [vec![renamed(None), new.clone()], vec![new, renamed(None)]] {
        let case = Case {
            changes,
            ..Case::new()
        };
        let found = place_of(&case, json!("src/old.rs"), json!(1));
        assert_eq!(found, Some(place("src/old.rs", Some(1), Found::Yes)));
    }
}

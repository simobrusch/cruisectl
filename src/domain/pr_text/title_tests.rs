use super::*;

const NONE: &[String] = &[];

fn of(kind: &str, title: &str, pattern: Option<&str>, habit: &[String]) -> String {
    let story = TitleStory {
        key: "PAY-12",
        title,
        kind,
    };
    super::title(story, pattern, habit)
}

fn plain(title: &str) -> String {
    of("Story", title, None, NONE)
}

fn with(pattern: &str, title: &str) -> String {
    of("Story", title, Some(pattern), NONE)
}

/// Ten merged ones, of which so many are Conventional Commits.
fn habit(conventional: usize, subject: &str) -> Vec<String> {
    let conventional = (0..conventional).map(|at| format!("feat(web): {subject} {at}"));
    conventional
        .chain((0..).map(|at| format!("Release {at}")))
        .take(10)
        .collect()
}

#[test]
fn the_setting_decides() {
    assert_eq!(
        with("{type}: {title} ({key})", "Pay by card"),
        "feat: pay by card (PAY-12)"
    );
    assert_eq!(
        with("[{key}] {title}", "Pay by card"),
        "[PAY-12] Pay by card"
    );
    let habit = habit(10, "add");
    assert_eq!(
        of("Bug", "Pay", Some("{key} {title}"), &habit),
        "PAY-12 Pay"
    );
}

#[test]
fn words_of_the_story_are_no_part_of_the_pattern() {
    assert_eq!(
        with("{title} {key}", "Show {key} and {title}"),
        "Show {key} and {title} PAY-12"
    );
}

#[test]
fn without_a_setting_the_last_titles_decide() {
    assert_eq!(
        of("Story", "Pay by card", None, &habit(8, "add")),
        "feat: pay by card"
    );
    assert_eq!(
        of("Story", "Pay by card", None, &habit(7, "add")),
        "PAY-12 Pay by card"
    );
    assert_eq!(plain("Pay by card"), "PAY-12 Pay by card");
    // Only the last ten count.
    let mut long_ago = habit(7, "add");
    long_ago.extend(habit(10, "add"));
    assert_eq!(of("Story", "Pay", None, &long_ago), "PAY-12 Pay");
}

#[test]
fn only_known_types_are_a_habit() {
    for (title, counts) in [
        ("fix: pay", true),
        ("Fix(web, api)!: pay", true),
        ("web: pay", false),
        ("fix : pay", false),
        ("fix:pay", false),
        ("fix(: pay", false),
        ("fix(): pay", false),
        ("fix(a)(b): pay", false),
        ("fix", false),
        ("fix: ", false),
    ] {
        let habit = vec![title.to_string(); 10];
        let expected = if counts { "feat: x" } else { "PAY-12 x" };
        assert_eq!(of("Story", "x", None, &habit), expected, "{title}");
    }
}

#[test]
fn a_bug_is_a_fix() {
    let habit = habit(10, "add");
    for (kind, expected) in [
        ("Bug", "fix: x"),
        ("Production bug", "fix: x"),
        ("Fehler", "fix: x"),
        ("Documentation", "docs: x"),
        ("Task", "feat: x"),
        ("", "feat: x"),
        ("Debugging", "feat: x"),
    ] {
        assert_eq!(of(kind, "x", None, &habit), expected, "{kind}");
    }
}

#[test]
fn a_type_in_the_story_isnt_there_twice() {
    let habit = habit(10, "add");
    assert_eq!(
        of("Story", "Fix(api)!: Pay", None, &habit),
        "fix(api)!: pay"
    );
    assert_eq!(with("{type}: {title}", "docs: Pay"), "docs: pay");
    assert_eq!(with("{key} {title}", "docs: Pay"), "PAY-12 docs: Pay");
}

/// The usual rules for such titles: a small letter first, no full stop, 100 characters.
#[test]
fn a_conventional_title_keeps_the_usual_rules() {
    let small = habit(10, "add");
    for (title, expected) in [
        ("Pay by card.", "feat: pay by card"),
        ("Pay by card...", "feat: pay by card"),
        ("API returns 500", "feat: api returns 500"),
        ("GitHub login", "feat: github login"),
        ("Écrire", "feat: écrire"),
        ("3-D Secure", "feat: 3-D Secure"),
    ] {
        assert_eq!(of("Story", title, None, &small), expected);
    }
    let key = with("{type}: {key} {title}", "Pay by card.");
    assert_eq!(key, "feat: PAY-12 Pay by card");
    let long = of("Story", &"Pay by card ".repeat(20), None, &small);
    assert!(long.starts_with("feat: pay by card Pay"), "{long}");
    assert!(long.ends_with(['y', 'd']) || long.ends_with('…'), "{long}");
    assert!((90..=100).contains(&long.chars().count()), "{long}");
}

#[test]
fn a_repo_with_capital_letters_keeps_them() {
    assert_eq!(
        of("Story", "Pay by card", None, &habit(10, "Add")),
        "feat: Pay by card"
    );
    let mut mixed = habit(8, "add");
    mixed.extend([
        "build(deps): Bump x".to_string(),
        "build(deps): Bump y".into(),
    ]);
    mixed.drain(8..10);
    assert_eq!(of("Story", "Pay", None, &mixed), "feat: pay");
}

#[test]
fn a_long_title_is_cut_at_a_word_and_keeps_its_key() {
    let cut = with("{title} ({key})", &"Pay by card ".repeat(40));
    assert!(cut.ends_with("… (PAY-12)"), "{cut}");
    assert!((240..=256).contains(&cut.chars().count()), "{cut}");
    assert!(!cut.contains(" … "), "{cut}");
    let at_a_space = plain(&format!("{} yy zzzzzz", "x".repeat(245)));
    assert!(at_a_space.ends_with("x yy…"), "{at_a_space}");
    let one_word = plain(&"é".repeat(400));
    assert_eq!(one_word.chars().count(), 256);
    assert!(one_word.ends_with("é…"), "{one_word}");
    // Half a number would be another one.
    let number = format!("{} #123456", "x".repeat(244));
    assert!(plain(&number).ends_with("x…"), "{}", plain(&number));
    let long_pattern = format!("{} {{key}}", "x".repeat(400));
    assert_eq!(with(&long_pattern, "Pay").chars().count(), 256);
}

#[test]
fn a_title_is_one_line_and_does_nothing_on_github() {
    for (title, expected) in [
        ("Pay\nby\u{202e}  card\t", "PAY-12 Pay by card"),
        ("Fixes #12", "PAY-12 Fixes # 12"),
        ("Ask @anna", "PAY-12 Ask @ anna"),
        ("Pay [skip ci]", "PAY-12 Pay (skip ci)"),
        ("\u{200b} ", "PAY-12"),
    ] {
        assert_eq!(plain(title), expected);
    }
    // The type becomes the closing word.
    let fix = of("Bug", "#12 crashes", Some("{type}: {title}"), NONE);
    assert_eq!(fix, "fix: # 12 crashes");
    let calls = with("{type}: {title}", "Ask @anna.");
    assert_eq!(calls, "feat: ask @ anna");
    let token = format!("ghp_{}", "a1B2".repeat(9));
    assert_eq!(plain(&format!("Use {token}")), "PAY-12 Use (hidden)");
    assert_eq!(
        plain(&format!("{} {token}", "x".repeat(230))),
        format!("PAY-12 {} (hidden)", "x".repeat(230))
    );
}

#[test]
fn a_story_without_a_title_has_its_key() {
    let habit = habit(10, "add");
    assert_eq!(of("Story", " ", None, &habit), "feat: PAY-12");
    assert_eq!(with("{title}", ""), "PAY-12");
    assert_eq!(with("{type}: {title}", "."), "feat: .");
}

#[test]
fn every_title_can_be_sent() {
    const PIECES: [&str; 24] = [
        " ",
        " ",
        "\n",
        "a",
        "Pay",
        "É",
        "@",
        "anna",
        "#",
        "12",
        "fix",
        "fix: ",
        "Closes ",
        "[",
        "skip ci",
        "]",
        "{key}",
        "{title}",
        "{",
        ".",
        "\u{202e}",
        "&#64;",
        "/",
        "word word word word word word word word ",
    ];
    let patterns = [
        None,
        Some("{type}: {title}"),
        Some("{title} #{key}"),
        Some("fixes {title} ({key})"),
    ];
    let habits = [habit(10, "add"), habit(0, "")];
    let mut random = fastrand::Rng::with_seed(13);
    for _ in 0..5_000 {
        let count = random.usize(..20);
        let story: String = (0..count)
            .map(|_| PIECES[random.usize(..PIECES.len())])
            .collect();
        let pattern = patterns[random.usize(..patterns.len())];
        let habit = &habits[random.usize(..2)];
        let title = of("Bug", &story, pattern, habit);
        let has_type = pattern.map_or(habit == &habits[0], |pattern| pattern.contains("{type}"));
        let size = title.chars().count();
        assert!((1..=256).contains(&size), "{story:?} gave {title:?}");
        assert_eq!(title, one_line(&title), "{story:?}");
        let calls = title.match_indices('@').any(|(at, _)| {
            title[at + 1..].starts_with(char::is_alphanumeric)
                && !title[..at].ends_with(|c: char| c.is_ascii_alphanumeric())
        });
        assert!(!calls, "{story:?} gave {title:?}");
        assert_eq!(title, quiet(&title), "{story:?}");
        if has_type && title != "fix: PAY-12" {
            assert!(
                size <= 100 && title.starts_with("fix: ") && !title.starts_with("fix: P"),
                "{story:?} gave {title:?}"
            );
        }
    }
}

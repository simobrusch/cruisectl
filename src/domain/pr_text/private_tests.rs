use super::*;

fn places() -> Places {
    let of = |names: &[&str]| names.iter().map(ToString::to_string).collect();
    Places {
        work: of(&["/home/alex/.local/works/3", "/data/works/3"]),
        copies: of(&["/home/alex/.local/agent-temp/"]),
        home: of(&["/home/alex", "/data/alex/"]),
    }
}

#[test]
fn a_path_starts_at_the_folder_of_the_work() {
    for (text, expected) in [
        (
            "See /home/alex/.local/works/3/src/pay.rs:4.",
            "See src/pay.rs:4.",
        ),
        ("(/data/works/3/a) `/data/works/3/b`", "(a) `b`"),
        // The folder itself, at the end of the text and of a sentence.
        ("cd /home/alex/.local/works/3", "cd (work folder)"),
        ("In /data/works/3/", "In (work folder)/"),
        ("In /data/works/3.", "In (work folder)."),
        ("-I/data/works/3/include", "-Iinclude"),
        ("/data/works/3/.github/a", ".github/a"),
        // Another folder, which still tells no name.
        ("/home/alex/.local/works/31/a", "~/.local/works/31/a"),
        // Copies for the tests have a new name each time.
        (
            "at /home/alex/.local/agent-temp/12ab34cd~56ef78ab/src/pay.rs",
            "at src/pay.rs",
        ),
        (
            "/home/alex/.local/agent-temp/12ab34cd~56ef78ab",
            "(work folder)",
        ),
        ("/home/alex/.local/agent-temp", "(work folder)"),
    ] {
        assert_eq!(without_places(text, &places()), expected, "{text}");
    }
}

#[test]
fn the_home_folder_has_no_name() {
    for (text, expected) in [
        ("/home/alex/notes", "~/notes"),
        ("/home/alex", "~"),
        ("It is in /home/alex.", "It is in ~."),
        ("-I/home/alex/include", "-I~/include"),
        ("\"/data/alex\"", "\"~\""),
        ("x/home/alex/é", "x~/é"),
        ("/home/alexandra", "/home/alexandra"),
        ("/home/alex.old", "/home/alex.old"),
    ] {
        assert_eq!(without_places(text, &places()), expected, "{text}");
    }
    let nothing = Places {
        work: vec![String::new(), "/".into()],
        ..Places::default()
    };
    assert_eq!(without_places("/a é", &nothing), "/a é");
}

const STORY: StoryNames<'_> = StoryNames {
    key: "PAY-1",
    title: "Pay by  Card (Contoso)",
    site: Some("shop.atlassian.net"),
};

#[test]
fn the_title_of_the_story_stays_here() {
    for (text, expected) in [
        (
            "Does pay by card\n (CONTOSO), at last",
            "Does the story, at last",
        ),
        ("Pay by card (Contoso)", "the story"),
        ("Repay by card (Contoso)", "Repay by card (Contoso)"),
        ("Pay by card", "Pay by card"),
        ("Ünï pay by card (contoso)", "Ünï the story"),
    ] {
        assert_eq!(without_story(text, &STORY), expected, "{text}");
    }
    let one = StoryNames {
        title: "Cards",
        ..STORY
    };
    assert_eq!(without_story("Takes cards", &one), "Takes cards");
}

#[test]
fn the_address_of_jira_stays_here() {
    for (text, expected) in [
        (
            "See [PAY-1](https://Shop.Atlassian.net/browse/PAY-1?a=b#c).",
            "See [PAY-1]((hidden)).",
        ),
        (
            "shop.atlassian.net/x and é,shop.atlassian.net",
            "(hidden) and é,(hidden)",
        ),
        ("https://other.example/a", "https://other.example/a"),
    ] {
        assert_eq!(without_story(text, &STORY), expected, "{text}");
    }
    let nowhere = StoryNames {
        site: Some(" "),
        ..STORY
    };
    assert_eq!(without_story("a b", &nowhere), "a b");
}

#[test]
fn a_title_that_repeats_the_story_is_known() {
    for (title, repeats) in [
        ("feat: pay by card (contoso)", true),
        ("Pay-by-card Contoso!", true),
        ("Take cards in the form", false),
        ("Pay by card", false),
        ("", false),
    ] {
        assert_eq!(repeats_story(title, &STORY), repeats, "{title}");
    }
    let nameless = StoryNames {
        title: " ",
        ..STORY
    };
    assert!(!repeats_story("Take cards", &nameless));
}

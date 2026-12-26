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
        ("-L/data/works/3/lib", "-Llib"),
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

/// The text for a public repo, where the story has had these titles.
fn public(text: &str, titles: &[&str], site: Option<&str>) -> String {
    with(titles, site, |private| private.taken_out(text))
}

fn with<T>(titles: &[&str], site: Option<&str>, look: impl FnOnce(&Private<'_>) -> T) -> T {
    let titles: Vec<String> = titles.iter().map(ToString::to_string).collect();
    let story = StoryNames {
        titles: &titles,
        texts: &[],
        site,
    };
    look(&Private {
        story: Some(story),
        ..nothing_private()
    })
}

const TITLE: &str = "Pay by  Card (Contoso)";
const SITE: Option<&str> = Some("shop.atlassian.net");

#[test]
fn the_title_of_the_story_stays_here() {
    for (text, expected) in [
        (
            "Does pay by card\n (CONTOSO), at last",
            "Does the story, at last",
        ),
        ("Pay by card (Contoso)", "the story"),
        ("\"Pay-by-card_contoso\"", "\"the story\""),
        ("P ay by c.ard contoso", "the story"),
        // Their parts tell as much.
        ("Repay by card (Contoso)", "Repay the story"),
        ("Pay by card (Contosos)", "the story (Contosos)"),
        ("Pay by card", "the story"),
        ("Pay by card at home", "the story at home"),
        ("Repay by cards", "Repay by cards"),
        (
            "\u{dc}n\u{ef} pay by card (contoso)",
            "\u{dc}n\u{ef} the story",
        ),
        (
            "pay by card (contoso) pay by card contoso",
            "the story the story",
        ),
    ] {
        assert_eq!(public(text, &[TITLE], SITE), expected, "{text}");
    }
    assert_eq!(public("Takes cards", &["Cards"], SITE), "Takes cards");
    assert_eq!(public("Takes cards", &[" ", "?!"], SITE), "Takes cards");
    // An older one can be the start of the one now.
    let titles = ["Pay by card", "Pay by card at home"];
    assert_eq!(public("Pay by card at home", &titles, SITE), "the story");
}

#[test]
fn the_address_of_jira_stays_here() {
    for (text, expected) in [
        (
            "See [PAY-1](https://Shop.Atlassian.net/browse/PAY-1?a=b#c).",
            "See [PAY-1]((hidden)).",
        ),
        (
            "shop.atlassian.net/x and \u{e9},shop.atlassian.net",
            "(hidden) and \u{e9},(hidden)",
        ),
        ("https://other.example/a", "https://other.example/a"),
    ] {
        assert_eq!(public(text, &[TITLE], SITE), expected, "{text}");
    }
    assert_eq!(public("a b", &[TITLE], Some(" ")), "a b");
}

#[test]
fn a_title_that_repeats_the_story_is_known() {
    let repeats = |title: &str, titles: &[&str]| {
        with(titles, SITE, |private| private.is_title_of_story(title))
    };
    for (title, is_so) in [
        ("feat: pay by card (contoso)", true),
        ("Pay-by-card Contoso!", true),
        ("Pay by `card` contoso", true),
        ("Pay by card", true),
        ("Take cards in the form", false),
        ("Pay by cards", false),
        ("", false),
    ] {
        assert_eq!(repeats(title, &[TITLE]), is_so, "{title}");
    }
    assert!(!repeats("Take cards", &[" "]));
    // A single word says nothing of its own either.
    assert!(repeats("feat: Cards", &["Cards"]));
}

/// This is the last look, so it has to see what a reader can put together.
#[test]
fn private_words_are_seen_however_they_are_written() {
    let count = |text: &str| with(&["Pay by card"], SITE, |private| private.count_in(text));
    for text in [
        "Pay by card",
        "<!-- pay by card -->",
        "Pay by ca<b></b>rd",
        "`Pay by ca<b></b>rd`",
        "Pay&nbsp;by ca\\&#114;d",
        "[Pay](https://example.com) [by](https://example.com) card",
        "# Pay\n\nby\n\n* card",
        "https://example.com/pay%20by%20card",
        "https://shop%2Eatlassian.net",
        "shop . atlassian . net",
    ] {
        assert!(count(text) > 0, "{text}");
    }
    for text in [
        "",
        "Pay by cards",
        "100%2",
        "atlassian.net",
        "Pay, by %C3%A9",
    ] {
        assert_eq!(count(text), 0, "{text}");
    }
    assert!(count("Pay by card, pay by card") > count("Pay by card"));
}

#[test]
fn logins_and_folders_are_private_everywhere() {
    let places = places();
    let private = Private {
        places: &places,
        story: None,
        without_logins: &|text| text.replace("hunter22", "***"),
    };
    assert_eq!(
        private.taken_out("hunt\u{200b}er22 in /home/alex"),
        "*** in ~"
    );
    for text in ["hunt**er22**", "/home/`alex`"] {
        assert!(private.count_in(text) > 0, "{text}");
    }
    assert_eq!(private.count_in("Pay by card in ~/a"), 0);
}

/// "Log in" is a title, and "login" is a word like any other.
#[test]
fn a_short_title_is_not_found_inside_of_a_word() {
    for (title, text) in [
        ("Log in", "The login form checks the LOGIN name."),
        ("Sign up", "The signup page"),
        ("Set up", "The setup of `CI`"),
        ("Check out", "The checkout"),
    ] {
        assert_eq!(public(text, &[title], SITE), text);
        let is_seen = |private: &Private<'_>| {
            private.count_in(text) > 0 || private.is_title_of_story("Add a login form")
        };
        assert!(!with(&[title], SITE, is_seen), "{title}");
    }
    assert_eq!(public("Now log in", &["Log in"], SITE), "Now the story");
    assert_eq!(public("Now log-in", &["Log in"], SITE), "Now the story");
    // Nobody writes these for another reason.
    let title = "Pay by card";
    assert_eq!(public("`paybycard` is", &[title], SITE), "`the story` is");
    let title = "Refund vouchers";
    assert_eq!(public("RefundVouchers", &[title], SITE), "the story");
}

fn beside<T>(texts: &[&str], look: impl FnOnce(&Private<'_>) -> T) -> T {
    let texts: Vec<String> = texts.iter().map(ToString::to_string).collect();
    let story = StoryNames {
        titles: &[],
        texts: &texts,
        site: None,
    };
    look(&Private {
        story: Some(story),
        ..nothing_private()
    })
}

#[test]
fn a_whole_line_of_the_story_is_taken_out_like_its_title() {
    let texts = ["Visa works", "Contoso pays us per card and month."];
    let taken_out = |text: &str| beside(&texts, |private| private.taken_out(text));
    assert_eq!(taken_out("Now \"visa works\"."), "Now \"the story\".");
    assert_eq!(
        taken_out("Since contoso pays us per card and month. It counts them"),
        "Since the story It counts them"
    );
    assert_eq!(taken_out("Visa doesn't work"), "Visa doesn't work");
    assert!(beside(&texts, |private| private
        .is_title_of_story("feat: Visa works")));
}

/// Nobody gets there by chance.
#[test]
fn many_words_of_the_story_in_a_row_are_seen() {
    let line = "As the owner of a shop I want to see at once who has paid by card (Contoso).";
    let count = |text: &str| beside(&[line], |private| private.count_in(text));
    for text in [
        "I want to see at once who paid",
        "So they see at once who has **paid by card** (contoso)",
        "see at once\nwho has paid",
        "SEE-AT-ONCE-WHO-HAS-PAID",
        "\u{dc}n\u{ef}: see at once who has paid \u{e9}",
    ] {
        assert!(count(text) > 0, "{text}");
    }
    for text in [
        "",
        "The owner sees at once who has paid",
        "A list shows who has paid by them",
        "I want to see it",
    ] {
        assert_eq!(count(text), 0, "{text}");
    }
}

/// They are in any number and in the name of any commit.
#[test]
fn single_letters_and_digits_in_a_row_are_no_words() {
    let line = "The levels are 1 2 3 4 5 6 and a b c d e f";
    let text = "Commit 123456 and abcdef0";
    assert_eq!(beside(&[line], |private| private.count_in(text)), 0);
}

/// One place in the code can be in the story and in the words of the agent.
#[test]
fn a_path_or_an_address_is_no_row_of_words() {
    let line = "The old check is in src/pay/form/card/visa/check.rs for now";
    let text = "See src/pay/form/card/visa/check.rs for it";
    assert_eq!(beside(&[line], |private| private.count_in(text)), 0);
}

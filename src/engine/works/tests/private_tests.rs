//! Nothing that only this computer or the story knows gets out, however it is written.

use serde_json::json;

use super::draft_tests::{TITLE, opened, says, with_message};
use super::*;
use crate::secrets::Secret;

const LOGIN: &str = "Hunter22";
const NAMELESS: &str = "Change by an agent";

/// Only letters and digits, as somebody could still read them.
fn letters(text: &str) -> String {
    let letters = text.chars().filter(|c| c.is_alphanumeric());
    letters.collect::<String>().to_lowercase()
}

/// The public pull request of an agent that has this title and says these words everywhere.
/// `message` is what the commit has to say.
async fn public(story: &str, title: &str, words: &str, message: &str, titles: &[&str]) -> FakePr {
    let said = json!({
        "title": title,
        "summary": words,
        "sections": [{ "heading": "Why", "text": words }],
    });
    let plan = Plan {
        is_public: true,
        template: Some("## Why\n".into()),
        titles: titles.iter().map(ToString::to_string).collect(),
        ..with_message(message)
    };
    opened(plan, says(&said), |team| {
        team.change_story(|now| now.title = story.into());
        team.hidden.add(vec![Secret::new(LOGIN)]);
    })
    .await
}

#[tokio::test(start_paused = true)]
async fn markdown_hides_nothing_that_is_private() {
    let mut told = Vec::new();
    for (story, words) in [
        (TITLE, "It does Pay by **card** now."),
        (TITLE, "It does *Pay by* card now."),
        (TITLE, "It does Pay by ca**rd** now."),
        (TITLE, "It does \"Pa\u{200b}y by card\" now."),
        (TITLE, "It does Pay&#8203; by c&#97;rd now."),
        (TITLE, "It does `Pay&nbsp;by card` now."),
        (TITLE, "- Pay by\n  card"),
        (TITLE, "> Pay by\n> card"),
        (TITLE, "- Pay\n- by\n- card"),
        (TITLE, "Pay by\n\ncard"),
        (TITLE, "```\nPay by\ncard\n```"),
        (TITLE, "| Pay by | card |\n|---|---|\n| a | b |"),
        (TITLE, "It has `Pay by` card now."),
        (TITLE, "Pay-by-card works, and pay_by_card too."),
        (TITLE, "It does P a y by c a r d now."),
        (TITLE, "Pay [by](https://example.com) card"),
        (TITLE, "Pay by ca<b></b>rd"),
        (TITLE, "See [it](https://example.com/pay-by-card)"),
        (TITLE, "\u{ff30}ay by card"),
        ("Rename user_id for Contoso", "Rename user\\_id for Contoso"),
        ("Search & pay for Contoso", "Search &amp; pay for Contoso"),
        (
            "\u{c9}tape f\u{fc}r Contoso",
            "E\u{301}tape fu\u{308}r Contoso",
        ),
        (TITLE, "See https://shop\\.atlassian\\.net/browse/PAY-1"),
        (TITLE, "See https://shop.atl\u{200b}assian.net/browse/PAY-1"),
        (
            TITLE,
            "See https://shop&#46;atlassian&period;net/browse/PAY-1",
        ),
        (TITLE, "See https://shop%2Eatlassian%2Enet/browse/PAY-1"),
        (TITLE, "See [it](https://shop.atlassian.net/browse/PAY-1)"),
        (TITLE, "It is in /home/al\u{200b}ex/a and /home/**alex**"),
        (TITLE, "The key is Hunter\\22"),
        (TITLE, "The key is Hunt~~er~~22"),
        (TITLE, "The key is Hunt*er22"),
        (TITLE, "The key is Hunt\u{200b}er22, or Hunt&#101;r22"),
    ] {
        let message = "Add a form";
        let pr = public(story, message, words, message, &[]).await;
        let private = [story, "shop.atlassian", "/home/alex", LOGIN];
        let is_told = |text: &&str| letters(&pr.body).contains(&letters(text));
        let is_told = private.iter().any(is_told);
        let other = ["E\u{301}", "%2E", "\u{ff30}"];
        if is_told || other.iter().any(|text| pr.body.contains(text)) {
            told.push(format!("{words:?}:\n{}", pr.body));
        }
    }
    assert!(told.is_empty(), "{}", told.join("\n\n"));
}

/// The words of the agent can become private only beside those of the template. What is on
/// GitHub can't be taken back, so they stay away as a whole.
#[tokio::test(start_paused = true)]
async fn words_that_become_private_in_their_place_are_left_out() {
    let said = json!({
        "title": "Add a form",
        "summary": "It has a form.",
        "sections": [{ "heading": "Pay by", "text": "card, or by phone" }],
    });
    let plan = Plan {
        is_public: true,
        template: Some("## Pay by\n".into()),
        ..with_message("Add a form")
    };
    let pr = opened(plan, says(&said), |_| {}).await;
    assert!(pr.body.starts_with("## Pay by\n\n<!--"), "{}", pr.body);
    assert!(!pr.body.contains("It has a form"), "{}", pr.body);
    let left_out = "cruisectl left its words out, since they tell something that isn't public.";
    assert!(pr.body.contains(left_out), "{}", pr.body);
}

/// Words that only look a bit like the private ones stay.
#[tokio::test(start_paused = true)]
async fn what_is_not_private_is_told() {
    let words = "People can pay by cards. See `src/card.rs` and https://example.com/atlassian.";
    let pr = public(TITLE, "Add a form", words, "Add a form", &[]).await;
    assert_eq!(pr.body.matches("People can pay by cards.").count(), 2);
    assert_eq!(pr.body.matches("`src/card.rs`").count(), 2, "{}", pr.body);
}

#[tokio::test(start_paused = true)]
async fn a_title_with_an_invisible_sign_is_still_the_one_of_the_story() {
    for title in ["Pa\u{200b}y by card", "Pay by `card`", "Pay by ca&#114;d"] {
        let pr = public(TITLE, title, "x", NAMELESS, &[]).await;
        assert_eq!(pr.title, NAMELESS, "{title}");
    }
}

/// The first letter of a title can become a small one, and then nobody would find it.
#[tokio::test(start_paused = true)]
async fn a_title_that_starts_with_a_known_login_loses_it() {
    let titles = ["fix: round totals"; 10];
    let message = "feat: *** opens it";
    let pr = public(TITLE, "Hunter22 opens it", "x", message, &titles).await;
    assert_eq!(pr.title, message);
}

/// The same for a title that comes from Jira.
#[tokio::test(start_paused = true)]
async fn the_title_of_a_story_loses_a_known_login() {
    let message = "feat: *** opens it";
    let plan = Plan {
        titles: vec!["fix: round totals".into(); 10],
        ..with_message(message)
    };
    let pr = opened(plan, says(&json!({})), |team| {
        team.change_story(|now| now.title = "Hunter\u{200b}22 opens it".into());
        team.hidden.add(vec![Secret::new(LOGIN)]);
    })
    .await;
    assert_eq!(pr.title, message);
}

/// The agent can still use the one that it was told first.
#[tokio::test(start_paused = true)]
async fn a_title_from_before_a_rename_stays_private_too() {
    let words =
        |title: &str, summary: &str| json!({ "title": title, "summary": summary, "sections": [] });
    let team = Team::new([
        Turn::plans(),
        says(&words("Pay by card", "It does Pay by card.")),
        Turn {
            adds: "+more",
            ..says(&words("", ""))
        },
    ]);
    let plan = Plan {
        is_public: true,
        tests_want: Some("more".into()),
        ..with_message(NAMELESS)
    };
    let stage = Stage::with_team(plan, settings(), Some(team.clone()));
    stage.start().await;
    let id = stage.works.add(new_work(1)).await.expect("add");
    stage.until_step(id, Step::Test).await;
    team.change_story(|now| now.title = "Something else".into());
    stage.until_held(id).await;

    let pr = stage.world.truth().prs[0].clone();
    assert_eq!(pr.title, NAMELESS);
    assert!(pr.body.contains("It does the story."), "{}", pr.body);
}

/// Only the words that somebody could see through are missing.
#[tokio::test(start_paused = true)]
async fn what_an_agent_says_elsewhere_stays() {
    let said = json!({
        "title": NAMELESS,
        "summary": "It logs Hunt~~er~~22",
        "sections": [{ "heading": "Why", "text": "Nobody could pay." }],
    });
    let plan = Plan {
        template: Some("## Why\n".into()),
        ..with_message("PAY-1 Pay by card")
    };

    let pr = opened(plan, says(&said), |team| {
        team.hidden.add(vec![Secret::new(LOGIN)]);
    })
    .await;

    assert!(!pr.body.contains("Hunt"), "{}", pr.body);
    assert!(pr.body.contains("left its words out"), "{}", pr.body);
    assert!(pr.body.contains("Nobody could pay."), "{}", pr.body);
}

/// The public pull request of an agent whose story has these lines, and that says this.
async fn quoting(title: &str, words: &str, message: &str) -> FakePr {
    let said = json!({
        "title": title,
        "summary": words,
        "sections": [{ "heading": "Why", "text": words }],
    });
    let plan = Plan {
        is_public: true,
        template: Some("## Why\n".into()),
        ..with_message(message)
    };
    opened(plan, says(&said), |team| {
        team.change_story(|now| {
            now.criteria = vec![
                "Visa works".into(),
                "Contoso sees at once which of its shops has paid".into(),
            ];
        });
    })
    .await
}

/// An agent can take the words of the story for its own.
#[tokio::test(start_paused = true)]
async fn no_text_of_the_story_gets_into_a_public_repo() {
    for (words, private) in [
        ("Now Visa works.", "visaworks"),
        ("Now Vi**sa** works.", "visaworks"),
        (
            "One sees at once which of its shops has paid.",
            "seesatoncewhich",
        ),
        ("One sees `at once` which of its shops", "seesatoncewhich"),
    ] {
        let pr = quoting("Add a form", words, "Add a form").await;
        assert!(
            !letters(&pr.body).contains(private),
            "{words}:\n{}",
            pr.body
        );
    }
    for title in ["Visa works", "See at once which of its shops has paid"] {
        let pr = quoting(title, "It has a form.", NAMELESS).await;
        assert_eq!(pr.title, NAMELESS, "{title}");
        assert!(pr.body.contains("It has a form."), "{}", pr.body);
    }
}

/// Nobody who quotes a criterion quotes its label.
#[tokio::test(start_paused = true)]
async fn a_criterion_without_its_label_does_not_get_into_a_public_repo() {
    for (criterion, quote) in [
        (
            "AC1: Refunds arrive in two days",
            "Refunds arrive in two days",
        ),
        ("Then Contoso gets a refund", "Contoso gets a refund"),
        ("The user can pay back", "Pay back"),
    ] {
        let said = json!({
            "title": quote,
            "summary": format!("It has a form. Now {quote}."),
            "sections": [],
        });
        let plan = Plan {
            is_public: true,
            ..with_message(NAMELESS)
        };
        let pr = opened(plan, says(&said), |team| {
            team.change_story(|now| now.criteria = vec![criterion.into()]);
        })
        .await;
        assert_eq!(pr.title, NAMELESS, "{criterion}");
        assert!(!pr.body.contains(quote), "{criterion}: {}", pr.body);
        assert!(pr.body.contains("It has a form."), "{}", pr.body);
    }
}

/// The story can change after the agent has read it.
#[tokio::test(start_paused = true)]
async fn texts_from_before_a_change_stay_private_too() {
    let words = |summary: &str| json!({ "title": "", "summary": summary, "sections": [] });
    let team = Team::new([
        Turn::plans(),
        says(&words("Now Visa works.")),
        Turn {
            adds: "+more",
            ..says(&words(""))
        },
    ]);
    let plan = Plan {
        is_public: true,
        tests_want: Some("more".into()),
        ..with_message(NAMELESS)
    };
    let stage = Stage::with_team(plan, settings(), Some(team.clone()));
    stage.start().await;
    let id = stage.works.add(new_work(1)).await.expect("add");
    stage.until_step(id, Step::Test).await;
    team.change_story(|now| now.criteria = vec!["Yen work".into()]);
    stage.until_held(id).await;

    let body = stage.world.truth().prs[0].body.clone();
    assert!(body.contains("Now the story."), "{body}");
}

/// Most stories have such a subtask, and many criteria begin with a number.
#[tokio::test(start_paused = true)]
async fn usual_words_beside_a_story_stay_in_a_public_text() {
    for (title, words) in [
        ("Add a form with unit tests", "Unit tests cover the form."),
        ("Say which card is shown", "A message is shown."),
    ] {
        let said = json!({ "title": title, "summary": words, "sections": [] });
        let plan = Plan {
            is_public: true,
            ..with_message(title)
        };
        let pr = opened(plan, says(&said), |team| {
            team.change_story(|now| {
                now.criteria = vec!["404 is shown".into()];
                now.subtasks[0].title = "Unit tests".into();
            });
        })
        .await;
        assert_eq!(pr.title, title);
        assert!(pr.body.contains(words), "{}", pr.body);
    }
}

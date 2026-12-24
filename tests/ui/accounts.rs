//! What goes away when another Jira account counts.

use cruisectl::domain::*;
use cruisectl::protocol::{ActionOutcome, ToEngine};
use cruisectl::ui::app::Effect;

use super::backlog::backlog;
use super::choosing::{field, needs, ways};
use super::detail_support::*;
use super::lists::{assert_shows, go_to};
use super::reading::*;
use super::support::*;

const CLOSED: &str = "The Jira account changed, so the open story is closed.";

/// Both sites have the same stories, so only the name tells them apart.
fn account(site: &str) -> JiraAccount {
    JiraAccount {
        site: site.into(),
        email: "alex@shop.example".into(),
        board: 7,
    }
}

fn of(site: &str) -> Snapshot {
    Snapshot {
        account: Some(account(site)),
        ..real_snapshot()
    }
}

fn logged_out() -> Snapshot {
    let nobody = Person {
        id: String::new(),
        name: String::new(),
    };
    Snapshot {
        me: nobody,
        stories: Vec::new(),
        sprints: Vec::new(),
        columns: Vec::new(),
        ..of("shop.example")
    }
}

fn whole_text() -> StoryDetails {
    StoryDetails {
        description: vec![paragraph("The whole text.")],
        ..whole(142)
    }
}

/// The Story tab with the whole text of the first site.
fn open_story() -> Ui {
    let mut ui = detail(of("shop.example"), story(142));
    ui.keys("2");
    ui.app.on_tick(now());
    answer(&mut ui, 1, 142, Ok(whole_text()));
    assert!(ui.shows("The whole text."), "{}", ui.text());
    ui
}

#[test]
fn an_open_story_closes_with_its_account() {
    for next in [of("other.example"), logged_out()] {
        let mut ui = open_story();
        ui.app.on_tick(at(20));

        show(&mut ui, next);
        // Was on its way already.
        answer(&mut ui, 2, 142, Ok(whole_text()));

        assert_eq!(ui.bottom().trim(), CLOSED);
        assert!(!ui.shows("The whole text."), "{}", ui.text());
        assert_eq!(ui.app.on_tick(at(40)), []);
    }
}

#[test]
fn a_new_token_of_the_same_account_closes_nothing() {
    let mut ui = open_story();
    show(&mut ui, of("shop.example"));
    assert!(ui.shows("The whole text."), "{}", ui.text());
}

/// Two changes of the first site, with the IDs 1 and 2.
fn asked_for_two() -> Ui {
    let mut ui = Ui::probes();
    show(&mut ui, of("shop.example"));
    assert_eq!(ui.keys("L").len(), 1);
    ui.app.on_message(can_undo(1, "PAY-129 to Done"));
    assert_eq!(ui.keys("u").len(), 1);
    ui
}

#[test]
fn questions_go_with_the_account_and_so_do_late_ones() {
    let mut ui = asked_for_two();
    ui.app.on_message(needs(1, vec![field("Reason", &[])]));
    ui.keys("Too slow");
    assert!(ui.shows("Too slow"), "{}", ui.text());

    show(&mut ui, of("other.example"));

    assert!(!ui.shows("Too slow"), "{}", ui.text());
    ui.app.on_message(ways(2, &["Done", "Won't do"]));
    assert!(!ui.shows("Won't do"), "{}", ui.text());
    let text = "The Jira account changed, so nothing was changed.";
    assert_eq!(ui.bottom().trim(), text);
}

#[test]
fn an_answer_that_was_sent_does_not_come_back_as_a_question() {
    let mut ui = asked_for_two();
    ui.app.on_message(needs(1, vec![field("Reason", &[])]));
    ui.keys("Too slow");
    ui.text();
    ui.key(ENTER);

    show(&mut ui, of("other.example"));
    let busy = ActionOutcome::Busy("PAY-129 is busy.".into());
    ui.app.on_message(outcome(1, busy));

    assert!(!ui.shows("Too slow"), "{}", ui.text());
    assert!(ui.shows("PAY-129 is busy."), "{}", ui.text());
}

/// What is about the engine is not about an account.
#[test]
fn the_question_about_the_engine_stays() {
    let mut ui = Ui::probes();
    show(&mut ui, of("shop.example"));
    ui.app.on_message(welcome(1, "0.0.1", 0));

    show(&mut ui, of("other.example"));

    assert!(ui.shows("Restart it?"), "{}", ui.text());
}

#[test]
fn a_selection_is_not_kept_for_the_same_keys_of_another_site() {
    let mut ui = backlog();
    show(&mut ui, of("shop.example"));
    go_to(&mut ui, "PAY-160");
    ui.keys("v");
    assert_shows(&ui, &["1 selected"]);

    show(&mut ui, of("other.example"));

    assert!(!ui.shows("selected"), "{}", ui.text());
}

#[test]
fn a_page_opens_on_the_site_of_the_data() {
    let mut ui = detail(of("other.example"), story(142));
    ui.app = ui.app.with_site(Some("shop.example".into()));

    let page = "https://other.example/browse/PAY-142";
    assert_eq!(ui.keys("o"), [Effect::Browse(page.into())]);
}

/// The engine may have another one by the time it gets the action.
#[test]
fn every_action_says_for_which_account_it_is() {
    let mut ui = Ui::probes();
    show(&mut ui, of("shop.example"));

    let mut sent = ui.keys("L");
    ui.app.on_message(needs(1, vec![field("Reason", &[])]));
    ui.keys("Too slow");
    ui.text();
    sent.extend(ui.key(ENTER));
    ui.keys("L");
    ui.app.on_message(ways(2, &["Done", "Won't do"]));
    ui.text();
    sent.extend(ui.keys("1"));

    let accounts: Vec<_> = sent
        .into_iter()
        .map(|effect| match effect {
            Effect::Send(ToEngine::Act { account, .. }) => account,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(accounts, vec![Some(account("shop.example")); 3]);
}

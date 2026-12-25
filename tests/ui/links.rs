//! Which story a pull request belongs to, and how the user says so.

use crossterm::event::KeyCode;
use cruisectl::domain::*;
use cruisectl::protocol::{ActionOutcome, ToEngine, ToUi};
use cruisectl::ui::app::Effect;

use super::detail_support::*;
use super::new_story_support::show;
use super::support::*;

fn key(number: u32) -> StoryKey {
    StoryKey(format!("PAY-{number}"))
}

/// The demo sprint, where this is known about the pull request of PAY-142.
fn linked(link: Link, story: Option<u32>, also: &[u32]) -> Snapshot {
    with(|s| {
        let pr = pr_in(s, 88);
        pr.link = link;
        pr.story = story.map(key);
        pr.also = also.iter().copied().map(key).collect();
    })
}

/// The form for the pull request of PAY-142.
fn form(s: Snapshot) -> Ui {
    let mut ui = tab(s, pr(88), "1");
    assert_eq!(ui.command(":link"), []);
    ui
}

fn sends(deed: Deed) -> Vec<Effect> {
    vec![Effect::Send(ToEngine::Do {
        id: 1,
        me: snapshot().github_me.map(|me| me.id),
        errand: Box::new(deed.into()),
        consent: Consent::None,
    })]
}

fn to(story: Option<u32>) -> Vec<Effect> {
    sends(Deed::Link {
        pr: pr_id(88),
        story: story.map(key),
    })
}

#[test]
fn a_typed_key_links_the_story() {
    let mut ui = form(snapshot());
    assert!(ui.shows("shop/billing-api#88"), "{}", ui.text());
    assert!(ui.shows("PAY-142, named in the branch"), "{}", ui.text());

    ui.keys("pay-151");

    assert_eq!(ui.key(ENTER), to(Some(151)));
}

#[test]
fn a_title_finds_the_story_too() {
    let s = snapshot();
    let story = s.stories.iter().find(|story| story.key == key(133));
    let title = story.expect("a story").title.to_uppercase();
    let mut ui = form(s);

    ui.keys(&title);

    assert_eq!(ui.key(ENTER), to(Some(133)));
}

/// `PAY-15` is also the start of others.
#[test]
fn a_whole_key_comes_first() {
    let mut s = snapshot();
    let first = s.stories[0].clone();
    s.stories.push(Story {
        key: key(15),
        id: IssueId("15".into()),
        ..first
    });
    let mut ui = form(s);

    ui.keys("PAY-15");

    assert_eq!(ui.key(ENTER), to(Some(15)));
}

#[test]
fn enter_alone_links_nothing() {
    let mut ui = form(snapshot());
    assert_eq!(ui.key(ENTER), []);

    ui.keys("nothing like this");
    assert!(ui.shows("No story matches."), "{}", ui.text());
    assert_eq!(ui.key(ENTER), []);
    assert_eq!(ui.key(ESC), []);
    assert!(!ui.shows("belong to?"), "{}", ui.text());
}

#[test]
fn the_mouse_does_the_same() {
    let mut ui = form(snapshot());
    ui.keys("PAY-15");
    assert_eq!(ui.click("PAY-151"), []);
    assert_eq!(ui.click("Enter Link"), to(Some(151)));

    let mut ui = form(snapshot());
    assert_eq!(ui.double_click("No story"), to(None));
}

#[test]
fn a_right_click_leads_to_it() {
    let mut ui = tab(snapshot(), pr(88), "1");
    ui.right_click("Nobody was asked yet");

    ui.click("Link to a story (:link)");

    assert!(ui.shows("belong to?"), "{}", ui.text());
}

#[test]
fn stories_that_it_names_come_first() {
    let mut ui = form(linked(Link::Guess, Some(151), &[133]));

    ui.key(KeyCode::Down);
    ui.key(KeyCode::Down);

    assert_eq!(ui.key(ENTER), to(Some(133)));
}

#[test]
fn only_what_the_user_said_can_be_taken_back() {
    const DECIDE: &str = "Let the branch and the title decide";
    assert!(!form(snapshot()).shows(DECIDE));

    for story in [Some(151), None] {
        let mut ui = form(linked(Link::Manual, story, &[142]));
        ui.click(DECIDE);
        let forget = Deed::ForgetLink { pr: pr_id(88) };
        assert_eq!(ui.key(ENTER), sends(forget));
    }
}

#[test]
fn a_link_that_was_refused_leaves_the_form_as_it_was() {
    let mut ui = form(snapshot());
    ui.keys("PAY-151");
    ui.key(ENTER);

    let outcome = ActionOutcome::Failed("Nothing was changed. Try again.".into());
    ui.app.on_message(ToUi::Outcome { id: 1, outcome });

    assert_eq!(ui.bottom().trim(), "Nothing was changed. Try again.");
    assert!(ui.shows("belong to?") && ui.shows("PAY-151"));
}

#[test]
fn a_guess_is_marked_as_one() {
    for (link, story, text) in [
        (Link::Guess, Some(142), "PAY-142 ?   only its text names it"),
        (Link::Manual, Some(142), "PAY-142, linked by you"),
        (Link::Manual, None, "None, as you said"),
        (Link::None, None, "None that it names"),
    ] {
        let ui = tab(linked(link, story, &[]), pr(88), "1");
        assert!(ui.shows(text), "{link:?}\n{}", ui.text());
    }
    let ui = tab(linked(Link::Branch, Some(142), &[133, 151]), pr(88), "1");
    assert!(ui.shows("PAY-133, PAY-151"), "{}", ui.text());
}

#[test]
fn the_form_for_a_link() {
    let mut ui = form(linked(Link::Guess, Some(142), &[133]));
    ui.key(KeyCode::Down);
    insta::assert_snapshot!(ui.text());
}

/// Jira doesn't have it, so it has no key to link.
#[test]
fn a_new_story_that_jira_does_not_have_is_not_offered() {
    let mut ui = tab(snapshot(), pr(88), "1");
    show(&mut ui, &[(1, None, UnsavedStage::Writing)]);
    ui.command(":link");

    ui.keys("pay by card");

    assert!(!ui.shows("new 0000"), "{}", ui.text());
    assert_eq!(ui.key(ENTER), []);
}

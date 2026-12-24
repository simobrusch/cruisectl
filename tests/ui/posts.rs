//! Writing comments and logging time with the keys.

use cruisectl::domain::*;
use cruisectl::protocol::ToEngine;
use cruisectl::ui::app::Effect;

use super::detail_support::{list, pr, story};
use super::posts_support::*;
use super::support::*;

fn starts(effects: &[Effect]) -> PostKind {
    match asked(effects).1 {
        PostRequest::Start { key, kind } => {
            assert_eq!(key.0, "PAY-142");
            kind
        }
        other => panic!("a new one, not {other:?}"),
    }
}

#[test]
fn a_comment_is_written_and_sent() {
    let mut ui = story_with(talk());
    let effects = ui.keys("c");
    assert_eq!(starts(&effects), PostKind::Comment);
    assert!(ui.shows("Asking Jira"));
    let (ask, _) = asked(&effects);
    let page = page(PostKind::Comment);
    answer(&mut ui, ask, PostAnswer::Page(Box::new(page)));
    assert!(ui.shows("Comment on PAY-142"));
    assert!(ui.shows("Who sees it: everybody who sees the story"));

    ui.keys("It works");
    ui.key(ENTER);
    ui.keys("offline.");
    let effects = ui.ctrl('s');
    let (ask, request) = asked(&effects);
    let PostRequest::Send { post, agreed } = request else {
        panic!("it is sent");
    };
    assert_eq!(post.input.text, "It works\noffline.");
    assert_eq!((post.id, agreed), (ID, None));
    assert_eq!(post.typing.seen, [VERSION]);
    assert_eq!(ui.keys("x"), [], "it waits for the answer");

    answer(&mut ui, ask, PostAnswer::Done("Sent to PAY-142.".into()));
    assert!(!ui.shows("Who sees it"));
    assert!(ui.bottom().contains("Sent to PAY-142."), "{}", ui.bottom());
    let reads = |effect: &Effect| matches!(effect, Effect::Send(ToEngine::Details { .. }));
    assert!(
        tick(&mut ui, 1).iter().any(reads),
        "the story is read again"
    );
}

#[test]
fn the_comment_under_the_cursor_is_answered() {
    let mut ui = story_with(talk());
    ui.keys("C");
    assert!(ui.bottom().contains("Go to a comment"), "{}", ui.bottom());
    at(&mut ui, "Does it work offline?");
    assert_eq!(starts(&ui.keys("C")), PostKind::Reply("31".into()));
}

#[test]
fn the_form_shows_what_is_answered_and_who_will_see_it() {
    let mut page = page(PostKind::Reply("31".into()));
    page.form.answered = Some(talk().comments[0].clone());
    page.form.audience = Some(developers());
    let ui = form_with(page);
    assert!(ui.shows("Answer on PAY-142"));
    assert!(ui.shows("Lena Brandt: Does it work offline?"));
    assert!(ui.shows("Who sees it: only the role “Developers”"));
}

#[test]
fn only_own_comments_can_be_edited() {
    let mut ui = story_with(talk());
    at(&mut ui, "Does it work offline?");
    assert_eq!(ui.keys("E"), []);
    assert!(
        ui.bottom().contains("only edit your own"),
        "{}",
        ui.bottom()
    );
    at(&mut ui, "I will look.");
    assert_eq!(starts(&ui.keys("E")), PostKind::Edit("32".into()));
}

#[test]
fn time_is_logged_with_a_few_words() {
    let mut page = page(PostKind::Time);
    page.input.started = "2026-03-10 13:00".into();
    let mut ui = form_with(page);
    assert!(ui.shows("Log time on PAY-142"));
    assert!(ui.shows("The remaining estimate goes down"));
    assert!(ui.shows("2026-03-10 13:00"));

    ui.keys("1h 30m");
    ui.key(TAB);
    ui.key(TAB);
    ui.keys("Tests");
    let input = typed(&ui.ctrl('s')).input;
    assert_eq!((&*input.spent, &*input.text), ("1h 30m", "Tests"));
    assert_eq!(input.started, "2026-03-10 13:00");
}

#[test]
fn a_closed_door_says_why() {
    let details = StoryDetails {
        closed: Closed {
            comments: Some("Comments of service projects can't be written here.".into()),
            time: Some("Time tracking is off.".into()),
        },
        ..talk()
    };
    let mut ui = story_with(details);
    for (key, why) in [("c", "service projects"), ("T", "Time tracking is off.")] {
        assert_eq!(ui.keys(key), []);
        assert!(ui.bottom().contains(why), "{}", ui.bottom());
    }
    assert!(!ui.shows("Log time"));
}

#[test]
fn a_story_in_a_list_can_be_commented_too() {
    let mut ui = list(snapshot(), &[story(142), pr(88)]);
    assert_eq!(starts(&ui.keys("c")), PostKind::Comment);
    ui.key(ESC);
    assert_eq!(starts(&ui.command(":log-time")), PostKind::Time);
    ui.key(ESC);
    ui.keys("j");
    assert_eq!(ui.keys("c"), []);
    assert!(ui.bottom().contains("Only stories"), "{}", ui.bottom());
}

#[test]
fn an_at_sign_offers_real_people() {
    let mut ui = form();
    ui.keys("Ask @le");
    assert!(ui.shows("Lena Brandt") && ui.shows("Lea Marin"));
    assert!(!ui.shows("Jonas Weber"));
    ui.key(crossterm::event::KeyCode::Down);
    ui.key(ENTER);
    ui.keys("please.");
    let input = typed(&ui.ctrl('s')).input;
    assert_eq!(input.text, "Ask @Lea Marin please.");
    let names: Vec<_> = input.people.iter().map(|x| &*x.name).collect();
    assert_eq!(names, ["Lea Marin"]);
}

#[test]
fn an_address_is_no_mention() {
    let mut ui = form();
    ui.keys("a@le");
    assert!(!ui.shows("Lena Brandt"));
    ui.keys(" @");
    ui.key(ENTER);
    let input = typed(&ui.ctrl('s')).input;
    assert_eq!(input.text, "a@le @\n", "nobody was chosen");
    assert!(input.people.is_empty());
}

#[test]
fn escape_closes_the_list_of_names_before_the_form() {
    let mut ui = form();
    ui.keys("@le");
    ui.key(ESC);
    assert!(!ui.shows("Lena Brandt"));
    assert!(ui.shows("Who sees it"));
    ui.key(ESC);
    assert!(!ui.shows("Who sees it"));
}

#[test]
fn the_form_fits_into_small_and_large_windows() {
    let mut page = page(PostKind::Reply("31".into()));
    page.form.answered = Some(talk().comments[0].clone());
    page.form.audience = Some(developers());
    page.input.text = "It works.\n\n- on the train\n- in the cellar\n".into();
    let mut ui = form_with(page);
    for size in [(80, 24), (160, 45)] {
        ui.size = size;
        assert!(ui.shows("Ctrl+s"), "{size:?}");
        assert!(ui.shows("in the cellar"), "{size:?}");
    }
    ui.size = (80, 24);
    insta::assert_snapshot!("posts_answer", ui.text());
}

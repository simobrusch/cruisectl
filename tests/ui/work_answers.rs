//! What the user tells the works of agents.

use crossterm::event::KeyCode;
use cruisectl::domain::weakened::WeakId;
use cruisectl::domain::work::{Hold, Need, Phase, UserWish, WorkRequest};
use cruisectl::domain::{Snapshot, StoryKey};
use cruisectl::protocol::ActionOutcome;

use super::detail_support::*;
use super::support::*;
use super::works_support::*;

fn told(number: u128, minutes: i64, what: UserWish) -> WorkRequest {
    WorkRequest::Tell {
        work: id(number),
        seen: ago(minutes),
        what,
    }
}

fn asking(hold: Hold) -> Snapshot {
    one(|x| {
        x.hold = Some(hold);
        x.since = ago(9);
    })
}

fn opened(s: Snapshot) -> Ui {
    open_work(s, red_page())
}

fn answer(text: &str) -> UserWish {
    UserWish::SendBack(text.into())
}

#[test]
fn a_work_goes_on_after_the_user_has_read_its_question() {
    let why = format!("{}the end", "word ".repeat(300));
    let mut ui = opened(asking(push_failed(&why)));
    ui.size = (80, 24);
    assert_eq!(asked_for(&ui.keys("a")), []);
    assert!(ui.shows("Please confirm"), "{}", ui.text());
    // Its end isn't on the screen yet.
    assert_eq!(asked_for(&ui.keys("y")), []);
    for _ in 0..40 {
        ui.keys("j");
    }
    assert!(ui.shows("the end"), "{}", ui.text());
    let (_, request) = asked_once(&ui.keys("y"));
    assert_eq!(request, told(1, 9, UserWish::Go));
}

#[test]
fn a_paused_work_goes_on_at_once() {
    let mut ui = opened(asking(Hold::Paused));
    let (_, request) = asked_once(&ui.keys("a"));
    assert_eq!(request, told(1, 9, UserWish::Go));
}

/// The engine finds out that it is another question by now.
#[test]
fn an_answer_names_the_question_that_the_user_has_read() {
    let mut ui = opened(asking(asks_about_tests()));
    ui.keys("a");
    let news = one(|x| {
        x.hold = Some(Hold::Needs(Need::NoChange));
        x.since = ago(1);
    });
    show(&mut ui, news);
    let (_, request) = asked_once(&ui.keys("y"));
    assert_eq!(request, told(1, 9, UserWish::Go));
}

#[test]
fn a_no_changes_nothing() {
    let mut ui = opened(asking(asks_about_tests()));
    ui.keys("a");
    assert_eq!(asked_for(&ui.keys("n")), []);
    assert!(!ui.shows("Please confirm"), "{}", ui.text());
}

#[test]
fn where_nothing_can_go_on_the_key_says_why() {
    let weakened = Hold::Weakened(vec![WeakId("w1".into())]);
    let cases = [
        (one(|_| {}), "asks nothing"),
        (asking(Hold::TakenOver), "You have taken over."),
        (asking(weakened), "weakened checks"),
        (one(|x| x.phase = Phase::Merged), "over"),
    ];
    for (s, why) in cases {
        let mut ui = opened(s);
        assert_eq!(asked_for(&ui.keys("a")), [], "{why}");
        assert!(ui.bottom().contains(why), "{why}\n{}", ui.text());
        assert!(!hints(&ui).contains("a Go on"), "{}", hints(&ui));
    }
}

#[test]
fn the_top_line_offers_what_works_here() {
    let mut ui = opened(asking(asks_about_tests()));
    let line = hints(&ui);
    assert!(line.contains("a Go on"), "{line}");
    assert!(line.contains("C Answer"), "{line}");
    assert!(line.contains("x Drop"), "{line}");
    ui.click("a Go on");
    assert!(ui.shows("Please confirm"), "{}", ui.text());

    // On the other tabs, these keys are for something else.
    let mut ui = opened(asking(asks_about_tests()));
    ui.keys("2");
    assert!(!hints(&ui).contains("Go on"), "{}", hints(&ui));
    assert_eq!(asked_for(&ui.keys("a")), []);
    assert!(!ui.shows("Please confirm"), "{}", ui.text());
}

#[test]
fn the_user_answers_in_their_own_words() {
    let mut ui = opened(asking(Hold::Needs(Need::GaveUp("Which bank?".into()))));
    ui.keys("C");
    assert!(ui.shows("Answer claude"), "{}", ui.text());
    assert!(ui.shows("Which bank?"), "{}", ui.text());
    assert_eq!(asked_for(&ui.ctrl('s')), []);
    assert!(ui.shows("Write something first."), "{}", ui.text());
    ui.keys("The big one");
    ui.key(ENTER);
    ui.keys("in Bern");

    let (number, request) = asked_once(&ui.ctrl('s'));
    assert_eq!(request, told(1, 9, answer("The big one\nin Bern")));
    assert!(ui.shows("The big one"), "it stays until it is saved");
    ui.app
        .on_message(outcome(number, ActionOutcome::Done(String::new())));
    assert!(!ui.shows("The big one"), "{}", ui.text());
}

#[test]
fn a_refused_answer_is_still_there() {
    let mut ui = opened(asking(asks_about_tests()));
    ui.keys("C");
    ui.keys("Use the mock");
    let (number, _) = asked_once(&ui.ctrl('s'));
    ui.app.on_message(failed(number, "This work has moved on."));

    assert!(ui.shows("Use the mock"), "{}", ui.text());
    assert!(
        ui.bottom().contains("This work has moved on."),
        "{}",
        ui.text()
    );
    assert_eq!(asked_for(&ui.ctrl('s')).len(), 1);
}

#[test]
fn an_answer_on_its_way_can_be_closed_and_comes_back_if_it_fails() {
    let mut ui = opened(asking(asks_about_tests()));
    ui.keys("C");
    ui.keys("Use the mock");
    let (number, _) = asked_once(&ui.ctrl('s'));
    ui.key(ESC);
    assert!(!ui.shows("Use the mock"), "{}", ui.text());
    ui.app.on_message(failed(number, "The disk is full."));
    assert!(ui.shows("Use the mock"), "{}", ui.text());
}

#[test]
fn an_answer_survives_the_end_of_the_engine() {
    let mut ui = opened(asking(asks_about_tests()));
    ui.keys("C");
    ui.keys("Use the mock");
    ui.ctrl('s');
    ui.app.on_disconnect();
    assert!(ui.shows("Use the mock"), "{}", ui.text());
    assert!(
        ui.bottom().contains("Look at the work again."),
        "{}",
        ui.text()
    );
    assert_eq!(asked_for(&ui.ctrl('s')), []);
    assert!(ui.shows("Use the mock"), "{}", ui.text());
}

#[test]
fn an_answer_is_thrown_away_only_after_a_yes() {
    let mut ui = opened(asking(asks_about_tests()));
    ui.keys("C");
    ui.key(ESC);
    assert!(!ui.shows("Please confirm"), "nothing was written");
    ui.keys("C");
    ui.keys("Use the mock");
    ui.key(ESC);
    assert!(ui.shows("Throw your answer away?"), "{}", ui.text());
    ui.keys("n");
    assert!(ui.shows("Use the mock"), "{}", ui.text());
    ui.key(ESC);
    ui.keys("y");
    assert!(!ui.shows("Use the mock"), "{}", ui.text());
}

#[test]
fn quitting_with_an_open_answer_asks_first() {
    let mut ui = opened(asking(asks_about_tests()));
    ui.keys("C");
    ui.keys("Use the mock");
    ui.ctrl('s');
    ui.key(ESC);
    let effects = ui.command(":q");
    assert!(
        !effects.contains(&cruisectl::ui::app::Effect::Quit),
        "{effects:?}"
    );
    assert!(ui.shows("Please confirm"), "{}", ui.text());
}

#[test]
fn where_nobody_reads_an_answer_none_is_written() {
    for (s, why) in [
        (one(|_| {}), "is at work"),
        (asking(Hold::TakenOver), "You have taken over."),
        (one(|x| x.phase = Phase::Dropped), "over"),
    ] {
        let mut ui = opened(s);
        ui.keys("C");
        assert!(ui.bottom().contains(why), "{why}\n{}", ui.text());
    }
    // Here it takes orders without having asked.
    for phase in [Phase::Checking, Phase::Clean, Phase::WithTeam] {
        let mut ui = opened(one(|x| x.phase = phase));
        ui.keys("C");
        assert!(ui.shows("Tell claude what to change"), "{}", ui.text());
    }
}

#[test]
fn a_work_is_dropped_only_after_a_yes() {
    let mut ui = opened(one(|x| x.since = ago(9)));
    assert_eq!(asked_for(&ui.keys("x")), []);
    assert!(ui.shows("Drop"), "{}", ui.text());
    assert!(ui.shows("PAY-155"), "{}", ui.text());
    assert_eq!(asked_for(&ui.keys("n")), []);
    ui.keys("x");
    let (_, request) = asked_once(&ui.keys("y"));
    assert_eq!(request, told(1, 9, UserWish::Drop));

    let mut ui = opened(one(|x| x.phase = Phase::Merged));
    ui.keys("x");
    assert!(!ui.shows("Please confirm"), "{}", ui.text());
    assert!(ui.bottom().contains("over"), "{}", ui.text());
}

/// One that asks about its tests, and one below it in another repo that is paused.
fn two_works() -> Ui {
    let mut s = asking(asks_about_tests());
    let mut other = works_in(&mut s)[0].clone();
    other.id = id(2);
    other.repo = "shop/web".into();
    other.hold = Some(Hold::Paused);
    other.since = ago(20);
    works_in(&mut s).push(other);
    let mut ui = detail(s, story(155));
    ui.size = (80, 90);
    for _ in 0..2 {
        tell_page(&mut ui, Ok(red_page()));
    }
    ui
}

#[test]
fn a_key_is_for_the_work_with_the_cursor() {
    let mut ui = two_works();
    ui.keys("x");
    assert!(ui.shows("shop/billing-api?"), "{}", ui.text());
    ui.keys("n");
    ui.keys("G");
    ui.keys("x");
    assert!(ui.shows("shop/web?"), "{}", ui.text());
    let (_, request) = asked_once(&ui.keys("y"));
    assert_eq!(request, told(2, 20, UserWish::Drop));
}

#[test]
fn a_click_is_for_the_work_that_the_user_saw() {
    let mut ui = two_works();
    let place = ui.place_of("a Go on");
    ui.buffer();
    // The cursor is on the paused one now, but nobody has seen that yet.
    ui.blind_key(KeyCode::Char('G'));
    assert_eq!(asked_for(&ui.blind_mouse(LEFT, place, 5_000)), []);
    // Once it was drawn, the same click counts.
    assert_eq!(asked_for(&ui.click("a Go on")).len(), 1);
}

#[test]
fn the_list_of_works_takes_these_keys_too() {
    let mut ui = Ui::showing(queue());
    ui.command(":queue");
    ui.keys("a");
    assert!(ui.shows("The tests failed 3 times"), "{}", ui.text());
    let (_, request) = asked_once(&ui.keys("y"));
    assert_eq!(request, told(4, 0, UserWish::Go));
    ui.keys("x");
    let (_, request) = asked_once(&ui.keys("y"));
    assert_eq!(request, told(4, 0, UserWish::Drop));
    // The list has no room for all that an answer is about.
    ui.keys("C");
    assert!(ui.bottom().contains("Open it with Enter"), "{}", ui.text());
}

#[test]
fn a_refusal_is_shown_and_nothing_is_sent_without_an_engine() {
    let mut ui = opened(asking(Hold::Paused));
    let (number, _) = asked_once(&ui.keys("a"));
    ui.app.on_message(failed(number, "The disk is full."));
    assert!(ui.bottom().contains("The disk is full."), "{}", ui.text());

    ui.app.on_disconnect();
    assert_eq!(asked_for(&ui.keys("a")), []);
    assert!(ui.bottom().contains("engine"), "{}", ui.text());
}

#[test]
fn an_answer_can_be_pasted_and_has_an_end() {
    let mut ui = opened(asking(asks_about_tests()));
    ui.keys("C");
    ui.app.on_paste(&"x".repeat(20_000));
    assert_eq!(asked_for(&ui.ctrl('s')), []);
    assert!(ui.shows("Make it shorter."), "{}", ui.text());
    ui.key(KeyCode::Esc);
    ui.keys("y");
    ui.keys("C");
    ui.app.on_paste("one\ntwo");
    let (_, request) = asked_once(&ui.ctrl('s'));
    assert_eq!(request, told(1, 9, answer("one\ntwo")));
}

/// The code of its pull request is on another tab.
#[test]
fn the_menu_of_a_work_offers_nothing_for_the_code() {
    let mut s = asking(asks_about_tests());
    works_in(&mut s)[0].story = StoryKey("PAY-142".into());
    let mut ui = detail(s, story(142));
    ui.keys("1");
    ui.click("…");
    assert!(ui.shows(" the code"), "{}", ui.text());
    ui.key(ESC);
    ui.keys("3");
    ui.click("…");
    assert!(ui.shows("Go on (a)"), "{}", ui.text());
    assert!(!ui.shows(" the code"), "{}", ui.text());
    assert!(!ui.shows("Request changes"), "{}", ui.text());
}

#[test]
fn how_an_answer_looks() {
    let mut ui = opened(asking(asks_about_tests()));
    ui.size = (80, 24);
    ui.keys("C");
    ui.keys("Use the mock server,");
    ui.key(ENTER);
    ui.keys("and not the real one.");
    insta::assert_snapshot!("answer_80x24", ui.text());
    ui.key(ESC);
    ui.keys("y");
    ui.keys("a");
    insta::assert_snapshot!("go_on_80x24", ui.text());
}

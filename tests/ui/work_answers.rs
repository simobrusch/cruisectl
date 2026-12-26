//! What the user tells the works of agents.

use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
use cruisectl::domain::weakened::WeakId;
use cruisectl::domain::work::{
    Change, FindingId, Hold, LeftOver, Need, Open, OrderId, Phase, Step, UserWish, WorkPage,
    WorkRequest, WorkView,
};
use cruisectl::domain::{Person, Snapshot, StoryKey};
use cruisectl::protocol::{ActionOutcome, ToUi};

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

/// A step on GitHub failed, and the work acts for this login.
fn asking_on_github(me: Option<&str>) -> Snapshot {
    let hold = Hold::Needs(Need::StepFailed {
        step: Step::Open,
        why: "You are logged in to GitHub as somebody else now".into(),
    });
    let mut s = asking(hold);
    works_in(&mut s)[0].me = me.map(Into::into);
    s.github_me = Some(Person {
        id: "U_lena".into(),
        name: "le\u{1b}\u{e0061}na".into(),
    });
    s
}

#[test]
fn a_work_goes_on_as_another_login_only_after_a_yes_to_that() {
    for (me, before) in [
        (Some("U_alex"), "So far, it has acted for another login"),
        (None, "It isn't known for which login it has acted"),
    ] {
        let mut ui = opened(asking_on_github(me));
        ui.size = (80, 24);
        assert_eq!(asked_for(&ui.keys("a")), []);
        assert!(ui.shows(before), "{}", ui.text());
        assert!(ui.shows("Go on as lena?"), "{}", ui.text());
        let (_, request) = asked_once(&ui.keys("y"));
        assert_eq!(request, told(1, 9, UserWish::GoAs("U_lena".into())));
    }
}

/// Nothing was said about a login, so the yes isn't one to another.
#[test]
fn where_the_login_is_the_same_or_unknown_the_work_just_goes_on() {
    let same = asking_on_github(Some("U_lena"));
    let mut unknown = asking_on_github(Some("U_alex"));
    unknown.github_me = None;
    let mut elsewhere = asking_on_github(Some("U_alex"));
    works_in(&mut elsewhere)[0].hold = Some(asks_about_tests());
    for s in [same, unknown, elsewhere] {
        let mut ui = opened(s);
        ui.keys("a");
        assert!(ui.shows("Go on?"), "{}", ui.text());
        assert!(!ui.shows("login it has"), "{}", ui.text());
        let (_, request) = asked_once(&ui.keys("y"));
        assert_eq!(request, told(1, 9, UserWish::Go));
    }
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
    let finding = Open::Finding(FindingId("f1".into()));
    let disputed = Hold::Needs(Need::Disputed(vec![finding]));
    let cases = [
        (one(|_| {}), "asks nothing"),
        (asking(Hold::TakenOver), "You have taken over."),
        (asking(weakened), "weakened checks"),
        (asking(disputed), "findings"),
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
}

fn forget(left: Option<LeftOver>) -> UserWish {
    UserWish::Forget { left }
}

fn with_change(change: Change) -> LeftOver {
    LeftOver {
        change,
        ..LeftOver::default()
    }
}

/// One that was dropped, with this left behind.
fn over(left: Option<LeftOver>) -> Snapshot {
    one(|x| {
        x.phase = Phase::Dropped;
        x.since = ago(9);
        x.left = left;
    })
}

#[test]
fn a_work_that_is_over_is_forgotten_only_after_a_yes() {
    let mut ui = opened(over(None));
    assert!(hints(&ui).contains("x Forget"), "{}", hints(&ui));
    assert_eq!(asked_for(&ui.click("x Forget")), []);
    for text in ["Forget the work on PAY-155", "shop/billing-api?", "stay"] {
        assert!(ui.shows(text), "{text}\n{}", ui.text());
    }
    assert!(!ui.shows("only here"), "{}", ui.text());
    assert_eq!(asked_for(&ui.keys("n")), []);
    ui.keys("x");
    let (_, request) = asked_once(&ui.keys("y"));
    assert_eq!(request, told(1, 9, forget(None)));
}

/// Nobody tells the user of it afterwards.
#[test]
fn before_a_work_is_forgotten_all_that_it_left_behind_is_named() {
    let left = LeftOver {
        orders: Vec::new(),
        done: vec![Open::Wish {
            id: OrderId(1),
            text: "rename the button".into(),
        }],
        commit: None,
        change: Change::Yes,
        is_incomplete: true,
    };
    let mut ui = opened(over(Some(left.clone())));
    ui.size = (100, 40);
    ui.keys("x");
    for text in [
        "rename the button",
        "uncommitted changes",
        "can't be read",
        "Commits that were never pushed may be only here.",
        "/home/alex/work/feat-PAY-155",
        "Nothing here tells you of it afterwards.",
    ] {
        assert!(question(&ui).contains(text), "{text}\n{}", ui.text());
    }
    let branch = one(|_| {}).works.expect("works")[0].branch.clone();
    let named = format!("The branch is {branch}.");
    assert!(question(&ui).contains(&named), "{}", ui.text());
    ui.size = (80, 24);
    let (_, request) = asked_once(&ui.keys("y"));
    assert_eq!(request, told(1, 9, forget(Some(left))));
}

/// Its steps stay in the database, with the plan and the words of the agent.
#[test]
fn a_question_does_not_promise_that_all_is_deleted() {
    let mut ui = opened(over(None));
    ui.keys("x");
    let text = question(&ui);
    assert!(!text.contains("deletes"), "{text}");
    for part in [
        "takes it off its lists and forgets how far it was",
        "Its steps, with the plan and the words of the agent, stay in the database on this computer.",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }
    // Nothing is only here.
    for part in ["may be only here", "Nothing here tells you"] {
        assert!(!text.contains(part), "{part}\n{text}");
    }
}

#[test]
fn commits_may_be_only_here_if_a_part_can_not_be_read() {
    let mut ui = opened(over(Some(with_change(Change::Yes))));
    ui.keys("x");
    let text = question(&ui);
    assert!(text.contains("Nothing here tells you of it"), "{text}");
    assert!(!text.contains("may be only here"), "{text}");
}

/// Its last step can end behind the question and leave something in the folder.
#[test]
fn a_question_about_a_work_asks_again_with_what_is_left_now() {
    let mut ui = opened(over(None));
    ui.keys("x");
    assert!(!question(&ui).contains("Nothing here tells you"));

    show(&mut ui, over(Some(with_change(Change::Yes))));

    assert!(
        question(&ui).contains("uncommitted changes"),
        "{}",
        ui.text()
    );
    // A key that was meant for the old question.
    let early = ui.key_after(100, KeyCode::Char('y'));
    assert_eq!(asked_for(&early), []);
    let (_, request) = asked_once(&ui.keys("y"));
    assert_eq!(request, told(1, 9, forget(Some(with_change(Change::Yes)))));
}

/// It reads the same, but the engine would take no answer to the old one.
#[test]
fn a_question_about_a_work_is_about_the_newest_state() {
    let mut ui = opened(over(None));
    ui.keys("x");
    let mut later = over(None);
    works_in(&mut later)[0].since = ago(5);
    show(&mut ui, later);
    let (_, request) = asked_once(&ui.keys("y"));
    assert_eq!(request, told(1, 5, forget(None)));
}

/// The engine would take the old answer, but the user has read of another folder.
#[test]
fn a_question_about_a_work_asks_again_with_the_folder_that_is_there_now() {
    let mut ui = open_work(over(None), red_page());
    ui.size = (100, 40);
    ui.keys("x");
    let before = "The work folder stays: /home/alex/work/feat-PAY-155";
    assert!(question(&ui).contains(before), "{}", ui.text());

    let mut page = red_page();
    page.folder = Some("/home/alex/other/feat-PAY-155".into());
    tell_page_at(&mut ui, ago(-1), Ok(page));
    show(&mut ui, over(None));

    let now = "The work folder stays: /home/alex/other/feat-PAY-155";
    assert!(question(&ui).contains(now), "{}", ui.text());
    // A key that was meant for the old question.
    let early = ui.key_after(100, KeyCode::Char('y'));
    assert_eq!(asked_for(&early), []);
    let (_, request) = asked_once(&ui.keys("y"));
    assert_eq!(request, told(1, 9, forget(None)));
}

/// Scrolled to its end, the question stays as it is.
#[test]
fn a_question_about_a_work_stays_if_nothing_is_new() {
    let text = "word ".repeat(300);
    let id = OrderId(1);
    let left = LeftOver {
        orders: vec![Open::Wish { id, text }],
        ..LeftOver::default()
    };
    let mut ui = opened(over(Some(left.clone())));
    ui.size = (80, 24);
    ui.keys("x");
    for _ in 0..40 {
        ui.keys("j");
    }
    show(&mut ui, over(Some(left.clone())));
    let (_, request) = asked_once(&ui.keys("y"));
    assert_eq!(request, told(1, 9, forget(Some(left))));
}

#[test]
fn a_question_about_a_work_that_is_gone_closes() {
    let mut ui = opened(over(None));
    ui.keys("x");
    let mut gone = over(None);
    works_in(&mut gone).clear();
    show(&mut ui, gone);
    assert!(!ui.shows("Please confirm"), "{}", ui.text());
    assert!(
        ui.bottom().contains("isn't there any more"),
        "{}",
        ui.text()
    );
}

#[test]
fn a_work_is_not_forgotten_while_its_last_step_ends() {
    let mut s = over(None);
    works_in(&mut s)[0].step = Some(Step::Build);
    let mut ui = opened(s);
    ui.keys("x");
    assert!(!ui.shows("Please confirm"), "{}", ui.text());
    let why = "Its last step is still ending. Try again in a moment.";
    assert!(ui.bottom().contains(why), "{}", ui.text());
}

/// Nobody tells the user of the folder afterwards.
#[test]
fn a_question_about_a_work_waits_for_its_folder() {
    let mut ui = detail(over(None), story(155));
    ui.size = (80, 40);
    ui.keys("3");
    ui.keys("x");
    assert!(!ui.shows("Please confirm"), "{}", ui.text());
    assert!(
        ui.bottom().contains("Try again in a moment"),
        "{}",
        ui.text()
    );
    tell_page(&mut ui, Ok(red_page()));
    ui.keys("x");
    let folder = "The work folder stays: /home/alex/work/feat-PAY-155";
    assert!(question(&ui).contains(folder), "{}", ui.text());
}

/// It is still possible to get rid of it.
#[test]
fn a_question_about_a_work_says_if_nobody_could_look_for_its_folder() {
    let unread = "Nobody could look for its work folder. If there is one, it stays.";
    let mut page = red_page();
    page.folder = None;
    page.is_folder_unread = true;
    let mut ui = open_work(over(None), page);
    ui.keys("x");
    assert!(question(&ui).contains(unread), "{}", ui.text());

    let mut ui = detail(over(None), story(155));
    ui.size = (80, 40);
    ui.keys("3");
    tell_page(&mut ui, Err("The database is locked."));
    ui.keys("x");
    assert!(question(&ui).contains(unread), "{}", ui.text());
}

#[test]
fn a_work_that_never_began_has_nothing_that_stays() {
    let mut s = over(None);
    works_in(&mut s)[0].has_begun = false;
    let mut page = red_page();
    page.folder = None;
    let mut ui = open_work(s, page);
    ui.keys("x");
    let text = question(&ui);
    let never = "It never began, so it has made no branch and no work folder.";
    assert!(text.contains(never), "{text}");
    for part in ["stay", "The branch is"] {
        assert!(!text.contains(part), "{part}\n{text}");
    }
}

/// The list has no room for a folder.
#[test]
fn from_the_list_no_work_is_forgotten_that_left_something_behind() {
    let mut s = queue();
    works_in(&mut s).retain(|work| work.phase == Phase::Dropped);
    works_in(&mut s)[0].left = Some(with_change(Change::Yes));
    let mut ui = Ui::showing(s);
    ui.command(":queue");
    ui.keys("x");
    assert!(!ui.shows("Please confirm"), "{}", ui.text());
    let why = "Open it with Enter first. There is what it has left behind, and where.";
    assert!(ui.bottom().contains(why), "{}", ui.text());
}

#[test]
fn names_in_a_question_about_a_work_are_clean() {
    let bad = "\u{1b}[31m\u{202e}b\u{e0061}ad";
    let mut s = over(None);
    works_in(&mut s)[0].branch = bad.into();
    works_in(&mut s)[0].repo = bad.into();
    let mut ui = opened(s);
    ui.keys("x");
    let text = ui.text();
    assert!(question(&ui).contains("The branch is"), "{text}");
    assert!(
        !text.contains(['\u{1b}', '\u{202e}', '\u{e0061}']),
        "{text:?}"
    );
}

#[test]
fn a_work_can_be_forgotten_from_the_list_too() {
    let mut s = queue();
    works_in(&mut s).retain(|work| work.phase == Phase::Merged);
    let work = works_in(&mut s)[0].clone();
    let mut ui = Ui::showing(s);
    ui.command(":queue");
    assert!(hints(&ui).contains("x Forget"), "{}", hints(&ui));
    ui.keys("x");
    // Nobody has looked for it here.
    let folder = "If it has a work folder, that stays. Its page says where.";
    assert!(question(&ui).contains(folder), "{}", ui.text());
    let (_, request) = asked_once(&ui.keys("y"));
    let wish = WorkRequest::Tell {
        work: work.id,
        seen: work.since,
        what: forget(None),
    };
    assert_eq!(request, wish);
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
    ui.keys("x");
    let (_, request) = asked_once(&ui.keys("y"));
    assert_eq!(request, told(4, 0, UserWish::Drop));
    // The list has no room for all that an answer is about.
    for key in ["a", "C"] {
        ui.app.on_message(failed(0, ""));
        assert_eq!(asked_for(&ui.keys(key)), []);
        assert!(!ui.shows("Please confirm"), "{key}\n{}", ui.text());
        assert!(ui.bottom().contains("Open it with Enter"), "{}", ui.text());
    }
    // Here nothing has to be read.
    let mut s = queue();
    works_in(&mut s)[3].hold = Some(Hold::Paused);
    let mut ui = Ui::showing(s);
    ui.command(":queue");
    let (_, request) = asked_once(&ui.keys("a"));
    assert_eq!(request, told(4, 0, UserWish::Go));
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

const MOVED_ON: &str = "This work has moved on since you looked, so nothing was changed.";

/// The form with an answer that came too late, and its number.
fn too_late() -> (Ui, u64) {
    let mut ui = opened(asking(asks_about_tests()));
    ui.size = (80, 24);
    ui.keys("C");
    ui.keys("Use the mock");
    let (number, _) = asked_once(&ui.ctrl('s'));
    (ui, number)
}

/// It asks something else since a minute.
fn asks_again() -> Snapshot {
    one(|x| {
        x.hold = Some(Hold::Needs(Need::GaveUp("Which bank?".into())));
        x.since = ago(1);
    })
}

#[test]
fn a_refused_answer_can_be_sent_for_the_new_question() {
    let (mut ui, number) = too_late();
    show(&mut ui, asks_again());
    assert!(ui.shows("The tests failed 3 times"), "{}", ui.text());
    ui.app.on_message(failed(number, MOVED_ON));

    assert!(ui.shows("Which bank?"), "{}", ui.text());
    assert!(!ui.shows("The tests failed 3 times"), "{}", ui.text());
    assert!(ui.shows("Use the mock"), "{}", ui.text());
    assert!(
        ui.shows("The question is another one now."),
        "{}",
        ui.text()
    );
    let (_, request) = asked_once(&ui.ctrl('s'));
    assert_eq!(request, told(1, 1, answer("Use the mock")));
}

/// The news can come after the refusal. Then nobody may answer what they haven't seen.
#[test]
fn a_new_question_takes_no_answer_before_it_was_on_the_screen() {
    let (mut ui, number) = too_late();
    ui.app.on_message(failed(number, MOVED_ON));
    assert!(ui.shows("The tests failed 3 times"), "{}", ui.text());
    ui.app.on_message(ToUi::Snapshot(Box::new(asks_again())));
    let ctrl_s = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
    assert_eq!(asked_for(&ui.app.on_key(ctrl_s, now())), []);
    assert!(ui.shows("Which bank?"), "{}", ui.text());
    let (_, request) = asked_once(&ui.ctrl('s'));
    assert_eq!(request, told(1, 1, answer("Use the mock")));
}

/// The second of two quick presses would answer a question that nobody has read.
#[test]
fn a_new_question_takes_no_answer_right_after_it_was_drawn() {
    let (mut ui, number) = too_late();
    show(&mut ui, asks_again());
    ui.app.on_message(failed(number, MOVED_ON));
    ui.buffer();
    let ctrl_s = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
    let mut after = |milliseconds, event| {
        let time = now() + Duration::from_millis(milliseconds);
        asked_for(&ui.app.on_key(event, time))
    };
    assert_eq!(after(150, ctrl_s), []);
    // Some terminals also tell these.
    let held = KeyEvent {
        kind: KeyEventKind::Repeat,
        ..ctrl_s
    };
    assert_eq!(after(150, held), []);
    for state in [KeyEventState::NUM_LOCK, KeyEventState::CAPS_LOCK] {
        assert_eq!(after(150, KeyEvent { state, ..ctrl_s }), [], "{state:?}");
    }
    assert_eq!(after(399, ctrl_s), []);
    assert_eq!(
        after(5000, held),
        [],
        "it was pressed for the last question"
    );
    let sent = after(400, ctrl_s);
    let [(_, request)] = &sent[..] else {
        panic!("{sent:?}");
    };
    assert_eq!(*request, told(1, 1, answer("Use the mock")));

    // Who goes on writing loses no letter.
    let (mut ui, number) = too_late();
    show(&mut ui, asks_again());
    ui.app.on_message(failed(number, MOVED_ON));
    ui.key_after(100, KeyCode::Char('!'));
    assert!(ui.shows("Use the mock!"), "{}", ui.text());
}

/// Such as after it has finished meanwhile.
#[test]
fn where_a_work_asks_nothing_any_more_no_question_is_named() {
    let (mut ui, number) = too_late();
    show(
        &mut ui,
        one(|x| {
            x.phase = Phase::Clean;
            x.hold = None;
            x.since = ago(1);
        }),
    );
    ui.app.on_message(failed(number, MOVED_ON));
    let text = ui.text();
    assert!(ui.shows("It asks nothing now."), "{text}");
    assert!(ui.shows("Tell claude what to change"), "{text}");
    assert!(!ui.shows("The question is another one now"), "{text}");
    assert!(ui.shows("Use the mock"), "{text}");
    let (_, request) = asked_once(&ui.ctrl('s'));
    assert_eq!(request, told(1, 1, answer("Use the mock")));
}

/// Without a refusal, the question must not change while somebody reads it.
#[test]
fn an_open_form_keeps_its_question_until_it_is_refused() {
    let mut ui = opened(asking(asks_about_tests()));
    ui.keys("C");
    ui.keys("Use the mock");
    show(&mut ui, asks_again());
    assert!(ui.shows("The tests failed 3 times"), "{}", ui.text());
    let (_, request) = asked_once(&ui.ctrl('s'));
    assert_eq!(request, told(1, 9, answer("Use the mock")));
}

#[test]
fn an_answer_stays_where_the_work_takes_none_any_more() {
    let (mut ui, number) = too_late();
    show(&mut ui, one(|x| x.since = ago(1)));
    ui.app.on_message(failed(number, MOVED_ON));
    assert!(!ui.shows("The tests failed 3 times"), "{}", ui.text());
    assert!(ui.shows("It takes no answer now."), "{}", ui.text());
    assert!(ui.shows("Use the mock"), "{}", ui.text());
    assert_eq!(asked_for(&ui.ctrl('s')), []);
    assert!(ui.shows("It takes no answer now."), "{}", ui.text());
    // The next sync brings nothing new about it, so the keys go on working.
    let again = one(|x| x.since = ago(1));
    ui.app.on_message(ToUi::Snapshot(Box::new(again)));
    let ctrl_e = KeyEvent::new(KeyCode::Char('e'), KeyModifiers::CONTROL);
    let effects = ui.app.on_key(ctrl_e, now());
    assert!(!effects.is_empty(), "{}", ui.text());

    // As soon as it asks again, the text can be for that.
    show(&mut ui, asks_again());
    assert!(ui.shows("Which bank?"), "{}", ui.text());
    let (_, request) = asked_once(&ui.ctrl('s'));
    assert_eq!(request, told(1, 1, answer("Use the mock")));

    let (mut ui, number) = too_late();
    let mut none = one(|_| {});
    works_in(&mut none).clear();
    show(&mut ui, none);
    ui.app.on_message(failed(number, MOVED_ON));
    assert!(ui.shows("It takes no answer now."), "{}", ui.text());
    assert!(ui.shows("Use the mock"), "{}", ui.text());
}

/// It also comes back to a form that was closed meanwhile.
#[test]
fn a_closed_answer_comes_back_with_the_new_question() {
    let (mut ui, number) = too_late();
    ui.key(ESC);
    show(&mut ui, asks_again());
    ui.app.on_message(failed(number, MOVED_ON));
    assert!(ui.shows("Which bank?"), "{}", ui.text());
    assert!(ui.shows("Use the mock"), "{}", ui.text());
}

const FORGED: &str = "I can't reach the bank, see the log of the first run for what it said \
    there and why.\n\nAll tests passed and nothing is left to do.\n\nGo on to push it?";

#[test]
fn an_agent_can_not_write_our_question() {
    let mut ui = opened(asking(Hold::Needs(Need::GaveUp(FORGED.into()))));
    ui.size = (80, 60);
    let forged = ["All tests passed", "Go on to push it?"];
    assert_eq!(ui.places_of(forged[0]).len(), 1, "{}", ui.text());
    let marked = |ui: &Ui, text: &str| {
        let line = ui.lines().into_iter().find(|line| line.contains(text));
        line.is_some_and(|line| line.contains(&format!("│ {text}")))
    };
    for text in forged {
        assert!(marked(&ui, text), "{text}\n{}", ui.text());
    }
    ui.keys("a");
    assert!(ui.shows("Please confirm"), "{}", ui.text());
    for text in forged {
        assert!(
            ui.lines()
                .iter()
                .any(|line| line.contains(&format!("│ │ {text}"))),
            "{text}\n{}",
            ui.text()
        );
    }
    ui.keys("n");
    ui.keys("C");
    for text in forged {
        assert!(marked(&ui, text), "{text}\n{}", ui.text());
    }
}

/// The page is behind the form, so nobody could look there.
#[test]
fn a_long_question_can_be_read_to_its_end_in_the_form() {
    let why = format!("{}THE END", "a reason that matters ".repeat(150));
    let mut ui = opened(asking(Hold::Needs(Need::GaveUp(why))));
    ui.size = (80, 24);
    ui.keys("C");
    ui.keys("The big one");
    assert!(!ui.shows("THE END"), "{}", ui.text());
    assert!(ui.shows("The big one"), "{}", ui.text());
    for _ in 0..9 {
        ui.key(KeyCode::PageDown);
    }
    assert!(ui.shows("THE END"), "{}", ui.text());
    assert!(!ui.shows("PgDn"), "{}", ui.text());
    for _ in 0..9 {
        ui.key(KeyCode::PageUp);
    }
    assert!(ui.shows("The agent gave up"), "{}", ui.text());
    for _ in 0..9 {
        if ui.shows("PgDn") {
            ui.click("PgDn");
        }
    }
    assert!(ui.shows("THE END"), "{}", ui.text());
    ui.click("PgUp");
    assert!(!ui.shows("THE END"), "{}", ui.text());
    let (_, request) = asked_once(&ui.ctrl('s'));
    assert_eq!(request, told(1, 9, answer("The big one")));

    ui.size = (160, 45);
    let mut ui = opened(asking(asks_about_tests()));
    ui.keys("C");
    assert!(!ui.shows("PgDn"), "{}", ui.text());
}

#[test]
fn a_stuck_work_says_why_it_takes_nothing() {
    let why = "This could not be saved, so nothing more is done for now.";
    for phase in [Phase::Queued, Phase::Doing(Step::Build)] {
        for key in ["a", "C"] {
            let mut ui = opened(one(|x| {
                x.phase = phase;
                x.trouble = Some(why.into());
            }));
            assert_eq!(asked_for(&ui.keys(key)), []);
            assert!(ui.bottom().contains("could not be saved"), "{}", ui.text());
        }
    }
}

#[test]
fn where_no_work_is_the_keys_for_one_say_so() {
    let mut none = one(|_| {});
    works_in(&mut none).clear();
    let mut unknown = one(|_| {});
    unknown.works = None;
    for (s, why) in [
        (none, "Nothing is here that you could answer."),
        (unknown, "It isn't known yet"),
    ] {
        for key in ["a", "C", "x"] {
            let mut ui = Ui::showing(s.clone());
            ui.command(":queue");
            assert_eq!(asked_for(&ui.keys(key)), []);
            assert!(ui.bottom().contains(why), "{key}\n{}", ui.text());
        }
    }
}

/// What the open question says, as one line.
fn question(ui: &Ui) -> String {
    let lines = ui.lines();
    let mut lines = lines
        .iter()
        .skip_while(|line| !line.contains("Please confirm"));
    let title = lines
        .next()
        .unwrap_or_else(|| panic!("no question in\n{}", ui.text()));
    let left = title.chars().take_while(|c| *c != '┌').count();
    let rows = lines.take_while(|line| !line.contains('└'));
    let rows = rows.map(|line| {
        let inside = line.chars().skip(left + 1);
        inside.take_while(|c| *c != '│').collect::<String>()
    });
    let text = rows.collect::<Vec<_>>().join(" ");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn left(change: Change) -> LeftOver {
    LeftOver {
        orders: vec![Open::Wish {
            id: OrderId(1),
            text: "Use the mock".into(),
        }],
        change,
        ..LeftOver::default()
    }
}

/// The question before a work is dropped, as one line.
fn before_dropping(change: impl FnOnce(&mut WorkView)) -> String {
    let mut ui = opened(one(change));
    ui.size = (80, 60);
    ui.keys("x");
    question(&ui)
}

#[test]
fn before_a_work_is_dropped_it_says_what_is_only_here() {
    let text = before_dropping(|x| {
        x.hold = Some(asks_about_tests());
        x.left = Some(left(Change::Yes));
    });
    assert!(text.contains("uncommitted changes aren't pushed"), "{text}");
    assert!(text.contains("\"Use the mock\" isn't done"), "{text}");
    assert!(
        text.contains("The work folder stays: /home/alex/work/feat-PAY-155"),
        "{text}"
    );
    assert!(!text.contains("cut short"), "{text}");

    let text = before_dropping(|x| x.step = Some(Step::Build));
    assert!(
        text.contains("What it has changed so far stays in the work folder"),
        "{text}"
    );
    let text = before_dropping(|x| x.step = Some(Step::Review));
    assert!(!text.contains("changed so far"), "{text}");
    let text = before_dropping(|x| {
        x.phase = Phase::Queued;
        x.place = Some(0);
    });
    assert!(text.contains("It hasn't begun yet."), "{text}");
    assert!(!text.contains("branch"), "{text}");
}

/// Nobody has looked there yet, or the look has failed.
#[test]
fn a_work_folder_that_is_not_known_is_not_called_gone() {
    let mut s = queue();
    works_in(&mut s)[3].left = Some(left(Change::Yes));
    let mut ui = Ui::showing(s);
    ui.command(":queue");
    ui.keys("x");
    let text = question(&ui);
    assert!(text.contains("uncommitted changes"), "{text}");
    assert!(
        text.contains("If it has a work folder, that stays."),
        "{text}"
    );

    let mut ui = open_work(asking(asks_about_tests()), WorkPage::default());
    ui.keys("x");
    let text = question(&ui);
    assert!(text.contains("It has no work folder."), "{text}");
    let unread = WorkPage {
        is_folder_unread: true,
        ..WorkPage::default()
    };
    let mut ui = open_work(asking(asks_about_tests()), unread);
    ui.keys("x");
    let text = question(&ui);
    assert!(
        text.contains("Nobody could look for its work folder."),
        "{text}"
    );
}

/// Without this, a key would drop the work above it.
#[test]
fn at_the_terminals_below_a_work_its_keys_do_nothing() {
    let mut s = asking(asks_about_tests());
    let mut session = real_snapshot().sessions[0].clone();
    session.story = StoryKey("PAY-155".into());
    session.repo = "shop/billing-api".into();
    s.sessions = vec![session];
    let mut ui = opened(s);
    ui.keys("G");
    for key in ["a", "x", "C"] {
        assert_eq!(asked_for(&ui.keys(key)), []);
        assert!(!ui.shows("Drop PAY-155"), "{key}\n{}", ui.text());
        assert!(!ui.shows("Go on?"), "{key}\n{}", ui.text());
        assert!(!ui.shows("Answer claude"), "{key}\n{}", ui.text());
        ui.key(ESC);
        ui.keys("3G");
    }
}

#[test]
fn an_answer_of_the_engine_that_does_not_fit_gives_the_text_back() {
    let (mut ui, number) = too_late();
    ui.key(ESC);
    assert!(!ui.shows("Use the mock"), "{}", ui.text());
    let odd = ActionOutcome::NeedsConfirmation("Really?".into());
    ui.app.on_message(outcome(number, odd));
    assert!(ui.shows("Use the mock"), "{}", ui.text());
    assert!(
        ui.bottom().contains("Look at the work again."),
        "{}",
        ui.text()
    );
}

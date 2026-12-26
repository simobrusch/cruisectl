//! Handing a story over to an agent that works by itself, on the form for its start.

use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use cruisectl::domain::work::{HandOver, Phase, WorkRequest};
use cruisectl::domain::{AgentAnswer, AgentOffer, ByItself, JiraAccount, Snapshot, StoryKey};
use cruisectl::protocol::{ActionOutcome, ToUi};
use cruisectl::ui::editor::Edited;
use insta::assert_snapshot;

use super::detail_support::show;
use super::starting::{
    STORY, after_a_move, alone, answer, asked, form, is_act, offer, offers_agent, on_story_of,
    starts, with_form,
};
use super::support::*;
use super::works_support::{asked_for, asked_once, one};

const LIVE: &str = "in a terminal, with you";
const BY_ITSELF: &str = "by itself, and asks you when it needs you";

/// Stories can be handed over.
fn both() -> AgentOffer {
    AgentOffer {
        by_itself: Some(ByItself {
            hours: 4,
            dollars: 20,
        }),
        ..offer(STORY)
    }
}

/// The user has chosen that the agent works by itself.
fn by_itself(offer: AgentOffer) -> Ui {
    let mut ui = with_form(offer);
    ui.click(LIVE);
    assert!(ui.shows(BY_ITSELF), "{}", ui.text());
    ui
}

#[track_caller]
fn hands_over(ui: &mut Ui) -> (u64, HandOver) {
    match asked_once(&ui.ctrl('s')) {
        (id, WorkRequest::Start(order)) => (id, order),
        other => panic!("{other:?}"),
    }
}

fn words(ui: &Ui) -> String {
    let rows = ui.lines();
    let rows = rows.iter().map(|row| row.trim_matches([' ', '│']));
    rows.collect::<Vec<_>>().join(" ")
}

#[track_caller]
fn says(ui: &Ui, text: &str) {
    assert!(words(ui).contains(text), "{text}\n{}", ui.text());
}

/// The moves of stories that the app sends now.
fn moves(ui: &mut Ui) -> usize {
    let effects = ui.app.on_tick(now());
    effects.iter().filter(|effect| is_act(effect)).count()
}

#[test]
fn how_a_story_is_handed_over() {
    for (columns, rows) in [(80, 24), (160, 45)] {
        let mut ui = by_itself(both());
        ui.size = (columns, rows);
        let name = format!("by_itself_{columns}x{rows}");
        assert_snapshot!(name, ui.text());
    }
}

#[test]
fn nobody_sees_a_choice_that_cant_be_made() {
    let ui = form();
    assert!(!ui.shows(LIVE), "{}", ui.text());
    assert!(!ui.shows("by itself"), "{}", ui.text());
}

/// The one that costs more has to be chosen.
#[test]
fn an_agent_works_with_the_user_unless_they_choose_otherwise() {
    let mut ui = with_form(both());
    assert!(ui.shows(LIVE), "{}", ui.text());
    starts(&ui.ctrl('s'));
}

#[test]
fn a_story_is_handed_over_as_the_user_has_seen_and_chosen_it() {
    let s = snapshot();
    let mut offer = both();
    offer.repos[1].agents[0].by_itself = Ok(alone(Some("sonnet")));
    let mut ui = with_form(offer.clone());
    // To the other repo, and then to the choice of how it works.
    ui.key(KeyCode::Right);
    ui.key(KeyCode::Down);
    ui.key(KeyCode::Down);
    ui.key(KeyCode::Right);
    says(&ui, "Claude Code, model sonnet");

    let (id, order) = hands_over(&mut ui);

    let wanted = HandOver {
        story: StoryKey(STORY.into()),
        account: s.account.clone(),
        me: s.github_me.as_ref().map(|me| me.id.clone()),
        repo: "shop/web-shop".into(),
        agent: Some("claude".into()),
        model: Some("sonnet".into()),
        branch: offer.repos[1].branch.clone().expect("a branch"),
        reviewer: alone(None).reviewer,
    };
    assert!(wanted.me.is_some());
    assert_eq!(order, wanted);
    assert!(ui.shows("Handing it over."), "{}", ui.text());
    assert_eq!(ui.ctrl('s'), [], "only once");

    let done = ActionOutcome::Done(format!("{STORY} is handed to claude."));
    ui.app.on_message(outcome(id, done));
    says(
        &ui,
        "PAY-155 is handed to claude. :queue shows how far it is.",
    );
    assert!(!ui.shows(BY_ITSELF), "{}", ui.text());
}

#[test]
fn the_user_sees_how_far_it_goes_by_itself() {
    let mut ui = by_itself(both());
    says(&ui, "after 4 hours or $20");
    says(&ui, "On GitHub, it acts as Alex");
    assert!(!words(&ui).contains("no test command"), "{}", ui.text());
    assert!(!ui.shows("You tell the agent"), "{}", ui.text());

    ui.click("shop/billing-api");
    says(&ui, "Your settings name no test command for this repo");
}

/// It sees the code and costs money too.
#[test]
fn the_agent_that_reviews_is_named() {
    let ui = by_itself(both());
    says(
        &ui,
        "After the push, a second agent reviews it: OpenCode, model openai/gpt-5.",
    );

    let mut offer = both();
    let mut other = alone(None);
    other.reviewer.name = "\u{1b}[31m\u{202e}Bad".into();
    other.reviewer.model = None;
    offer.repos[0].agents[0].by_itself = Ok(other);
    let ui = by_itself(offer);
    says(&ui, "a second agent reviews it: [31mBad.");
}

#[test]
fn a_story_moves_once_it_is_handed_over() {
    let mut ui = by_itself(both());
    let (id, _) = hands_over(&mut ui);
    assert_eq!(moves(&mut ui), 0);
    ui.app
        .on_message(outcome(id, ActionOutcome::Done("Done.".into())));
    assert_eq!(moves(&mut ui), 1);
    assert_eq!(moves(&mut ui), 0, "only once");

    let mut ui = by_itself(both());
    ui.click("goes from To Do to In Progress");
    let (id, _) = hands_over(&mut ui);
    ui.app
        .on_message(outcome(id, ActionOutcome::Done("Done.".into())));
    assert_eq!(moves(&mut ui), 0);
}

#[test]
fn after_a_refusal_the_form_is_there_with_the_reason() {
    let mut ui = by_itself(both());
    let (id, _) = hands_over(&mut ui);
    let why = "Another agent still works on the branch feat/x.";
    ui.app
        .on_message(outcome(id, ActionOutcome::Failed(why.into())));
    says(&ui, why);
    says(&ui, "after 4 hours or $20");
    assert!(ui.shows(BY_ITSELF), "{}", ui.text());
    assert_eq!(moves(&mut ui), 0);
    hands_over(&mut ui);
}

#[test]
fn a_form_that_was_closed_too_early_says_how_the_handing_over_ended() {
    let ends = [
        (
            ActionOutcome::Done(format!("{STORY} is handed to claude.")),
            "is handed to claude.",
        ),
        (
            ActionOutcome::Failed("The disk is full.".into()),
            "PAY-155 isn't handed over. The disk is full.",
        ),
    ];
    for (end, text) in ends {
        let mut ui = by_itself(both());
        ui.size = (160, 24);
        let (id, _) = hands_over(&mut ui);
        ui.key(ESC);
        assert!(
            ui.shows("The story is still being handed over."),
            "{}",
            ui.text()
        );
        ui.app.on_message(outcome(id, end));
        assert!(ui.shows(text), "{text}\n{}", ui.text());
    }
}

#[test]
fn without_an_answer_nobody_says_that_the_story_isnt_handed_over() {
    let mut ui = by_itself(both());
    ui.size = (160, 24);
    hands_over(&mut ui);
    ui.app.on_message(ToUi::Bye);
    let text = "It's unclear whether PAY-155 is handed over. Look at :queue first.";
    assert!(ui.shows(text), "{}", ui.text());
}

/// Nothing that the user has written may get lost or be left out unseen.
#[test]
fn own_words_are_for_an_agent_in_a_terminal_and_stay() {
    let mut ui = with_form(both());
    ui.key(KeyCode::Char('x'));
    assert_eq!(asked_for(&ui.ctrl('e')), []);
    ui.app.on_edited_text(Edited {
        text: Some("Only read it.".into()),
        ..Edited::default()
    });
    ui.click(LIVE);
    says(&ui, "This one doesn't get what you wrote");
    assert_eq!(ui.ctrl('e'), [], "there is nothing to write");
    let (id, _) = hands_over(&mut ui);
    ui.app
        .on_message(outcome(id, ActionOutcome::Done("Done.".into())));

    let (ask, _) = asked(&ui.keys("s"));
    answer(&mut ui, ask, AgentAnswer::Offer(Box::new(both())));
    assert!(ui.shows("Only read it."), "{}", ui.text());
}

/// Somebody else logged in to GitHub while the form was open.
#[test]
fn the_form_follows_the_login_on_github() {
    let mut ui = by_itself(both());
    let mut s = snapshot();
    let me = s.github_me.as_mut().expect("a login");
    me.id = "U_lena".into();
    me.name = "Lena".into();
    ui.app.on_message(ToUi::Snapshot(Box::new(s.clone())));

    let ctrl_s = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
    let later = now() + Duration::from_secs(1);
    assert_eq!(ui.app.on_key(ctrl_s, later), [], "it was not drawn yet");
    says(&ui, "On GitHub, it acts as Lena");
    says(&ui, "somebody else now");
    // The next sync brings nothing new about it, so the keys go on working.
    ui.app.on_message(ToUi::Snapshot(Box::new(s)));
    let (id, order) = {
        let effects = ui.app.on_key(ctrl_s, later);
        match asked_once(&effects) {
            (id, WorkRequest::Start(order)) => (id, order),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(order.me.as_deref(), Some("U_lena"));

    // Also if the engine was the first to notice it.
    let mut other = snapshot();
    other.github_me.as_mut().expect("a login").id = "U_kim".into();
    let why = "You are logged in to GitHub as somebody else now. Look at it again first.";
    ui.app
        .on_message(outcome(id, ActionOutcome::Failed(why.into())));
    show(&mut ui, other);
    assert_eq!(hands_over(&mut ui).1.me.as_deref(), Some("U_kim"));
}

#[test]
fn a_new_name_of_the_same_login_is_just_shown() {
    let mut ui = by_itself(both());
    let mut s = snapshot();
    s.github_me.as_mut().expect("a login").name = "Alex Doe".into();
    show(&mut ui, s);
    says(&ui, "On GitHub, it acts as Alex Doe.");
    assert!(!words(&ui).contains("somebody else"), "{}", ui.text());
    hands_over(&mut ui);
}

/// Without this, somebody who writes would lose letters.
#[test]
fn a_new_login_on_github_does_not_disturb_whoever_writes_to_an_agent_in_a_terminal() {
    let mut ui = with_form(both());
    for _ in 0..3 {
        ui.key(KeyCode::Tab);
    }
    let mut s = snapshot();
    s.github_me.as_mut().expect("a login").id = "U_lena".into();
    ui.buffer();
    ui.app.on_message(ToUi::Snapshot(Box::new(s)));
    ui.blind_key(KeyCode::Tab);
    assert!(!ui.shows("somebody else now"), "{}", ui.text());
    ui.key(KeyCode::BackTab);
    ui.blind_key(KeyCode::Char('Q'));
    assert!(ui.shows("Q"), "{}", ui.text());
    starts(&ui.ctrl('s'));
}

/// The engine would refuse it, and only after a sync the login can be there.
#[test]
fn without_a_known_login_on_github_nothing_is_handed_over() {
    let mut s = snapshot();
    s.github_me = None;
    let mut ui = on_story_of(s);
    let (ask, _) = asked(&ui.keys("s"));
    answer(&mut ui, ask, AgentAnswer::Offer(Box::new(both())));
    starts_nothing(&mut ui, "who is logged in to GitHub");

    show(&mut ui, snapshot());
    says(&ui, "On GitHub, it acts as Alex");
    assert!(!words(&ui).contains("who is logged in"), "{}", ui.text());
    assert!(!words(&ui).contains("somebody else"), "{}", ui.text());
    let me = snapshot().github_me.map(|me| me.id);
    assert_eq!(hands_over(&mut ui).1.me, me);
}

#[track_caller]
fn starts_nothing(ui: &mut Ui, why: &str) {
    ui.click(LIVE);
    says(ui, why);
    assert_eq!(ui.ctrl('s'), []);
}

/// Even where all the other texts stand too.
#[test]
fn in_a_small_window_the_whole_reason_of_a_refusal_is_there() {
    let mut offer = both();
    offer.repos[0].has_tests = false;
    let mut ui = with_form(offer);
    ui.size = (80, 24);
    ui.key(KeyCode::Char('x'));
    ui.ctrl('e');
    ui.app.on_edited_text(Edited {
        text: Some("Only read it.".into()),
        ..Edited::default()
    });
    ui.click(LIVE);
    says(&ui, "after 4 hours or $20");
    let (id, _) = hands_over(&mut ui);
    let why = "An earlier work on the branch feat/PAY-155-cache-customer-lookup of \
        shop/web-shop can't be read, so nobody knows how far it came. Look at that branch. If \
        you want to begin anew, set another \"branch\" for this repo in your settings.";
    ui.app
        .on_message(outcome(id, ActionOutcome::Failed(why.into())));
    says(&ui, why);
    says(&ui, "On GitHub, it acts as Alex");
    says(&ui, "Your settings name no test command for this repo");
    says(&ui, "This one doesn't get what you wrote");

    // As soon as something else is chosen, all of it is there to agree to.
    ui.click("shop/billing-api");
    says(&ui, "after 4 hours or $20");
}

/// Some can only work in one of the two ways.
#[test]
fn an_agent_that_cant_work_that_way_says_why() {
    let mut offer = both();
    offer.repos.truncate(1);
    offer.repos[0].agents[0].by_itself = Err("It has no single model.".into());
    let mut ui = by_itself(offer.clone());
    says(&ui, "It has no single model.");
    assert_eq!(ui.ctrl('s'), []);
    ui.click(BY_ITSELF);
    assert!(!ui.shows("It has no single model."), "{}", ui.text());

    offer.repos[0].agents[0].why_not = Some("Not in a terminal.".into());
    offer.repos[0].agents[0].by_itself = Ok(alone(None));
    let mut ui = with_form(offer);
    says(&ui, "Not in a terminal.");
    assert_eq!(ui.ctrl('s'), []);
    ui.click(LIVE);
    hands_over(&mut ui);
}

#[test]
fn in_a_window_that_is_too_small_nothing_is_handed_over() {
    let mut long = both();
    long.repos[0].branch = Ok(format!("feat/{}", "x".repeat(900)));
    let mut ui = with_form(long);
    ui.size = (160, 45);
    ui.click(LIVE);
    ui.size = (80, 24);
    assert!(ui.shows("Make the window larger"), "{}", ui.text());
    assert_eq!(ui.ctrl('s'), []);
    ui.size = (160, 45);
    says(&ui, "after 4 hours or $20");
    hands_over(&mut ui);
}

#[test]
fn no_agent_is_offered_for_a_story_that_one_builds_already() {
    let with = |phase| {
        move |s: &mut Snapshot| {
            let mut works = one(|work| work.phase = phase).works.expect("works");
            works[0].story = StoryKey(STORY.into());
            works[0].hold = None;
            s.works = Some(works);
        }
    };
    let ui = after_a_move(with(Phase::Queued));
    assert!(!offers_agent(&ui), "{}", ui.text());
    let ui = after_a_move(with(Phase::Dropped));
    assert!(offers_agent(&ui), "{}", ui.text());

    // A story of the same name on another site is another one.
    let ui = after_a_move(|s| {
        with(Phase::Queued)(s);
        let works = s.works.as_mut().expect("works");
        works[0].account = Some(JiraAccount {
            site: "other.example.com".into(),
            email: "alex@example.com".into(),
            board: 1,
        });
    });
    assert!(offers_agent(&ui), "{}", ui.text());
}

#[test]
fn a_name_from_github_reaches_the_terminal_only_cleaned() {
    let mut s = snapshot();
    s.github_me.as_mut().expect("a login").name = "\u{1b}[31m\u{202e}b\u{e0061}ad".into();
    let mut ui = on_story_of(s);
    let (ask, _) = asked(&ui.keys("s"));
    answer(&mut ui, ask, AgentAnswer::Offer(Box::new(both())));
    ui.click(LIVE);
    let text = ui.text();
    assert!(text.contains("bad"), "{text}");
    assert!(!text.contains(['\u{1b}', '\u{202e}']), "{text:?}");
}

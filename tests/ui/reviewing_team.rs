//! A pull request goes to the team: no draft any more, and with reviewers.

use crossterm::event::KeyCode;
use cruisectl::domain::*;
use cruisectl::protocol::{ActionOutcome, ToEngine};
use cruisectl::ui::app::Effect;

use super::detail_support::*;
use super::support::*;

/// A draft, and one that isn't.
const DRAFT: u32 = 88;
const READY: u32 = 83;

fn head(number: u32) -> Sha {
    pr_in(&mut snapshot(), number).head.clone()
}

fn form(number: u32) -> Ui {
    let mut ui = detail(snapshot(), pr(number));
    assert_eq!(ui.keys("p"), []);
    ui
}

fn sent(effects: &[Effect]) -> (u64, Errand) {
    match effects {
        [
            Effect::Send(ToEngine::Do {
                id,
                errand,
                consent: Consent::None,
                ..
            }),
        ] => (*id, (**errand).clone()),
        other => panic!("{other:?}"),
    }
}

fn ready() -> Deed {
    Deed::SetDraft {
        pr: pr_id(DRAFT),
        head: head(DRAFT),
        draft: false,
    }
}

fn ask(number: u32, people: &[&str]) -> Deed {
    Deed::AskReviewers {
        pr: pr_id(number),
        head: head(number),
        people: people.iter().map(ToString::to_string).collect(),
    }
}

fn copilot(number: u32, effort: Effort) -> Deed {
    Deed::AskCopilot {
        pr: pr_id(number),
        head: head(number),
        effort,
    }
}

#[test]
fn a_draft_is_marked_ready_before_anybody_is_asked() {
    let mut ui = form(DRAFT);
    ui.keys("lena, @shop/payments lena");
    insta::assert_snapshot!(ui.text());
    let errand = sent(&ui.ctrl('s')).1;
    assert_eq!(errand.deed, ready());
    assert_eq!(errand.then, Some(ask(DRAFT, &["lena", "shop/payments"])));
}

#[test]
fn a_draft_can_go_out_without_reviewers() {
    let mut ui = form(DRAFT);
    let errand = sent(&ui.ctrl('s')).1;
    assert_eq!((errand.deed, errand.then), (ready(), None));
}

#[test]
fn what_is_ready_needs_somebody_to_ask() {
    let mut ui = form(READY);
    assert!(ui.shows("It is no draft any more."), "{}", ui.text());
    assert_eq!(ui.ctrl('s'), []);
    assert!(ui.shows("Name a reviewer first."), "{}", ui.text());
    ui.keys("mia");
    let errand = sent(&ui.ctrl('s')).1;
    assert_eq!((errand.deed, errand.then), (ask(READY, &["mia"]), None));
}

#[test]
fn a_click_on_a_known_name_adds_it_and_another_takes_it_out() {
    let mut ui = form(DRAFT);
    ui.click("Lena");
    assert!(ui.shows("Reviewers > Lena"), "{}", ui.text());
    let (column, row) = ui.places_of("Lena").pop().expect("a name");
    ui.mouse(LEFT, (column, row));
    assert!(!ui.shows("Reviewers > Lena"), "{}", ui.text());
}

#[test]
fn flaws_and_gaps_are_named_before_it_goes_out() {
    let data = with(|s| {
        pr_in(s, DRAFT).clean = Cleanliness::NotClean {
            flaws: vec![Flaw::Conflict],
            gaps: vec![Gap::NotReadYet],
        };
    });
    let mut ui = detail(data, pr(DRAFT));
    ui.keys("p");
    let texts = [
        "It isn't clean:".to_string(),
        format!("- {}", Flaw::Conflict),
        format!("- {}", Gap::NotReadYet),
    ];
    for text in texts {
        assert!(ui.shows(&text), "{text}\n{}", ui.text());
    }
}

/// It costs money, so it is never a part of something else.
#[test]
fn copilot_has_a_question_of_its_own() {
    let mut ui = form(READY);
    ui.click("Balanced");
    let errand = sent(&ui.ctrl('s')).1;
    let expected = copilot(READY, Effort::Balanced);
    assert_eq!((errand.deed, errand.then), (expected, None));

    let mut ui = form(DRAFT);
    ui.key(KeyCode::Tab);
    ui.key(KeyCode::Right);
    let (id, errand) = sent(&ui.ctrl('s'));
    assert_eq!((errand.deed, errand.then), (ready(), None));
    let done = ActionOutcome::Done("Ready for review.".into());
    ui.app.on_message(outcome(id, done));
    ui.buffer();
    let next = ui.app.on_tick(now()).into_iter();
    let next: Vec<_> = next
        .filter(|effect| matches!(effect, Effect::Send(ToEngine::Do { .. })))
        .collect();
    assert_eq!(sent(&next).1.deed, copilot(DRAFT, Effort::Lite));
}

/// Whoever is asked gets a message, so the question before that says what speaks against
/// it.
#[test]
fn what_is_not_clean_is_named_before_others_are_asked() {
    let data = with(|s| {
        let names = ["one", "two", "three", "four"];
        pr_in(s, READY).clean = Cleanliness::NotClean {
            flaws: names.map(|name| Flaw::CheckFailed(name.into())).into(),
            gaps: Vec::new(),
        };
    });
    for deed in [ask(READY, &["mia"]), copilot(READY, Effort::Lite)] {
        let Some(Ask::Yes(question)) = question(&deed, &data) else {
            panic!("no question");
        };
        for name in ["one", "two", "three", "four"] {
            let flaw = Flaw::CheckFailed(name.into()).to_string();
            assert!(question.contains(&flaw), "{question}");
        }
    }
}

#[test]
fn copilot_is_not_among_the_people() {
    let review = |id: &str, name: &str, ai| Review {
        person: Person {
            id: id.into(),
            name: name.into(),
        },
        is_team: false,
        verdict: Verdict::Commented,
        asked: None,
        commit: None,
        ai,
    };
    let ai = AiReview {
        effort: None,
        first_line: "Overview".into(),
    };
    let data = with(|s| {
        let repo = pr_id(READY).repo;
        let is_other = |pr: &&mut Pr| pr.id.repo == repo && pr.id.number != READY;
        let other = s.prs.iter_mut().find(is_other).expect("another");
        other.reviewers.extend([
            review("900", "mia", None),
            review("901", "helpful-robot", Some(ai.clone())),
            review("902", "copilot-pull-request-reviewer", None),
        ]);
    });
    let mut ui = detail(data, pr(READY));
    ui.keys("p");
    assert!(ui.shows("Known here: "), "{}", ui.text());
    assert!(!ui.shows("robot"), "{}", ui.text());
    assert!(!ui.shows("copilot-pull"), "{}", ui.text());

    ui.keys("mia, Copilot");
    assert_eq!(ui.ctrl('s'), []);
    let why = "Choose Copilot below, it can cost money.";
    assert!(ui.shows(why), "{}", ui.text());
}

//! The question before a merge names what the form has shown, also if the list says less.

use super::*;
use crate::domain::{Cleanliness, Flaw, MergeState, Subject};

fn failed(name: &str) -> Cleanliness {
    Cleanliness::NotClean {
        flaws: vec![Flaw::CheckFailed(name.into())],
        gaps: Vec::new(),
    }
}

/// From now on, the list says this about the pull request.
async fn list(w: &World, clean: Cleanliness) {
    let id = w.pr().id;
    let change = |data: &mut GitHubData| {
        for pr in data.prs.iter_mut().filter(|pr| pr.id == id) {
            pr.clean = clean.clone();
            pr.merge = MergeState::Ready;
            pr.remarks = Some(Vec::new());
        }
    };
    w.tell(change).await;
    w.t.engine.sync().await;
}

/// What a form reads. The demo has flaws of its own for it.
async fn look(w: &World) -> Vec<String> {
    let at = Subject::MergePlan(w.pr().id);
    let plan = w.t.engine.look_at(at).await.expect("a plan");
    let crate::domain::Content::MergePlan(plan) = *plan else {
        panic!("a plan");
    };
    match plan.clean {
        Cleanliness::NotClean { flaws, gaps } => {
            let flaws = flaws.iter().map(ToString::to_string);
            flaws.chain(gaps.iter().map(ToString::to_string)).collect()
        }
        Cleanliness::Unknown(gaps) => gaps.iter().map(ToString::to_string).collect(),
        Cleanliness::Clean(_) => panic!("clean"),
    }
}

#[tokio::test(start_paused = true)]
async fn the_question_before_a_merge_names_all_that_the_form_has_shown() {
    let w = World::new().await;
    let pr = w.pr();
    list(&w, Cleanliness::Clean(pr.head.clone())).await;
    let before = w.ask(1, &merge(&pr)).await;
    assert!(!before.contains("clean"), "{before}");

    let shown = look(&w).await;

    let question = w.ask(2, &merge(&pr)).await;
    assert!(!shown.is_empty());
    for flaw in shown {
        assert!(question.contains(&flaw), "{flaw} in {question}");
    }
    // Others get a message then.
    let ready = Deed::AskReviewers {
        pr: pr.id,
        head: pr.head,
        people: vec!["lena".into()],
    };
    let question = w.ask(3, &ready).await;
    assert!(question.contains("clean"), "{question}");
}

/// The list was read again after the form.
#[tokio::test(start_paused = true)]
async fn the_question_before_a_merge_names_what_only_the_list_knows() {
    let w = World::new().await;
    let pr = w.pr();
    look(&w).await;

    list(&w, failed("a later one")).await;

    let question = w.ask(1, &merge(&pr)).await;
    assert!(question.contains("a later one"), "{question}");
}

/// A yes to a question that said less doesn't count.
#[tokio::test(start_paused = true)]
async fn a_new_flaw_before_the_yes_is_asked_about_again() {
    let w = World::new().await;
    let pr = w.pr();
    list(&w, Cleanliness::Clean(pr.head.clone())).await;
    w.ask(1, &merge(&pr)).await;
    look(&w).await;

    let again = w.say(1, &merge(&pr), &YES).await;

    assert!(matches!(again, NeedsConfirmation(_)), "{again:?}");
    assert!(w.hands.deeds().is_empty());
}

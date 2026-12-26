//! The way when all goes well, and the order of saving and doing.

use uuid::Uuid;

use super::support::*;
use crate::domain::work::*;

/// All orders from the queue to a clean pull request.
fn whole_way() -> Vec<Next> {
    let mut all = Vec::new();
    let mut work = queued();
    while work.phase != Phase::Clean {
        let event = match work.phase {
            Phase::Checking => Event::Facts(Box::new(facts(&work))),
            _ => well(&work),
        };
        let next = send(&work, &event);
        assert_ne!(next.work, work, "{event:?} changes nothing");
        work = next.work.clone();
        all.push(next);
    }
    all
}

#[test]
fn a_story_becomes_a_clean_pr() {
    use Step::*;
    let steps: Vec<Step> = whole_way()
        .iter()
        .filter_map(|next| match &next.order {
            Some(Order::Do(record)) => Some(record.step),
            _ => None,
        })
        .collect();

    let expected = [
        Folder, Readiness, Plan, Build, Test, Commit, Inspect, Push, Open, Review, Describe,
        Describe,
    ];
    assert_eq!(steps, expected);
}

#[test]
fn copilot_is_asked_if_the_user_wants_it() {
    let rules = LoopRules {
        copilot: true,
        ..LoopRules::default()
    };
    let work = until(queued(), Step::Open);
    let event = finds(&work, Found::Done(good(&work)));
    let next = next(&work, &event, &rules, now());

    assert_eq!(looks(&next), Step::AskCopilot);
}

#[test]
fn every_step_is_saved_before_its_order() {
    for next in whole_way() {
        if let Some(Order::Do(record) | Order::LookUp(record)) = &next.order {
            assert_eq!(next.work.step.as_ref(), Some(record));
            assert_eq!(next.work.phase, Phase::Doing(record.step));
        }
    }
}

#[test]
fn a_finished_step_never_runs_again() {
    let mut ids: Vec<Uuid> = Vec::new();
    for next in whole_way() {
        if let Some(Order::Do(record)) = &next.order {
            assert!(!ids.contains(&record.id), "{record:?}");
            ids.push(record.id);
        }
        // The end that was just handled comes once more.
        for id in &ids {
            if next.work.step.as_ref().is_some_and(|step| step.id == *id) {
                continue;
            }
            let end = StepEnd::Done(Yield::Nothing);
            let spent = Spent::default();
            let again = send(
                &next.work,
                &Event::Ended {
                    step: *id,
                    end,
                    spent,
                },
            );
            assert_eq!(again, Next::rest(next.work.clone()));
        }
    }
}

#[test]
fn late_events_of_an_old_step_are_ignored() {
    let work = until(queued(), Step::Plan);
    let late_end = ends(&work, StepEnd::GaveUp("too hard".into()));
    let late_find = finds(&work, Found::NotDone);
    let work = until(work, Step::Build);

    for late in [late_end, late_find] {
        assert_eq!(send(&work, &late), Next::rest(work.clone()));
    }
}

#[test]
fn an_agent_needs_a_slot_and_nothing_else_does() {
    let folder = send(&queued(), &Event::Start);
    assert_eq!(does(&folder), Step::Folder);

    let waiting = send(&folder.work, &well(&folder.work));
    assert_eq!(waiting.order, None);
    assert!(waiting.work.waits_for_agent());
    assert_eq!(does(&send(&waiting.work, &Event::Start)), Step::Readiness);
}

#[test]
fn a_second_start_changes_nothing() {
    for step in [Step::Folder, Step::Build] {
        let work = until(queued(), step);
        assert_eq!(send(&work, &Event::Start), Next::rest(work.clone()));
    }
    let work = checking(queued());
    assert_eq!(send(&work, &Event::Start), Next::rest(work.clone()));
}

#[test]
fn the_writer_keeps_its_conversation_and_the_reviewer_never_sees_it() {
    let conversation = |work: &Work| {
        let record = work.step.as_ref().expect("a step");
        record.before.conversation.expect("a conversation")
    };
    let plan = until(queued(), Step::Plan);
    let build = until(plan.clone(), Step::Build);
    let review = until(build.clone(), Step::Review);

    assert_eq!(conversation(&plan).id, conversation(&build).id);
    assert_ne!(conversation(&review).id, conversation(&build).id);
    assert_eq!(review.conversation, build.conversation);

    let again = send(
        &review,
        &ends(
            &review,
            StepEnd::Failed {
                why: "no answer".into(),
                again: true,
            },
        ),
    );
    let second = send(&again.work, &Event::Start).work;
    assert_ne!(conversation(&second).id, conversation(&review).id);
}

#[test]
fn what_others_see_is_looked_up_before_it_is_done() {
    for step in [Step::Push, Step::Open] {
        let work = until(queued(), step);
        assert_eq!(work.step.as_ref().map(|record| record.attempt), Some(0));
        let next = send(&work, &finds(&work, Found::NotDone));
        assert_eq!(does(&next), step);
    }
}

#[test]
fn a_pr_that_is_already_there_is_taken() {
    let work = until(queued(), Step::Open);
    let next = send(&work, &finds(&work, Found::Done(good(&work))));

    assert!(next.work.pr.is_some());
    assert_eq!(next.work.phase, Phase::Doing(Step::Review));
}

#[test]
fn ids_stay_apart_even_if_the_count_or_the_time_is_lost() {
    let work = queued();
    let later = Work {
        counts: Counts {
            steps: 1,
            ..work.counts
        },
        ..work.clone()
    };

    assert_ne!(work.next_id(now()), work.next_id(minutes(1)));
    assert_ne!(work.next_id(now()), later.next_id(now()));
    assert_eq!(
        work.next_id(now()).get_version_num(),
        work.id.0.get_version_num()
    );
}

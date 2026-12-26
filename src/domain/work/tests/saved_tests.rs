//! Works that another version saved, or that are damaged.

use serde_json::{Value, json};

use super::judge_tests::until_clean;
use super::support::*;
use super::team_tests::ready;
use crate::domain::work::*;

fn as_json(work: &Work) -> Value {
    serde_json::to_value(work).expect("write")
}

fn with(work: &Work, field: &str, value: Value) -> Work {
    let mut saved = as_json(work);
    saved[field] = value;
    Work::read(&work.place(), &saved.to_string())
}

fn without(work: &Work, field: &str) -> Work {
    let mut saved = as_json(work);
    saved.as_object_mut().expect("an object").remove(field);
    Work::read(&work.place(), &saved.to_string())
}

fn fields() -> Vec<String> {
    let saved = as_json(&queued());
    saved
        .as_object()
        .expect("an object")
        .keys()
        .cloned()
        .collect()
}

/// The parts that the database has in columns of their own.
fn is_place(field: &str) -> bool {
    ["id", "story", "repo", "branch"].contains(&field)
}

fn samples() -> Vec<Work> {
    let push = until(queued(), Step::Push);
    let inspect = until(queued(), Step::Inspect);
    let weak = StepEnd::Done(Yield::Inspected(vec![WeakId("a".into())]));
    vec![
        queued(),
        until(queued(), Step::Build),
        send(&inspect, &ends(&inspect, weak)).work,
        push,
        checking(queued()),
        wish(&checking(queued()), Wish::Sent).work,
    ]
}

/// Nothing can stand for one of these.
const NEEDED: [&str; 9] = [
    "phase",
    "hold",
    "step",
    "base",
    "head",
    "pushed",
    "pr",
    "open",
    "carried_out",
];

#[test]
fn an_unknown_part_is_a_question_and_the_rest_stays() {
    for work in samples() {
        for field in fields().iter().filter(|field| !is_place(field)) {
            assert_asks(&with(&work, field, json!([[null]])), &work, field);
        }
        for field in NEEDED {
            assert_asks(&without(&work, field), &work, field);
        }
    }
}

fn assert_asks(read: &Work, work: &Work, field: &str) {
    assert_eq!(need(read), &Need::NotReadable(vec![field.into()]));
    assert_eq!(read.id, work.id);
    assert_eq!(after_restart(read).order, None);
    if field != "pr" {
        assert_eq!(read.pr, work.pr, "{field}");
    }
}

#[test]
fn a_work_with_an_unreadable_part_never_pushes_unseen() {
    for work in samples() {
        for field in fields().into_iter().filter(|field| !is_place(field)) {
            let read = with(&work, &field, json!([[null]]));
            let next = wish(&read, Wish::Go);
            let pushes = matches!(
                next.work.phase,
                Phase::Doing(Step::Push | Step::Open) | Phase::Clean
            );
            assert!(!pushes, "{field}: {:?}", next.work.phase);
        }
    }
}

#[test]
fn text_that_is_no_work_at_all_is_kept_as_a_question() {
    for text in ["", "null", "[]", "{", "\u{0}", "{}"] {
        let work = Work::read(&queued().place(), text);
        assert_eq!(work.id, queued().id);
        assert!(matches!(need(&work), Need::NotReadable(_)));
        assert_eq!(does(&wish(&work, Wish::Go)), Step::Folder);
    }
}

#[test]
fn a_list_keeps_what_can_be_read() {
    let open = json!([{"Wish": {"id": 1, "text": "Use the old form"}}, {"FromTheFuture": 1}]);
    let work = with(&checking(queued()), "open", open);

    assert_eq!(work.open, [order(1, "Use the old form")]);
    assert_eq!(need(&work), &Need::NotReadable(vec!["open".into()]));
}

#[test]
fn a_field_that_only_a_newer_version_knows_is_no_problem() {
    let work = checking(queued());
    assert_eq!(with(&work, "mood", json!("fine")), work);
}

#[test]
fn a_work_that_the_user_has_taken_over_stays_theirs() {
    let work = wish(&until(queued(), Step::Build), Wish::TakeOver).work;
    for field in ["spent", "files", "hold"] {
        let read = with(&work, field, json!([[null]]));
        assert_eq!(read.hold, Some(Hold::TakenOver), "{field}");
        assert_eq!(does(&hand_back(&read)), Step::Test, "{field}");
    }
}

#[test]
fn a_work_that_is_over_asks_nothing_more() {
    let work = wish(&until(queued(), Step::Build), Wish::Drop).work;
    let read = without(&work, "counts");
    assert_eq!((read.phase, read.hold), (Phase::Dropped, None));
}

/// What can tell that something is only here, or that a program may still make more.
const TELLS_WHAT_IS_LEFT: [&str; 6] = ["step", "head", "pushed", "open", "carried_out", "files"];

fn may_have_left(work: &Work) -> bool {
    work.left_over().is_some_and(|left| left.is_incomplete)
}

/// Also after it was saved again, and the damage with it is gone.
#[test]
fn a_work_that_is_over_with_a_lost_part_may_have_left_something() {
    let over = wish(&checking(queued()), Wish::Drop).work;
    assert_eq!(over.left_over(), None);
    for name in TELLS_WHAT_IS_LEFT {
        let read = with(&over, name, json!([[null]]));
        assert!(may_have_left(&read), "{name}");
        let again = Work::read(&read.place(), &as_json(&read).to_string());
        assert_eq!(again, read, "{name}");
    }
    for name in ["head", "open", "carried_out"] {
        assert!(may_have_left(&without(&over, name)), "{name}");
    }
    let unknown = with(&over, "has_lost", json!("FromTheFuture"));
    assert!(may_have_left(&unknown));
    for name in ["pr", "round", "spent", "counts"] {
        let read = with(&over, name, json!([[null]]));
        assert_eq!(read.left_over(), None, "{name}");
    }
}

/// The user only knows that something is lost, and nobody can tell them what.
#[test]
fn a_question_about_a_lost_part_is_not_over_with_the_work() {
    for name in ["head", "open"] {
        let asks = with(&checking(queued()), name, json!([[null]]));
        assert_eq!(need(&asks), &Need::NotReadable(vec![name.into()]));
        assert!(may_have_left(&wish(&asks, Wish::Drop).work), "{name}");
        let goes_on = wish(&asks, Wish::Go).work;
        assert_eq!(goes_on.hold, None);
        assert!(may_have_left(&wish(&goes_on, Wish::Drop).work), "{name}");
    }
}

/// Whoever went on after the question knows of it, so it is no reason to ask again.
#[test]
fn a_lost_part_does_not_hold_up_a_work_that_goes_on() {
    let clean = until_clean(&checking(queued()));
    let work = with(&clean, "has_lost", json!(true));
    let sent = told(&work, ready(facts(&work))).work;
    assert_eq!((sent.phase, &sent.hold), (Phase::WithTeam, &None));
    assert!(may_have_left(&wish(&sent, Wish::Drop).work));
}

/// The step that ends last can't tell what the lost part was.
#[test]
fn a_push_that_ends_after_the_work_does_not_make_up_for_a_lost_part() {
    let push = until(queued(), Step::Push);
    let over = wish(&push, Wish::Drop).work;
    let read = with(&over, "open", json!([{"FromTheFuture": 1}]));
    let end = send(&read, &finds(&read, Found::Done(good(&read)))).work;
    assert_eq!((end.step.as_ref(), end.unpushed()), (None, None));
    assert!(may_have_left(&end));
}

#[test]
fn unreadable_rounds_give_no_new_ones() {
    let work = checking(queued());
    let read = wish(&with(&work, "round", json!(-1)), Wish::Go).work;
    let next = told(&read, failing(&read, "lint", "bad"));
    assert!(matches!(need(&next.work), Need::RoundsUsed(_)));
}

#[test]
fn a_damaged_work_inside_other_data_does_not_spoil_it() {
    let list = json!([as_json(&queued()), {"story": 1}]);
    let works: Vec<Work> = serde_json::from_value(list).expect("read");
    assert_eq!(works[0], queued());
    assert!(matches!(need(&works[1]), Need::NotReadable(_)));
}

#[test]
fn an_unknown_phase_goes_on_with_the_tests_if_there_is_a_folder() {
    let unknown = json!("FromTheFuture");
    let built = with(&checking(queued()), "phase", unknown.clone());
    assert_eq!(does(&wish(&built, Wish::Go)), Step::Test);
    let new = with(&queued(), "phase", unknown);
    assert_eq!(does(&wish(&new, Wish::Go)), Step::Folder);
}

#[test]
fn the_place_of_a_work_comes_from_outside() {
    let work = checking(queued());
    let read = Work::read(&work.place(), "{}");
    assert_eq!(read.place(), work.place());

    let moved = with(&work, "repo", json!("another/one"));
    assert_eq!(moved, work, "the columns are right");
}

#[test]
fn a_work_without_a_place_keeps_asking() {
    let place = WorkPlace {
        branch: String::new(),
        ..queued().place()
    };
    let text = as_json(&checking(queued())).to_string();
    let work = Work::read(&place, &text);
    assert!(matches!(need(&work), Need::NotReadable(_)));
    for wish in [Wish::Go, Wish::TakeOver, Wish::SendBack("Go on".into())] {
        assert_eq!(super::support::wish(&work, wish), Next::rest(work.clone()));
    }
    assert_eq!(wish(&work, Wish::Drop).work.phase, Phase::Dropped);
}

/// Whoever drops one that hasn't begun has no branch and no folder of it.
#[test]
fn a_work_has_begun_with_its_first_step() {
    assert!(!queued().has_begun());
    let first = until(queued(), Step::Folder);
    assert!(first.has_begun());
    assert!(checking(queued()).has_begun());
    // Nobody knows any more how far it was.
    assert!(with(&queued(), "counts", json!(5)).has_begun());
}

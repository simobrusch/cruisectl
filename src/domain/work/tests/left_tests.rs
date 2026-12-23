//! What is left behind: nothing that the user wanted or made gets lost
//! without a word.

use super::judge_tests::until_clean;
use super::support::*;
use super::team_tests::ready;
use crate::domain::work::*;

fn is_ready(work: &Work) -> Next {
    told(work, ready(facts(work)))
}

fn text(work: &Work) -> String {
    need(work).to_string()
}

fn wishes(work: &Work, text: &str) -> Work {
    wish(work, Wish::SendBack(text.into())).work
}

fn tests_give(work: &Work, tree: &str, passed: bool) -> Next {
    let tree = Tree(tree.into());
    let end = StepEnd::Done(Yield::Tested { tree, passed });
    send(work, &ends(work, end))
}

/// The user had the folder and handed it back. Its tests run.
fn handed_back(work: &Work) -> Work {
    let taken = wish(work, Wish::TakeOver).work;
    until(hand_back(&taken).work, Step::Test)
}

#[test]
fn an_order_with_red_tests_is_a_question() {
    let testing = until(wishes(&checking(queued()), "rename x"), Step::Test);
    let tree = last_files(&testing).0;
    let waiting = tests_give(&testing, &tree, false).work;
    let running = until(waiting.clone(), Step::Fix);
    for work in [waiting, running] {
        let asked = is_ready(&work);
        assert_eq!(asked.order, None, "a fix goes on");
        assert!(text(&asked.work).contains("rename x"));
    }
}

#[test]
fn a_change_of_the_user_with_red_tests_is_a_question() {
    let testing = handed_back(&checking(queued()));
    let fixing = tests_give(&testing, "by hand", false).work;
    assert_eq!(fixing.phase, Phase::Doing(Step::Fix));
    assert!(matches!(
        need(&is_ready(&fixing).work),
        Need::NotFinished { .. }
    ));
}

#[test]
fn an_order_survives_a_take_over() {
    let work = until(wishes(&checking(queued()), "rename x"), Step::Fix);
    let taken = wish(&work, Wish::TakeOver).work;
    let back = hand_back(&taken).work;
    let back = send(&back, &finds(&back, Found::NotDone)).work;
    let work = checking(back);
    assert_eq!(work.open, [order(1, "rename x")]);
    let next = told(&work, facts(&work)).work;
    assert_eq!(next.phase, Phase::Doing(Step::Fix));
}

#[test]
fn an_agent_that_goes_on_during_a_question_keeps_its_slot() {
    let fixing = until(wishes(&checking(queued()), "rename x"), Step::Fix);
    let asked = is_ready(&fixing).work;
    assert!(asked.hold.is_some() && asked.runs_agent());
    let ended = send(&asked, &well(&asked)).work;
    assert!(!ended.runs_agent());

    // One that is being stopped still runs until its end.
    for wish in [Wish::Pause, Wish::TakeOver, Wish::Drop] {
        let stopping = super::support::wish(&fixing, wish).work;
        assert!(stopping.runs_agent());
        let stopped = send(&stopping, &ends(&stopping, StepEnd::Stopped)).work;
        assert!(!stopped.runs_agent());
        assert!(!after_restart(&saved(&stopping)).work.runs_agent());
    }
}

fn saved(work: &Work) -> Work {
    let text = serde_json::to_string(work).expect("write");
    Work::read(&work.place(), &text)
}

#[test]
fn the_question_names_the_failed_check_too() {
    let clean = until_clean(&checking(queued()));
    let order = order(1, "rename x");
    let work = Work {
        open: vec![order.clone(), open_check("lint")],
        ..clean
    };
    let asked = is_ready(&work).work;
    let text = text(&asked);
    assert!(text.contains("rename x") && text.contains("lint"), "{text}");
    let left = wish(&asked, Wish::Sent).work;
    let bad = ready(failing(&left, "lint", "bad"));
    assert_eq!(told(&left, bad.clone()).work.hold, None, "it is known");

    // Here nobody has heard of it.
    let silent = Work {
        open: vec![order],
        ..work
    };
    let left = wish(&is_ready(&silent).work, Wish::Sent).work;
    let open = vec![open_check("lint")];
    assert_eq!(need(&told(&left, bad).work), &Need::NotCleanWithTeam(open));
}

#[test]
fn a_failed_check_is_told_after_sending() {
    let work = checking(queued());
    let bad = failing(&work, "lint", "bad");
    let fixing = until(told(&work, bad.clone()).work, Step::Fix);
    let sent = wish(&fixing, Wish::Sent).work;
    let sent = send(&sent, &well(&sent)).work;
    let asked = told(&sent, ready(bad)).work;
    assert!(matches!(need(&asked), Need::NotCleanWithTeam(_)));
}

#[test]
fn handing_back_without_a_change_is_no_change() {
    let team = is_ready(&checking(queued())).work;
    let testing = handed_back(&team);
    // The files that came back say so at once.
    let same = is_ready(&testing).work;
    assert_eq!((same.phase, same.hold), (Phase::WithTeam, None));

    // With a change it is a question before the push.
    let changed = tests_give(&testing, "by hand", true).work;
    assert!(is_ready(&changed).work.hold.is_some());
}

#[test]
fn old_facts_do_not_repeat_the_question() {
    let clean = until_clean(&checking(queued()));
    let work = Work {
        open: vec![order(1, "rename x")],
        ..clean
    };
    let asked = wish(&work, Wish::Sent).work;
    let old = |work: &Work| told(work, facts(work)).work;

    let before = wish(&old(&asked), Wish::Go).work;
    let after = old(&wish(&asked, Wish::Go).work);
    for work in [before, after] {
        let next = is_ready(&until(work, Step::Fix)).work;
        assert_eq!((next.phase, &next.hold), (Phase::Doing(Step::Fix), &None));
        // A draft again and then ready is something new.
        let again = is_ready(&old(&next)).work;
        assert!(again.hold.is_some());
    }
}

#[test]
fn an_order_that_the_user_put_back_is_open_again() {
    // One commit waits for its push, and then the agent changes more.
    let work = until(wishes(&checking(queued()), "add y"), Step::Push);
    let committed = work.files.committed.clone().expect("files").0;
    let work = send(&work, &ends(&work, StepEnd::GaveUp("no".into()))).work;
    let testing = until(wishes(&work, "rename x"), Step::Test);
    assert!(testing.unpushed().is_some());

    let taken = wish(&testing, Wish::TakeOver).work;
    let back = wish(&taken, Wish::HandBack(Tree(committed))).work;
    let open = [order(1, "add y"), order(2, "rename x")];
    assert_eq!(back.open, open);
    assert_eq!(back.carried_out, []);
}

#[test]
fn an_order_without_anything_to_commit_is_open_again() {
    let commit = until(wishes(&checking(queued()), "rename x"), Step::Commit);
    assert_eq!(commit.open, []);
    let none = StepEnd::Done(Yield::Commit(None));
    let work = send(&commit, &ends(&commit, none)).work;
    assert_eq!(work.open, [order(1, "rename x")]);
    assert_eq!(work.carried_out, []);
}

#[test]
fn a_commit_says_nothing_about_a_folder_that_the_user_has() {
    let commit = until(wishes(&checking(queued()), "rename x"), Step::Commit);
    let taken = wish(&commit, Wish::TakeOver).work;
    let taken = send(&taken, &well(&taken)).work;
    let end = wish(&taken, Wish::Drop).work;
    let left = end.left_over().expect("something is left");
    assert_eq!((end.phase, left.change), (Phase::Dropped, Change::Theirs));
}

#[test]
fn an_order_whose_commit_the_user_took_back_is_open_again() {
    let work = checking(queued());
    let before = work.files.committed.clone().expect("files").0;
    let commit = until(wishes(&work, "rename x"), Step::Commit);
    let taken = wish(&commit, Wish::TakeOver).work;
    // The commit was already made.
    let taken = send(&taken, &well(&taken)).work;
    let back = until(hand_back(&taken).work, Step::Test);
    let back = tests_give(&back, &before, true).work;
    assert_eq!(back.open, [order(1, "rename x")]);
    assert_eq!(back.carried_out, []);
}

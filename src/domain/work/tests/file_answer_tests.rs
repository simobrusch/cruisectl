//! What the user has said about the files of the folder, and how long it counts.

use super::files_tests::{cut_short, done, orders, reads, text};
use super::support::*;
use crate::domain::work::*;

/// The tests end and leave these files.
fn tests_leave(work: &Work, tree: &str, passed: bool) -> Work {
    let tree = Tree(tree.into());
    let end = StepEnd::Done(Yield::Tested { tree, passed });
    send(work, &ends(work, end)).work
}

fn by_hand(work: &Work, tree: &str) -> Work {
    let taken = wish(work, Wish::TakeOver).work;
    wish(&taken, Wish::HandBack(Tree(tree.into()))).work
}

fn go(work: &Work) -> Work {
    wish(work, Wish::Go).work
}

/// The tests are red, and the next fix runs.
fn next_fix(work: Work) -> Work {
    let testing = until(work, Step::Test);
    let files = last_files(&testing).0;
    until(tests_leave(&testing, &files, false), Step::Fix)
}

#[test]
fn an_order_is_not_done_by_what_the_user_has_replaced() {
    let read = reads(&go(&cut_short()), "half done").work;
    let fixing = next_fix(by_hand(&read, "by hand"));
    let asked = done(&fixing, "by hand");
    assert!(text(&asked).contains("rename x"), "{}", text(&asked));
    assert_eq!(asked.open, [order(1, "rename x")]);
    assert_eq!(asked.carried_out, []);
}

#[test]
fn an_order_stays_if_the_saved_work_does_not_say_who_was_told() {
    let fixing = until(orders(&checking(queued()), "rename x"), Step::Fix);
    let saved = serde_json::to_value(&fixing).expect("write");
    for (place, name) in [("/files/folder/Unread", "told"), ("/files", "folder")] {
        let mut older = saved.clone();
        let fields = older.pointer_mut(place).expect("a place");
        let lost = fields.as_object_mut().expect("fields").remove(name);
        assert!(lost.is_some(), "{name}");
        let work = Work::read(&fixing.place(), &older.to_string());
        assert_eq!(work.hold, None, "{name}");
        let ended = done(&work, "x is done");
        assert_eq!(ended.open, [order(1, "rename x")], "{name}");
    }
}

/// The tests have left older files twice, and the user has allowed both.
fn switching(passed: bool) -> (Work, String, String) {
    let work = checking(queued());
    let one = last_files(&work).0;
    let testing = until(orders(&work, "rename x"), Step::Test);
    let two = last_files(&testing).0;
    let asked = tests_leave(&testing, &one, passed);
    assert!(text(&asked).contains("rename x"), "{}", text(&asked));
    let asked = tests_leave(&until(go(&asked), Step::Test), &two, passed);
    assert!(text(&asked).contains("older files"), "{}", text(&asked));
    (until(go(&asked), Step::Test), one, two)
}

#[test]
fn tests_that_switch_a_file_ask_once_for_each_of_its_states() {
    let (green, one, _) = switching(true);
    let ended = tests_leave(&green, &one, true);
    assert_eq!(
        (ended.hold, ended.phase),
        (None, Phase::Doing(Step::Commit))
    );

    let (red, one, _) = switching(false);
    let ended = tests_leave(&red, &one, false);
    assert_eq!((ended.hold, ended.phase), (None, Phase::Doing(Step::Fix)));
}

#[test]
fn after_another_change_older_files_are_a_question_again() {
    let (testing, one, two) = switching(false);
    let fixing = until(tests_leave(&testing, &one, false), Step::Fix);
    let fixed = until(done(&fixing, "fixed"), Step::Test);
    let asked = tests_leave(&fixed, &two, true);
    assert!(text(&asked).contains("older files"));

    // The user has chosen other files, even if they are known.
    let (testing, one, two) = switching(true);
    let committing = until(tests_leave(&testing, &one, true), Step::Commit);
    let chosen = by_hand(&committing, &two);
    let chosen = send(&chosen, &finds(&chosen, Found::NotDone)).work;
    let asked = tests_leave(&until(chosen, Step::Test), &one, true);
    assert!(text(&asked).contains("older files"));
}

/// The user took over a running fix, whose files nobody has seen, and the next
/// fix made the work ask. The answer was "go on".
fn after_the_gap() -> Work {
    let fixing = until(orders(&checking(queued()), "rename x"), Step::Fix);
    let back = by_hand(&fixing, "by hand");
    let back = send(&back, &finds(&back, Found::NotDone)).work;
    let asked = done(&next_fix(back), "one");
    assert!(text(&asked).contains("may be older files"));
    go(&asked)
}

#[test]
fn after_an_answer_the_next_fixes_ask_nothing() {
    let fixed = done(&next_fix(after_the_gap()), "two");
    assert_eq!(
        (&fixed.hold, fixed.phase),
        (&None, Phase::Doing(Step::Test))
    );
    let changed = by_hand(&until(fixed, Step::Commit), "by hand again");
    let changed = send(&changed, &finds(&changed, Found::NotDone)).work;
    let fixed = done(&next_fix(changed), "three");
    assert_eq!(fixed.hold, None);
}

#[test]
fn an_order_is_an_answer_too() {
    let fixing = until(orders(&checking(queued()), "rename x"), Step::Fix);
    let back = by_hand(&fixing, "by hand");
    let back = send(&back, &finds(&back, Found::NotDone)).work;
    let asked = done(&next_fix(back), "one");
    let fixed = done(&until(orders(&asked, "add y"), Step::Fix), "two");
    assert_eq!(fixed.hold, None);
    assert!(fixed.carried_out.contains(&order(2, "add y")));
}

#[test]
fn a_change_that_nobody_knows_is_still_a_question_after_an_answer() {
    let testing = until(after_the_gap(), Step::Test);
    let asked = tests_leave(&testing, "of whom", true);
    assert!(text(&asked).contains("may be older files"));

    // The next step that is cut short leaves files that nobody has seen.
    let fixing = next_fix(after_the_gap());
    let asked = by_hand(&fixing, "by hand again");
    assert!(text(&asked).contains("may be older files"));
}

#[test]
fn a_new_gap_ends_the_answers_before_it() {
    let (testing, one, _) = switching(false);
    let fixing = until(tests_leave(&testing, &one, false), Step::Fix);
    let back = by_hand(&fixing, "by hand");
    assert_eq!(back.hold, None);
    let back = send(&back, &finds(&back, Found::NotDone)).work;
    let asked = done(&next_fix(back), "of the first agent");
    assert!(text(&asked).contains("may be older files"));
}

#[test]
fn a_push_forgets_only_what_was_there_before_its_commit() {
    let tree = |name: &str| Tree(name.into());
    let files = Files::of_start(&tree("start")).with(&tree("pushed"));
    let files = Files {
        committed: Some(tree("pushed")),
        ..files
    };
    let pushed = files.with(&tree("newer")).with(&tree("newest")).pushed();
    let left = ["pushed", "newer", "newest"].map(tree);
    assert_eq!(pushed.trees, left);
}

#[test]
fn files_that_are_forgotten_leave_no_answer_behind() {
    let tree = |name: &str| Tree(name.into());
    let start = Files::of_start(&tree("start")).with(&tree("0"));
    let start = start.with(&tree("1")).with(&tree("start"));
    // With the last ones, "1" goes and "start" would stand there twice.
    let old = (2..200).fold(start, |files, nth| files.with(&tree(&nth.to_string())));
    assert!(old.has_gap);
    let is_answer = |pair: &[Tree]| pair[0] == pair[1];
    assert!(!old.trees.windows(2).any(is_answer));
}

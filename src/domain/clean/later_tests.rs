//! An AI that writes again in a thread that was resolved.

use super::*;
use crate::domain::fixtures::{lena, pr, remark};
use crate::domain::{Pr, RemarkHead, ThreadHead, ThreadId};

fn id(name: &str) -> RemarkId {
    RemarkId(name.into())
}

fn thread() -> ThreadId {
    ThreadId("T".into())
}

/// What a reading of GitHub gives if the thread has these remarks of an AI.
fn reading(is_resolved: bool, names: &[&str]) -> Pr {
    let head = |name: &&str| RemarkHead {
        id: id(name),
        from_ai: true,
        open: !is_resolved,
        thread: Some(ThreadHead {
            id: thread(),
            is_resolved,
        }),
        ..remark(lena(), 1)
    };
    let pr = pr(1);
    let open = names.iter().filter(|_| !is_resolved);
    let open: Vec<_> = open.map(|name| id(name)).collect();
    Pr {
        remarks: Some(names.iter().map(head).collect()),
        clean: Cleanliness::Clean(pr.head.clone()).with_open(&pr.head, &open),
        ..pr
    }
}

/// One reading after the other, and which remarks came later in the end.
fn later(readings: &[Pr]) -> Vec<RemarkId> {
    let last = readings.iter().cloned().reduce(|old, new| {
        let new = new.remembering(Some(&old));
        // It is saved in between.
        let json = serde_json::to_string(&new).expect("JSON");
        serde_json::from_str(&json).expect("a pull request")
    });
    let last = last.expect("a reading").with_later_remarks();
    let is_open = |remark: &&RemarkHead| remark.open && remark.thread.is_some();
    let open = last.remarks.iter().flatten().filter(is_open);
    let open: Vec<_> = open.map(|remark| remark.id.clone()).collect();
    let flaws: Vec<_> = open.iter().cloned().map(Flaw::OpenAiRemark).collect();
    assert_eq!(last.clean.flaws(), flaws, "both say the same");
    open
}

fn first(reading: Pr) -> Pr {
    reading.remembering(None)
}

#[test]
fn a_new_ai_remark_opens_a_resolved_thread_again() {
    let resolved = || first(reading(true, &["1"]));
    let more = || reading(true, &["1", "2"]);

    assert_eq!(later(&[resolved()]), []);
    assert_eq!(later(&[resolved(), more()]), [id("2")]);
    assert_eq!(later(&[resolved(), more(), more()]), [id("2")]);
    // GitHub says nothing else about one that nobody has read before.
    assert_eq!(later(&[first(more())]), []);
    assert_eq!(later(&[reading(false, &["1"]), more()]), []);
}

#[test]
fn only_an_open_thread_is_forgotten() {
    let resolved = || first(reading(true, &["1"]));
    let more = || reading(true, &["1", "2"]);
    let open = || reading(false, &["1", "2"]);
    let unread = || Pr {
        remarks: None,
        ..reading(true, &[])
    };
    let without = || reading(true, &[]);

    assert_eq!(later(&[resolved(), open(), more()]), [], "resolved again");
    assert_eq!(later(&[resolved(), unread(), more()]), [id("2")]);
    assert_eq!(later(&[resolved(), without(), more()]), [id("2")]);
}

/// What came between the click and the next reading wasn't read by anybody.
#[test]
fn whoever_resolves_has_seen_only_what_was_there() {
    let mut pr = first(reading(false, &["1"]));
    pr.resolve(&thread(), &[id("1")]);
    let more = || reading(true, &["1", "2"]);

    assert_eq!(later(&[pr.clone(), more()]), [id("2")]);
    // This one was on its way before.
    let late = reading(false, &["1"]);
    assert_eq!(later(&[pr.clone(), late.clone(), more()]), [id("2")]);

    pr.reopen(&thread());
    assert_eq!(later(&[pr, late, more()]), []);
}

/// The user opens and resolves it again. What is known then still has it as resolved the
/// first time, and a reading from in between comes late.
#[test]
fn a_late_reading_does_not_make_a_thread_forget_what_was_seen() {
    let mut pr = first(reading(true, &["1"]));
    pr.reopen(&thread());
    pr.resolve(&thread(), &[id("1")]);

    let late = reading(false, &["1"]);
    let more = reading(true, &["1", "2"]);
    assert_eq!(later(&[pr, late, more]), [id("2")]);
}

#[test]
fn a_person_opens_no_resolved_thread() {
    let mut more = reading(true, &["1", "2"]);
    for remark in more.remarks.iter_mut().flatten() {
        remark.from_ai = remark.id == id("1");
    }
    assert_eq!(later(&[first(reading(true, &["1"])), more]), []);
}

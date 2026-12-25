//! What the user's own answers change about "clean", and what they never do.

use super::*;
use crate::domain::fixtures::{alex, at, lena, pr};
use crate::domain::{Pr, Remark, RemarkHead, Talk, Thread, ThreadId, ThreadKind, ThreadRights};

const HEAD: &str = "c01";

fn id(name: &str) -> RemarkId {
    RemarkId(name.into())
}

fn head_of(name: &str, from_ai: bool, kind: RemarkKind) -> RemarkHead {
    RemarkHead {
        id: id(name),
        author: lena(),
        from_ai,
        kind,
        at: at(1),
        place: None,
        open: true,
    }
}

fn open(name: &str) -> Cleanliness {
    Cleanliness::NotClean {
        flaws: vec![Flaw::OpenAiRemark(id(name))],
        gaps: Vec::new(),
    }
}

fn clean() -> Cleanliness {
    Cleanliness::Clean(Sha(HEAD.into()))
}

fn unconfirmed(name: &str) -> Cleanliness {
    Cleanliness::Unknown(vec![Gap::FixUnconfirmed(id(name))])
}

fn fixed(commit: &str, in_branch: Option<bool>) -> Answered {
    Answered::Fixed {
        commit: Sha(commit.into()),
        in_branch,
    }
}

/// A pull request with one open remark, after this answer to it.
fn answered(remark: RemarkHead, clean: Cleanliness, answer: &Answered) -> Pr {
    let known = remark.id.clone();
    let pr = Pr {
        remarks: Some(vec![remark]),
        clean,
        ..pr(1)
    };
    pr.with_answers(|asked| (*asked == known).then_some(answer))
}

#[test]
fn an_answer_to_an_ai_settles_its_remark() {
    let seen = Answered::Seen;
    let rejected = Answered::Rejected("We need it.".into());
    let blank = Answered::Rejected("  ".into());
    let (thread, summary) = (RemarkKind::Thread, RemarkKind::Summary);
    let cases = [
        (thread, rejected, clean(), false),
        (thread, blank, open("A"), true),
        (thread, seen.clone(), open("A"), true),
        (summary, seen, clean(), false),
        // Only GitHub knows whether a thread is resolved.
        (thread, Answered::Resolved, open("A"), true),
        (thread, fixed("0ld", Some(true)), clean(), false),
        (thread, fixed("0ld", Some(false)), open("A"), true),
        (thread, fixed("0ld", None), unconfirmed("A"), true),
        // The newest commit is in the branch for sure.
        (thread, fixed(HEAD, None), clean(), false),
    ];
    for (kind, answer, expected, is_open) in cases {
        let pr = answered(head_of("A", true, kind), open("A"), &answer);
        assert_eq!(pr.clean, expected, "{kind:?} {answer:?}");
        let remarks = pr.remarks.expect("remarks");
        assert_eq!(remarks[0].open, is_open, "{kind:?} {answer:?}");
    }
}

#[test]
fn no_answer_settles_the_remark_of_a_colleague() {
    let answer = Answered::Rejected("We need it.".into());
    let remark = head_of("A", false, RemarkKind::Thread);

    let pr = answered(remark, open("A"), &answer);

    assert_eq!(pr.clean, open("A"));
    assert!(pr.remarks.expect("remarks")[0].open);
}

/// It only stops asking for the user: nothing about the pull request is proven by it.
#[test]
fn a_remark_of_a_colleague_that_was_seen_waits_no_more() {
    let remark = || head_of("A", false, RemarkKind::Thread);

    let pr = answered(remark(), open("A"), &Answered::Seen);

    assert_eq!(pr.clean, open("A"));
    assert!(!pr.remarks.expect("remarks")[0].open);
}

#[test]
fn an_answer_changes_nothing_else() {
    let remarks = [head_of("A", true, RemarkKind::Thread)];
    let answer = Answered::Rejected("We need it.".into());
    let after = |clean: Cleanliness| {
        clean.with_answers(&Sha(HEAD.into()), &remarks, |asked| {
            (*asked == id("A")).then_some(&answer)
        })
    };
    let failed = Flaw::CheckFailed("build".into());

    let both = Cleanliness::NotClean {
        flaws: vec![failed.clone(), Flaw::OpenAiRemark(id("A"))],
        gaps: vec![Gap::NoCheckRan],
    };
    let rest = Cleanliness::NotClean {
        flaws: vec![failed],
        gaps: vec![Gap::NoCheckRan],
    };
    assert_eq!(after(both), rest);
    let doubtful = Cleanliness::NotClean {
        flaws: vec![Flaw::OpenAiRemark(id("A"))],
        gaps: vec![Gap::NoCheckRan],
    };
    let unknown = Cleanliness::Unknown(vec![Gap::NoCheckRan]);
    assert_eq!(after(doubtful), unknown);
    assert_eq!(after(unknown.clone()), unknown);
    assert_eq!(after(unconfirmed("A")), clean());
    // Another remark, and one that nobody has read.
    assert_eq!(after(open("B")), open("B"));
    let older = Cleanliness::Clean(Sha("0ld".into()));
    assert_eq!(after(older.clone()), older);
}

#[test]
fn a_later_answer_can_open_it_again() {
    let github_says = Pr {
        remarks: Some(vec![head_of("A", true, RemarkKind::Thread)]),
        clean: open("A"),
        ..pr(1)
    };
    let (rejected, fix) = (Answered::Rejected("No.".into()), fixed("0ld", Some(false)));

    assert_eq!(
        github_says.clone().with_answers(|_| Some(&rejected)).clean,
        clean()
    );
    assert_eq!(github_says.with_answers(|_| Some(&fix)).clean, open("A"));
}

#[test]
fn a_talk_shows_the_answers_to_an_ai() {
    let remark = |name: &str, from_ai, answer| Remark {
        id: id(name),
        author: alex(),
        from_ai,
        kind: RemarkKind::Thread,
        at: at(1),
        text: "Why?".into(),
        open: !matches!(answer, Some(Answered::Resolved)),
        answer,
    };
    let thread = Thread {
        id: ThreadId("T".into()),
        kind: ThreadKind::Lines,
        place: None,
        lines: Vec::new(),
        about: None,
        is_resolved: false,
        is_outdated: false,
        can: ThreadRights {
            reply: true,
            resolve: true,
            reopen: false,
        },
        remarks: vec![
            remark("A", true, None),
            remark("B", false, None),
            remark("C", true, Some(Answered::Resolved)),
        ],
    };
    let talk = Talk {
        threads: vec![thread],
        has_pending_review: false,
        is_cut: false,
    };
    let answer = Answered::Rejected("We need it.".into());
    let open = |talk: &Talk| -> Vec<_> { talk.threads[0].remarks.iter().map(|x| x.open).collect() };

    let answered = talk
        .clone()
        .with_answers(&Sha(HEAD.into()), |_| Some(&answer));

    let answers = answered.threads[0].remarks.iter().map(|x| x.answer.clone());
    let answers: Vec<_> = answers.collect();
    assert_eq!(answers, [Some(answer), None, Some(Answered::Resolved)]);
    assert_eq!(open(&answered), [false, true, false]);
    let seen = talk.with_answers(&Sha(HEAD.into()), |_| Some(&Answered::Seen));
    assert_eq!(
        open(&seen),
        [true, false, false],
        "seen is enough only for what a colleague said"
    );
}

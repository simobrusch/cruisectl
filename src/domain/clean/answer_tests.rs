//! What the user's own answers change about "clean", and what they never do.

use jiff::Timestamp;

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
        edited: None,
        thread: None,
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

/// About a text that nobody has changed.
fn to_the_first(answer: &Answered) -> OwnAnswer {
    OwnAnswer {
        answer: answer.clone(),
        at: Timestamp::UNIX_EPOCH,
        edited: None,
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
    let own = to_the_first(answer);
    pr.with_answers(|asked| (*asked == known).then_some(&own))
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
    let answer = to_the_first(&Answered::Rejected("We need it.".into()));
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
    let rejected = to_the_first(&Answered::Rejected("No.".into()));
    let fix = to_the_first(&fixed("0ld", Some(false)));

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
        edited: None,
        is_cut: false,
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
        is_refused: false,
    };
    let answer = Answered::Rejected("We need it.".into());
    let open = |talk: &Talk| -> Vec<_> { talk.threads[0].remarks.iter().map(|x| x.open).collect() };

    let own = to_the_first(&answer);
    let answered = talk.clone().with_answers(&Sha(HEAD.into()), |_| Some(&own));

    let answers = answered.threads[0].remarks.iter().map(|x| x.answer.clone());
    let answers: Vec<_> = answers.collect();
    assert_eq!(answers, [Some(answer), None, Some(Answered::Resolved)]);
    assert_eq!(open(&answered), [false, true, false]);
    let own = to_the_first(&Answered::Seen);
    let seen = talk.with_answers(&Sha(HEAD.into()), |_| Some(&own));
    assert_eq!(
        open(&seen),
        [true, false, false],
        "seen is enough only for what a colleague said"
    );
}

/// Some bots write each of their reviews over the one before.
#[test]
fn an_answer_is_about_one_text_only() {
    let rejected = Answered::Rejected("Style only.".into());
    for (from_ai, answer) in [(true, rejected), (false, Answered::Seen)] {
        let is_open = |was: Option<Timestamp>, now: Option<Timestamp>| {
            let own = OwnAnswer {
                edited: was,
                ..to_the_first(&answer)
            };
            let remark = RemarkHead {
                edited: now,
                ..head_of("A", from_ai, RemarkKind::Thread)
            };
            let pr = Pr {
                clean: if from_ai { open("A") } else { clean() },
                remarks: Some(vec![remark]),
                ..pr(1)
            };
            let pr = pr.with_answers(|_| Some(&own));
            let is_open = pr.remarks.expect("remarks")[0].open;
            assert_eq!(pr.clean == clean(), !from_ai || !is_open);

            let mut talk = talk_with(from_ai);
            talk.threads[0].remarks[0].edited = now;
            let talk = talk.with_answers(&Sha(HEAD.into()), |_| Some(&own));
            let remark = &talk.threads[0].remarks[0];
            assert_eq!((remark.open, remark.answer.is_none()), (is_open, is_open));
            is_open
        };
        assert!(!is_open(None, None), "an old answer has no time");
        assert!(!is_open(Some(at(5)), Some(at(5))));
        assert!(is_open(None, Some(at(5))));
        assert!(is_open(Some(at(5)), Some(at(6))));
    }
}

/// One thread with one open remark.
fn talk_with(from_ai: bool) -> Talk {
    let remark = Remark {
        id: id("A"),
        author: lena(),
        from_ai,
        kind: RemarkKind::Thread,
        at: at(1),
        edited: None,
        text: "Why?".into(),
        is_cut: false,
        answer: None,
        open: true,
    };
    let thread = Thread {
        id: ThreadId("T".into()),
        kind: ThreadKind::Conversation,
        place: None,
        lines: Vec::new(),
        about: None,
        is_resolved: false,
        is_outdated: false,
        can: ThreadRights {
            reply: false,
            resolve: false,
            reopen: false,
        },
        remarks: vec![remark],
    };
    Talk {
        threads: vec![thread],
        has_pending_review: false,
        is_cut: false,
        is_refused: false,
    }
}

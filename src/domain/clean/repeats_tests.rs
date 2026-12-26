//! Which remarks of an AI count as said before, and what an old answer does to them.

use jiff::Timestamp;

use super::*;
use crate::domain::fixtures::{alex, at, lena};
use crate::domain::{
    FilePlace, Remark, Repeat, SeenRemark, Talk, Thread, ThreadId, ThreadKind, ThreadRights,
};

const WORDS: &str = "This can panic.";

fn id(name: &str) -> RemarkId {
    RemarkId(name.into())
}

/// A thread that an AI began at this second.
fn thread(name: &str, second: i64) -> Thread {
    let remark = Remark {
        id: id(name),
        author: lena(),
        from_ai: true,
        kind: RemarkKind::Thread,
        at: at(second),
        edited: None,
        text: WORDS.into(),
        is_cut: false,
        answer: None,
        open: true,
    };
    Thread {
        id: ThreadId(format!("T {name}")),
        kind: ThreadKind::Lines,
        place: Some(FilePlace {
            path: "src/pay.rs".into(),
            line: Some(10),
        }),
        lines: Vec::new(),
        about: Some((8, 8)),
        is_resolved: false,
        is_outdated: false,
        can: ThreadRights {
            reply: true,
            resolve: true,
            reopen: false,
        },
        remarks: vec![remark],
    }
}

/// Each remark that repeats others, and which.
fn repeats(threads: Vec<Thread>) -> Vec<(String, Vec<String>)> {
    let talk = Talk {
        threads,
        has_pending_review: false,
        is_cut: false,
        is_refused: false,
    };
    let name = |remark: SeenRemark| remark.id.0;
    let names = |repeat: Repeat| {
        let of = repeat.of.into_iter().map(name).collect();
        (name(repeat.remark), of)
    };
    talk.repeats().into_iter().map(names).collect()
}

fn same(new: &str, of: &[&str]) -> (String, Vec<String>) {
    let of = of.iter().map(|name| (*name).to_string());
    (new.into(), of.collect())
}

#[test]
fn the_same_words_at_the_same_line_are_a_repeat() {
    let threads = vec![thread("A", 1), thread("B", 2), thread("C", 3)];
    let expected = [same("B", &["A"]), same("C", &["B", "A"])];
    assert_eq!(repeats(threads), expected);

    let mut new = thread("B", 2);
    new.remarks[0].text = format!("{WORDS}\n");
    assert_eq!(repeats(vec![thread("A", 1), new]), [same("B", &["A"])]);
}

/// Or a new problem would go unseen.
#[test]
fn anything_else_is_a_remark_of_its_own() {
    type Change = fn(&mut Thread);
    let changes: [(&str, Change); 13] = [
        ("line", |x| {
            x.place.as_mut().expect("a place").line = Some(11);
        }),
        ("file", |x| {
            x.place.as_mut().expect("a place").path = "src/web.rs".into();
        }),
        ("words", |x| x.remarks[0].text = "This can hang.".into()),
        ("author", |x| x.remarks[0].author = alex()),
        ("person", |x| x.remarks[0].from_ai = false),
        ("cut", |x| x.remarks[0].is_cut = true),
        ("no words", |x| x.remarks[0].text = " \u{200b}".into()),
        ("changed lines", |x| x.is_outdated = true),
        ("removed lines", |x| x.about = None),
        ("below", |x| x.kind = ThreadKind::Conversation),
        ("review", |x| x.kind = ThreadKind::Review),
        ("same time", |x| x.remarks[0].at = at(1)),
        ("nothing", |x| x.remarks.clear()),
    ];
    for (name, change) in changes {
        let mut new = thread("B", 2);
        change(&mut new);
        assert_eq!(repeats(vec![thread("A", 1), new]), [], "{name}");
    }
    for (name, change) in changes.into_iter().filter(|(name, _)| *name != "same time") {
        let mut old = thread("A", 1);
        change(&mut old);
        assert_eq!(repeats(vec![old, thread("B", 2)]), [], "{name}, before");
        // Both alike.
        if [
            "cut",
            "no words",
            "changed lines",
            "removed lines",
            "person",
        ]
        .contains(&name)
        {
            let (mut old, mut new) = (thread("A", 1), thread("B", 2));
            change(&mut old);
            change(&mut new);
            assert_eq!(repeats(vec![old, new]), [], "{name}, both");
        }
    }
}

/// The reply of an AI is about what was said before it.
#[test]
fn only_the_first_remark_of_a_thread_can_be_a_repeat() {
    let mut new = thread("B", 2);
    new.remarks[0].text = "Something else.".into();
    new.remarks.extend(thread("C", 3).remarks);
    assert_eq!(repeats(vec![thread("A", 1), new]), []);
}

fn own(answer: Answered, edited: Option<Timestamp>) -> OwnAnswer {
    let at = at(5);
    OwnAnswer { answer, at, edited }
}

#[test]
fn only_a_rejection_counts_for_a_repeat() {
    let rejected = Answered::Rejected("It can't.".into());
    let seen = |name: &str, edited| SeenRemark {
        id: id(name),
        edited,
    };
    let repeat = Repeat {
        remark: seen("C", Some(at(9))),
        of: vec![seen("B", None), seen("A", Some(at(2)))],
    };
    let after = |answers: &[(&str, OwnAnswer)]| {
        let find = |wanted: &RemarkId| {
            let mut answers = answers.iter();
            answers
                .find(|(name, _)| id(name) == *wanted)
                .map(|(_, own)| own)
        };
        repeat.answer(find).map(|own| (own.answer, own.edited))
    };
    let counts = Some((rejected.clone(), Some(at(9))));
    let old = own(rejected.clone(), Some(at(2)));

    assert_eq!(after(&[]), None);
    assert_eq!(after(&[("A", old.clone())]), counts);
    assert_eq!(after(&[("B", own(rejected.clone(), None))]), counts);

    // It was about another text.
    assert_eq!(after(&[("A", own(rejected.clone(), None))]), None);
    // The user has said something else since, or about this one.
    let fixed = Answered::Fixed {
        commit: Sha("c1".into()),
        in_branch: Some(true),
    };
    for later in [fixed, Answered::Seen, Answered::Rejected(" ".into())] {
        let later = own(later, None);
        assert_eq!(after(&[("A", old.clone()), ("B", later.clone())]), None);
        assert_eq!(after(&[("A", old.clone()), ("C", later)]), None);
    }
}

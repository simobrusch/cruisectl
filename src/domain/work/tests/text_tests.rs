//! The words for the user.

use super::support::*;
use crate::domain::fixtures::pr_id;
use crate::domain::work::*;
use crate::domain::{Gap, Readiness, ReadyAnswer, RemarkId, Sha};

fn questions() -> Vec<(Need, &'static str)> {
    let open = || vec![open_check("lint"), Open::Remark(RemarkId("r".into()))];
    let failed = Need::StepFailed {
        step: Step::Push,
        why: "refused".into(),
    };
    let limit = Need::StepLimit {
        step: Step::Build,
        kind: LimitKind::Turns,
    };
    let stuck = |sign| Need::NoProgress { sign, open: open() };
    vec![
        (
            failed,
            "Pushing the branch failed: \"refused\". Fix the cause and go on.",
        ),
        (
            Need::Stalled(Step::Build),
            "Building the story keeps stalling. Go on to try again, or take over.",
        ),
        (
            limit,
            "Building the story reached its turn limit. Go on for as much again, or take over.",
        ),
        (
            Need::UsageLimit,
            "The usage limit of the agent is reached. Go on when you can use it again.",
        ),
        (
            Need::ReviewerLogin("opencode auth login".into()),
            "The second agent, which reviews the change, needs a login. Run \"opencode auth login\" and go on. You can also name another \"reviewer\" for this repo in your settings.",
        ),
        (
            Need::StepFailed {
                step: Step::Review,
                why: "OpenCode: It isn't installed".into(),
            },
            "The review by a second agent failed: \"OpenCode: It isn't installed\". Fix the cause and go on. You can also name another \"reviewer\" for this repo in your settings.",
        ),
        (
            Need::Login("claude login".into()),
            "The agent needs a login. Run \"claude login\" and go on.",
        ),
        (
            Need::GaveUp("Which form?".into()),
            "The agent gave up and says: \"Which form?\". Answer it, or go on once it is settled. You can also take over or drop the work.",
        ),
        (
            Need::StepUnclear(Step::Review),
            "It's unclear whether reviewing the change worked. Go on to look again.",
        ),
        (
            Need::ReviewsUsed,
            "The change was reviewed 8 times without an end. Go on for more reviews, or take over.",
        ),
        (
            Need::MergesUsed,
            "The main branch was merged 5 times and conflicts again. Go on to merge it once more, or take over.",
        ),
        (
            Need::Disputed(open()),
            "The agents can't settle 2 points by themselves. Decide each one: have it fixed, or leave it for a reason. You can also take over.",
        ),
        (
            Need::RoundsUsed(Vec::new()),
            "3 rounds are used up and the tests fail. Go on for 3 more, or take over.",
        ),
        (
            stuck(Standstill::Undone),
            "The weakening is undone, so the files are as they were before, and 2 points are open. Go on to check them again, or tell the agent what to try.",
        ),
        (
            Need::TestsRed,
            "The tests failed 3 times in a row. Go on to run them again, and for more tries if they still fail, or take over.",
        ),
        (
            Need::NoChange,
            "The agent changed nothing. Tell it what is missing, or drop the work.",
        ),
        (
            Need::WorkLimit(LimitKind::Price),
            "The work reached its price limit. Go on for as much again, or take over.",
        ),
        (
            Need::RoundsUsed(open()),
            "3 rounds are used up and 2 points are open. Go on for 3 more, or take over.",
        ),
        (
            stuck(Standstill::NothingChanged),
            "The last fix changed no file, and 2 points are open. Go on to check again, or take over.",
        ),
        (
            stuck(Standstill::OldTree),
            "The folder has older files again, and 2 points are open. Go on to use them anyway, or take over.",
        ),
        (
            stuck(Standstill::SameFailure),
            "A check fails as before, and 2 points are open. Go on for 3 more rounds, or take over.",
        ),
    ]
}

fn questions_about_the_story() -> Vec<(Need, &'static str)> {
    let unclear = |questions: &[&str]| {
        Need::NotReady(ReadyAnswer {
            readiness: Readiness::Unclear("Nobody says who pays.".into()),
            questions: questions.iter().map(ToString::to_string).collect(),
        })
    };
    vec![
        (
            unclear(&[]),
            "The story isn't clear enough: \"Nobody says who pays\". Tell the agent what to do, change the story and check again, or go on anyway.",
        ),
        (
            unclear(&["Who pays?"]),
            "The story isn't clear enough: \"Nobody says who pays\". 1 question is open. Answer the agent, change the story and check again, or go on anyway.",
        ),
        (
            unclear(&["Who pays?", "When?"]),
            "The story isn't clear enough: \"Nobody says who pays\". 2 questions are open. Answer the agent, change the story and check again, or go on anyway.",
        ),
        (
            Need::NotReady(Readiness::TooBig("It is two stories.".into()).into()),
            "The story is too big for one pull request: \"It is two stories\". Tell the agent what to do, change the story and check again, or go on anyway.",
        ),
        (
            Need::NotChecked("the agent kept stalling".into()),
            "Nobody could check whether the story is ready: \"the agent kept stalling\". Check again, which costs something, go on without the check, or drop the work.",
        ),
    ]
}

fn questions_about_the_pr() -> Vec<(Need, &'static str)> {
    let open = vec![open_check("lint"), Open::Remark(RemarkId("r".into()))];
    vec![
        (
            Need::RerunsUsed { run: 7 },
            "Run 7 was cancelled again after 2 new starts. Find out why, then go on.",
        ),
        (
            Need::ForeignCommit,
            "The branch on GitHub has a commit that isn't from here. Take over to bring it in, or go on when it's gone.",
        ),
        (
            Need::PrClosed(pr_id(1)),
            "\"shop/pay#1\" is closed or merged. Open it again and go on, or drop the work.",
        ),
        (
            Need::ConflictUnclear,
            "GitHub sees a conflict, but there is nothing to merge. Look at the pull request, then go on.",
        ),
        (
            Need::CheckNeedsYou("deploy".into()),
            "The check \"deploy\" needs you. Look at it on GitHub, then go on.",
        ),
        (
            Need::Unproven(vec![Gap::ChecksNotReadable]),
            "It isn't proven to be clean. The checks can't be read. Log in to GitHub with a token that may read them.",
        ),
        (
            Need::NotCleanWithTeam(open),
            "The team has it, and 2 new points are open. Send it back to the agent, or go on to leave it so.",
        ),
        (
            Need::WaitedTooLong(Why::Unreachable),
            "GitHub doesn't answer, for too long now. Look into it, then go on.",
        ),
        (
            Need::NotReadable(vec!["phase".into()]),
            "This version can't read a part of the saved work: \"phase\". Update cruisectl, or go on from a safe step.",
        ),
    ]
}

#[test]
fn each_question_says_what_to_do_next() {
    let all = [
        questions(),
        questions_about_the_story(),
        questions_about_the_pr(),
    ];
    for (need, text) in all.into_iter().flatten() {
        assert_eq!(need.to_string(), text);
    }
}

#[test]
fn what_is_left_over_has_a_name() {
    let wish = |text: &str| order(1, text);
    let named = |left, points| {
        let text = Need::NotFinished { left, points }.to_string();
        let middle = text.strip_prefix("People can read the pull request now, but ");
        let end = ". Go on to finish and push it, or leave the pull request as it is.";
        middle
            .and_then(|text| text.strip_suffix(end))
            .expect("the frame")
            .to_owned()
    };
    let left = LeftOver {
        orders: vec![wish("rename x")],
        done: vec![wish("add y")],
        commit: Some(Sha("a1".into())),
        change: Change::Yes,
        is_incomplete: false,
    };
    assert_eq!(
        named(left.clone(), vec![open_check("lint")]),
        "\"rename x\" and the check \"lint\" aren't done, and \"add y\", the commit \"a1\" and uncommitted changes aren't pushed"
    );
    assert_eq!(
        left.to_string(),
        "Left behind: \"rename x\" isn't done, and \"add y\", the commit \"a1\" and uncommitted changes aren't pushed."
    );
    let others = vec![
        Open::Remark(RemarkId("r".into())),
        Open::Finding(FindingId("f".into())),
        Open::Conflict(Vec::new()),
        Open::Weakened(WeakId("w".into())),
        wish("z"),
    ];
    assert_eq!(
        named(LeftOver::default(), others),
        "a comment of an AI, a finding of our review, a conflict and 2 more aren't done"
    );
    let change = |change| LeftOver {
        change,
        ..LeftOver::default()
    };
    assert_eq!(
        named(change(Change::Yes), Vec::new()),
        "uncommitted changes aren't pushed"
    );
    assert_eq!(
        named(change(Change::Unread), Vec::new()),
        "nobody has looked at the folder since a step was cut short"
    );
    assert_eq!(
        named(change(Change::Theirs), Vec::new()),
        "you still had the folder"
    );
    let incomplete = LeftOver {
        commit: Some(Sha("a1".into())),
        is_incomplete: true,
        ..LeftOver::default()
    };
    assert_eq!(
        incomplete.to_string(),
        "Left behind: the commit \"a1\" isn't pushed, and perhaps more than cruisectl \
         knows, since a part of what it saved can't be read."
    );
    let undone = LeftOver {
        done: vec![Open::Undo {
            id: OrderId(2),
            check: WeakId("w".into()),
        }],
        ..LeftOver::default()
    };
    assert_eq!(
        named(undone, Vec::new()),
        "undoing a weakened check isn't pushed"
    );
    assert_eq!(
        named(LeftOver::default(), Vec::new()),
        "a change isn't pushed"
    );
}

#[test]
fn text_from_outside_can_not_disturb_a_question() {
    let need = Need::GaveUp("a\u{1b}[31m\u{202e}\n\"b\"".into());
    let text = need.to_string();
    assert!(text.contains("\"a[31m 'b'\""), "{text}");
}

#[test]
fn one_point_is_not_many() {
    let need = Need::RoundsUsed(vec![open_check("lint")]);
    assert!(need.to_string().contains("1 point is open"), "{need}");
}

#[test]
fn holds_have_words_too() {
    let weak = |count: usize| {
        let ids = (0..count).map(|id| WeakId(id.to_string()));
        Hold::Weakened(ids.collect()).to_string()
    };
    assert_eq!(Hold::Paused.to_string(), "Paused. Go on when you like.");
    assert_eq!(
        Hold::TakenOver.to_string(),
        "You have taken over. Hand it back when you are done."
    );
    assert_eq!(
        Hold::AskPush.to_string(),
        "Ready to push. Look at the commits, then go on."
    );
    assert!(weak(1).starts_with("1 check was weakened."));
    assert!(weak(2).starts_with("2 checks were weakened."));
    let need = Need::TestsRed;
    assert_eq!(Hold::Needs(need.clone()).to_string(), need.to_string());
}

#[test]
fn every_wait_and_step_has_words() {
    use Why::*;
    for why in [
        Slot,
        UsageLimit,
        ChecksRunning,
        ChecksStarting,
        ChecksDown,
        AiReview,
        OwnReview,
        Answers,
        Unreachable,
        OtherHead,
        StepUnclear,
    ] {
        assert!(!why.to_string().is_empty());
    }
    let rerun = Step::Rerun { run: 7, attempt: 1 };
    assert_eq!(rerun.to_string(), "starting run 7 again");
}

#[test]
fn a_standstill_names_every_order_that_going_on_would_drop() {
    let question = |sign, open: &[Open]| {
        let open = open.to_vec();
        Need::NoProgress { sign, open }.to_string()
    };
    let one = [order(1, "rename x"), open_check("lint")];
    assert_eq!(
        question(Standstill::NothingChanged, &one),
        "The last fix changed no file: 1 point is open, and \"rename x\" still counts as open. \
         Go on without it if that is done or not needed, or take over."
    );
    let many: Vec<Open> = (1..=5).map(|nth| order(nth, &format!("x{nth}"))).collect();
    assert_eq!(
        question(Standstill::OldTree, &many),
        "The folder has older files again: \"x1\", \"x2\", \"x3\", \"x4\" and \"x5\" still \
         count as open. Go on without them if they are done or not needed, or take over."
    );
    let undo = Open::Undo {
        id: OrderId(1),
        check: WeakId("w".into()),
    };
    assert_eq!(
        question(Standstill::Undone, &[undo]),
        "The weakening is undone, so the files are as they were before. \
         Go on to check them again, or tell the agent what to try."
    );
    assert_eq!(
        question(Standstill::MaybeOldTree, &[]),
        "These may be older files, as nobody has seen all that were there. \
         Go on to use them anyway, or take over."
    );
}

/// Whoever answers has to know all of it, but reads nothing twice.
#[test]
fn a_question_names_every_text_that_its_words_lack() {
    let failed = |why: &str| {
        let step = Step::Push;
        let why = why.into();
        Hold::Needs(Need::StepFailed { step, why }).unsaid()
    };
    let nothing: [&str; 0] = [];
    assert_eq!(failed("refused"), nothing);
    assert_eq!(failed("the hook says \"no\""), nothing);
    assert_eq!(failed(" "), nothing);
    let long = format!("{} the end", "a reason ".repeat(100));
    assert_eq!(failed(&long), [&*long]);

    let many: Vec<Open> = (1..=9).map(|nth| order(nth, &format!("x{nth}"))).collect();
    let used = Hold::Needs(Need::RoundsUsed(many));
    let said = used.to_string();
    let unsaid = used.unsaid();
    for nth in 1..=9 {
        let text = format!("x{nth}");
        assert!(
            said.contains(&text) != unsaid.contains(&text),
            "{text}: {said}"
        );
    }
    assert_eq!(Hold::Paused.unsaid(), nothing);
}

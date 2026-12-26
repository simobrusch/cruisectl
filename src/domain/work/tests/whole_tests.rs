//! What belongs to a question and has no room in its words.

use super::support::*;
use crate::domain::work::*;
use crate::domain::{Gap, Readiness, ReadyAnswer, RemarkId, Sha};

fn many() -> Vec<Open> {
    let remark = |id: &str| Open::Remark(RemarkId(id.into()));
    vec![
        open_check("lint"),
        open_check("lint"),
        open_check(&"x".repeat(150)),
        remark("a"),
        remark("b"),
        Open::Finding(FindingId("f".into())),
        order(1, "Use the mock"),
    ]
}

fn named() -> Vec<String> {
    vec![
        "the check \"lint\"".into(),
        "the check \"lint\"".into(),
        format!("the check \"{}\"", "x".repeat(150)),
        "2 comments of AIs".into(),
        "a finding of our review".into(),
    ]
}

#[test]
fn all_that_is_open_has_a_name() {
    for need in [
        Need::RoundsUsed(many()),
        Need::NotCleanWithTeam(many()),
        Need::Disputed(many()),
        Need::NoProgress {
            sign: Standstill::SameFailure,
            open: many(),
        },
        Need::NotFinished {
            left: LeftOver::default(),
            points: many(),
        },
    ] {
        let hold = Hold::Needs(need);
        assert_eq!(hold.details(), named(), "{hold}");
    }
    assert_eq!(
        Hold::Needs(Need::RoundsUsed(many())).unsaid(),
        ["Use the mock"]
    );
}

/// Its question has room for the start of a command only.
#[test]
fn the_whole_command_to_log_in_is_there_for_both_agents() {
    let command = format!("CLAUDE_CONFIG_DIR={} claude", "x".repeat(400));
    for need in [
        Need::Login(command.clone()),
        Need::ReviewerLogin(command.clone()),
    ] {
        assert_eq!(Hold::Needs(need).unsaid(), [command.as_str()]);
    }
}

#[test]
fn every_reason_why_nobody_can_prove_it_is_named() {
    let gaps = vec![
        Gap::CheckStale("lint".into()),
        Gap::RequiredMissing("deploy".into()),
    ];
    let texts: Vec<String> = gaps.iter().map(ToString::to_string).collect();
    assert_eq!(Hold::Needs(Need::Unproven(gaps.clone())).details(), texts);
    // The question has the only one already.
    let one = Hold::Needs(Need::Unproven(gaps[..1].to_vec()));
    assert!(one.to_string().contains(&texts[0]));
    assert_eq!(one.details(), Vec::<String>::new());
}

#[test]
fn a_question_that_names_everything_repeats_nothing() {
    let left = LeftOver {
        commit: Some(Sha("a1".into())),
        change: Change::Yes,
        ..LeftOver::default()
    };
    let hold = Hold::Needs(Need::NotFinished {
        left: left.clone(),
        points: Vec::new(),
    });
    assert_eq!(hold.details(), Vec::<String>::new());
    assert_eq!(left.details(), Vec::<String>::new());
}

/// Otherwise the user would throw away something that nobody has told them about.
#[test]
fn what_is_left_behind_is_named_as_a_whole() {
    let long = "x".repeat(300);
    let left = LeftOver {
        orders: vec![order(1, "one"), order(2, &long)],
        done: vec![order(3, "three"), order(4, "four"), order(5, "five")],
        commit: Some(Sha("a1".into())),
        change: Change::Yes,
        is_incomplete: false,
    };
    assert_eq!(left.details(), ["the commit \"a1\"", "uncommitted changes"]);
    let unsaid = left.unsaid();
    assert!(unsaid.contains(&long), "{unsaid:?}");
    for text in ["one", "three", "four", "five"] {
        let is_said = left.to_string().contains(&format!("\"{text}\""));
        assert!(is_said || unsaid.contains(&text.into()), "{text}: {left}");
    }
}

#[test]
fn what_the_question_calls_done_is_not_open() {
    let open = vec![
        Open::Undo {
            id: OrderId(1),
            check: WeakId("w1".into()),
        },
        open_check("lint"),
    ];
    let of = |sign| {
        let open = open.clone();
        Hold::Needs(Need::NoProgress { sign, open }).details()
    };
    assert_eq!(of(Standstill::Undone), ["the check \"lint\""]);
    assert_eq!(
        of(Standstill::SameFailure),
        ["the check \"lint\"", "undoing a weakened check"]
    );
}

#[test]
fn a_question_about_the_story_has_its_reason_and_every_question() {
    let long = "x".repeat(300);
    let need = Need::NotReady(ReadyAnswer {
        readiness: Readiness::TooBig(long.clone()),
        questions: vec!["Who pays?".into(), "When?".into()],
    });
    let expected = [long.as_str(), "Who pays?", "When?"];
    assert_eq!(Hold::Needs(need).unsaid(), expected);
    assert_eq!(Hold::Needs(Need::NotChecked(long.clone())).unsaid(), [long]);
}

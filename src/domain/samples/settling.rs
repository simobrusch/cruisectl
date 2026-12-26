//! What a work can ask the user to settle, with every variant.

use super::sha;
use crate::domain::RemarkId;
use crate::domain::proof::CriterionId;
use crate::domain::review::{
    About, AiFinding, Decision, Described, FindingState, Found, LeftOut, Place, Reply, Said, Weight,
};
use crate::domain::weakened::{
    ChangedLine, ControlFile, Controls, LinePart, WeakChange, WeakKind, Weakened,
};
use crate::domain::work::{AskedChange, AskedPoint, Dispute, FindingId, Open, Unsettled, WeakId};

/// With each kind of change, and each thing that a reviewer can say about a point.
pub fn to_settle() -> Vec<Unsettled> {
    let _: fn(Unsettled, WeakChange) = |what, change| {
        match what {
            Unsettled::Weakened(_) | Unsettled::Disputed(_) => {}
        }
        match change {
            WeakChange::Check(_) | WeakChange::Controls(_) => {}
        }
    };
    let id = |id: &str| WeakId(id.into());
    let part = |skipped| LinePart {
        skipped,
        text: "run: just test".into(),
    };
    let check = WeakChange::Check(Weakened {
        id: id("w1"),
        kind: WeakKind::TestGone,
        path: "tests/pay.rs".into(),
        line: Some(3),
        is_old_line: false,
        was: "fn it_pays()".into(),
        now: "fn pays()".into(),
        words: "The test \"it_pays\" is gone.".into(),
    });
    let controls = WeakChange::Controls(Controls {
        id: id("w2"),
        files: vec![ControlFile {
            path: ".github/workflows/ci.yml".into(),
            old_path: Some(".github/workflows/test.yml".into()),
            words: vec!["This file is new.".into()],
            lines: vec![ChangedLine {
                is_new: true,
                number: 7,
                below: Some(vec![part(0)]),
                parts: vec![part(2)],
            }],
            hidden_old: 1,
            hidden_new: 2,
        }],
        more: 1,
    });
    let known = [check, controls].map(|change| AskedChange {
        id: change.id().clone(),
        change: Some(change),
    });
    let lost = AskedChange {
        id: id("w3"),
        change: None,
    };
    let weakened = Unsettled::Weakened(known.into_iter().chain([lost]).collect());
    let descriptions = [
        None,
        Some(Described::Fits),
        Some(Described::Differs),
        Some(Described::Unsure),
    ];
    let disputes = descriptions.map(|description| {
        Unsettled::Disputed(Dispute {
            by: Some("opencode".into()),
            points: asked_points(),
            description,
            checked: vec!["The form".into()],
            left_out: LeftOut {
                high: 1,
                low: 2,
                checked: 3,
            },
        })
    });
    [weakened].into_iter().chain(disputes).collect()
}

fn asked_points() -> Vec<AskedPoint> {
    let said = |text: &str| Said::of(text).expect("words");
    let reason = || said("Nobody pays in yen");
    let rejected = |reply| FindingState::Rejected {
        reason: reason(),
        reply,
    };
    let states = [
        FindingState::Open,
        FindingState::Fixed(sha()),
        rejected(Reply::NotYet),
        rejected(Reply::No),
        rejected(Reply::Agrees),
        FindingState::Gone { fixed: Some(sha()) },
    ];
    let abouts = [About::Code, About::NotDone, About::NotDescribed];
    let places = [Found::Yes, Found::NoFile, Found::NoLine, Found::Unread];
    let decisions = [
        None,
        Some(Decision::Wants),
        Some(Decision::Rejects(reason())),
    ];
    let points = (1..).zip(states).map(|(number, state): (usize, _)| {
        let id = FindingId(format!("f{number}"));
        AskedPoint {
            point: Open::Finding(id.clone()),
            finding: Some(AiFinding {
                id,
                about: abouts[number % 3],
                criterion: Some(CriterionId::of("Yen are fine")),
                place: Some(Place {
                    path: "src/pay.rs".into(),
                    line: Some(12),
                    found: places[number % 4],
                }),
                words: said("It forgets yen"),
                weight: [Weight::High, Weight::Low][number % 2],
                state,
                decision: decisions[number % 3].clone(),
                seen: sha(),
                more: Some(said("Yen are in the story")),
            }),
            reason: Some("Nobody pays in yen".into()),
            is_answer_lost: false,
        }
    });
    let lost = AskedPoint {
        point: Open::Remark(RemarkId("IC_1".into())),
        finding: None,
        reason: None,
        is_answer_lost: true,
    };
    points.chain([lost]).collect()
}

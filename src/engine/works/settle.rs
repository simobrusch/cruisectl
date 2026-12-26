//! What the user has to read before they settle what a work can't go on without.

use super::findings::Findings;
use crate::clean::{clean, clean_code};
use crate::domain::review::{AiFinding, Decision, FindingState, Place, Said};
use crate::domain::weakened::{ControlFile, Controls, LinePart, SeenChange, WeakChange, Weakened};
use crate::domain::work::{
    AskedChange, AskedPoint, Dispute, Hold, Need, ToSettle, Unsettled, WeakId,
};
use crate::store::{Loaded, Note, SavedWork};

/// `None` if a yes to go on is all that it needs, or if it asks nothing. `notes` are what
/// reviews have found.
pub(super) fn to_settle(saved: &SavedWork, notes: &Loaded<Note>) -> Option<ToSettle> {
    let work = &saved.work;
    if work.phase.is_over() {
        return None;
    }
    let what = match &work.hold {
        Some(Hold::Weakened(checks)) => {
            let known = saved.beside.weakened.as_deref().unwrap_or_default();
            let asked = checks.iter().map(|id| asked_change(id, known));
            Unsettled::Weakened(asked.collect())
        }
        Some(Hold::Needs(Need::Disputed(points))) => Unsettled::Disputed(safe_dispute(
            Findings::of(notes, work).dispute(work, points),
        )),
        _ => return None,
    };
    Some(ToSettle {
        since: work.since,
        what,
    })
}

fn asked_change(id: &WeakId, known: &[SeenChange]) -> AskedChange {
    let change = known.iter().find(|seen| seen.change.id() == id);
    AskedChange {
        id: id.clone(),
        change: change.map(|seen| safe_change(&seen.change)),
    }
}

/// The ID stays, since the answer names it.
fn safe_change(change: &WeakChange) -> WeakChange {
    match change {
        WeakChange::Check(weak) => WeakChange::Check(Weakened {
            id: weak.id.clone(),
            kind: weak.kind,
            path: clean_code(&weak.path),
            line: weak.line,
            is_old_line: weak.is_old_line,
            was: clean_code(&weak.was),
            now: clean_code(&weak.now),
            words: clean_code(&weak.words),
        }),
        WeakChange::Controls(controls) => WeakChange::Controls(Controls {
            id: controls.id.clone(),
            files: controls.files.iter().map(safe_file).collect(),
            more: controls.more,
        }),
    }
}

fn safe_file(file: &ControlFile) -> ControlFile {
    let mut file = file.clone();
    file.path = clean_code(&file.path);
    file.old_path = file.old_path.as_deref().map(clean_code);
    for words in &mut file.words {
        *words = clean_code(words);
    }
    for line in &mut file.lines {
        for part in line.below.iter_mut().flatten().chain(&mut line.parts) {
            let LinePart { text, .. } = part;
            *text = clean_code(text);
        }
    }
    file
}

/// What was saved can be damaged, so nobody trusts that it was cleaned before.
fn safe_dispute(dispute: Dispute) -> Dispute {
    let points = dispute.points.into_iter().map(|asked| AskedPoint {
        finding: asked.finding.and_then(safe_finding),
        reason: asked.reason.as_deref().map(clean),
        ..asked
    });
    Dispute {
        by: dispute.by.as_deref().map(clean),
        points: points.collect(),
        checked: dispute.checked.iter().map(|text| clean(text)).collect(),
        ..dispute
    }
}

/// `None` if it says nothing.
fn safe_finding(finding: AiFinding) -> Option<AiFinding> {
    let safe = |said: &Said| Said::of(said.as_str());
    Some(AiFinding {
        words: safe(&finding.words)?,
        more: finding.more.as_ref().and_then(safe),
        place: finding.place.map(|place| Place {
            path: clean_code(&place.path),
            ..place
        }),
        state: match finding.state {
            FindingState::Rejected { reason, reply } => FindingState::Rejected {
                reason: safe(&reason)?,
                reply,
            },
            state => state,
        },
        decision: match finding.decision {
            Some(Decision::Rejects(reason)) => safe(&reason).map(Decision::Rejects),
            decision => decision,
        },
        ..finding
    })
}

//! What reviews have found in a work, as it is kept, and what became of it since.
//!
//! The newest review is one note, with all that is known from the ones before. Only a
//! review writes it. What the user decides about a finding is a note of its own, so that
//! none of the two can take back what the other has saved. What the writer has rejected
//! is in the work itself.
//!
//! A comment of another AI that the writer has rejected is treated like a finding: our
//! reviewer has to agree, or the user decides.

use serde_json::json;

use crate::domain::review::{
    About, AiFinding, Decision, FindingState, LeftOut, Place, Reply, ReviewAnswer, Said, Weight,
};
use crate::domain::work::{AskedPoint, Dispute, FindingId, Hold, Need, Open, Work};
use crate::domain::{RemarkId, Sha};
use crate::store::{Loaded, Note};

/// The ID of a finding is a hash, so none is called like this.
const REVIEW: &str = "review";
const VERSION: u32 = 1;
/// Before the ID of a comment that is treated like a finding.
const COMMENT: &str = "comment/";
/// Which program reviewed, beside the review itself. An older note has none.
const BY: &str = "by";

const NOT_KNOWN: &str =
    "Nobody has asked about this, so nothing was changed. Look at the work again.";
const NO_WORDS_LEFT: &str = "The words of this finding can't be read any more, so no agent can fix \
     it. Leave it for a reason, or take the work over. Nothing was changed.";

const IS_ANSWERED: &str = "This is decided already, so nothing was changed. If you want to \
     change it, decide the other points first.";
const IS_GONE: &str = "The reviewer doesn't see this any more, so nothing was changed. If it is \
     still wrong, write what, and send the work back.";

/// A comment on the pull request that another AI wrote and the writer has rejected.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Comment {
    pub id: RemarkId,
    pub place: Option<Place>,
    pub words: Said,
}

/// What is known about a work, with all that was said since its newest review.
pub(super) struct Findings {
    /// `None` if there is none, or if nobody can read it.
    review: Option<ReviewAnswer>,
    /// The program that reviewed, if it is known.
    by: Option<String>,
    /// What the writer has rejected and no reviewer can judge: the review doesn't have it,
    /// or the reason says nothing. The user hasn't left it either.
    lost: Vec<FindingId>,
    /// What the user has decided about these can't be read any more, so they have to be asked
    /// again.
    unread: Vec<FindingId>,
    /// What the user has decided about, as far as it can be read.
    answered: Vec<FindingId>,
    /// Comments that the writer has rejected and no review has seen.
    unseen: Vec<RemarkId>,
    /// Whether everything could be read.
    pub is_complete: bool,
}

/// What stands in the way of a commit.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Standing {
    /// What the writer has to do something about. `None` if nobody has reviewed the
    /// commit, as far as we know.
    pub findings: Option<Vec<FindingId>>,
    /// What only the user can settle.
    pub disputes: Vec<Open>,
    /// What the writer has rejected and no reviewer has judged since.
    pub unjudged: Vec<Open>,
    pub wants_review: bool,
}

impl Findings {
    pub fn of(notes: &Loaded<Note>, work: &Work) -> Self {
        let mut found = Self {
            review: None,
            by: None,
            lost: Vec::new(),
            unread: Vec::new(),
            answered: Vec::new(),
            unseen: Vec::new(),
            is_complete: notes.problems.is_empty(),
        };
        let mut decisions: Vec<(&str, Decision)> = Vec::new();
        for note in &notes.items {
            let json = (note.version == VERSION).then(|| note.json.clone());
            let json = json.unwrap_or_default();
            if note.id == REVIEW {
                found.by = json[BY].as_str().map(Into::into);
                found.review = serde_json::from_value(json).ok();
                found.is_complete &= found.review.is_some();
            } else if let Ok(decision) = serde_json::from_value(json) {
                decisions.push((&note.id, decision));
            } else {
                found.unread.push(FindingId(note.id.clone()));
                found.is_complete = false;
            }
        }
        let decided = |id: &FindingId| {
            let decision = decisions.iter().find(|(its, _)| *its == id.0);
            decision.map(|(_, decision)| decision.clone())
        };
        let answered = decisions.iter().map(|(id, _)| FindingId((*id).into()));
        found.answered = answered.collect();
        let known = found.review.as_mut().map(|review| &mut review.findings);
        let mut known: Vec<&mut AiFinding> = known.into_iter().flatten().collect();
        for finding in &mut known {
            let point = point_of(&finding.id);
            let rejection = work.rejected.iter().find(|old| old.point == point);
            let reason = rejection.and_then(|old| Said::of(&old.reason));
            finding.decision = decided(&finding.id);
            finding.state = state_now(finding, reason);
        }
        for old in &work.rejected {
            let Some(id) = id_of(&old.point) else {
                continue;
            };
            let is_open = !matches!(decided(&id), Some(Decision::Rejects(_)));
            if !is_open || known.iter().any(|finding| finding.id == id) {
                continue;
            }
            match &old.point {
                Open::Remark(remark) if Said::of(&old.reason).is_some() => {
                    found.unseen.push(remark.clone());
                }
                _ => found.lost.push(id),
            }
        }
        // A comment is only about its rejection. Without that, GitHub says how it stands.
        if let Some(review) = &mut found.review {
            review.findings.retain(|finding| {
                let point = point_of(&finding.id);
                matches!(point, Open::Finding(_))
                    || work.rejected.iter().any(|old| old.point == point)
            });
        }
        found
    }

    /// The comments whose words the next review needs.
    pub fn unseen(&self) -> &[RemarkId] {
        &self.unseen
    }

    /// All that the next review has to say something about.
    pub fn earlier(&self, work: &Work, head: &Sha, comments: Vec<Comment>) -> Vec<AiFinding> {
        let known = self
            .review
            .iter()
            .flat_map(|review| review.findings.clone());
        let new = comments.into_iter().filter_map(|comment| {
            let point = Open::Remark(comment.id);
            let rejection = work.rejected.iter().find(|old| old.point == point)?;
            Some(AiFinding {
                id: id_of(&point)?,
                about: About::Code,
                criterion: None,
                place: comment.place,
                words: comment.words,
                weight: Weight::High,
                state: FindingState::Rejected {
                    reason: Said::of(&rejection.reason)?,
                    reply: Reply::NotYet,
                },
                decision: None,
                seen: head.clone(),
                more: None,
            })
        });
        known.chain(new).collect()
    }

    pub fn standing(&self, head: &Sha) -> Standing {
        let unseen = self.unseen.iter().cloned().map(Open::Remark);
        let Some(review) = &self.review else {
            let lost = self.lost.iter().map(point_of);
            return Standing {
                unjudged: lost.chain(unseen).collect(),
                ..Standing::default()
            };
        };
        let is_unread = |id: &FindingId| self.unread.contains(id);
        // A comment is here only if the writer has rejected it. If it is open all the
        // same, the user wants it fixed.
        let open = review.open_for(head);
        let (findings, comments): (Vec<_>, Vec<_>) = (open.iter().flatten())
            .filter(|id| !is_unread(id))
            .cloned()
            .partition(|id| matches!(point_of(id), Open::Finding(_)));
        let is_there = |one: &&AiFinding| !matches!(one.state, FindingState::Gone { .. });
        let unread = review.findings.iter().filter(is_there);
        let unread = unread.map(|one| &one.id).filter(|id| is_unread(id));
        let disputes = review.disputes().into_iter().map(|one| &one.id);
        let disputes = disputes.filter(|id| !is_unread(id));
        let disputes = disputes.chain(&comments).chain(&self.lost).chain(unread);
        let unjudged = review.unanswered().into_iter().map(|one| point_of(&one.id));
        let unjudged: Vec<Open> = unjudged.chain(unseen).collect();
        Standing {
            disputes: disputes.map(point_of).collect(),
            findings: open.is_some().then_some(findings),
            wants_review: !unjudged.is_empty() || review.left_out.high > 0,
            unjudged,
        }
    }

    /// What the user has to read about these points before they settle them.
    pub fn dispute(self, work: &Work, points: &[Open]) -> Dispute {
        let known = self.review.iter().flat_map(|review| &review.findings);
        let asked = points.iter().map(|point| {
            let id = id_of(point);
            let mut known = known.clone();
            let rejection = work.rejected.iter().find(|old| old.point == *point);
            AskedPoint {
                point: point.clone(),
                finding: known.find(|one| Some(&one.id) == id.as_ref()).cloned(),
                reason: rejection.map(|old| old.reason.clone()),
                is_answer_lost: id.is_some_and(|id| self.unread.contains(&id)),
            }
        });
        let points = asked.collect();
        let Some(review) = self.review else {
            return Dispute {
                by: None,
                points,
                description: None,
                checked: Vec::new(),
                left_out: LeftOut::default(),
            };
        };
        let checked = review.checked.iter().map(|one| one.as_str().to_owned());
        Dispute {
            by: self.by,
            points,
            description: review.description,
            checked: checked.collect(),
            left_out: review.left_out,
        }
    }

    /// The finding that this decision of the user is about. An error is for the user.
    pub fn decided(
        &self,
        work: &Work,
        point: &Open,
        decision: &Decision,
    ) -> Result<FindingId, String> {
        let id = id_of(point).ok_or(NOT_KNOWN)?;
        let mut known = self.review.iter().flat_map(|review| &review.findings);
        let known = known.find(|finding| finding.id == id);
        let is_gone = known.is_some_and(|one| matches!(one.state, FindingState::Gone { .. }));
        let is_rejected = work.rejected.iter().any(|old| old.point == *point);
        // While other points are still asked about, a window can show the question as it was
        // before this answer.
        let is_answered = self.answered.contains(&id)
            && matches!(&work.hold, Some(Hold::Needs(Need::Disputed(open))) if !open.contains(point));
        match point {
            _ if is_answered => Err(IS_ANSWERED.into()),
            _ if is_gone && *decision == Decision::Wants => Err(IS_GONE.into()),
            Open::Finding(_) if known.is_some() => Ok(id),
            Open::Finding(_) if is_rejected && *decision == Decision::Wants => {
                Err(NO_WORDS_LEFT.into())
            }
            _ if is_rejected => Ok(id),
            _ => Err(NOT_KNOWN.into()),
        }
    }
}

/// With what the writer and the user have said since the review.
fn state_now(finding: &AiFinding, reason: Option<Said>) -> FindingState {
    let is_wanted = finding.decision == Some(Decision::Wants);
    match (&finding.state, reason) {
        (FindingState::Gone { .. }, _) => finding.state.clone(),
        // The user has overruled the writer, whatever it says again.
        (FindingState::Rejected { .. }, _) | (_, Some(_)) if is_wanted => FindingState::Open,
        (FindingState::Rejected { reason: old, .. }, Some(new)) if *old == new => {
            finding.state.clone()
        }
        (_, Some(reason)) => FindingState::Rejected {
            reason,
            reply: Reply::NotYet,
        },
        (state, None) => state.clone(),
    }
}

fn point_of(id: &FindingId) -> Open {
    match id.0.strip_prefix(COMMENT) {
        Some(remark) => Open::Remark(RemarkId(remark.into())),
        None => Open::Finding(id.clone()),
    }
}

/// `None` if it is nothing that a reviewer can agree with.
fn id_of(point: &Open) -> Option<FindingId> {
    match point {
        Open::Finding(id) => Some(id.clone()),
        Open::Remark(RemarkId(id)) => Some(FindingId(format!("{COMMENT}{id}"))),
        _ => None,
    }
}

/// `by` is the program that reviewed.
pub(super) fn review_note(review: &ReviewAnswer, by: &str) -> Note {
    let mut json = json!(review);
    json[BY] = by.into();
    note(REVIEW, json)
}

pub(super) fn decision_note(id: &FindingId, decision: &Decision) -> Note {
    note(&id.0, json!(decision))
}

fn note(id: &str, json: serde_json::Value) -> Note {
    Note {
        id: id.into(),
        version: VERSION,
        json,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::fixtures;
    use crate::domain::work::{Rejection, WorkId};

    const WHY: &str = "Nobody pays in yen";

    fn sha() -> Sha {
        Sha("a1".into())
    }

    fn said(text: &str) -> Said {
        Said::of(text).expect("words")
    }

    fn finding(id: &str, state: FindingState) -> AiFinding {
        AiFinding {
            id: FindingId(id.into()),
            about: About::Code,
            criterion: None,
            place: None,
            words: said("It forgets yen"),
            weight: Weight::High,
            state,
            decision: None,
            seen: sha(),
            more: None,
        }
    }

    fn rejected(reason: &str, reply: Reply) -> FindingState {
        let reason = said(reason);
        FindingState::Rejected { reason, reply }
    }

    fn review(findings: Vec<AiFinding>) -> Note {
        let review = ReviewAnswer {
            commit: sha(),
            criteria: Vec::new(),
            description: None,
            findings,
            checked: vec![said("The form")],
            left_out: LeftOut::default(),
        };
        review_note(&review, "claude")
    }

    fn loaded(items: Vec<Note>) -> Loaded<Note> {
        let problems = Vec::new();
        Loaded { items, problems }
    }

    /// A work whose writer has rejected these.
    fn work(points: &[(Open, &str)]) -> Work {
        let id = WorkId(uuid::Uuid::nil());
        let (story, repo) = (fixtures::key("PAY-1"), "shop/pay".into());
        let new = Work::new(id, story, repo, "feat/pay-1".into(), fixtures::at(1));
        let rejected = points.iter().map(|(point, reason)| Rejection {
            point: point.clone(),
            reason: (*reason).into(),
        });
        Work {
            rejected: rejected.collect(),
            ..new
        }
    }

    fn ours(id: &str) -> Open {
        Open::Finding(FindingId(id.into()))
    }

    fn comment(id: &str) -> Open {
        Open::Remark(RemarkId(id.into()))
    }

    fn standing(notes: Vec<Note>, work: &Work) -> Standing {
        Findings::of(&loaded(notes), work).standing(&sha())
    }

    fn settled() -> Standing {
        Standing {
            findings: Some(Vec::new()),
            ..Standing::default()
        }
    }

    fn disputed(point: Open) -> Standing {
        Standing {
            disputes: vec![point],
            ..settled()
        }
    }

    #[test]
    fn without_a_review_of_the_commit_nothing_is_known() {
        let notes = vec![review(vec![finding("f1", FindingState::Open)])];
        let known = Findings::of(&loaded(notes), &work(&[]));
        assert_eq!(known.standing(&Sha("b2".into())), Standing::default());
        assert_eq!(standing(Vec::new(), &work(&[])), Standing::default());
    }

    /// Whoever takes it for no finding would let the work pass.
    #[test]
    fn a_review_that_can_not_be_read_is_none() {
        let odd = Note {
            version: 2,
            ..review(Vec::new())
        };
        let broken = Note {
            json: json!({ "commit": "a1" }),
            ..review(Vec::new())
        };
        let lost = Loaded {
            items: Vec::new(),
            problems: vec!["One note can't be read.".into()],
        };
        for notes in [loaded(vec![odd]), loaded(vec![broken]), lost] {
            let known = Findings::of(&notes, &work(&[]));
            assert!(!known.is_complete);
            assert_eq!(known.standing(&sha()), Standing::default());
        }
    }

    #[test]
    fn a_rejection_since_the_review_has_to_be_reviewed() {
        let work = work(&[(ours("f1"), WHY)]);
        let unseen = Standing {
            unjudged: vec![ours("f1")],
            wants_review: true,
            ..settled()
        };
        for (state, expected) in [
            (FindingState::Open, &unseen),
            (FindingState::Fixed(sha()), &unseen),
            // The writer has found another reason.
            (rejected("It is slow", Reply::No), &unseen),
            (rejected("It is slow", Reply::Agrees), &unseen),
            (rejected(WHY, Reply::No), &disputed(ours("f1"))),
            (rejected(WHY, Reply::Agrees), &settled()),
            (FindingState::Gone { fixed: None }, &settled()),
        ] {
            let notes = vec![review(vec![finding("f1", state.clone())])];
            assert_eq!(standing(notes, &work), *expected, "{state:?}");
        }
    }

    #[test]
    fn the_word_of_the_user_counts_more_than_all_others() {
        let (id, leaves) = (FindingId("f1".into()), Decision::Rejects(said("Later")));
        let still_open = Standing {
            findings: Some(vec![id.clone()]),
            ..Standing::default()
        };
        let its = |state, decision| {
            vec![
                decision_note(&id, decision),
                review(vec![finding("f1", state)]),
            ]
        };
        let (rejected_by, nobody) = (work(&[(ours("f1"), WHY)]), work(&[]));
        for state in [FindingState::Open, rejected(WHY, Reply::No)] {
            for work in [&rejected_by, &nobody] {
                assert_eq!(standing(its(state.clone(), &leaves), work), settled());
                let wanted = its(state.clone(), &Decision::Wants);
                assert_eq!(standing(wanted, work), still_open);
            }
        }
    }

    /// If it stayed rejected, a review that no longer sees it would only agree with the
    /// writer, and it would be open for ever.
    #[test]
    fn what_the_user_wants_fixed_is_not_rejected_whatever_the_writer_says() {
        let wants = decision_note(&FindingId("f1".into()), &Decision::Wants);
        for state in [
            FindingState::Open,
            rejected(WHY, Reply::No),
            rejected(WHY, Reply::Agrees),
            rejected("It is slow", Reply::NotYet),
        ] {
            for work in [work(&[]), work(&[(ours("f1"), WHY)])] {
                let notes = vec![wants.clone(), review(vec![finding("f1", state.clone())])];
                let earlier = Findings::of(&loaded(notes), &work).earlier(&work, &sha(), vec![]);
                assert_eq!(earlier[0].state, FindingState::Open, "{state:?}");
            }
        }
    }

    /// Nobody knows any more whether the user wants it fixed.
    #[test]
    fn a_decision_that_can_not_be_read_is_asked_for_again() {
        let id = FindingId("f1".into());
        let odd = Note {
            version: 2,
            ..decision_note(&id, &Decision::Wants)
        };
        let gone = FindingState::Gone { fixed: None };
        for (state, expected) in [
            (FindingState::Open, vec![ours("f1")]),
            (rejected(WHY, Reply::No), vec![ours("f1")]),
            (rejected(WHY, Reply::Agrees), vec![ours("f1")]),
            (gone, Vec::new()),
        ] {
            for work in [work(&[]), work(&[(ours("f1"), WHY)])] {
                let notes = vec![review(vec![finding("f1", state.clone())]), odd.clone()];
                let known = standing(notes, &work);
                assert_eq!(known.disputes, expected, "{state:?}");
                assert_eq!(known.findings, Some(Vec::new()), "{state:?}");
            }
        }
        let others = vec![review(vec![finding("f2", FindingState::Open)]), odd];
        let open = Some(vec![FindingId("f2".into())]);
        assert_eq!(standing(others, &work(&[])).findings, open);
    }

    /// Somebody can mark the pull request as ready before the next review.
    #[test]
    fn a_dispute_is_known_while_the_newest_commit_has_no_review() {
        let notes = vec![review(vec![finding("f1", rejected(WHY, Reply::No))])];
        let work = work(&[(ours("f1"), WHY)]);
        let known = Findings::of(&loaded(notes), &work).standing(&Sha("b2".into()));
        let expected = Standing {
            findings: None,
            ..disputed(ours("f1"))
        };
        assert_eq!(known, expected);
    }

    /// Once the pull request is ready, no other review comes, and only this tells the user.
    #[test]
    fn what_was_rejected_is_named_without_a_review_too() {
        let odd = Note {
            version: 2,
            ..review(Vec::new())
        };
        let points = [ours("f1"), comment("r1")];
        let work = work(&[(ours("f1"), WHY), (comment("r1"), WHY)]);
        let expected = Standing {
            unjudged: points.to_vec(),
            ..Standing::default()
        };
        assert_eq!(standing(vec![odd.clone()], &work), expected);
        // What the user has left is settled.
        let leaves = decision_note(&FindingId("f1".into()), &Decision::Rejects(said("Later")));
        let left = standing(vec![odd, leaves], &work);
        assert_eq!(left.unjudged, points[1..]);
    }

    /// Nobody can judge it, and the writer must not settle it alone.
    #[test]
    fn a_rejected_finding_that_got_lost_is_for_the_user() {
        let work = work(&[(ours("f1"), WHY)]);
        assert_eq!(
            standing(vec![review(Vec::new())], &work),
            disputed(ours("f1"))
        );
        let known = Findings::of(&loaded(vec![review(Vec::new())]), &work);
        let wants = known.decided(&work, &ours("f1"), &Decision::Wants);
        assert_eq!(wants, Err(NO_WORDS_LEFT.into()));
        let (id, leaves) = (FindingId("f1".into()), Decision::Rejects(said("Later")));
        assert_eq!(known.decided(&work, &ours("f1"), &leaves), Ok(id.clone()));

        let notes = vec![review(Vec::new()), decision_note(&id, &leaves)];
        assert_eq!(standing(notes, &work), settled());
    }

    #[test]
    fn a_rejected_comment_needs_the_reviewer_too() {
        let work = work(&[(comment("r1"), WHY)]);
        let notes = loaded(vec![review(Vec::new())]);
        let known = Findings::of(&notes, &work);
        assert_eq!(known.unseen(), [RemarkId("r1".into())]);
        assert!(known.standing(&sha()).wants_review);
        let words = Comment {
            id: RemarkId("r1".into()),
            place: None,
            words: said("Round it"),
        };

        let earlier = known.earlier(&work, &sha(), vec![words]);

        let [asked] = &earlier[..] else {
            panic!("one comment");
        };
        assert_eq!(asked.state, rejected(WHY, Reply::NotYet));
        assert_eq!(asked.words, said("Round it"));
        // The reviewer has answered.
        for (reply, expected) in [
            (Reply::No, disputed(comment("r1"))),
            (Reply::Agrees, settled()),
        ] {
            let answered = AiFinding {
                state: rejected(WHY, reply),
                ..asked.clone()
            };
            let notes = vec![review(vec![answered.clone()])];
            assert_eq!(standing(notes.clone(), &work), expected, "{reply:?}");
            assert_eq!(Findings::of(&loaded(notes), &work).unseen(), []);

            // The user wants it fixed. As long as the writer still says no, it is asked again.
            let wants = decision_note(&asked.id, &Decision::Wants);
            let notes = vec![review(vec![answered]), wants];
            assert_eq!(standing(notes.clone(), &work), disputed(comment("r1")));
            // Then GitHub says whether it is open.
            assert_eq!(standing(notes, &self::work(&[])), settled());
        }
    }

    /// It would be reviewed again and again.
    #[test]
    fn a_comment_that_was_rejected_without_words_is_for_the_user() {
        let work = work(&[(comment("r1"), "...")]);
        let notes = vec![review(Vec::new())];
        assert_eq!(standing(notes, &work), disputed(comment("r1")));
    }

    #[test]
    fn important_findings_that_were_left_out_need_another_review() {
        let mut note = review(Vec::new());
        note.json["left_out"]["high"] = json!(1);
        assert!(standing(vec![note], &work(&[])).wants_review);
    }
}

//! What reviews have found in a work, as it is kept, and what became of it since.
//!
//! The newest review is one note, with all that is known from the ones before. Only a
//! review writes it. What the user decides about a finding is a note of its own, so that
//! none of the two can take back what the other has saved. What the writer has rejected
//! is in the work itself.
//!
//! A comment of another AI that the writer has rejected is treated like a finding: our
//! reviewer has to agree, or the user decides. One that the writer calls fixed goes to our
//! reviewer too. Its answer is kept, but as long as nobody has rejected the comment, GitHub
//! says whether it is open.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::domain::review::{
    About, AiFinding, Decision, FindingState, Place, Reply, ReviewAnswer, Said, Weight,
};
use crate::domain::work::{
    Answer, FindingId, FixAnswers, Hold, Need, Open, Rejection, Settled, Work, settle_findings,
};
use crate::domain::{RemarkId, Sha};
use crate::store::{Loaded, Note};

/// The ID of a finding is a hash, so none is called like these two.
const REVIEW: &str = "review";
const FIXED: &str = "fixed";
const VERSION: u32 = 1;
/// Before the ID of a comment that is treated like a finding.
const COMMENT: &str = "comment/";

const NOT_KNOWN: &str =
    "Nobody has asked about this, so nothing was changed. Look at the work again.";
const NO_WORDS_LEFT: &str = "The words of this finding can't be read any more, so no agent can fix \
     it. Leave it for a reason, or take the work over. Nothing was changed.";

/// Instead of the words of a comment. It is saved with the finding, and that a comment has no
/// words is known by it, so it has to stay the same.
const NOT_THERE: &str = "Nobody could read this comment: it is deleted, or GitHub doesn't show it.";

const IS_ANSWERED: &str = "This is decided already, so nothing was changed. If you want to \
     change it, decide the other points first.";
const IS_GONE: &str = "The reviewer doesn't see this any more, so nothing was changed. If it is \
     still wrong, write what, and send the work back.";

/// A comment on the pull request that another AI wrote and the writer has said something
/// about.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Comment {
    pub id: RemarkId,
    pub place: Option<Place>,
    /// `None` if nobody could read them.
    pub words: Option<Said>,
}

/// What the writer says about the points that the work doesn't keep by itself. That is only
/// a claim until the next review.
#[derive(Serialize, Deserialize)]
struct Claims {
    /// The commit that was pushed when it was told of them. In that one, they aren't fixed.
    at: Sha,
    points: Vec<Open>,
    /// The findings that it calls wrong and that nobody would start an agent for. The work
    /// doesn't know them, since they must not ask for a review or for the user. Their reasons
    /// go to the next reviewer with the rest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rejected: Vec<Rejection>,
}

/// What is known about a work, with all that was said since its newest review.
pub(super) struct Findings {
    /// `None` if there is none, or if nobody can read it.
    review: Option<ReviewAnswer>,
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
    /// Comments that the user wants to be fixed.
    wanted: Vec<RemarkId>,
    /// What the user leaves as it is.
    left: Vec<FindingId>,
    /// `None` if there are none, or if nobody can read them. Then the next reviewer hears that
    /// the findings are open, and looks at them all the same.
    claims: Option<Claims>,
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
            lost: Vec::new(),
            unread: Vec::new(),
            answered: Vec::new(),
            unseen: Vec::new(),
            wanted: Vec::new(),
            left: Vec::new(),
            claims: None,
            is_complete: notes.problems.is_empty(),
        };
        let mut decisions: Vec<(&str, Decision)> = Vec::new();
        for note in &notes.items {
            let json = (note.version == VERSION).then(|| note.json.clone());
            let json = json.unwrap_or_default();
            if note.id == REVIEW {
                found.review = serde_json::from_value(json).ok();
                found.is_complete &= found.review.is_some();
            } else if note.id == FIXED {
                found.claims = serde_json::from_value(json).ok();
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
        let left = decisions.iter().filter(|(_, it)| *it != Decision::Wants);
        found.left = left.map(|(id, _)| FindingId((*id).into())).collect();
        let wanted = decisions.iter().filter(|(_, it)| *it == Decision::Wants);
        let wanted = wanted.map(|(id, _)| point_of(&FindingId((*id).into())));
        found.wanted = wanted
            .filter_map(|point| match point {
                Open::Remark(remark) => Some(remark),
                _ => None,
            })
            .collect();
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

    /// The comments whose words a review of `head` needs.
    pub fn for_review(&self, work: &Work, head: &Sha) -> Vec<RemarkId> {
        let unseen = self.unseen.iter().cloned();
        unseen.chain(self.called_fixed(work, head)).collect()
    }

    /// The comments that the writer calls fixed since the newest review. What the user has
    /// left meanwhile is settled, and what was rejected is a question of its own.
    fn called_fixed(&self, work: &Work, head: &Sha) -> Vec<RemarkId> {
        let is_newer = |claims: &&Claims| {
            let review = self.review.as_ref();
            // In the commit that it was told about, nothing is fixed.
            claims.at != *head && review.is_none_or(|review| review.commit == claims.at)
        };
        let claims = self.claims.iter().filter(is_newer);
        let points = claims.flat_map(|claims| &claims.points);
        let is_open = |point: &&Open| {
            let is_left = id_of(point).is_some_and(|id| self.left.contains(&id));
            !is_left && !work.rejected.iter().any(|old| old.point == **point)
        };
        let remarks = points.filter(is_open).filter_map(|point| match point {
            Open::Remark(remark) => Some(remark.clone()),
            _ => None,
        });
        remarks.collect()
    }

    /// The newest review, with what was decided and rejected since.
    pub fn review(&self) -> Option<&ReviewAnswer> {
        self.review.as_ref()
    }

    pub fn wanted(&self) -> &[RemarkId] {
        &self.wanted
    }

    /// What to keep once the writer has given these `answers` about the points that it was
    /// `asked` about. `None` if that says nothing new.
    pub fn claims_note(&self, head: &Sha, asked: &[Open], answers: &[Answer]) -> Option<Note> {
        let mut claims = Claims {
            at: head.clone(),
            points: Vec::new(),
            rejected: Vec::new(),
        };
        if let Some(old) = self.claims.as_ref().filter(|old| old.at == *head) {
            // The newest word counts, also if it is none.
            let is_kept = |point: &Open| !asked.contains(point);
            let points = old.points.iter().filter(|point| is_kept(point));
            claims.points.extend(points.cloned());
            let rejected = old.rejected.iter().filter(|old| is_kept(&old.point));
            claims.rejected.extend(rejected.cloned());
        }
        for Answer { point, how } in answers {
            let point = point.clone();
            match how {
                Settled::Fixed => claims.points.push(point),
                Settled::Rejected(reason) if self.is_small(&point) => {
                    let reason = reason.clone();
                    claims.rejected.push(Rejection { point, reason });
                }
                Settled::Rejected(_) => {}
            }
        }
        let is_empty = claims.points.is_empty() && claims.rejected.is_empty();
        let is_new = !asked.is_empty() && (self.claims.is_some() || !is_empty);
        is_new.then(|| note(FIXED, json!(claims)))
    }

    /// Whether it is a finding that the work itself doesn't ask anybody about.
    fn is_small(&self, point: &Open) -> bool {
        let mut known = self.review.iter().flat_map(|review| &review.findings);
        known.any(|one| point_of(&one.id) == *point && !one.starts_round())
    }

    /// The findings of the newest review, for a review of `head`.
    fn with_claims(&self, head: &Sha) -> Vec<AiFinding> {
        let Some(review) = &self.review else {
            return Vec::new();
        };
        let claims = self.claims.iter().filter(|it| it.at == review.commit);
        let answers = claims.flat_map(|claims| {
            let fixed = claims.points.iter().map(|point| Answer {
                point: point.clone(),
                how: Settled::Fixed,
            });
            let rejected = claims.rejected.iter().map(|one| Answer {
                point: one.point.clone(),
                how: Settled::Rejected(one.reason.clone()),
            });
            fixed.chain(rejected)
        });
        let answers = FixAnswers {
            answers: answers.collect(),
            against_user: Vec::new(),
        };
        settle_findings(&review.findings, &answers, Some(head))
    }

    /// All that the next review has to say something about.
    pub fn earlier(&self, work: &Work, head: &Sha, comments: Vec<Comment>) -> Vec<AiFinding> {
        let known = self.with_claims(head).into_iter();
        let fixed = self.called_fixed(work, head);
        // The user can have left one of them since its words were read.
        let new = comments.into_iter().filter_map(|comment| {
            let point = Open::Remark(comment.id.clone());
            let state = if self.unseen.contains(&comment.id) {
                let rejection = work.rejected.iter().find(|old| old.point == point)?;
                FindingState::Rejected {
                    reason: Said::of(&rejection.reason)?,
                    reply: Reply::NotYet,
                }
            } else if fixed.contains(&comment.id) {
                FindingState::Fixed(head.clone())
            } else {
                return None;
            };
            let is_wanted = self.wanted.contains(&comment.id);
            Some(AiFinding {
                id: id_of(&point)?,
                about: About::Code,
                criterion: None,
                place: comment.place,
                words: comment.words.or_else(|| Said::of(NOT_THERE))?,
                weight: Weight::High,
                state,
                decision: is_wanted.then_some(Decision::Wants),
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
    let has_no_words = finding.words.as_str() == NOT_THERE;
    match (&finding.state, reason) {
        // Whatever a reviewer has said about it, it didn't know what it is about. So the
        // user decides.
        (_, Some(_)) if is_wanted && has_no_words => FindingState::Open,
        (_, Some(reason)) if has_no_words => {
            let reply = Reply::No;
            FindingState::Rejected { reason, reply }
        }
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

pub(super) fn review_note(review: &ReviewAnswer) -> Note {
    note(REVIEW, json!(review))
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
    use crate::domain::review::LeftOut;
    use crate::domain::work::WorkId;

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
        review_note(&ReviewAnswer {
            commit: sha(),
            criteria: Vec::new(),
            description: None,
            findings,
            checked: vec![said("The form")],
            left_out: LeftOut::default(),
        })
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
        assert_eq!(known.for_review(&work, &sha()), [RemarkId("r1".into())]);
        assert!(known.standing(&sha()).wants_review);
        let words = Comment {
            id: RemarkId("r1".into()),
            place: None,
            words: Some(said("Round it")),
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
            let known = Findings::of(&loaded(notes), &work);
            assert_eq!(known.for_review(&work, &sha()), []);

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

    /// Its words are read before the story, which can take minutes.
    #[test]
    fn a_comment_that_the_user_has_left_meanwhile_is_no_question_to_the_reviewer() {
        let work = work(&[(comment("r1"), WHY)]);
        let words = Comment {
            id: RemarkId("r1".into()),
            place: None,
            words: Some(said("Round it")),
        };
        let leaves = Decision::Rejects(said("Later"));
        let id = id_of(&comment("r1")).expect("an ID");
        let notes = vec![review(Vec::new()), decision_note(&id, &leaves)];
        let known = Findings::of(&loaded(notes), &work);
        assert_eq!(known.earlier(&work, &sha(), vec![words]), []);
        assert_eq!(known.wanted(), [], "that is the other answer");
    }

    fn fixed(notes: Vec<Note>, at: &str, asked: &[&str], fixed: &[&str]) -> Option<Note> {
        let asked: Vec<Open> = asked.iter().map(|id| ours(id)).collect();
        let fixed = fixed.iter().map(|id| Answer {
            point: ours(id),
            how: Settled::Fixed,
        });
        let known = Findings::of(&loaded(notes), &work(&[]));
        known.claims_note(&Sha(at.into()), &asked, &fixed.collect::<Vec<_>>())
    }

    /// The claims that the reviewer of a later commit hears of.
    fn claimed(notes: Vec<Note>, head: &str) -> Vec<String> {
        let work = work(&[]);
        let known = Findings::of(&loaded(notes), &work);
        assert!(known.is_complete);
        let earlier = known.earlier(&work, &Sha(head.into()), vec![]);
        let claimed = earlier
            .into_iter()
            .filter(|one| one.state == FindingState::Fixed(Sha(head.into())));
        claimed.map(|one| one.id.0).collect()
    }

    fn two() -> Note {
        let open = |id| finding(id, FindingState::Open);
        review(vec![open("f1"), open("f2")])
    }

    #[test]
    fn a_claim_counts_only_for_the_next_commit() {
        let note = fixed(vec![two()], "a1", &["f1", "f2"], &["f1"]).expect("a claim");
        assert_eq!(claimed(vec![two(), note.clone()], "b2"), ["f1"]);
        // Nothing was changed.
        assert_eq!(
            claimed(vec![two(), note.clone()], "a1"),
            Vec::<String>::new()
        );
        // It was about an older review, and the newest one still sees the finding.
        let old = fixed(vec![two()], "z9", &["f1"], &["f1"]).expect("a claim");
        assert_eq!(claimed(vec![two(), old], "b2"), Vec::<String>::new());
        // It is no word of the user.
        let known = Findings::of(&loaded(vec![two(), note]), &work(&[]));
        assert_eq!(known.standing(&sha()).disputes, []);
    }

    /// An agent can be asked twice before anything is pushed.
    #[test]
    fn the_newest_word_of_the_writer_counts() {
        let first = fixed(vec![two()], "a1", &["f1", "f2"], &["f1", "f2"]).expect("a claim");
        let second = fixed(vec![two(), first.clone()], "a1", &["f1"], &[]).expect("a claim");
        assert_eq!(claimed(vec![two(), second.clone()], "b2"), ["f2"]);
        // It was only asked to repair the tests.
        assert_eq!(fixed(vec![two(), first.clone()], "a1", &[], &[]), None);
        assert_eq!(fixed(vec![two()], "a1", &["f1"], &[]), None);
        // After the next push, all of it is about older files.
        let later = fixed(vec![two(), first], "b2", &["f2"], &["f2"]).expect("a claim");
        assert_eq!(later.json, json!({ "at": "b2", "points": [ours("f2")] }));
    }

    fn answer(point: Open, how: Settled) -> Answer {
        Answer { point, how }
    }

    fn words_of(id: &str) -> Comment {
        Comment {
            id: RemarkId(id.into()),
            place: None,
            words: Some(said("Round it")),
        }
    }

    #[test]
    fn a_comment_that_is_called_fixed_goes_to_the_next_review_once() {
        let nobody = work(&[]);
        let known = Findings::of(&loaded(vec![two()]), &nobody);
        let answers = [answer(comment("r1"), Settled::Fixed)];
        let claim = known.claims_note(&sha(), &[comment("r1")], &answers);
        let claim = claim.expect("a claim");
        let asked = |notes: Vec<Note>, work: &Work, head: &str| {
            let (known, head) = (Findings::of(&loaded(notes), work), Sha(head.into()));
            let earlier = known.earlier(work, &head, vec![words_of("r1")]);
            let earlier = earlier.into_iter().skip(2);
            let states = earlier.map(|one| (one.state, one.decision));
            (known.for_review(work, &head), states.collect::<Vec<_>>())
        };
        let nothing = (Vec::new(), Vec::new());
        let fixed = FindingState::Fixed(Sha("b2".into()));
        let r1 = || vec![RemarkId("r1".into())];
        let notes = || vec![two(), claim.clone()];
        assert_eq!(
            asked(notes(), &nobody, "b2"),
            (r1(), vec![(fixed.clone(), None)])
        );
        // Without a review that can be read, the claim is all that is left.
        let alone = Findings::of(&loaded(vec![claim.clone()]), &nobody);
        assert_eq!(alone.for_review(&nobody, &Sha("b2".into())), r1());
        // Nothing was changed.
        assert_eq!(asked(notes(), &nobody, "a1"), nothing);
        // A newer review has seen it.
        let mut review = Findings::of(&loaded(vec![two()]), &nobody)
            .review
            .expect("one");
        review.commit = Sha("b2".into());
        let seen = vec![review_note(&review), claim.clone()];
        assert_eq!(asked(seen, &nobody, "c3"), nothing);

        let id = id_of(&comment("r1")).expect("an ID");
        let with = |decision| [notes(), vec![decision_note(&id, &decision)]].concat();
        let wants = asked(with(Decision::Wants), &nobody, "b2");
        assert_eq!(wants, (r1(), vec![(fixed, Some(Decision::Wants))]));
        let leaves = asked(with(Decision::Rejects(said("Later"))), &nobody, "b2");
        assert_eq!(leaves, nothing);
        // The writer has changed its mind, and is asked about that alone.
        let rejects = asked(notes(), &work(&[(comment("r1"), WHY)]), "b2");
        assert_eq!(rejects, (r1(), vec![(rejected(WHY, Reply::NotYet), None)]));
    }

    /// Only GitHub says whether it is open, whatever the reviewer thinks.
    #[test]
    fn the_answer_about_a_comment_that_is_called_fixed_settles_nothing() {
        for state in [FindingState::Open, FindingState::Gone { fixed: None }] {
            let id = id_of(&comment("r1")).expect("an ID");
            let answered = finding(&id.0, state);
            assert_eq!(
                standing(vec![review(vec![answered])], &work(&[])),
                settled()
            );
        }
    }

    #[test]
    fn the_reason_against_a_small_finding_asks_nobody() {
        let small = AiFinding {
            weight: Weight::Low,
            ..finding("f2", FindingState::Open)
        };
        let review = review(vec![finding("f1", FindingState::Open), small]);
        let known = |note: Option<&Note>| {
            let notes = [Some(&review), note].into_iter().flatten().cloned();
            Findings::of(&loaded(notes.collect()), &work(&[]))
        };
        let no = |id| answer(ours(id), Settled::Rejected(WHY.into()));
        let asked = [ours("f1"), ours("f2")];
        let answers = [no("f1"), no("f2")];
        let note = known(None).claims_note(&sha(), &asked, &answers);
        let note = note.expect("a reason");
        let both = known(Some(&note));
        assert_eq!(both.standing(&sha()), known(None).standing(&sha()));
        let earlier = |known: &Findings| {
            let earlier = known.earlier(&work(&[]), &Sha("b2".into()), Vec::new());
            earlier.into_iter().map(|one| one.state).collect::<Vec<_>>()
        };
        // The work itself keeps the reason against the other one.
        let expected = [FindingState::Open, rejected(WHY, Reply::NotYet)];
        assert_eq!(earlier(&both), expected);

        // The newest word counts, and what it isn't asked about stays.
        let again = both.claims_note(&sha(), &asked[1..], &[]).expect("a note");
        assert_eq!(earlier(&known(Some(&again))), vec![FindingState::Open; 2]);
        let other = both.claims_note(&sha(), &asked[..1], &[]).expect("a note");
        assert_eq!(earlier(&known(Some(&other))), expected);
        let later = both.claims_note(&Sha("b2".into()), &asked[..1], &[]);
        assert_eq!(
            later.expect("a note").json,
            json!({ "at": "b2", "points": [] })
        );
    }

    /// Nor may anything that a reviewer says about it settle it later.
    #[test]
    fn a_rejected_comment_without_words_stays_a_question_to_the_user() {
        let id = id_of(&comment("r1")).expect("an ID");
        let work = work(&[(comment("r1"), WHY)]);
        let unread = Comment {
            words: None,
            ..words_of("r1")
        };
        let known = Findings::of(&loaded(vec![review(Vec::new())]), &work);
        let asked = known.earlier(&work, &sha(), vec![unread]).remove(0);
        for state in [
            rejected(WHY, Reply::Agrees),
            rejected("Another", Reply::Agrees),
            FindingState::Gone { fixed: None },
        ] {
            let answered = AiFinding {
                state,
                ..asked.clone()
            };
            let notes = vec![review(vec![answered])];
            assert_eq!(standing(notes.clone(), &work), disputed(comment("r1")));
            let with = |decision| [notes.clone(), vec![decision_note(&id, &decision)]].concat();
            let leaves = with(Decision::Rejects(said("Later")));
            assert_eq!(standing(leaves, &work), settled());
            // The user has asked for a fix, and there is none.
            let wants = with(Decision::Wants);
            assert_eq!(standing(wants.clone(), &work), disputed(comment("r1")));
            let earlier = Findings::of(&loaded(wants), &work).earlier(&work, &sha(), Vec::new());
            assert_eq!(earlier[0].state, FindingState::Open);
        }
    }

    #[test]
    fn claims_that_nobody_can_read_are_none() {
        let odd = note(FIXED, json!("x"));
        assert_eq!(claimed(vec![two(), odd], "b2"), Vec::<String>::new());
    }

    #[test]
    fn important_findings_that_were_left_out_need_another_review() {
        let mut note = review(Vec::new());
        note.json["left_out"]["high"] = json!(1);
        assert!(standing(vec![note], &work(&[])).wants_review);
    }
}

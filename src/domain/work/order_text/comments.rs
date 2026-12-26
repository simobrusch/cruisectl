//! The comments of AIs, and the findings of our own reviewer.

use serde_json::{Value, json};

use super::{NotTold, PointFacts, Texts, is_small, needs_code};
use crate::domain::RemarkId;
use crate::domain::proof::CriterionId;
use crate::domain::review::{AiFinding, Decision, Found, ReviewAnswer};
use crate::domain::work::{FindingId, Open};

/// In characters. A longer one is hardly about one thing.
const LONGEST: usize = 4_000;
const OLD_PLACE: &str = "The lines may have changed since, so the place may be another one";

/// Which comments come first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Rank {
    Wanted,
    /// Of our own reviewer, which knows the story.
    Finding,
    Remark,
    /// A finding for which nobody would start an agent.
    Small,
}

pub(super) struct Comment {
    pub rank: Rank,
    /// Without its number.
    data: Value,
}

impl Comment {
    fn new(rank: Rank, mut data: Value) -> Self {
        match rank {
            Rank::Wanted => data["user_wants"] = true.into(),
            Rank::Small => data["small"] = true.into(),
            Rank::Finding | Rank::Remark => {}
        }
        Self { rank, data }
    }

    /// In bytes, about as it is sent.
    pub fn size(&self) -> usize {
        self.data.to_string().len()
    }

    pub fn told(&self, number: u64) -> Value {
        let mut told = self.data.clone();
        told["number"] = number.into();
        told
    }
}

pub(super) fn finding(
    id: &FindingId,
    known: &PointFacts,
    texts: &Texts,
) -> Result<Comment, NotTold> {
    let review = known.review.ok_or(NotTold::NotRead)?;
    let open = review.open_for(known.head).ok_or(NotTold::NotRead)?;
    let mut all = review.findings.iter();
    let finding = all.find(|one| one.id == *id).ok_or(NotTold::NotRead)?;
    if !open.contains(id) {
        return Err(NotTold::Settled);
    }
    if !needs_code(finding) {
        return Err(NotTold::Description);
    }
    let rank = if finding.decision == Some(Decision::Wants) {
        Rank::Wanted
    } else {
        Rank::Finding
    };
    let data = of_finding(finding, review, known, texts);
    Ok(Comment::new(rank, data))
}

/// The small findings of the newest review that a change of the files can settle.
pub(super) fn small(known: &PointFacts, texts: &Texts) -> Vec<(Open, Comment)> {
    let review = known.review.filter(|review| review.commit == *known.head);
    let findings = review.iter().flat_map(|review| &review.findings);
    let small = findings.filter(|one| is_small(one) && needs_code(one));
    let told = small.zip(review).map(|(one, review)| {
        let data = of_finding(one, review, known, texts);
        let comment = Comment::new(Rank::Small, data);
        (Open::Finding(one.id.clone()), comment)
    });
    told.collect()
}

fn of_finding(
    finding: &AiFinding,
    review: &ReviewAnswer,
    known: &PointFacts,
    texts: &Texts,
) -> Value {
    let mut data = json!({ "text": texts.line(finding.words.as_str()) });
    if let Some(more) = &finding.more {
        data["added"] = texts.line(more.as_str()).into();
    }
    if let Some(criterion) = criterion(finding, known.criteria) {
        data["criterion"] = texts.start_of_line(criterion, LONGEST).into();
    }
    if let Some(place) = &finding.place {
        add_place(&mut data, &place.path, place.line, texts);
        let note = match place.found {
            Found::Yes => None,
            Found::NoFile => Some("The pull request doesn't change such a file"),
            Found::NoLine => Some("The file has no such line"),
            Found::Unread => Some("Nobody could look whether the file has this line"),
        };
        // The newest review was unsure about it, so the place is an older one.
        let is_old = finding.seen != review.commit;
        let notes: Vec<_> = note
            .into_iter()
            .chain(is_old.then_some(OLD_PLACE))
            .collect();
        if !notes.is_empty() {
            data["note"] = notes.join(". ").into();
        }
    }
    data
}

/// The words of the criterion that isn't met because of it.
fn criterion<'a>(finding: &AiFinding, criteria: &'a [String]) -> Option<&'a str> {
    let id = finding.criterion.as_ref()?;
    let mut criteria = criteria.iter();
    let found = criteria.find(|text| CriterionId::of(text) == *id);
    found.map(String::as_str)
}

pub(super) fn remark(id: &RemarkId, known: &PointFacts, texts: &Texts) -> Result<Comment, NotTold> {
    let threads = known.talk.iter().flat_map(|talk| &talk.threads);
    let mut all = threads.flat_map(|thread| thread.remarks.iter().map(move |one| (thread, one)));
    let (thread, remark) = all.find(|(_, one)| one.id == *id).ok_or(NotTold::NotRead)?;
    if !remark.from_ai {
        return Err(NotTold::Colleague);
    }
    if remark.is_settled() {
        return Err(NotTold::Settled);
    }
    let (text, is_whole) = texts.start(&remark.text, LONGEST);
    if text.trim().is_empty() {
        return Err(NotTold::NotRead);
    }
    let mut data = json!({ "text": text });
    if !is_whole || remark.is_cut {
        data["missing"] = "The end of the text is missing".into();
    }
    if let Some(place) = &thread.place {
        add_place(&mut data, &place.path, place.line, texts);
        if thread.is_outdated {
            data["note"] = OLD_PLACE.into();
        }
    }
    let rank = if known.wanted.contains(id) {
        Rank::Wanted
    } else {
        Rank::Remark
    };
    Ok(Comment::new(rank, data))
}

fn add_place(data: &mut Value, path: &str, line: Option<u32>, texts: &Texts) {
    data["file"] = texts.line(path).into();
    if let Some(line) = line {
        data["line"] = line.into();
    }
}

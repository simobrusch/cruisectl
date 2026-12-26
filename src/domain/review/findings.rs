//! Reads what the reviewer answered.

use serde::Deserialize;
use serde_json::{Number, Value, json};

use super::carry::{Now, Word, carry_over};
use super::places::{Files, each_with_id, from_root, line_number};
use super::{
    About, AiFinding, Asked, CriterionAnswer, Described, FindingState, LeftOut, MOST_CHECKED,
    MOST_FINDINGS, ReviewAnswer, Said, Weight, is_blank,
};
use crate::domain::proof::{Answer, CriterionId, Proposal, Target};
use crate::domain::work::FindingId;

/// In characters. No path or name of a test is so long.
const LONGEST_NAME: usize = 1_000;

/// Why an answer is no review. Ask once more, and then the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NoReview {
    #[error("the reviewer gave no answer in the form that it was asked for")]
    Form,
    #[error("the reviewer didn't say what it checked")]
    NothingChecked,
    #[error("the reviewer left out a criterion")]
    CriterionLeftOut,
    #[error("the reviewer named a criterion that the story doesn't have")]
    UnknownCriterion,
    #[error("the reviewer answered twice about the same thing")]
    AnsweredTwice,
    #[error("the reviewer named an earlier finding that doesn't exist")]
    UnknownFinding,
    #[error("the reviewer objects to something, but doesn't say what")]
    NoWords,
    #[error("the reviewer didn't compare the description of the pull request with the change")]
    DescriptionLeftOut,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAnswer {
    criteria: Vec<RawCriterion>,
    description: Option<Described>,
    findings: Vec<RawFinding>,
    earlier: Vec<RawWord>,
    checked: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCriterion {
    number: u64,
    answer: RawVerdict,
    words: Option<String>,
    proof: Option<RawProof>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RawVerdict {
    NotMet,
    Unsure,
    Met,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProof {
    kind: RawKind,
    path: Option<String>,
    line: Option<Number>,
    name: Option<String>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RawKind {
    Test,
    Change,
    Check,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFinding {
    about: About,
    criterion: Option<u64>,
    path: Option<String>,
    line: Option<Number>,
    words: String,
    weight: Weight,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWord {
    number: u64,
    now: Now,
    line: Option<Number>,
    words: Option<String>,
}

/// The form of the answer, as a JSON Schema. What the parts mean, the order to
/// the reviewer has to say.
///
/// - `criteria`: one for each criterion, by its number.
/// - `description`: `null` only if the reviewer didn't get it.
/// - `findings`: only new ones. `criterion` is the number of the one that isn't
///   met because of it.
/// - `earlier`: one for each finding that it was told about, by its number.
/// - `checked`: what it has looked at, also if it found nothing.
pub fn shape() -> Value {
    let text = json!({ "type": "string" });
    let maybe_text = json!({ "type": ["string", "null"] });
    let number = json!({ "type": "integer" });
    let maybe_number = json!({ "type": ["integer", "null"] });
    let one_of = |words: &[&str]| json!({ "type": "string", "enum": words });
    let list = |item: Value| json!({ "type": "array", "items": item });

    let mut proof = object(&json!({
        "kind": one_of(&["test", "change", "check"]),
        "path": maybe_text,
        "line": maybe_number,
        "name": maybe_text,
    }));
    proof["type"] = json!(["object", "null"]);
    let criterion = object(&json!({
        "number": number,
        "answer": one_of(&["met", "not_met", "unsure"]),
        "words": maybe_text,
        "proof": proof,
    }));
    let finding = object(&json!({
        "about": one_of(&["code", "not_done", "not_described"]),
        "criterion": maybe_number,
        "path": maybe_text,
        "line": maybe_number,
        "words": text,
        "weight": one_of(&["high", "low"]),
    }));
    let earlier = object(&json!({
        "number": number,
        "now": one_of(&["still_there", "gone", "unsure"]),
        "line": maybe_number,
        "words": maybe_text,
    }));
    object(&json!({
        "criteria": list(criterion),
        "description": {
            "type": ["string", "null"],
            "enum": ["fits", "differs", "unsure", null],
        },
        "findings": list(finding),
        "earlier": list(earlier),
        "checked": list(text),
    }))
}

/// One that has all of these parts and nothing else.
fn object(parts: &Value) -> Value {
    let names = parts.as_object().into_iter().flat_map(|parts| parts.keys());
    json!({
        "type": "object",
        "properties": parts,
        "required": names.collect::<Vec<_>>(),
        "additionalProperties": false,
    })
}

/// What the answer says, together with what was known before.
///
/// A finding counts more than the parts that contradict it: than a criterion that
/// is met, a description that fits, or an earlier finding that is gone.
pub fn read_review(answer: &Value, asked: &Asked) -> Result<ReviewAnswer, NoReview> {
    if !has_objects(answer) {
        return Err(NoReview::Form);
    }
    let raw = RawAnswer::deserialize(answer).map_err(|_| NoReview::Form)?;
    let checked: Vec<Said> = raw.checked.iter().filter_map(|it| Said::of(it)).collect();
    if checked.is_empty() {
        return Err(NoReview::NothingChecked);
    }
    if asked.has_description && raw.description.is_none() {
        return Err(NoReview::DescriptionLeftOut);
    }
    let ids: Vec<CriterionId> = asked
        .criteria
        .iter()
        .map(|it| CriterionId::of(it))
        .collect();
    let mut criteria = criteria(&raw.criteria, &ids, asked)?;
    let words = words(&raw.earlier, asked.earlier.len())?;
    let not_met: Vec<CriterionId> = (criteria.iter())
        .filter(|it| it.is(Answer::NotMet))
        .map(|it| it.proposal.criterion.clone())
        .collect();
    let is_not_met = |it: &AiFinding| it.criterion.as_ref().is_some_and(|id| not_met.contains(id));
    // What isn't met is never a small thing.
    let with_weight = |finding: AiFinding| AiFinding {
        weight: if is_not_met(&finding) {
            Weight::High
        } else {
            finding.weight
        },
        ..finding
    };
    let earlier: Vec<AiFinding> = asked.earlier.iter().cloned().map(with_weight).collect();

    let mut files = Files::of(asked.changes);
    let mut new = Vec::new();
    for raw in &raw.findings {
        let (finding, text) = finding(raw, &ids, asked, &mut files)?;
        new.push((with_weight(finding), text));
    }
    // An old rejection that the reviewer doesn't mention can be about something else.
    let explains = |(old, word): &(&AiFinding, &Word)| {
        let after = || AiFinding {
            state: old.state.after(word.now),
            ..(*old).clone()
        };
        word.now == Now::StillThere || after().stands()
    };
    let explained = earlier.iter().zip(&words).filter(explains);
    let explained: Vec<&AiFinding> = explained.map(|(old, _)| old).collect();
    let is_told = |is_it: &dyn Fn(&AiFinding) -> bool| {
        new.iter().any(|(it, _)| is_it(it)) || explained.iter().any(|it| is_it(it))
    };
    let told = raw.description.filter(|_| asked.has_description);
    if told == Some(Described::Differs) && !is_told(&AiFinding::is_about_description) {
        return Err(NoReview::NoWords);
    }
    let mut unexplained = Vec::new();
    for one in criteria.iter().filter(|it| it.is(Answer::NotMet)) {
        if !is_told(&|it| one.is_against(it)) {
            let words = one.words.clone().ok_or(NoReview::NoWords)?;
            let text = words.0.clone();
            let place = place_of(one.proposal.target.as_ref(), &mut files);
            let criterion = Some(one.proposal.criterion.clone());
            let found = AiFinding {
                criterion,
                ..new_finding(About::Code, place, words, Weight::High, asked)
            };
            unexplained.push((found, text));
        }
    }
    new.extend(unexplained);

    let new = each_with_id(new, &mut files);
    let (mut findings, mut new) = carry_over(&earlier, words, new, asked.commit, &mut files);
    let differs = |it: &AiFinding| it.stands() && it.is_about_description();
    let differs = findings.iter().chain(&new).any(differs);
    let description = told.map(|told| if differs { Described::Differs } else { told });
    for one in criteria.iter_mut().filter(|it| it.is(Answer::Met)) {
        let against = |it: &&AiFinding| it.stands() && one.is_against(it);
        let words = findings.iter().chain(&new).find(against);
        one.proposal.dispute = words.map(|it| it.words.0.clone());
    }

    new.sort_by_key(|one| std::cmp::Reverse((one.weight, one.criterion.is_some())));
    let cut = new.split_off(new.len().min(MOST_FINDINGS));
    let count = |weight| cut.iter().filter(|it| it.weight == weight).count();
    let left_out = LeftOut {
        high: count(Weight::High),
        low: count(Weight::Low),
        checked: checked.len().saturating_sub(MOST_CHECKED),
    };
    findings.extend(new);

    Ok(ReviewAnswer {
        commit: asked.commit.clone(),
        criteria,
        description,
        findings,
        checked: checked.into_iter().take(MOST_CHECKED).collect(),
        left_out,
    })
}

/// Whether there is an object wherever one belongs. A list would be read as its
/// parts in their order.
fn has_objects(answer: &Value) -> bool {
    let entries = |name: &str| answer[name].as_array().into_iter().flatten();
    let is_proof = |entry: &Value| {
        let proof = entry.get("proof");
        proof.is_none_or(|proof| proof.is_object() || proof.is_null())
    };
    answer.is_object()
        && entries("criteria").all(|entry| entry.is_object() && is_proof(entry))
        && entries("findings").all(Value::is_object)
        && entries("earlier").all(Value::is_object)
}

/// The entry of a list that has this number, from 1.
fn numbered<T>(all: &[T], number: u64) -> Option<&T> {
    all.get(index(number)?)
}

fn index(number: u64) -> Option<usize> {
    usize::try_from(number).ok()?.checked_sub(1)
}

fn criteria(
    raw: &[RawCriterion],
    ids: &[CriterionId],
    asked: &Asked,
) -> Result<Vec<CriterionAnswer>, NoReview> {
    let mut all: Vec<Option<CriterionAnswer>> = vec![None; ids.len()];
    for raw in raw {
        let index = index(raw.number).filter(|index| *index < ids.len());
        let index = index.ok_or(NoReview::UnknownCriterion)?;
        fill(&mut all[index], criterion(raw, &ids[index], asked))?;
    }
    let all: Option<Vec<_>> = all.into_iter().collect();
    all.ok_or(NoReview::CriterionLeftOut)
}

/// Which one of two answers about the same thing is meant, nobody knows.
fn fill<T>(place: &mut Option<T>, answer: T) -> Result<(), NoReview> {
    match place.replace(answer) {
        Some(_) => Err(NoReview::AnsweredTwice),
        None => Ok(()),
    }
}

fn criterion(raw: &RawCriterion, id: &CriterionId, asked: &Asked) -> CriterionAnswer {
    CriterionAnswer {
        proposal: Proposal {
            criterion: id.clone(),
            commit: asked.commit.clone(),
            answer: match raw.answer {
                RawVerdict::Met => Answer::Met,
                RawVerdict::NotMet => Answer::NotMet,
                RawVerdict::Unsure => Answer::Unsure,
            },
            target: raw.proof.as_ref().and_then(target),
            dispute: None,
        },
        words: raw.words.as_deref().and_then(Said::of),
    }
}

/// `None` if a part is missing or can't be one. Cut or cleaned, it could be the
/// name of something else.
fn target(raw: &RawProof) -> Option<Target> {
    let whole = |text: &Option<String>| {
        let text = text.as_deref().filter(|text| !is_blank(text))?;
        let is_short = text.chars().nth(LONGEST_NAME).is_none();
        is_short.then(|| text.to_owned())
    };
    let path = || whole(&raw.path).map(|path| from_root(&path).to_owned());
    Some(match raw.kind {
        RawKind::Test => Target::Test {
            path: path()?,
            name: whole(&raw.name)?,
        },
        RawKind::Change => Target::Change {
            path: path()?,
            line: raw.line.as_ref().and_then(line_number)?,
        },
        RawKind::Check => Target::Check {
            name: whole(&raw.name)?,
        },
    })
}

/// Where to look for a criterion that isn't met.
fn place_of(target: Option<&Target>, files: &mut Files) -> Option<super::Place> {
    match target? {
        Target::Test { path, .. } => files.place(path, None),
        Target::Change { path, line } => files.place(path, Some(&(*line).into())),
        Target::Check { .. } => None,
    }
}

/// With all of its words.
fn finding(
    raw: &RawFinding,
    ids: &[CriterionId],
    asked: &Asked,
    files: &mut Files,
) -> Result<(AiFinding, String), NoReview> {
    let words = Said::of(&raw.words).ok_or(NoReview::NoWords)?;
    let criterion = match raw.criterion {
        Some(number) => Some(numbered(ids, number).ok_or(NoReview::UnknownCriterion)?),
        None => None,
    };
    let path = raw.path.as_deref().unwrap_or_default();
    let place = files.place(path, raw.line.as_ref());
    let found = AiFinding {
        criterion: criterion.cloned(),
        ..new_finding(raw.about, place, words, raw.weight, asked)
    };
    Ok((found, Said::whole(&raw.words)))
}

/// Without its ID.
fn new_finding(
    about: About,
    place: Option<super::Place>,
    words: Said,
    weight: Weight,
    asked: &Asked,
) -> AiFinding {
    AiFinding {
        id: FindingId(String::new()),
        about,
        criterion: None,
        place,
        words,
        weight,
        state: FindingState::Open,
        decision: None,
        seen: asked.commit.clone(),
        more: None,
    }
}

/// One word for each earlier finding.
fn words(raw: &[RawWord], count: usize) -> Result<Vec<Word>, NoReview> {
    let mut words: Vec<Option<Word>> = vec![None; count];
    for raw in raw {
        let place = index(raw.number).and_then(|index| words.get_mut(index));
        let place = place.ok_or(NoReview::UnknownFinding)?;
        let word = Word {
            now: raw.now,
            line: raw.line.clone(),
            more: raw.words.as_deref().and_then(Said::of),
        };
        fill(place, word)?;
    }
    Ok(words.into_iter().map(Option::unwrap_or_default).collect())
}

impl CriterionAnswer {
    fn is(&self, answer: Answer) -> bool {
        self.proposal.answer == answer
    }

    fn is_against(&self, finding: &AiFinding) -> bool {
        finding.criterion.as_ref() == Some(&self.proposal.criterion)
    }
}

impl AiFinding {
    fn is_about_description(&self) -> bool {
        matches!(self.about, About::NotDone | About::NotDescribed)
    }
}

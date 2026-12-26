//! The step in which the agent that wrote the code does something about the open points of
//! its pull request.

use serde_json::{Value, json};

use super::build::{self, RULES, Undo};
use super::open_points::OnGitHub;
use super::outside::{Built, Failure, NoJob, Reading};
use super::words::{CANNOT, Words, cannot, no_answer, unread};
use crate::domain::StoryDetails;
use crate::domain::work::{
    Answer, FixOrder, NO_ANSWERS, NotTold, Open, PointFacts, Settled, StepRecord, Work,
    answers_shape, fix_order, read_answers,
};

/// If nothing is open but what the user wants, or tests that fail.
const TASK: &str = "Your change is in a pull request. Go on with it now: do what `orders`, `undo` \
    and `failed_tests` in `data` ask for, as far as they are there.";

/// If nothing is open, but the folder has changes that an earlier try can have left half done.
/// Nobody can tell them from those of the user for sure, and what is taken back is gone.
const LEFT_OVER: &str = "Your change is in a pull request, and by now nothing is open there that \
    you could do something about. But this folder has changes that aren't committed, and all \
    files here are going to be. The changes can be from an earlier try that never came to its \
    end, but also from the user. Compare the folder with the newest commit. Finish what the \
    story needs. Take a change back only if you are sure that it is from such a try, for \
    example since you remember making it. Leave every other change as it is and name it in \
    `cannot`, so that the user can decide.";

/// If no agent can have made the changes. Short enough to be read as a whole in the question.
const NOT_OURS: &str = "the folder has changes that no agent made. Undo them, or take over and \
    hand it back to keep them";

/// What the writer was given. Its answer names the comments by their number.
#[derive(Clone)]
pub struct Given {
    asked: Vec<Open>,
    not_told: Vec<Open>,
}

pub(super) struct Order {
    pub text: FixOrder,
    pub given: Given,
    /// It is only about files that a try before has left half done.
    pub is_left_over: bool,
}

impl Words {
    /// What to tell the writer. `known` was read for the points that the step was told of.
    pub(super) async fn order(
        &self,
        work: &Work,
        record: &StepRecord,
        story: &StoryDetails,
        known: &OnGitHub,
    ) -> Result<Order, NoJob> {
        let told = &record.before.told;
        let findings = self.findings(work).await?;
        let head = work.pushed.as_ref().ok_or_else(|| Failure {
            why: "nobody knows which commit it is about".into(),
            again: false,
        })?;
        let order = {
            let facts = PointFacts {
                head,
                failures: &known.failures,
                logs: &known.logs,
                talk: known.talk.as_ref(),
                review: findings.review(),
                wanted: findings.wanted(),
                criteria: &story.criteria,
                hide: &|text| self.hidden.redact(text),
            };
            fix_order(&known.now(told), &facts)
        };
        let missing: Vec<Open> = order
            .not_told
            .iter()
            .map(|(point, _)| point.clone())
            .collect();
        let mut not_told = known.not_told(told, &missing);
        // The other parts of the job tell these.
        not_told.retain(|point| point.order().is_none());

        let has_orders = told.iter().any(|point| point.order().is_some());
        let has_task = !order.data.is_empty() || has_orders || work.counts.is_red;
        if !has_task {
            let tree = self.folders.tree(&work.place()).await?;
            // Only an agent that comes to its end can say that other files are finished.
            if work.files.committed.as_ref() == Some(&tree) {
                let is_about_words = |why| why == NotTold::Description;
                let words = order.not_told.into_iter();
                let words = words.filter(|(_, why)| is_about_words(*why));
                let words: Vec<Open> = words.map(|(point, _)| point).collect();
                return Err(if words.is_empty() {
                    NoJob::NothingToDo { tree, not_told }
                } else {
                    NoJob::OnlyWords {
                        tree,
                        points: words,
                    }
                });
            }
            if !self.can_be_ours(work, record).await? {
                let why = NOT_OURS.into();
                return Err(Failure { why, again: false }.into());
            }
        }
        let given = Given {
            asked: order.asked.clone(),
            not_told,
        };
        Ok(Order {
            text: order,
            given,
            is_left_over: !has_task,
        })
    }

    /// Whether an agent can have made the changes in the folder since the last push.
    async fn can_be_ours(&self, work: &Work, record: &StepRecord) -> Result<bool, Failure> {
        // Somebody looks at the folder between two steps, so these came after the last agent.
        if !work.files.is_uncommitted() {
            return Ok(false);
        }
        let steps = self.book.steps(work.id).await;
        let steps = steps.map_err(|error| unread(&error))?;
        Ok(build::has_begun(&steps.items, record.id))
    }

    /// What the writer says about the comments.
    pub(super) async fn read_fix(
        &self,
        work: &Work,
        given: Option<&Given>,
        answer: &Value,
    ) -> Reading {
        let Some(given) = given else {
            return no_answer("nobody knows what the agent was asked");
        };
        if let Some(why) = cannot(answer) {
            return Reading::GaveUp(why);
        }
        if answer.get("cannot").is_none() {
            return no_answer("the agent gave no answer");
        }
        let mut built = Built {
            not_told: given.not_told.clone(),
            ..Built::default()
        };
        if given.asked.is_empty() {
            return Reading::Built(built);
        }
        // The user can have decided something while the agent was busy.
        let known = match self.findings(work).await {
            Ok(known) => known,
            Err(failure) => return Reading::Failed(failure),
        };
        let findings = known.review().map(|review| review.findings.as_slice());
        let read = match read_answers(answer, &given.asked, findings.unwrap_or_default()) {
            Ok(read) => read,
            Err(why) => return no_answer(&why.to_string()),
        };
        built.answers = read.answers;
        let head = work.pushed.as_ref();
        let note = head.and_then(|head| known.claims_note(head, &given.asked, &built.answers));
        built.notes.extend(note);
        // They stay open, but the user can read why.
        let against = read.against_user.into_iter().map(|one| Answer {
            point: one.point,
            how: Settled::Rejected(one.reason),
        });
        built.answers.extend(against);
        Reading::Built(built)
    }
}

pub(super) fn task(order: &Order, undo: &Undo) -> String {
    let undo = undo.words();
    let task = if order.is_left_over {
        format!("{LEFT_OVER}\n\n{NO_ANSWERS}")
    } else if order.text.task.is_empty() {
        format!("{TASK}\n\n{NO_ANSWERS}")
    } else {
        order.text.task.clone()
    };
    format!("{task}\n\n{RULES}\n\n{CANNOT}{undo}")
}

pub(super) fn shape() -> Value {
    json!({
        "type": "object",
        "properties": {
            "answers": answers_shape(),
            "cannot": { "type": ["string", "null"] },
        },
        "required": ["answers", "cannot"],
        "additionalProperties": false,
    })
}

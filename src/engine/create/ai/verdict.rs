//! Whether a story that an AI wrote may go to Jira without another look.

use jiff::Timestamp;
use uuid::Uuid;

use super::compare::{Beside, Compared};
use super::notes::Writing;
use super::write::Plan;
use crate::domain::FormKind;
use crate::engine::state::State;
use crate::story_draft::Draft;

/// Why the user has to see it first.
pub(super) struct Reason {
    pub why: String,
    /// The same for the log, which never has a word from a note or a story.
    pub kind: &'static str,
    /// Whether the user has to agree before it goes to Jira all the same.
    pub is_doubt: bool,
}

impl Reason {
    pub fn new(kind: &'static str, why: impl Into<String>) -> Self {
        Self {
            why: why.into(),
            kind,
            is_doubt: false,
        }
    }

    fn doubt(kind: &'static str, why: String) -> Self {
        Self {
            is_doubt: true,
            ..Self::new(kind, why)
        }
    }
}

/// What is known about a finished story.
pub(super) struct Verdict {
    pub reason: Option<Reason>,
    /// The name of a story that is a little like it.
    pub close: Option<String>,
}

impl State {
    /// `replaced` are the drafts that this one takes the place of.
    pub(super) fn verdict(
        &mut self,
        plan: &Plan,
        writing: &Writing,
        draft: &Draft,
        compared: Compared,
        now: Option<Timestamp>,
        replaced: &[Uuid],
    ) -> Verdict {
        let others = self.others(draft.id, &plan.account);
        let Beside { same, close } = compared.up_to(&draft.title, &others);
        let reason = plan.form.refusal();
        let reason = reason.map(|why| Reason::new("a field can't be filled in here", why));
        let reason = reason.or_else(|| no_epic(plan, writing));
        let reason = reason.or_else(|| wants(plan, draft));
        let reason = reason.or_else(|| misfit(draft));
        let reason = reason.or_else(|| {
            // The AI can give two titles to the same note.
            let without = [replaced, &self.written_after(draft.id)].concat();
            let why = self.same_note(draft, now, &without)?;
            Some(Reason::doubt("the same note was used before", why))
        });
        let reason = reason.or_else(|| {
            let name = same?.name();
            let why = format!("There is a very similar story: {name}.");
            Some(Reason::doubt("a similar story exists", why))
        });
        let reason = reason.or_else(|| self.not_compared().filter(|_| plan.creates));
        let is_direct = plan.creates && reason.is_none();
        let objection = is_direct.then(|| self.objection(draft, &plan.account));
        let objection = objection.flatten();
        let objection = objection.map(|why| Reason::new("it can't be sent now", why));
        Verdict {
            reason: reason.or(objection),
            close: close.map(|other| other.name()),
        }
    }

    /// Whether a story like this one could exist without our knowledge.
    fn not_compared(&self) -> Option<Reason> {
        let lists = capital(&self.unread_lists()?);
        let why = format!("{lists}, so a story like this one may exist already.");
        Some(Reason::new("a list of the board couldn't be read", why))
    }
}

pub(super) fn capital(text: &str) -> String {
    let mut signs = text.chars();
    let first = signs.next().map(char::to_uppercase);
    first.into_iter().flatten().chain(signs).collect()
}

/// Whether the user wants an epic that Jira wouldn't take.
fn no_epic(plan: &Plan, writing: &Writing) -> Option<Reason> {
    let mut fields = plan.form.fields.iter();
    let is_lost = writing.has_epic && !fields.any(|field| field.kind == FormKind::Parent);
    let why = format!("Jira takes no epic for a {} here.", plan.form.kind);
    is_lost.then(|| Reason::new("Jira takes no epic here", why))
}

fn wants(plan: &Plan, draft: &Draft) -> Option<Reason> {
    let missing = plan.form.missing(&draft.fields).join(", ");
    let kind = &draft.kind;
    let why = format!("Jira wants {missing} for a {kind}. Fill it in.");
    (!missing.is_empty()).then(|| Reason::new("a field is missing", why))
}

/// Whether the text isn't what the template asks for.
fn misfit(draft: &Draft) -> Option<Reason> {
    let reason = |why| Some(Reason::new("it doesn't fit the template", why));
    let missing = draft.missing_sections().join(", ");
    if !missing.is_empty() {
        return reason(format!(
            "The AI left out a part of the template: {missing}."
        ));
    }
    let empty = draft.empty_sections().join(", ");
    if !empty.is_empty() {
        return reason(format!(
            "The AI left a part of the template empty: {empty}."
        ));
    }
    let problem = draft.problems().into_iter().next()?;
    reason(format!("Line {}: {}", problem.line, problem.message))
}

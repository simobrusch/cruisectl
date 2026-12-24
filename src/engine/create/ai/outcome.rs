//! What the user hears when an AI is done.

use uuid::Uuid;

use crate::domain::{AiResult, AiStory, StoryAnswer, StoryKey, in_line};
use crate::engine::text::one_line;

/// What became of one note.
pub(super) enum Outcome {
    /// Jira has the story, and perhaps something is missing there.
    Made {
        id: Uuid,
        key: StoryKey,
        lacks: Option<String>,
        /// A story that is a little like it.
        close: Option<String>,
    },
    /// It is a draft, as the user wanted.
    Draft,
    /// It is a draft, and this is why.
    Waits(String),
    /// Nobody knows yet whether Jira has it.
    Unclear(String),
    /// There is no draft, and this is why.
    Nothing(String),
}

/// `remarks` say what is wrong with the template.
/// `unsaved` are the notes that only the window has.
pub(super) fn answer(
    program: &str,
    outcomes: Vec<Outcome>,
    remarks: &[String],
    unsaved: Vec<Uuid>,
) -> StoryAnswer {
    let is_single = outcomes.len() == 1;
    let waiting = reasons(&outcomes);
    let (mut made, mut drafts, mut others) = (Vec::new(), 0, Vec::new());
    let mut is_ok = true;
    for outcome in outcomes {
        match outcome {
            Outcome::Made {
                id,
                key,
                lacks,
                close,
            } => {
                let close = close.map(|close| {
                    let it = if is_single { "it" } else { &key.0 };
                    format!("Close to {it}: {close}.")
                });
                made.push(AiStory { id, key });
                is_ok &= lacks.is_none();
                others.extend(close.into_iter().chain(lacks));
            }
            Outcome::Draft => drafts += 1,
            Outcome::Waits(_) => is_ok = false,
            Outcome::Unclear(why) | Outcome::Nothing(why) => {
                others.push(why);
                is_ok = false;
            }
        }
    }
    let keys: Vec<_> = made.iter().map(|story| story.key.0.as_str()).collect();
    let created = format!("Created {}, written by {program}.", keys.join(", "));
    let created = (!keys.is_empty()).then_some(created);
    let kept = match drafts {
        0 => None,
        1 => Some("The story is written. It's a draft in :backlog.".to_string()),
        _ => Some(format!(
            "{drafts} stories are written. They are drafts in :backlog."
        )),
    };
    let texts = created.into_iter().chain(kept).chain(others);
    let texts = texts.chain(waiting);
    let texts: Vec<String> = texts.chain(remarks.iter().cloned()).collect();
    let text = one_line(&texts.join(" "));
    StoryAnswer::AiEnded(AiResult {
        made,
        text,
        is_ok,
        unsaved,
    })
}

/// Each reason once, with the number of the stories that wait because of it.
fn reasons(outcomes: &[Outcome]) -> Vec<String> {
    let mut found: Vec<(&str, usize)> = Vec::new();
    for outcome in outcomes {
        let Outcome::Waits(why) = outcome else {
            continue;
        };
        match found.iter_mut().find(|(known, _)| known == why) {
            Some((_, count)) => *count += 1,
            None => found.push((why, 1)),
        }
    }
    let is_all = matches!(found[..], [(_, count)] if count == outcomes.len());
    let text = |(why, count): (&str, usize)| {
        let why = in_line(why);
        match (is_all, count) {
            (true, 1) => format!("Not created. {why} It's a draft in :backlog."),
            (true, count) => format!("Not created. {why} They are {count} drafts in :backlog."),
            (false, 1) => format!("One is a draft in :backlog: {why}"),
            (false, count) => format!("{count} are drafts in :backlog: {why}"),
        }
    };
    found.into_iter().map(text).collect()
}

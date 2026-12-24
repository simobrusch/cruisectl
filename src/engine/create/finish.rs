//! Gives a new story what Jira doesn't take with it, and ends its draft.

use std::time::Duration;

use tokio::time::sleep;
use uuid::Uuid;

use super::super::sync::Round;
use super::super::text::one_line;
use super::desk::{LAG, on_disk};
use super::known::unsaved;
use super::{Account, Engine};
use crate::domain::{Created, IssueId, StoryAnswer, StoryKey};
use crate::ports::{Moving, PortError, SprintMove};
use crate::story_draft::{Draft, Finished, Removal};

/// Boards and lists need a moment until they know a new story.
const PAUSES: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(6),
];

impl Engine {
    /// Gives the story what Jira doesn't take with it. `is_found` means that this
    /// may have happened already. The draft goes last: as long as it's there, a
    /// crash loses nothing.
    pub(super) async fn finish_story(
        &self,
        account: &Account,
        draft: &Draft,
        mark: Uuid,
        created: Created,
        is_found: bool,
    ) -> StoryAnswer {
        let Created {
            id,
            key,
            left_out,
            has_estimate,
        } = created;
        self.lock().recent.note([id.clone()]);
        let mut lacks = Vec::new();
        if !left_out.is_empty() {
            let names = names_of(draft, &left_out);
            lacks.push(format!(
                "{} has no {names}, so that stayed behind.",
                draft.kind
            ));
        }
        // Only for a found story, somebody may know better by now.
        let there = if is_found && self.check_jira().await == Round::Worked {
            let state = self.lock();
            let story = state.board.stories.iter().find(|story| story.key == key);
            story.map(|story| (story.points, story.sprint))
        } else {
            None
        };
        let (points, sprint) = there.unwrap_or_default();
        if let Some(estimate) = draft.estimate.filter(|_| !has_estimate && points.is_none())
            && let Err(why) = self.estimate(account, &id, estimate).await
        {
            lacks.push(format!("The estimate wasn't saved: {why}"));
        }
        if let Some(target) = draft.sprint.filter(|_| sprint.is_none())
            && let Err(why) = self.plan(account, &id, &key, target).await
        {
            let name = self.lock().board.list_name(Some(target));
            lacks.push(format!("It isn't in {name}: {why}"));
        }
        let kept = self.story_is_there(account, draft, mark, &key).await;
        lacks.extend(kept);
        let lacks = one_line(&lacks.join(" "));
        let result = if lacks.is_empty() {
            "ok"
        } else {
            "created, but not all of it"
        };
        self.log_story_as(draft, &key.0, result);
        self.check_jira().await;
        if lacks.is_empty() {
            return StoryAnswer::Done(format!("Created {key}."));
        }
        StoryAnswer::Failed(format!("{key} was created, but not all of it. {lacks}"))
    }

    async fn estimate(&self, account: &Account, id: &IssueId, points: f32) -> Result<(), String> {
        patiently(|| {
            let id = id.clone();
            let call = self.ask_jira(account, async move |jira| jira.estimate(&id, points).await);
            async {
                call.await.map_err(|error| match error {
                    PortError::NotYet(why) => Failed::Perhaps(why),
                    error => Failed::of(&error),
                })
            }
        })
        .await
    }

    /// Puts the new story at the end of the sprint, like any other one.
    async fn plan(
        &self,
        account: &Account,
        id: &IssueId,
        key: &StoryKey,
        sprint: u64,
    ) -> Result<(), String> {
        let change = SprintMove {
            stories: vec![Moving {
                id: id.clone(),
                key: key.clone(),
                expected: None,
            }],
            to: Some(sprint),
        };
        patiently(|| {
            let change = change.clone();
            let call = self.ask_jira(account, async move |jira| {
                let planned = jira.set_sprint(&change).await;
                planned.map_err(|failed| failed.error)
            });
            async {
                match call.await {
                    Ok(refused) => match refused.into_iter().next() {
                        Some(refusal) => Err(Failed::Perhaps(refusal.why)),
                        None => Ok(()),
                    },
                    // Jira may only not know the story yet, and nothing was
                    // changed.
                    Err(PortError::NotYet(why) | PortError::Refused(why)) => {
                        Err(Failed::Perhaps(why))
                    }
                    Err(error) => Err(Failed::of(&error)),
                }
            }
        })
        .await
    }

    /// The draft has done its duty. Returns what to say if some of it is left.
    async fn story_is_there(
        &self,
        account: &Account,
        draft: &Draft,
        mark: Uuid,
        key: &StoryKey,
    ) -> Option<String> {
        let desk = self.desk()?;
        let (store, on_screen) = (desk.store.clone(), draft.clone());
        let finished = Finished::new(draft, mark, key.clone(), desk.store.now());
        // First, so that no window can take the draft for a new one.
        self.lock().new_stories.finished.push(finished.clone());
        let removed = on_disk(move || {
            let remembered = store.remember(&finished).map_err(|error| unsaved(&error));
            (remembered, store.created(&on_screen, mark))
        })
        .await;
        let (remembered, removed) = match removed {
            Ok((remembered, removed)) => (remembered, Ok(removed)),
            Err(why) => (Err(why.clone()), Err(why)),
        };
        if let Err(why) = remembered {
            self.show_unsaved_list(&why);
        }
        let (kept, problem) = match removed {
            Ok(Ok(Removal::Gone)) => ([None, None], None),
            Ok(Ok(Removal::Kept { kept, other })) => {
                let text = "What was typed since is a draft of its own now.";
                ([kept, other], Some(text.to_string()))
            }
            Ok(Err(error)) => ([None, None], Some(error.to_string())),
            Err(why) => ([None, None], Some(why)),
        };
        self.change(|state| {
            if state.whose.account == *account {
                state.new_stories.arrive(draft, key.clone());
            } else {
                state.new_stories.remove(draft.id);
            }
            for draft in kept {
                state.take_draft(draft.map(|draft| *draft));
            }
        });
        // Something may have been in an editor all the time.
        self.gather_texts().await;
        let engine = self.clone();
        tokio::spawn(async move {
            tokio::select! {
                () = sleep(LAG) => engine.change(|state| state.new_stories.forget_old()),
                () = engine.wait_for_stop() => {}
            }
        });
        problem
    }
}

/// Why something wasn't added to a new story.
enum Failed {
    /// It may work in a moment.
    Perhaps(String),
    /// To try again would not help, or could undo what someone else did since.
    Surely(String),
}

impl Failed {
    fn of(error: &PortError) -> Self {
        Self::Surely(match error {
            PortError::NoAnswer(_) | PortError::Other(_) => {
                format!("{error} It's unclear whether this worked.")
            }
            _ => error.to_string(),
        })
    }
}

/// Tries this until it works, or until Jira had enough time.
async fn patiently<F>(attempt: impl Fn() -> F) -> Result<(), String>
where
    F: Future<Output = Result<(), Failed>>,
{
    let mut pauses = PAUSES.into_iter();
    loop {
        match attempt().await {
            Ok(()) => return Ok(()),
            Err(Failed::Surely(why)) => return Err(why),
            Err(Failed::Perhaps(why)) => match pauses.next() {
                Some(pause) => sleep(pause).await,
                None => return Err(why),
            },
        }
    }
}

/// What stayed behind, by the names that Jira showed for it.
fn names_of(draft: &Draft, ids: &[String]) -> String {
    let name = |id: &String| match (draft.names.get(id), id.as_str()) {
        (Some(name), _) => name.clone(),
        (None, "labels") => "labels".into(),
        (None, "parent") => "epic".into(),
        (None, _) => "field for one of the values".into(),
    };
    ids.iter().map(name).collect::<Vec<_>>().join(", ")
}

//! Deletes a story again that an AI wrote, if nobody touched it since.

use uuid::Uuid;

use super::{Account, Engine};
use crate::domain::{StoryAnswer, StoryKey, quoted};
use crate::engine::create::desk::on_disk;
use crate::engine::create::known::unsaved;
use crate::engine::text::{Label, one_line};
use crate::ports::PortError;
use crate::story_draft::Finished;

const FORGOTTEN: &str = "cruisectl doesn't know this story any more, so it can't take it back. \
                         You can delete it in your browser.";

impl Engine {
    pub(super) async fn take_back(
        &self,
        account: &Account,
        id: Uuid,
        confirmed: bool,
    ) -> Result<StoryAnswer, String> {
        let known = {
            let state = self.lock();
            let mut finished = state.new_stories.finished.iter();
            let one = finished.find(|one| one.id == id).cloned();
            one.and_then(|one| Some((one.mark?, one)))
        };
        let Some((mark, one)) = known else {
            return Ok(StoryAnswer::Stays(FORGOTTEN.into()));
        };
        let (key, title) = {
            let state = self.lock();
            let mut stories = state.board.stories.iter();
            let story = stories.find(|story| story.key == one.key);
            let title = story.map(|story| format!("\n{}", quoted(&one_line(&story.title))));
            (one.key.clone(), title.unwrap_or_default())
        };
        let story = key.clone();
        let answer = self
            .ask_jira(account, async move |jira| {
                jira.take_back(&story, mark, confirmed).await
            })
            .await;
        if !confirmed {
            if let Err(error) = &answer {
                return refusal(error, error.to_string());
            }
            return Ok(StoryAnswer::NeedsConfirmation(format!(
                "Delete {key} from Jira? Its text is gone then.{title}"
            )));
        }
        let result = match &answer {
            Ok(()) => "ok".to_string(),
            Err(PortError::NoAnswer(_) | PortError::Other(_)) => {
                format!("Jira's answer got lost, so it's unclear whether {key} is deleted.")
            }
            Err(error) => error.to_string(),
        };
        self.log_back(&key, answer.as_ref().err());
        if answer.is_ok() {
            self.change(|state| {
                state.new_stories.forget_key(&key);
                state.board.stories.retain(|story| story.key != key);
            });
            self.forget_note(&one).await;
        }
        self.check_jira().await;
        match &answer {
            Ok(()) => Ok(StoryAnswer::Done(format!("{key} is deleted."))),
            Err(error) => refusal(error, result),
        }
    }

    /// The same note may make a story again.
    async fn forget_note(&self, one: &Finished) {
        let forgotten = one.without_origin();
        for known in &mut self.lock().new_stories.finished {
            if known.id == one.id {
                known.clone_from(&forgotten);
            }
        }
        let Some(desk) = self.desk() else {
            return;
        };
        let store = desk.store.clone();
        let saved = on_disk(move || store.remember(&forgotten)).await;
        match saved {
            Ok(Ok(())) => {}
            Ok(Err(error)) => self.show_unsaved_list(&unsaved(&error)),
            Err(why) => self.show_unsaved_list(&why),
        }
    }

    fn log_back(&self, key: &StoryKey, error: Option<&PortError>) {
        let result = match error {
            None => "ok",
            Some(PortError::NoAnswer(_) | PortError::Other(_)) => "Jira's answer got lost",
            Some(_) => "not deleted",
        };
        let label = Label {
            what: "take back a story".into(),
            target: Some(key.0.clone()),
            done: String::new(),
        };
        self.change(|state| state.log_action(&label, result));
    }
}

/// Whether it makes sense to ask again. If Jira wasn't asked at all, the user can
/// try it once more.
fn refusal(error: &PortError, why: String) -> Result<StoryAnswer, String> {
    match error {
        PortError::Offline
        | PortError::NotConnected { .. }
        | PortError::NotSent(_)
        | PortError::NotYet(_)
        | PortError::Busy { .. }
        | PortError::Login { .. } => Err(why),
        _ => Ok(StoryAnswer::Stays(why)),
    }
}

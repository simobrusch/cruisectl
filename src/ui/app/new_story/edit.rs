//! Editing a story that Jira has, in the same form as a new one.

use super::{App, Effect, Engine, KEPT, LOADING, Writing, Yes};
use crate::domain::{EditStage, ItemRef, Notice, StoryKey, StoryRequest};
use crate::protocol::ToEngine;
use crate::ui::app::questions::Question;
use crate::ui::text::clean;
use crate::ui::unsaved::{is_unsaved, off_the_board};

pub(super) const NOT_KEPT: &str = "The engine isn't running, so the last words aren't saved. \
                                   Restart it with Ctrl+r, or throw the change away with Ctrl+x.";
/// Short enough for a small window.
pub(super) const UNKNOWN: &str = "It's unclear whether the change was saved. Edit it again to see.";
const NO_STORY: &str = "Only stories can be edited.";

impl Writing {
    /// The title of the box, and what it says until the form is there.
    pub(super) fn while_loading(&self) -> (String, String) {
        match &self.edits {
            Some(key) => {
                let key = clean(&key.0);
                (format!("Edit {key}"), format!("Reading {key} from Jira..."))
            }
            None => ("New story".into(), LOADING.into()),
        }
    }
}

impl App {
    /// Edits the story under the cursor, or the one that is open.
    pub(in crate::ui::app) fn edit_here(&mut self) -> Vec<Effect> {
        let subject = self.subject();
        let item = match &self.detail {
            Some(detail) => Some(detail.place().0),
            None => subject.into_current(),
        };
        match item {
            Some(ItemRef::Story(key)) if off_the_board(&key).is_some() => {
                off_the_board(&key).map_or(Vec::new(), |key| self.edit_story(&key))
            }
            Some(ItemRef::Story(key)) if is_unsaved(&key) => {
                let story = self.snapshot.as_ref();
                let story = story
                    .and_then(|s| crate::ui::unsaved::behind(&key, s))
                    .cloned();
                story.map_or(Vec::new(), |story| self.open_unsaved(&story))
            }
            Some(ItemRef::Story(key)) => self.edit_story(&key),
            _ => {
                self.messages.inform(NO_STORY);
                Vec::new()
            }
        }
    }

    pub(in crate::ui::app) fn edit_story(&mut self, key: &StoryKey) -> Vec<Effect> {
        let request = StoryRequest::Edit { key: key.clone() };
        self.open_form(request, false, &key.0)
    }

    pub(super) fn edited_key(&mut self) -> Option<String> {
        let key = self.writing()?.edits.as_ref()?;
        Some(clean(&key.0))
    }

    /// What to say when the form closes and the text stays.
    pub(super) fn kept_text(&mut self) -> String {
        match self.edited_key() {
            Some(key) if self.is_unclear() => {
                format!("Kept. It's unclear whether {key} was changed in Jira.")
            }
            Some(key) => format!("Kept, but {key} isn't changed in Jira yet. Edit it to go on."),
            None => KEPT.into(),
        }
    }

    /// Whether nobody knows if Jira has the change that is open.
    fn is_unclear(&mut self) -> bool {
        let key = self.writing().and_then(|writing| writing.edits.clone());
        let mut edits = self.snapshot.iter().flat_map(|s| &s.edits);
        edits.any(|edit| Some(&edit.key) == key.as_ref() && edit.stage == EditStage::Unclear)
    }

    pub(super) fn drop_question(&mut self) -> String {
        match self.edited_key() {
            Some(key) => format!("Throw your change away? {key} stays as it is in Jira."),
            None => "Throw this story away?".into(),
        }
    }

    /// The engine's address is only opened if it is on the user's site.
    pub(super) fn open_edited_page(&mut self, url: &str) -> Vec<Effect> {
        let name = self.edited_key().unwrap_or_default();
        self.browse(&name, |site| crate::ui::browser::address(url, site))
    }

    /// Somebody else's text was replaced. The user may want to put it back.
    pub(in crate::ui::app) fn tell_replaced(&mut self, notice: &Notice, name: &str) {
        self.shown.push(notice.id);
        self.replaced = Some(StoryKey(name.into()));
        let text = format!(
            "{}\nEdit the story again to put something back?",
            notice.text
        );
        self.dialogs
            .push_front(Question::story(&text, Yes::EditAgain).into());
    }

    /// The engine needn't keep these any more.
    pub(in crate::ui::app) fn say_what_was_shown(&mut self) -> Vec<Effect> {
        if self.engine != Engine::Connected {
            return Vec::new();
        }
        let shown = std::mem::take(&mut self.shown).into_iter();
        let account = self.account();
        let tell = |notice| {
            // Nobody waits for the answer.
            self.last_ask += 1;
            Effect::Send(ToEngine::NewStory {
                ask: self.last_ask,
                account: account.clone(),
                request: Box::new(StoryRequest::Shown { notice }),
            })
        };
        shown.map(tell).collect()
    }

    pub(super) fn edit_replaced(&mut self) -> Vec<Effect> {
        let key = self.replaced.take();
        key.map_or(Vec::new(), |key| self.edit_story(&key))
    }
}

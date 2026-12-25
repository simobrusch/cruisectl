//! Editing a story that Jira has, in the same form as a new one.

use super::{App, Effect, Form, LOADING, Writing, Yes};
use crate::domain::{EditStage, ItemRef, Notice, StoryKey, StoryRequest};
use crate::ui::app::questions::{Question, ToShow};
use crate::ui::text::clean;
use crate::ui::unsaved::{is_unsaved, off_the_board};

pub(super) const NOT_KEPT: &str = "The engine isn't running, so the last words aren't saved. \
                                   Restart it with Ctrl+r, or throw the change away with Ctrl+x.";
/// Short enough for a small window.
pub(super) const UNKNOWN: &str = "It's unclear whether the change was saved. Edit it again to see.";
/// The engine keeps the text until a window with that account has shown it.
pub(in crate::ui::app) const NOT_HERE: &str =
    "Somebody's text was replaced. Edit the story in its own account to see it.";
pub(super) const ON_ITS_WAY: &str = "This change is on its way to Jira.";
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
            Some(key) if self.can_older_arrive() => {
                format!("Kept. An older change of {key} can still arrive, or has by now.")
            }
            Some(key) if self.has_replaced() => {
                format!("Kept. Edit {key} again to see what was replaced in Jira.")
            }
            Some(key) => format!("Kept, but {key} isn't changed in Jira yet. Edit it to go on."),
            None => self.kept_draft().into(),
        }
    }

    /// Whether nobody knows if Jira has the change that is open.
    fn is_unclear(&mut self) -> bool {
        self.edit_stage() == Some(EditStage::Unclear)
    }

    /// Whether Jira has some of the change that is open, or all of it.
    fn has_replaced(&mut self) -> bool {
        self.edit_stage() == Some(EditStage::Replaced)
    }

    fn edit_stage(&mut self) -> Option<EditStage> {
        let key = self.writing()?.edits.clone()?;
        let mut edits = self.snapshot.iter().flat_map(|s| &s.edits);
        edits.find(|edit| edit.key == key).map(|edit| edit.stage)
    }

    /// What to say if the form leaves the story as it is.
    pub(super) fn unchanged_text(&mut self) -> Option<String> {
        let writing = self.writing()?;
        let input = writing.form.as_ref()?.input();
        let is_same = writing.unchanged.as_ref() == Some(&input);
        let key = self.edited_key().filter(|_| is_same)?;
        Some(no_change(&key))
    }

    /// Whether Jira may get, or have by now, a change from before the one that is open.
    fn can_older_arrive(&mut self) -> bool {
        let form = self.writing().and_then(|writing| writing.form.as_ref());
        form.is_some_and(Form::may_arrive)
    }

    pub(super) fn drop_question(&mut self) -> String {
        match self.edited_key() {
            Some(key) if self.can_older_arrive() => {
                format!("Throw your change away? An older one of {key} can still arrive in Jira.")
            }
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
    pub(in crate::ui::app) fn tell_replaced(&mut self, notice: &Notice, key: &StoryKey) {
        let text = format!(
            "{}\nEdit the story again to put something back?",
            notice.text
        );
        let question = Question::story(&text, Yes::EditAgain(key.clone()))
            .with_notice(ToShow::Replaced(notice.id));
        self.dialogs.push_front(question.into());
    }
}

/// About a story with this key, whose text is the one that Jira has.
pub(super) fn no_change(key: &str) -> String {
    format!("{key} has no change to save.")
}

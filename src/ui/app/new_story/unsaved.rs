//! What a user can do with a story that Jira doesn't have yet.

use jiff::Timestamp;
use uuid::Uuid;

use super::ai::writes;
use super::{App, Dialog, Effect, Engine, Note, ON_ITS_WAY, WAITING, What};
use crate::domain::{AiRequest, StoryRequest, Unsaved, UnsavedStage};
use crate::ui::app::menu::Menu;
use crate::ui::hits::{StoryStep, Target};

impl App {
    /// Goes on with a story that isn't in Jira, or says how it is.
    pub(in crate::ui::app) fn open_unsaved(&mut self, story: &Unsaved) -> Vec<Effect> {
        let id = story.id;
        let text = match &story.stage {
            UnsavedStage::Writing | UnsavedStage::Refused(_) | UnsavedStage::AiStopped(_) => {
                return self.open_form(StoryRequest::Open { id }, true, story.name());
            }
            UnsavedStage::Saving => ON_ITS_WAY.to_string(),
            UnsavedStage::Created(key) => {
                format!("{key} was created. The board has it soon.")
            }
            UnsavedStage::NotFound | UnsavedStage::AiWrites(_) => {
                self.offer_steps(story);
                return Vec::new();
            }
            UnsavedStage::Unclear => {
                self.offer_steps(story);
                search(story, self.drawn_at.get())
            }
        };
        self.messages.inform(&text);
        Vec::new()
    }

    /// Only the user may decide to send a story twice.
    fn offer_steps(&mut self, story: &Unsaved) {
        let again = ("Look for it again", StoryStep::LookAgain);
        let steps = match story.stage {
            UnsavedStage::NotFound => vec![
                again,
                ("Create it anyway", StoryStep::CreateAnyway),
                ("Throw it away", StoryStep::Drop),
            ],
            UnsavedStage::AiWrites(_) => vec![("Stop it, and keep the note", StoryStep::StopAi)],
            _ => vec![again, ("Throw it away", StoryStep::Drop)],
        };
        let entry = |(text, step): (&str, _)| (text.to_string(), Target::Unsaved(story.id, step));
        let entries = steps.into_iter().map(entry).collect();
        let title = match story.stage {
            UnsavedStage::NotFound => "Jira doesn't show this story".into(),
            _ => writes(story).unwrap_or_else(|| "Jira's answer got lost".into()),
        };
        let menu = Menu::new(&title, entries, self.subject());
        self.dialogs.extend(menu.map(Dialog::Menu));
    }

    pub(in crate::ui::app) fn on_step(&mut self, id: Uuid, step: StoryStep) -> Vec<Effect> {
        let request = match step {
            StoryStep::LookAgain => StoryRequest::LookAgain { id },
            StoryStep::StopAi => StoryRequest::Ai(AiRequest::Stop { id }),
            StoryStep::CreateAnyway => return self.create_anyway(id, false),
            StoryStep::Drop => StoryRequest::Drop {
                id,
                seen: None,
                known: None,
                texts: Vec::new(),
            },
        };
        self.ask_about_card(id, request, What::Other)
    }

    /// `confirmed` if the user knows that the whole team sees it.
    pub(super) fn create_anyway(&mut self, id: Uuid, confirmed: bool) -> Vec<Effect> {
        let request = StoryRequest::CreateAnyway { id, confirmed };
        self.ask_about_card(id, request, What::Anyway(id))
    }

    /// The user knows what is lost. The request is the engine's own.
    pub(super) fn drop_known(&mut self, request: StoryRequest) -> Vec<Effect> {
        match request {
            StoryRequest::Drop { id, .. } => self.ask_about_card(id, request, What::Other),
            _ => Vec::new(),
        }
    }

    pub(super) fn ask_about_card(
        &mut self,
        id: Uuid,
        request: StoryRequest,
        what: What,
    ) -> Vec<Effect> {
        let story = self.snapshot.iter().flat_map(|s| &s.unsaved);
        let mut name = story.filter(|story| story.id == id).map(Unsaved::name);
        let name = name.next().unwrap_or("The story").to_string();
        self.ask_about_story(request, &name, what)
    }

    /// `name` is how the user knows the story.
    pub(in crate::ui::app) fn ask_about_story(
        &mut self,
        request: StoryRequest,
        name: &str,
        what: What,
    ) -> Vec<Effect> {
        if self.engine != Engine::Connected {
            self.note = Some(Note::NoEngine);
            return Vec::new();
        }
        self.messages.inform(WAITING);
        let account = self.account();
        vec![self.ask(account, request, what, name)]
    }

    /// Says once that there are more drafts than the user sees.
    pub(in crate::ui::app) fn tell_elsewhere(&mut self) {
        let known = self.snapshot.as_ref().filter(|s| s.account.is_some());
        let count = known.map_or(0, |s| s.elsewhere);
        if count > self.elsewhere {
            let text = match count {
                1 => "1 draft of a new story waits for another account or board.".to_string(),
                _ => format!("{count} drafts of new stories wait for another account or board."),
            };
            self.messages.inform(&text);
        }
        self.elsewhere = self.elsewhere.max(count);
    }

    /// The form goes once its card is on its way to Jira.
    pub(in crate::ui::app) fn follow_unsaved(&mut self) {
        let saving = |story: &&Unsaved| story.stage == UnsavedStage::Saving;
        let unsaved = self.snapshot.iter().flat_map(|s| &s.unsaved);
        let saving: Vec<Uuid> = unsaved.filter(saving).map(|story| story.id).collect();
        let sends: Vec<u64> = self
            .asked
            .iter()
            .filter(|asked| asked.what == What::Send)
            .map(|asked| asked.ask)
            .collect();
        let is_gone = self.writing().is_some_and(|writing| {
            let is_sent = writing.waits_for.is_some_and(|ask| sends.contains(&ask));
            let id = writing.form.as_ref().map(|form| form.id);
            is_sent && id.is_some_and(|id| saving.contains(&id))
        });
        if is_gone {
            self.close_writing();
        }
    }
}

/// How long the search for an unclear story lasts.
fn search(story: &Unsaved, now: Timestamp) -> String {
    let left = story.sought_until.map(|end| end.duration_since(now));
    let left = left.map_or(0, |left| left.as_secs());
    if left <= 0 {
        return "cruisectl looks for this story again as soon as Jira answers.".into();
    }
    let time = match (left + 59) / 60 {
        1 => "1 more minute".to_string(),
        minutes => format!("{minutes} more minutes"),
    };
    format!("cruisectl is still looking for this story, for {time} at most.")
}

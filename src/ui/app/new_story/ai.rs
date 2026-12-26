//! Stories that an AI program writes: `:ai`, the question before a text goes to
//! the program, and the way back.

use uuid::Uuid;

use super::answers::NAME;
use super::{App, Effect, Engine, Note, What, Yes};
use crate::domain::{
    AiIdeas, AiNote, AiRequest, AiResult, AiStory, AiTarget, ItemRef, JiraAccount, StoryKey,
    StoryRequest, Unsaved, UnsavedStage,
};
use crate::ui::app::dialogs::Dialog;
use crate::ui::app::ideas::{Ideas, Wish};
use crate::ui::app::questions::Question;
use crate::ui::command::{AiCommand, Cmd};
use crate::ui::hits::Target;
use crate::ui::text::fit;

const STARTS: &str = "Your note goes to the AI. The story stands in :backlog as soon as it writes.";
const NOTHING_WENT: &str = "Nothing was sent.";
const NOTE_IS_THERE: &str = "Nothing was sent. Your note is a draft in :backlog.";
const NOTES_ARE_THERE: &str = "Nothing was sent. Your notes are drafts in :backlog.";
const LOOKS: &str = "The AI looks for stories that are missing. Type :ai again to stop it.";
const CHECKS: &str = "The story is being checked. Type :ready on it again to stop that.";
const LOST_CHECK: &str =
    "The engine stopped while a story was checked. Type :ready to start again.";
const LOST: &str = "The engine stopped while an AI was writing. Your note is a draft in :backlog, \
                    unless Jira has the story already.";
const LOST_NOTE: &str = "The engine stopped before your note was saved. Press : and then Up to get it \
                         back.";
const LOST_PICKS: &str = "The engine stopped before these picks were saved. They are still here.";
const KEPT_PICKS: &str = "Some picks couldn't be saved. They are still in the box.";
const LOST_LOOK: &str =
    "The engine stopped while an AI looked for stories. Type :ai to start again.";

/// What this window knows about stories by an AI.
#[derive(Debug, Default)]
pub(in crate::ui::app) struct AiStories {
    /// What was asked for and has no answer yet.
    asked: Vec<Request>,
    /// What waits until the user agrees that the texts go to a program.
    waiting: Vec<Request>,
    /// Those that were made since the last change, which `u` takes back, the last
    /// one first.
    made: Vec<AiStory>,
}

#[derive(Debug, Clone)]
pub(super) struct Request {
    /// The number of the question to the engine.
    ask: u64,
    /// Whose stories they are. They never go to another account.
    pub account: Option<JiraAccount>,
    wanted: AiRequest,
}

impl App {
    /// For `:ai` with a note.
    pub(in crate::ui::app) fn ask_ai(&mut self, command: AiCommand) -> Vec<Effect> {
        if command.note.is_empty() {
            return self.look_for_stories();
        }
        let note = AiNote {
            id: Uuid::new_v4(),
            text: command.note,
            epic: None,
        };
        let request = AiRequest::Write {
            notes: vec![note],
            is_other_way: command.is_other_way,
            agreed: None,
        };
        let account = self.account();
        self.send_to_ai(account, request)
    }

    pub(in crate::ui::app) fn send_to_ai(
        &mut self,
        account: Option<JiraAccount>,
        request: AiRequest,
    ) -> Vec<Effect> {
        if self.engine != Engine::Connected {
            self.note = Some(Note::NoEngine);
            return Vec::new();
        }
        self.messages.inform(match request {
            AiRequest::Suggest { .. } => LOOKS,
            AiRequest::Check { .. } => CHECKS,
            _ => STARTS,
        });
        let story = StoryRequest::Ai(request.clone());
        let effect = self.ask(account.clone(), story, What::Ai, "The story");
        self.ai.asked.push(Request {
            ask: self.last_ask,
            account,
            wanted: request,
        });
        vec![effect]
    }

    /// `:ai` without a note: what is missing beside the story under the cursor?
    fn look_for_stories(&mut self) -> Vec<Effect> {
        let look = self.ai.asked.iter().find_map(|one| match one.wanted {
            AiRequest::Suggest { id, .. } => Some(id),
            _ => None,
        });
        if let Some(id) = look {
            return self.stop_ai(id);
        }
        let request = AiRequest::Suggest {
            id: Uuid::new_v4(),
            epic: self.epic_here(),
            agreed: None,
        };
        let account = self.account();
        self.send_to_ai(account, request)
    }

    pub(in crate::ui::app) fn stop_ai(&mut self, id: Uuid) -> Vec<Effect> {
        let stop = StoryRequest::Ai(AiRequest::Stop { id });
        self.ask_about_card(id, stop, What::Other)
    }

    /// The check of this story that has no answer yet.
    pub(in crate::ui::app) fn check_under_way(&self, key: &StoryKey) -> Option<Uuid> {
        self.ai.asked.iter().find_map(|one| match &one.wanted {
            AiRequest::Check { id, story, .. } if story == key => Some(*id),
            _ => None,
        })
    }

    /// The epic of the story that the user looks at.
    fn epic_here(&self) -> Option<StoryKey> {
        let snapshot = self.snapshot.as_ref()?;
        let ItemRef::Story(key) = self.subject().into_current()? else {
            return None;
        };
        let mut stories = snapshot.stories.iter();
        stories.find(|story| story.key == key)?.epic.clone()
    }

    /// What an AI does right now, for the top of the screen: its card may be out
    /// of sight.
    pub(in crate::ui::app) fn ai_at_work(&self) -> Option<&'static str> {
        let mut asked = self.ai.asked.iter();
        if asked.any(|one| matches!(one.wanted, AiRequest::Suggest { .. })) {
            return Some("AI looks for stories");
        }
        let mut asked = self.ai.asked.iter();
        if asked.any(|one| matches!(one.wanted, AiRequest::Check { .. })) {
            return Some("Checking a story");
        }
        let mut unsaved = self.snapshot.iter().flat_map(|s| &s.unsaved);
        let is_writing = unsaved.any(|story| matches!(story.stage, UnsavedStage::AiWrites(_)));
        is_writing.then_some("AI is writing")
    }

    pub(super) fn on_ideas(&mut self, account: Option<JiraAccount>, ideas: AiIdeas) {
        self.messages.forget_news();
        let ideas = Ideas::new(account, ideas);
        self.dialogs
            .extend(ideas.map(|ideas| Dialog::Ideas(Box::new(ideas))));
    }

    fn ideas_with(&mut self, request: &AiRequest) -> Option<&mut Ideas> {
        let ids = notes_of(request);
        self.dialogs.iter_mut().find_map(|dialog| match dialog {
            Dialog::Ideas(ideas) if ideas.has_sent(&ids) => Some(&mut **ideas),
            _ => None,
        })
    }

    /// These are drafts now, so they leave the box. The box goes with the last one
    /// that was picked.
    fn settle_ideas(&mut self, ids: &[Uuid]) {
        self.dialogs.retain_mut(|dialog| match dialog {
            Dialog::Ideas(ideas) if ideas.has_sent(ids) => !ideas.settle(ids),
            _ => true,
        });
    }

    /// The box with the suggestions stays until the picked ones are on disk.
    pub(in crate::ui::app) fn close_saved_ideas(&mut self) {
        let unsaved = self.snapshot.iter().flat_map(|s| &s.unsaved);
        let saved = unsaved.filter(|story| story.is_on_disk);
        let ids: Vec<Uuid> = saved.map(|story| story.id).collect();
        self.settle_ideas(&ids);
    }

    pub(in crate::ui::app) fn on_ideas_wish(&mut self, wish: Wish) -> Vec<Effect> {
        let Some(Dialog::Ideas(ideas)) = self.dialogs.front() else {
            return Vec::new();
        };
        let account = ideas.account.clone();
        let is_connected = self.engine == Engine::Connected;
        if wish != Wish::Nothing && wish != Wish::Close && !is_connected {
            self.note = Some(Note::NoEngine);
            return Vec::new();
        }
        match wish {
            Wish::Write(notes) => {
                if let Some(Dialog::Ideas(ideas)) = self.dialogs.front_mut() {
                    ideas.send(&notes);
                }
                let request = AiRequest::Write {
                    notes,
                    is_other_way: false,
                    agreed: None,
                };
                self.send_to_ai(account, request)
            }
            Wish::Reject => {
                let Some(title) = self.change_ideas(Ideas::reject) else {
                    return Vec::new();
                };
                let short = fit(&title, NAME);
                let text = format!("“{short}” won't be suggested again. u brings it back.");
                self.messages.inform(&text);
                let request = StoryRequest::Ai(AiRequest::Reject { title });
                vec![self.ask(account, request, What::Idea, "The suggestion")]
            }
            Wish::Restore => {
                let Some(title) = self.change_ideas(Ideas::restore) else {
                    return Vec::new();
                };
                self.messages.forget_news();
                let request = StoryRequest::Ai(AiRequest::Restore { title });
                vec![self.ask(account, request, What::Idea, "The suggestion")]
            }
            Wish::Close => {
                // Without the box, `u` means something else.
                if let Some(Dialog::Ideas(ideas)) = self.dialogs.pop_front()
                    && ideas.can_restore()
                {
                    self.messages.forget_news();
                }
                Vec::new()
            }
            Wish::Nothing => Vec::new(),
        }
    }

    fn change_ideas(&mut self, change: fn(&mut Ideas) -> Option<String>) -> Option<String> {
        match self.dialogs.front_mut() {
            Some(Dialog::Ideas(ideas)) => change(ideas),
            _ => None,
        }
    }

    /// What the engine didn't take can be picked again.
    pub(super) fn on_ai_failed(&mut self, asked: Option<&Request>) {
        if let Some(ideas) = asked.and_then(|asked| self.ideas_with(&asked.wanted)) {
            ideas.reopen();
        }
    }

    pub(super) fn take_request(&mut self, ask: u64) -> Option<Request> {
        let at = self.ai.asked.iter().position(|one| one.ask == ask)?;
        Some(self.ai.asked.remove(at))
    }

    pub(super) fn on_ai_consent(
        &mut self,
        asked: Option<Request>,
        question: &str,
        target: AiTarget,
        unsaved: &[Uuid],
    ) {
        let Some(mut asked) = asked else {
            return;
        };
        let ask = asked.ask;
        self.messages.forget_news();
        let kept_picks = self.settle_request(&asked, unsaved);
        asked.wanted = without(asked.wanted, unsaved);
        let ids = notes_of(&asked.wanted);
        if kept_picks {
            self.messages.fail(KEPT_PICKS);
        }
        self.ai.waiting.push(Request {
            wanted: with_consent(asked.wanted, target),
            ..asked
        });
        let mut question = Question::story(question, Yes::LetAi(ask));
        question.after_no = Some(match ids.len() {
            0 => NOTHING_WENT,
            1 => NOTE_IS_THERE,
            _ => NOTES_ARE_THERE,
        });
        self.dialogs.push_front(question.into());
    }

    /// All notes of this request are drafts, except for `unsaved`. Returns whether
    /// some are still in the box.
    fn settle_request(&mut self, asked: &Request, unsaved: &[Uuid]) -> bool {
        let mut ids = notes_of(&asked.wanted);
        ids.retain(|id| !unsaved.contains(id));
        self.settle_ideas(&ids);
        let ideas = self.ideas_with(&asked.wanted);
        ideas.map(Ideas::reopen).is_some()
    }

    pub(super) fn on_ai_allowed(&mut self, ask: u64) -> Vec<Effect> {
        let at = self.ai.waiting.iter().position(|one| one.ask == ask);
        let Some(waiting) = at.map(|at| self.ai.waiting.remove(at)) else {
            return Vec::new();
        };
        self.send_to_ai(waiting.account, waiting.wanted)
    }

    pub(super) fn on_ai_ended(&mut self, asked: Option<&Request>, result: AiResult) {
        self.messages.forget_news();
        if let Some(asked) = asked {
            self.settle_request(asked, &result.unsaved);
        }
        let count = result.made.len();
        self.ai.made.extend(result.made);
        let undo = self.keys_for(Cmd::Undo).filter(|_| count > 0);
        let offer = undo.as_ref().map(|_| Target::Cmd(Cmd::Undo));
        let back = undo.map(|key| format!(" {key} takes it back."));
        let back = match count {
            0 | 1 => back.unwrap_or_default(),
            _ => back.map_or_else(String::new, |back| {
                back.replace("it back", "the last one back")
            }),
        };
        let text = format!("{}{back}", result.text);
        if result.is_ok {
            self.messages.inform_with(&text, offer);
        } else {
            self.messages.fail_with(&text, offer);
        }
    }

    /// `None` if the last thing that the user did isn't a story by an AI.
    pub(in crate::ui::app) fn take_back_story(&mut self) -> Option<Vec<Effect>> {
        let id = self.ai.made.last()?.id;
        Some(self.ask_back(id, false))
    }

    /// `confirmed` if the user knows that the story is deleted.
    pub(super) fn ask_back(&mut self, id: Uuid, confirmed: bool) -> Vec<Effect> {
        let request = AiRequest::TakeBack { id, confirmed };
        self.ask_about_card(id, StoryRequest::Ai(request), What::Back(id))
    }

    /// This one is gone, or it stays for good, or the user wants to keep it. The
    /// next `u` is about what was done before it.
    pub(in crate::ui::app) fn settle_made(&mut self, id: Uuid) {
        self.ai.made.retain(|story| story.id != id);
    }

    /// Whether `u` is about a story that an AI has made.
    pub(in crate::ui::app) fn has_made_story(&self) -> bool {
        !self.ai.made.is_empty()
    }

    /// Something else was done since, so `u` is about that.
    pub(in crate::ui::app) fn forget_made(&mut self) {
        self.ai.made.clear();
    }

    pub(super) fn lose_ai(&mut self) {
        let lost = std::mem::take(&mut self.ai);
        for asked in &lost.asked {
            let text = self.what_is_lost(&asked.wanted);
            self.messages.fail(text);
            self.on_ai_failed(Some(asked));
        }
    }

    /// Only what the engine has shown is known to be on disk.
    fn what_is_lost(&mut self, request: &AiRequest) -> &'static str {
        let ids = notes_of(request);
        let mut unsaved = self.snapshot.iter().flat_map(|s| &s.unsaved);
        let is_saved = unsaved.any(|story| story.is_on_disk && ids.contains(&story.id));
        if matches!(request, AiRequest::Check { .. }) {
            LOST_CHECK
        } else if ids.is_empty() {
            LOST_LOOK
        } else if self.ideas_with(request).is_some() {
            LOST_PICKS
        } else if is_saved {
            LOST
        } else {
            LOST_NOTE
        }
    }
}

/// The drafts that this is about.
fn notes_of(request: &AiRequest) -> Vec<Uuid> {
    match request {
        AiRequest::Write { notes, .. } => notes.iter().map(|note| note.id).collect(),
        _ => Vec::new(),
    }
}

/// The same without these notes.
fn without(request: AiRequest, unsaved: &[Uuid]) -> AiRequest {
    match request {
        AiRequest::Write {
            mut notes,
            is_other_way,
            agreed,
        } => {
            notes.retain(|note| !unsaved.contains(&note.id));
            AiRequest::Write {
                notes,
                is_other_way,
                agreed,
            }
        }
        other => other,
    }
}

fn with_consent(request: AiRequest, target: AiTarget) -> AiRequest {
    match request {
        AiRequest::Write {
            notes,
            is_other_way,
            ..
        } => AiRequest::Write {
            notes,
            is_other_way,
            agreed: Some(target),
        },
        AiRequest::Suggest { id, epic, .. } => AiRequest::Suggest {
            id,
            epic,
            agreed: Some(target),
        },
        AiRequest::Check { id, story, .. } => AiRequest::Check {
            id,
            story,
            agreed: Some(target),
        },
        other => other,
    }
}

/// What the box with the steps says about a story that an AI writes.
pub(super) fn writes(story: &Unsaved) -> Option<String> {
    match &story.stage {
        UnsavedStage::AiWrites(program) => Some(format!("{program} writes this story")),
        _ => None,
    }
}

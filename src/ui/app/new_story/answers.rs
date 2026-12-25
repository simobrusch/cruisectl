//! What the engine says about new stories, and what if it says nothing any more.

use uuid::Uuid;

use super::{
    App, Asked, Dialog, Engine, Form, NOT_HERE, Rest, UNKNOWN, What, Writing, Yes, edit,
    where_it_is,
};
use crate::domain::{Notice, StoryAnswer, StoryKey, StoryPage};
use crate::ui::app::questions::{Question, ToShow};
use crate::ui::text::{clean, fit};

/// Columns for a title in a message.
pub(super) const NAME: usize = 30;

impl App {
    pub(in crate::ui::app) fn on_story_answer(&mut self, ask: u64, answer: StoryAnswer) {
        let at = self.asked.iter().position(|asked| asked.ask == ask);
        let Some(asked) = at.map(|at| self.asked.remove(at)) else {
            return;
        };
        let is_awaited = self
            .writing()
            .is_some_and(|writing| writing.waits_for.take_if(|x| *x == ask).is_some());
        let ai = self.take_request(ask);
        match (answer, asked.what) {
            (StoryAnswer::Page(page), _) if is_awaited => self.show_page(*page),
            (StoryAnswer::Partly { page, replaced }, _) => {
                self.on_partly(*page, replaced, is_awaited, &asked);
            }
            // The user has closed the form meanwhile, or the box with the ideas has
            // said it already.
            (StoryAnswer::Page(_), _) | (StoryAnswer::Done(_), What::Idea) => {}
            (StoryAnswer::Kept { id, remarks, moved }, _) => {
                self.on_kept(&asked, id, remarks, moved);
            }
            (StoryAnswer::NeedsAgreement(problems), _) if is_awaited => {
                let text = format!("{}\nCreate the story anyway?", problems.join("\n"));
                self.ask_yes(&text, Yes::Agree);
            }
            (StoryAnswer::NeedsConfirmation(text), _) if is_awaited => {
                self.ask_yes(&text, Yes::Confirm);
            }
            (StoryAnswer::NeedsConfirmation(text), What::Anyway(id)) => {
                self.ask_yes(&text, Yes::CreateAnyway(id));
            }
            (StoryAnswer::WouldLose { question, yes }, _) => {
                self.messages.forget_news();
                self.ask_yes(&question, Yes::Send(yes));
            }
            (StoryAnswer::NeedsConfirmation(text), What::Back(id)) => {
                self.messages.forget_news();
                self.ask_yes(&text, Yes::TakeBack(id));
            }
            (
                StoryAnswer::NeedsAiConsent {
                    question,
                    target,
                    unsaved,
                },
                _,
            ) => {
                self.on_ai_consent(ai, &question, *target, &unsaved);
            }
            (StoryAnswer::Ideas(ideas), _) => self.on_ideas(ai.and_then(|one| one.account), ideas),
            (StoryAnswer::AiEnded(result), _) => self.on_ai_ended(ai.as_ref(), result),
            (StoryAnswer::Stays(why), what) => {
                if let What::Back(id) = what {
                    self.settle_made(id);
                }
                self.messages.forget_news();
                self.messages.fail(&why);
            }
            (StoryAnswer::Replaced(notice), _) => {
                self.end_send(What::Send, is_awaited);
                self.messages.forget_news();
                self.tell_replaced_by(&asked, &notice);
            }
            (StoryAnswer::NeedsConfirmation(_), What::Send) if asked.edits.is_some() => {
                let text = format!(
                    "{} isn't saved: Jira has a question. Edit it again.",
                    asked.name
                );
                self.messages.fail(&text);
            }
            (StoryAnswer::NeedsAgreement(_) | StoryAnswer::NeedsConfirmation(_), _) => {
                self.messages.inform(self.kept_draft());
            }
            (StoryAnswer::NotSent { id, why }, _) => {
                self.on_not_sent(id, &why, is_awaited, &asked);
            }
            (StoryAnswer::Done(text), what) => {
                self.end_send(what, is_awaited);
                if let What::Back(id) = what {
                    self.settle_made(id);
                }
                self.messages.inform(&text);
            }
            (StoryAnswer::Failed(why), What::Page) if is_awaited => {
                let form = self.writing().and_then(|writing| writing.form.as_mut());
                match form {
                    Some(form) => form.problem = Some(why),
                    None => {
                        self.close_writing();
                        self.messages.fail(&why);
                    }
                }
            }
            (StoryAnswer::Failed(why), what) => {
                self.on_ai_failed(ai.as_ref());
                self.end_send(what, is_awaited);
                self.messages.forget_news();
                self.messages.fail(&why);
            }
        }
    }

    fn ask_yes(&mut self, text: &str, yes: Yes) {
        self.dialogs.push_front(Question::story(text, yes).into());
    }

    /// Jira has some of a change, or something of others was replaced.
    fn on_partly(
        &mut self,
        page: StoryPage,
        replaced: Option<Notice>,
        is_awaited: bool,
        asked: &Asked,
    ) {
        if is_awaited {
            self.show_page(page);
            if replaced.is_some() && self.is_foreign(asked) {
                self.messages.fail(NOT_HERE);
            } else if let Some(notice) = replaced {
                let text = format!("{}\nGo on with what isn't saved yet?", notice.text);
                let question =
                    Question::story(&text, Yes::GoOn).with_notice(ToShow::Replaced(notice.id));
                self.dialogs.push_front(question.into());
            }
            return;
        }
        if let Some(note) = page.notes.first() {
            self.messages.forget_news();
            self.messages.fail(&format!("{note} ({})", asked.name));
        }
        if let Some(notice) = replaced {
            self.tell_replaced_by(asked, &notice);
        }
    }

    /// Whether the user sees another account by now.
    fn is_foreign(&self, asked: &Asked) -> bool {
        asked.account != self.account()
    }

    fn tell_replaced_by(&mut self, asked: &Asked, notice: &Notice) {
        if self.is_foreign(asked) {
            self.messages.fail(NOT_HERE);
        } else {
            self.tell_replaced(notice, &StoryKey(asked.name.clone()));
        }
    }

    fn end_send(&mut self, what: What, is_awaited: bool) {
        if what == What::Send && is_awaited {
            self.close_writing();
        }
    }

    fn show_page(&mut self, mut page: StoryPage) {
        let found = page.found.take();
        let snapshot = self.snapshot.take();
        if let Some(writing) = self.writing() {
            writing.seen = vec![page.version];
            if let Some(edit) = &page.edit {
                // Its story may have another key by now.
                writing.edits = Some(edit.key.clone());
            }
            let is_changed = page.edit.as_ref().is_none_or(|edit| edit.is_changed);
            writing.unchanged = (!is_changed).then(|| page.input.clone());
            writing.is_typed |= page.edit.as_ref().is_some_and(|edit| edit.is_changed);
            writing.form = Some(match writing.form.take() {
                Some(form) => {
                    // The engine has it only in memory so far.
                    writing.is_dirty = writing.is_typed;
                    form.with_page(page, snapshot.as_ref())
                }
                None => Form::new(page, snapshot.as_ref()),
            });
        }
        self.snapshot = snapshot;
        if let Some(found) = found {
            self.offer_found(found);
        }
    }

    fn on_kept(&mut self, asked: &Asked, id: Uuid, remarks: Vec<String>, moved: Option<String>) {
        let is_foreign = self.is_foreign(asked);
        let writing = self.writing();
        let kept = writing.and_then(|writing| {
            let kept = writing
                .keeping
                .take_if(|keeping| keeping.ask == asked.ask)?;
            Some((writing, kept))
        });
        let Some((writing, kept)) = kept else {
            // The form was closed meanwhile.
            let edits = asked.edits.as_ref();
            let rest = self.rest_of_draft(asked.account.as_ref(), edits, id);
            let kept = asked.kept.as_deref().map(|kept| match edits {
                // The engine has the text, but nothing in it is new to Jira.
                Some(key) if rest == Rest::Gone => edit::no_change(&clean(&key.0)),
                _ => where_it_is(rest, edits.is_some(), kept),
            });
            self.say_kept(kept.as_deref(), moved.as_deref(), is_foreign);
            return;
        };
        writing.note_kept(kept);
        writing.is_agreed = writing.is_agreed && moved.is_none();
        if let Some(form) = &mut writing.form {
            form.id = id;
            form.remarks = remarks;
            form.tell(moved);
        }
    }

    /// The text is still there: in the form, or as a draft.
    fn on_not_sent(&mut self, id: Uuid, why: &str, is_awaited: bool, asked: &Asked) {
        let (ask, what) = (asked.ask, asked.what);
        let writing = self.writing();
        let has_failed =
            |writing: &Writing| writing.keeping.is_some_and(|keeping| keeping.ask == ask);
        let writing = writing.filter(|writing| is_awaited || has_failed(writing));
        if let Some(writing) = writing {
            writing.keeping = writing.keeping.filter(|keeping| keeping.ask != ask);
            // The next save may work.
            writing.is_dirty = writing.is_typed;
            if let Some(form) = &mut writing.form {
                form.id = id;
                form.problem = Some(why.into());
            }
            return;
        }
        if what == What::Keep && self.is_asked_again(asked) {
            return;
        }
        // The news first: a long title would push it out of a small window.
        let name = match asked.name.as_str() {
            "" => String::new(),
            name => format!(" ({})", fit(name, NAME)),
        };
        let text = match what {
            What::Keep => match self.how_to_try_again(asked, id) {
                Some(next) => format!("Not saved. {next} to try again: {why}"),
                None => format!("Not saved: {why}{name}"),
            },
            _ if asked.edits.is_some() => format!("Not in Jira: {why}{name}"),
            // An earlier try may have worked, so it says only what is known.
            What::Anyway(_) => why.into(),
            _ => format!("Not created: {why}{name}"),
        };
        self.end_saving();
        self.messages.fail(&text);
    }

    /// Whether a later question has all words of this one. Then only its answer
    /// counts.
    fn is_asked_again(&self, asked: &Asked) -> bool {
        let is_later = |x: &Asked| x.draft == asked.draft && x.ask > asked.ask;
        self.asked.iter().any(is_later)
    }

    /// Where a closed form's text still is, if only the engine's memory has it.
    fn how_to_try_again(&self, asked: &Asked, id: Uuid) -> Option<String> {
        asked.kept.as_ref()?;
        let edits = asked.edits.as_ref();
        let rest = self.rest_of_draft(asked.account.as_ref(), edits, id);
        (rest == Rest::InMemory).then(|| match edits {
            Some(key) => format!("Edit {}", clean(&key.0)),
            None => "Open it in :backlog".into(),
        })
    }

    /// The forms stay without an engine, with a word about what is unknown.
    pub(in crate::ui::app) fn lose_story_answers(&mut self) {
        let mut asked = self.asked.iter();
        let sent = asked.find(|x| matches!(x.what, What::Send | What::Anyway(_)));
        let unknown = sent.map(|x| {
            if x.edits.is_some() {
                edit::UNKNOWN
            } else {
                UNKNOWN
            }
        });
        let is_unsaved = self.asked.iter().any(Asked::is_saving);
        self.asked.clear();
        self.dialogs.retain_mut(|dialog| match dialog {
            Dialog::Story(writing) => writing.lose_engine(),
            Dialog::Post(posting) => posting.lose_engine(),
            Dialog::Ideas(_) | Dialog::Form(_) => true,
            _ => false,
        });
        if is_unsaved {
            self.say_unknown_save();
        }
        if let Some(unknown) = unknown {
            self.messages.fail(unknown);
        }
        self.lose_ai();
    }

    pub(in crate::ui::app) fn find_engine(&mut self) {
        let is_connected = self.engine == Engine::Connected;
        if let Some(form) = self.writing().and_then(|writing| writing.form.as_mut()) {
            form.is_alone = !is_connected;
            if is_connected {
                form.problem = None;
            }
        }
    }
}

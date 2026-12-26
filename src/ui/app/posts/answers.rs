//! What the engine says about comments, and what if it says nothing any more.

use uuid::Uuid;

use super::{
    App, Asked, Engine, KEPT, PostSheet, PostYes, Question, Rest, TRY_AGAIN, What, where_it_is,
};
use crate::domain::{PostAnswer, PostNotice, PostPage, StoryKey};
use crate::ui::app::questions::ToShow;

const UNKNOWN: &str = "It's unclear whether Jira has your comment. cruisectl looks for it once \
                       the engine runs again.";

/// The engine keeps it until a window with that account has shown it.
const NOT_HERE: &str = "Check who sees your comment: see :unsent in its own account.";
const NOT_DROPPED: &str = "Not thrown away: see :unsent in its own account.";

impl App {
    pub(in crate::ui::app) fn on_post_answer(&mut self, ask: u64, answer: PostAnswer) {
        let mut asked = self.posts.asked.iter();
        let Some(at) = asked.position(|asked| asked.ask == ask) else {
            return;
        };
        let asked = self.posts.asked.remove(at);
        let Asked { account, what, .. } = &asked;
        let is_foreign = *account != self.account();
        let is_awaited = self
            .posting()
            .is_some_and(|posting| posting.waits_for.take_if(|x| *x == ask).is_some());
        match answer {
            PostAnswer::Page(page) if is_awaited => self.show_post(*page),
            // The user has closed the form meanwhile.
            PostAnswer::Page(_) => {}
            PostAnswer::Kept { id, moved } => self.on_kept_post(&asked, id, moved),
            PostAnswer::Ask {
                question,
                agree,
                audience,
                ..
            } if is_awaited => {
                let posting = self.posting();
                if let Some(sheet) = posting.and_then(|posting| posting.sheet.as_mut()) {
                    sheet.now_seen_by(audience);
                }
                let question = self.with_whole_text(question);
                let question = Question::post(&question, PostYes::Send(agree));
                self.dialogs.push_front(question.into());
            }
            PostAnswer::WouldLose { .. } if is_foreign => self.messages.fail(NOT_DROPPED),
            PostAnswer::WouldLose { question, yes } => {
                let question = Question::post(&question, PostYes::Drop(yes));
                self.dialogs.push_front(question.into());
            }
            PostAnswer::Ask { .. } => self.messages.inform(KEPT),
            PostAnswer::NotSent { id, why } => self.on_unsent(&asked, id, &why, is_awaited),
            PostAnswer::Done(text) => {
                // An older try that Jira has is what the user wanted too.
                self.end_post(is_awaited, what);
                self.messages.inform(&text);
            }
            PostAnswer::Careful(notice) => {
                self.end_post(is_awaited, what);
                self.messages.forget_news();
                if is_foreign {
                    self.messages.fail(NOT_HERE);
                } else {
                    self.tell_who_sees(*notice);
                }
            }
            PostAnswer::Failed(why) => {
                if is_awaited {
                    self.close_posting();
                }
                self.messages.forget_news();
                self.messages.fail(&why);
            }
        }
    }

    /// Jira has it.
    fn end_post(&mut self, is_awaited: bool, what: &What) {
        if is_awaited {
            self.close_posting();
        }
        if let What::Send(key) = what {
            self.read_after_post(key);
        }
    }

    /// Asks, so that nothing hides it. The engine keeps it until the user answers.
    fn tell_who_sees(&mut self, notice: PostNotice) {
        let text = format!("{}\nOpen the story in your browser?", notice.text);
        let to_show = ToShow::Readers(notice.id);
        let question = Question::post(&text, PostYes::Look(Box::new(notice)));
        let question = question.with_notice(to_show);
        self.dialogs.push_front(question.into());
    }

    fn show_post(&mut self, mut page: PostPage) {
        let found = page.found.take();
        if let Some(posting) = self.posting() {
            posting.saves.begin(page.version);
            posting.is_typed = page.is_kept;
            posting.prefill(&mut page);
            posting.sheet = Some(PostSheet::new(page));
        }
        if let Some(found) = found {
            self.offer_left(found);
        }
    }

    fn on_kept_post(&mut self, asked: &Asked, id: Uuid, moved: Option<String>) {
        let is_foreign = asked.account != self.account();
        let posting = self.posting();
        let posting =
            posting.and_then(|posting| posting.saves.note_kept(asked.ask).then_some(posting));
        match posting.and_then(|posting| posting.sheet.as_mut()) {
            Some(sheet) => {
                sheet.id = id;
                sheet.tell(moved);
            }
            // The form was closed meanwhile.
            None => {
                let rest = self.rest_of_post(asked.account.as_ref(), id);
                let kept = asked.kept.as_ref().map(|kept| match rest {
                    // Another window was faster with the same text.
                    Rest::OnItsWay | Rest::InJira => where_it_is(rest),
                    _ => kept.clone(),
                });
                self.say_kept(kept.as_deref(), moved.as_deref(), is_foreign);
            }
        }
    }

    /// Whether a later question has all words of this one. Then only its answer
    /// counts. `id` is the draft in the answer to this one, which can be a copy that
    /// no other question is about.
    fn is_post_asked_again(&self, asked: &Asked, id: Uuid) -> bool {
        let is_later = |x: &Asked| x.draft == Some(id) && x.ask > asked.ask;
        self.posts.asked.iter().any(is_later)
    }

    /// The text is still there: in the form, or as a draft.
    fn on_unsent(&mut self, asked: &Asked, id: Uuid, why: &str, is_awaited: bool) {
        let posting = self.posting();
        let posting = posting.and_then(|posting| {
            let has_failed = posting.saves.has_failed(asked.ask);
            (has_failed || is_awaited).then_some(posting)
        });
        let Some(posting) = posting else {
            if asked.what == What::Keep && self.is_post_asked_again(asked, id) {
                return;
            }
            let is_kept = asked.kept.is_some();
            let rest = self.rest_of_post(asked.account.as_ref(), id);
            let what = match asked.what {
                What::Keep if is_kept && rest == Rest::InMemory => TRY_AGAIN,
                What::Keep => "Not saved",
                _ => "Not sent",
            };
            self.end_saving();
            self.messages.fail(&format!("{what}: {why}"));
            return;
        };
        // The next save may work.
        posting.is_dirty = posting.is_typed;
        if let Some(sheet) = &mut posting.sheet {
            sheet.id = id;
            sheet.problem = Some(why.into());
        }
    }

    /// The next tick asks for the story with the new comment, in whatever pane.
    fn read_after_post(&mut self, key: &StoryKey) {
        let others = self.panes.stories.values_mut();
        let others = others.map(|shelved| &mut shelved.detail);
        let stories = self.detail.iter_mut().chain(others);
        let readings = stories.filter_map(|detail| detail.reading_mut());
        for reading in readings.filter(|reading| reading.key() == key) {
            reading.want_all();
        }
    }

    pub(in crate::ui::app) fn lose_post_answers(&mut self) {
        let mut asked = self.posts.asked.iter();
        let is_unknown = asked.any(|asked| matches!(asked.what, What::Send(_)));
        let is_unsaved = self.posts.is_saving();
        self.posts.asked.clear();
        if is_unsaved {
            self.say_unknown_save();
        }
        if is_unknown {
            self.messages.fail(UNKNOWN);
        }
    }

    pub(in crate::ui::app) fn find_engine_for_post(&mut self) {
        let is_connected = self.engine == Engine::Connected;
        if let Some(sheet) = self.posting().and_then(|posting| posting.sheet.as_mut()) {
            sheet.is_alone = !is_connected;
            if is_connected {
                sheet.problem = None;
            }
        }
    }
}

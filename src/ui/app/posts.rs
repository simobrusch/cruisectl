//! Comments and logged time: the form, what the engine says about it, and those
//! that Jira doesn't have yet.

mod answers;
mod dropping;
mod prefilled;
mod saving;
mod unsent;

pub(in crate::ui) use self::unsent::{heading as unsent_heading, stage as unsent_stage};

use std::collections::HashSet;

use crossterm::event::{KeyCode, KeyEvent};
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Line;
use uuid::Uuid;

use self::saving::Saves;
use super::dialogs::Dialog;
use super::hints::{Hint, place};
use super::kept::{GONE, Rest};
use super::questions::{Answer, Question};
use super::shown::Shown;
use super::{App, Effect, Engine, Note};
use crate::domain::{
    ItemRef, JiraAccount, PostKind, PostNotice, PostRequest, RichComment, StoryKey, TypedPost,
};
use crate::protocol::ToEngine;
use crate::ui::Cmd;
use crate::ui::browser::page_of_comment;
use crate::ui::hits::{Hits, Target};
use crate::ui::screens::new_story::draw_frame;
use crate::ui::screens::post::{PostSheet, PostWish, title};
use crate::ui::text::clean;
use crate::ui::theme::Theme;
use crate::ui::unsaved::{is_unsaved, off_the_board};

const LOADING: &str = "Asking Jira...";
const KEPT: &str = "Kept as a draft. It's in the story, and in :unsent.";
const NOT_KEPT: &str = "The engine isn't running, so the last words aren't saved. Restart it \
                        with Ctrl+r, or throw the text away with Ctrl+x.";
const ON_ITS_WAY: &str = "This is still on its way to Jira. See :unsent.";
/// What to do about a text that only the engine's memory has.
const TRY_AGAIN: &str = "Not saved. Open it in :unsent to try again";
const STAYS: &str = "Nothing was thrown away.";
const NO_STORY: &str = "Only stories can be commented so far. Open one, or go to one in a list.";
const NO_COMMENT: &str = "Go to a comment in the text of the story first.";
const NOT_YOURS: &str = "You can only edit your own comments.";

/// The box in which a comment is written.
#[derive(Debug)]
pub(super) struct Posting {
    /// Whose comment it is. It never goes to another account.
    account: Option<JiraAccount>,
    heading: String,
    /// `None` until Jira has said what there is.
    sheet: Option<PostSheet>,
    /// The question whose answer the user has to wait for.
    waits_for: Option<u64>,
    saves: Saves,
    /// Whether there is something new to save, and whether there ever was.
    is_dirty: bool,
    is_typed: bool,
    /// Whether the text is in the user's editor.
    is_lent: bool,
    /// The words of an AI that the form begins with.
    prefilled: Option<String>,
    shown: Shown,
}

/// What the app knows about them.
#[derive(Debug, Default)]
pub(super) struct Posts {
    /// What the engine hasn't answered.
    asked: Vec<Asked>,
    /// Those that the user has heard of, and whether each was one to check.
    told: HashSet<(Uuid, bool)>,
    /// Those that were in a snapshot already.
    seen: HashSet<Uuid>,
}

/// A question that the engine hasn't answered.
#[derive(Debug)]
struct Asked {
    ask: u64,
    /// By now, the user can see another one.
    account: Option<JiraAccount>,
    what: What,
    /// The draft that it saves or sends.
    draft: Option<Uuid>,
    /// What to say once the text is saved, if its form has closed meanwhile.
    kept: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum What {
    Page,
    Keep,
    /// Sends one for this story.
    Send(StoryKey),
    Drop,
}

/// What the user said yes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PostYes {
    /// Send it. This is the number of the question.
    Send(Uuid),
    ThrowAway,
    /// Throw it away, with all that the question named.
    Drop(Box<PostRequest>),
    /// What the user's editor left.
    UseText,
    /// Look in the browser who sees it.
    Look(Box<PostNotice>),
}

impl Posting {
    pub fn takes_answers(&self, now: Timestamp) -> bool {
        self.shown.takes_answers(now)
    }

    pub fn draw(&self, frame: &mut Frame, body: Rect, theme: Theme, now: Timestamp, hits: &Hits) {
        self.shown.note(now);
        if let Some(sheet) = &self.sheet {
            return sheet.draw(frame, body, theme, hits);
        }
        let inside = draw_frame(frame, body, theme, &self.heading);
        frame.render_widget(LOADING, inside);
        let close = [Hint::new("Esc", "Close", Target::key(KeyCode::Esc))];
        if let Some(row) = inside.rows().next_back() {
            let line: Line = close.iter().flat_map(|hint| hint.draw(theme)).collect();
            frame.render_widget(line, row);
            place(hits, row, &close);
        }
    }

    /// Nobody will answer any more. `false` if there is nothing to go on with.
    pub fn lose_engine(&mut self) -> bool {
        self.waits_for = None;
        self.saves.lose_answers();
        self.is_dirty = self.is_typed;
        let sheet = self.sheet.as_mut();
        sheet.map(|sheet| sheet.is_alone = true).is_some()
    }

    fn typed(&mut self) -> Option<TypedPost> {
        let sheet = self.sheet.as_ref()?;
        Some(TypedPost {
            id: sheet.id,
            key: sheet.page().key.clone(),
            kind: sheet.page().kind.clone(),
            input: sheet.input(),
            typing: self.saves.typing(),
        })
    }
}

impl Posts {
    /// Whether the engine still saves the text of a closed form.
    pub fn is_saving(&self) -> bool {
        self.asked.iter().any(|asked| asked.kept.is_some())
    }
}

impl App {
    /// Begins a comment or a log entry, for the key and for the command.
    pub(super) fn write_post(&mut self, cmd: Cmd) -> Vec<Effect> {
        let Some(key) = self.story_to_comment() else {
            self.messages.inform(NO_STORY);
            return Vec::new();
        };
        let kind = match self.kind_of_post(cmd) {
            Ok(kind) => kind,
            Err(why) => {
                self.messages.inform(&why);
                return Vec::new();
            }
        };
        let heading = title(&key.0, &kind);
        self.open_post(PostRequest::Start { key, kind }, &heading)
    }

    /// The open story, or the one under the cursor.
    pub(super) fn story_to_comment(&self) -> Option<StoryKey> {
        if let Some(detail) = &self.detail {
            return detail.reading().map(|reading| reading.key().clone());
        }
        let page = self.pages.get(self.open)?;
        match page.screen.current(self.snapshot.as_ref()?)? {
            ItemRef::Story(key) if is_unsaved(&key) => off_the_board(&key),
            ItemRef::Story(key) => Some(key),
            _ => None,
        }
    }

    /// The error says why this isn't possible here.
    fn kind_of_post(&self, cmd: Cmd) -> Result<PostKind, String> {
        let reading = self.detail.as_ref().and_then(|detail| detail.reading());
        let closed = reading.and_then(|x| x.details()).map(|x| &x.closed);
        let why = match cmd {
            Cmd::LogTime => closed.and_then(|closed| closed.time.clone()),
            _ => closed.and_then(|closed| closed.comments.clone()),
        };
        if let Some(why) = why {
            return Err(why);
        }
        match cmd {
            Cmd::LogTime => Ok(PostKind::Time),
            Cmd::Answer | Cmd::EditComment => {
                let comment = self.comment_at_cursor().ok_or(NO_COMMENT)?;
                let id = comment.id.clone();
                let is_mine = self
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| s.me.id == comment.author.id);
                match cmd {
                    Cmd::Answer => Ok(PostKind::Reply(id)),
                    _ if is_mine => Ok(PostKind::Edit(id)),
                    _ => Err(NOT_YOURS.into()),
                }
            }
            _ => Ok(PostKind::Comment),
        }
    }

    fn comment_at_cursor(&self) -> Option<&RichComment> {
        self.detail.as_ref()?.comment(self.snapshot.as_ref()?)
    }

    fn open_post(&mut self, request: PostRequest, heading: &str) -> Vec<Effect> {
        if self.engine != Engine::Connected {
            self.note = Some(Note::NoEngine);
            return Vec::new();
        }
        let account = self.account();
        let effect = self.ask_post(account.clone(), request, What::Page);
        let posting = Posting {
            account,
            heading: clean(heading),
            sheet: None,
            waits_for: Some(self.last_ask),
            saves: Saves::default(),
            is_dirty: false,
            is_typed: false,
            is_lent: false,
            prefilled: None,
            shown: Shown::default(),
        };
        self.dialogs.push_front(Dialog::Post(Box::new(posting)));
        vec![effect]
    }

    fn ask_post(
        &mut self,
        account: Option<JiraAccount>,
        request: PostRequest,
        what: What,
    ) -> Effect {
        self.last_ask += 1;
        let draft = match &request {
            PostRequest::Keep(post) | PostRequest::Send { post, .. } => Some(post.id),
            _ => None,
        };
        self.posts.asked.push(Asked {
            draft,
            ask: self.last_ask,
            account: account.clone(),
            what,
            kept: None,
        });
        Effect::Send(ToEngine::Post {
            ask: self.last_ask,
            account,
            request: Box::new(request),
        })
    }

    fn posting(&mut self) -> Option<&mut Posting> {
        self.dialogs.iter_mut().find_map(|dialog| match dialog {
            Dialog::Post(posting) => Some(&mut **posting),
            _ => None,
        })
    }

    fn close_posting(&mut self) {
        self.dialogs
            .retain(|dialog| !matches!(dialog, Dialog::Post(_)));
    }

    pub(super) fn on_post_key(&mut self, event: KeyEvent) -> Vec<Effect> {
        let Some(posting) = self.posting().filter(|posting| posting.shown.was_drawn()) else {
            return Vec::new();
        };
        if posting.waits_for.is_some() || posting.sheet.is_none() {
            if event.code == KeyCode::Esc {
                return self.stop_waiting_for_post();
            }
            return Vec::new();
        }
        self.on_sheet(|sheet| sheet.on_key(event))
    }

    /// Closes the form although an answer is on its way.
    fn stop_waiting_for_post(&mut self) -> Vec<Effect> {
        let saved = self.keep_post_now();
        let is_typed = self.posting().is_some_and(|posting| posting.is_typed);
        if saved.is_some() {
            self.close_kept_post(Rest::OnDisk);
        } else {
            self.close_posting();
            if is_typed {
                self.messages.inform(ON_ITS_WAY);
            }
        }
        saved.into_iter().collect()
    }

    /// Does something with the form, unless the user has to wait.
    pub(super) fn on_sheet(
        &mut self,
        change: impl FnOnce(&mut PostSheet) -> PostWish,
    ) -> Vec<Effect> {
        let posting = self.posting().filter(|posting| posting.waits_for.is_none());
        let wish = posting.and_then(|posting| Some(change(posting.sheet.as_mut()?)));
        match wish.unwrap_or(PostWish::Nothing) {
            PostWish::Restart if self.can_restart() => return self.on_restart_key(),
            PostWish::Nothing | PostWish::Restart => {}
            PostWish::Keep => self.has_typed_post(),
            PostWish::Edit => return self.edit_post(),
            PostWish::Send => return self.send_post(None),
            PostWish::Close => return self.leave_post(),
            PostWish::Drop => {
                let question = Question::post(self.drop_post_question(), PostYes::ThrowAway);
                self.dialogs.push_front(question.into());
            }
        }
        Vec::new()
    }

    fn has_typed_post(&mut self) {
        if let Some(posting) = self.posting() {
            posting.is_dirty = true;
            posting.is_typed = true;
        }
    }

    fn say_post_alone(&mut self) {
        if let Some(sheet) = self.posting().and_then(|posting| posting.sheet.as_mut()) {
            sheet.problem = Some(NOT_KEPT.into());
        }
    }

    /// `agreed` is the number of the question that the user said yes to.
    fn send_post(&mut self, agreed: Option<Uuid>) -> Vec<Effect> {
        if self.engine != Engine::Connected {
            self.say_post_alone();
            return Vec::new();
        }
        let Some(posting) = self.posting() else {
            return Vec::new();
        };
        let (account, post) = (posting.account.clone(), posting.typed());
        let Some(post) = post else {
            return Vec::new();
        };
        let what = What::Send(post.key.clone());
        let effect = self.ask_post(account, PostRequest::Send { post, agreed }, what);
        let ask = self.last_ask;
        if let Some(posting) = self.posting() {
            posting.waits_for = Some(ask);
            posting.saves.note_sent(ask);
            posting.is_dirty = false;
            posting.is_typed = true;
            if let Some(sheet) = &mut posting.sheet {
                sheet.problem = None;
            }
        }
        vec![effect]
    }

    /// Closes the form. What was typed stays as a draft.
    fn leave_post(&mut self) -> Vec<Effect> {
        let is_connected = self.engine == Engine::Connected;
        let rest = self.rest_of_open_post();
        let Some(posting) = self.posting() else {
            return Vec::new();
        };
        let is_known = posting.is_dirty || posting.saves.last().is_some();
        if posting.is_typed && !is_known {
            posting.is_dirty = rest.needs_save();
        }
        if posting.is_dirty && !is_connected {
            self.say_post_alone();
            return Vec::new();
        }
        if !posting.is_typed {
            return self.throw_post_away();
        }
        let saved = self.keep_post_now();
        self.close_kept_post(rest);
        saved.into_iter().collect()
    }

    fn rest_of_open_post(&mut self) -> Rest {
        let posting = self.posting();
        let open = posting.and_then(|posting| {
            let sheet = posting.sheet.as_ref()?;
            Some((posting.account.clone(), sheet.id))
        });
        open.map_or(Rest::Unknown, |(account, id)| {
            self.rest_of_post(account.as_ref(), id)
        })
    }

    /// Closes the form. If the engine still saves the text, its answer counts, and
    /// else `rest` does.
    fn close_kept_post(&mut self, rest: Rest) {
        let last = self.posting().and_then(|posting| posting.saves.last());
        self.close_posting();
        let mut asked = self.posts.asked.iter_mut();
        let asked = asked.find(|asked| Some(asked.ask) == last);
        let text = match asked {
            Some(asked) => Self::wait_for_save(KEPT.into(), &mut asked.kept),
            None => where_it_is(rest),
        };
        self.messages.inform(&text);
    }

    /// After a no to throwing a comment away. Its form is closed already.
    pub(super) fn say_where_post_is(&mut self, id: Uuid) {
        let account = self.account();
        let rest = self.rest_of_post(account.as_ref(), id);
        self.messages.inform(&where_it_is(rest));
    }

    pub(super) fn on_post_yes(&mut self, yes: PostYes) -> Vec<Effect> {
        self.dialogs.pop_front();
        match yes {
            PostYes::Send(number) => self.send_post(Some(number)),
            PostYes::ThrowAway => self.throw_post_away(),
            PostYes::Drop(request) => self.drop_known_post(*request),
            PostYes::UseText => {
                self.use_left_text();
                Vec::new()
            }
            PostYes::Look(notice) => {
                let comment = notice.comment.as_deref();
                self.browse(&clean(&notice.key.0), |site| {
                    page_of_comment(&notice.key, comment, site)
                })
            }
        }
    }
}

/// What to say about a text whose form is closed.
fn where_it_is(rest: Rest) -> String {
    match rest {
        Rest::OnDisk => KEPT.into(),
        Rest::InMemory => format!("{TRY_AGAIN}."),
        Rest::OnItsWay => ON_ITS_WAY.into(),
        Rest::InJira | Rest::Gone => GONE.into(),
        Rest::Unknown => STAYS.into(),
    }
}

impl Question {
    /// About the comment that is open.
    fn post(text: &str, yes: PostYes) -> Self {
        let paragraphs = text.lines().map(clean).collect();
        Self::new(paragraphs, Answer::Post(yes))
    }
}

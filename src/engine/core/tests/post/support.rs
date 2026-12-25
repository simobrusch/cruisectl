//! Windows in which comments are written, and an engine for them.

use uuid::Uuid;

use super::super::create::drafts;
use super::super::fake::{Reply, failing};
use super::super::{Setup, open_store, synced_engine};
use crate::domain::{
    Audience, AudienceKind, KnownText, PostAnswer, PostInput, PostKind, PostNotice, PostPage,
    PostRequest, PostStage, StoryKey, TypedPost, Typing,
};
use crate::engine::{Desk, Engine};
use crate::ports::{PortError, Posted};
use crate::story_draft::PostDraft;

pub const STORY: &str = "PAY-142";
pub const TALK: &str = "PAY-139";
/// A comment of the user in the talk.
pub const MINE: &str = "1";

pub fn developers() -> Audience {
    Audience {
        kind: AudienceKind::Role,
        id: Some("10001".into()),
        name: "Developers".into(),
    }
}

/// For a look that can't read who sees it.
pub const UNKNOWN: Posted = Posted::UnknownReaders { comment: None };

pub fn careful(answer: PostAnswer) -> PostNotice {
    match answer {
        PostAnswer::Careful(notice) => *notice,
        other => panic!("a warning, not {other:?}"),
    }
}

pub struct Writer {
    pub t: Setup,
}

pub async fn writer() -> Writer {
    let t = synced_engine().await;
    let w = Writer { t };
    w.begin().await;
    w
}

/// Jira's answer gets lost, after it took this many of them.
pub fn lost(takes: usize) -> Reply {
    Reply {
        takes,
        ..failing(PortError::NoAnswer("Jira didn't answer in time.".into()))
    }
}

/// A window with a page, which knows what it wrote.
#[derive(Clone)]
pub struct Window {
    pub page: PostPage,
    pub input: PostInput,
    pub seen: Vec<Uuid>,
}

impl Window {
    pub fn of(page: PostPage) -> Self {
        Self {
            input: page.input.clone(),
            seen: vec![page.version],
            page,
        }
    }

    #[must_use]
    pub fn typed(self, text: &str) -> Self {
        let input = PostInput {
            text: text.into(),
            ..self.input
        };
        Self { input, ..self }
    }

    pub fn post(&mut self, edited: &[KnownText]) -> TypedPost {
        let (seen, now) = (self.seen.clone(), Uuid::new_v4());
        self.seen.push(now);
        TypedPost {
            id: self.page.id,
            key: self.page.key.clone(),
            kind: self.page.kind.clone(),
            typing: Typing {
                seen,
                now,
                edited: edited.into(),
                edits: None,
            },
            input: self.input.clone(),
        }
    }

    pub fn drop_it(&self) -> PostRequest {
        PostRequest::Drop {
            id: self.page.id,
            seen: self.seen.clone(),
            confirmed: self.page.may_be_there,
            texts: Vec::new(),
        }
    }
}

impl Writer {
    async fn begin(&self) {
        let desk = Desk::new(self.store(), None);
        self.t.engine.keep_drafts(desk).await;
    }

    pub fn store(&self) -> crate::story_draft::DraftStore {
        drafts(&self.t.dir)
    }

    /// The engine ends without a word, and another one starts.
    pub async fn restarted(self) -> Self {
        self.t.engine.give_up_running();
        let engine = Engine::new(self.t.fake.ports(), open_store(&self.t.dir), true);
        let w = Self {
            t: Setup { engine, ..self.t },
        };
        w.t.engine.sync().await;
        w.begin().await;
        w
    }

    pub async fn ask(&self, request: PostRequest) -> PostAnswer {
        let answer = self.t.engine.post(None, request).await;
        self.t.engine.saved().await;
        answer
    }

    pub async fn start(&self, story: &str, kind: PostKind) -> Window {
        let key = StoryKey(story.into());
        page(self.ask(PostRequest::Start { key, kind }).await)
    }

    pub async fn open(&self, id: Uuid) -> Window {
        page(self.ask(PostRequest::Open { id }).await)
    }

    pub async fn keep(&self, window: &mut Window) -> PostAnswer {
        let post = window.post(&[]);
        self.ask(PostRequest::Keep(post)).await
    }

    pub async fn send(&self, window: &mut Window, agreed: Option<Uuid>) -> PostAnswer {
        let post = window.post(&[]);
        self.ask(PostRequest::Send { post, agreed }).await
    }

    /// Asks to send it and returns the question with its number.
    pub async fn question(&self, window: &mut Window) -> (String, Uuid) {
        question(self.send(window, None).await)
    }

    /// The user says yes.
    pub async fn send_it(&self, window: &mut Window) -> PostAnswer {
        let (_, agree) = self.question(window).await;
        self.send(window, Some(agree)).await
    }

    pub fn count(&self, what: &str) -> usize {
        let calls = self.t.fake.calls();
        calls.iter().filter(|call| call.starts_with(what)).count()
    }

    pub fn stages(&self) -> Vec<PostStage> {
        let posts = self.t.now().posts.clone();
        posts.into_iter().map(|post| post.stage).collect()
    }

    pub fn on_disk(&self) -> Vec<PostDraft> {
        let (posts, problems) = self.store().posts().all();
        assert_eq!(problems, Vec::<String>::new());
        posts
    }

    pub fn texts(&self) -> Vec<String> {
        let mut texts: Vec<_> = self.on_disk().into_iter().map(|x| x.input.text).collect();
        texts.sort();
        texts
    }

    /// What Jira shows, the oldest first.
    pub async fn comments(&self, story: &str) -> Vec<String> {
        let key = StoryKey(story.into());
        let details = self.t.fake.world.jira.details(&key, None).await;
        let comments = details.expect("a story").comments;
        comments
            .iter()
            .map(|comment| crate::domain::plain(&comment.text))
            .collect()
    }
}

pub fn page(answer: PostAnswer) -> Window {
    match answer {
        PostAnswer::Page(page) => Window::of(*page),
        other => panic!("a page, not {other:?}"),
    }
}

pub fn question(answer: PostAnswer) -> (String, Uuid) {
    match answer {
        PostAnswer::Ask {
            question, agree, ..
        } => (question, agree),
        other => panic!("a question, not {other:?}"),
    }
}

/// What would be lost, and the request that a yes sends.
pub fn loss(answer: PostAnswer) -> (String, PostRequest) {
    match answer {
        PostAnswer::WouldLose { question, yes } => (question, *yes),
        other => panic!("a warning, not {other:?}"),
    }
}

pub fn why(answer: PostAnswer) -> String {
    match answer {
        PostAnswer::NotSent { why, .. } | PostAnswer::Failed(why) => why,
        other => panic!("a reason, not {other:?}"),
    }
}

pub fn done(text: &str) -> PostAnswer {
    PostAnswer::Done(text.into())
}

//! Windows in which new stories are written, and an engine for them.

use super::*;

pub const TITLE: &str = "Pay by card";
pub const LOST: &str = "Jira's answer got lost, so it's unclear whether the story was created. \
                    cruisectl looks for it.";

pub struct Writer {
    pub t: Setup,
    /// How many seconds the clock of the drafts runs ahead.
    pub ahead: Arc<AtomicI64>,
    /// How many of them pass with each look at it.
    pub pace: Arc<AtomicI64>,
}

pub fn drafts(dir: &TempDir) -> DraftStore {
    DraftStore::new(&paths(dir))
}

pub fn paths(dir: &TempDir) -> Paths {
    let folder = |name: &str| dir.path().join(name);
    let folders = Folders {
        config: folder("config"),
        data: folder("data"),
        runtime: None,
        temp: folder("temp"),
    };
    Paths::in_folders(&folders, 501, &Profile::demo())
}

pub async fn writer() -> Writer {
    let t = synced_engine().await;
    let store = drafts(&t.dir);
    let (ahead, pace) = (store.ahead.clone(), store.pace.clone());
    t.engine.keep_drafts(Desk::new(store, None)).await;
    Writer { t, ahead, pace }
}

/// A window with a page, which knows what it wrote.
pub struct Window {
    pub page: StoryPage,
    pub seen: Vec<Uuid>,
}

impl Window {
    pub fn of(page: &StoryPage) -> Self {
        Self {
            page: page.clone(),
            seen: vec![page.version],
        }
    }

    /// Opens the draft anew.
    pub async fn open(w: &Writer, id: Uuid) -> Self {
        match w.ask(StoryRequest::Open { id }).await {
            StoryAnswer::Page(page) => Self::of(&page),
            other => panic!("a page, not {other:?}"),
        }
    }

    pub fn typing(&mut self) -> Typing {
        let (seen, now) = (self.seen.clone(), Uuid::new_v4());
        self.seen.push(now);
        Typing {
            seen,
            now,
            edited: Vec::new(),
            edits: None,
        }
    }

    pub fn keep(&mut self) -> StoryRequest {
        StoryRequest::Keep {
            typing: self.typing(),
            id: self.page.id,
            input: self.page.input.clone(),
        }
    }

    pub fn send(&mut self, agreed: bool, confirmed: bool) -> StoryRequest {
        StoryRequest::Send {
            typing: self.typing(),
            id: self.page.id,
            input: self.page.input.clone(),
            agreed,
            confirmed,
        }
    }

    /// Takes the ID that the draft has now, as the UI does.
    pub fn hear(&mut self, answer: &StoryAnswer) {
        if let StoryAnswer::Kept { id, .. } | StoryAnswer::NotSent { id, .. } = answer {
            self.page.id = *id;
        }
    }
}

pub fn lost(takes: usize) -> fake::Reply {
    fake::Reply {
        takes,
        ..failing(PortError::NoAnswer("Jira didn't answer in time.".into()))
    }
}

impl Writer {
    pub async fn ask(&self, request: StoryRequest) -> StoryAnswer {
        let answer = self.t.engine.new_story(None, request).await;
        self.t.engine.saved().await;
        answer
    }

    /// From the card, with a yes to the question.
    pub async fn throw_away(&self, id: Uuid) -> StoryAnswer {
        let (_, yes) = would_lose(self.ask(drop_it(id)).await);
        self.ask(yes).await
    }

    pub async fn page(&self, sprint: Option<u64>) -> StoryPage {
        match self.ask(StoryRequest::Start { sprint }).await {
            StoryAnswer::Page(page) => *page,
            other => panic!("{other:?}"),
        }
    }

    /// A story with a title and a text of its own.
    pub async fn written(&self, sprint: Option<u64>) -> StoryPage {
        let page = self.page(sprint).await;
        let input = StoryInput {
            title: TITLE.into(),
            text: "Customers ask for it.".into(),
            ..page.input
        };
        StoryPage { input, ..page }
    }

    /// The engine ends without a word, and another one starts.
    pub async fn restarted(self) -> Self {
        self.t.engine.give_up_running();
        let engine = Engine::new(self.t.fake.ports(), open_store(&self.t.dir), true);
        let t = Setup { engine, ..self.t };
        t.engine.sync().await;
        let store = drafts(&t.dir);
        let (ahead, pace) = (store.ahead.clone(), store.pace.clone());
        t.engine.keep_drafts(Desk::new(store, None)).await;
        Self { t, ahead, pace }
    }

    /// The draft of this page is on disk, and two windows have it open.
    pub async fn in_two_windows(&self, sprint: Option<u64>) -> [Window; 2] {
        let page = self.written(sprint).await;
        self.ask(keep(&page)).await;
        [
            Window::open(self, page.id).await,
            Window::open(self, page.id).await,
        ]
    }

    pub fn texts(&self) -> Vec<String> {
        let mut texts: Vec<_> = self.on_disk().into_iter().map(|x| x.text).collect();
        texts.sort();
        texts
    }

    pub async fn send(&self, page: &StoryPage) -> StoryAnswer {
        self.ask(send(page)).await
    }

    pub fn unsaved(&self) -> Vec<Unsaved> {
        self.t.now().unsaved.clone()
    }

    pub fn stages(&self) -> Vec<UnsavedStage> {
        self.unsaved()
            .into_iter()
            .map(|story| story.stage)
            .collect()
    }

    pub fn count(&self, what: &str) -> usize {
        let calls = self.t.fake.calls();
        calls.iter().filter(|call| call.starts_with(what)).count()
    }

    pub fn is_on_board(&self) -> bool {
        self.t
            .now()
            .stories
            .iter()
            .any(|story| story.title == TITLE)
    }

    pub fn on_disk(&self) -> Vec<crate::story_draft::Draft> {
        drafts(&self.t.dir).all().expect("readable").drafts
    }
}

/// As a window that has seen this page.
pub fn typing(page: &StoryPage) -> Typing {
    Typing {
        seen: vec![page.version],
        now: page.version,
        edited: Vec::new(),
        edits: None,
    }
}

pub fn keep(page: &StoryPage) -> StoryRequest {
    StoryRequest::Keep {
        id: page.id,
        typing: typing(page),
        input: page.input.clone(),
    }
}

/// The question before something is thrown away, and what a yes sends.
pub fn would_lose(answer: StoryAnswer) -> (String, StoryRequest) {
    match answer {
        StoryAnswer::WouldLose { question, yes } => (question, *yes),
        other => panic!("a question, not {other:?}"),
    }
}

/// As from the card, which shows only the title. So the engine asks.
pub fn drop_it(id: Uuid) -> StoryRequest {
    StoryRequest::Drop {
        id,
        seen: None,
        known: None,
        texts: Vec::new(),
    }
}

pub fn anyway(page: &StoryPage) -> StoryRequest {
    StoryRequest::CreateAnyway {
        id: page.id,
        confirmed: true,
    }
}

/// The user agrees to everything.
pub fn send(page: &StoryPage) -> StoryRequest {
    StoryRequest::Send {
        id: page.id,
        typing: typing(page),
        input: page.input.clone(),
        agreed: true,
        confirmed: true,
    }
}

pub fn done(text: &str) -> StoryAnswer {
    StoryAnswer::Done(text.into())
}

//! A made-up AI program, and an engine that asks it.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::ai::{AiError, Answer, Choice, Job, Login, Program, Programs, Reply, Status};
use crate::domain::{AiNote, AiRequest, AiResult, AiStory, AiTarget};

pub const NOTE: &str = "Customers want to pay by invoice.";
pub const AI_TITLE: &str = "Pay by invoice";
pub const AI_TEXT: &str = "## User story\n\nAs a shop, I want to pay by invoice.\n\n\
                           ## Acceptance criteria\n\n- [ ] Shops can choose it\n\n\
                           ## Notes\n\nIt's open who may use it.\n";
pub const QUESTION: &str = "Which countries come first?";

/// Never starts a program.
pub struct FakeAi {
    /// The answers in their order. After the last one, there is always a good one.
    says: Mutex<VecDeque<Result<Answer, AiError>>>,
    /// What each run got.
    pub runs: Mutex<Vec<(Program, Value)>>,
    pub statuses: Mutex<Vec<Status>>,
    pub takes: Mutex<Duration>,
    /// How long the check of a program takes.
    pub check: Mutex<Duration>,
}

impl FakeAi {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            says: Mutex::default(),
            runs: Mutex::default(),
            statuses: Mutex::default(),
            takes: Mutex::default(),
            check: Mutex::default(),
        })
    }

    pub fn say(&self, answer: Result<Answer, AiError>) {
        self.says.lock().expect("lock").push_back(answer);
    }

    pub fn take(&self, seconds: u64) {
        *self.takes.lock().expect("lock") = Duration::from_secs(seconds);
    }

    pub fn check_for(&self, seconds: u64) {
        *self.check.lock().expect("lock") = Duration::from_secs(seconds);
    }

    pub fn is(&self, status: Status) {
        self.statuses.lock().expect("lock").push(status);
    }

    pub fn runs(&self) -> Vec<(Program, Value)> {
        self.runs.lock().expect("lock").clone()
    }
}

pub fn ready(program: Program) -> Status {
    Status {
        program,
        version: Some("1.0.0".into()),
        login: Login::Yes,
        login_command: program.login_command().into(),
        problem: None,
        notes: Vec::new(),
    }
}

pub fn story(title: &str, text: &str) -> Answer {
    Answer::Checked(json!({
        "title": title,
        "text": text,
        "questions": [QUESTION],
        "questions_title": "Open questions",
    }))
}

#[async_trait]
impl Programs for FakeAi {
    async fn status(&self, choice: &Choice) -> Status {
        let time = *self.check.lock().expect("lock");
        sleep(time).await;
        let statuses = self.statuses.lock().expect("lock");
        let known = statuses.iter().find(|one| one.program == choice.program);
        let mut known = known.cloned().unwrap_or_else(|| ready(choice.program));
        if let Some(AiError::OtherService { services, .. }) = &known.problem
            && services.iter().all(|one| choice.services.contains(one))
        {
            known.problem = None;
        }
        known
    }

    async fn run(
        &self,
        choice: &Choice,
        job: &Job,
        cancel: &CancellationToken,
    ) -> Result<Reply, AiError> {
        let run = (choice.program, job.data.clone());
        self.runs.lock().expect("lock").push(run);
        let time = *self.takes.lock().expect("lock");
        tokio::select! {
            () = cancel.cancelled() => return Err(AiError::Cancelled),
            () = sleep(time) => {}
        }
        let said = self.says.lock().expect("lock").pop_front();
        Ok(Reply {
            answer: said.unwrap_or_else(|| Ok(story(AI_TITLE, AI_TEXT)))?,
            left_out: Vec::new(),
        })
    }
}

/// An engine with an AI.
pub struct Author {
    pub w: Writer,
    pub ai: Arc<FakeAi>,
    /// Lets a save wait, see `DraftStore::held`.
    pub held: Arc<AtomicUsize>,
}

fn desk(
    dir: &TempDir,
    ai: &Arc<FakeAi>,
    held: &Arc<AtomicUsize>,
) -> (Desk, Arc<AtomicI64>, Arc<AtomicI64>) {
    let mut store = drafts(dir);
    store.held = held.clone();
    let (ahead, pace) = (store.ahead.clone(), store.pace.clone());
    let file = |name: &str| dir.path().join(name);
    let desk = Desk::new(store, Some(file("settings.toml")));
    let desk = desk.with_ai(ai.clone(), file("consents.json"));
    (desk, ahead, pace)
}

/// `settings` is what the user's file says.
pub async fn author_with(settings: &str) -> Author {
    let (t, ai) = (synced_engine().await, FakeAi::new());
    std::fs::write(t.dir.path().join("settings.toml"), settings).expect("write");
    let held = Arc::default();
    let (desk, ahead, pace) = desk(&t.dir, &ai, &held);
    t.engine.keep_drafts(desk).await;
    let w = Writer { t, ahead, pace };
    Author { w, ai, held }
}

/// The user has agreed to Claude before.
pub async fn author() -> Author {
    let a = author_with("").await;
    a.agree();
    a
}

pub fn target(program: Program) -> AiTarget {
    AiTarget {
        program: program.command().into(),
        provider: None,
        services: Vec::new(),
    }
}

pub fn write(note: &str) -> AiRequest {
    write_all(&[note])
}

pub fn write_all(notes: &[&str]) -> AiRequest {
    let note = |text: &&str| AiNote {
        id: Uuid::new_v4(),
        text: (*text).into(),
        epic: None,
    };
    AiRequest::Write {
        notes: notes.iter().map(note).collect(),
        is_other_way: false,
        agreed: None,
    }
}

pub fn agreeing(request: AiRequest, target: AiTarget) -> AiRequest {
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
        other => other,
    }
}

impl Author {
    /// As after a story of an earlier day.
    pub fn agree(&self) {
        let consents = json!([{"account": null, "target": target(Program::Claude)}]);
        let file = self.w.t.dir.path().join("consents.json");
        std::fs::write(file, consents.to_string()).expect("write");
    }

    pub async fn ask(&self, request: AiRequest) -> StoryAnswer {
        self.w.ask(StoryRequest::Ai(request)).await
    }

    /// The request goes on while the test does something else. Returns once an AI
    /// writes.
    pub async fn start(&self, request: AiRequest) -> JoinHandle<StoryAnswer> {
        let engine = self.w.t.engine.clone();
        let before = self.ai.runs().len();
        let task = tokio::spawn(async move {
            let request = StoryRequest::Ai(request);
            engine.new_story(None, request).await
        });
        while self.ai.runs().len() == before {
            assert!(!task.is_finished(), "no AI has started");
            wait_ms(10).await;
        }
        task
    }

    /// The engine ends without a word, and another one starts.
    pub async fn restarted(self) -> Self {
        self.w.t.engine.give_up_running();
        let t = self.w.t;
        let engine = Engine::new(t.fake.ports(), open_store(&t.dir), true);
        let t = Setup { engine, ..t };
        t.engine.sync().await;
        let held = Arc::default();
        let (desk, ahead, pace) = desk(&t.dir, &self.ai, &held);
        t.engine.keep_drafts(desk).await;
        let w = Writer { t, ahead, pace };
        Self {
            w,
            ai: self.ai,
            held,
        }
    }

    /// Goes on until the draft with the AI's text is on disk and the next save, the
    /// last one before Jira gets the story, waits.
    pub async fn until_it_is_sent(&self) {
        self.held.store(2, Ordering::SeqCst);
        // While a save waits, time stands still unless it is moved on.
        tokio::time::advance(Duration::from_secs(60)).await;
        while self.held.load(Ordering::SeqCst) > 1 || self.w.on_disk()[0].title != AI_TITLE {
            tokio::task::yield_now().await;
        }
    }

    pub fn ids(&self) -> Vec<Uuid> {
        self.w.unsaved().iter().map(|story| story.id).collect()
    }

    /// The same, but the test goes on at once.
    pub fn begin(&self, request: AiRequest) -> JoinHandle<StoryAnswer> {
        let engine = self.w.t.engine.clone();
        let request = StoryRequest::Ai(request);
        tokio::spawn(async move { engine.new_story(None, request).await })
    }

    pub async fn page(&self, id: Uuid) -> StoryPage {
        Window::open(&self.w, id).await.page
    }
}

pub fn ended(answer: StoryAnswer) -> AiResult {
    match answer {
        StoryAnswer::AiEnded(result) => result,
        other => panic!("the end, not {other:?}"),
    }
}

pub fn keys(made: &[AiStory]) -> Vec<&str> {
    made.iter().map(|story| story.key.0.as_str()).collect()
}

//! Agents that get the real words, and a story that somebody can change meanwhile.

use std::collections::VecDeque;

use serde_json::{Value, json};

use super::*;
use crate::domain::{Block, RichComment, Span, StoryDetails, samples};

/// What an agent does in one step.
pub struct Turn {
    /// What it adds to the files.
    pub adds: &'static str,
    /// Its answer, or none.
    pub answer: Option<Value>,
    pub end: StepEnd,
    /// It doesn't know the conversation any more.
    pub is_lost: bool,
    /// What the conversation has cost by then.
    pub micro_dollars: Option<u64>,
}

impl Turn {
    pub fn answers(answer: Value) -> Self {
        Self {
            adds: "",
            answer: Some(answer),
            end: StepEnd::Done(Yield::Nothing),
            is_lost: false,
            micro_dollars: None,
        }
    }

    pub fn plans() -> Self {
        Self::answers(json!({
            "steps": ["Add a form", "Send it"],
            "tests": ["The form pays"],
            "risks": ["The service can be slow"],
            "cannot": null,
        }))
    }

    /// Whether the story is ready.
    pub fn judges(readiness: &str, reason: &str, questions: &[&str]) -> Self {
        Self::answers(json!({
            "readiness": readiness,
            "reason": reason,
            "parts": [],
            "questions": questions,
        }))
    }

    pub fn builds(adds: &'static str) -> Self {
        Self {
            adds,
            ..Self::answers(json!({ "cannot": null }))
        }
    }

    pub fn ends(end: StepEnd) -> Self {
        Self {
            adds: "",
            answer: None,
            end,
            is_lost: false,
            micro_dollars: None,
        }
    }
}

/// One that no rule of ours stops, and that can be read as a whole.
pub fn story() -> StoryDetails {
    let text = |text: &str| {
        vec![Block::Paragraph(vec![Span {
            text: text.into(),
            ..Span::default()
        }])]
    };
    let sample = samples::details();
    let comment = RichComment {
        text: text("Only Visa"),
        ..sample.comments[0].clone()
    };
    StoryDetails {
        description: text("Buyers can pay by card."),
        comments: vec![comment],
        older_comments: 0,
        comment_total: 1,
        comments_problem: None,
        ..sample
    }
}

/// Does one turn after the other, and keeps what it was told.
pub struct Team {
    turns: Mutex<VecDeque<Turn>>,
    jobs: Mutex<Vec<StepJob>>,
    /// What those do who check the story. After the last one, it is ready.
    pub checks: Mutex<VecDeque<Turn>>,
    /// What they were told.
    check_jobs: Mutex<Vec<StepJob>>,
    pub story: Mutex<Result<StoryDetails, Failure>>,
    pub means: Mutex<Result<Means, Failure>>,
    /// Jira gives no answer.
    pub is_silent: AtomicBool,
}

impl Team {
    pub fn new(turns: impl IntoIterator<Item = Turn>) -> Arc<Self> {
        let means = Means {
            choice: crate::agent::samples::job().choice,
            rules: LoopRules::default(),
            turns: 50,
            test: Some("just test".into()),
        };
        Arc::new(Self {
            turns: Mutex::new(turns.into_iter().collect()),
            jobs: Mutex::default(),
            checks: Mutex::default(),
            check_jobs: Mutex::default(),
            story: Mutex::new(Ok(story())),
            means: Mutex::new(Ok(means)),
            is_silent: AtomicBool::new(false),
        })
    }

    /// These come after the others.
    pub fn add_turns(&self, turns: impl IntoIterator<Item = Turn>) {
        self.turns.lock().expect("turns").extend(turns);
    }

    pub fn jobs(&self) -> Vec<StepJob> {
        self.jobs.lock().expect("jobs").clone()
    }

    pub fn check_jobs(&self) -> Vec<StepJob> {
        self.check_jobs.lock().expect("jobs").clone()
    }

    /// With these agents and the real words.
    pub fn in_place_of(self: &Arc<Self>, outside: Outside, world: &Arc<World>) -> Outside {
        let crew = Crew {
            team: self.clone(),
            world: world.clone(),
        };
        Outside {
            runner: Arc::new(crew),
            script: Arc::new(Words {
                sources: self.clone(),
                folders: outside.folders.clone(),
                book: outside.book.clone(),
                clock: outside.clock.clone(),
            }),
            ..outside
        }
    }

    pub fn change_story(&self, change: impl FnOnce(&mut StoryDetails)) {
        let mut story = self.story.lock().expect("a story");
        change(story.as_mut().expect("a story"));
    }
}

#[async_trait]
impl Sources for Team {
    async fn story(&self, _: &SavedWork) -> Result<Box<StoryDetails>, Failure> {
        if self.is_silent.load(Ordering::Relaxed) {
            std::future::pending::<()>().await;
        }
        self.story.lock().expect("a story").clone().map(Box::new)
    }

    async fn means(&self, _: &SavedWork) -> Result<Means, Failure> {
        self.means.lock().expect("means").clone()
    }
}

struct Crew {
    team: Arc<Team>,
    world: Arc<World>,
}

#[async_trait]
impl StepRunner for Crew {
    async fn run(
        &self,
        _: &WorkId,
        place: &AgentPlace,
        job: StepJob,
        _: CancellationToken,
    ) -> AgentEnd {
        let team = &self.team;
        let is_check = job.instructions.starts_with("Decide whether");
        let turn = if is_check {
            let turn = team.checks.lock().expect("checks").pop_front();
            turn.unwrap_or_else(|| Turn::judges("ready", "", &[]))
        } else {
            let turn = team.turns.lock().expect("turns").pop_front();
            turn.expect("nobody should ask an agent any more")
        };
        assert!(turn.adds.is_empty() || job.rights == Rights::Write);
        let jobs = if is_check {
            &team.check_jobs
        } else {
            &team.jobs
        };
        jobs.lock().expect("jobs").push(job);
        let branch = place.folder.to_str().expect("a branch");
        let _user = self.world.enter(branch);
        sleep(LONG).await;
        let mut truth = self.world.truth();
        let folder = truth.folders.get_mut(branch).expect("a folder");
        folder.files.push_str(turn.adds);
        let spent = Spent {
            seconds: LONG.as_secs(),
            turns: Some(3),
            micro_dollars: turn.micro_dollars,
            ..Spent::default()
        };
        let is_lost = turn.is_lost;
        AgentEnd {
            answer: turn.answer,
            spent,
            is_conversation_lost: is_lost,
            ..Act::ending(turn.end).end
        }
    }
}

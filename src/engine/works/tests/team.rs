//! Agents that get the real words, and a story that somebody can change meanwhile.

use std::collections::VecDeque;

use serde_json::{Value, json};

use super::*;
use crate::domain::{Block, RichComment, Span, StoryDetails, samples};
use crate::engine::works::outside::NoJob;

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
    /// Which folder those of `jobs` worked in, and with which files.
    pub seen: Mutex<Vec<(String, String)>>,
    pub story: Mutex<Result<StoryDetails, Failure>>,
    pub means: Mutex<Result<Means, Failure>>,
    /// How long Jira takes for its answer.
    pub story_takes: Mutex<Duration>,
    /// Jira gives no answer.
    pub is_silent: AtomicBool,
    /// GitHub shows a pull request, so the work goes on after its commit.
    has_pr: bool,
}

impl Team {
    pub fn new(turns: impl IntoIterator<Item = Turn>) -> Arc<Self> {
        Arc::new(Self::of(turns, false))
    }

    /// Whose work gets a pull request that is checked and reviewed.
    pub fn with_pr(turns: impl IntoIterator<Item = Turn>) -> Arc<Self> {
        Arc::new(Self::of(turns, true))
    }

    fn of(turns: impl IntoIterator<Item = Turn>, has_pr: bool) -> Self {
        let means = Means {
            choice: crate::agent::samples::job().choice,
            rules: LoopRules::default(),
            turns: 50,
            test: Some("just test".into()),
        };
        Self {
            turns: Mutex::new(turns.into_iter().collect()),
            jobs: Mutex::default(),
            seen: Mutex::default(),
            checks: Mutex::default(),
            check_jobs: Mutex::default(),
            story: Mutex::new(Ok(story())),
            means: Mutex::new(Ok(means)),
            story_takes: Mutex::default(),
            is_silent: AtomicBool::new(false),
            has_pr,
        }
    }

    pub fn change_rules(&self, change: impl FnOnce(&mut LoopRules)) {
        let mut means = self.means.lock().expect("means");
        change(&mut means.as_mut().expect("means").rules);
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
        let words = Words {
            sources: self.clone(),
            folders: outside.folders.clone(),
            book: outside.book.clone(),
            github: outside.github.clone(),
            clock: outside.clock.clone(),
        };
        let script: Arc<dyn Script> = if self.has_pr {
            let world = world.clone();
            Arc::new(WithPr { words, world })
        } else {
            Arc::new(words)
        };
        Outside {
            runner: Arc::new(crew),
            script,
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
        let time = *self.story_takes.lock().expect("a time");
        sleep(time).await;
        self.story.lock().expect("a story").clone().map(Box::new)
    }

    async fn means(&self, _: &SavedWork, _: Step) -> Result<Means, Failure> {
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
        let seen = (branch.to_string(), folder.files.clone());
        if !is_check {
            team.seen.lock().expect("seen").push(seen);
        }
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

/// The real words, with the parts of the world that they can't reach yet: the deeds, what
/// GitHub says, and what the writer is told about findings.
struct WithPr {
    words: Words,
    world: Arc<World>,
}

/// Without the findings, which the real words don't take yet.
fn without_findings(record: &StepRecord) -> StepRecord {
    let mut record = record.clone();
    let told = &mut record.before.told;
    told.retain(|point| !matches!(point, Open::Finding(_)));
    record
}

#[async_trait]
impl Judge for WithPr {
    async fn check(&self, saved: &SavedWork, record: &StepRecord) -> Result<FirstLook, Failure> {
        self.words.check(saved, record).await
    }

    async fn judged(
        &self,
        saved: &SavedWork,
        asked: &Asked,
        end: &AgentEnd,
        stop: &CancellationToken,
    ) -> Result<ReadyAnswer, Failure> {
        self.words.judged(saved, asked, end, stop).await
    }
}

#[async_trait]
impl Script for WithPr {
    fn program(&self, saved: &SavedWork, step: Step, settings: &Settings) -> String {
        self.words.program(saved, step, settings)
    }

    async fn job(&self, saved: &SavedWork, record: &StepRecord) -> Result<Assignment, NoJob> {
        self.words.job(saved, &without_findings(record)).await
    }

    /// A writer that says why it is `against` something rejects all findings.
    async fn read(
        &self,
        saved: &SavedWork,
        record: &StepRecord,
        given: Option<&review::Given>,
        end: &AgentEnd,
    ) -> Reading {
        let against = end.answer.as_ref().and_then(|it| it["against"].as_str());
        if let (Step::Fix, Some(why)) = (record.step, against) {
            let told = record.before.told.iter().cloned();
            let answers = told.map(|point| Answer {
                point,
                how: Settled::Rejected(why.into()),
            });
            return Reading::Built(answers.collect());
        }
        self.words.read(saved, record, given, end).await
    }

    async fn look_again(&self, saved: &SavedWork) -> Option<crate::store::ToldStory> {
        self.words.look_again(saved).await
    }

    async fn message(&self, saved: &SavedWork) -> Result<String, Failure> {
        self.words.message(saved).await
    }

    async fn deed(&self, saved: &SavedWork, record: &StepRecord) -> Result<LoopDeed, Failure> {
        self.world.deed(saved, record).await
    }

    async fn facts(&self, github: &dyn GitHub, saved: &SavedWork) -> Facts {
        let ours = self.words.facts(github, saved).await;
        Facts {
            findings: ours.findings,
            disputes: ours.disputes,
            unjudged: ours.unjudged,
            wants_review: ours.wants_review,
            ..self.world.facts(github, saved).await
        }
    }
}

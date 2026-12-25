//! What agents are told to build a story, and what their answers mean.
//!
//! Only our own words are instructions. The story, the guide of the repo, the output of
//! tests and also the orders of the user are data beside them.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use jiff::SignedDuration;
use serde_json::{Map, Value, json};

use super::outside::{Assignment, Book, Clock, Failure, Folders, Guide, Reading, Script};
use super::{build, commit, plan, test_run};
use crate::agent::live::story_data;
use crate::agent::{AgentEnd, Rights, StepJob, StepLimits, start_of};
use crate::ai::Choice;
use crate::clean::clean_lines;
use crate::domain::work::{Before, Facts, LoopRules, Open, PrState, Step, StepRecord};
use crate::domain::{Evidence, Fingerprint, Gap, Sha, StoryDetails};
use crate::ports::{GitHub, LoopDeed};
use crate::store::{NoteKind, SavedWork, StoreError, ToldStory};

const NOT_YET: &str = "This version of cruisectl can't do that yet";
/// How long nothing may move before an agent counts as stalled.
const QUIET: Duration = Duration::from_secs(10 * 60);
/// In bytes, of each file of the guide. An agent hardly keeps more in mind, and it can
/// read the rest in its folder.
const MOST_GUIDE: usize = 64 * 1024;
/// In characters. The user has to read it.
const MOST_QUESTION: usize = 4_000;

/// What changes while a work goes on, so it is asked anew for each step.
#[async_trait]
pub trait Sources: Send + Sync {
    /// The story as it is now.
    async fn story(&self, saved: &SavedWork) -> Result<Box<StoryDetails>, Failure>;

    /// What the settings say now.
    async fn means(&self, saved: &SavedWork) -> Result<Means, Failure>;
}

/// What a work may use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Means {
    pub choice: Choice,
    pub rules: LoopRules,
    /// For one step.
    pub turns: u32,
    /// The command for the tests.
    pub test: Option<String>,
}

pub struct Words {
    pub sources: Arc<dyn Sources>,
    pub folders: Arc<dyn Folders>,
    pub book: Arc<dyn Book>,
    pub clock: Arc<dyn Clock>,
}

/// The part of each answer that lets an agent say no.
pub(super) const CANNOT: &str = "`cannot`: usually `null`. If it can't be done honestly, for \
    example because only the user can decide something that the story leaves open, don't guess \
    and don't do something else instead. Then say here what is in the way or what you need to \
    know, in a few short sentences to the user.";

const FACTS: &str = "You work on one story of a software team. The current folder is a copy of \
    their repo, for this story alone. In `data` you find:\n\
    - `story`: the story as it is now. Its criteria say when it is done.\n\
    - `guide`: the rules of this repo for everybody who works in it, as its main branch has \
    them. Follow them as far as these instructions allow it.\n";
const HAS_TESTS: &str = "- `test_command`: the command that tests the files after you have \
    built the story. It runs in a copy of them without what Git ignores.\n";
const NO_TESTS: &str = "- `test_command`: `null`, since the user has set no command for tests. So \
    nobody runs them after you.\n";
const PLAN: &str = "- `plan`: the plan for the story. Follow it unless you find a mistake in it.\n";
const ORDERS: &str = "- `orders`: what the user who gave you the story wants from you since, the \
    oldest first. Do it as far as these instructions allow it.\n";
const FAILED_TESTS: &str = "- `failed_tests`: how the last run of the tests failed. Find the \
    reason, and repair it in the code.\n";
const LEFT_OUT: &str = "- `left_out`: what is missing in `data`.\n";
const HAS_CHANGED: &str = "The story has changed since you have read it last. Read it again, and \
    follow what it says now, also where the plan says something else.";

fn not_yet<T>() -> Result<T, Failure> {
    Err(Failure {
        why: NOT_YET.into(),
        again: false,
    })
}

/// Another try can give one.
pub(super) fn no_answer(why: &str) -> Reading {
    let why = why.into();
    Reading::Failed(Failure { why, again: true })
}

/// Why the agent can't go on, if it says so. It becomes a question to the user.
pub(super) fn cannot(answer: &Value) -> Option<String> {
    let why = clean_lines(answer["cannot"].as_str()?);
    let why = why.trim();
    let cut: String = why.chars().take(MOST_QUESTION).collect();
    let end = if cut.len() < why.len() { "…" } else { "" };
    (!why.is_empty()).then(|| format!("{cut}{end}"))
}

/// What the user wants, as far as this version can pass it on.
#[derive(Default)]
struct Wanted {
    orders: Vec<String>,
    has_undo: bool,
}

impl Wanted {
    fn of(told: &[Open]) -> Result<Self, Failure> {
        let mut wanted = Self::default();
        for open in told {
            match open {
                Open::Wish { text, .. } => wanted.orders.push(text.clone()),
                Open::Undo { .. } => wanted.has_undo = true,
                Open::Check { .. }
                | Open::Remark(_)
                | Open::Finding(_)
                | Open::Conflict(_)
                | Open::Weakened(_) => return not_yet(),
            }
        }
        Ok(wanted)
    }
}

/// The data of a job, and the words that explain it.
struct Briefing {
    data: Map<String, Value>,
    words: String,
    left_out: Vec<String>,
}

impl Briefing {
    fn new() -> Self {
        Self {
            data: Map::new(),
            words: FACTS.into(),
            left_out: Vec::new(),
        }
    }

    fn add(&mut self, name: &str, value: Value) {
        self.data.insert(name.into(), value);
    }

    fn explain(&mut self, name: &str, value: Value, words: &str) {
        self.add(name, value);
        self.words.push_str(words);
    }

    fn add_guide(&mut self, guide: Guide) {
        self.left_out.extend(guide.left_out);
        let mut files = Vec::new();
        for (file, text) in guide.files {
            let kept = start_of(&text, MOST_GUIDE);
            if kept.len() < text.len() {
                let what = format!("the end of {file}, which is too long");
                self.left_out.push(what);
            }
            files.push(json!({ "file": file, "text": kept }));
        }
        self.add("guide", files.into());
    }

    /// The instructions and the data.
    fn end(mut self, task: &str) -> (String, Value) {
        if !self.left_out.is_empty() {
            let left_out = json!(self.left_out);
            self.explain("left_out", left_out, LEFT_OUT);
        }
        (format!("{}\n{task}", self.words), self.data.into())
    }
}

impl Words {
    /// The plan, what the user wants and how the tests failed.
    async fn add_course(
        &self,
        briefing: &mut Briefing,
        saved: &SavedWork,
        step: Step,
        wanted: Wanted,
    ) -> Result<(), Failure> {
        let work = &saved.work;
        if step != Step::Plan {
            let steps = self
                .book
                .steps(work.id)
                .await
                .map_err(|error| unread(&error))?;
            match plan::newest(&steps.items) {
                Some(plan) => briefing.explain("plan", plan.into(), PLAN),
                None => briefing
                    .left_out
                    .push("the plan, which can't be read any more".into()),
            }
            let notes = self.book.notes(NoteKind::Proof, work.id).await;
            match test_run::failure(&notes.map_err(|error| unread(&error))?.items) {
                Ok(None) => {}
                Ok(Some(run)) => briefing.explain("failed_tests", run, FAILED_TESTS),
                Err(()) => {
                    let what = "what the last run of the tests said, which can't be read any more";
                    briefing.left_out.push(what.into());
                }
            }
        }
        if !wanted.orders.is_empty() {
            briefing.explain("orders", wanted.orders.into(), ORDERS);
        }
        if wanted.has_undo {
            let base = work.base.as_ref().map(|base| base.0.clone());
            briefing.add("base", base.into());
        }
        Ok(())
    }

    /// The story for a job, and what to remember of it.
    fn told(&self, saved: &SavedWork, story: &StoryDetails) -> (ToldStory, bool) {
        let print = Fingerprint::of_details(story);
        let before = saved.beside.told.as_ref();
        let has_changed = before.is_some_and(|before| !before.print.has_same_text(&print));
        let changed = if has_changed {
            Some(self.clock.now())
        } else {
            before.and_then(|before| before.changed)
        };
        let title = story.title.clone();
        let told = ToldStory {
            title,
            print,
            changed,
        };
        (told, has_changed)
    }
}

fn unread(error: &StoreError) -> Failure {
    Failure {
        why: error.to_string().trim_end_matches('.').into(),
        again: true,
    }
}

/// Of the work, for one step. The price is only what is left for all of them.
fn limits_of(means: &Means, saved: &SavedWork) -> StepLimits {
    let time = Duration::from_secs(means.rules.step_seconds);
    let left = saved.work.micro_dollars_left(&means.rules);
    // More than 4,000 dollars for one step are no limit any more.
    let left = f64::from(u32::try_from(left).unwrap_or(u32::MAX)) / 1e6;
    StepLimits {
        time,
        quiet: time.min(QUIET),
        turns: means.turns,
        dollars: Some(left),
    }
}

#[async_trait]
impl Script for Words {
    fn program(&self, saved: &SavedWork, _: Step) -> String {
        // The reviewer can be another one, but nobody reviews yet.
        saved.beside.agent.clone().unwrap_or_default()
    }

    async fn job(&self, saved: &SavedWork, record: &StepRecord) -> Result<Assignment, Failure> {
        let step = record.step;
        let Before {
            conversation: Some(conversation),
            told: open,
            ..
        } = &record.before
        else {
            return not_yet();
        };
        if !matches!(step, Step::Plan | Step::Build | Step::Fix) {
            return not_yet();
        }
        let wanted = Wanted::of(open)?;
        // Without a yes of the settings, nothing else is even read.
        let means = self.sources.means(saved).await?;
        let guide = self.folders.guide(&saved.work.place()).await?;
        let story = self.sources.story(saved).await?;
        let (told, has_changed) = self.told(saved, &story);

        let has_undo = wanted.has_undo;
        let mut briefing = Briefing::new();
        briefing.add("story", story_data(&story));
        briefing.add_guide(guide);
        let words = if means.test.is_some() {
            HAS_TESTS
        } else {
            NO_TESTS
        };
        briefing.explain("test_command", means.test.clone().into(), words);
        self.add_course(&mut briefing, saved, step, wanted).await?;
        let (mut task, shape) = match step {
            Step::Plan => (plan::task(), plan::shape()),
            _ => (build::task(has_undo), build::shape()),
        };
        if has_changed {
            task = format!("{HAS_CHANGED}\n\n{task}");
        }
        let (instructions, data) = briefing.end(&task);
        let limits = limits_of(&means, saved);
        Ok(Assignment {
            job: StepJob {
                choice: means.choice,
                conversation: *conversation,
                rights: if step == Step::Plan {
                    Rights::Read
                } else {
                    Rights::Write
                },
                instructions,
                data,
                shape: Some(shape),
                limits,
            },
            story: Some(told),
        })
    }

    async fn read(&self, _: &SavedWork, record: &StepRecord, end: &AgentEnd) -> Reading {
        let Some(answer) = &end.answer else {
            return no_answer("the agent gave no answer");
        };
        match record.step {
            Step::Plan => plan::read(answer),
            Step::Build | Step::Fix => build::read(answer),
            _ => Reading::Failed(Failure {
                why: NOT_YET.into(),
                again: false,
            }),
        }
    }

    async fn message(&self, saved: &SavedWork) -> Result<String, Failure> {
        Ok(commit::message(saved))
    }

    async fn deed(&self, _: &SavedWork, _: &StepRecord) -> Result<LoopDeed, Failure> {
        not_yet()
    }

    async fn facts(&self, _: &dyn GitHub, _: &SavedWork) -> Facts {
        let evidence = Evidence {
            head: Sha(String::new()),
            checks: Vec::new(),
            runs: None,
            required: Vec::new(),
            ai_remarks: Vec::new(),
            conflict: None,
            changed_checks: Vec::new(),
            gaps: vec![Gap::NotReadYet],
        };
        Facts {
            evidence,
            findings: None,
            weakened: Vec::new(),
            errors: Vec::new(),
            since_push: SignedDuration::ZERO,
            pr: PrState::Draft,
        }
    }
}

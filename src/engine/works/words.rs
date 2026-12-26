//! What agents are told to build a story, and what their answers mean.
//!
//! Only our own words are instructions. The story, the guide of the repo, the output of
//! tests and also the orders of the user are data beside them.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use jiff::{SignedDuration, Timestamp};
use serde_json::{Map, Value, json};
use tokio::time::timeout;

use super::build::{self, Undo};
use super::findings::{Findings, Standing};
use super::outside::{
    Assignment, Book, Clock, Failure, Folders, Given, Guide, NoJob, Reading, Script, Settings,
};
use super::{commit, fix, plan, review, test_run};
use crate::agent::live::story_data;
use crate::agent::{AgentEnd, Rights, StepJob, StepLimits, start_of};
use crate::ai::Choice;
use crate::clean::clean_lines;
use crate::domain::weakened::SeenChange;
use crate::domain::work::{Before, Facts, FixOrder, LoopRules, Open, PrState, Step, StepRecord};
use crate::domain::{Evidence, Fingerprint, Gap, RerunWhat, Sha, StoryDetails};
use crate::engine::log::Hidden;
use crate::ports::{GitHub, LoopDeed};
use crate::store::{NoteKind, SavedWork, StoreError, ToldStory};

const NOT_YET: &str = "This version of cruisectl can't do that yet";
/// How long nothing may move before an agent counts as stalled.
const QUIET: Duration = Duration::from_secs(10 * 60);
/// How long a push waits for the story.
const LOOK: Duration = Duration::from_secs(30);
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

    /// What the settings say now about this step.
    async fn means(&self, saved: &SavedWork, step: Step) -> Result<Means, Failure>;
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
    pub github: Arc<dyn GitHub>,
    pub clock: Arc<dyn Clock>,
    /// The logins that cruisectl knows.
    pub hidden: Hidden,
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
const OLD_PLAN: &str = "- `plan`: the plan for the story as it was before its last change. Where the \
    two differ, do what the story says.\n";
const ORDERS: &str = "- `orders`: what the user who gave you the story wants from you since, the \
    oldest first. Do it as far as these instructions allow it.\n";
const FAILED_TESTS: &str = "- `failed_tests`: how the last run of the tests failed. `blocked` \
    names what the sandbox kept from them, such as a server. Find the reason. If it is in the \
    code, repair it there. If it isn't, for example since a program is missing or a server is \
    blocked, change nothing for it, and say in `cannot` what is missing. Only the user can \
    allow or install it.\n";
const TO_UNDO: &str = "- `undo`: weakened checks that the user wants back: what happened to each, and \
    the texts before and after, if there are any. The end of a long text is cut off.\n";
const LEFT_OUT: &str = "- `left_out`: what is missing in `data`.\n";
const HAS_CHANGED: &str = "The story has changed since you have read it last. Read it again, and \
    follow what it says now.";
const HAS_BEGUN: &str = "This folder can already have files from an earlier try to build the \
    story, also some that are only half done. Look at them first, and go on from there.";
const HAS_BEGUN_FIX: &str = "This folder can already have changes from an earlier try, also some \
    that are only half done. Look at them first, and go on from there.";

pub(super) fn not_yet<T>() -> Result<T, Failure> {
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
struct Wanted {
    orders: Vec<String>,
    undo: Undo,
}

impl Wanted {
    fn of(told: &[Open], seen: Option<&[SeenChange]>, step: Step) -> Result<Self, Failure> {
        let undo = Undo::of(told, seen);
        let orders = Vec::new();
        let mut wanted = Self { orders, undo };
        for open in told {
            match open {
                Open::Wish { text, .. } => wanted.orders.push(text.clone()),
                Open::Undo { .. } => {}
                // The order of a fix tells them.
                _ if step == Step::Fix => {}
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
pub(super) struct Briefing {
    data: Map<String, Value>,
    words: String,
    pub left_out: Vec<String>,
}

impl Briefing {
    pub(super) fn new(facts: &str) -> Self {
        Self {
            data: Map::new(),
            words: facts.into(),
            left_out: Vec::new(),
        }
    }

    pub(super) fn add(&mut self, name: &str, value: Value) {
        self.data.insert(name.into(), value);
    }

    pub(super) fn explain(&mut self, name: &str, value: Value, words: &str) {
        self.add(name, value);
        self.words.push_str(words);
    }

    pub(super) fn add_order(&mut self, order: &FixOrder) {
        self.data.extend(order.data.clone());
        self.words.push_str(&order.explains);
    }

    pub(super) fn add_guide(&mut self, guide: Guide) {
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
    pub(super) fn end(mut self, task: &str) -> (String, Value) {
        if !self.left_out.is_empty() {
            let left_out = json!(self.left_out);
            self.explain("left_out", left_out, LEFT_OUT);
        }
        (format!("{}\n{task}", self.words), self.data.into())
    }
}

impl Words {
    /// The plan, what the user wants and how the tests failed. Returns whether files from an
    /// earlier try can be there. The story has last changed at `changed`.
    async fn add_course(
        &self,
        briefing: &mut Briefing,
        saved: &SavedWork,
        record: &StepRecord,
        wanted: &Wanted,
        changed: Option<Timestamp>,
    ) -> Result<bool, Failure> {
        let (work, step) = (&saved.work, record.step);
        let mut has_begun = false;
        if step != Step::Plan {
            let steps = self
                .book
                .steps(work.id)
                .await
                .map_err(|error| unread(&error))?;
            has_begun = build::has_begun(&steps.items, record.id);
            match plan::newest(&steps.items) {
                Some((plan, at)) => {
                    let is_old = changed.is_some_and(|changed| changed >= at);
                    let words = if is_old { OLD_PLAN } else { PLAN };
                    briefing.explain("plan", plan.into(), words);
                }
                None => briefing
                    .left_out
                    .push("the plan, which can't be read any more".into()),
            }
            let notes = self.book.notes(NoteKind::Proof, work.id).await;
            match test_run::failure(&notes.map_err(|error| unread(&error))?) {
                Ok(None) => {}
                Ok(Some(run)) => briefing.explain("failed_tests", run, FAILED_TESTS),
                Err(()) => {
                    let what = "what the last run of the tests said, which can't be read any more";
                    briefing.left_out.push(what.into());
                }
            }
        }
        if !wanted.orders.is_empty() {
            briefing.explain("orders", wanted.orders.clone().into(), ORDERS);
        }
        let undo = &wanted.undo;
        if undo.is_wanted {
            if !undo.checks.is_empty() {
                briefing.explain("undo", undo.checks.clone().into(), TO_UNDO);
            }
            if !undo.is_complete {
                let what = "some of the checks that the user wants back";
                briefing.left_out.push(what.into());
            }
            let base = work.base.as_ref().map(|base| base.0.clone());
            briefing.add("base", base.into());
        }
        Ok(has_begun)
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

pub(super) fn unread(error: &StoreError) -> Failure {
    Failure {
        why: error.to_string().trim_end_matches('.').into(),
        again: true,
    }
}

/// Of the work, for one step: never more than what is left for all of them. It is an error
/// if that is nothing, since an agent could take a zero for no limit.
pub(super) fn limits_of(means: &Means, saved: &SavedWork) -> Result<StepLimits, Failure> {
    let (work, rules) = (&saved.work, &means.rules);
    let nothing = |what: &str| Failure {
        why: format!("The settings leave no {what} for this work. Allow it more there"),
        again: false,
    };
    let time = work.seconds_left(rules).min(rules.step_seconds);
    if time == 0 {
        return Err(nothing("time"));
    }
    let time = Duration::from_secs(time);
    let left = work.micro_dollars_left(rules);
    if left == 0 {
        return Err(nothing("money"));
    }
    // More than 4,000 dollars for one step are no limit any more.
    let left = f64::from(u32::try_from(left).unwrap_or(u32::MAX)) / 1e6;
    Ok(StepLimits {
        time,
        quiet: time.min(QUIET),
        turns: means.turns,
        dollars: Some(left),
    })
}

#[async_trait]
impl Script for Words {
    fn program(&self, saved: &SavedWork, step: Step, settings: &Settings) -> String {
        let writer = saved.beside.agent.as_deref().unwrap_or_default();
        match step {
            Step::Review => settings.reviewer_of(&saved.work.repo, writer).into(),
            _ => writer.into(),
        }
    }

    async fn job(&self, saved: &SavedWork, record: &StepRecord) -> Result<Assignment, NoJob> {
        let step = record.step;
        let Before {
            conversation: Some(conversation),
            told: open,
            ..
        } = &record.before
        else {
            return Ok(not_yet()?);
        };
        if step == Step::Review {
            return self.review_job(saved, record, *conversation).await;
        }
        if !matches!(step, Step::Plan | Step::Build | Step::Fix) {
            return Ok(not_yet()?);
        }
        let wanted = Wanted::of(open, saved.beside.weakened.as_deref(), step)?;
        // Without a yes of the settings, nothing else is even read.
        let means = self.sources.means(saved, step).await?;
        limits_of(&means, saved)?;
        let guide = self.folders.guide(&saved.work.place()).await?;
        let story = self.sources.story(saved).await?;
        // The story can take minutes, and until then a check can have passed.
        let fix = if step == Step::Fix {
            let known = self.on_github(&saved.work, open).await?;
            Some(self.order(&saved.work, record, &story, &known).await?)
        } else {
            None
        };
        // The user can have changed the settings meanwhile too.
        let means = self.sources.means(saved, step).await?;
        let limits = limits_of(&means, saved)?;
        let (told, has_changed) = self.told(saved, &story);

        let mut briefing = Briefing::new(FACTS);
        briefing.add("story", story_data(&story));
        briefing.add_guide(guide);
        let words = if means.test.is_some() {
            HAS_TESTS
        } else {
            NO_TESTS
        };
        briefing.explain("test_command", means.test.clone().into(), words);
        let has_begun = self
            .add_course(&mut briefing, saved, record, &wanted, told.changed)
            .await?;
        let (mut task, shape) = match &fix {
            _ if step == Step::Plan => (plan::task(), plan::shape()),
            None => (build::task(&wanted.undo), build::shape()),
            Some(fix) => {
                briefing.add_order(&fix.text);
                (fix::task(fix, &wanted.undo), fix::shape())
            }
        };
        // That task says it already.
        let is_said = fix.as_ref().is_some_and(|fix| fix.is_left_over);
        if has_begun && !is_said {
            let words = if fix.is_some() {
                HAS_BEGUN_FIX
            } else {
                HAS_BEGUN
            };
            task = format!("{words}\n\n{task}");
        }
        if has_changed {
            task = format!("{HAS_CHANGED}\n\n{task}");
        }
        let (instructions, data) = briefing.end(&task);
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
            given: fix.map(|fix| Given::Fix(fix.given)),
        })
    }

    async fn read(
        &self,
        saved: &SavedWork,
        record: &StepRecord,
        given: Option<&Given>,
        end: &AgentEnd,
    ) -> Reading {
        if record.step == Step::Review {
            let given = match given {
                Some(Given::Review(given)) => Some(given),
                _ => None,
            };
            return review::read(given, record.attempt, end.answer.as_ref());
        }
        let Some(answer) = &end.answer else {
            return no_answer("the agent gave no answer");
        };
        match record.step {
            Step::Plan => plan::read(answer),
            Step::Build => build::read(answer),
            Step::Fix => {
                let given = match given {
                    Some(Given::Fix(given)) => Some(given),
                    _ => None,
                };
                self.read_fix(&saved.work, given, answer).await
            }
            _ => Reading::Failed(Failure {
                why: NOT_YET.into(),
                again: false,
            }),
        }
    }

    async fn look_again(&self, saved: &SavedWork) -> Option<ToldStory> {
        // A push hardly waits for it. Whoever reviews the change reads the story anyway.
        let story = timeout(LOOK, self.sources.story(saved)).await.ok()?.ok()?;
        let (now, has_changed) = self.told(saved, &story);
        let before = saved.beside.told.clone()?;
        // The next agent still has to hear of it.
        has_changed.then_some(ToldStory {
            changed: now.changed,
            ..before
        })
    }

    async fn message(&self, saved: &SavedWork) -> Result<String, Failure> {
        Ok(commit::message(saved))
    }

    async fn deed(&self, saved: &SavedWork, record: &StepRecord) -> Result<LoopDeed, Failure> {
        match record.step {
            Step::Rerun { run, attempt } => Ok(LoopDeed::Rerun {
                repo: saved.work.repo.clone(),
                run,
                attempt,
                // GitHub's docs name only failed jobs for the other way, and the run can be here
                // because it was cancelled.
                what: RerunWhat::All,
            }),
            _ => not_yet(),
        }
    }

    async fn facts(&self, _: &dyn GitHub, saved: &SavedWork) -> Facts {
        let work = &saved.work;
        let standing = match (
            self.book.notes(NoteKind::Finding, work.id).await,
            &work.pushed,
        ) {
            (Ok(notes), Some(head)) => Findings::of(&notes, work).standing(head),
            // As long as nobody can look, nobody has reviewed it.
            _ => Standing::default(),
        };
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
            findings: standing.findings,
            disputes: standing.disputes,
            unjudged: standing.unjudged,
            wants_review: standing.wants_review,
            weakened: Vec::new(),
            errors: Vec::new(),
            since_push: SignedDuration::ZERO,
            pr: PrState::Draft,
        }
    }
}

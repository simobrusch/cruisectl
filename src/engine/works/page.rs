//! A work as somebody sees it who opens it.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use tokio::time::timeout;
use uuid::Uuid;

use super::findings::Findings;
use super::outside::Failure;
use super::settle::to_settle;
use super::{GONE, Works, plan, test_run};
use crate::clean::{clean, clean_lines};
use crate::domain::work::{
    HowEnded, LimitKind, Merged, PastEnd, PastStep, SeenPlan, StepEnd, Unsettled, WorkId, WorkPage,
    Yield,
};
use crate::store::{Beside, Loaded, Note, NoteKind, StepLine, StepPart, StepResult};

/// Nobody reads more, and a work can go on for weeks.
const MOST_STEPS: usize = 100;
/// In characters, of what a step said at its end.
const MOST_WORDS: usize = 4_000;
/// In characters.
const MOST_PLAN: usize = 64 * 1024;

/// Somebody waits for the page.
const LONGEST_LOOK: Duration = Duration::from_secs(5);

const NO_FINDINGS: &str = "Some of what the review has found can't be read any more.";
const NO_TESTS: &str = "What the last run of the tests said can't be read any more.";

impl Works {
    /// All that is known about a work. An error is for the user.
    pub async fn page(&self, work: WorkId) -> Result<WorkPage, String> {
        let mut states = self.states().into_iter();
        let state = states.find(|state| state.saved.work.id == work);
        let saved = state.ok_or(GONE)?.saved;
        let folders = &self.hub.outside.folders;
        let place = saved.work.place();
        let look = timeout(LONGEST_LOOK, folders.path(&place));
        let folder = look.await.unwrap_or_else(|_| Err(slow()));
        let book = &self.hub.outside.book;
        let steps = book.steps(work).await.map_err(|error| error.to_string())?;
        let notes = book.notes(NoteKind::Proof, work).await;
        let notes = notes.map_err(|error| error.to_string())?;
        let findings = book.notes(NoteKind::Finding, work).await;
        let findings = findings.map_err(|error| error.to_string())?;
        let mut page = page(&saved.beside, steps, &notes);
        page.to_settle = to_settle(&saved, &findings);
        let asked = page.to_settle.as_ref().map(|asked| &asked.what);
        let is_dispute = matches!(asked, Some(Unsettled::Disputed(_)));
        if is_dispute && !Findings::of(&findings, &saved.work).is_complete {
            page.unread.push(NO_FINDINGS.into());
        }
        match folder {
            Ok(path) => page.folder = path.map(|path| clean(&path.to_string_lossy())),
            Err(failure) => {
                page.is_folder_unread = true;
                let why = clean(&failure.why);
                page.unread
                    .push(format!("Nobody could look for its work folder: {why}."));
            }
        }
        Ok(page)
    }
}

fn slow() -> Failure {
    Failure {
        why: "the disk takes too long".into(),
        again: true,
    }
}

fn page(beside: &Beside, steps: Loaded<StepLine>, notes: &Loaded<Note>) -> WorkPage {
    let told = beside.told.as_ref();
    let story_changed = told.and_then(|told| told.changed);
    let plan = plan::newest(&steps.items).map(|(text, at)| SeenPlan {
        text: start_of(&clean_lines(text), MOST_PLAN),
        at,
        is_old: story_changed.is_some_and(|changed| changed >= at),
    });
    let mut unread = steps.problems;
    let tests = test_run::seen(notes).unwrap_or_else(|()| {
        unread.push(NO_TESTS.into());
        None
    });
    let looks = empty_looks(&steps.items);
    let mut steps = past(steps.items);
    steps.retain(|step| !looks.contains(&step.id));
    let earlier = steps.len().saturating_sub(MOST_STEPS);
    steps.drain(..earlier);
    WorkPage {
        title: told.map(|told| clean(&told.title)),
        story_changed,
        steps,
        earlier,
        to_settle: None,
        plan,
        tests,
        folder: None,
        is_folder_unread: false,
        unread,
    }
}

/// Before a push and the like, there is a look whether it was done already. If it wasn't,
/// the user has nothing from that.
fn empty_looks(lines: &[StepLine]) -> HashSet<Uuid> {
    let mut looks = HashSet::new();
    let mut empty = HashSet::new();
    for line in lines {
        match &line.part {
            StepPart::Began(record) if record.attempt == 0 => {
                looks.insert(line.step);
            }
            StepPart::Ended {
                result: StepResult::NotDone,
                ..
            } if looks.contains(&line.step) => {
                empty.insert(line.step);
            }
            _ => {}
        }
    }
    empty
}

/// Each step once, in the order in which they began. What was seen of its end last counts.
fn past(lines: Vec<StepLine>) -> Vec<PastStep> {
    let mut steps: Vec<PastStep> = Vec::new();
    let mut places: HashMap<Uuid, usize> = HashMap::new();
    for line in lines {
        let known = places.get(&line.step).copied();
        match (line.part, known) {
            (StepPart::Began(record), None) => {
                places.insert(line.step, steps.len());
                steps.push(PastStep {
                    id: line.step,
                    step: record.step,
                    began: record.began,
                    end: None,
                });
            }
            (StepPart::Ended { result, spent, at }, Some(place)) => {
                let how = how_ended(result);
                steps[place].end = Some(PastEnd { at, how, spent });
            }
            // It goes on after a look, or nobody can read how it began.
            (StepPart::Began(_), Some(_)) | (StepPart::Ended { .. }, None) => {}
        }
    }
    steps
}

fn how_ended(result: StepResult) -> HowEnded {
    let failed = |why: &str| HowEnded::Failed(start_of(clean_lines(why).trim(), MOST_WORDS));
    match result {
        StepResult::Said(StepEnd::Done(what)) | StepResult::Seen(what) => what_it_found(&what),
        StepResult::Said(StepEnd::Failed { why, .. }) => failed(&why),
        StepResult::Said(StepEnd::Limit(kind)) => failed(match kind {
            LimitKind::Time => "it reached its time limit",
            LimitKind::Turns => "it reached its turn limit",
            LimitKind::Price => "it reached its price limit",
        }),
        StepResult::Said(StepEnd::UsageLimit { .. }) => {
            failed("the usage limit of the agent was reached")
        }
        StepResult::Said(StepEnd::Unreachable) => failed("GitHub gave no answer"),
        StepResult::Said(StepEnd::Login(_)) => failed("the agent needed a login"),
        StepResult::Said(StepEnd::GaveUp(words)) => failed(&format!("the agent gave up: {words}")),
        StepResult::Said(StepEnd::Stalled) => failed("nothing moved for too long"),
        StepResult::Said(StepEnd::Stopped) => failed("it was stopped"),
        StepResult::NotDone => failed("it was cut short and did nothing"),
        StepResult::ForeignCommit => {
            HowEnded::Found("the branch on GitHub has a commit that isn't from here".into())
        }
        StepResult::ClosedPr(pr) => {
            HowEnded::Found(clean(&format!("{pr} is closed or merged already")))
        }
        StepResult::Unknown => HowEnded::Unknown,
    }
}

fn what_it_found(what: &Yield) -> HowEnded {
    match what {
        Yield::Tested { passed: false, .. } => HowEnded::Found("the tests failed".into()),
        Yield::Inspected(checks) if !checks.is_empty() => HowEnded::Found(match checks.len() {
            1 => "1 weakened check".into(),
            number => format!("{number} weakened checks"),
        }),
        Yield::MergedMain(Merged::Conflict { files, .. }) => {
            let files = clean(&files.join(", "));
            HowEnded::Found(start_of(&format!("conflicts in {files}"), MOST_WORDS))
        }
        _ => HowEnded::Done,
    }
}

fn start_of(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.into(),
    }
}

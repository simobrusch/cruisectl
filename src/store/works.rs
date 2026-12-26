//! The works of the automatic loop, their steps and the order in which they
//! start. All of it is the user's own: nobody else has it, so nothing empties
//! these tables, not even a logout.

use std::fmt;

use jiff::Timestamp;
use rusqlite::{Row, Transaction};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{Loaded, Store, StoreError};
use crate::agent::PriceBefore;
use crate::domain::weakened::{Agreed, SeenChange, WeakId};
use crate::domain::work::{
    CheckWord, Conversation, RunNotes, Spent, Step, StepEnd, StepRecord, Work, WorkId, WorkPlace,
    Yield,
};
use crate::domain::{Fingerprint, JiraAccount, PrId, ReadyRecord, Sha, StoryKey};

mod beside;
mod notes;
#[cfg(test)]
pub(crate) mod tests;

use beside::Lost;
pub use notes::{Note, NoteKind};

const STEPS: [&str; 2] = ["entry about a step", "entries about steps"];
const READY: [&str; 2] = [
    "answer whether a story is ready",
    "answers whether stories are ready",
];

/// A work with what the engine has to know besides.
#[derive(Clone, PartialEq, Eq)]
pub struct SavedWork {
    pub work: Work,
    pub beside: Beside,
}

/// Its texts come from stories, agents and repos, so they must not get into a log.
impl fmt::Debug for SavedWork {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SavedWork")
            .field("id", &self.work.id)
            .field("phase", &self.work.phase)
            .finish_non_exhaustive()
    }
}

/// The loop decides nothing with this. If a part is missing, it is unknown.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Beside {
    /// Whose story it is. Another site can have a story with the same key.
    pub account: Option<JiraAccount>,
    /// The program that the user chose, as it is called in a terminal.
    pub agent: Option<String>,
    /// The ID of the GitHub login that the user saw when they started it, or that they
    /// let it go on with later. It acts for nobody else.
    pub me: Option<String>,
    /// The logins that it acted for before. What they have sent is its own too.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub earlier: Vec<String>,
    /// What conversations had cost before their next run. See
    /// [`Beside::price_before`].
    pub prices: Vec<(Uuid, PriceBefore)>,
    /// The deed that was sent last, or is about to be.
    pub sent: Option<SentDeed>,
    pub last_run: Option<RunNotes>,
    /// The story as an agent has read it last.
    pub told: Option<ToldStory>,
    /// The weakened checks as the newest inspection has found them. The work itself
    /// only knows their IDs. `None` if nobody knows them, which isn't the same as none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weakened: Option<Vec<SeenChange>>,
    /// The last check whether the story is ready.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<StoryCheck>,
}

/// What was checked before the plan, and what the user said to that.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoryCheck {
    /// The story as it was then. `None` if nobody could read it.
    pub story: Option<Fingerprint>,
    /// `None` if the story was ready, or as long as the user hasn't answered.
    pub word: Option<CheckWord>,
    /// What the work had used up when this check began, which can take several tries.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<Spent>,
}

impl StoryCheck {
    /// Whether the story that counted as ready had another text. Once the user has spoken,
    /// their word counts.
    pub fn is_outdated(&self, now: &Fingerprint) -> bool {
        let is_other = |then: &Fingerprint| !then.has_same_text(now);
        self.word.is_none() && self.story.as_ref().is_some_and(is_other)
    }
}

/// The place of a work of which nobody knows how far it came, or if it is over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LostWork {
    pub repo: String,
    pub branch: String,
}

/// What an agent was told about its story, which can change in Jira meanwhile.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToldStory {
    pub title: String,
    pub print: Fingerprint,
    /// When we saw last that somebody had changed it since the agent read it. The agent
    /// was told so then, and the user has to hear it too.
    #[serde(default)]
    pub changed: Option<Timestamp>,
}

/// Without the title, which is confidential.
impl fmt::Debug for ToldStory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ToldStory")
            .field("print", &self.print)
            .field("changed", &self.changed)
            .finish_non_exhaustive()
    }
}

impl Beside {
    /// What to compare the price of the next run with.
    pub fn price_before(&self, conversation: &Conversation) -> PriceBefore {
        if !conversation.is_started {
            return PriceBefore::New;
        }
        let mut known = self.prices.iter();
        let known = known.find(|(id, _)| *id == conversation.id);
        known.map_or(PriceBefore::Unknown, |(_, price)| *price)
    }

    /// From now on it acts for this login.
    pub fn act_for(&mut self, me: &str) {
        self.earlier.extend(self.me.replace(me.into()));
        self.earlier.sort_unstable();
        self.earlier.dedup();
        self.earlier.retain(|earlier| earlier != me);
    }

    /// Notes the yes of the user to these weakened checks.
    pub fn agree(&mut self, checks: &[WeakId], agreed: &Agreed) {
        for seen in self.weakened.iter_mut().flatten() {
            if checks.contains(seen.change.id()) {
                seen.agreed = Some(agreed.clone());
            }
        }
    }

    /// Whether the texts of all these weakened checks are there.
    pub fn knows(&self, checks: &[WeakId]) -> bool {
        let is_there = |id: &WeakId| {
            let mut seen = self.weakened.iter().flatten();
            seen.any(|seen| seen.change.id() == id)
        };
        checks.iter().all(is_there)
    }

    pub fn set_price(&mut self, conversation: Uuid, price: PriceBefore) {
        self.prices.retain(|(id, _)| *id != conversation);
        self.prices.push((conversation, price));
    }
}

/// How to find a deed again whose answer got lost.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentDeed {
    pub step: Step,
    /// The newest commit then.
    pub head: Option<Sha>,
    /// By the clock of GitHub. `None` if nobody knew its time.
    pub since: Option<Timestamp>,
}

/// An entry about a step. There is one when it begins and one when it ends.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepLine {
    pub step: Uuid,
    pub part: StepPart,
}

/// Without the texts of the agent.
impl fmt::Debug for StepLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut line = f.debug_struct("StepLine");
        line.field("id", &self.step);
        match &self.part {
            StepPart::Began(record) => line.field("began", &record.step),
            StepPart::Ended { at, .. } => line.field("ended", at),
        };
        line.finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StepPart {
    Began(Box<StepRecord>),
    Ended {
        result: StepResult,
        /// `None` if nobody knows.
        #[serde(default)]
        spent: Option<Spent>,
        at: Timestamp,
    },
}

impl StepPart {
    fn name(&self) -> &'static str {
        match self {
            Self::Began(_) => "began",
            Self::Ended { .. } => "ended",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StepResult {
    /// As it was told when the step ended.
    Said(StepEnd),
    /// What a later look has shown.
    Seen(Yield),
    NotDone,
    ForeignCommit,
    ClosedPr(PrId),
    /// The work was over before anybody could tell.
    Unknown,
}

/// Whether an agent can start on a story of this site.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedReady {
    pub site: String,
    pub story: StoryKey,
    pub record: ReadyRecord,
}

impl Store {
    /// Saves the work together with what happened to its steps, or nothing.
    pub fn save_work(&mut self, saved: &SavedWork, lines: &[StepLine]) -> Result<(), StoreError> {
        self.save_work_with(saved, lines, &[])
    }

    /// The same with what a step has given besides.
    pub fn save_work_with(
        &mut self,
        saved: &SavedWork,
        lines: &[StepLine],
        notes: &[(NoteKind, Note)],
    ) -> Result<(), StoreError> {
        let id = saved.work.id.0.to_string();
        let tx = self.conn.transaction()?;
        put_work(&tx, &id, saved)?;
        for line in lines {
            let json = serde_json::to_string(line)?;
            let sql = "INSERT INTO work_steps (work, step, part, json) VALUES (?1, ?2, ?3, ?4)";
            let step = line.step.to_string();
            tx.execute(sql, (&id, step, line.part.name(), json))?;
        }
        for (kind, note) in notes {
            notes::put(&tx, *kind, &id, note)?;
        }
        Ok(tx.commit()?)
    }

    /// In the order in which they were saved first. A work of which a part can't
    /// be read is a question to the user.
    pub fn works(&self) -> Result<Loaded<SavedWork>, StoreError> {
        let sql = "SELECT id, story, repo, branch, work, beside FROM works ORDER BY rowid";
        let mut query = self.conn.prepare(sql)?;
        let mut rows = query.query([])?;
        let (mut items, mut skipped) = (Vec::new(), 0);
        let mut lost = Lost::default();
        while let Some(row) = rows.next()? {
            let Some(place) = place(row)? else {
                skipped += 1;
                continue;
            };
            let work = Work::read(&place, &text(row, 4)?);
            let beside = Beside::read(&text(row, 5)?, &mut lost);
            items.push(SavedWork { work, beside });
        }
        let skipped = (skipped > 0).then(|| {
            let was = if skipped == 1 { "it was" } else { "they were" };
            format!("Could not read {}, so {was} skipped.", works(skipped))
        });
        let problems = skipped.into_iter().chain(lost.problems()).collect();
        Ok(Loaded { items, problems })
    }

    /// Where the works are that [`Self::works`] skips.
    pub fn lost_works(&self) -> Result<Vec<LostWork>, StoreError> {
        let sql = "SELECT id, story, repo, branch FROM works";
        let mut query = self.conn.prepare(sql)?;
        let mut rows = query.query([])?;
        let mut lost = Vec::new();
        while let Some(row) = rows.next()? {
            if place(row)?.is_none() {
                let (repo, branch) = (text(row, 2)?, text(row, 3)?);
                lost.push(LostWork { repo, branch });
            }
        }
        Ok(lost)
    }

    /// Deletes a work with its notes. Its steps stay, since nothing deletes those.
    pub fn forget_work(&mut self, work: WorkId) -> Result<(), StoreError> {
        let id = work.0.to_string();
        let tx = self.conn.transaction()?;
        notes::delete_all(&tx, &id)?;
        tx.execute("DELETE FROM works WHERE id = ?1", [id])?;
        Ok(tx.commit()?)
    }

    /// The steps of a work, the oldest first.
    pub fn work_steps(&self, work: WorkId) -> Result<Loaded<StepLine>, StoreError> {
        let sql = "SELECT json FROM work_steps WHERE work = ?1 ORDER BY seq";
        let mut query = self.conn.prepare(sql)?;
        Loaded::from_rows(query.query([work.0.to_string()])?, STEPS)
    }

    pub fn save_ready(&mut self, ready: &SavedReady) -> Result<(), StoreError> {
        let json = serde_json::to_string(ready)?;
        let sql = "INSERT INTO ready (site, story, json) VALUES (?1, ?2, ?3)
            ON CONFLICT (site, story) DO UPDATE SET json = ?3";
        let site = ready.site.to_ascii_lowercase();
        self.conn.execute(sql, (site, &ready.story.0, json))?;
        Ok(())
    }

    /// What is saved about this story. An entry that can't be read counts as none, so that
    /// the story is checked anew.
    pub fn ready_record(
        &self,
        site: &str,
        story: &StoryKey,
    ) -> Result<Option<ReadyRecord>, StoreError> {
        let sql = "SELECT json FROM ready WHERE site = ?1 AND story = ?2";
        let mut query = self.conn.prepare(sql)?;
        let rows = query.query((site.to_ascii_lowercase(), &story.0))?;
        let found: Loaded<SavedReady> = Loaded::from_rows(rows, READY)?;
        Ok(found.items.into_iter().next().map(|saved| saved.record))
    }

    /// Of all sites.
    pub fn ready_records(&self) -> Result<Loaded<SavedReady>, StoreError> {
        let sql = "SELECT json FROM ready ORDER BY rowid";
        let mut query = self.conn.prepare(sql)?;
        Loaded::from_rows(query.query([])?, READY)
    }

    /// Replaces the whole order in which the user wants new works to start.
    pub fn save_queue(&mut self, queue: &[WorkId]) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM queue", [])?;
        for work in queue {
            let sql = "INSERT INTO queue (work) VALUES (?1)";
            tx.execute(sql, [work.0.to_string()])?;
        }
        Ok(tx.commit()?)
    }

    pub fn queue(&self) -> Result<Loaded<WorkId>, StoreError> {
        let sql = "SELECT work FROM queue ORDER BY place";
        let mut query = self.conn.prepare(sql)?;
        let mut rows = query.query([])?;
        let (mut items, mut skipped) = (Vec::new(), 0);
        while let Some(row) = rows.next()? {
            match Uuid::parse_str(&text(row, 0)?) {
                Ok(id) => items.push(WorkId(id)),
                Err(_) => skipped += 1,
            }
        }
        let problem = match skipped {
            0 => None,
            1 => Some("Could not read 1 place in the queue, so it was skipped.".into()),
            _ => Some(format!(
                "Could not read {skipped} places in the queue, so they were skipped."
            )),
        };
        let problems = problem.into_iter().collect();
        Ok(Loaded { items, problems })
    }
}

fn put_work(tx: &Transaction<'_>, id: &str, saved: &SavedWork) -> Result<(), StoreError> {
    let sql = "INSERT INTO works (id, story, repo, branch, work, beside)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6)
        ON CONFLICT (id) DO UPDATE
        SET story = ?2, repo = ?3, branch = ?4, work = ?5, beside = ?6";
    let work = &saved.work;
    let json = serde_json::to_string(work)?;
    let beside = serde_json::to_string(&saved.beside)?;
    let place = (&work.story.0, &work.repo, &work.branch);
    tx.execute(sql, (id, place.0, place.1, place.2, json, beside))?;
    Ok(())
}

/// `None` if nobody can tell which work it is.
fn place(row: &Row<'_>) -> Result<Option<WorkPlace>, StoreError> {
    let id = Uuid::parse_str(&text(row, 0)?).ok();
    let (story, repo, branch) = (text(row, 1)?, text(row, 2)?, text(row, 3)?);
    Ok(id.map(|id| WorkPlace {
        id: WorkId(id),
        story: StoryKey(story),
        repo,
        branch,
    }))
}

/// Anything but text is damage, and reads as nothing.
fn text(row: &Row<'_>, column: usize) -> Result<String, StoreError> {
    let text = row.get_ref(column)?.as_str().unwrap_or_default();
    Ok(text.into())
}

fn works(count: usize) -> String {
    let what = if count == 1 { "work" } else { "works" };
    format!("{count} {what}")
}

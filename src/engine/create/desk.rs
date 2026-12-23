//! The drafts of the user, and the disk that keeps them.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use tokio::sync::Mutex;
use tokio::task::{JoinHandle, spawn_blocking};
use tokio::time::{Instant, timeout};
use uuid::Uuid;

use super::keep::Written;
use crate::config::Config;
use crate::domain::{JiraAccount, StoryInput, StoryKey, Unsaved, UnsavedStage};
use crate::engine::text::{REPORT, SLOW_DISK};
use crate::story_draft::{
    Draft, DraftStage, DraftStore, Finished, Sources, Template, TemplateFile,
};

/// How long the disk may take.
pub(super) const DISK_LIMIT: Duration = Duration::from_secs(15);
/// How long a new story may stay beside the board. By then Jira's lists have it,
/// or the board leaves it out.
pub(super) const LAG: Duration = Duration::from_secs(2 * 60);

/// Where drafts and templates are.
pub struct Desk {
    pub(super) store: DraftStore,
    /// `None` in the demo, which has nothing to do with the user's settings.
    settings: Option<PathBuf>,
    /// Held by whoever finds drafts for the texts of closed windows.
    pub(super) gathering: Mutex<()>,
}

impl Desk {
    pub fn new(store: DraftStore, settings: Option<PathBuf>) -> Self {
        Self {
            store,
            settings,
            gathering: Mutex::default(),
        }
    }

    /// The template of a work type, and what is wrong with it.
    pub(super) async fn template(
        &self,
        project: &str,
        kind: &str,
        jira: Option<String>,
    ) -> Result<(Template, Vec<String>), String> {
        let settings = self.settings.clone();
        let (project, kind) = (project.to_string(), kind.to_string());
        on_disk(move || {
            let (config, unread) = match settings.as_deref().map(Config::load) {
                Some(Ok(config)) => (Some(config), None),
                Some(Err(problems)) => {
                    let first = problems.first().map(ToString::to_string);
                    let why = first.unwrap_or_default();
                    (
                        None,
                        Some(format!(
                            "The settings have a mistake, so their templates aren't used: {why}"
                        )),
                    )
                }
                None => (None, None),
            };
            let file = config.and_then(|config| TemplateFile::find(&config, &project, &kind));
            let sources = Sources {
                file: file.as_ref(),
                jira: jira.as_deref(),
            };
            let (template, problems) = Template::load(&kind, &sources);
            let problems = problems.iter().map(ToString::to_string);
            (template, unread.into_iter().chain(problems).collect())
        })
        .await
    }
}

/// Does something that blocks. A disk that hangs must not hold up the story for
/// good.
pub(super) async fn on_disk<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    match timeout(DISK_LIMIT, spawn_blocking(work)).await {
        Ok(Ok(result)) => Ok(result),
        Ok(Err(_)) => Err(REPORT.into()),
        Err(_) => Err(SLOW_DISK.into()),
    }
}

/// Whether someone looks for a story whose answer got lost.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Search {
    Off,
    Once,
    /// Several times. If Jira answers, the look at this time settles it.
    Until(Timestamp),
}

/// One story in the making.
pub struct Entry {
    pub draft: Draft,
    /// The text of the template, as long as we know it.
    pub template: Option<String>,
    /// Whether the user typed something, so that it is on disk.
    pub is_kept: bool,
    pub is_sending: bool,
    pub search: Search,
    /// A save that nobody waits for any more, but that may still work.
    pub late: Option<JoinHandle<Written>>,
    /// Held by whoever saves or sends it.
    pub turn: Arc<Mutex<()>>,
}

impl Entry {
    pub fn new(draft: Draft, template: Option<String>) -> Self {
        Self {
            draft,
            template,
            is_kept: false,
            is_sending: false,
            search: Search::Off,
            late: None,
            turn: Arc::default(),
        }
    }

    fn stage(&self) -> UnsavedStage {
        match &self.draft.stage {
            _ if self.is_sending => UnsavedStage::Saving,
            DraftStage::Writing => UnsavedStage::Writing,
            DraftStage::Sent => UnsavedStage::Unclear,
            DraftStage::Refused(why) => UnsavedStage::Refused(why.clone()),
            DraftStage::Missing => UnsavedStage::NotFound,
        }
    }
}

/// All stories in the making, of all accounts.
#[derive(Default)]
pub struct Entries {
    pub open: Vec<Entry>,
    /// Drafts that are stories now. A window may still have them open.
    pub finished: Vec<Finished>,
    /// Stories that Jira has and the board doesn't show yet.
    arriving: Vec<(Option<JiraAccount>, Unsaved, Instant)>,
}

impl Entries {
    pub fn find(&mut self, id: Uuid, account: Option<&JiraAccount>) -> Option<&mut Entry> {
        let is_it =
            |entry: &&mut Entry| entry.draft.id == id && entry.draft.account.as_ref() == account;
        self.open.iter_mut().find(is_it)
    }

    pub fn remove(&mut self, id: Uuid) {
        self.open.retain(|entry| entry.draft.id != id);
    }

    /// The draft became this story.
    pub fn arrive(&mut self, draft: &Draft, key: StoryKey) {
        let story = Unsaved {
            stage: UnsavedStage::Created(key),
            ..shown(draft, UnsavedStage::Saving)
        };
        self.remove(draft.id);
        let account = draft.account.clone();
        self.arriving.push((account, story, Instant::now()));
    }

    /// What the user sees, without the stories that are on the board.
    pub fn shown(
        &self,
        account: Option<&JiraAccount>,
        has: impl Fn(&StoryKey) -> bool,
    ) -> Vec<Unsaved> {
        let is_mine = |entry: &&Entry| {
            (entry.is_kept || entry.is_sending) && entry.draft.account.as_ref() == account
        };
        let written = self.open.iter().filter(is_mine);
        let written = written.map(|entry| Unsaved {
            sought_until: match entry.search {
                Search::Until(end) => Some(end),
                Search::Off | Search::Once => None,
            },
            ..shown(&entry.draft, entry.stage())
        });
        let arriving = self.arriving.iter().filter(|(owner, story, since)| {
            let is_there = matches!(&story.stage, UnsavedStage::Created(key) if has(key));
            owner.as_ref() == account && !is_there && since.elapsed() < LAG
        });
        let arriving = arriving.map(|(_, story, _)| story.clone());
        written.chain(arriving).collect()
    }

    /// How many drafts wait until the user has another account or board.
    pub fn elsewhere(&self, account: Option<&JiraAccount>) -> usize {
        let is_other = |entry: &&Entry| entry.is_kept && entry.draft.account.as_ref() != account;
        self.open.iter().filter(is_other).count()
    }

    pub fn forget_old(&mut self) {
        self.arriving.retain(|(_, _, since)| since.elapsed() < LAG);
    }
}

fn shown(draft: &Draft, stage: UnsavedStage) -> Unsaved {
    Unsaved {
        id: draft.id,
        project: draft.project.clone(),
        kind: draft.kind.clone(),
        title: draft.title.clone(),
        sprint: draft.sprint,
        estimate: draft.estimate,
        stage,
        sought_until: None,
    }
}

pub(super) fn input(draft: &Draft) -> StoryInput {
    StoryInput {
        project: draft.project.clone(),
        kind: draft.kind.clone(),
        title: draft.title.clone(),
        text: draft.text.clone(),
        fields: draft.fields.clone(),
        estimate: draft.estimate,
        sprint: draft.sprint,
    }
}

/// The draft with what the user typed.
pub(super) fn with_input(draft: &Draft, input: &StoryInput) -> Draft {
    let (input, mut draft) = (input.clone(), draft.clone());
    draft.project = input.project;
    draft.kind = input.kind;
    draft.title = input.title;
    draft.text = input.text;
    draft.fields = input.fields;
    draft.estimate = input.estimate;
    draft.sprint = input.sprint;
    draft
}

pub(super) fn at_stage(draft: &Draft, stage: DraftStage) -> Draft {
    let mut draft = draft.clone();
    draft.stage = stage;
    draft
}

/// What the user should know about the text before it is sent.
pub(super) fn remarks(draft: &Draft) -> Vec<String> {
    let problems = draft.problems().into_iter();
    let problems = problems.map(|one| format!("Line {}: {}", one.line, one.message));
    let empty = draft.empty_sections().join(", ");
    let empty = (!empty.is_empty()).then(|| format!("Still empty: {empty}."));
    problems.chain(empty).collect()
}

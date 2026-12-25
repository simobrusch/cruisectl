//! The drafts of the user, and the disk that keeps them.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use tokio::sync::Mutex;
use tokio::task::spawn_blocking;
use tokio::time::{Instant, timeout};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::ai::{AiDesk, Look};
use super::keep::Late;
use crate::ai::Programs;
use crate::config::Config;
use crate::domain::{JiraAccount, KnownText, StoryInput, StoryKey, Unsaved, UnsavedStage, in_line};
use crate::engine::text::{REPORT, SLOW_DISK};
use crate::story_draft::{
    Draft, DraftStage, DraftStore, EditStore, Finished, PostStore, Sources, Template, TemplateFile,
};

/// How long the disk may take.
pub(in crate::engine) const DISK_LIMIT: Duration = Duration::from_secs(15);
/// How long a new story may stay beside the board. By then Jira's lists have it,
/// or the board leaves it out.
pub(super) const LAG: Duration = Duration::from_secs(2 * 60);

/// Where drafts and templates are.
pub struct Desk {
    pub(in crate::engine) store: DraftStore,
    pub(in crate::engine) edits: EditStore,
    pub(in crate::engine) posts: PostStore,
    /// `None` in the demo, which has nothing to do with the user's settings.
    pub(super) settings: Option<PathBuf>,
    /// `None` where no AI can write stories.
    pub(super) ai: Option<AiDesk>,
    /// Held by whoever finds drafts for the texts of closed windows.
    pub(super) gathering: Mutex<()>,
}

impl Desk {
    pub fn new(store: DraftStore, settings: Option<PathBuf>) -> Self {
        Self {
            edits: store.edits(),
            posts: store.posts().clone(),
            store,
            settings,
            ai: None,
            gathering: Mutex::default(),
        }
    }

    /// These programs write stories from now on. `consents` is the file with what
    /// the user agreed to.
    #[must_use]
    pub fn with_ai(self, programs: Arc<dyn Programs>, consents: PathBuf) -> Self {
        Self {
            ai: Some(AiDesk::new(programs, consents)),
            ..self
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
pub(in crate::engine) async fn on_disk<T: Send + 'static>(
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

/// An AI program that writes a story now.
pub struct AiRun {
    pub cancel: CancellationToken,
    /// Why it was cancelled.
    pub stopped: Option<&'static str>,
}

/// One story in the making.
pub struct Entry {
    pub draft: Draft,
    /// The text of the template, as long as we know it.
    pub template: Option<String>,
    /// The text of the editor that it began with. Its words come from there, so
    /// nobody needs that one any more.
    pub made_from: Option<KnownText>,
    /// Whether the user typed something, so that it is on disk.
    pub is_kept: bool,
    pub is_sending: bool,
    /// Whoever takes this out decides what becomes of the story: nobody can stop
    /// it any more.
    pub ai: Option<AiRun>,
    pub search: Search,
    /// The next step has to wait for this one.
    pub late: Option<Late>,
    /// Whether that step waits for a removal that came late.
    pub is_going: bool,
    /// Held by whoever saves or sends it.
    pub turn: Arc<Mutex<()>>,
}

impl Entry {
    pub fn new(draft: Draft, template: Option<String>) -> Self {
        Self {
            draft,
            template,
            made_from: None,
            is_kept: false,
            is_sending: false,
            ai: None,
            search: Search::Off,
            late: None,
            is_going: false,
            turn: Arc::default(),
        }
    }

    /// Whether the disk has these words, and nothing takes them away.
    pub fn is_on_disk(&self) -> bool {
        let is_going = self.is_going || matches!(self.late, Some(Late::Removal(_)));
        self.draft.is_unchanged() && !is_going
    }

    fn stage(&self) -> UnsavedStage {
        match &self.draft.stage {
            _ if self.is_sending => UnsavedStage::Saving,
            _ if self.ai.is_some() => {
                let program = self.draft.ai.as_ref().map(|ai| ai.program.clone());
                UnsavedStage::AiWrites(program.unwrap_or_default())
            }
            DraftStage::Writing => match self.draft.ai_reason() {
                Some(why) => UnsavedStage::AiStopped(in_line(why)),
                None => UnsavedStage::Writing,
            },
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
    /// The texts of the editor that these began with.
    used: Vec<KnownText>,
    /// Whether `finished` may lack some, because the disk didn't give them.
    pub is_unread: bool,
    /// Whether the disk lacks something of `finished`.
    pub is_behind: bool,
    /// Drafts of earlier tries that a new one took the place of. A window may still
    /// have them open.
    pub replaced: Vec<Draft>,
    /// Stories that Jira has and the board doesn't show yet.
    arriving: Vec<(Option<JiraAccount>, Unsaved, Instant)>,
    /// Those that look for missing stories now.
    pub looks: Vec<Look>,
    /// Whether the engine ends, so that no AI may start any more.
    pub is_closing: bool,
}

impl Entries {
    pub fn find(&mut self, id: Uuid, account: Option<&JiraAccount>) -> Option<&mut Entry> {
        let is_it =
            |entry: &&mut Entry| entry.draft.id == id && entry.draft.account.as_ref() == account;
        self.open.iter_mut().find(is_it)
    }

    /// The one that was made from this file of the editor.
    pub fn find_made_from(
        &mut self,
        file: Uuid,
        account: Option<&JiraAccount>,
    ) -> Option<&mut Entry> {
        let is_it = |entry: &&mut Entry| {
            let is_from = entry.made_from.is_some_and(|text| text.file == file);
            (entry.draft.id == file || is_from) && entry.draft.account.as_ref() == account
        };
        self.open.iter_mut().find(is_it)
    }

    /// Jira has the story of this draft.
    pub fn end(&mut self, id: Uuid) {
        let entries = self.open.iter().filter(|entry| entry.draft.id == id);
        self.used
            .extend(entries.filter_map(|entry| entry.made_from));
        self.remove(id);
    }

    pub fn is_used(&self, text: KnownText) -> bool {
        self.used.contains(&text)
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
        self.end(draft.id);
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
            is_on_disk: entry.is_on_disk(),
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

    /// The titles of all other stories of this account that are written, created
    /// or on the way.
    pub fn titles_beside(&self, id: Uuid, account: Option<&JiraAccount>) -> Vec<String> {
        // Without an AI's text, the title is only a part of the note.
        let is_note = |entry: &Entry| {
            entry.draft.stage == DraftStage::Writing && entry.draft.is_only_a_note()
        };
        let is_story = |entry: &&Entry| entry.is_sending || entry.ai.is_none() && !is_note(entry);
        let open = self.open.iter().filter(is_story);
        let is_mine = |entry: &&Entry| entry.draft.account.as_ref() == account;
        let open = open.filter(|entry| entry.draft.id != id).filter(is_mine);
        let open = open.map(|entry| entry.draft.title.clone());
        let arriving = self.arriving.iter();
        let arriving = arriving.filter(|(owner, _, _)| owner.as_ref() == account);
        let arriving = arriving.map(|(_, story, _)| story.title.clone());
        open.chain(arriving).collect()
    }

    /// The story with this key is gone.
    pub fn forget_key(&mut self, key: &StoryKey) {
        let is_it = |story: &Unsaved| story.stage == UnsavedStage::Created(key.clone());
        self.arriving.retain(|(_, story, _)| !is_it(story));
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
        is_on_disk: draft.is_unchanged(),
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
    let (input, before, mut draft) = (input.clone(), draft, draft.clone());
    draft.project = input.project;
    draft.kind = input.kind;
    draft.title = input.title;
    draft.text = input.text;
    draft.fields = input.fields;
    draft.estimate = input.estimate;
    draft.sprint = input.sprint;
    // It was about the text before.
    if draft.has_content_of(before) {
        draft
    } else {
        draft.left_by_ai(None)
    }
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

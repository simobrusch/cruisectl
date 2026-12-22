//! Everything the engine knows, and the snapshots of it.

use std::collections::{BTreeMap, HashMap};
use std::mem;

use jiff::Timestamp;
use uuid::Uuid;

use super::board::Step;
use super::change::Change;
use super::order::Orders;
use super::recent::Recent;
use super::stop::Stop;
use super::text::{Label, NO_DATA, one_line};
use super::undo::Undo;
use super::wish::Wish;
use crate::domain::{Actor, LogEntry, Person, Session, SessionState, Snapshot, Story};
use crate::ports::{Ask, Fetched, GitHubData, JiraData, PortError};
use crate::store::{Loaded, Meta, Store, StoreError};

/// How many log entries a snapshot holds.
const LOG_ENTRIES: usize = 100;

/// Where a problem comes from. Each source has its own lines, which go away
/// once it works again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Jira,
    GitHub,
    Agents,
    SavedBoard,
    SavedPrs,
    SavedSessions,
    SavedLog,
}

pub struct State {
    /// Grows with every snapshot.
    pub revision: u64,
    demo: bool,
    /// What Jira is known to have, without the unfinished changes.
    pub board: JiraData,
    /// The last data of a fetch exactly as it came. `board` can differ from it
    /// where a fetch overlapped with our own changes.
    fetched: Option<JiraData>,
    /// Whether Jira may have sent an answer that is not in `fetched`.
    lacks_answer: bool,
    /// When Jira last answered a sync.
    synced_at: Option<Timestamp>,
    github: GitHubData,
    sessions: Vec<Session>,
    pub changes: Vec<Change>,
    /// What each question about an undo was about, by client and request.
    pub questions: HashMap<(Uuid, u64), Undo>,
    /// What waits for one of them, oldest first.
    pub wishes: Vec<Wish>,
    /// Moves that Jira took since the last sync with it began.
    pub settled: Vec<Step>,
    pub orders: Orders,
    pub recent: Recent,
    pub stop: Stop,
    pub undo: HashMap<Uuid, Vec<Undo>>,
    /// Set by an offline error, until Jira answers a sync again.
    pub offline: bool,
    /// Newest first.
    log: Vec<LogEntry>,
    /// Entries that could not be saved yet, oldest first.
    unsaved: Vec<LogEntry>,
    problems: BTreeMap<Source, Vec<String>>,
    store: Store,
    last_id: u64,
}

impl State {
    /// Starts with the last saved data.
    pub fn load(store: Store, demo: bool) -> Self {
        let nobody = Person {
            id: String::new(),
            name: String::new(),
        };
        let mut state = Self {
            revision: 1,
            demo,
            board: JiraData {
                me: nobody,
                sprints: Vec::new(),
                columns: Vec::new(),
                stories: Vec::new(),
            },
            fetched: None,
            lacks_answer: true,
            synced_at: None,
            github: GitHubData {
                prs: Vec::new(),
                runs: Vec::new(),
            },
            sessions: Vec::new(),
            changes: Vec::new(),
            questions: HashMap::new(),
            wishes: Vec::new(),
            settled: Vec::new(),
            orders: Orders::default(),
            recent: Recent::default(),
            stop: Stop::default(),
            undo: HashMap::new(),
            offline: false,
            log: Vec::new(),
            unsaved: Vec::new(),
            problems: BTreeMap::new(),
            store,
            last_id: 0,
        };
        state.load_saved();
        state
    }

    fn load_saved(&mut self) {
        match self.store.load_meta() {
            Ok(Some(meta)) => {
                self.board.me = meta.me;
                self.board.columns = meta.columns;
                self.synced_at = meta.synced_at;
            }
            Ok(None) => {}
            Err(error) => self.add_problems(Source::SavedBoard, [error.to_string()]),
        }
        self.board.sprints = self.loaded(Source::SavedBoard, self.store.load());
        self.board.stories = self.loaded(Source::SavedBoard, self.store.load());
        self.github.prs = self.loaded(Source::SavedPrs, self.store.load());
        self.github.runs = self.loaded(Source::SavedPrs, self.store.load());
        self.sessions = self.loaded(Source::SavedSessions, self.store.load());
        self.log = self.loaded(Source::SavedLog, self.store.recent_log(LOG_ENTRIES));
    }

    fn loaded<T>(&mut self, source: Source, result: Result<Loaded<T>, StoreError>) -> Vec<T> {
        match result {
            Ok(loaded) => {
                self.add_problems(source, loaded.problems);
                loaded.items
            }
            Err(error) => {
                self.add_problems(source, [error.to_string()]);
                Vec::new()
            }
        }
    }

    fn add_problems(&mut self, source: Source, lines: impl IntoIterator<Item = String>) {
        let lines = lines.into_iter().map(|line| one_line(&line));
        self.problems.entry(source).or_default().extend(lines);
    }

    pub fn next_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            revision: self.revision,
            demo: self.demo,
            me: self.board.me.clone(),
            sprints: self.board.sprints.clone(),
            columns: self.board.columns.clone(),
            stories: self.shown_stories(),
            prs: self.github.prs.clone(),
            runs: self.github.runs.clone(),
            sessions: self.sessions.clone(),
            pending: self.pending(),
            log: self.log.clone(),
            synced_at: self.synced_at,
            problems: self.problem_lines(),
        }
    }

    /// The stories as they will be once Jira has taken all changes.
    pub fn shown_stories(&self) -> Vec<Story> {
        let mut stories = self.board.stories.clone();
        for step in self.shown_steps() {
            step.show(&mut stories);
        }
        stories
    }

    /// Each line once, being offline first.
    fn problem_lines(&self) -> Vec<String> {
        let offline = self.offline.then(|| PortError::Offline.to_string());
        let mut lines: Vec<String> = Vec::new();
        for line in offline.iter().chain(self.problems.values().flatten()) {
            if !lines.contains(line) {
                lines.push(line.clone());
            }
        }
        lines
    }

    /// Sessions with a running agent, which a stop of the engine would end.
    pub fn busy_sessions(&self) -> usize {
        let runs = |session: &&Session| match session.state {
            SessionState::Working | SessionState::Asking(_) | SessionState::Stalled => true,
            SessionState::Finished | SessionState::Failed(_) => false,
        };
        self.sessions.iter().filter(runs).count()
    }

    pub fn log_action(&mut self, label: &Label, result: &str) {
        let entry = LogEntry {
            at: Timestamp::now(),
            actor: Actor::Me,
            what: label.what.clone(),
            target: label.target.clone(),
            result: result.into(),
        };
        self.unsaved.push(entry.clone());
        self.save_log();
        self.log.insert(0, entry);
        self.log.truncate(LOG_ENTRIES);
    }

    /// Stops at the first entry that fails, so that the order stays right.
    fn save_log(&mut self) {
        if self.unsaved.is_empty() {
            return;
        }
        let mut done = 0;
        let saved = self.unsaved.iter().try_for_each(|entry| {
            self.store.append_log(entry)?;
            done += 1;
            Ok(())
        });
        self.unsaved.drain(..done);
        self.note_saved(Source::SavedLog, "the action log", saved);
    }

    /// What the next fetch has to ask for. Until its answer is taken, it
    /// counts as lost: nobody may be there to take it.
    pub fn next_ask(&mut self) -> Ask {
        let whole = mem::replace(&mut self.lacks_answer, true);
        if whole {
            // "Nothing changed" would not be about this data.
            self.fetched = None;
        }
        Ask {
            changed: self.recent.ids(),
            whole,
        }
    }

    /// Takes the answer of a sync that began when `settled` was emptied.
    pub fn take_jira(&mut self, answer: Result<Fetched, PortError>) {
        let answer = answer.and_then(|fetched| {
            let data = fetched.data.or_else(|| self.fetched.take());
            let data = data.ok_or_else(|| PortError::Other(NO_DATA.into()))?;
            Ok((data, fetched.problems))
        });
        if let Some((mut board, problems)) = self.accept(Source::Jira, answer) {
            self.add_problems(Source::Jira, problems);
            self.fetched = Some(board.clone());
            self.lacks_answer = false;
            for step in &self.settled {
                step.apply_again(&mut board.stories);
            }
            self.keep_orders(&mut board.stories);
            self.board = board;
            self.synced_at = Some(Timestamp::now());
            self.offline = false;
            self.save_board();
            self.save_log();
        }
    }

    pub fn take_github(&mut self, answer: Result<GitHubData, PortError>) {
        if let Some(github) = self.accept(Source::GitHub, answer) {
            self.github = github;
            let prs = self.store.replace(&self.github.prs);
            let saved = prs.and_then(|()| self.store.replace(&self.github.runs));
            self.note_saved(Source::SavedPrs, "the pull requests", saved);
        }
    }

    pub fn take_sessions(&mut self, answer: Result<Vec<Session>, PortError>) {
        if let Some(sessions) = self.accept(Source::Agents, answer) {
            self.sessions = sessions;
            let saved = self.store.replace(&self.sessions);
            self.note_saved(Source::SavedSessions, "the agent sessions", saved);
        }
    }

    /// Replaces the problem of this source by the new one, if any.
    fn accept<T>(&mut self, source: Source, answer: Result<T, PortError>) -> Option<T> {
        self.problems.remove(&source);
        match answer {
            Ok(data) => Some(data),
            Err(error) => {
                self.offline |= source == Source::Jira && error == PortError::Offline;
                self.add_problems(source, [error.to_string()]);
                None
            }
        }
    }

    pub fn save_board(&mut self) {
        let meta = Meta {
            columns: self.board.columns.clone(),
            me: self.board.me.clone(),
            synced_at: self.synced_at,
        };
        let sprints = self.store.replace(&self.board.sprints);
        let saved = sprints
            .and_then(|()| self.store.replace(&self.board.stories))
            .and_then(|()| self.store.save_meta(&meta));
        self.note_saved(Source::SavedBoard, "the board", saved);
    }

    /// A failed write loses nothing on the screen, but the user must know.
    fn note_saved(&mut self, source: Source, what: &str, saved: Result<(), StoreError>) {
        self.problems.remove(&source);
        if let Err(error) = saved {
            self.add_problems(source, [format!("Could not save {what}: {error}")]);
        }
    }
}

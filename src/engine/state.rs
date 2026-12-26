//! Everything the engine knows, and the snapshots of it.

mod unread;

use std::collections::HashMap;
use std::mem;
use std::time::Duration;

use jiff::Timestamp;
use tokio::time::Instant;
use uuid::Uuid;

use super::action_log::ActionLog;
use super::board::{Step, find};
use super::change::Change;
use super::create::Entries;
use super::deeds::{Deeds, Known, Reviews, Texts};
use super::disk::Disk;
use super::edit::Edits;
use super::hub::Hub;
use super::linking::Links;
use super::login::Whose;
use super::marks::Marks;
use super::order::Orders;
use super::parts::{Unread, fill_in, once};
use super::post::Posts;
use super::questions::Question;
use super::recent::Recent;
use super::sessions::Own;
use super::stop::Stop;
use super::text::NO_DATA;
use super::trouble::{Source, Trouble};
use super::undo::Undo;
use super::wish::Wish;
use crate::domain::work::WorkView;
use crate::domain::{BoardKind, Person, Session, Snapshot, Story, StoryKey};
use crate::ports::{AccountNow, Ask, Fetched, JiraData, Part, PortError};
use crate::store::{Loaded, Store, StoreError};

/// Without news, only the age of the data changes. If the last one gets lost, the
/// next start shows an older one, and syncs at once.
const SAVE_AGE: Duration = Duration::from_secs(5 * 60);

/// The last data from Jira exactly as it came, and what it lacks.
type Answer = (JiraData, Vec<Part>);

/// Before anything is known.
pub const NO_BOARD: JiraData = JiraData {
    me: Person {
        id: String::new(),
        name: String::new(),
    },
    board: BoardKind::Sprints,
    sprints: Vec::new(),
    columns: Vec::new(),
    stories: Vec::new(),
    denied: Vec::new(),
};

/// What became of the last fetch from Jira.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LastSync {
    Worked,
    Failed,
}

pub struct State {
    /// Grows with every snapshot.
    pub revision: u64,
    pub demo: bool,
    pub whose: Whose,
    /// What Jira is known to have, without the unfinished changes.
    pub board: JiraData,
    /// `board` can differ from it where a fetch overlapped with our own changes,
    /// and has older data for what is missing.
    fetched: Option<Answer>,
    last_sync: LastSync,
    /// The lists that are too long for us.
    cut: Vec<Part>,
    /// What the last answer lacked.
    pub unread: Unread,
    /// Whether Jira may have sent an answer that is not in `fetched`.
    lacks_answer: bool,
    /// When Jira last answered a sync.
    synced_at: Option<Timestamp>,
    /// The last saved age, and when that was.
    saved_age: Option<(Option<Timestamp>, Instant)>,
    pub github: Hub,
    /// What the user said about the stories of pull requests.
    pub links: Links,
    pub deeds: Deeds,
    pub known: Known,
    pub texts: Texts,
    pub reviews: Reviews,
    /// Answers to remarks since the start, until they are surely on the disk.
    unsaved_answers: Vec<github::UnsavedAnswer>,
    /// As the agents tell them.
    sessions: Vec<Session>,
    /// Those that the engine started itself.
    pub own: Own,
    /// `None` until they are loaded.
    pub works: Option<Vec<WorkView>>,
    pub changes: Vec<Change>,
    /// What the open questions are about, by client and request.
    pub questions: HashMap<(Uuid, u64), Question>,
    /// What waits for one of them, oldest first.
    pub wishes: Vec<Wish>,
    /// Moves that Jira took since the last sync with it began.
    pub settled: Vec<Step>,
    pub orders: Orders,
    pub recent: Recent,
    /// Stories that aren't in Jira yet.
    pub new_stories: Entries,
    /// Changes of stories that aren't in Jira yet.
    pub edits: Edits,
    /// Comments and logged time that aren't in Jira yet.
    pub posts: Posts,
    /// Which stories can be started, as far as somebody has checked.
    pub marks: Marks,
    pub stop: Stop,
    pub undo: HashMap<Uuid, Vec<Undo>>,
    /// Set by an offline error, until Jira answers anything again.
    pub offline: bool,
    pub log: ActionLog,
    pub trouble: Trouble,
    pub store: Disk,
    last_id: u64,
    /// The stories on the board when each change began.
    #[cfg(test)]
    pub started_from: HashMap<u64, Vec<Story>>,
}

impl State {
    /// Starts with the last saved data, if it is of this account.
    pub fn load(store: Store, demo: bool, now: &AccountNow) -> Self {
        let mut state = Self {
            revision: 1,
            demo,
            whose: Whose::default(),
            board: NO_BOARD,
            fetched: None,
            last_sync: LastSync::Worked,
            cut: Vec::new(),
            unread: Unread::default(),
            lacks_answer: true,
            synced_at: None,
            saved_age: None,
            github: Hub::default(),
            links: Links::default(),
            deeds: Deeds::default(),
            known: Known::default(),
            texts: Texts::default(),
            reviews: Reviews::default(),
            unsaved_answers: Vec::new(),
            sessions: Vec::new(),
            own: Own::default(),
            works: None,
            changes: Vec::new(),
            questions: HashMap::new(),
            wishes: Vec::new(),
            settled: Vec::new(),
            orders: Orders::default(),
            recent: Recent::default(),
            new_stories: Entries::default(),
            edits: Edits::default(),
            posts: Posts::default(),
            marks: Marks::default(),
            stop: Stop::default(),
            undo: HashMap::new(),
            offline: false,
            log: ActionLog::default(),
            trouble: Trouble::default(),
            store: Disk::new(store),
            last_id: 0,
            #[cfg(test)]
            started_from: HashMap::new(),
        };
        state.load_board(now);
        state.load_others();
        state
    }

    fn load_board(&mut self, now: &AccountNow) {
        match self.store.load_meta() {
            Ok(Some(meta)) => {
                self.board.me = meta.me;
                self.board.board = meta.board;
                self.board.columns = meta.columns;
                self.synced_at = meta.synced_at;
            }
            Ok(None) => {}
            Err(error) => self.trouble.add(Source::SavedBoard, [error.to_string()]),
        }
        match self.store.load_account() {
            Ok(account) => self.whose.account = account,
            Err(error) => self.trouble.add(Source::SavedBoard, [error.to_string()]),
        }
        let has_to_go = self.store.is_marked();
        if has_to_go || self.is_foreign(now) {
            return self.change_account(now.known(), has_to_go);
        }
        self.board.sprints = self.loaded(Source::SavedBoard, self.store.load());
        self.board.stories = self.loaded(Source::SavedBoard, self.store.load());
    }

    /// Forgets all data from Jira, also that it lacked something, and what is
    /// wrong there.
    pub fn empty_board(&mut self) {
        self.board = NO_BOARD;
        self.fetched = None;
        self.unread = Unread::default();
        self.lacks_answer = true;
        self.synced_at = None;
        self.offline = false;
        for source in [Source::Jira, Source::SavedBoard, Source::SavedAge] {
            self.trouble.forget(source);
        }
    }

    fn load_others(&mut self) {
        self.load_github();
        self.load_deeds();
        self.load_reviews();
        self.sessions = self.loaded(Source::SavedSessions, self.store.load());
        self.load_log();
        self.load_own_sessions();
        self.load_marks();
    }

    pub fn loaded<T>(&mut self, source: Source, result: Result<Loaded<T>, StoreError>) -> Vec<T> {
        match result {
            Ok(loaded) => {
                self.trouble.add(source, loaded.problems);
                loaded.items
            }
            Err(error) => {
                self.trouble.add(source, [error.to_string()]);
                Vec::new()
            }
        }
    }

    pub fn next_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut stories = self.shown_stories();
        self.show_marks(&mut stories);
        let account = self.whose.account.as_ref();
        let has = |key: &StoryKey| find(&stories, key).is_some();
        Snapshot {
            unsaved: self.new_stories.shown(account, has),
            edits: self.edits.shown(&self.whose.account),
            posts: self.posts.shown(&self.whose.account),
            elsewhere: self.new_stories.elsewhere(account),
            revision: self.revision,
            demo: self.demo,
            account: self.whose.account.clone(),
            me: self.board.me.clone(),
            github_me: self.github.data.me.clone(),
            board: self.board.board,
            sprints: self.board.sprints.clone(),
            columns: self.board.columns.clone(),
            prs: self.linked_prs(&stories),
            stories,
            denied: self.board.denied.clone(),
            repos: self.github.data.repos.clone(),
            runs: self.github.data.runs.clone(),
            sessions: self.own.with_others(&self.sessions),
            shells: self.own.shells(),
            works: self.works.clone(),
            pending: self.pending(),
            putting_back: self.putting_back(),
            under_way: self.deeds.under_way(),
            doubts: self.known.doubts(),
            ended: self.known.ended(Timestamp::now()),
            texts: self.shown_texts(),
            reviews: self.reviews.all().to_vec(),
            cancelled: self.known.cancelled(),
            log: self.shown_log(),
            synced_at: self.synced_at,
            problems: self.trouble.lines(self.offline),
            pauses: self.trouble.pauses(),
            is_cut: false,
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

    /// Agents and shells that a stop of the engine would end.
    pub fn busy_sessions(&self) -> usize {
        let agents = self.own.with_others(&self.sessions);
        // Those of a demo are made up.
        let agents = agents.iter().filter(|_| !self.demo);
        let agents = agents.map(|session| &session.state);
        let shells = self.own.shells();
        let shells = shells.iter().map(|shell| &shell.state);
        agents
            .chain(shells)
            .filter(|state| !state.is_over())
            .count()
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

    /// Whatever Jira answers, it can be reached.
    pub fn heard<T>(&mut self, answer: &Result<T, PortError>) {
        self.offline &= matches!(
            answer,
            Err(PortError::Offline
                | PortError::NotSent(_)
                | PortError::NoAnswer(_)
                | PortError::NotConnected { .. })
        );
    }

    /// Takes the answer of a sync that began when `settled` was emptied.
    pub fn take_jira(&mut self, answer: Result<Fetched, PortError>) {
        self.offline |= matches!(answer, Err(PortError::Offline));
        self.last_sync = match &answer {
            Ok(_) => LastSync::Worked,
            Err(_) => LastSync::Failed,
        };
        self.heard(&answer);
        let answer = answer.and_then(|fetched| {
            let last = self.fetched.take();
            self.cut = fetched.cut;
            let (data, missing) = match fetched.data {
                Some(data) => (once_each(data), fetched.missing),
                None => last.ok_or_else(|| PortError::Other(NO_DATA.into()))?,
            };
            Ok((data, missing, fetched.problems))
        });
        let Some((data, missing, problems)) = self.trouble.accept(Source::Jira, "Jira", answer)
        else {
            return;
        };
        self.trouble.add(Source::Jira, problems);
        let mut ours = mem::take(&mut self.unread.stories);
        ours.extend(self.recent.ids());
        let pending = self.pending();
        let pending = pending
            .iter()
            .filter_map(|key| find(&self.board.stories, key));
        ours.extend(pending.map(|story| story.id.clone()));
        let (mut board, unread) = fill_in(data.clone(), &missing, &self.board, &ours);
        self.unread = unread;
        self.fetched = Some((data, missing));
        self.lacks_answer = false;
        for step in &self.settled {
            step.apply_again(&mut board.stories);
        }
        self.keep_orders(&mut board.stories);
        self.synced_at = Some(Timestamp::now());
        if board == self.board && !self.trouble.is_in(Source::SavedBoard) {
            if self
                .saved_age
                .is_none_or(|(_, at)| at.elapsed() >= SAVE_AGE)
            {
                self.save_age();
            }
        } else {
            self.board = board;
            self.save_board();
        }
        self.save_log();
    }

    pub fn take_sessions(&mut self, answer: Result<Vec<Session>, PortError>) {
        let Some(sessions) = self.trouble.accept(Source::Agents, "The agents", answer) else {
            return;
        };
        if sessions != self.sessions || self.trouble.is_in(Source::SavedSessions) {
            self.sessions = sessions;
            let sessions = self.sessions.clone();
            let save = move |store: &mut Store| store.replace(&sessions);
            self.store
                .save(Source::SavedSessions, "the agent sessions", save);
        }
    }

    pub fn synced_at(&self) -> Option<Timestamp> {
        self.synced_at
    }
}

fn once_each(data: JiraData) -> JiraData {
    JiraData {
        sprints: once(data.sprints),
        stories: once(data.stories),
        ..data
    }
}

mod github;
mod saving;

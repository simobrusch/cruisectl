//! What the state knows about the sessions that the engine started, also those
//! of its last runs.

use std::path::Path;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use tokio::sync::watch;
use uuid::Uuid;

use super::Told;
use crate::domain::{Actor, How, JiraAccount, Session, SessionState, Shell, StoryKey, Why};
use crate::engine::state::State;
use crate::engine::text::{self, Label};
use crate::engine::trouble::Source;
use crate::store::{Program, SavedSession, Store};

/// How many ended ones stay, of agents and of shells.
const MAX_ENDED: [usize; 2] = [100, 20];

const BESIDE_AN_AGENT: &str = "An agent works in this folder. Don't switch branches or commit here \
     before it has ended, or cruisectl stops it.";

/// Oldest first.
#[derive(Default)]
pub struct Own(Vec<OwnSession>);

pub struct OwnSession {
    /// The state is the one of now.
    saved: SavedSession,
    /// `None` if it has ended.
    news: Option<watch::Receiver<Told>>,
    /// Another session is starting that goes on with its conversation.
    is_claimed: bool,
    /// As in [`Told`].
    unwatched_since: Option<Timestamp>,
    /// Why the engine stops it, if it does. Then this is also what its state says.
    stopped_for: Option<String>,
    /// What the engine has to say about its folder and its login right now.
    remarks: Vec<String>,
}

impl OwnSession {
    pub fn new(saved: SavedSession, news: watch::Receiver<Told>) -> Self {
        Self {
            saved,
            news: Some(news),
            is_claimed: false,
            unwatched_since: None,
            stopped_for: None,
            remarks: Vec::new(),
        }
    }

    fn session(&self, output: String) -> Option<Session> {
        let Program::Agent { agent, story, repo } = &self.saved.program else {
            return None;
        };
        Some(Session {
            id: self.saved.id,
            account: self.saved.account.clone(),
            story: story.clone(),
            repo: repo.clone(),
            agent: agent.clone(),
            state: self.saved.state.clone(),
            since: self.saved.since,
            output,
            notes: self.notes(),
            can_resume: self.can_resume(),
        })
    }

    fn notes(&self) -> Vec<String> {
        let unwatched = self.unwatched_since.map(|since| {
            let since = since.to_zoned_datetime(TimeZone::system());
            let since = since.strftime("%-d %b, %H:%M");
            format!("Too many files to watch, no output since {since}.")
        });
        let notes = self.saved.notes.iter().chain(&self.remarks);
        notes.cloned().chain(unwatched).collect()
    }

    fn can_resume(&self) -> bool {
        self.saved.state.is_over() && self.saved.conversation.is_some() && !self.is_claimed
    }

    /// What the program said about itself isn't saved.
    fn to_save(&self) -> SavedSession {
        let state = match &self.saved.state {
            SessionState::Waiting(why) => SessionState::Waiting(Why {
                text: String::new(),
                ..*why
            }),
            state => state.clone(),
        };
        SavedSession {
            state,
            ..self.saved.clone()
        }
    }
}

impl Own {
    /// With those of others. Of two with the same ID, ours has the state, and the
    /// other one may have recorded the output.
    pub fn with_others(&self, others: &[Session]) -> Vec<Session> {
        let is_ours = |other: &&Session| self.0.iter().any(|x| x.saved.id == other.id);
        let recorded = |id: Uuid| {
            let other = others.iter().find(|other| other.id == id);
            other.map(|other| other.output.clone()).unwrap_or_default()
        };
        let foreign = others.iter().filter(|other| !is_ours(other)).cloned();
        let ours = self
            .0
            .iter()
            .filter_map(|x| x.session(recorded(x.saved.id)));
        foreign.chain(ours).collect()
    }

    pub fn shells(&self) -> Vec<Shell> {
        let shells = self.0.iter().filter(|x| x.saved.program == Program::Shell);
        let shell = |x: &OwnSession| Shell {
            id: x.saved.id,
            folder: x.saved.folder.clone(),
            state: x.saved.state.clone(),
            since: x.saved.since,
            notes: x.notes().into_iter().chain(self.beside(x)).collect(),
        };
        shells.map(shell).collect()
    }

    /// The agent may have come after the shell, and it may have ended by now.
    fn beside(&self, shell: &OwnSession) -> Option<String> {
        let is_there = shell.news.is_some() && self.has_agent_at_work_in(&shell.saved.folder);
        is_there.then(|| BESIDE_AN_AGENT.into())
    }

    /// Whether an agent worked in this folder, or in one inside or around it.
    pub fn has_agent_in(&self, folder: &Path) -> bool {
        let of_agents = self.0.iter().filter(|x| x.saved.program != Program::Shell);
        let mut folders = of_agents.map(|x| &x.saved.folder);
        folders.any(|other| other.starts_with(folder) || folder.starts_with(other))
    }

    /// Whether an agent works in this folder or in one above it right now.
    fn has_agent_at_work_in(&self, folder: &Path) -> bool {
        let mut running = self.0.iter().filter(|x| x.news.is_some());
        running.any(|x| x.saved.program != Program::Shell && folder.starts_with(&x.saved.folder))
    }

    /// `None` if it has ended, or if there is none.
    pub fn news_of(&self, id: Uuid) -> Option<watch::Receiver<Told>> {
        let session = self.0.iter().find(|x| x.saved.id == id)?;
        session.news.clone()
    }

    /// All agents that have ended, the newest first.
    pub fn ended_agents(&self) -> Vec<SavedSession> {
        let is_one = |x: &&OwnSession| x.news.is_none() && x.saved.program != Program::Shell;
        let ended = self.0.iter().rev().filter(is_one);
        ended.map(|x| x.saved.clone()).collect()
    }

    /// The folder in which an agent last worked on this story in this repo.
    pub fn last_folder_of(
        &self,
        account: Option<&JiraAccount>,
        story: &StoryKey,
        repo: &str,
    ) -> Option<&Path> {
        let is_it = |x: &&OwnSession| {
            let Program::Agent {
                story: of,
                repo: at,
                ..
            } = &x.saved.program
            else {
                return false;
            };
            of == story && at.eq_ignore_ascii_case(repo) && x.saved.account.as_ref() == account
        };
        let last = self.0.iter().rev().find(is_it)?;
        Some(&last.saved.folder)
    }

    /// Returns whether this session can be resumed. Then nobody else can do it.
    pub fn claim(&mut self, id: Uuid) -> bool {
        let session = self.find(id).filter(|x| x.can_resume());
        session.is_some_and(|x| {
            x.is_claimed = true;
            true
        })
    }

    pub fn account_of(&mut self, id: Uuid) -> Option<JiraAccount> {
        self.find(id)?.saved.account.clone()
    }

    /// It could not be resumed after all.
    pub fn unclaim(&mut self, id: Uuid) {
        if let Some(session) = self.find(id) {
            session.is_claimed = false;
        }
    }

    fn find(&mut self, id: Uuid) -> Option<&mut OwnSession> {
        self.0.iter_mut().find(|x| x.saved.id == id)
    }

    /// Drops the oldest that have ended.
    fn shorten(&mut self) {
        for (is_shell, most) in [false, true].into_iter().zip(MAX_ENDED) {
            let is_old = |x: &OwnSession| {
                x.saved.state.is_over() && (x.saved.program == Program::Shell) == is_shell
            };
            let ended = self.0.iter().filter(|x| is_old(x)).count();
            let mut surplus = ended.saturating_sub(most);
            self.0.retain(|x| {
                let goes = surplus > 0 && is_old(x);
                surplus -= usize::from(goes);
                !goes
            });
        }
    }
}

impl State {
    pub fn load_own_sessions(&mut self) {
        let sessions = self.store.load_sessions();
        let sessions = self.loaded(Source::OwnSessions, sessions);
        let mut lost = Vec::new();
        for mut saved in sessions {
            if !saved.state.is_over() {
                saved.state = SessionState::Ended(How::EngineLost);
                saved.since = Timestamp::now();
                lost.push(saved.clone());
            }
            self.own.0.push(OwnSession {
                saved,
                news: None,
                is_claimed: false,
                unwatched_since: None,
                stopped_for: None,
                remarks: Vec::new(),
            });
        }
        for saved in &lost {
            self.log_end_of(saved);
        }
        if !lost.is_empty() {
            self.save_own_sessions();
        }
    }

    fn save_own_sessions(&mut self) {
        self.own.shorten();
        let sessions: Vec<_> = self.own.0.iter().map(OwnSession::to_save).collect();
        let save = move |store: &mut Store| store.save_sessions(&sessions);
        self.store.save(Source::OwnSessions, "the sessions", save);
    }

    /// `resumed` is the session whose conversation goes on in this one.
    pub fn add_session(&mut self, session: OwnSession, resumed: Option<Uuid>) {
        if let Some(old) = resumed.and_then(|id| self.own.find(id)) {
            // Two agents must not go on with the same one.
            old.saved.conversation = None;
        }
        let verb = if resumed.is_some() { "resume" } else { "start" };
        self.log_agent(Actor::Me, verb, &session.saved, "Started.");
        self.own.0.push(session);
        self.save_own_sessions();
    }

    /// Takes over what all sessions tell, and returns whether that was anything.
    pub fn take_all_news(&mut self) -> bool {
        let has_news = |x: &&OwnSession| {
            let news = x.news.as_ref();
            // An error means that it ended, which it told before.
            news.is_some_and(|news| news.has_changed().unwrap_or(true))
        };
        let ids = self.own.0.iter().filter(has_news).map(|x| x.saved.id);
        let ids: Vec<Uuid> = ids.collect();
        for id in &ids {
            self.take_news(*id);
        }
        !ids.is_empty()
    }

    /// The same for one of them.
    pub fn take_news(&mut self, id: Uuid) -> bool {
        let Some(session) = self.own.find(id) else {
            return false;
        };
        let Some(news) = &mut session.news else {
            return false;
        };
        let told = news.borrow_and_update().clone();
        session.saved.state = told.state;
        session.saved.since = told.since;
        session.saved.notes = told.notes;
        session.unwatched_since = told.unwatched_since;
        if session.saved.state.is_over() {
            session.news = None;
            let saved = session.saved.clone();
            self.log_end_of(&saved);
            // While it runs, the store needs to know no more than that.
            self.save_own_sessions();
        }
        true
    }

    /// What the engine says about a session right now, in place of what it said before.
    /// Returns whether that is news.
    pub fn remark(&mut self, id: Uuid, remarks: Vec<String>) -> bool {
        let Some(session) = self.own.find(id).filter(|x| x.remarks != remarks) else {
            return false;
        };
        session.remarks = remarks;
        true
    }

    /// The engine is about to stop it for this reason.
    pub fn stops(&mut self, id: Uuid, why: &str) {
        if let Some(session) = self.own.find(id) {
            session.stopped_for = Some(why.into());
        }
    }

    /// The same as [`State::remark`], but for good: it also stays after the next start.
    pub fn note(&mut self, id: Uuid, notes: Vec<String>) {
        self.note_anew(id, |_| false, notes);
    }

    /// The same in place of the notes that are `old`.
    pub fn note_anew(&mut self, id: Uuid, old: impl Fn(&str) -> bool, notes: Vec<String>) {
        // What it still has to tell would take the place of these notes.
        self.take_news(id);
        let Some(session) = self.own.find(id) else {
            return;
        };
        session.remarks.clear();
        let known = &mut session.saved.notes;
        known.retain(|note| !old(note));
        for note in notes {
            if !known.contains(&note) {
                known.push(note);
            }
        }
        self.save_own_sessions();
    }

    /// The engine ends. Whatever still runs, it is not ours any more.
    pub fn end_sessions(&mut self, left: &[(Uuid, String)]) {
        let running = self.own.0.iter().filter(|x| x.news.is_some());
        let running: Vec<Uuid> = running.map(|x| x.saved.id).collect();
        for id in running {
            self.take_news(id);
            let Some(session) = self.own.find(id) else {
                continue;
            };
            if !session.saved.state.is_over() {
                session.news = None;
                session.unwatched_since = None;
                session.saved.state = SessionState::Ended(How::EngineStopped);
                session.saved.since = Timestamp::now();
                let notes = left.iter().filter(|(other, _)| *other == id);
                session
                    .saved
                    .notes
                    .extend(notes.map(|(_, note)| note.clone()));
                let saved = session.saved.clone();
                self.log_end_of(&saved);
                self.save_own_sessions();
            }
        }
    }

    /// The reason for a failure is a text of ours.
    fn log_end_of(&mut self, saved: &SavedSession) {
        let Program::Agent { agent, .. } = &saved.program else {
            return;
        };
        let itself = Actor::Agent(agent.clone());
        let session = self.own.find(saved.id);
        let stopped_for = session.and_then(|session| session.stopped_for.take());
        match &saved.state {
            SessionState::Failed(why) if stopped_for.as_ref() == Some(why) => {
                self.log_agent(Actor::Engine, "stop", saved, &format!("Stopped: {why}"));
            }
            SessionState::Failed(why) => {
                self.log_agent(itself, "end", saved, &format!("Failed: {why}"));
            }
            SessionState::Ended(How::Stopped) => {
                self.log_agent(Actor::Me, "stop", saved, "Stopped.");
            }
            SessionState::Ended(How::EngineStopped) => {
                self.log_agent(Actor::Engine, "stop", saved, "Stopped with the engine.");
            }
            SessionState::Ended(How::EngineLost) => {
                let result = "The engine had ended before it could stop it.";
                self.log_agent(Actor::Engine, "stop", saved, result);
            }
            _ => self.log_agent(itself, "end", saved, "Finished."),
        }
    }

    /// The log is about agents. A shell is the user's own business.
    fn log_agent(&mut self, actor: Actor, verb: &str, saved: &SavedSession, result: &str) {
        if let Program::Agent { agent, story, .. } = &saved.program {
            let label = Label {
                what: text::one_line(&format!("{verb} {agent}")),
                target: Some(story.to_string()),
                done: String::new(),
            };
            let site = saved.account.as_ref().map(|account| account.site.clone());
            self.log_event(actor, &label, site, result);
        }
    }
}

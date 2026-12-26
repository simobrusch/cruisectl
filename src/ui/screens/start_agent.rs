//! The form before an agent starts: where it works, what the user tells it, and all that
//! it gets besides. It knows what was chosen and says what a key asks for.

mod draw;
mod reader;

use std::cell::Cell;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

pub(in crate::ui) use self::draw::draw_waiting;
use self::reader::Reader;
use super::post::Area;
use crate::domain::work::HandOver;
use crate::domain::{Action, AgentKind, AgentOffer, AgentRepo, AgentStart, Snapshot, Story};

const UNKNOWN_LOGIN: &str = "It isn't known yet who is logged in to GitHub, and it would act there \
    for you. This goes on after the next sync.";
const OTHER_LOGIN: &str = "You are logged in to GitHub as somebody else now. Look at it again \
    first.";

/// What a key asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::ui) enum AgentWish {
    Nothing,
    Start,
    /// Writes the instructions in the user's editor.
    Edit,
    /// Puts the command for the login into the clipboard.
    Copy(String),
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Repo,
    Agent,
    /// Whether it works in a terminal or by itself.
    How,
    Move,
    /// What the user tells the agent.
    Told,
    /// What it gets besides. It can only be read.
    Task,
}

/// Where the story can go once its agent has started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::ui) struct WayToWork {
    pub action: Action,
    /// The names of the columns.
    pub from: String,
    pub to: String,
}

#[derive(Debug)]
pub(in crate::ui) struct AgentSheet {
    offer: AgentOffer,
    /// The places of the chosen ones.
    repo: usize,
    agent: usize,
    /// Whether the agent works by itself.
    is_alone: bool,
    /// The name of the login on GitHub.
    me: Option<String>,
    way: Option<WayToWork>,
    is_moved: bool,
    /// Its column, if somebody else has moved it while the form was open.
    moved_to: Option<String>,
    told: Area,
    task: Reader,
    focus: Row,
    /// Why the last thing didn't work.
    problem: Option<Problem>,
    /// Whether the window has no room for all that the user agrees to.
    is_cut: Cell<bool>,
}

#[derive(Debug)]
struct Problem {
    why: String,
    /// What the user has to run in a terminal first.
    command: Option<String>,
    /// What there is to know besides.
    more: String,
}

impl WayToWork {
    /// `None` if somebody works on the story already, or if nobody knows where such stories
    /// belong.
    pub fn of(story: &Story, s: &Snapshot) -> Option<Self> {
        let (from, to) = (s.column_of(story)?, s.column_of_work()?);
        let column = s.columns.get(to)?;
        let status = column.statuses.first()?;
        let is_before = from < to && !s.is_in_backlog(story);
        is_before.then(|| Self {
            action: Action::move_story(story.key.clone(), status.clone()),
            from: s.columns[from].name.clone(),
            to: column.name.clone(),
        })
    }
}

impl AgentSheet {
    /// `told` is what the user wrote before, if they did.
    pub fn new(offer: AgentOffer, way: Option<WayToWork>, told: Option<String>) -> Self {
        let told = told.unwrap_or_else(|| offer.instructions.clone());
        let mut sheet = Self {
            repo: 0,
            agent: 0,
            is_alone: false,
            me: None,
            is_moved: way.is_some(),
            moved_to: None,
            way,
            told: Area::new(told),
            task: Reader::new(offer.task.clone()),
            focus: Row::Told,
            problem: None,
            is_cut: Cell::new(false),
            offer,
        };
        if sheet.repos() > 1 {
            sheet.focus = Row::Repo;
        }
        sheet
    }

    /// Whoever works by itself acts for this login.
    #[must_use]
    pub fn acting_as(self, me: Option<String>) -> Self {
        Self { me, ..self }
    }

    /// Something isn't as the user saw it. What they wrote and chose stays as far as it is
    /// still there.
    pub fn changed(&mut self, offer: AgentOffer) {
        let what = self.changes(&offer);
        let (repo, agent) = (
            self.repo().map(|repo| repo.name.clone()),
            self.agent().map(|agent| agent.id.clone()),
        );
        let place = |repo: &String| offer.repos.iter().position(|other| other.name == *repo);
        self.repo = repo.as_ref().and_then(place).unwrap_or(0);
        self.agent = offer.repos.get(self.repo).map_or(0, |repo| {
            let found = |id: &String| repo.agents.iter().position(|other| other.id == *id);
            agent.as_ref().and_then(found).unwrap_or(0)
        });
        self.task = Reader::new(offer.task.clone());
        self.is_alone &= offer.by_itself.is_some();
        self.offer = offer;
        self.say_problem(&format!(
            "Nothing has started, because {what} changed meanwhile. Look at it again first."
        ));
    }

    fn changes(&self, now: &AgentOffer) -> String {
        let repo = self.repo().map(|repo| &repo.name);
        let other = repo.and_then(|name| now.repo(name));
        let has_repo = other.is_some();
        let is_same_branch = other.map(|repo| &repo.branch) == self.repo().map(|repo| &repo.branch);
        let agent = self.agent();
        let is_same_agent = other.zip(agent).and_then(|(repo, x)| repo.agent(&x.id)) == agent;
        let what = [
            (now.task != self.offer.task, "the story"),
            (!has_repo, "the repos in your settings"),
            (has_repo && !is_same_branch, "the branch"),
            (has_repo && !is_same_agent, "the agent in your settings"),
        ];
        let what: Vec<_> = what.iter().filter(|(is_new, _)| *is_new).collect();
        match &what[..] {
            [] => "something".into(),
            all => {
                let names: Vec<_> = all.iter().map(|(_, name)| *name).collect();
                names.join(" and ")
            }
        }
    }

    pub fn told(&self) -> &str {
        self.told.text()
    }

    /// Whether the user has written something of their own.
    pub fn has_own_words(&self) -> bool {
        self.told.text() != self.offer.instructions
    }

    /// The text from the editor.
    pub fn edited(&mut self, text: String) {
        self.told = Area::new(text);
        self.focus = Row::Told;
        self.settle();
    }

    pub fn say_problem(&mut self, why: &str) {
        self.problem = Some(Problem {
            why: why.into(),
            command: None,
            more: String::new(),
        });
    }

    /// The user has to run this first.
    pub fn say_login(&mut self, why: &str, command: String, notes: &[String]) {
        self.problem = Some(Problem {
            why: format!("{why} Run this in a terminal, then start the agent again:"),
            command: Some(command),
            more: notes.join(" "),
        });
    }

    /// The user goes on, so a problem is old. Only a command is still needed.
    fn settle(&mut self) {
        self.problem.take_if(|problem| problem.command.is_none());
    }

    /// The story may have been moved since the form was opened. Then this is its `way` now,
    /// and its column.
    pub fn follow(&mut self, way: Option<WayToWork>, column: Option<&str>) {
        if self.way.is_some() {
            self.way = way;
        } else if self.moved_to.is_none() {
            return;
        }
        self.moved_to = column.filter(|_| self.way.is_none()).map(Into::into);
        if !self.rows().contains(&self.focus) {
            self.focus = if self.is_alone { Row::How } else { Row::Told };
        }
    }

    /// This is the name of the login on GitHub now, and whether it is somebody else than before.
    pub fn follow_login(&mut self, me: Option<String>, is_other: bool) {
        self.me = me;
        if !self.is_alone {
            return;
        }
        self.settle();
        if is_other {
            self.say_problem(OTHER_LOGIN);
        }
    }

    /// Whether the agent that the user has chosen works by itself.
    pub fn is_by_itself(&self) -> bool {
        self.is_alone
    }

    /// Where the story goes afterwards, if the user wants that.
    pub fn way(&self) -> Option<&WayToWork> {
        self.way.as_ref().filter(|_| self.is_moved)
    }

    /// What the user agrees to, or why that isn't possible.
    pub fn start(&self) -> Result<AgentStart, String> {
        if let Some(why) = self.why_not() {
            return Err(why.into());
        }
        let both = self.repo().zip(self.agent());
        let (repo, agent) = both.ok_or("There is nothing to start.")?;
        Ok(AgentStart {
            story: self.offer.story.clone(),
            repo: repo.name.clone(),
            agent: agent.id.clone(),
            model: agent.model.clone(),
            branch: repo.branch.clone()?,
            instructions: self.told.text().into(),
            task: self.offer.task.clone(),
        })
    }

    /// The same for an agent that works by itself. The caller adds the accounts.
    pub fn hand_over(&self) -> Result<HandOver, String> {
        if let Some(why) = self.why_not() {
            return Err(why.into());
        }
        let both = self.repo().zip(self.agent());
        let (repo, agent) = both.ok_or("There is nothing to start.")?;
        let alone = agent.by_itself.clone()?;
        Ok(HandOver {
            story: self.offer.story.clone(),
            account: None,
            me: None,
            repo: repo.name.clone(),
            agent: Some(agent.id.clone()),
            model: alone.model,
            branch: repo.branch.clone()?,
            reviewer: alone.reviewer,
        })
    }

    fn repos(&self) -> usize {
        self.offer.repos.len()
    }

    fn repo(&self) -> Option<&AgentRepo> {
        self.offer.repos.get(self.repo)
    }

    fn agents(&self) -> usize {
        self.repo().map_or(0, |repo| repo.agents.len())
    }

    fn agent(&self) -> Option<&AgentKind> {
        self.repo()?.agents.get(self.agent)
    }

    /// Why the chosen agent can't start in the chosen repo.
    fn why_not(&self) -> Option<&str> {
        let repo = self.repo()?;
        let of_agent = self.agent().and_then(|agent| {
            if self.is_alone {
                agent.by_itself.as_ref().err().map(String::as_str)
            } else {
                agent.why_not.as_deref()
            }
        });
        match &repo.branch {
            Err(why) => Some(why),
            Ok(_) if self.is_alone && !repo.agents.is_empty() => {
                of_agent.or_else(|| self.me.is_none().then_some(UNKNOWN_LOGIN))
            }
            Ok(_) => of_agent.or_else(|| repo.why_not()),
        }
    }

    /// The rows that the keys can go to.
    fn rows(&self) -> Vec<Row> {
        let has_way = self.way.is_some();
        let all = [
            (self.repos() > 1, Row::Repo),
            (self.agents() > 1, Row::Agent),
            (self.offer.by_itself.is_some(), Row::How),
            (has_way, Row::Move),
            (!self.is_alone, Row::Told),
            (!self.is_alone, Row::Task),
        ];
        let all = all.into_iter().filter(|(is_there, _)| *is_there);
        all.map(|(_, row)| row).collect()
    }

    fn go(&mut self, forward: bool) {
        let rows = self.rows();
        let here = rows.iter().position(|row| *row == self.focus).unwrap_or(0);
        let step = if forward { 1 } else { rows.len() - 1 };
        self.focus = rows[(here + step) % rows.len()];
    }

    pub fn on_key(&mut self, event: KeyEvent) -> AgentWish {
        if event.modifiers == KeyModifiers::CONTROL {
            match event.code {
                KeyCode::Char('s') if self.is_cut.get() => return AgentWish::Nothing,
                KeyCode::Char('s') => return AgentWish::Start,
                KeyCode::Char('y') => {
                    let problem = self.problem.as_ref();
                    let command = problem.and_then(|problem| problem.command.clone());
                    return command.map_or(AgentWish::Nothing, AgentWish::Copy);
                }
                KeyCode::Char('e') if self.is_alone => return AgentWish::Nothing,
                KeyCode::Char('e') => return AgentWish::Edit,
                _ => {}
            }
        }
        match (event.code, self.focus) {
            (KeyCode::Esc, _) => return AgentWish::Close,
            (KeyCode::Tab, _) => self.go(true),
            (KeyCode::BackTab, _) => self.go(false),
            (KeyCode::Up, Row::Told) if self.told.place().row == 0 => self.go_up(),
            (KeyCode::Up, Row::Task) if self.task.is_at_top() => self.go(false),
            (_, Row::Told) => {
                let before = self.told.text().len();
                self.told.on_key(event);
                if self.told.text().len() != before {
                    self.settle();
                }
            }
            (_, Row::Task) => self.task.on_key(event),
            (KeyCode::Down | KeyCode::Enter, _) => self.go(true),
            (KeyCode::Up, _) => self.go_up(),
            (KeyCode::Right | KeyCode::Char(' '), row) => self.choose(row, true),
            (KeyCode::Left, row) => self.choose(row, false),
            _ => {}
        }
        AgentWish::Nothing
    }

    /// Stops at the first row.
    fn go_up(&mut self) {
        if self.rows().first() != Some(&self.focus) {
            self.go(false);
        }
    }

    fn choose(&mut self, row: Row, forward: bool) {
        let next = |at: usize, all: usize| {
            let all = all.max(1);
            (at + if forward { 1 } else { all - 1 }) % all
        };
        match row {
            Row::Repo => {
                self.repo = next(self.repo, self.repos());
                self.agent = 0;
            }
            Row::Agent => self.agent = next(self.agent, self.agents()),
            Row::How => self.is_alone = !self.is_alone,
            Row::Move => self.is_moved = !self.is_moved,
            Row::Told | Row::Task => return,
        }
        self.settle();
    }

    pub fn on_paste(&mut self, text: &str) {
        if self.focus == Row::Told {
            self.told.insert(text);
            self.settle();
        }
    }

    /// A click on something to choose.
    pub fn on_choice(&mut self, id: &str) {
        let Some((row, forward)) = draw::of_choice(id) else {
            return;
        };
        if self.rows().contains(&row) {
            self.focus = row;
            self.choose(row, forward);
        }
    }

    /// A click into one of the texts.
    pub fn on_click(&mut self, row: usize, column: usize) {
        match draw::of_field(row) {
            Some(row) => {
                self.focus = Row::Told;
                self.told.point(row, column);
            }
            None => self.focus = Row::Task,
        }
    }
}

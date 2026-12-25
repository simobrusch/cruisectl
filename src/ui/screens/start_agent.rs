//! The form before an agent starts: where it works, what the user tells it, and all that
//! it gets besides. It knows what was chosen and says what a key asks for.

mod draw;
mod reader;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

pub(in crate::ui) use self::draw::draw_waiting;
use self::reader::Reader;
use super::post::Area;
use crate::domain::{Action, AgentKind, AgentOffer, AgentRepo, AgentStart, Snapshot, Story};

/// What a key asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::ui) enum AgentWish {
    Nothing,
    Start,
    /// Writes the instructions in the user's editor.
    Edit,
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Repo,
    Agent,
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
    way: Option<WayToWork>,
    is_moved: bool,
    told: Area,
    task: Reader,
    focus: Row,
    /// Why the last thing didn't work.
    problem: Option<String>,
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
            is_moved: way.is_some(),
            way,
            told: Area::new(told),
            task: Reader::new(offer.task.clone()),
            focus: Row::Told,
            problem: None,
            offer,
        };
        if sheet.repos() > 1 {
            sheet.focus = Row::Repo;
        }
        sheet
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
        self.offer = offer;
        self.problem = Some(format!(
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
        self.problem = None;
    }

    pub fn say_problem(&mut self, why: &str) {
        self.problem = Some(why.into());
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
        let of_agent = self.agent().and_then(|agent| agent.why_not.as_deref());
        match &repo.branch {
            Err(why) => Some(why),
            Ok(_) => of_agent.or_else(|| repo.why_not()),
        }
    }

    /// The rows that the keys can go to.
    fn rows(&self) -> Vec<Row> {
        let has_way = self.way.is_some();
        let all = [
            (self.repos() > 1, Row::Repo),
            (self.agents() > 1, Row::Agent),
            (has_way, Row::Move),
            (true, Row::Told),
            (true, Row::Task),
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
                KeyCode::Char('s') => return AgentWish::Start,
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
                    self.problem = None;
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
            Row::Move => self.is_moved = !self.is_moved,
            Row::Told | Row::Task => return,
        }
        self.problem = None;
    }

    pub fn on_paste(&mut self, text: &str) {
        if self.focus == Row::Told {
            self.told.insert(text);
            self.problem = None;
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

#[cfg(test)]
mod tests;

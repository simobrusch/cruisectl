//! Starting an agent for a story: the form, what the engine says about it, and what comes
//! after the start.

use std::collections::HashMap;

use crossterm::event::KeyEvent;
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::Rect;
use uuid::Uuid;

use super::dialogs::Dialog;
use super::shown::Shown;
use super::{App, Effect, Engine, Note};
use crate::domain::{
    Action, AgentAnswer, AgentOffer, AgentRequest, JiraAccount, Snapshot, StoryKey,
};
use crate::protocol::ToEngine;
use crate::ui::hits::Hits;
use crate::ui::screens::start_agent::{AgentSheet, AgentWish, WayToWork, draw_waiting};
use crate::ui::text::clean;
use crate::ui::theme::Theme;

const NO_STORY: &str = "Agents work on stories. Open one, or go to one in a list.";
const LOOKING: &str = "Asking Jira for the story.";
const STARTING: &str = "Starting. A new work folder can take some minutes.";
const NOTHING_STARTED: &str = "No agent has started.";
const KEPT: &str = "No agent has started. What you wrote is here again the next time.";
const COPIED: &str = "Copied the command. Run it in a terminal, then start the agent again.";
const STILL_STARTS: &str = "The agent still starts. You'll see here how that ends.";

/// The form for one story.
#[derive(Debug)]
pub(super) struct Starting {
    /// Whose story it is.
    account: Option<JiraAccount>,
    story: StoryKey,
    /// `None` until the engine has said what is possible.
    sheet: Option<AgentSheet>,
    /// The question whose answer the user has to wait for, and since when.
    waits_for: Option<(u64, Timestamp)>,
    shown: Shown,
}

/// What the app knows about agents that start.
#[derive(Debug, Default)]
pub(super) struct Agents {
    /// What the engine hasn't answered.
    asked: Vec<Asked>,
    /// What the user wrote for a story before they closed its form.
    told: HashMap<(Option<JiraAccount>, StoryKey), String>,
    /// What follows a start.
    to_move: Vec<Action>,
}

#[derive(Debug)]
struct Asked {
    ask: u64,
    account: Option<JiraAccount>,
    story: StoryKey,
    /// Whether an agent starts. Otherwise it only looks.
    starts: bool,
    /// Where the story goes then.
    way: Option<WayToWork>,
    /// The words that the agent gets.
    told: Option<String>,
}

impl Starting {
    pub fn takes_answers(&self, now: Timestamp) -> bool {
        self.shown.takes_answers(now)
    }

    pub fn draw(&self, frame: &mut Frame, body: Rect, theme: Theme, now: Timestamp, hits: &Hits) {
        self.shown.note(now);
        let seconds = self.waits_for.map(|(_, since)| {
            let seconds = now.duration_since(since).as_secs();
            // The clock may have gone back.
            seconds.max(0)
        });
        match &self.sheet {
            Some(sheet) => {
                let doing = seconds.map(|seconds| format!("{STARTING} ({seconds} s)"));
                sheet.draw(frame, body, theme, hits, doing.as_deref());
            }
            None => draw_waiting(frame, body, theme, hits, (&self.story.0, LOOKING)),
        }
    }
}

impl App {
    /// For the key and the command.
    pub(super) fn begin_agent(&mut self) -> Vec<Effect> {
        let Some(story) = self.story_to_comment() else {
            self.messages.inform(NO_STORY);
            return Vec::new();
        };
        if self.engine != Engine::Connected {
            self.note = Some(Note::NoEngine);
            return Vec::new();
        }
        let request = AgentRequest::Look(story.clone());
        let effect = self.ask_agent(story.clone(), request, None);
        self.dialogs.push_front(Dialog::Agent(Box::new(Starting {
            account: self.account(),
            story,
            sheet: None,
            waits_for: Some((self.last_ask, self.drawn_at.get())),
            shown: Shown::default(),
        })));
        vec![effect]
    }

    fn ask_agent(
        &mut self,
        story: StoryKey,
        request: AgentRequest,
        way: Option<WayToWork>,
    ) -> Effect {
        let told = match &request {
            AgentRequest::Start(start) => Some(start.instructions.clone()),
            AgentRequest::Look(_) => None,
        };
        self.last_ask += 1;
        let (ask, account) = (self.last_ask, self.account());
        self.agents.asked.push(Asked {
            ask,
            account: account.clone(),
            story,
            starts: told.is_some(),
            way,
            told,
        });
        Effect::Send(ToEngine::Agent {
            ask,
            account,
            request: Box::new(request),
            size: self.panes.size(),
        })
    }

    fn starting(&mut self) -> Option<&mut Starting> {
        self.dialogs.iter_mut().find_map(|dialog| match dialog {
            Dialog::Agent(starting) => Some(&mut **starting),
            _ => None,
        })
    }

    /// The form, unless the user has to wait.
    fn agent_sheet(&mut self) -> Option<&mut AgentSheet> {
        let starting = self.starting()?;
        let is_free = starting.waits_for.is_none() && starting.shown.was_drawn();
        starting.sheet.as_mut().filter(|_| is_free)
    }

    /// Keeps the words of the user for the next time.
    pub(super) fn close_agent_form(&mut self) -> bool {
        let place = self
            .dialogs
            .iter()
            .position(|dialog| matches!(dialog, Dialog::Agent(_)));
        let Some(Dialog::Agent(starting)) = place.and_then(|at| self.dialogs.remove(at)) else {
            return false;
        };
        let Starting {
            account,
            story,
            sheet,
            ..
        } = *starting;
        let of = (account, story);
        match sheet {
            Some(sheet) if sheet.has_own_words() => {
                self.agents.told.insert(of, sheet.told().into());
                true
            }
            Some(_) => {
                self.agents.told.remove(&of);
                false
            }
            None => false,
        }
    }

    pub(super) fn on_agent_key(&mut self, event: KeyEvent, now: Timestamp) -> Vec<Effect> {
        let wish = match self.agent_sheet() {
            Some(sheet) => sheet.on_key(event),
            None if event.code == crossterm::event::KeyCode::Esc => AgentWish::Close,
            None => AgentWish::Nothing,
        };
        match wish {
            AgentWish::Nothing => Vec::new(),
            AgentWish::Close => {
                let ask = self.starting().and_then(|starting| starting.waits_for);
                let mut asked = self.agents.asked.iter();
                let starts = asked.any(|asked| Some(asked.ask) == ask.map(|x| x.0) && asked.starts);
                let has_words = self.close_agent_form();
                self.messages.inform(match (starts, has_words) {
                    (true, _) => STILL_STARTS,
                    (false, true) => KEPT,
                    (false, false) => NOTHING_STARTED,
                });
                Vec::new()
            }
            AgentWish::Edit => {
                let text = self.agent_sheet().map(|sheet| sheet.told().to_string());
                text.map(Effect::EditText).into_iter().collect()
            }
            AgentWish::Copy(command) => {
                self.messages.inform(COPIED);
                vec![Effect::Copy(command)]
            }
            AgentWish::Start => self.start_agent(now),
        }
    }

    fn start_agent(&mut self, now: Timestamp) -> Vec<Effect> {
        let takes_it = self
            .starting()
            .is_some_and(|starting| starting.takes_answers(now));
        let Some(sheet) = self.agent_sheet().filter(|_| takes_it) else {
            return Vec::new();
        };
        let start = match sheet.start() {
            Ok(start) => start,
            Err(why) => {
                sheet.say_problem(&why);
                return Vec::new();
            }
        };
        let way = sheet.way().cloned();
        if self.engine != Engine::Connected {
            self.note = Some(Note::NoEngine);
            return Vec::new();
        }
        let story = start.story.clone();
        let effect = self.ask_agent(story, AgentRequest::Start(Box::new(start)), way);
        let ask = self.last_ask;
        if let Some(starting) = self.starting() {
            starting.waits_for = Some((ask, now));
        }
        vec![effect]
    }

    pub(super) fn on_agent_paste(&mut self, text: &str) {
        if let Some(sheet) = self.agent_sheet() {
            sheet.on_paste(text);
        }
    }

    pub(super) fn on_agent_choice(&mut self, id: &str) {
        if let Some(sheet) = self.agent_sheet() {
            sheet.on_choice(id);
        }
    }

    pub(super) fn on_agent_click(&mut self, row: usize, column: usize) {
        if let Some(sheet) = self.agent_sheet() {
            sheet.on_click(row, column);
        }
    }

    /// What came back from the user's editor. `false` if the form isn't open.
    pub(super) fn on_agent_text(&mut self, text: Option<&str>) -> bool {
        let Some(sheet) = self.agent_sheet() else {
            return false;
        };
        if let Some(text) = text {
            sheet.edited(text.into());
        }
        true
    }

    pub(super) fn on_agent_answer(&mut self, ask: u64, answer: AgentAnswer) {
        let mut asked = self.agents.asked.iter();
        let Some(place) = asked.position(|asked| asked.ask == ask) else {
            return;
        };
        let asked = self.agents.asked.remove(place);
        let is_awaited = self
            .starting()
            .is_some_and(|starting| starting.waits_for.is_some_and(|(its, _)| its == ask));
        match answer {
            AgentAnswer::Offer(offer) if is_awaited => self.show_offer(*offer),
            AgentAnswer::Changed(offer) if is_awaited => {
                if let Some(starting) = self.starting() {
                    starting.waits_for = None;
                    // A key on its way was meant for what stood there before.
                    starting.shown = Shown::default();
                    if let Some(sheet) = &mut starting.sheet {
                        sheet.changed(*offer);
                    }
                }
            }
            AgentAnswer::Failed(why) if is_awaited => self.on_agent_failed(&why),
            AgentAnswer::NeedsLogin {
                why,
                command,
                notes,
            } if is_awaited => {
                if let Some(starting) = self.starting() {
                    starting.waits_for = None;
                    if let Some(sheet) = &mut starting.sheet {
                        sheet.say_login(&why, command, &notes);
                    }
                }
            }
            AgentAnswer::Started(session) => self.on_agent_started(session, asked, is_awaited),
            // The user has closed the form, so only what became of a start matters.
            AgentAnswer::Changed(_) if asked.starts => self.messages.fail(&format!(
                "No agent has started for {}: something changed meanwhile. Start it again to see \
                 it.",
                asked.story
            )),
            AgentAnswer::NeedsLogin { why, notes, .. } if asked.starts => {
                let text = format!(
                    "No agent has started for {}. Start it again to get the command for the login. {why} {}",
                    asked.story,
                    notes.join(" ")
                );
                self.messages.fail(text.trim_end());
            }
            AgentAnswer::Failed(why) if asked.starts => self
                .messages
                .fail(&format!("No agent has started for {}. {why}", asked.story)),
            AgentAnswer::Offer(_)
            | AgentAnswer::Changed(_)
            | AgentAnswer::NeedsLogin { .. }
            | AgentAnswer::Failed(_) => {}
        }
    }

    fn show_offer(&mut self, offer: AgentOffer) {
        let way = self
            .snapshot
            .as_ref()
            .and_then(|s| way_to_work(&offer.story, s));
        let told = self
            .starting()
            .map(|starting| (starting.account.clone(), starting.story.clone()));
        let told = told.and_then(|of| self.agents.told.get(&of).cloned());
        if let Some(starting) = self.starting() {
            starting.waits_for = None;
            starting.shown = Shown::default();
            starting.sheet = Some(AgentSheet::new(offer, way, told));
        }
    }

    /// What is written stays for another try.
    fn on_agent_failed(&mut self, why: &str) {
        let Some(starting) = self.starting() else {
            return;
        };
        starting.waits_for = None;
        if let Some(sheet) = &mut starting.sheet {
            sheet.say_problem(why);
            return;
        }
        self.close_agent_form();
        self.messages.fail(why);
    }

    fn on_agent_started(&mut self, session: Uuid, asked: Asked, is_awaited: bool) {
        if is_awaited {
            self.close_agent_form();
            // What the user still types was meant for the form.
            self.open_pane(session, false);
        } else {
            let text = format!("An agent works on {} now. It's in :agents.", asked.story);
            self.messages.inform(&text);
        }
        // They are used. Later ones for the same story aren't.
        let of = (asked.account.clone(), asked.story.clone());
        if self.agents.told.get(&of) == asked.told.as_ref() {
            self.agents.told.remove(&of);
        }
        // Another account would mean another story.
        let way = asked.way.filter(|_| asked.account == self.account());
        let now = self
            .snapshot
            .as_ref()
            .and_then(|s| way_to_work(&asked.story, s));
        // Somebody can have moved it meanwhile.
        let is_moved = way.as_ref().is_some_and(|way| {
            let s = self.snapshot.as_ref();
            let story = s.and_then(|s| s.stories.iter().find(|story| story.key == asked.story));
            let column = s
                .zip(story)
                .and_then(|(s, story)| Some(&s.columns[s.column_of(story)?]));
            now.as_ref() != Some(way) && column.is_none_or(|column| column.name != way.to)
        });
        if is_moved {
            let story = clean(&asked.story.0);
            self.messages.inform(&format!(
                "The agent has started. Somebody has moved {story}, so it stays there."
            ));
        }
        let way = way.filter(|way| now.as_ref() == Some(way));
        self.agents.to_move.extend(way.map(|way| way.action));
    }

    /// The form says where its story goes, and somebody else can move it meanwhile.
    pub(super) fn follow_agent_story(&mut self) {
        let Some(snapshot) = self.snapshot.take() else {
            return;
        };
        if let Some(starting) = self.starting() {
            let key = starting.story.clone();
            let mut stories = snapshot.stories.iter();
            let story = stories.find(|story| story.key == key);
            let column = story.and_then(|story| snapshot.column_of(story));
            let column = column.map(|at| &*snapshot.columns[at].name);
            if let Some(sheet) = &mut starting.sheet {
                sheet.follow(way_to_work(&key, &snapshot), column);
            }
        }
        self.snapshot = Some(snapshot);
    }

    /// The stories of agents that have just started.
    pub(super) fn move_for_agent(&mut self) -> Vec<Effect> {
        let moves = std::mem::take(&mut self.agents.to_move);
        if moves.is_empty() {
            return Vec::new();
        }
        self.dispatch(moves.into_iter().map(Effect::act).collect())
    }

    /// After a card was moved to where the board has the work: an agent is offered there, but
    /// never starts by itself. `None` if that isn't about this move.
    pub(super) fn offer_agent(&self, moved: &Action) -> Option<StoryKey> {
        let Action::MoveStory { key, .. } = moved else {
            return None;
        };
        let s = self.snapshot.as_ref()?;
        let story = s.stories.iter().find(|story| story.key == *key)?;
        let is_there = s.column_of(story) == Some(s.column_of_work()?);
        let is_worked_on = s
            .sessions
            .iter()
            .any(|session| session.story == *key && !session.state.is_over());
        let fits = is_there && !is_worked_on && !s.repos.is_empty();
        fits.then(|| key.clone())
            .filter(|key| self.can_start_agent(key))
    }

    /// Whether the key and a click are about this story now.
    pub(super) fn can_start_agent(&self, story: &StoryKey) -> bool {
        self.story_to_comment().as_ref() == Some(story)
            && self.panes.open().is_none()
            && self.dialogs.is_empty()
    }

    /// Nobody will answer any more.
    pub(super) fn lose_agent_answers(&mut self) {
        for asked in std::mem::take(&mut self.agents.asked) {
            if asked.starts {
                self.messages.fail(&format!(
                    "It's unclear whether an agent has started for {}. Look at :agents first.",
                    clean(&asked.story.0)
                ));
            }
        }
        if let Some(starting) = self.starting() {
            starting.waits_for = None;
            if starting.sheet.is_none() {
                self.close_agent_form();
            }
        }
    }
}

fn way_to_work(key: &StoryKey, s: &Snapshot) -> Option<WayToWork> {
    let story = s.stories.iter().find(|story| story.key == *key)?;
    WayToWork::of(story, s)
}

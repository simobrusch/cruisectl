//! The keys at the top: what works now, and where to click for it.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use super::{App, Engine};
use crate::ui::hits::{Hits, Target};
use crate::ui::key::display;
use crate::ui::screens::help::BOARD_OR_BACKLOG;
use crate::ui::screens::prompt::Kind;
use crate::ui::text::width;
use crate::ui::theme::Theme;
use crate::ui::{Cmd, ScreenId};

const GAP: &str = "   ";
/// Screens whose filter takes a person.
const KNOWS_PEOPLE: [ScreenId; 2] = [ScreenId::Board, ScreenId::Pipelines];
/// Stands for hints without room.
const MORE: &str = "…";

/// A key and what it does.
#[derive(Debug, Clone)]
pub(in crate::ui) struct Hint {
    pub keys: String,
    pub what: &'static str,
    /// What a click does. A hint for several keys has nothing to offer.
    pub target: Option<Target>,
}

impl Hint {
    pub fn new(keys: impl Into<String>, what: &'static str, target: Target) -> Self {
        Self {
            keys: keys.into(),
            what,
            target: Some(target),
        }
    }

    /// The key with its text and a gap behind.
    pub fn draw(&self, theme: Theme) -> [Span<'static>; 2] {
        if self.what.is_empty() {
            let keys = Span::styled(self.keys.clone(), theme.dim());
            return [keys, Span::raw(GAP)];
        }
        [
            Span::styled(self.keys.clone(), theme.key()),
            Span::raw(format!(" {}{GAP}", self.what)),
        ]
    }

    pub fn width(&self) -> usize {
        let what = match self.what {
            "" => 0,
            what => 1 + width(what),
        };
        width(&self.keys) + what
    }

    /// With the gap.
    fn columns(&self) -> usize {
        self.width() + GAP.len()
    }
}

/// Makes hints clickable that are drawn from the start of the row.
pub(in crate::ui) fn place<'a>(hits: &Hits, row: Rect, hints: impl IntoIterator<Item = &'a Hint>) {
    let parts = hints
        .into_iter()
        .flat_map(|hint| [(hint.width(), hint.target.clone()), (GAP.len(), None)]);
    hits.add_row(row, parts);
}

fn columns(hints: &[Hint]) -> usize {
    hints.iter().map(Hint::columns).sum()
}

impl App {
    /// The keys that work now. If they do not all fit, the last ones stay.
    pub(super) fn draw_hints(&self, frame: &mut Frame, area: Rect) {
        let (mut shown, fixed) = self.hints();
        // The last gap needs no room.
        let room = usize::from(area.width) + GAP.len();
        let more = Hint {
            keys: MORE.into(),
            what: "",
            target: Some(Target::Menu),
        };
        let is_cut = columns(&shown) + columns(&fixed) > room;
        if is_cut {
            let room = room.saturating_sub(columns(&fixed) + more.columns());
            while columns(&shown) > room {
                shown.pop();
            }
        }
        let all = shown.into_iter().chain(is_cut.then_some(more)).chain(fixed);
        let all: Vec<Hint> = all.collect();
        place(&self.hits, area, &all);
        let line: Line = all.iter().flat_map(|hint| hint.draw(self.theme)).collect();
        frame.render_widget(line, area);
    }

    /// Hints that may be left out, and those that always stay.
    pub(super) fn hints(&self) -> (Vec<Hint>, Vec<Hint>) {
        if self.can_cancel_drag() {
            let esc = Target::key(crossterm::event::KeyCode::Esc);
            return (Vec::new(), vec![Hint::new("Esc", "Cancel", esc)]);
        }
        if let Some(prompt) = &self.prompt {
            return (Vec::new(), self.prompt_hints(prompt.kind));
        }
        if self.is_typing() {
            return (Vec::new(), self.typing_hints());
        }
        // The question shows its own keys.
        if self.dialog().is_some() {
            return (Vec::new(), Vec::new());
        }
        if let Some(following) = self.following_hints() {
            return (following, Vec::new());
        }
        self.hints_behind()
    }

    fn prompt_hints(&self, kind: Kind) -> Vec<Hint> {
        use crossterm::event::KeyCode::{Enter, Esc, Tab};
        let key = |keys: &str, what, code| Hint::new(keys, what, Target::key(code));
        if kind == Kind::Command {
            return vec![
                key("Enter", "Run", Enter),
                key("Tab", "Complete", Tab),
                key("Esc", "Cancel", Esc),
            ];
        }
        let keep = match (&self.detail, self.panes.open()) {
            (Some(_), _) | (_, Some(_)) => "Keep the search",
            _ => "Keep the filter",
        };
        let mut hints = vec![key("Enter", keep, Enter), key("Esc", "Clear it", Esc)];
        let page = self.pages.get(self.open).filter(|_| self.detail.is_none());
        if page.is_some_and(|page| KNOWS_PEOPLE.contains(&page.id)) {
            hints.extend([
                Hint::new("@name", "One person", Target::Text("@")),
                Hint::new("@me", "Mine", Target::Text("@me")),
            ]);
        }
        hints
    }

    /// Those of the help or the screen, whatever is asked on top of it.
    pub(super) fn hints_behind(&self) -> (Vec<Hint>, Vec<Hint>) {
        if self.help.is_some() {
            let keys = [Cmd::MoveDown, Cmd::MoveUp, Cmd::CommandPrompt, Cmd::Back];
            return (Vec::new(), self.key_hints(&keys));
        }
        let optional = match (self.engine, &self.snapshot, self.pages.get(self.open)) {
            (Engine::Stopped | Engine::OtherVersion, _, _) => {
                let key = self.restart_key();
                vec![Hint::new(key, "Restart the engine", Target::Restart)]
            }
            (Engine::Late, _, _) => {
                let key = self.restart_key();
                vec![Hint::new(key, "Try again", Target::Restart)]
            }
            (Engine::Connected, ..) if self.panes.open().is_some() => {
                let pane = self.panes.open().into_iter();
                pane.flat_map(|pane| self.pane_hints(pane)).collect()
            }
            (Engine::Connected, ..) if self.awaits_story() => self.key_hints(&[Cmd::Back]),
            (Engine::Connected, Some(snapshot), Some(page)) => {
                let mut available = match &self.detail {
                    Some(detail) => detail.available(snapshot),
                    None => {
                        let can_open = page.screen.current(snapshot).is_some();
                        let mut cmds = in_order(page.screen.available(snapshot), can_open);
                        if self.story_to_comment().is_some() {
                            cmds.extend([Cmd::Comment, Cmd::LogTime]);
                        }
                        cmds
                    }
                };
                if self.has_failed_look() && !available.contains(&Cmd::Reload) {
                    // A narrow window leaves out the last ones first.
                    let at = available.iter().position(|cmd| *cmd == Cmd::LogTime);
                    available.insert(at.unwrap_or(available.len()), Cmd::Reload);
                }
                if self.story_to_comment().is_some() {
                    available.push(Cmd::StartAgent);
                }
                self.key_hints(&available)
            }
            _ => Vec::new(),
        };
        let optional = if self.engine == Engine::Connected {
            [optional, self.split_hints()].concat()
        } else {
            optional
        };
        (optional, self.key_hints(&[Cmd::CommandPrompt, Cmd::Help]))
    }

    fn name_of_open(&self) -> Option<&'static str> {
        self.detail.as_ref()?.name_of_open(self.snapshot.as_ref()?)
    }

    fn name_in_code(&self, cmd: Cmd) -> Option<&'static str> {
        let (detail, snapshot) = (self.detail.as_ref()?, self.snapshot.as_ref()?);
        detail.name_in_code(cmd, snapshot)
    }

    fn name_in_talk(&self, cmd: Cmd) -> Option<&'static str> {
        self.detail
            .as_ref()?
            .name_in_talk(cmd, self.snapshot.as_ref()?)
    }

    /// Commands without a key are left out.
    fn key_hints(&self, cmds: &[Cmd]) -> Vec<Hint> {
        let hint = |cmd: &Cmd| {
            let mut bindings = self.keymap.bindings().iter();
            let binding = bindings.find(|binding| binding.action.cmd == *cmd)?;
            let on_work = self.name_on_work(*cmd);
            let on_pr = self.name_in_talk(*cmd).or_else(|| self.name_in_code(*cmd));
            let what = match cmd {
                _ if on_work.is_some() => on_work.unwrap_or_default(),
                _ if on_pr.is_some() => on_pr.unwrap_or_default(),
                Cmd::Filter if self.detail.is_some() => "Search",
                Cmd::Filter => "Filter",
                Cmd::Browser => "Browser",
                Cmd::Answer => "Answer",
                Cmd::EditComment => "Edit comment",
                Cmd::Reload => "Reload",
                Cmd::Shell => "New shell",
                Cmd::Sprints => "Sprints",
                Cmd::Stop => "Stop",
                Cmd::Approve if self.doubt().is_some() => "Settled",
                Cmd::Story => "Story",
                Cmd::ToggleSprint if !self.board().has_sprints() => BOARD_OR_BACKLOG,
                Cmd::Open => self.name_of_open().unwrap_or(binding.action.description),
                _ => binding.action.description,
            };
            let keys = display(binding.keys.first()?);
            Some(Hint::new(keys, what, self.offer(*cmd)))
        };
        cmds.iter().filter_map(hint).collect()
    }
}

/// A small window has no room for the last ones, so the way back comes first
/// and opening an item before the special keys of a screen.
fn in_order(own: Vec<Cmd>, can_open: bool) -> Vec<Cmd> {
    let (mut cmds, others): (Vec<_>, Vec<_>) = own.into_iter().partition(|cmd| *cmd == Cmd::Back);
    cmds.extend(others);
    if can_open {
        let filter = cmds.iter().position(|cmd| *cmd == Cmd::Filter);
        cmds.insert(filter.map_or(cmds.len(), |index| index + 1), Cmd::Open);
    }
    cmds
}

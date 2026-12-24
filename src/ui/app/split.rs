//! Commands for panes and tabs. Everything that changes the arrangement goes
//! through [`App::arrange`], also what the mouse does.

use super::panes::LIST;
use super::{App, Effect};
use crate::ui::hits::Target;
use crate::ui::layout::{Direction, Flow, Shows, Tab, Tabs};
use crate::ui::pane::Pane;
use crate::ui::{Cmd, PaneCmd, ScreenId};

/// How far one key moves a border.
const COLUMNS: i16 = 4;
const ROWS: i16 = 2;

const ELSEWHERE: &str = "Panes are in :agents.";
const NOT_THERE: &str = "There is no pane there.";
const ONLY_PANE: &str = "There is only one pane here.";
const ONLY_TAB: &str = "There is only one tab.";
const LAST_PANE: &str = "This is the last pane.";
pub(super) const TOO_MANY: &str = "There are too many panes. Close one first.";
const NO_ROOM: &str = "There is no room for that.";
const ONE_AT_A_TIME: &str = "This window has room for one pane at a time.";

impl App {
    /// `count` is the number typed before the key.
    pub(super) fn run_on_panes(&mut self, cmd: PaneCmd, count: Option<usize>) -> Vec<Effect> {
        if !self.panes.is_shown {
            let offer = Target::Cmd(Cmd::Show(ScreenId::Agents));
            self.messages.inform_with(ELSEWHERE, Some(offer));
            return Vec::new();
        }
        self.follow_story();
        let focused = self.panes.session_in(self.panes.focused());
        let closed = focused.filter(|_| cmd == PaneCmd::Close);
        match self.rearranged(cmd, count) {
            Ok(tabs) => {
                let was_split = self.panes.visible().len() > 1;
                self.arrange(tabs);
                self.say_if_hidden(was_split);
                if let Some(session) = closed {
                    self.say_closed(session);
                }
            }
            Err("") => {}
            Err(text) => self.messages.inform(text),
        }
        Vec::new()
    }

    /// The new arrangement, or what to say instead.
    fn rearranged(&mut self, cmd: PaneCmd, count: Option<usize>) -> Result<Tabs, &'static str> {
        let tabs = &self.panes.tabs;
        let place = tabs.position();
        let number = tabs.list().len();
        match cmd {
            PaneCmd::Split(flow) => tabs.split(flow, LIST).ok_or(TOO_MANY),
            PaneCmd::NewTab => tabs.open("", LIST).ok_or(TOO_MANY),
            PaneCmd::ToNewTab => tabs.to_new_tab("").ok_or(ONLY_PANE),
            PaneCmd::NextTab | PaneCmd::PreviousTab if number < 2 => Err(ONLY_TAB),
            PaneCmd::NextTab => Ok(tabs.go_to((place + 1) % number)),
            PaneCmd::PreviousTab => Ok(tabs.go_to((place + number - 1) % number)),
            PaneCmd::Close => self.without_pane(),
            PaneCmd::Choose => Err(self.choose_pane()),
            PaneCmd::TypeTogether => Err(self.switch_together()),
            _ if self.panes.count() < 2 => Err(ONLY_PANE),
            PaneCmd::Move(to) => Ok(tabs.change(|tab| tab.move_to(to))),
            PaneCmd::Swap => Ok(tabs.change(Tab::swap)),
            PaneCmd::Equal => Ok(tabs.change(Tab::equal)),
            PaneCmd::Arrange(how) => Ok(tabs.change(|tab| tab.arrange(how))),
            PaneCmd::Zoom | PaneCmd::Grow(_) | PaneCmd::Shrink(_) if self.is_one_at_a_time() => {
                Err(ONE_AT_A_TIME)
            }
            PaneCmd::Zoom => Ok(tabs.change(Tab::zoom)),
            PaneCmd::Grow(flow) => self.resized(flow, step(flow, count)),
            PaneCmd::Shrink(flow) => self.resized(flow, -step(flow, count)),
        }
    }

    fn resized(&self, flow: Flow, by: i16) -> Result<Tabs, &'static str> {
        let space = self.panes.space();
        let tabs = self.panes.tabs.change(|tab| tab.resize(space, flow, by));
        let is_same = tabs == self.panes.tabs;
        if is_same { Err(NO_ROOM) } else { Ok(tabs) }
    }

    /// What ran there goes on. The last pane becomes the list instead.
    fn without_pane(&mut self) -> Result<Tabs, &'static str> {
        let focused = self.panes.focused();
        if let Some(tabs) = self.panes.tabs.close(focused) {
            return Ok(tabs);
        }
        if self.is_list(focused) {
            return Err(LAST_PANE);
        }
        self.show_in_pane(LIST);
        Err("")
    }

    /// Gives the pane on this side the focus.
    pub(super) fn go_to_pane(&mut self, to: Direction) {
        self.follow_story();
        let space = self.panes.space();
        let tabs = self.panes.tabs.change(|tab| tab.focus(space, to));
        if tabs == self.panes.tabs {
            self.messages.inform(NOT_THERE);
        } else {
            self.arrange(tabs);
        }
    }

    /// Whether the window is too small for the panes of this tab.
    pub(super) fn is_one_at_a_time(&self) -> bool {
        let is_zoomed = self.panes.tabs.current().is_zoomed();
        !is_zoomed && self.panes.count() > 1 && self.panes.visible().len() < 2
    }

    /// Else a new pane would seem to have taken the place of the others.
    fn say_if_hidden(&mut self, was_split: bool) {
        if !was_split && self.is_one_at_a_time() {
            self.messages.inform(ONE_AT_A_TIME);
        } else if was_split && self.is_one_at_a_time() {
            let text = format!("{ONE_AT_A_TIME} The others are still there.");
            self.messages.inform(&text);
        }
    }

    /// Takes another arrangement, with the story that belongs to its focused
    /// pane. Who was typing goes on, if there is a program in both panes and the
    /// tab is the same.
    pub(super) fn arrange(&mut self, tabs: Tabs) {
        let place = |tabs: &Tabs| (tabs.position(), tabs.list().len());
        let is_other_tab = place(&tabs) != place(&self.panes.tabs);
        let is_other_pane = tabs.current().focused() != self.panes.focused();
        let is_open = |pane: &Pane| pane.is_typing() && !pane.has_ended();
        let was_typing = self.panes.open().is_some_and(is_open);
        if is_other_pane && let Some(terminal) = self.panes.open_mut() {
            terminal.leave_typing();
        }
        self.put_story_away();
        self.panes.set(tabs);
        self.take_story_out();
        if is_other_tab {
            self.end_together();
        }
        if is_other_pane && let Some(terminal) = self.panes.open_mut() {
            // It may still be typing with others, but the user no longer is.
            if was_typing && !is_other_tab && !terminal.has_ended() {
                terminal.begin_typing();
            } else {
                terminal.leave_typing();
            }
        }
        self.last_click = None;
        self.follow_typing();
    }

    /// Shows something else in the pane with the focus. What was there goes on.
    pub(super) fn show_in_pane(&mut self, what: Shows) {
        self.leave_stories();
        let focused = self.panes.focused();
        self.panes.forget_start(focused);
        self.arrange(self.panes.tabs.show(focused, what));
    }

    /// Goes to the screen with the panes, which are as they were.
    pub(super) fn go_to_agents(&mut self) {
        if !self.panes.is_shown {
            self.show(ScreenId::Agents);
        }
        self.help = None;
    }
}

fn step(flow: Flow, count: Option<usize>) -> i16 {
    let usual = match flow {
        Flow::Row => COLUMNS,
        Flow::Column => ROWS,
    };
    count.map_or(usual, |count| i16::try_from(count).unwrap_or(i16::MAX))
}

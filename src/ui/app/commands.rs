//! What a command does, whether it comes from a key, the prompt or the mouse.

use super::panes::LIST;
use super::questions::Question;
use super::{App, Effect, Engine};
use crate::domain::{BoardKind, Doubt, ItemRef, Snapshot, Unsaved};
use crate::ui::command::{self, Cmd, ScreenId};
use crate::ui::hits::Target;
use crate::ui::key::display;
use crate::ui::layout::Direction;
use crate::ui::screens::detail::Detail;
use crate::ui::screens::help::Help;
use crate::ui::screens::prompt::{Kind, Prompt};
use crate::ui::unsaved::{behind, off_the_board};

const NOT_HERE: &str = "Close this first.";

impl App {
    pub(super) fn run_typed(&mut self, text: &str) -> Vec<Effect> {
        if text.trim().is_empty() {
            return Vec::new();
        }
        if let Some(command) = command::ai(text) {
            self.help = None;
            return self.ask_ai(command);
        }
        match command::parse(text) {
            Ok(Cmd::Help) if self.help.is_some() => Vec::new(),
            Ok(cmd) => self.run(cmd),
            Err(problem) => {
                let help = Target::Typed(":help");
                self.messages.fail_with(&problem, Some(help));
                Vec::new()
            }
        }
    }

    pub(super) fn run(&mut self, cmd: Cmd) -> Vec<Effect> {
        self.forget_way_out();
        match cmd {
            Cmd::Rerun if self.can_restart() => return self.on_restart_key(),
            Cmd::Rerun if self.engine == Engine::Starting => {}
            Cmd::CommandPrompt => {
                self.prompt = Some(Prompt::new(Kind::Command, &self.typed_commands));
            }
            Cmd::Show(id) => self.show(id),
            Cmd::Sync => {
                self.say_when_it_syncs();
                return self.sync();
            }
            Cmd::Redraw => self.redraws += 1,
            Cmd::NewStory if self.help.is_none() => return self.write_story(),
            Cmd::Unsent => {
                self.help = None;
                self.show_unsent();
            }
            Cmd::Sprints if self.help.is_none() => return self.open_sprints(),
            Cmd::Sprint(cmd) => {
                self.help = None;
                return self.run_on_sprints(cmd);
            }
            Cmd::Quit => return self.ask_to_quit(),
            Cmd::Pane(cmd) if self.help.is_none() => return self.run_on_panes(cmd, None),
            Cmd::Shutdown => return self.shut_down(false),
            Cmd::Shell => return self.open_shell(),
            Cmd::LeaveTyping => {
                if let Some(pane) = self.panes.open_mut() {
                    pane.leave_typing();
                }
                self.follow_typing();
            }
            Cmd::NotReady(_) => self.messages.inform(&cmd.notice().unwrap_or_default()),
            // Their forms take the keys, so there has to be something to look at.
            Cmd::Link | Cmd::Merge | Cmd::OpenPr | Cmd::StartRun | Cmd::Ready(_)
                if self.shows_no_item() =>
            {
                self.messages.inform(NOT_HERE);
            }
            Cmd::Help => {
                let board = self.board();
                self.help = match self.help {
                    Some(_) => None,
                    None => Some(Help::new(&self.keymap, board)),
                }
            }
            Cmd::Back if self.help.is_some() => self.help = None,
            _ => match &mut self.help {
                Some(help) => help.on_cmd(cmd),
                None if cmd == Cmd::Filter => {
                    if let Some(detail) = &mut self.detail {
                        detail.begin_search();
                    }
                    self.prompt = Some(Prompt::new(Kind::Filter, &self.typed_filters));
                }
                None => return self.run_on_screen(cmd),
            },
        }
        Vec::new()
    }

    /// What the board has. Until it is there, sprints are likely.
    pub(super) fn board(&self) -> BoardKind {
        let snapshot = self.snapshot.as_ref();
        snapshot.map(|s| s.board).unwrap_or_default()
    }

    /// What the cursor is on, if the user can say that it's settled.
    pub(super) fn doubt(&self) -> Option<Doubt> {
        let page = self.pages.get(self.open).filter(|_| {
            self.detail.is_none() && self.help.is_none() && self.panes.open().is_none()
        });
        page?.screen.doubt(self.snapshot.as_ref()?)
    }

    pub(super) fn show(&mut self, id: ScreenId) {
        let Some(index) = self.pages.iter().position(|page| page.id == id) else {
            return;
        };
        self.help = None;
        let (was_shown, is_shown) = (self.panes.is_shown, id == ScreenId::Agents);
        if was_shown && is_shown {
            // Who asks for the list again wants to see it.
            return self.show_in_pane(LIST);
        }
        if was_shown {
            self.follow_story();
            self.put_story_away();
            self.end_drag();
            self.end_together();
        }
        self.leave_stories();
        self.open = index;
        self.panes.is_shown = is_shown;
        self.take_story_out();
        self.panes.settle();
        self.follow_typing();
    }

    /// What is not kept yet, and the end.
    pub(super) fn quit(&mut self) -> Vec<Effect> {
        self.end_drag();
        self.keep_panes()
            .into_iter()
            .chain([Effect::Quit])
            .collect()
    }

    fn run_on_screen(&mut self, cmd: Cmd) -> Vec<Effect> {
        if self.fell_back.get() {
            return Vec::new();
        }
        if self.run_around_panes(cmd) {
            return Vec::new();
        }
        if let Some(effects) = self.run_on_session(cmd) {
            return effects;
        }
        if let Some(effects) = self.run_on_works(cmd) {
            return effects;
        }
        // Below what was said about a pull request, a comment is for that one, and on its
        // lines for those.
        let is_for_pr = cmd == Cmd::Comment && (self.is_in_talk() || self.is_in_code());
        let is_post = matches!(
            cmd,
            Cmd::Comment | Cmd::Answer | Cmd::EditComment | Cmd::LogTime
        );
        if is_post && !is_for_pr {
            return self.write_post(cmd);
        }
        if cmd == Cmd::StartAgent {
            return self.begin_agent();
        }
        if let Cmd::Ready(cmd) = cmd {
            return self.run_ready(cmd);
        }
        let unsent = self.unsent_at_cursor().filter(|_| cmd == Cmd::Open);
        if let Some(id) = unsent {
            return self.open_unsent(id);
        }
        if cmd == Cmd::Open && self.has_link_at_cursor() {
            return self.open_links();
        }
        if cmd == Cmd::Reload && self.has_failed_look() {
            return self.look_again();
        }
        if let Some(doubt) = self.doubt().filter(|_| cmd == Cmd::Approve) {
            self.dialogs.push_front(Question::seen(doubt).into());
            return Vec::new();
        }
        if let Some(effects) = self.run_on_github(cmd) {
            return effects;
        }
        if cmd == Cmd::ToSprint && self.choose_sprint() {
            return Vec::new();
        }
        let (Some(snapshot), Some(page)) = (&self.snapshot, self.pages.get_mut(self.open)) else {
            return Vec::new();
        };
        if cmd == Cmd::Undo {
            return self.undo_latest();
        }
        if cmd == Cmd::Edit {
            return self.edit_here();
        }
        let (effects, notice) = match &mut self.detail {
            Some(detail) if cmd == Cmd::Back => {
                if !detail.end_search() {
                    self.go_back();
                }
                return Vec::new();
            }
            Some(_) if cmd == Cmd::Browser => return self.open_page(),
            Some(_) if cmd == Cmd::Reload => {
                self.read_again();
                return Vec::new();
            }
            Some(detail) => (detail.on_cmd(cmd, snapshot), detail.take_notice()),
            None => {
                let item = page.screen.current(snapshot).filter(|_| cmd == Cmd::Open);
                if let Some(ItemRef::Story(key)) = &item
                    && let Some(key) = off_the_board(key)
                {
                    return self.edit_story(&key);
                }
                if let Some(story) = item.as_ref().and_then(|item| unsaved_in(item, snapshot)) {
                    let story = story.clone();
                    return self.open_unsaved(&story);
                }
                if let Some(item) = item {
                    match Detail::open(&item, snapshot) {
                        Ok(detail) => self.detail = Some(detail),
                        Err(text) => self.messages.inform(&text),
                    }
                    return Vec::new();
                }
                (page.screen.on_cmd(cmd, snapshot), page.screen.take_notice())
            }
        };
        if let Some(notice) = notice {
            let offer = self.offer_in(&notice);
            let text = self.with_keys(notice);
            self.messages.inform_with(&text, offer);
        }
        self.dispatch(effects)
    }

    /// For the way to another pane, and for a pane whose story isn't there yet.
    /// `false` if the command is for something else.
    fn run_around_panes(&mut self, cmd: Cmd) -> bool {
        if self.panes.is_shown
            && let Some(to) = direction(cmd)
        {
            self.go_to_pane(to);
            return true;
        }
        let awaits = self.awaits_story();
        if awaits && cmd == Cmd::Back {
            let focused = self.panes.focused();
            self.panes.awaited.remove(&focused);
            self.follow_story();
        }
        awaits
    }

    /// Fills in the key of an action that a notice names as `{action}`, because
    /// screens do not know the keys of the user.
    pub(super) fn with_keys(&self, notice: String) -> String {
        let mut bindings = self.keymap.bindings().iter();
        let name = |action: &str| format!("{{{action}}}");
        let Some(binding) = bindings.find(|b| notice.contains(&name(b.action.name))) else {
            return notice;
        };
        let keys = binding.keys.first().map(|keys| display(keys));
        keys.map_or("This key has no use here.".into(), |keys| {
            notice.replace(&name(binding.action.name), &keys)
        })
    }

    /// What a notice tells the user to use: the action that it names as
    /// `{action}`, or a command that opens a screen.
    pub(super) fn offer_in(&self, notice: &str) -> Option<Target> {
        let mut bindings = self.keymap.bindings().iter();
        let action = bindings.find(|b| notice.contains(&format!("{{{}}}", b.action.name)));
        let mut words = notice.split_whitespace();
        let screen = words.find_map(|word| {
            let name = word.strip_prefix(':')?.trim_end_matches('.');
            let cmd = command::parse(name).ok()?;
            matches!(cmd, Cmd::Show(_)).then_some(cmd)
        });
        let action = action.map(|binding| binding.action.cmd);
        action.or(screen).map(Target::Cmd)
    }
}

fn direction(cmd: Cmd) -> Option<Direction> {
    match cmd {
        Cmd::PaneLeft => Some(Direction::Left),
        Cmd::PaneDown => Some(Direction::Down),
        Cmd::PaneUp => Some(Direction::Up),
        Cmd::PaneRight => Some(Direction::Right),
        _ => None,
    }
}

/// The story behind an item that isn't in Jira yet.
fn unsaved_in<'a>(item: &ItemRef, s: &'a Snapshot) -> Option<&'a Unsaved> {
    match item {
        ItemRef::Story(key) => behind(key, s),
        _ => None,
    }
}

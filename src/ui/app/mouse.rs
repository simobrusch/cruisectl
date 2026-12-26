//! What the mouse does: a click ends where the key for the same action does,
//! so it asks, waits and refuses in the same way.
//!
//! It counts only for what the last frame showed. Whatever changed since then
//! gets no click that was meant for something else.

use crossterm::event::{KeyCode, MouseButton, MouseEvent, MouseEventKind};
use jiff::{SignedDuration, Timestamp};
use ratatui::layout::Position;

use super::dialogs::Dialog;
use super::shown::was_before;
use super::{App, Effect};
use crate::ui::Cmd;
use crate::ui::command;
use crate::ui::hits::{Hit, Pane, RowId, Spot, Target};
use crate::ui::screens::post::PostWish;
use crate::ui::screens::prompt::{Kind, Prompt, Typed};

/// Two clicks within this time open what the first one selected.
const DOUBLE: SignedDuration = SignedDuration::from_millis(400);
const TOO_SOON: &str = "The second click came too soon, so it did nothing.";
/// How far one step of the wheel goes.
const LINES: isize = 3;

/// A click that may be the first of two.
#[derive(Debug)]
pub(super) struct Click {
    target: Target,
    place: Position,
    at: Timestamp,
    /// How many snapshots the clicked frame knew.
    snapshots: Option<u64>,
}

impl Click {
    /// Whether another click at this time can be the second one.
    fn is_soon(&self, now: Timestamp) -> bool {
        (SignedDuration::ZERO..=DOUBLE).contains(&now.duration_since(self.at))
    }

    /// Whether the click selected something, which can move it by a few rows.
    fn can_move(&self) -> bool {
        matches!(self.target, Target::Spot(_) | Target::Row(..))
    }
}

impl App {
    /// `now` is when it happened.
    pub fn on_mouse(&mut self, event: MouseEvent, now: Timestamp) -> Vec<Effect> {
        if !self.mouse {
            return Vec::new();
        }
        // Some terminals report every move.
        if event.kind != MouseEventKind::Moved {
            self.forget_way_out();
            self.made = None;
        }
        if let Some(effects) = self.on_story_mouse(event, now) {
            return effects;
        }
        if let Some(effects) = self.on_split_mouse(event, now) {
            return effects;
        }
        if let Some(effects) = self.on_pane_mouse(event, now) {
            return effects;
        }
        let place = Position::new(event.column, event.row);
        // The user had not seen the last frame at that time.
        let is_early =
            matches!(event.kind, MouseEventKind::Down(_)) && was_before(now, self.drawn_at.get());
        let is_left = event.kind == MouseEventKind::Down(MouseButton::Left);
        let is_second = is_left && self.is_second(place, now);
        if is_early && !self.takes_early(place, now, is_second) {
            self.last_click = None;
            return Vec::new();
        }
        if matches!(event.kind, MouseEventKind::Down(button) if button != MouseButton::Left)
            || is_scroll(event.kind)
        {
            self.last_click = None;
        }
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let effects = self.on_click(place, now);
                self.take_story(place);
                effects
            }
            MouseEventKind::Down(MouseButton::Right) => self.on_right_click(place),
            MouseEventKind::ScrollDown => self.on_wheel(place, KeyCode::Down, now),
            MouseEventKind::ScrollUp => self.on_wheel(place, KeyCode::Up, now),
            _ => Vec::new(),
        }
    }

    /// The window has another size.
    pub fn on_resize(&mut self) {
        self.last_click = None;
        self.hits.clear();
        self.end_drag();
    }

    /// The first click on a session in another pane has selected it.
    pub(super) fn note_click(&mut self, target: Target, place: Position, at: Timestamp) {
        let snapshots = self.seen.borrow().as_ref().map(|seen| seen.snapshots);
        self.last_click = Some(Click {
            target,
            place,
            at,
            snapshots,
        });
    }

    /// Whether a click is the second one on something that can move.
    fn is_second(&self, place: Position, now: Timestamp) -> bool {
        let last = self.last_click.as_ref();
        last.is_some_and(|last| last.is_soon(now) && last.can_move() && last.place == place)
    }

    /// What the click is for, and whether it is the second one on that, with
    /// nothing else between them. What was selected can move by a few rows
    /// because of the first click, so at the same place the second one is for
    /// the same thing, unless the frame has new data.
    fn count_click(&mut self, hit: Target, place: Position, now: Timestamp) -> (Target, bool) {
        let snapshots = self.seen.borrow().as_ref().map(|seen| seen.snapshots);
        let last = self.last_click.take().filter(|last| {
            let has_moved = last.can_move() && (last.place, last.snapshots) == (place, snapshots);
            last.is_soon(now) && (last.target == hit || has_moved)
        });
        if let Some(last) = last {
            return (last.target, true);
        }
        // What is hidden moves on with each click.
        if matches!(hit, Target::Spot(Spot::Near(_))) {
            return (hit, false);
        }
        self.last_click = Some(Click {
            target: hit.clone(),
            place,
            at: now,
            snapshots,
        });
        (hit, false)
    }

    fn on_click(&mut self, place: Position, now: Timestamp) -> Vec<Effect> {
        let Some(hit) = self.take_hit(place) else {
            return Vec::new();
        };
        let (target, is_double) = self.count_click(hit.target, place, now);
        let hit = Hit { target, ..hit };
        if self.prompt.is_some() {
            if hit.target.is_for_text() {
                return self.on_prompt_click(&hit, place);
            }
            self.leave_prompt();
        }
        if self.dialog().is_some() {
            return self.on_dialog_click(&hit, place, is_double, now);
        }
        if self.is_repeated(&hit.target, now) {
            // Nobody misses a second step back.
            if hit.target != Target::Cmd(Cmd::Back) {
                self.messages.inform(TOO_SOON);
            }
            return Vec::new();
        }
        self.act(hit.target, is_double)
    }

    /// Whether this is the second click on something whose first one has done
    /// it already.
    fn is_repeated(&mut self, target: &Target, now: Timestamp) -> bool {
        let cmd = match target {
            Target::Change(cmd, plan) if self.plan(*cmd).as_ref() == Some(&**plan) => *cmd,
            // The way back has several steps, and a double click is one.
            Target::Cmd(cmd) if !cmd.only_looks() || *cmd == Cmd::Back => *cmd,
            Target::Undo(_) => Cmd::Undo,
            // It does nothing at all, or nothing that must not happen twice.
            _ => return false,
        };
        let is_soon =
            |at: Timestamp| (SignedDuration::ZERO..=DOUBLE).contains(&now.duration_since(at));
        let is_repeated = self
            .last_run
            .is_some_and(|(last, at)| last == cmd && is_soon(at));
        if !is_repeated {
            self.last_run = Some((cmd, now));
        }
        is_repeated
    }

    /// What is there, and forgets what a key would forget as well.
    pub(super) fn take_hit(&mut self, place: Position) -> Option<Hit> {
        let hit = self.hits.at(place)?;
        self.note = None;
        self.forget_keys();
        self.messages.drop_seen();
        Some(hit)
    }

    /// Who clicks elsewhere has found what was looked for, or needs no command.
    pub(super) fn leave_prompt(&mut self) {
        let is_filter = self.prompt.as_ref().is_some_and(|p| p.kind == Kind::Filter);
        self.on_typed(if is_filter {
            Typed::Submitted
        } else {
            Typed::Cancelled
        });
    }

    fn on_prompt_click(&mut self, hit: &Hit, place: Position) -> Vec<Effect> {
        let Some(prompt) = &mut self.prompt else {
            return Vec::new();
        };
        prompt.is_clicked |= !matches!(hit.target, Target::Input { .. });
        let typed = match &hit.target {
            Target::Key(key) => prompt.on_key(*key),
            Target::Text(text) => {
                prompt.insert(text);
                Typed::Changed
            }
            Target::Completion(name) => {
                prompt.fill_in(name);
                Typed::Changed
            }
            Target::Input { text, limit } => {
                prompt.point(text, *limit, column(hit, place));
                Typed::Changed
            }
            _ => Typed::Changed,
        };
        self.on_typed(typed)
    }

    fn on_dialog_click(
        &mut self,
        hit: &Hit,
        place: Position,
        is_double: bool,
        now: Timestamp,
    ) -> Vec<Effect> {
        let is_seen = |dialog: &Dialog| dialog.takes_answers(now);
        if matches!(hit.target, Target::Key(_)) && !self.dialogs.front().is_some_and(is_seen) {
            return Vec::new();
        }
        match (&hit.target, self.dialogs.front_mut()) {
            (Target::Key(key), Some(_)) => self.on_dialog_key(*key, now),
            (Target::Input { text, limit }, Some(Dialog::Choices(choices))) => {
                choices.point(text, *limit, column(hit, place));
                Vec::new()
            }
            (Target::Input { text, limit }, Some(Dialog::Sprint(sprint))) => {
                sprint.point(text, *limit, column(hit, place));
                Vec::new()
            }
            (Target::Choice(id), Some(Dialog::Sprint(sprint))) => {
                if sprint.select(id) && is_double {
                    return self.on_dialog_key(KeyCode::Enter.into(), now);
                }
                Vec::new()
            }
            (Target::Field { row, limit }, Some(Dialog::Story(_))) => {
                self.on_form(|form| form.on_click(*row, *limit, column(hit, place)))
            }
            (Target::Choice(id), Some(Dialog::Story(_))) => {
                self.on_form(|form| form.on_choice(id, is_double))
            }
            (Target::Field { row, limit }, Some(Dialog::Post(_))) => self.on_sheet(|sheet| {
                sheet.on_click(*row, *limit, column(hit, place));
                PostWish::Nothing
            }),
            (Target::Choice(id), Some(Dialog::Post(_))) => {
                self.on_sheet(|sheet| sheet.on_choice(id))
            }
            (Target::Field { row, .. }, Some(Dialog::Agent(_))) => {
                self.on_agent_click(*row, column(hit, place));
                Vec::new()
            }
            (Target::Choice(id), Some(Dialog::Agent(_))) => {
                self.on_agent_choice(id);
                Vec::new()
            }
            (Target::Choice(id), Some(Dialog::Choices(choices))) => {
                if choices.select(id) && is_double {
                    return self.on_dialog_key(KeyCode::Enter.into(), now);
                }
                Vec::new()
            }
            (Target::Input { text, limit }, Some(Dialog::Typed(typed))) => {
                typed.point(text, *limit, column(hit, place));
                Vec::new()
            }
            (Target::Input { text, limit }, Some(Dialog::Form(form))) => {
                form.point(text, *limit, column(hit, place));
                Vec::new()
            }
            (Target::Choice(id), Some(Dialog::Form(form))) => {
                let step = form.on_choice(id, is_double);
                self.on_form_step(step)
            }
            (Target::Choice(id), Some(Dialog::Ideas(ideas))) => {
                ideas.select(id);
                Vec::new()
            }
            (Target::Choice(id), Some(Dialog::Menu(menu))) => {
                if menu.select(id) {
                    return self.on_dialog_key(KeyCode::Enter.into(), now);
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// Does what the target says, if it is still there.
    pub(super) fn act(&mut self, target: Target, is_double: bool) -> Vec<Effect> {
        match target {
            Target::Cmd(cmd) if self.help.is_some() && !cmd.only_looks() => {
                self.say_what_help_is_for(cmd);
                Vec::new()
            }
            Target::Cmd(cmd) if self.is_still_meant(cmd) => self.run(cmd),
            Target::Undo(offer) => self.undo_offered(&offer),
            Target::Change(cmd, plan) => {
                if self.plan(cmd).as_ref() == Some(&*plan) {
                    return self.run(cmd);
                }
                self.say_changed();
                Vec::new()
            }
            Target::Typed(text) => self.run_or_fill_in(text),
            Target::Restart if self.can_restart() => self.on_restart_key(),
            Target::Menu if self.is_same_place() => {
                self.open_menu();
                Vec::new()
            }
            Target::Spot(spot) => {
                let opens = is_double && !matches!(spot, Spot::Near(_) | Spot::Column(_));
                if self.select(&spot) && opens {
                    return self.run(Cmd::Open);
                }
                Vec::new()
            }
            Target::Unsaved(id, step) => self.on_step(id, step),
            Target::Post(id) => self.open_unsent(id),
            Target::Sprint(step) => self.on_sprint_step(step),
            Target::ToSprint(name, plan) => self.move_to_sprint(&name, &plan),
            Target::Item(item) => {
                self.open_made(&item);
                Vec::new()
            }
            Target::Folder(folder) => self.start_shell(folder),
            Target::Row(row, link) => self.on_row(&row, link.filter(|_| is_double), is_double),
            _ => Vec::new(),
        }
    }

    /// A change needs a screen to be for something.
    fn say_what_help_is_for(&mut self, cmd: Cmd) {
        let keys = self.keys_for(cmd).filter(|_| !cmd.is_later());
        if let Some(keys) = keys {
            let text = match cmd {
                Cmd::Undo => format!("Press {keys} to undo the latest change."),
                _ => format!("Close the help first, then press {keys}."),
            };
            self.messages.inform(&text);
        }
    }

    /// One click is too little for a command that ends the work of others.
    fn run_or_fill_in(&mut self, text: &'static str) -> Vec<Effect> {
        if command::parse(text) != Ok(Cmd::Shutdown) {
            return self.run_typed(text);
        }
        let mut prompt = Prompt::new(Kind::Command, &self.typed_commands);
        prompt.fill_in(text.trim_start_matches(':'));
        prompt.is_clicked = true;
        self.prompt = Some(prompt);
        Vec::new()
    }

    pub(super) fn select(&mut self, spot: &Spot) -> bool {
        if !self.is_same_place() || self.fell_back.get() {
            return false;
        }
        let page = self.pages.get_mut(self.open);
        let both = page.zip(self.snapshot.as_ref());
        let spot = match spot {
            Spot::Near(spot) => spot,
            spot => spot,
        };
        both.is_some_and(|(page, snapshot)| page.screen.select(spot, snapshot))
    }

    pub(super) fn select_row(&mut self, row: &RowId) -> bool {
        let is_same = self.is_same_place();
        let both = self.detail.as_mut().zip(self.snapshot.as_ref());
        both.is_some_and(|(detail, snapshot)| is_same && detail.select(row, snapshot))
    }

    fn on_row(&mut self, row: &RowId, link: Option<usize>, opens: bool) -> Vec<Effect> {
        if !self.select_row(row) || !opens {
            return Vec::new();
        }
        let links = self.links_at_cursor().map(|(_, links)| links);
        let links = links.unwrap_or_default();
        let both = self.detail.as_ref().zip(self.snapshot.as_ref());
        let opens_file = both.is_some_and(|(detail, snapshot)| detail.opens_file(snapshot));
        match link.and_then(|number| links.get(number)) {
            Some((_, link)) => self.open_link(link),
            None if links.is_empty() && !opens_file => {
                let unsent = self.unsent_at_cursor();
                unsent.map_or_else(Vec::new, |id| self.open_unsent(id))
            }
            None => self.run(Cmd::Open),
        }
    }

    pub(super) fn on_wheel(
        &mut self,
        place: Position,
        key: KeyCode,
        now: Timestamp,
    ) -> Vec<Effect> {
        let Some(pane) = self.hits.pane_at(place) else {
            return Vec::new();
        };
        let lines = if key == KeyCode::Down { LINES } else { -LINES };
        let is_dialog = pane == Pane::Dialog;
        if self.prompt.is_none() && self.dialog().is_some() || is_dialog {
            let keys = (0..LINES).filter(|_| is_dialog);
            return keys
                .flat_map(|_| self.on_dialog_key(key.into(), now))
                .collect();
        }
        if !self.is_same_place() || self.fell_back.get() {
            return Vec::new();
        }
        let page = self.pages.get_mut(self.open);
        match (&pane, &self.snapshot) {
            (Pane::Help, _) => {
                if let Some(help) = &mut self.help {
                    help.scroll(lines);
                }
            }
            (Pane::Text, Some(snapshot)) => {
                if let Some(detail) = &mut self.detail {
                    detail.wheel(lines, snapshot);
                }
            }
            (_, Some(snapshot)) => {
                if let Some(page) = page {
                    page.screen.wheel(&pane, lines, snapshot);
                }
            }
            (_, None) => {}
        }
        Vec::new()
    }
}

fn column(hit: &Hit, place: Position) -> usize {
    usize::from(place.x.saturating_sub(hit.area.x))
}

fn is_scroll(kind: MouseEventKind) -> bool {
    use MouseEventKind::{ScrollDown, ScrollLeft, ScrollRight, ScrollUp};
    matches!(kind, ScrollDown | ScrollUp | ScrollLeft | ScrollRight)
}

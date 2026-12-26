//! The list of what can be done with something, which a right click opens.

use std::path::PathBuf;

use ratatui::layout::Position;

use super::dialogs::Dialog;
use super::hints::Hint;
use super::menu::Menu;
use super::subject::Subject;
use super::{App, Effect};
use crate::domain::PrId;
use crate::ui::Cmd;
use crate::ui::forms::Wanted;
use crate::ui::forms::review::Wish;
use crate::ui::hits::{Spot, Target};
use crate::ui::text::clean;

const LINK: &str = "Link to a story (:link)";
const CHANGED: &str = "This has changed, so nothing was done.";

impl App {
    /// On a selected story it is for the whole selection, and on another one
    /// only for that. Names and hints stand for no item, so they have no list.
    pub(super) fn on_right_click(&mut self, place: Position) -> Vec<Effect> {
        let is_name =
            |target: &Target| matches!(target, Target::Spot(Spot::Near(_) | Spot::Column(_)));
        if self.hits.at(place).is_none_or(|hit| is_name(&hit.target)) {
            return Vec::new();
        }
        let Some(hit) = self.take_hit(place) else {
            return Vec::new();
        };
        if self.prompt.is_some() && !hit.target.is_for_text() {
            self.leave_prompt();
        }
        if self.prompt.is_some() || self.dialog().is_some() {
            return Vec::new();
        }
        let is_there = match &hit.target {
            Target::Spot(spot) => {
                let is_there = self.select(spot);
                if is_there {
                    self.leave_selection();
                }
                is_there
            }
            Target::Row(row, _) => self.select_row(row),
            Target::Pane(_) => self.is_same_place(),
            _ => false,
        };
        if is_there {
            self.open_menu();
        }
        Vec::new()
    }

    /// Lists what the header offers, also what has no room there.
    pub(super) fn open_menu(&mut self) {
        // The menu takes the keys from now on.
        if let Some(pane) = self.panes.open_mut() {
            pane.leave_typing();
        }
        self.follow_typing();
        let subject = self.subject();
        let (optional, fixed) = self.hints_behind();
        let entry = |hint: Hint| {
            let label = format!("{} ({})", hint.what, hint.keys);
            let target = hint.target.filter(|target| subject.is_meant_by(target));
            Some((label, target?))
        };
        let entries = optional.into_iter().filter_map(entry);
        let entries = entries.chain(self.undo_entry());
        let entries = entries.chain(self.link_entry());
        let entries = entries.chain(self.run_entries());
        let entries = entries.chain(self.pr_entries());
        let entries = entries.chain(fixed.into_iter().filter_map(entry));
        // Below the rest, because a small window shows only the first ones at once.
        let entries = entries.chain(self.ready_entries());
        let title = subject.name().unwrap_or_else(|| "What to do".into());
        let entries = entries.collect();
        let menu = Menu::new(title, entries, subject);
        self.dialogs.extend(menu.map(Dialog::Menu));
    }

    /// It has no key of its own, so the header can't offer it.
    fn link_entry(&self) -> Option<(String, Target)> {
        (!self.shows_no_item() && self.can_link()).then(|| (LINK.into(), Target::Cmd(Cmd::Link)))
    }

    /// What can be done with runs. The header doesn't offer it.
    fn run_entries(&self) -> Vec<(String, Target)> {
        let entry = |(cmd, what): (Cmd, &str)| {
            let keys = match cmd {
                Cmd::StartRun => Some(":run".into()),
                cmd => self.keys_for(cmd),
            };
            let label = keys.map_or_else(|| what.into(), |keys| format!("{what} ({keys})"));
            (label, Target::Cmd(cmd))
        };
        // A run that waits for an approval is rejected, which ends it too.
        let waits = self.works_on_runs(Cmd::Approve);
        let stop = if waits {
            "Reject the deployment"
        } else {
            "Cancel this run"
        };
        let all = [
            (Cmd::Approve, "Approve the deployment"),
            (Cmd::Rerun, "Run again"),
            (Cmd::Stop, stop),
            (Cmd::StartRun, "Start a workflow"),
        ];
        let works = all.into_iter().filter(|(cmd, _)| self.works_on_runs(*cmd));
        works.map(entry).collect()
    }

    /// What can be done with the code of a pull request. The header has room for little of
    /// it.
    fn pr_entries(&self) -> Vec<(String, Target)> {
        let snapshot = self.snapshot.as_ref();
        let me = snapshot.and_then(|s| s.github_me.as_ref());
        let is_mine = |id: &PrId| {
            let prs = snapshot.map(|s| &s.prs[..]).unwrap_or_default();
            let mut prs = prs.iter().filter(|pr| pr.id == *id);
            prs.any(|pr| me.is_some_and(|me| me.id == pr.author.id))
        };
        let entry = |(cmd, keys): (Cmd, Option<&str>)| {
            let what = match self.wants_on_pr(cmd)? {
                Wanted::Review(id, Wish::Approve, _) if is_mine(&id) => "Comment on the code",
                Wanted::Review(id, Wish::RequestChanges, _) if is_mine(&id) => return None,
                Wanted::Review(_, Wish::Approve, _) => "Approve the code",
                Wanted::Review(_, Wish::RequestChanges, _) => "Request changes",
                Wanted::Review(_, Wish::Note, _) => "Write a note on these lines",
                Wanted::Review(_, Wish::SendToTeam, _) => "Send to the team",
                Wanted::Merge(..) => "Merge",
                Wanted::Open(Some(_)) => "Open a pull request",
                _ => return None,
            };
            let keys = keys.map(Into::into).or_else(|| self.keys_for(cmd));
            let label = keys.map_or_else(|| what.into(), |keys| format!("{what} ({keys})"));
            Some((label, Target::Cmd(cmd)))
        };
        let all = [
            (Cmd::Comment, None),
            (Cmd::Approve, None),
            (Cmd::Stop, None),
            (Cmd::SendToTeam, None),
            (Cmd::Merge, Some(":merge")),
            (Cmd::OpenPr, Some(":pr")),
        ];
        all.into_iter().filter_map(entry).collect()
    }

    /// For a new shell.
    pub(super) fn ask_for_folder(&mut self) {
        let folders = self.panes.folders.iter();
        let entry = |folder: &PathBuf| {
            let label = clean(&folder.to_string_lossy());
            (label, Target::Folder(folder.clone()))
        };
        let home = (
            "Your home folder".into(),
            Target::Folder(self.panes.home.clone()),
        );
        let entries = folders.map(entry).chain([home]).collect();
        let menu = Menu::new("Open a shell in which folder?", entries, self.subject());
        self.dialogs.extend(menu.map(Dialog::Menu));
    }

    /// Runs what was chosen, unless it would be for something else by now.
    pub(super) fn on_chosen(&mut self, target: Target, subject: &Subject) -> Vec<Effect> {
        if !subject.is_same_for(&target, &self.subject()) {
            self.say_changed();
            return Vec::new();
        }
        self.act(target, true)
    }

    pub(super) fn say_changed(&mut self) {
        self.messages.inform(CHANGED);
    }
}

//! What a frame was about, to notice when that is something else.

use uuid::Uuid;

use super::App;
use crate::domain::{Action, ItemRef, PrId, StoryKey};
use crate::ui::Cmd;
use crate::ui::hits::{Plan, RowId, Target};
use crate::ui::layout::PaneId;
use crate::ui::pane::Pane;
use crate::ui::screens::detail::{Detail, Tab};
use crate::ui::text::clean;
use crate::ui::unsaved::{is_unsaved, off_the_board};

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Subject {
    page: usize,
    detail: Option<(ItemRef, Tab, Option<PrId>)>,
    /// The row with the cursor in the detail view.
    row: Option<RowId>,
    has_help: bool,
    /// The pane with the focus, and its terminal.
    pane: Option<(PaneId, Option<Uuid>)>,
    /// The session of the open terminal, or the one in the list, and its name.
    session: Option<(Uuid, String)>,
    /// The item under the cursor.
    current: Option<ItemRef>,
    /// What some actions are for instead.
    selected: Vec<StoryKey>,
}

/// What the user has seen last.
#[derive(Debug)]
pub(super) struct Seen {
    pub subject: Subject,
    /// How many snapshots had come.
    pub snapshots: u64,
}

/// How to call a story that has no card of Jira.
fn unsaved_name(key: &StoryKey) -> String {
    off_the_board(key).map_or("This new story".into(), |key| clean(&key.0))
}

impl Subject {
    /// What the cursor is on.
    pub fn into_current(self) -> Option<ItemRef> {
        self.current
    }

    /// What the actions are for, in a few words.
    pub fn name(&self) -> Option<String> {
        match (&self.detail, &self.selected[..]) {
            _ if self.has_help => None,
            (None, [story]) if is_unsaved(story) => Some(unsaved_name(story)),
            _ if self.session.is_some() => self.session.as_ref().map(|(_, name)| name.clone()),
            (None, [story]) => Some(clean(&story.0)),
            (None, stories @ [_, _, ..]) => Some(format!("{} selected stories", stories.len())),
            (detail, _) => match detail
                .as_ref()
                .map(|(item, ..)| item)
                .or(self.current.as_ref())?
            {
                ItemRef::Story(key) if is_unsaved(key) => Some(unsaved_name(key)),
                ItemRef::Story(key) => Some(clean(&key.0)),
                ItemRef::Pr(id) => Some(clean(&id.to_string())),
                ItemRef::Run(_) => Some("This run".into()),
                ItemRef::Work(_) => Some("This work".into()),
            },
        }
    }

    /// Whether the target is for all that [`name`](Self::name) says. With a
    /// selection, some actions are still for the item under the cursor.
    pub fn is_meant_by(&self, target: &Target) -> bool {
        let is_current = || match (&self.selected[..], &self.current) {
            ([story], Some(ItemRef::Story(key))) => story == key,
            (stories, _) => stories.is_empty(),
        };
        match target {
            Target::Change(_, plan) => match &plan.action {
                Action::SetSprint { keys, .. } if !self.selected.is_empty() => {
                    *keys == self.selected
                }
                _ => is_current(),
            },
            Target::Cmd(Cmd::Open | Cmd::Select) => is_current(),
            _ => true,
        }
    }

    /// Whether the target still means the same. The row matters only for what
    /// is done with it.
    pub fn is_same_for(&self, target: &Target, now: &Self) -> bool {
        // It names its change and not what is on the screen.
        if matches!(target, Target::Undo(_)) {
            return true;
        }
        if matches!(target, Target::Row(..) | Target::Cmd(Cmd::Open)) {
            return self == now;
        }
        // These are about the remark or the work under the cursor.
        let is_for_part = matches!(
            target,
            Target::Cmd(Cmd::Approve | Cmd::Stop | Cmd::Comment | Cmd::Answer | Cmd::Rerun)
        ) && matches!(self.detail, Some((_, Tab::Review | Tab::Agent, _)));
        let part = |x: &Self| x.row.as_ref().map(|row| row.part.clone());
        if is_for_part && part(self) != part(now) {
            return false;
        }
        *self
            == Self {
                row: self.row.clone(),
                ..now.clone()
            }
    }

    /// Whether the same screen is open, with the same item on top of it.
    pub fn is_same_place(&self, now: &Self) -> bool {
        let of = |x: &Self| (x.page, x.has_help, x.pane);
        of(self) == of(now) && self.detail == now.detail
    }

    /// Whether more than one story is selected.
    pub fn is_several(&self) -> bool {
        self.selected.len() > 1
    }

    /// Whether the cursor is on something that is not selected.
    fn is_beside_selection(&self) -> bool {
        let is_selected = |item: &ItemRef| match item {
            ItemRef::Story(key) => self.selected.contains(key),
            _ => false,
        };
        !self.selected.is_empty() && !self.current.as_ref().is_some_and(is_selected)
    }
}

impl App {
    /// Call this at the end of a frame.
    pub(super) fn remember_frame(&self) {
        self.seen.replace(Some(Seen {
            subject: self.subject(),
            snapshots: self.snapshots,
        }));
    }

    pub(super) fn subject(&self) -> Subject {
        let page = self.pages.get(self.open).filter(|_| self.detail.is_none());
        let both = page.zip(self.snapshot.as_ref());
        let detail = self.detail.as_ref().zip(self.snapshot.as_ref());
        let session = self.current_session();
        Subject {
            page: self.open,
            detail: self.detail.as_ref().map(Detail::place),
            row: detail.and_then(|(detail, s)| detail.row(s)),
            has_help: self.help.is_some(),
            pane: self.panes.is_shown.then(|| {
                let terminal = self.panes.open();
                (self.panes.focused(), terminal.and_then(Pane::session))
            }),
            session: session.and_then(|id| Some((id, self.session_name(id)?.0))),
            current: both.and_then(|(page, s)| page.screen.current(s)),
            selected: both.map_or(Vec::new(), |(page, s)| page.screen.selected(s)),
        }
    }

    /// Whether the same screen is open as in the last frame.
    pub(super) fn is_same_place(&self) -> bool {
        let seen = self.seen.borrow();
        seen.as_ref()
            .is_some_and(|seen| seen.subject.is_same_place(&self.subject()))
    }

    /// Whether the command would still do what the frame offered. For a change
    /// that nobody has planned, not even the data may be newer.
    pub(super) fn is_still_meant(&self, cmd: Cmd) -> bool {
        let is_new = |seen: &Seen| {
            let is_same = seen.subject.is_same_for(&Target::Cmd(cmd), &self.subject());
            is_same && (cmd.only_looks() || seen.snapshots == self.snapshots)
        };
        matches!(cmd, Cmd::Show(_)) || self.seen.borrow().as_ref().is_some_and(is_new)
    }

    /// What the command would send now.
    pub(super) fn plan(&self, cmd: Cmd) -> Option<Plan> {
        if self.help.is_some() || self.detail.is_some() {
            return None;
        }
        let page = self.pages.get(self.open)?;
        let snapshot = self.snapshot.as_ref()?;
        let action = page.screen.plan(cmd, snapshot)?;
        Some(Plan::new(action, snapshot))
    }

    /// For a click on the command. A change keeps what it is about to do.
    pub(super) fn offer(&self, cmd: Cmd) -> Target {
        match self.plan(cmd) {
            Some(plan) => Target::Change(cmd, Box::new(plan)),
            None => Target::Cmd(cmd),
        }
    }

    /// The cursor has gone to another story, which is now the only one meant.
    pub(super) fn leave_selection(&mut self) {
        if self.subject().is_beside_selection()
            && let Some(page) = self.pages.get_mut(self.open)
        {
            page.screen.forget_items();
        }
    }
}

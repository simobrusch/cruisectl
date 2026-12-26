//! Stories in panes. The one in the pane with the focus is the open story of the
//! app, as on every other screen. The others wait here until it is their turn.

use super::panes::LIST;
use super::{App, Kind};
use crate::domain::{ItemRef, Snapshot};
use crate::ui::layout::{PaneId, Shows};
use crate::ui::screens::detail::Detail;

/// A story in a pane without the focus.
pub(super) struct Shelved {
    pub detail: Detail,
    /// The stories whose links led to it.
    pub way: Vec<Detail>,
}

impl App {
    /// Whether nothing but the list is in this pane.
    pub(super) fn is_list(&self, pane: PaneId) -> bool {
        self.story_in(pane).is_none()
            && self.panes.terminal_in(pane).is_none()
            && matches!(self.panes.tabs.shows(pane), Some(Shows::Page(_)))
    }

    pub(super) fn story_in(&self, pane: PaneId) -> Option<&Detail> {
        if self.panes.is_shown && pane == self.panes.focused() {
            return self.detail.as_ref();
        }
        self.panes.stories.get(&pane).map(|shelved| &shelved.detail)
    }

    /// Whether the pane with the focus waits for its story from the last time.
    pub(super) fn awaits_story(&self) -> bool {
        self.panes.is_shown && self.panes.awaited.contains(&self.panes.focused())
    }

    /// Brings the arrangement in line with the open story, which links and the
    /// way back can change.
    pub(super) fn follow_story(&mut self) {
        if !self.panes.is_shown {
            return;
        }
        let pane = self.panes.focused();
        let shown = self.panes.tabs.shows(pane);
        let next = match &self.detail {
            Some(detail) => Shows::Item(detail.scene().0),
            None if matches!(shown, Some(Shows::Item(_))) && !self.awaits_story() => LIST,
            None => return,
        };
        if shown != Some(&next) {
            self.panes.forget_start(pane);
            self.panes.set(self.panes.tabs.show(pane, next));
        }
    }

    pub(super) fn put_story_away(&mut self) {
        if !self.panes.is_shown {
            return;
        }
        let way = std::mem::take(&mut self.way);
        if let Some(detail) = self.detail.take() {
            let pane = self.panes.focused();
            self.panes.stories.insert(pane, Shelved { detail, way });
        }
        // What was typed there was for that story.
        self.prompt.take_if(|prompt| prompt.kind == Kind::Filter);
    }

    pub(super) fn take_story_out(&mut self) {
        if !self.panes.is_shown {
            return;
        }
        let pane = self.panes.focused();
        if let Some(Shelved { detail, way }) = self.panes.stories.remove(&pane) {
            self.detail = Some(detail);
            self.way = way;
        }
    }

    /// Opens a story in any pane, whatever is there.
    pub(super) fn put_story(&mut self, pane: PaneId, detail: Detail) {
        self.panes.awaited.remove(&pane);
        self.panes.forget_start(pane);
        if self.panes.is_shown && pane == self.panes.focused() {
            self.leave_stories();
            self.detail = Some(detail);
            self.follow_story();
            return;
        }
        let item = Shows::Item(detail.scene().0);
        self.panes.set(self.panes.tabs.show(pane, item));
        let way = Vec::new();
        self.panes.stories.insert(pane, Shelved { detail, way });
    }

    /// After a snapshot: opens the stories from the last time, and closes those
    /// that are gone.
    pub(super) fn follow_stories(&mut self) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let mut gone = Vec::new();
        for (pane, shelved) in &mut self.panes.stories {
            if let Err(text) = shelved.detail.follow(snapshot) {
                gone.push((*pane, text));
            }
        }
        let mut opened = Vec::new();
        for pane in &self.panes.awaited {
            let Some(Shows::Item(item)) = self.panes.tabs.shows(*pane) else {
                continue;
            };
            match Detail::open(item, snapshot) {
                Ok(detail) => opened.push((*pane, detail)),
                // It may only be too early.
                Err(_) if !could_know(snapshot, item) => {}
                Err(text) => gone.push((*pane, text)),
            }
        }
        for (pane, detail) in opened {
            self.put_story(pane, detail);
        }
        for (pane, text) in gone {
            self.panes.awaited.remove(&pane);
            self.panes.set(self.panes.tabs.show(pane, LIST));
            self.messages.inform(&text);
        }
    }
}

/// Whether the service has answered, so that what is missing is gone.
fn could_know(snapshot: &Snapshot, item: &ItemRef) -> bool {
    let mut repos = snapshot.repos.iter();
    let was_all_read = || {
        let mut repos = snapshot.repos.iter();
        repos.all(|repo| repo.synced_at.is_some())
    };
    match item {
        ItemRef::Story(_) => snapshot.synced_at.is_some(),
        ItemRef::Pr(id) => match repos.find(|repo| repo.id == id.repo) {
            Some(repo) => repo.knows_prs,
            None => was_all_read(),
        },
        // It doesn't say of which repo it is.
        ItemRef::Run(_) => was_all_read(),
        ItemRef::Work(_) => snapshot.works.is_some(),
    }
}

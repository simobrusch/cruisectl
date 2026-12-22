//! Everything about one story, pull request or run, in tabs.
//!
//! The app lays it over the screen that named the item. It follows the item by
//! its ID, so new data changes neither the tab nor the place in the text.

pub(super) mod agent;
mod changes;
mod checks;
pub(super) mod doc;
pub(super) mod frame;
mod overview;
pub(super) mod pager;
mod prepared;
mod review;
mod search;
pub(super) mod shorten;
mod story;
mod subject;
mod tab;
mod waiting;

use std::cell::Cell;
use std::rc::Rc;

use jiff::Timestamp;

use super::{View, words};
use crate::domain::{ItemRef, Pr, PrId, Snapshot};
use crate::ui::Cmd;
use crate::ui::app::Effect;
use crate::ui::text::clean;
use crate::ui::theme::Theme;
use doc::Doc;
use pager::Pager;
use prepared::{Basis, Prepared};
use subject::{Subject, home};
use tab::first_place;

pub use tab::Tab;

/// What the texts of the tabs depend on besides the item.
#[derive(Clone, Copy)]
pub(super) struct Context {
    /// The columns for text.
    pub width: usize,
    pub now: Timestamp,
    pub theme: Theme,
}

pub struct Detail {
    item: ItemRef,
    tab: Tab,
    /// The pull request to show. Without one it is the first of the story.
    pr: Option<PrId>,
    /// A place in every tab.
    pagers: [Pager; Tab::ALL.len()],
    search: String,
    /// The place before the first character of a search was typed.
    before_search: Option<Pager>,
    notice: Option<String>,
    /// How it was drawn last.
    drawn: Cell<Context>,
    /// The rows for the present data.
    prepared: Prepared,
}

impl Detail {
    /// The error is what to tell the user.
    pub fn open(item: &ItemRef, s: &Snapshot) -> Result<Self, String> {
        let (tab, pr) = first_place(item, s);
        let mut detail = Self {
            item: home(item, s),
            tab,
            pr,
            pagers: Default::default(),
            search: String::new(),
            before_search: None,
            notice: None,
            drawn: Cell::new(Context {
                width: 80,
                now: Timestamp::UNIX_EPOCH,
                theme: Theme::default(),
            }),
            prepared: Prepared::default(),
        };
        if let ItemRef::Run(id) = item {
            detail.pagers[Tab::Checks.index()] = Pager::at_part(checks::part(*id));
        }
        detail.follow(s)?;
        Ok(detail)
    }

    /// The item and the open tab.
    pub fn scene(&self) -> (ItemRef, Tab) {
        (self.item.clone(), self.tab)
    }

    /// Finds the item in new data. The error is what to say if it is gone.
    pub fn follow(&mut self, s: &Snapshot) -> Result<(), String> {
        self.prepared = Prepared::default();
        if let Some(subject) = Subject::find(&self.item, s) {
            let tabs = subject.tabs();
            if !tabs.contains(&self.tab) {
                self.tab = *tabs.first().unwrap_or(&self.tab);
            }
            // A newer pull request must not push away the one that is shown.
            self.pr = self.shown_pr(&subject).map(|(_, pr)| pr.id.clone());
            return Ok(());
        }
        let name = match &self.item {
            ItemRef::Story(key) => clean(&key.0),
            ItemRef::Pr(id) => format!("#{}", id.number),
            ItemRef::Run(_) => "This run".into(),
        };
        Err(format!("{name} isn't there any more."))
    }

    /// Runs any command but `Back` and `Undo`, which are for the app.
    pub fn on_cmd(&mut self, cmd: Cmd, s: &Snapshot) -> Vec<Effect> {
        self.before_search = None;
        let Some(subject) = Subject::find(&self.item, s) else {
            return Vec::new();
        };
        self.notice = self.answer(cmd, &subject);
        if self.notice.is_some() {
            return Vec::new();
        }
        match cmd {
            Cmd::Tab(number) => {
                let mut tabs = subject.tabs().into_iter();
                let wanted = tabs.find(|tab| tab.index() + 1 == usize::from(number));
                self.tab = wanted.unwrap_or(self.tab);
            }
            Cmd::NextTab => {
                let tabs = subject.tabs();
                let next = tabs.iter().find(|tab| tab.index() > self.tab.index());
                self.tab = *next.or(tabs.first()).unwrap_or(&self.tab);
            }
            Cmd::PreviousTab => {
                let tabs = subject.tabs();
                let before = tabs.iter().rfind(|tab| tab.index() < self.tab.index());
                self.tab = *before.or(tabs.last()).unwrap_or(&self.tab);
            }
            Cmd::MoveLeft | Cmd::MoveRight => {
                if let Some(pr) = self.neighbour(cmd, &subject) {
                    self.pr = Some(pr);
                    let tabs = Tab::ALL.into_iter().filter(|tab| tab.is_for_pr());
                    tabs.for_each(|tab| self.pagers[tab.index()] = Pager::default());
                }
            }
            _ => self.move_in_text(cmd, &subject),
        }
        Vec::new()
    }

    /// What to say about a key that has no use here.
    fn answer(&self, cmd: Cmd, subject: &Subject) -> Option<String> {
        let tabs = subject.tabs();
        let has_tab = |number: u8| {
            tabs.iter()
                .any(|tab| tab.index() + 1 == usize::from(number))
        };
        let has_prs = subject.prs.len() > 1;
        let text = match cmd {
            Cmd::Tab(number) if has_tab(number) => return None,
            Cmd::NextTab | Cmd::PreviousTab if tabs.len() > 1 => return None,
            Cmd::Tab(_) | Cmd::NextTab | Cmd::PreviousTab => "There is no such tab here.",
            Cmd::NextChange | Cmd::PreviousChange if self.tab == Tab::Changes => return None,
            Cmd::NextChange | Cmd::PreviousChange => "Use this in the Changes tab.",
            Cmd::NextMatch | Cmd::PreviousMatch if !self.search.is_empty() => return None,
            Cmd::NextMatch | Cmd::PreviousMatch => "No search is on.",
            Cmd::MoveLeft | Cmd::MoveRight if has_prs && self.tab.is_for_pr() => return None,
            Cmd::MoveLeft | Cmd::MoveRight if has_prs => {
                "Use this in the Changes, Review or Checks tab."
            }
            Cmd::MoveLeft | Cmd::MoveRight if tabs.len() > 1 => words::TO_THE_NEXT_TAB,
            _ => return words::notice(cmd, false),
        };
        Some(text.into())
    }

    fn move_in_text(&mut self, cmd: Cmd, subject: &Subject) {
        let doc = self.doc(subject);
        let pager = &mut self.pagers[self.tab.index()];
        let at = pager.index(&doc);
        let changes = || (0..doc.rows.len()).filter(|row| doc.rows[*row].starts_change);
        let matches = || search::starts(&self.prepared.matches(&doc, &self.search));
        let target = match cmd {
            Cmd::NextChange => changes().find(|row| *row > at),
            Cmd::PreviousChange => changes().rfind(|row| *row < at),
            // A search starts again at the other end.
            Cmd::NextMatch => {
                let rows = matches();
                rows.iter().find(|row| **row > at).or(rows.first()).copied()
            }
            Cmd::PreviousMatch => {
                let rows = matches();
                rows.iter().rfind(|row| **row < at).or(rows.last()).copied()
            }
            _ => return pager.on_cmd(cmd, &doc),
        };
        match target {
            Some(row) => pager.jump(&doc, row),
            None if matches!(cmd, Cmd::NextMatch | Cmd::PreviousMatch) => {
                self.notice = Some(words::NOTHING_MATCHES.into());
            }
            None => {}
        }
    }

    /// A new search begins at the present place.
    pub fn begin_search(&mut self) {
        self.before_search = None;
    }

    /// Ends a kept search and stays where it led to. `false` if none is on.
    pub fn end_search(&mut self) -> bool {
        self.before_search = None;
        !std::mem::take(&mut self.search).is_empty()
    }

    /// Goes to the first match from where the search began. An empty text ends
    /// the search and goes back there.
    pub fn set_search(&mut self, text: &str, s: &Snapshot) {
        let index = self.tab.index();
        let before = self.before_search.get_or_insert(self.pagers[index].clone());
        self.pagers[index] = before.clone();
        self.search = text.into();
        let Some(subject) = Subject::find(&self.item, s) else {
            return;
        };
        let doc = self.doc(&subject);
        let at = self.pagers[index].index(&doc);
        let rows = search::starts(&self.prepared.matches(&doc, text));
        if let Some(row) = rows.iter().find(|row| **row >= at).or(rows.first()) {
            self.pagers[index].jump(&doc, *row);
        }
    }

    /// The keys to list at the top. Those for switching between pull requests
    /// stand next to the pull request.
    pub fn available(&self, s: &Snapshot) -> Vec<Cmd> {
        let Some(subject) = Subject::find(&self.item, s) else {
            return vec![Cmd::Back];
        };
        let has_changes = || self.doc(&subject).rows.iter().any(|row| row.starts_change);
        [
            (Cmd::Back, true),
            (Cmd::NextTab, subject.tabs().len() > 1),
            (Cmd::NextMatch, !self.search.is_empty()),
            (Cmd::NextChange, self.tab == Tab::Changes && has_changes()),
            (Cmd::Filter, true),
        ]
        .into_iter()
        .filter_map(|(cmd, works)| works.then_some(cmd))
        .collect()
    }

    pub fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }

    /// The pull request that is shown, and its place among all of them.
    fn shown_pr<'a>(&self, subject: &Subject<'a>) -> Option<(usize, &'a Pr)> {
        let mut prs = subject.prs.iter().copied().enumerate();
        let chosen = prs.clone().find(|(_, pr)| Some(&pr.id) == self.pr.as_ref());
        chosen.or_else(|| prs.next())
    }

    /// The pull request to the left or right on the tabs that show just one.
    fn neighbour(&self, cmd: Cmd, subject: &Subject) -> Option<PrId> {
        let (index, _) = self.shown_pr(subject).filter(|_| self.tab.is_for_pr())?;
        let index = match cmd {
            Cmd::MoveLeft => index.checked_sub(1)?,
            _ => index + 1,
        };
        subject.prs.get(index).map(|pr| pr.id.clone())
    }

    /// The text of the open tab as it was drawn last.
    fn doc(&self, subject: &Subject) -> Rc<Doc> {
        self.prepared_text(subject, &self.drawn.get())
    }

    fn prepared_text(&self, subject: &Subject, context: &Context) -> Rc<Doc> {
        let times = match self.tab {
            // These can be long, so they are kept as long as they look the same.
            Tab::Changes => Vec::new(),
            Tab::Agent => {
                let sessions = subject.sessions.iter();
                sessions
                    .map(|session| words::age(context.now, session.since))
                    .collect()
            }
            _ => vec![context.now.to_string()],
        };
        let basis = Basis {
            tab: self.tab,
            pr: self.pr.clone(),
            width: context.width,
            theme: context.theme,
            times,
        };
        self.prepared.doc(basis, || self.text(subject, context))
    }

    fn text(&self, subject: &Subject, context: &Context) -> Doc {
        let mut doc = Doc::new(context.width, context.theme);
        let pr = self.shown_pr(subject).map(|(_, pr)| pr);
        match (self.tab, pr) {
            (Tab::Overview, _) => overview::draw(&mut doc, subject, context),
            (Tab::Story, _) => {
                if let Some(story) = subject.story {
                    story::draw(&mut doc, story, context);
                }
            }
            (Tab::Agent, _) => agent::draw(&mut doc, &subject.sessions, context),
            (Tab::Changes, Some(pr)) => changes::draw(&mut doc, pr),
            (Tab::Review, Some(pr)) => review::draw(&mut doc, pr, context),
            (Tab::Checks, Some(pr)) => {
                checks::draw(&mut doc, subject.runs_of(pr), context);
            }
            (_, None) => match subject.run {
                Some(run) => checks::draw_run(&mut doc, run, context),
                None => doc.note("No pull request yet."),
            },
        }
        doc.trim_end();
        doc
    }
}

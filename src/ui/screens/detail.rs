//! Everything about one story, pull request or run, in tabs.
//!
//! The app lays it over the screen that named the item. It follows the item by
//! its ID, so new data changes neither the tab nor the place in the text.

pub(super) mod agent;
mod changes;
mod checks;
mod diff;
pub(super) mod doc;
mod facts;
mod flow;
pub(super) mod frame;
mod look;
mod mouse;
mod overview;
pub(super) mod pager;
mod picking;
mod prepared;
mod readiness;
mod reading;
mod review;
mod rich;
pub(super) mod search;
pub(super) mod shorten;
mod story;
mod subject;
mod tab;
mod table;
mod talk;
mod waiting;
mod whole;
mod work;

use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;

use jiff::Timestamp;

use super::looks::Looks;
use super::queue::keys_for;
use super::{View, words};
use crate::domain::work::WorkView;
use crate::domain::{self, Closed, ItemRef, Pr, PrId, Snapshot, StoryDetails, StoryKey, Unread};
use crate::ui::Cmd;
use crate::ui::app::Effect;
use crate::ui::text::clean;
use crate::ui::theme::Theme;
use doc::Doc;
use facts::Facts;
use pager::Pager;
use picking::Picked;
use prepared::{Basis, Prepared};
use reading::Reading;
use review::Reader;
use subject::{Subject, home};
use tab::first_place;

pub use doc::Link;
pub use tab::Tab;

/// What the texts of the tabs depend on besides the item.
#[derive(Clone, Copy)]
pub(super) struct Context {
    /// The columns for text.
    pub width: usize,
    pub now: Timestamp,
    /// Whoever waits since before this has waited too long.
    pub too_long_ago: Timestamp,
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
    /// The whole story of the item, if it has one.
    reading: Option<Reading>,
    /// What the tabs show from GitHub.
    looks: Looks,
    /// Pull requests with other changes than the user last saw here.
    moved: BTreeSet<PrId>,
    picked: Picked,
    /// The rows for the present data.
    prepared: Prepared,
    /// That data, without the whole story.
    facts: Option<Facts>,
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
                too_long_ago: Timestamp::UNIX_EPOCH,
                theme: Theme::default(),
            }),
            reading: None,
            looks: Looks::default(),
            moved: BTreeSet::new(),
            picked: Picked::default(),
            prepared: Prepared::default(),
            facts: None,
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

    pub fn is_about(&self, item: &ItemRef) -> bool {
        self.item == *item
    }

    /// Another story opens. Nobody will take the answer to a question that is
    /// on its way, so it is asked again after the return.
    pub fn leave(&mut self) {
        if let Some(reading) = self.reading.as_mut().filter(|reading| reading.is_waiting()) {
            reading.forget_question();
        }
        self.looks.forget_question();
    }

    /// The item, the open tab and the pull request that is shown.
    pub fn place(&self) -> (ItemRef, Tab, Option<PrId>) {
        (self.item.clone(), self.tab, self.pr.clone())
    }

    /// Finds the item in new data. The error is what to say if it is gone.
    pub fn follow(&mut self, s: &Snapshot) -> Result<(), String> {
        if let Some(subject) = Subject::find(&self.item, s) {
            let before = (self.tab, self.pr.clone());
            let facts = Some(Facts::of(&subject));
            if self.facts != facts {
                let known = self.facts.iter().flat_map(Facts::works);
                let is_other = |work: &&WorkView| known.clone().all(|other| other != *work);
                // What is here about them is from before.
                let others: Vec<_> = subject.works.iter().copied().filter(is_other).collect();
                for work in others {
                    self.looks.read_again(&domain::Subject::Work(work.id));
                }
                self.facts = facts;
                self.prepared = Prepared::default();
            }
            let tabs = subject.tabs();
            if !tabs.contains(&self.tab) {
                self.tab = *tabs.first().unwrap_or(&self.tab);
            }
            // A newer pull request must not push away the one that is shown.
            self.pr = self.shown_pr(&subject).map(|(_, pr)| pr.id.clone());
            if before != (self.tab, self.pr.clone()) {
                self.picked.end_selection();
            }
            let key = subject.story.map(|story| &story.key);
            if self.reading.as_ref().map(Reading::key) != key {
                self.reading = key.cloned().map(Reading::of);
            }
            return Ok(());
        }
        Err(format!("{} isn't there any more.", self.name()))
    }

    /// What the user calls the item.
    pub fn name(&self) -> String {
        match &self.item {
            ItemRef::Story(key) => clean(&key.0),
            ItemRef::Pr(id) => format!("#{}", id.number),
            ItemRef::Run(_) => "This run".into(),
            ItemRef::Work(_) => "This work".into(),
        }
    }

    pub(in crate::ui) fn reading(&self) -> Option<&Reading> {
        self.reading.as_ref()
    }

    pub(in crate::ui) fn reading_mut(&mut self) -> Option<&mut Reading> {
        self.reading.as_mut()
    }

    /// Takes what the engine says about a story, and says whether the page
    /// reads differently now.
    pub fn read(
        &mut self,
        ask: u64,
        key: &StoryKey,
        answer: Result<Box<StoryDetails>, Unread>,
    ) -> bool {
        let Some(reading) = &mut self.reading else {
            return false;
        };
        let problem = reading.problem().map(String::from);
        let is_new = reading.answer(ask, key, answer);
        let has_moved = reading.problem() != problem.as_deref();
        if is_new {
            self.prepared = Prepared::default();
        }
        is_new || has_moved
    }

    /// Runs any command but `Back`, `Browser` and `Undo`, which are for the app.
    pub fn on_cmd(&mut self, cmd: Cmd, s: &Snapshot) -> Vec<Effect> {
        self.before_search = None;
        let Some(subject) = Subject::find(&self.item, s) else {
            return Vec::new();
        };
        self.notice = self.answer(cmd, &subject);
        if self.notice.is_some() {
            return Vec::new();
        }
        if self.picks(cmd, &subject) {
            return self.pick(cmd, &subject);
        }
        let before = (self.tab, self.pr.clone());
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
                if let Some(pr) = self.neighbor(cmd, &subject) {
                    self.pr = Some(pr);
                    let tabs = Tab::ALL.into_iter().filter(|tab| tab.is_for_pr());
                    tabs.for_each(|tab| self.pagers[tab.index()] = Pager::default());
                }
            }
            _ => {
                if matches!(cmd, Cmd::NextMatch | Cmd::PreviousMatch) {
                    self.unfold_all();
                }
                self.move_in_text(cmd, &subject);
            }
        }
        if before != (self.tab, self.pr.clone()) {
            self.picked.end_selection();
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
        if self.picks(cmd, subject) {
            return None;
        }
        let text = match cmd {
            Cmd::Tab(number) if has_tab(number) => return None,
            Cmd::NextTab | Cmd::PreviousTab if tabs.len() > 1 => return None,
            Cmd::Tab(_) | Cmd::NextTab | Cmd::PreviousTab => "There is no such tab here.",
            Cmd::NextChange | Cmd::PreviousChange if self.tab == Tab::Changes => return None,
            Cmd::NextChange | Cmd::PreviousChange => "Use this in the Changes tab.",
            Cmd::SelectLines | Cmd::Copy => self.why_not_picked(),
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

    /// Ends the selection, or else a kept search, and stays where it led to.
    /// `false` if none is on.
    pub fn end_search(&mut self) -> bool {
        self.before_search = None;
        if self.picked.end_selection() {
            return true;
        }
        !std::mem::take(&mut self.search).is_empty()
    }

    /// Goes to the first match from where the search began. An empty text ends
    /// the search and goes back there.
    pub fn set_search(&mut self, text: &str, s: &Snapshot) {
        let index = self.tab.index();
        let before = self.before_search.get_or_insert(self.pagers[index].clone());
        self.pagers[index] = before.clone();
        self.search = text.into();
        if !text.is_empty() {
            self.unfold_all();
        }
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
        let closed = self.details().map(|details| &details.closed);
        let may = |why: fn(&Closed) -> &Option<String>| {
            subject.story.is_some() && closed.is_none_or(|closed| why(closed).is_none())
        };
        let comment = self.comment(s);
        let is_mine = comment.is_some_and(|comment| comment.author.id == s.me.id);
        let has_changes = || self.doc(&subject).rows.iter().any(|row| row.starts_change);
        let in_code = |cmd| self.name_in_code(cmd, s).is_some();
        let work = self.work(s);
        let on_work = |cmd| {
            let mut keys = work.into_iter().flat_map(keys_for);
            keys.any(|(its, works)| its == cmd && works)
        };
        let in_talk = |cmd| self.name_in_talk(cmd, s).is_some();
        [
            (Cmd::Back, true),
            (Cmd::Approve, on_work(Cmd::Approve)),
            (Cmd::Answer, on_work(Cmd::Answer)),
            (Cmd::Stop, on_work(Cmd::Stop)),
            (Cmd::Rerun, on_work(Cmd::Rerun)),
            (Cmd::Comment, in_code(Cmd::Comment)),
            (Cmd::Approve, in_code(Cmd::Approve) || in_talk(Cmd::Approve)),
            (Cmd::Stop, in_code(Cmd::Stop) || in_talk(Cmd::Stop)),
            (Cmd::Comment, in_talk(Cmd::Comment)),
            (
                Cmd::Open,
                self.tab == Tab::Review && self.picks(Cmd::Open, &subject),
            ),
            (Cmd::Open, self.has_link(&subject)),
            (Cmd::Open, self.name_of_logs(s).is_some()),
            (Cmd::Reload, self.reading().is_some_and(Reading::lacks_text)),
            (Cmd::Edit, subject.story.is_some()),
            (
                Cmd::Comment,
                !matches!(self.tab, Tab::Changes | Tab::Review) && may(|closed| &closed.comments),
            ),
            (
                Cmd::Browser,
                subject.story.is_some() || self.shown_page(&subject).is_some(),
            ),
            (Cmd::NextMatch, !self.search.is_empty()),
            (Cmd::NextChange, self.tab == Tab::Changes && has_changes()),
            (
                Cmd::Open,
                self.tab != Tab::Review && self.picks(Cmd::Open, &subject),
            ),
            (Cmd::Filter, true),
            (Cmd::SelectLines, self.picks(Cmd::SelectLines, &subject)),
            (Cmd::Copy, self.picks(Cmd::Copy, &subject)),
            (Cmd::NextTab, subject.tabs().len() > 1),
            (
                Cmd::Answer,
                may(|closed| &closed.comments) && comment.is_some(),
            ),
            (Cmd::EditComment, may(|closed| &closed.comments) && is_mine),
            (Cmd::LogTime, may(|closed| &closed.time)),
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

    /// The work under the cursor on the tab of agents. Between the works it is the first one,
    /// and at the terminals below them there is none.
    pub(in crate::ui) fn work<'a>(&self, s: &'a Snapshot) -> Option<&'a WorkView> {
        if self.tab != Tab::Agent {
            return None;
        }
        let works = Subject::find(&self.item, s)?.works;
        let part = self.row(s).map(|row| row.part).unwrap_or_default();
        if part.starts_with("session") {
            return None;
        }
        let is_at = |work: &&&WorkView| part.starts_with(&work::part(work.id));
        works.iter().find(is_at).or(works.first()).copied()
    }

    /// The pull request whose page the browser opens here. In front of the texts
    /// of a story, that is the page of the story.
    fn shown_page<'a>(&self, subject: &Subject<'a>) -> Option<&'a Pr> {
        let (_, pr) = self.shown_pr(subject)?;
        (self.tab.is_for_pr() || subject.story.is_none()).then_some(pr)
    }

    /// The same, and whether its changes are in front.
    pub(in crate::ui) fn page<'a>(&self, s: &'a Snapshot) -> Option<(&'a Pr, bool)> {
        let pr = self.shown_page(&Subject::find(&self.item, s)?)?;
        Some((pr, self.tab == Tab::Changes))
    }

    /// The pull request to the left or right on the tabs that show just one.
    fn neighbor(&self, cmd: Cmd, subject: &Subject) -> Option<PrId> {
        let (index, _) = self.shown_pr(subject).filter(|_| self.tab.is_for_pr())?;
        let index = match cmd {
            Cmd::MoveLeft => index.checked_sub(1)?,
            _ => index + 1,
        };
        subject.prs.get(index).map(|pr| pr.id.clone())
    }

    fn details(&self) -> Option<&StoryDetails> {
        self.reading.as_ref().and_then(Reading::details)
    }

    /// The text of the open tab as it was drawn last.
    fn doc(&self, subject: &Subject) -> Rc<Doc> {
        self.prepared_text(subject, &self.drawn.get())
    }

    fn prepared_text(&self, subject: &Subject, context: &Context) -> Rc<Doc> {
        let times = match self.tab {
            // These can be long, so they are kept as long as they look the same.
            Tab::Changes => {
                let at = self.pr.clone().map(domain::Subject::Changes);
                let state = at.and_then(|at| self.looks.state(&at, context.now, context.theme));
                state.map(|(text, _)| text).into_iter().collect()
            }
            Tab::Story => story::times(subject.story, self.details(), context.now),
            Tab::Agent => {
                let sessions = subject.sessions.iter();
                let sessions = sessions.map(|session| words::age(context.now, session.since));
                let works = subject.works.iter();
                let works = works.flat_map(|work| work::times(work, &self.looks, context));
                sessions.chain(works).collect()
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
                    match self.details() {
                        Some(details) => whole::draw(&mut doc, story, details, context),
                        None => story::draw(&mut doc, story, context),
                    }
                    talk::draw(&mut doc, subject);
                }
            }
            (Tab::Agent, _) if subject.works.is_empty() => {
                agent::draw(&mut doc, subject, context);
            }
            (Tab::Agent, _) => {
                for work in &subject.works {
                    work::draw(&mut doc, work, &self.looks, context);
                    doc.gap();
                }
                agent::draw_below(&mut doc, &subject.sessions, context);
            }
            (Tab::Changes, Some(pr)) => {
                let folded = self.picked.folded(&pr.id);
                let mut drafts = subject.snapshot.reviews.iter();
                let reader = changes::Reader {
                    folded,
                    draft: drafts.find(|draft| draft.pr == pr.id),
                };
                changes::draw(&mut doc, pr, &self.looks, &reader, context);
            }
            (Tab::Review, Some(pr)) => {
                let reader = Reader {
                    me: subject.snapshot.github_me.as_ref(),
                    folds: self.picked.folds(&pr.id),
                };
                review::draw(&mut doc, pr, &self.looks, &reader, context);
            }
            (Tab::Checks, Some(pr)) => {
                checks::draw(&mut doc, subject, pr, &self.looks, context);
            }
            (_, None) => match subject.run {
                Some(run) => checks::draw_run(&mut doc, run, Some(&self.looks), context),
                None => doc.note("No pull request yet."),
            },
        }
        doc.trim_end();
        doc
    }
}

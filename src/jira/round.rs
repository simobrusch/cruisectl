//! One fetch: decides what to read, reads it and puts it together.

mod gaps;

use std::collections::BTreeSet;

use super::board::{Board, sprints};
use super::client::{Client, NotRead};
use super::clock::Moment;
use super::cloud::State;
use super::cursor::{End, Listed, few_at_once};
use super::lists::{Extent, List, Mode, Source, have_doubt, name};
use super::own::Own;
use super::reading::{Job, path, read};
use super::stories::fields;
use super::wire::ends_all;
use crate::domain::{BoardKind, IssueId, Person};
use crate::ports::{Ask, Fetched, JiraData, Part, PortError};

/// After so many requests without any answer, Jira is taken for silent. That is
/// as many as run at once, so nobody waits for a second group.
const MOST_SILENCES: usize = 3;

/// Something that a fetch can fail to read. Then the old data stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Piece {
    Columns,
    Sprints,
    Stories(Source),
}

impl Piece {
    fn part(self) -> Part {
        match self {
            Self::Columns => Part::Columns,
            Self::Sprints => Part::Sprints,
            Self::Stories(source) => Part::Stories(source.list()),
        }
    }
}

pub(super) struct Round<'a> {
    client: &'a Client,
    board: u64,
    now: Moment,
    whole: bool,
    /// Stories whose place the lists may not know yet.
    named: Vec<IssueId>,
    /// It keeps what was read even if this fetch ends early.
    state: &'a mut State,
    /// What could not be read, and why.
    failed: Vec<(Piece, PortError)>,
    has_news: bool,
    /// Whether Jira told anything about the lists.
    has_answer: bool,
    silences: usize,
}

impl<'a> Round<'a> {
    pub fn new(
        client: &'a Client,
        board: u64,
        now: Moment,
        ask: &Ask,
        state: &'a mut State,
    ) -> Self {
        let named = ask.changed.iter().filter(|id| id.0.parse::<u64>().is_ok());
        Self {
            client,
            board,
            now,
            whole: ask.whole,
            named: named.cloned().collect(),
            state,
            failed: Vec::new(),
            has_news: false,
            has_answer: false,
            silences: 0,
        }
    }

    /// An error means that there is nothing to tell.
    pub async fn read(&mut self) -> Result<(), PortError> {
        self.read_board().await?;
        self.read_sprints().await?;
        self.read_lists().await?;
        if self.has_news {
            return Ok(());
        }
        // Then it isn't about a single list.
        self.failed.drain(..).next().map_or(Ok(()), |x| Err(x.1))
    }

    async fn read_board(&mut self) -> Result<(), PortError> {
        let old = self.state.board.as_ref().map(|(old, _)| old);
        let old_estimate = old.map(|old| old.estimate().map(String::from));
        if self.state.needs_board(self.now) {
            match Board::read(self.client, self.board, old).await {
                Ok(new) => {
                    self.state.board = Some((new, self.now));
                }
                Err(error) if old.is_none() || ends_all(&error) => return Err(error),
                Err(error) => self.fail(Piece::Columns, error.into())?,
            }
        } else if let Some((board, _)) = &mut self.state.board
            && !board.has_told_parts
        {
            board.update_parts(self.client, self.board).await?;
        }
        if old_estimate.is_some_and(|old| old != self.estimate().map(String::from)) {
            self.state.lists.iter_mut().for_each(List::forget);
        }
        Ok(())
    }

    async fn read_sprints(&mut self) -> Result<(), PortError> {
        let Some((board, _)) = &mut self.state.board else {
            return Ok(());
        };
        if board.parts.sprints {
            match sprints(self.client, self.board).await {
                Ok(sprints) => {
                    self.state.sprints = sprints;
                }
                Err(NotRead {
                    status: Some(400),
                    error,
                }) if !board.has_told_parts && self.state.sprints.is_empty() => {
                    tracing::warn!("the board has no sprints: {error}");
                    board.has_no_sprints();
                }
                Err(failure) if ends_all(&failure.error) => return Err(failure.error),
                Err(failure) if self.state.answer.is_none() => {
                    return Err(match failure.error {
                        PortError::Refused(why) => {
                            PortError::Refused(could_not_update(SPRINTS, &why))
                        }
                        error => error,
                    });
                }
                Err(failure) => {
                    let mut lists = self.state.lists.iter();
                    if board.is_guess && lists.any(|list| list.source == Source::Board) {
                        // Before, it had no sprints. The guess must not hide its stories.
                        board.has_no_sprints();
                    }
                    self.fail(Piece::Sprints, failure)?;
                }
            }
        }
        self.arrange();
        Ok(())
    }

    /// Finds out which lists there are. Keeps what is known about old ones.
    fn arrange(&mut self) {
        let Some((board, _)) = &self.state.board else {
            return;
        };
        let parts = board.parts;
        if !parts.sprints {
            self.state.sprints.clear();
        }
        let sources = parts.all_sources(&self.state.sprints);
        let old = std::mem::take(&mut self.state.lists);
        if !old.iter().map(|list| &list.source).eq(&sources) {
            // The stories of a list that is gone are in another one now.
            self.state.ids = None;
        }
        let list = |source: Source| {
            let known = old.iter().find(|list| list.source == source);
            known.cloned().unwrap_or_else(|| List::new(source))
        };
        self.state.lists = sources.into_iter().map(list).collect();
    }

    async fn read_lists(&mut self) -> Result<(), PortError> {
        let modes = self.state.lists.iter();
        let modes: Vec<Mode> = modes.map(|x| x.mode(self.now, self.whole)).collect();
        if modes.contains(&Mode::Full) {
            self.state.ids = None;
        }
        self.pass(modes.iter().copied().enumerate()).await?;
        if !self.state.needs_ids(self.now) && self.named.is_empty() {
            return Ok(());
        }
        // Until all is told, the next fetch has to ask for them again.
        self.state.ids = None;
        let rest = (0..modes.len()).filter(|at| modes[*at] != Mode::Full);
        self.pass(rest.map(|at| (at, Mode::Ids))).await?;
        self.read_unknown().await?;
        let is_sure = self.find_lost().await?;
        // While the first lists were read, a story may have moved past us.
        let is_first = self.state.answer.is_none();
        if is_sure && !is_first && self.failed_lists().is_empty() {
            self.state.ids = Some(self.now);
        }
        Ok(())
    }

    /// Reads these lists and takes each in as soon as it's there.
    async fn pass(&mut self, jobs: impl Iterator<Item = (usize, Mode)>) -> Result<(), PortError> {
        let fields = fields(self.estimate());
        let jobs = jobs.map(|(at, mode)| Job {
            at,
            mode,
            path: path(self.board, self.state.lists[at].source),
            fields: fields.clone(),
            named: self.named.clone(),
        });
        let jobs: Vec<Job> = jobs.collect();
        let client = self.client;
        few_at_once(
            jobs,
            |job| async move {
                let listed = read(client, &job).await?;
                Ok((job, listed))
            },
            |(job, listed)| self.take(&job, listed),
        )
        .await
    }

    fn take(&mut self, job: &Job, listed: Listed) -> Result<(), PortError> {
        let Listed { items, mut end } = listed;
        let source = self.state.lists[job.at].source;
        if source == Source::Backlog
            && self.may_lack_backlog()
            && matches!(&end, End::Failed(failure) if failure.status == Some(400))
        {
            end = End::Complete;
        }
        self.has_news |= !items.is_empty() || !matches!(end, End::Failed(_));
        let estimate = self.estimate().map(String::from);
        let estimate = estimate.as_deref();
        let extent = match end {
            End::Complete => Extent::Complete,
            End::Cut => Extent::Cut,
            End::Failed(_) => Extent::Failed,
        };
        let State {
            lists, known, ids, ..
        } = &mut *self.state;
        let list = &mut lists[job.at];
        let read = (extent, self.now);
        match job.mode {
            Mode::Full => known.take_full(list, &items, estimate, read),
            Mode::Changed(_) => {
                if known.take_changed(list, &items, estimate, read) {
                    *ids = None;
                }
            }
            Mode::Ids => known.take_ids(list, &items, extent),
        }
        match end {
            End::Failed(failure) => self.fail(Piece::Stories(source), failure),
            End::Complete | End::Cut => {
                self.has_answer = true;
                Ok(())
            }
        }
    }

    /// Notes what could not be read. If Jira never answers, that is an error:
    /// the other requests would only take just as long.
    fn fail(&mut self, part: Piece, failure: NotRead) -> Result<(), PortError> {
        if failure.is_silence() {
            self.silences += 1;
        } else if matches!(part, Piece::Stories(_)) {
            self.has_answer = true;
        }
        if !self.has_answer && self.silences >= MOST_SILENCES {
            return Err(failure.error);
        }
        // One problem for each part is enough.
        if self.failed.iter().all(|(other, _)| *other != part) {
            self.failed.push((part, failure.error));
        }
        Ok(())
    }

    /// Then Jira refuses to list it, and that is no problem.
    fn may_lack_backlog(&self) -> bool {
        let board = self.state.board.as_ref();
        board.is_some_and(|(board, _)| board.kind() == BoardKind::Unclear)
    }

    fn estimate(&self) -> Option<&str> {
        let (board, _) = self.state.board.as_ref()?;
        board.estimate()
    }

    pub fn finish(self, me: &Person, own: &Own) -> Fetched {
        let failed = self.failed_lists();
        let problems = self.problems();
        let cut = self.state.lists.iter().filter(|list| list.cut);
        let cut = cut.map(|list| Piece::Stories(list.source).part()).collect();
        let missing = self.missing();
        let unread = missing.iter().filter_map(|part| match part {
            Part::Stories(sprint) => Some(*sprint),
            Part::Columns | Part::Sprints => None,
        });
        let unread: Vec<Option<u64>> = unread.collect();
        let State {
            board,
            sprints,
            lists,
            known,
            ids,
            sought,
            answer,
            missing: last_missing,
        } = self.state;
        let is_fresh = |source| !failed.contains(&source);
        let fresh: Vec<&List> = lists.iter().filter(|x| is_fresh(x.source)).collect();
        if have_doubt(&fresh) {
            *ids = None;
        }
        lists.iter_mut().for_each(List::is_told);
        sought.clear();
        let data = JiraData {
            me: me.clone(),
            board: board
                .as_ref()
                .map_or_else(BoardKind::default, |(x, _)| x.kind()),
            sprints: sprints.clone(),
            columns: board.iter().flat_map(|(x, _)| x.columns.clone()).collect(),
            denied: board.iter().flat_map(|(x, _)| x.denied.clone()).collect(),
            stories: own.arrange_read(known.stories(lists, is_fresh), &unread, self.now),
        };
        let last = answer.replace(data.clone());
        // Without data, the engine takes the same parts for missing as before.
        let is_news = self.whole || last.as_ref() != Some(&data) || *last_missing != missing;
        last_missing.clone_from(&missing);
        Fetched {
            data: is_news.then_some(data),
            missing,
            cut,
            problems,
        }
    }

    fn failed_lists(&self) -> Vec<Source> {
        let lists = self.failed.iter().filter_map(|(part, _)| match part {
            Piece::Stories(source) => Some(*source),
            Piece::Columns | Piece::Sprints => None,
        });
        lists.collect()
    }

    /// Each part once, always in the same order.
    fn missing(&self) -> Vec<Part> {
        let mut parts: BTreeSet<Part> = self.failed.iter().map(|(piece, _)| piece.part()).collect();
        // Until the backlog was read once, all of its stories seem to be on the
        // board.
        let mut lists = self.state.lists.iter();
        let is_unread = lists.any(|x| x.source == Source::Backlog && !x.was_read());
        let mut lists = self.state.lists.iter();
        if is_unread && lists.any(|x| x.source == Source::BesideBacklog) {
            parts.insert(Piece::Stories(Source::BesideBacklog).part());
        }
        parts.into_iter().collect()
    }

    fn problems(&self) -> Vec<String> {
        let State {
            board,
            sprints,
            lists,
            ..
        } = &*self.state;
        let hidden = board.as_ref().and_then(|(board, _)| board.problem.clone());
        let failed = self.failed.iter().map(|(part, error)| {
            let name = match part {
                Piece::Columns => "the columns of the board".into(),
                Piece::Sprints => SPRINTS.into(),
                Piece::Stories(source) => name(*source, sprints),
            };
            could_not_update(&name, &error.to_string())
        });
        let cut = lists.iter().filter(|list| list.cut);
        let cut: Vec<String> = cut.map(|list| name(list.source, sprints)).collect();
        let too_large = (!cut.is_empty()).then(|| {
            let lists = cut.join(", ");
            format!("The board is too large to show everything. Stories are missing in {lists}.")
        });
        hidden.into_iter().chain(failed).chain(too_large).collect()
    }
}

const SPRINTS: &str = "the list of sprints";

fn could_not_update(name: &str, why: &str) -> String {
    format!("Could not update {name}: {why}")
}

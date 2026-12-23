//! Stories that a list no longer has, or of which only the ID is known.

use super::{Piece, Round};
use crate::domain::IssueId;
use crate::jira::client::NotRead;
use crate::jira::lists::{Mode, lost};
use crate::jira::reading::{BATCH, MOST_NAMED, read_batch};
use crate::jira::stories::fields;
use crate::jira::wire::ends_all;
use crate::ports::PortError;

impl Round<'_> {
    /// Asks again for stories that are in no list any more: they may have moved
    /// meanwhile, or the lists lag behind. A few are asked for by name. Many
    /// names would take many requests, so then the lists are only read again,
    /// and `false` says that they may still lag behind.
    pub(super) async fn find_lost(&mut self) -> Result<bool, PortError> {
        let last = self.state.answer.iter().flat_map(|x| &x.stories);
        let mut lost = lost(&self.state.lists, last);
        lost.retain(|id| !self.state.sought.contains(id));
        if lost.is_empty() {
            return Ok(true);
        }
        // Noted before: if this fetch is given up, the next one goes on.
        self.state.sought.extend(lost.iter().cloned());
        let is_sure = lost.len() <= MOST_NAMED;
        if is_sure {
            self.named.extend(lost);
        }
        let failed = self.failed_lists();
        let lists = self.state.lists.iter().enumerate();
        let lists = lists.filter(|(_, list)| !failed.contains(&list.source));
        let lists: Vec<_> = lists.map(|(at, _)| (at, Mode::Ids)).collect();
        self.pass(lists.into_iter()).await?;
        self.read_unknown().await?;
        Ok(is_sure)
    }

    /// Reads the stories that only their IDs told about.
    pub(super) async fn read_unknown(&mut self) -> Result<(), PortError> {
        let lists = self.state.lists.iter();
        let unknown = lists.map(|list| self.state.known.unknown(list)).enumerate();
        let (many, few): (Vec<_>, Vec<_>) = unknown.partition(|(_, ids)| ids.len() > BATCH);
        let many = many.into_iter().map(|(at, _)| (at, Mode::Full));
        self.pass(many).await?;
        let mut ids: Vec<IssueId> = few.into_iter().flat_map(|(_, ids)| ids).collect();
        ids.extend(self.state.known.keyless());
        ids.sort();
        ids.dedup();
        let mut refused = None;
        for ids in ids.chunks(BATCH) {
            if let Err(failure) = self.read_single(ids).await {
                if ends_all(&failure.error) {
                    return Err(failure.error);
                }
                if failure.is_silence() {
                    self.fail_lists(&self.lists_with(ids), &failure)?;
                } else {
                    let (all, _) = refused.get_or_insert_with(|| (Vec::new(), failure));
                    all.extend_from_slice(ids);
                }
            }
        }
        if let Some((ids, failure)) = refused {
            self.read_instead(&ids, &failure).await?;
        }
        Ok(())
    }

    async fn read_single(&mut self, ids: &[IssueId]) -> Result<(), NotRead> {
        let batch = read_batch(self.client, ids, &fields(self.estimate())).await?;
        let estimate = self.estimate().map(String::from);
        let told = self.state.known.learn(&batch.items, estimate.as_deref());
        if batch.has_errors {
            let left_out = ids.iter().filter(|id| !told.contains(id));
            let left_out: Vec<IssueId> = left_out.cloned().collect();
            let text = "Jira left out some stories. Try again later.";
            let failure = PortError::Other(text.into()).into();
            self.fail_lists(&self.lists_with(&left_out), &failure)?;
        }
        Ok(())
    }

    /// Reads the lists of these stories in full, because Jira doesn't tell
    /// about the stories alone. That takes long, so it's done rarely.
    async fn read_instead(&mut self, ids: &[IssueId], why: &NotRead) -> Result<(), PortError> {
        let lists = self.lists_with(ids);
        let (now, state) = (self.now, &mut *self.state);
        let may = |at: &usize| state.lists[*at].may_stand_in(now);
        let (full, failed): (Vec<_>, Vec<_>) = lists.into_iter().partition(may);
        if !full.is_empty() {
            tracing::warn!("single stories could not be read: {}", why.error);
        }
        self.fail_lists(&failed, why)?;
        self.pass(full.into_iter().map(|at| (at, Mode::Full))).await
    }

    /// The numbers of the lists that have one of these stories.
    fn lists_with(&self, ids: &[IssueId]) -> Vec<usize> {
        let lists = self.state.lists.iter().enumerate();
        let lists = lists.filter(|(_, list)| ids.iter().any(|id| list.has(id)));
        lists.map(|(at, _)| at).collect()
    }

    fn fail_lists(&mut self, lists: &[usize], failure: &NotRead) -> Result<(), PortError> {
        for at in lists {
            let source = self.state.lists[*at].source;
            self.fail(Piece::Stories(source), failure.clone())?;
        }
        Ok(())
    }
}

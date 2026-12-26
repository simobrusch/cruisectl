//! One pull request as it is now, for whoever has a question about it alone.

use jiff::{SignedDuration, Timestamp};

use super::error::Failed;
use super::one::{self, Read, Wish};
use super::prs::{self, Around, Listed};
use super::reader::Reader;
use super::repos::{Watched, concerns_all};
use super::rules::{self, Rules};
use crate::domain::{Evidence, Gap, Pr, PrId};

/// So long after a change, checks can still appear.
const SETTLING: SignedDuration = SignedDuration::from_secs(60);

pub(super) struct Now {
    pub pr: Pr,
    /// What its target asks for, or `None` if nobody could read it. The pull request
    /// isn't called clean then.
    pub rules: Option<Rules>,
    /// What its cleanliness was judged by.
    pub evidence: Evidence,
}

/// `None` if its repo doesn't have it.
pub(super) async fn read(on: &Reader, watched: &Watched, id: &PrId) -> Result<Option<Now>, Failed> {
    let wish = Wish {
        teams: watched.teams,
        // Only the pull request says which branch it goes into, and so whether they
        // matter. Without a rule for them, they stop nothing.
        signatures: true,
        ai_reviewers: &watched.ai_reviewers,
    };
    // The checks are at least as new as this, however long the rest takes.
    let asked = on.now().await;
    let (listed, full) = match one::read(on, id, &wish).await? {
        Read::Done(read) => {
            let (_, listed, full) = *read;
            (listed, full)
        }
        Read::Gone => return Ok(None),
        Read::Moved => return Err(moved()),
    };
    let base = listed.mark().base;
    let rules = match rules::read(on, &id.repo, &base).await {
        Ok(rules) => Some(rules),
        Err(why) if concerns_all(&why) => return Err(why),
        Err(_) => None,
    };
    let around = Around {
        ai_reviewers: &watched.ai_reviewers,
        full: Some(&full),
        has_failed: false,
        is_early: is_early(&listed, asked),
        rules: rules.as_ref(),
    };
    let (mut pr, mut evidence) = prs::with_evidence(listed, &around);
    if rules.is_none() {
        let gap = Gap::SourceFailed(format!("the rules of {base}"));
        evidence.gaps.push(gap.clone());
        pr.clean = pr.clean.with_gap(gap);
    }
    Ok(Some(Now {
        pr,
        rules,
        evidence,
    }))
}

/// Whether checks could still appear when it was `asked` for. Only the clock of GitHub
/// fits to the time of its last change, and without it, nobody knows.
fn is_early(listed: &Listed, asked: Option<Timestamp>) -> bool {
    let updated = listed.mark().updated;
    asked.is_none_or(|asked| asked.duration_since(updated) < SETTLING)
}

pub(super) fn moved() -> Failed {
    let why = "It changed on GitHub while this was read. cruisectl tries it again soon.";
    Failed::Conflict(why.into())
}

#[cfg(test)]
mod tests;

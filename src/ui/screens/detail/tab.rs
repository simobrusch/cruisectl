//! The tabs, and which one matters now.

use super::subject::{Subject, pr_of_run};
use crate::domain::{How, ItemRef, Pr, PrId, Readiness, SessionState, Snapshot, Verdict};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Story,
    Agent,
    Changes,
    Review,
    Checks,
}

impl Tab {
    pub const ALL: [Tab; 6] = [
        Tab::Overview,
        Tab::Story,
        Tab::Agent,
        Tab::Changes,
        Tab::Review,
        Tab::Checks,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Story => "Story",
            Tab::Agent => "Agent",
            Tab::Changes => "Changes",
            Tab::Review => "Review",
            Tab::Checks => "Checks",
        }
    }

    /// The place among all tabs, from 0.
    pub fn index(self) -> usize {
        self as usize
    }

    /// Whether it shows one pull request at a time.
    pub fn is_for_pr(self) -> bool {
        matches!(self, Tab::Changes | Tab::Review | Tab::Checks)
    }
}

/// The tab that the view of an item opens on, and the pull request that is the
/// reason for it.
pub(super) fn first_place(item: &ItemRef, s: &Snapshot) -> (Tab, Option<PrId>) {
    if let ItemRef::Run(id) = item {
        return (Tab::Checks, pr_of_run(*id, s));
    }
    let Some(subject) = Subject::find(item, s) else {
        return (Tab::Overview, None);
    };
    if matches!(item, ItemRef::Work(_)) {
        return (Tab::Agent, None);
    }
    // Nothing goes on without the user, so that comes before what they can do themselves.
    if subject.works.iter().any(|work| work.needs_user()) {
        return (Tab::Agent, shown_pr(item));
    }
    let (tab, pr) = tab_of_prs(&subject).map_or_else(
        || (tab_without_prs(&subject), None),
        |(tab, pr)| (tab, Some(pr.id.clone())),
    );
    (tab, shown_pr(item).or(pr))
}

/// The pull request that the user has chosen.
fn shown_pr(item: &ItemRef) -> Option<PrId> {
    match item {
        ItemRef::Pr(id) => Some(id.clone()),
        _ => None,
    }
}

/// The first rule that applies to any open pull request decides.
fn tab_of_prs<'a>(subject: &Subject<'a>) -> Option<(Tab, &'a Pr)> {
    type Rule<'s> = &'s dyn Fn(&Pr) -> bool;
    let s = subject.snapshot;
    let waits_for_me = |pr: &Pr| {
        let mut reviewers = pr.reviewers.iter();
        reviewers.any(|review| s.waits_for_my_review(review))
    };
    let rules: [(Tab, Rule); 3] = [
        (Tab::Checks, &|pr| subject.run_index.has_failed_checks(pr)),
        (Tab::Changes, &waits_for_me),
        (Tab::Review, &|pr| is_discussed(pr, s)),
    ];
    let open = || subject.prs.iter().copied().filter(|pr| pr.is_open());
    rules
        .iter()
        .find_map(|(tab, applies)| Some((*tab, open().find(|pr| applies(pr))?)))
}

/// Whether a colleague commented, wants changes or was asked for a review. Open
/// threads that nobody has read count too.
fn is_discussed(pr: &Pr, s: &Snapshot) -> bool {
    let mut remarks = pr.remarks.iter().flatten();
    let mut reviewers = pr.reviewers.iter();
    let has_to_answer = |verdict| matches!(verdict, Verdict::Waiting | Verdict::ChangesRequested);
    remarks.any(|c| !c.from_ai && c.open && !s.is_me(&c.author))
        || pr.unread_threads().is_some()
        || reviewers.any(|r| (r.is_team || !s.is_me(&r.person)) && has_to_answer(r.verdict))
}

fn tab_without_prs(subject: &Subject) -> Tab {
    let is_unclear = subject
        .story
        .is_some_and(|story| matches!(story.readiness, Readiness::Unclear(_)));
    match subject.newest_session().map(|session| &session.state) {
        Some(SessionState::Finished | SessionState::Ended(How::Stopped)) => Tab::Overview,
        Some(_) => Tab::Agent,
        None if subject.works.iter().any(|work| !work.phase.is_over()) => Tab::Agent,
        None if subject.is_done() => Tab::Overview,
        None if is_unclear || subject.is_unstarted() => Tab::Story,
        None => Tab::Overview,
    }
}

//! What the sessions of coding agents say. Only the newest session of a story
//! counts, and none of another site.

use std::collections::HashMap;

use super::index::Index;
use super::{WorkItem, work_item};
use crate::domain::{How, ItemRef, Session, SessionState, Snapshot, StoryKey, Wants};

/// The session of each story whose state is the most recent. Of two with the
/// same time the later one in the snapshot wins.
pub fn newest_sessions(s: &Snapshot) -> impl Iterator<Item = &Session> {
    let mut newest: HashMap<&StoryKey, &Session> = HashMap::new();
    let of_account = || s.sessions.iter().filter(|x| s.is_of_site(x));
    for session in of_account() {
        let kept = newest.entry(&session.story).or_insert(session);
        if session.since >= kept.since {
            *kept = session;
        }
    }
    // The order of the snapshot, not the random one of the map.
    of_account().filter(move |x| newest.get(&x.story).is_some_and(|kept| kept.id == x.id))
}

pub(super) fn stopped_sessions(s: &Index) -> impl Iterator<Item = WorkItem> {
    newest_sessions(s).filter_map(|session| {
        let reason = match &session.state {
            // Whoever stopped it knows.
            SessionState::Running { .. }
            | SessionState::Working
            | SessionState::Ended(How::Stopped) => return None,
            SessionState::Ended(_) => "agent ended",
            SessionState::Waiting(why) if why.wants == Wants::Turn => "your turn",
            SessionState::Waiting(_) => "agent asks",
            SessionState::Failed(_) => "agent failed",
            SessionState::Stalled => "agent stalled",
            SessionState::Finished => "your check",
        };
        Some(work_item(
            item_of_session(s, session),
            reason,
            session.since,
        ))
    })
}

pub(super) fn agents_working(s: &Index) -> Vec<WorkItem> {
    newest_sessions(s)
        .filter(|x| x.state.is_active())
        .map(|x| {
            // A program that tells nothing may also be waiting.
            let does = match x.state {
                SessionState::Working => "works",
                _ => "runs",
            };
            let reason = format!("{} {does}", x.agent);
            work_item(item_of_session(s, x), reason, x.since)
        })
        .collect()
}

/// A session is shown as its story. If the snapshot lacks the story, it is
/// shown as the story's pull request: mine before others, then unmerged, then the
/// newest.
fn item_of_session(s: &Index, session: &Session) -> ItemRef {
    let by_key = ItemRef::Story(session.story.clone());
    if s.story(&session.story).is_some() {
        return by_key;
    }
    s.prs_of(&session.story)
        .iter()
        .max_by_key(|pr| (pr.author.id == s.me.id, !pr.merged, pr.updated))
        .map_or(by_key, |pr| ItemRef::Pr(pr.id.clone()))
}

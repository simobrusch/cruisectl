//! Which works may go on, if there are more of them than agents.

use super::{LoopLimits, Phase, Step, Why, Work, WorkId};

/// The works to send [`super::Event::Start`] to, the most important one first.
/// Those that are under way come before new ones. New ones come in the order of
/// the user, and those that it leaves out come last. `program` says which one
/// does a step of a work.
pub fn may_start<P: PartialEq>(
    works: &[Work],
    order: &[WorkId],
    limits: &LoopLimits,
    program: impl Fn(&Work, Step) -> P,
) -> Vec<WorkId> {
    let running = works.iter().filter(|work| work.runs_agent()).count();
    let mut waiting: Vec<&Work> = works.iter().filter(|work| work.waits_for_agent()).collect();
    waiting.sort_by_key(|work| work.since);
    let free = limits.agents.saturating_sub(running);
    let old = waiting.into_iter().take(free);

    let used_up: Vec<P> = works
        .iter()
        .filter_map(|work| Some(program(work, limited_step(work)?)))
        .collect();
    let has_limit = |work: &Work| {
        let needs = [Step::Plan, Step::Review].map(|step| program(work, step));
        needs.iter().any(|program| used_up.contains(program))
    };
    let place = |work: &Work| order.iter().position(|id| *id == work.id);
    let is_new = |work: &&Work| work.phase == Phase::Queued && work.hold.is_none();
    let mut new: Vec<&Work> = works.iter().filter(is_new).collect();
    new.retain(|work| !has_limit(work));
    new.sort_by_key(|work| place(work).unwrap_or(usize::MAX));
    let new = new.into_iter().take(room(works, limits));
    old.chain(new).map(|work| work.id).collect()
}

/// The step that waits for the end of a usage limit.
fn limited_step(work: &Work) -> Option<Step> {
    let is_limited = work.wait.is_some_and(|wait| wait.why == Why::UsageLimit);
    match work.phase {
        Phase::Doing(step) if is_limited => Some(step),
        _ => None,
    }
}

/// How many new works may begin. One in a step without an agent will soon want
/// one, so it counts too. Nobody knows when one will that waits for a service.
fn room(works: &[Work], limits: &LoopLimits) -> usize {
    let with_team = |work: &&Work| work.phase == Phase::WithTeam;
    if works.iter().filter(with_team).count() >= limits.waiting_prs {
        return 0;
    }
    let is_busy = |work: &&Work| {
        let is_away = work.wait.is_some_and(|wait| wait.why == Why::Unreachable);
        let will_need_one = work.is_under_way() && !is_away && limited_step(work).is_none();
        will_need_one || work.runs_agent()
    };
    let busy = works.iter().filter(is_busy).count();
    limits.agents.saturating_sub(busy)
}

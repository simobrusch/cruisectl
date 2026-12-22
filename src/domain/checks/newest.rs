//! Which checks count, if there are several attempts.
//!
//! A check is only left out if a newer one surely replaces it. In doubt both
//! stay, so that a pass never hides a failure.

use std::collections::BTreeMap;

use super::{Check, CheckState, Outcome};

/// Name, app, workflow and event.
type Source<'a> = (&'a str, u64, u64, &'a str);
/// Run and attempt.
type Age = (u64, u32);
/// The jobs of a source, by their age. Several can share it.
type Attempts<'a> = BTreeMap<Age, Vec<&'a Check>>;

/// The checks that no newer one replaces.
#[derive(Default)]
pub(in crate::domain) struct Weighed {
    pub counted: Vec<Check>,
    /// Failures that a newer attempt skipped or may have left out.
    pub maybe_replaced: Vec<Check>,
    /// Cancelled ones that every newer attempt only skipped.
    pub skipped_later: Vec<Check>,
    /// Failures with a newer run that can't replace theirs.
    pub only_by_rerun: Vec<Check>,
}

impl Weighed {
    /// In a fixed order.
    pub fn all(&self) -> Vec<Check> {
        let mut all = [
            &self.counted[..],
            &self.maybe_replaced,
            &self.skipped_later,
            &self.only_by_rerun,
        ]
        .concat();
        all.sort();
        all
    }

    pub fn only(&self, matters: impl Fn(&Check) -> bool) -> Self {
        let pick = |checks: &[Check]| checks.iter().filter(|c| matters(c)).cloned().collect();
        Self {
            counted: pick(&self.counted),
            maybe_replaced: pick(&self.maybe_replaced),
            skipped_later: pick(&self.skipped_later),
            only_by_rerun: pick(&self.only_by_rerun),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fate {
    Counts,
    MaybeReplaced,
    SkippedLater,
    OnlyByRerun,
    Replaced,
}

/// The checks that may still count, in a fixed order.
pub fn newest(checks: Vec<Check>) -> Vec<Check> {
    weigh(checks).all()
}

pub(in crate::domain) fn weigh(checks: Vec<Check>) -> Weighed {
    let checks = each_job_once(checks);
    let mut sources: BTreeMap<Source, Attempts> = BTreeMap::new();
    for check in &checks {
        if let Some((source, age)) = origin(check) {
            let attempts = sources.entry(source).or_default();
            attempts.entry(age).or_default().push(check);
        }
    }
    let left: Vec<(&Check, Fate)> = checks
        .iter()
        .map(|check| (check, fate(check, &sources)))
        .filter(|(_, fate)| *fate != Fate::Replaced)
        .collect();
    let with = |wanted: Fate| {
        let fate_of = |(check, fate): &(&Check, Fate)| match fate {
            _ if ran_expanded_later(check, &left) => Fate::MaybeReplaced,
            fate => *fate,
        };
        let checks = left.iter().filter(|entry| fate_of(entry) == wanted);
        checks.map(|(check, _)| (*check).clone()).collect()
    };
    Weighed {
        counted: with(Fate::Counts),
        maybe_replaced: with(Fate::MaybeReplaced),
        skipped_later: with(Fate::SkippedLater),
        only_by_rerun: with(Fate::OnlyByRerun),
    }
}

/// Sorted. A job can be read twice while its state changes; the more doubtful
/// one of them counts then.
fn each_job_once(checks: Vec<Check>) -> Vec<Check> {
    let (known, unknown): (Vec<_>, Vec<_>) = checks.into_iter().partition(|c| c.job.is_some());
    let mut jobs: BTreeMap<_, Check> = BTreeMap::new();
    for check in known {
        let doubt = |check: &Check| (check.state.outcome(), check.clone());
        let source = (check.name.clone(), check.app, check.workflow_id);
        let key = (
            check.job,
            source,
            check.event.clone(),
            check.run,
            check.attempt,
        );
        match jobs.get(&key) {
            Some(other) if doubt(other) >= doubt(&check) => {}
            _ => {
                jobs.insert(key, check);
            }
        }
    }
    let mut all: Vec<Check> = jobs.into_values().chain(unknown).collect();
    all.sort();
    all
}

/// `None` if a part of it is unknown.
fn origin(check: &Check) -> Option<(Source<'_>, Age)> {
    let source = (
        check.name.as_str(),
        check.app?,
        check.workflow_id?,
        check.event.as_deref()?,
    );
    Some((source, (check.run?, check.attempt?)))
}

fn fate(check: &Check, sources: &BTreeMap<Source, Attempts>) -> Fate {
    let Some((source, age)) = origin(check) else {
        return Fate::Counts;
    };
    let attempts = &sources[&source];
    let old = &attempts[&age];
    let newer: Vec<&[&Check]> = attempts
        .iter()
        .filter(|(new_age, new)| is_newer(**new_age, new, age, old))
        .map(|(_, new)| new.as_slice())
        .collect();
    let has_failed = check.state.outcome() == Outcome::Failed;
    let is_covered = newer.iter().any(|new| covers(new, old));
    let is_harmless = check.state.outcome() <= Outcome::NothingToDo;
    let is_same_job = is_harmless || !may_trade_places(&newer, old);
    let has_passed = !newer.is_empty() && passed_in_other_run(attempts, age, old, &newer);
    if is_covered && is_same_job || has_passed {
        Fate::Replaced
    } else if was_only_skipped(check, &newer) {
        Fate::SkippedLater
    } else if has_failed && !newer.is_empty() {
        Fate::MaybeReplaced
    } else if has_failed && has_other_run(attempts, age, old) {
        Fate::OnlyByRerun
    } else {
        Fate::Counts
    }
}

/// Whether starting the cancelled run again can tell how the job ends.
fn was_only_skipped(check: &Check, newer: &[&[&Check]]) -> bool {
    let is_skipped = |check: &&Check| check.state.outcome() == Outcome::NothingToDo;
    check.state == CheckState::Cancelled
        && !newer.is_empty()
        && newer.iter().copied().flatten().all(is_skipped)
}

/// Whether a job was cancelled and only skipped later, but passed in another run.
/// With several jobs of one name, nobody can tell which one passed.
///
/// A job that was skipped in a cancelled run and is skipped again needs no pass:
/// it counts as passed, as on GitHub. We accept knowingly that it may have been
/// skipped the first time only because the job that it needs was cancelled.
/// Otherwise every job that pull requests never run would need a person.
fn passed_in_other_run(
    attempts: &Attempts,
    (run, _): Age,
    old: &[&Check],
    newer: &[&[&Check]],
) -> bool {
    let is_alone = old.len() == 1 && newer.iter().all(|new| new.len() == 1);
    let has_passed = |(age, other): (&Age, &Vec<&Check>)| {
        let is_pass = matches!(other[..], [check] if check.state == CheckState::Passed);
        age.0 != run && is_pass && do_the_same(other, old)
    };
    is_alone && are_cancelled(old) && attempts.iter().any(has_passed)
}

/// Whether a newer run exists that never counts as the same.
fn has_other_run(attempts: &Attempts, age: Age, old: &[&Check]) -> bool {
    let is_other =
        |(new_age, new): (&Age, &Vec<&Check>)| new_age.0 > age.0 && !do_the_same(new, old);
    attempts.iter().any(is_other)
}

/// Whether the job that didn't pass may be the one that was skipped later, while
/// another one of the same name ran.
fn may_trade_places(newer: &[&[&Check]], old: &[&Check]) -> bool {
    let share_a_name = old.len() > 1 || newer.iter().any(|new| new.len() > 1);
    let is_skipped = |check: &&Check| check.state.outcome() == Outcome::NothingToDo;
    share_a_name && newer.iter().copied().flatten().any(is_skipped)
}

/// Within a run the attempt decides. Between runs the older one has to be
/// finished, or it could still bring something new.
fn is_newer(new_age: Age, new: &[&Check], old_age: Age, old: &[&Check]) -> bool {
    if new_age.0 == old_age.0 {
        return new_age.1 > old_age.1;
    }
    let is_first = old_age.1 == 1;
    new_age.0 > old_age.0
        && old.iter().all(|check| check.state.is_finished())
        && do_the_same(new, old)
        && (is_first && are_cancelled(old) || started_later(new, old, is_first))
}

/// Whether the runs are for the same pull request. A run that somebody started
/// by hand can have other inputs.
fn do_the_same(new: &[&Check], old: &[&Check]) -> bool {
    let first = old[0].pr;
    let mut all = new.iter().chain(old);
    let by_hand = Some("workflow_dispatch");
    first.is_some() && all.all(|check| check.pr == first && check.event.as_deref() != by_hand)
}

fn are_cancelled(checks: &[&Check]) -> bool {
    let mut checks = checks.iter();
    checks.all(|check| check.state == CheckState::Cancelled)
}

/// GitHub's times are whole seconds. In the same second the run numbers show
/// the order, but a rerun may have started after a newer run.
fn started_later(new: &[&Check], old: &[&Check], is_first: bool) -> bool {
    new.iter().all(|new| {
        let is_later = |(new, old)| new > old || is_first && new == old;
        old.iter()
            .all(|old| new.at.zip(old.at).is_some_and(is_later))
    })
}

/// Whether the newer jobs stand for all the old ones. If fewer of them ran,
/// nobody can tell which one is missing. A cancelled job proves nothing, so it
/// only stands for one that was cancelled or skipped before.
fn covers(new: &[&Check], old: &[&Check]) -> bool {
    let ran = |jobs: &[&Check]| {
        let ran = |check: &&&Check| check.state.outcome() != Outcome::NothingToDo;
        jobs.iter().filter(ran).count()
    };
    let is_cancelled = |check: &&Check| check.state == CheckState::Cancelled;
    let is_idle = |check: &&Check| check.state.outcome() == Outcome::NothingToDo;
    let has_result = old.iter().any(|old| !is_cancelled(old) && !is_idle(old));
    let is_lost = has_result && new.iter().any(is_cancelled);
    !is_lost && new.len() >= old.len() && ran(new) >= ran(old)
}

/// A matrix that is cancelled early is one check, such as `test`. Once it runs,
/// it is `test (linux)` and others. Whether these are all of them, nobody knows.
fn ran_expanded_later(check: &Check, left: &[(&Check, Fate)]) -> bool {
    let Some(((name, app, workflow, event), age)) = origin(check) else {
        return false;
    };
    let prefix = format!("{name} (");
    let is_part = |part: &Check| {
        origin(part).is_some_and(|(source, new_age)| {
            (source.1, source.2, source.3) == (app, workflow, event)
                && source.0.starts_with(&prefix)
                && is_newer(new_age, &[part], age, &[check])
        })
    };
    let mut parts = left.iter().filter(|(other, _)| is_part(other)).peekable();
    check.state == CheckState::Cancelled
        && parts.peek().is_some()
        && parts.all(|(part, _)| part.state == CheckState::Passed)
}

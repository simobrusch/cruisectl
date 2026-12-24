//! How much GitHub still allows, and how long to wait if that is nothing.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use jiff::Timestamp;
use reqwest::header::HeaderMap;
use tokio::time::Instant;

use crate::http::wait;

/// GitHub counts anew after this time.
const HOUR: Duration = Duration::from_secs(60 * 60);
const SHORTEST: Duration = Duration::from_secs(1);

/// The two ways to ask GitHub. Each has a limit of its own, which counts for the
/// person: other programs with the same login use it too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Api {
    Rest,
    GraphQl,
}

impl Api {
    fn resource(self) -> &'static str {
        match self {
            Self::Rest => "core",
            Self::GraphQl => "graphql",
        }
    }
}

/// How much to ask while nobody waits for the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    Normal,
    /// Make all pauses twice as long.
    Slow,
    /// Ask only for what the user wants to see.
    OnlyUser,
}

/// The state of one limit when it was read last.
#[derive(Clone, Copy, Debug)]
struct Window {
    limit: u32,
    remaining: u32,
    ends: Instant,
}

#[derive(Default)]
pub(super) struct Budget {
    rest: Mutex<Option<Window>>,
    graphql: Mutex<Option<Window>>,
}

impl Budget {
    /// Remembers what an answer says about the limit of `api`.
    pub fn note(&self, api: Api, headers: &HeaderMap) {
        let resource = headers.get("x-ratelimit-resource");
        if resource.is_none_or(|name| name != api.resource()) {
            return;
        }
        let Some(new) = read(headers) else { return };
        let mut window = self.window(api);
        // GitHub's regions count for themselves, so the number can go up again. A
        // much later end belongs to the next hour.
        let same = window.filter(|old| {
            Instant::now() < old.ends && new.ends < old.ends + Duration::from_secs(60)
        });
        let least = same.map_or(new.remaining, |old| old.remaining.min(new.remaining));
        *window = Some(Window {
            remaining: least,
            ..new
        });
    }

    /// For how long nothing is left.
    pub fn is_empty_for(&self, api: Api) -> Option<Duration> {
        let window = (*self.window(api)).filter(|window| window.remaining == 0)?;
        let left = window.ends.saturating_duration_since(Instant::now());
        (!left.is_zero()).then_some(left)
    }

    pub fn pace(&self, api: Api) -> Pace {
        let Some(window) = *self.window(api) else {
            return Pace::Normal;
        };
        let left = window.ends.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Pace::Normal;
        }
        let (remaining, limit) = (f64::from(window.remaining), f64::from(window.limit));
        let should_be_left = limit * left.div_duration_f64(HOUR).min(1.0);
        if remaining < limit * 0.1 {
            Pace::OnlyUser
        } else if remaining < should_be_left * 0.5 {
            Pace::Slow
        } else {
            Pace::Normal
        }
    }

    fn window(&self, api: Api) -> MutexGuard<'_, Option<Window>> {
        let window = match api {
            Api::Rest => &self.rest,
            Api::GraphQl => &self.graphql,
        };
        window.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn read(headers: &HeaderMap) -> Option<Window> {
    Some(Window {
        limit: number(headers, "x-ratelimit-limit")?,
        remaining: remaining(headers)?,
        ends: Instant::now() + until_reset(headers)?,
    })
}

fn number<T: std::str::FromStr>(headers: &HeaderMap, name: &str) -> Option<T> {
    headers.get(name)?.to_str().ok()?.trim().parse().ok()
}

pub(super) fn remaining(headers: &HeaderMap) -> Option<u32> {
    number(headers, "x-ratelimit-remaining")
}

fn until_reset(headers: &HeaderMap) -> Option<Duration> {
    let reset = Timestamp::from_second(number(headers, "x-ratelimit-reset")?).ok()?;
    let left = reset.duration_since(wait::now(headers));
    // The end is given in whole seconds.
    let left = Duration::try_from(left).unwrap_or_default() + SHORTEST;
    Some(left.min(HOUR))
}

/// The pause that GitHub asks for, but never more than an hour: if it still has
/// enough of us then, it says so again.
pub(super) fn asked(headers: &HeaderMap) -> Option<Duration> {
    let is_empty = remaining(headers) == Some(0);
    wait::asked(headers, HOUR).or_else(|| until_reset(headers).filter(|_| is_empty))
}

/// The pause after this many refusals in a row that didn't name one.
pub(super) fn unasked(refusals: u32) -> Duration {
    let doubled = 60_u64.saturating_mul(2_u64.saturating_pow(refusals.saturating_sub(1)));
    Duration::from_secs(doubled).min(HOUR)
}

//! When a source may be asked again, and who has to wait for whom.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;

use jiff::Timestamp;
use tokio::sync::{Mutex, Notify};
use tokio::time::{Instant, sleep, sleep_until};

use super::sync::Round;
use crate::ports::PortError;

/// The least time between two fetches of a source.
pub const MIN_PAUSE: Duration = Duration::from_secs(2);
/// A service can name any time. After this, it's asked again anyway.
const LONGEST_WAIT: Duration = Duration::from_secs(60 * 60);
/// While the computer sleeps, the clock of Tokio stands still. So nobody waits
/// longer than this without a look at the other one.
const LOOK_AGAIN: Duration = Duration::from_secs(30);

/// Who wants new data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Engine,
    /// The user asked at this time.
    User(Instant),
}

/// The service named a time. It has come when one of the clocks says so: one
/// stands still during sleep, and the user can set the other one.
struct Busy {
    until: Timestamp,
    ends: Instant,
}

impl Busy {
    fn new(until: Timestamp, now: Timestamp) -> Self {
        let left = Duration::try_from(until.duration_since(now)).unwrap_or_default();
        Self {
            until,
            ends: Instant::now() + left.min(LONGEST_WAIT),
        }
    }

    fn left(&self, now: Timestamp) -> Option<Duration> {
        let left = self.ends.saturating_duration_since(Instant::now());
        (self.until > now && !left.is_zero()).then_some(left)
    }
}

/// When a service that named this time is asked again, and whether that is
/// earlier.
pub fn asked_again(until: Timestamp, now: Timestamp) -> (Timestamp, bool) {
    let latest = now.checked_add(LONGEST_WAIT).unwrap_or(Timestamp::MAX);
    (until.min(latest), until > latest)
}

#[derive(Default)]
struct Pace {
    /// When the last fetch began.
    began: Option<Instant>,
    /// The last beginning or end of a fetch: one that was given up has no end.
    last: Option<Instant>,
    busy: Option<Busy>,
    /// When the login was last rejected, and why. More tries with it can lock the
    /// account, so only a fetch with data ends this.
    rejected: Option<(Instant, PortError)>,
    /// Whether the running fetch began with an older login.
    is_outdated: bool,
}

impl Pace {
    fn begin(&mut self) {
        self.began = Some(Instant::now());
        self.last = self.began;
        self.is_outdated = false;
    }

    fn end<T>(&mut self, answer: &Result<T, PortError>, now: Timestamp) {
        let ended = Instant::now();
        self.last = Some(ended);
        match answer {
            Ok(_) => self.rejected = None,
            Err(why @ PortError::Login { .. }) => self.rejected = Some((ended, why.clone())),
            Err(PortError::Busy { until }) => self.busy = Some(Busy::new(*until, now)),
            Err(_) => {}
        }
    }

    fn is_busy(&self, now: Timestamp) -> bool {
        self.busy.as_ref().is_some_and(|x| x.left(now).is_some())
    }

    fn allows(&self, by: By, now: Timestamp) -> bool {
        let is_let_in = self.rejected.as_ref().is_none_or(|(rejected, _)| match by {
            By::Engine => false,
            // Who asked before that did not know of it.
            By::User(asked) => asked > *rejected,
        });
        is_let_in && !self.is_busy(now)
    }
}

/// Lets one fetch of a source run at a time, so that older data never replaces
/// newer data, and keeps the pauses between them. Callers that wait share the
/// next fetch.
pub struct Turns {
    min_pause: Duration,
    /// The time that the computer shows.
    clock: fn() -> Timestamp,
    /// Never locked across an await.
    pace: StdMutex<Pace>,
    /// Keeps a call for the one who waits for it next.
    became_busy: Notify,
    /// Wakes all who wait for the end of a pause that is over early.
    is_free: Notify,
    started: AtomicU64,
    last: Mutex<Finished>,
}

/// The number of the last finished fetch, and how it ended.
#[derive(Default)]
struct Finished {
    number: u64,
    round: Round,
}

impl Turns {
    pub fn new(min_pause: Duration) -> Self {
        Self {
            min_pause,
            clock: Timestamp::now,
            pace: StdMutex::default(),
            became_busy: Notify::new(),
            is_free: Notify::new(),
            started: AtomicU64::default(),
            last: Mutex::default(),
        }
    }

    fn pace(&self) -> MutexGuard<'_, Pace> {
        self.pace.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns once a fetch that began after this call has finished, or at once
    /// if none may begin now. `fetch` returns how it ended, or `None` if there was
    /// nothing to do.
    pub async fn take(&self, by: By, fetch: impl Future<Output = Option<Round>>) -> Round {
        let seen = self.started.load(Ordering::SeqCst);
        let mut last = self.last.lock().await;
        if last.number > seen {
            return last.round;
        }
        if !self.pace().allows(by, (self.clock)()) {
            return Round::Silent;
        }
        self.rest().await;
        // Only the holder of the lock counts up.
        let number = self.started.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(round) = fetch.await {
            *last = Finished { number, round };
        }
        last.round
    }

    /// Makes the call of a fetch, whose answer sets the pace from here on.
    pub async fn follow<T>(
        &self,
        call: impl Future<Output = Result<T, PortError>>,
    ) -> Result<T, PortError> {
        self.pace().begin();
        let answer = call.await.map_err(|error| match error {
            PortError::Login { .. } if self.pace().is_outdated => {
                PortError::NoAnswer("The login changed during the sync.".into())
            }
            error => error,
        });
        self.pace().end(&answer, (self.clock)());
        if matches!(answer, Err(PortError::Busy { .. })) {
            self.became_busy.notify_one();
        }
        answer
    }

    /// Why nobody may ask now: the login is not let in, or the service wants no
    /// requests yet. Only the user can want another try with such a login.
    pub fn closed(&self) -> Option<PortError> {
        let now = (self.clock)();
        let pace = self.pace();
        let rejection = pace.rejected.as_ref().map(|(_, why)| why.clone());
        let busy = pace.busy.as_ref().filter(|busy| busy.left(now).is_some());
        rejection.or_else(|| busy.map(|busy| PortError::Busy { until: busy.until }))
    }

    /// Something else than a fetch has found out that nobody may ask.
    pub fn close(&self, why: PortError) {
        match why {
            PortError::Busy { until } => {
                self.pace().busy = Some(Busy::new(until, (self.clock)()));
                self.became_busy.notify_one();
            }
            // If a fetch was first, a sync by hand may have been asked for since.
            why => {
                self.pace().rejected.get_or_insert((Instant::now(), why));
            }
        }
    }

    /// The next fetch has a new login.
    pub fn forget_rejection(&self) {
        let mut pace = self.pace();
        pace.rejected = None;
        pace.is_outdated = true;
    }

    /// There is another account, for which no pause of the old one counts.
    pub fn forget_pauses(&self) {
        self.forget_rejection();
        self.pace().busy = None;
        self.is_free.notify_waiters();
    }

    /// Returns once the service has named a time since the last call of this.
    pub async fn busy_again(&self) {
        self.became_busy.notified().await;
    }

    /// Waits until the last fetch is long enough ago.
    pub async fn rest(&self) {
        let last = self.pace().last;
        if let Some(last) = last {
            sleep_until(last + self.min_pause).await;
        }
    }

    /// Whether who asked at this time still waits for a fetch. A rejected login
    /// ends that too.
    pub fn owes(&self, asked: Instant) -> bool {
        let pace = self.pace();
        Some(asked) > pace.began.max(pace.rejected.as_ref().map(|(at, _)| *at))
    }

    /// Waits until the service wants to be asked again. A rejected login is
    /// nothing to wait for.
    pub async fn wait(&self) {
        loop {
            self.rest().await;
            let freed = self.is_free.notified();
            let now = (self.clock)();
            let left = self.pace().busy.as_ref().and_then(|x| x.left(now));
            match left {
                Some(left) => tokio::select! {
                    () = sleep(left.min(LOOK_AGAIN)) => {}
                    () = freed => {}
                },
                None => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::thread;

    use jiff::SignedDuration;

    use super::*;

    /// Returns how long the source has to wait by the clock of the tests.
    async fn waits(until: Timestamp, asleep: Duration) -> Duration {
        let turns = Turns::new(Duration::ZERO);
        let busy = async { Err::<(), _>(PortError::Busy { until }) };
        turns.follow(busy).await.expect_err("busy");
        // Like a computer that sleeps: only the clock of the computer goes on.
        thread::sleep(asleep);
        let start = Instant::now();
        turns.wait().await;
        start.elapsed()
    }

    fn in_ms(number: i64) -> Timestamp {
        Timestamp::now() + SignedDuration::from_millis(number)
    }

    #[tokio::test(start_paused = true)]
    async fn a_pause_that_ended_during_sleep_is_over() {
        let waited = waits(in_ms(100), Duration::from_millis(150)).await;
        assert_eq!(waited, Duration::ZERO);
    }

    thread_local! {
        static SLEPT: Cell<i64> = const { Cell::new(0) };
    }

    fn after_sleep() -> Timestamp {
        Timestamp::now() + SignedDuration::from_millis(SLEPT.get())
    }

    #[tokio::test(start_paused = true)]
    async fn a_sleep_during_the_wait_makes_it_shorter() {
        let turns = Turns {
            clock: after_sleep,
            ..Turns::new(Duration::ZERO)
        };
        let until = in_ms(600_000);
        let busy = async { Err::<(), _>(PortError::Busy { until }) };
        turns.follow(busy).await.expect_err("busy");
        let start = Instant::now();
        let sleeping = async {
            sleep(Duration::from_secs(100)).await;
            SLEPT.set(600_001);
        };

        tokio::join!(turns.wait(), sleeping);

        assert_eq!(start.elapsed().as_secs(), 120);
    }

    /// Such as from the check of a change.
    #[tokio::test(start_paused = true)]
    async fn a_pause_that_begins_during_the_rest_counts_too() {
        let turns = Turns::new(MIN_PAUSE);
        let busy = |ms| {
            let until = in_ms(ms);
            async move { Err::<(), _>(PortError::Busy { until }) }
        };
        let start = Instant::now();
        turns.follow(busy(1_000)).await.expect_err("busy");
        let another = async {
            sleep(Duration::from_millis(1_500)).await;
            turns.follow(busy(60_000)).await.expect_err("busy");
        };

        tokio::join!(turns.wait(), another);

        assert_eq!(start.elapsed().as_secs(), 61);
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_waits_longer_than_an_hour() {
        for until in [in_ms(30 * 3_600_000), Timestamp::MAX] {
            let waited = waits(until, Duration::ZERO).await;
            assert_eq!(waited.as_secs(), 3600, "{until}");
        }
    }
}

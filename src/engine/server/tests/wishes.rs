//! What becomes of the syncs that clients ask for by hand.

use crate::engine::sync::Feed;

use super::pace::{Syncing, in_seconds, jira_pauses, rejected, seconds};
use super::*;

impl Syncing {
    /// From now on, every fetch takes this long and ends with the error.
    fn slowly(&self, seconds: u64, error: PortError) {
        *self.setup.jira.takes.lock().expect("lock") = Duration::from_secs(seconds);
        self.setup.answer(Some(error));
    }

    fn at_once(&self, error: Option<PortError>) {
        *self.setup.jira.takes.lock().expect("lock") = Duration::ZERO;
        self.setup.answer(error);
    }

    /// Asks Jira as the check of a change does.
    fn check(&self) {
        let engine = self.setup.server.engine.clone();
        tokio::spawn(async move { engine.sync().await });
    }
}

#[tokio::test(start_paused = true)]
async fn a_rejected_login_stays_rejected_whatever_comes_after_it() {
    let busy = PortError::Busy {
        until: in_seconds(5),
    };
    for error in [PortError::Offline, busy, PortError::Other("Lost.".into())] {
        let mut syncing = Syncing::with(Some(rejected())).await;
        seconds(60).await;

        syncing.setup.answer(Some(error.clone()));
        syncing.sync().await;
        seconds(10 * 60).await;

        assert_eq!(syncing.setup.fetches(), 2, "after {error:?}");
        let now = syncing.now();
        assert_eq!(now.pauses, jira_pauses(None), "after {error:?}");
        let line = format!("Jira: {}", rejected());
        assert!(now.problems.contains(&line), "{:?}", now.problems);

        syncing.setup.answer(None);
        syncing.sync().await;
        seconds(30).await;
        assert_eq!(syncing.setup.fetches(), 4, "it goes on by itself");
        assert!(syncing.now().pauses.is_empty());
        assert!(syncing.now().problems.is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn after_a_rejection_a_busy_service_still_says_until_when() {
    let mut syncing = Syncing::with(Some(rejected())).await;
    seconds(60).await;
    let until = in_seconds(50);
    syncing.setup.answer(Some(PortError::Busy { until }));

    syncing.sync().await;
    seconds(5).await;

    let both = [jira_pauses(None), jira_pauses(Some(until))].concat();
    assert_eq!(syncing.now().pauses, both);
}

/// The fetch of the check began before the user asked.
#[tokio::test(start_paused = true)]
async fn a_sync_by_hand_outlasts_a_check_that_ends_busy() {
    let mut syncing = Syncing::with(None).await;
    let until = in_seconds(10);
    syncing.slowly(5, PortError::Busy { until });
    syncing.check();
    seconds(2).await;
    assert_eq!(syncing.setup.fetches(), 2);

    syncing.sync().await;
    seconds(5).await;
    assert_eq!(syncing.now().pauses, jira_pauses(Some(until)));
    syncing.at_once(None);
    seconds(12).await;

    assert_eq!(syncing.setup.fetches(), 3);
}

#[tokio::test(start_paused = true)]
async fn syncs_from_before_a_rejection_are_no_new_try() {
    for by_hand in [true, false] {
        let mut syncing = Syncing::with(None).await;
        let (mut other, _served) = syncing.setup.connect(1 << 20).await;
        syncing.slowly(5, rejected());
        if by_hand {
            syncing.sync().await;
        } else {
            syncing.check();
        }
        seconds(3).await;
        assert_eq!(syncing.setup.fetches(), 2);

        syncing.sync().await;
        send(&mut other, ToEngine::Sync).await;
        seconds(60).await;
        assert_eq!(syncing.setup.fetches(), 2, "by hand: {by_hand}");

        send(&mut other, ToEngine::Sync).await;
        seconds(60).await;
        assert_eq!(syncing.setup.fetches(), 3, "by hand: {by_hand}");
    }
}

/// Another fetch begins as soon as the first pause is over.
#[tokio::test(start_paused = true)]
async fn the_end_of_a_pause_leaves_a_newer_one_alone() {
    let until = in_seconds(1);
    let syncing = Syncing::with(Some(PortError::Busy { until })).await;
    let until = in_seconds(60);
    syncing.setup.answer(Some(PortError::Busy { until }));

    syncing.check();
    seconds(5).await;

    assert_eq!(syncing.setup.fetches(), 2);
    assert_eq!(syncing.now().pauses, jira_pauses(Some(until)));
}

/// The first pause is long over when the check of a change is told to wait.
#[tokio::test(start_paused = true)]
async fn a_pause_from_a_check_ends_on_time_too() {
    let until = in_seconds(1);
    let syncing = Syncing::with(Some(PortError::Busy { until })).await;
    seconds(4).await;
    assert!(syncing.now().pauses.is_empty());
    for fetches in 2..4 {
        let until = in_seconds(3);
        syncing.setup.answer(Some(PortError::Busy { until }));
        syncing.check();
        seconds(1).await;
        assert_eq!(syncing.now().pauses, jira_pauses(Some(until)));

        seconds(3).await;

        assert!(syncing.now().pauses.is_empty());
        assert_eq!(syncing.setup.fetches(), fetches, "no extra sync");
    }
}

#[tokio::test(start_paused = true)]
async fn a_new_login_is_tried_at_once() {
    let syncing = Syncing::with(Some(rejected())).await;
    seconds(60).await;
    syncing.slowly(5, rejected());

    syncing.setup.server.logged_in(Feed::Jira);
    seconds(1).await;

    assert_eq!(syncing.setup.fetches(), 2);
    let now = syncing.now();
    assert!(now.pauses.is_empty(), "{:?}", now.pauses);
    assert!(now.problems.is_empty(), "{:?}", now.problems);
    seconds(60).await;
    assert_eq!(syncing.now().pauses, jira_pauses(None));
    assert_eq!(syncing.setup.fetches(), 2, "it's rejected as well");
}

/// Without that, the new login would never be tried.
#[tokio::test(start_paused = true)]
async fn a_late_answer_to_the_old_login_does_not_reject_the_new_one() {
    let mut syncing = Syncing::with(Some(rejected())).await;
    syncing.slowly(5, rejected());
    seconds(3).await;
    syncing.sync().await;
    seconds(2).await;
    assert_eq!(syncing.setup.fetches(), 2, "with the old login");

    syncing.setup.server.logged_in(Feed::Jira);
    syncing.at_once(Some(PortError::Offline));
    seconds(4).await;
    assert!(
        syncing.now().pauses.is_empty(),
        "{:?}",
        syncing.now().pauses
    );
    seconds(5).await;

    assert_eq!(syncing.setup.fetches(), 3, "with the new login");
    let problems = &syncing.now().problems;
    assert_eq!(*problems, [PortError::Offline.to_string()]);
    seconds(60).await;
    assert!(syncing.setup.fetches() > 4, "it goes on by itself");
}

/// More tries with the other one could lock that account.
#[tokio::test(start_paused = true)]
async fn a_new_login_for_one_service_leaves_the_other_one_alone() {
    for feed in [Feed::Jira, Feed::GitHub] {
        let mut syncing = Syncing::with(Some(rejected())).await;
        *syncing.setup.jira.github_error.lock().expect("lock") = Some(rejected());
        // This tries both.
        syncing.sync().await;
        seconds(60).await;
        let before = (syncing.setup.fetches(), syncing.github_fetches());

        syncing.setup.server.logged_in(feed);
        seconds(60).await;

        let after = (syncing.setup.fetches(), syncing.github_fetches());
        let expected = match feed {
            Feed::Jira => (before.0 + 1, before.1),
            _ => (before.0, before.1 + 1),
        };
        assert_eq!(after, expected, "{feed:?}");

        syncing.sync().await;
        seconds(60).await;
        let both = (syncing.setup.fetches(), syncing.github_fetches());
        assert_eq!(both, (after.0 + 1, after.1 + 1), "by hand");
    }
}

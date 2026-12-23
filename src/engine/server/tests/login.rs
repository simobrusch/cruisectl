//! What a new login changes while Jira is left alone.

use super::pace::{REJECTED, Syncing, in_seconds, jira_pauses, seconds};
use super::*;

#[tokio::test(start_paused = true)]
async fn a_new_login_ends_the_rejection_of_the_old_one() {
    let mut syncing = Syncing::with(Some(REJECTED)).await;
    assert_eq!(syncing.now().pauses, jira_pauses(None));
    syncing.setup.answer(None);

    send(&mut syncing.client, ToEngine::LoginChanged).await;
    seconds(3).await;

    assert_eq!(syncing.setup.fetches(), 2);
    let now = syncing.now();
    assert!(now.pauses.is_empty() && now.problems.is_empty());
}

/// Jira counts the requests of the account, whatever its token is.
#[tokio::test(start_paused = true)]
async fn a_new_token_does_not_end_a_pause_that_jira_asked_for() {
    let until = in_seconds(600);
    let mut syncing = Syncing::with(Some(PortError::Busy { until })).await;

    send(&mut syncing.client, ToEngine::LoginChanged).await;
    seconds(60).await;

    assert_eq!(syncing.setup.fetches(), 1);
    assert_eq!(syncing.now().pauses, jira_pauses(Some(until)));
}

#[tokio::test(start_paused = true)]
async fn a_logout_ends_all_pauses_of_the_account() {
    let until = in_seconds(600);
    for error in [REJECTED, PortError::Busy { until }] {
        let mut syncing = Syncing::with(Some(error)).await;
        syncing.setup.answer(None);
        // From here on, the next sync waits for the end of the pause.
        syncing.sync().await;
        seconds(1).await;

        send(&mut syncing.client, ToEngine::LoggedOut).await;
        seconds(3).await;

        assert_eq!(syncing.now().pauses, []);
        assert!(syncing.now().synced_at.is_some(), "asked again at once");
    }
}

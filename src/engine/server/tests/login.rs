//! What a new login changes while Jira is left alone.

use super::pace::{Syncing, in_seconds, jira_pauses, rejected, seconds};
use super::*;

#[tokio::test(start_paused = true)]
async fn a_new_login_ends_the_rejection_of_the_old_one() {
    let mut syncing = Syncing::with(Some(rejected())).await;
    assert_eq!(syncing.now().pauses, jira_pauses(None));
    syncing.setup.answer(None);

    send(&mut syncing.client, ToEngine::LoginChanged(Service::Jira)).await;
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

    send(&mut syncing.client, ToEngine::LoginChanged(Service::Jira)).await;
    seconds(60).await;

    assert_eq!(syncing.setup.fetches(), 1);
    assert_eq!(syncing.now().pauses, jira_pauses(Some(until)));
}

#[tokio::test(start_paused = true)]
async fn a_logout_ends_all_pauses_of_the_account() {
    let until = in_seconds(600);
    for error in [rejected(), PortError::Busy { until }] {
        let mut syncing = Syncing::with(Some(error)).await;
        syncing.setup.answer(None);
        // From here on, the next sync waits for the end of the pause.
        syncing.sync().await;
        seconds(1).await;

        send(&mut syncing.client, ToEngine::LoggedOut(Service::Jira)).await;
        seconds(3).await;

        assert_eq!(syncing.now().pauses, []);
        assert!(syncing.now().synced_at.is_some(), "asked again at once");
    }
}

#[tokio::test(start_paused = true)]
async fn a_new_github_login_is_tried_at_once_and_leaves_jira_alone() {
    let mut syncing = Syncing::with(None).await;
    let github = syncing.setup.jira.clone();
    *github.github_error.lock().expect("lock") = Some(rejected());
    seconds(20).await;
    let fetches = (syncing.github_fetches(), syncing.setup.fetches());
    assert_eq!(syncing.now().pauses[0].service, "GitHub");
    *github.github_error.lock().expect("lock") = None;

    let message = ToEngine::LoginChanged(Service::Github);
    send(&mut syncing.client, message).await;
    seconds(3).await;

    assert_eq!(github.github_logins.load(Ordering::SeqCst), 1);
    assert_eq!(github.logins.load(Ordering::SeqCst), 0);
    let now = (syncing.github_fetches(), syncing.setup.fetches());
    assert_eq!(now, (fetches.0 + 1, fetches.1));
    assert_eq!(syncing.now().pauses, []);
}

/// Also not by an answer that is still on its way.
#[tokio::test(start_paused = true)]
async fn after_a_github_logout_nothing_of_it_stays() {
    let mut syncing = Syncing::with(None).await;
    let github = syncing.setup.jira.clone();
    let stories = syncing.now().stories.len();
    github.github_hangs.store(true, Ordering::SeqCst);
    seconds(20).await;
    *github.github_error.lock().expect("lock") = Some(rejected());
    github.github_hangs.store(false, Ordering::SeqCst);

    let message = ToEngine::LoggedOut(Service::Github);
    send(&mut syncing.client, message).await;
    seconds(3).await;

    let now = syncing.now();
    assert_eq!(now.github_me, None);
    assert!(now.prs.is_empty() && now.runs.is_empty() && now.repos.is_empty());
    assert_eq!((now.stories.len(), stories > 0), (stories, true));
    assert_eq!(syncing.github_fetches(), 3, "the old one was given up");
    syncing.setup.server.engine.saved().await;
    let path = syncing.setup.folder.path().join("test.db");
    let store = Store::open(&path).expect("store");
    let saved = store.load::<crate::domain::Pr>().expect("load");
    assert_eq!(saved.items, []);
}

//! Who has to wait for whom.

use std::time::Duration;

use super::*;

fn slow() -> Reply {
    pay().after(Duration::from_secs(2))
}

#[tokio::test(start_paused = true)]
async fn one_request_follows_another() {
    let (fake, client) = repo(vec![slow()]).await;

    let repos = tokio::join!(read(&client), read(&client), read(&client));

    assert!(repos.0.is_ok() && repos.1.is_ok() && repos.2.is_ok());
    assert_eq!(fake.most_at_once(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_user_waits_for_nobody_else() {
    let (fake, client) = repo(vec![slow()]).await;
    let mine = client.for_user();

    let begin = tokio::time::Instant::now();
    let users = async {
        let repo = read(&mine).await;
        (repo, begin.elapsed())
    };
    let repos = tokio::join!(read(&client), read(&client), read(&client), users);

    let (repo, took) = repos.3;
    assert!(repo.is_ok());
    assert!(took < Duration::from_secs(3), "{took:?}");
    assert_eq!(fake.most_at_once(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_pause_is_for_the_user_too() {
    let busy = Reply::says(429, "Slow down.").header("Retry-After", "600");
    let (fake, client) = repo(vec![busy, pay()]).await;

    assert!(read(&client).await.is_err());

    let error = read(&client.for_user()).await;
    assert!(matches!(error, Err(Failed::Limit { .. })), "{error:?}");
    assert_eq!(asked(&fake).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_lost_connection_is_no_empty_answer() {
    for lost in [
        pay().lost(),
        pay().cut(),
        pay().after(Duration::from_secs(60)),
    ] {
        let (_fake, client) = repo(vec![lost]).await;
        let error = read(&client).await;
        assert!(matches!(error, Err(Failed::NoAnswer(_))), "{error:?}");
    }
    // After this answer, there is no open connection left to use.
    let (fake, client) = repo(vec![pay().without_length()]).await;
    assert!(read(&client).await.is_ok());
    fake.disappear();
    assert_eq!(read(&client).await, Err(Failed::Offline));
}

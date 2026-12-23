//! An open story belongs to an account too.

use super::fake::{after, failing};
use super::login::{Two, assert_empty, other_site};
use super::*;
use crate::domain::samples::account;
use crate::domain::{StoryDetails, Unread};
use crate::ports::PortError;

type Answer = Result<Box<StoryDetails>, Unread>;

fn read(engine: &Engine) -> tokio::task::JoinHandle<Answer> {
    let engine = engine.clone();
    tokio::spawn(async move { engine.details(StoryKey("PAY-142".into()), None).await })
}

/// Both accounts have this story, so the wrong one would go unnoticed.
#[tokio::test(start_paused = true)]
async fn a_story_is_read_with_the_login_that_counts() {
    let two = Two::new().await;
    assert!(read(&two.t.engine).await.expect("no panic").is_ok());
    two.t.fake.on_story(failing(PortError::Offline));

    two.change();

    assert!(read(&two.t.engine).await.expect("no panic").is_ok());
}

#[tokio::test(start_paused = true)]
async fn nothing_of_a_story_is_told_after_a_new_login() {
    let changes: [fn(&Two); 3] = [
        Two::change,
        |two| two.t.engine.logged_out(Service::Jira),
        |two| two.t.engine.login_changed(Service::Jira),
    ];
    for change in changes {
        let two = Two::new().await;
        two.t.fake.on_story(after(10));
        let reading = read(&two.t.engine);
        wait_ms(5_000).await;

        change(&two);
        wait_ms(1).await;

        assert!(reading.is_finished(), "nobody waits for it");
        let why = Unread::for_now("The login changed meanwhile.");
        assert_eq!(reading.await.expect("no panic"), Err(why));
    }
}

/// The settings can name another account before anyone tells the engine.
#[tokio::test(start_paused = true)]
async fn reading_a_story_notices_another_account_too() {
    let two = Two::new().await;
    two.edit_settings();

    let _ = read(&two.t.engine).await.expect("no panic");

    assert_empty(&two.t.now());
}

#[tokio::test(start_paused = true)]
async fn clients_hear_whose_data_it_is() {
    let two = Two::new().await;
    let first = two.t.now();
    assert_eq!(first.account, Some(account()));

    two.change();
    let second = two.t.now();
    assert_eq!(second.account, Some(other_site()));
    assert!(second.has_other_owner(&first));

    two.t.engine.sync().await;
    let third = two.t.now();
    two.t.engine.logged_out(Service::Jira);
    assert!(two.t.now().has_other_owner(&third), "it's nobody's");
}

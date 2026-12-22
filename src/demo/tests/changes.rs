//! Tests of the changes the demo takes and refuses.

use super::{jira, key, now, numbered, ranked};
use crate::demo::ports;
use crate::ports::{PortError, Ports};

async fn column(ports: &Ports, name: &str) -> String {
    let stories = jira(ports).await.stories;
    let story = stories.into_iter().find(|story| story.key == key(name));
    story.expect("story exists").column
}

fn refused(text: &str) -> Result<(), PortError> {
    Err(PortError::Refused(text.into()))
}

#[tokio::test]
async fn moving_changes_the_next_fetch() {
    let ports = ports(now());

    let moved = ports
        .jira
        .move_story(&key("PAY-155"), "To Do", "In Progress")
        .await;

    assert_eq!(moved, Ok(()));
    assert_eq!(column(&ports, "PAY-155").await, "In Progress");
}

#[tokio::test]
async fn moving_with_a_wrong_from_is_refused() {
    let ports = ports(now());

    let moved = ports
        .jira
        .move_story(&key("PAY-155"), "In Review", "Done")
        .await;

    assert_eq!(
        moved,
        Err(PortError::Changed {
            now: "To Do".into()
        })
    );
    assert_eq!(column(&ports, "PAY-155").await, "To Do");
}

#[tokio::test]
async fn pay_133_cannot_go_to_done() {
    let ports = ports(now());

    let moved = ports
        .jira
        .move_story(&key("PAY-133"), "In Review", "Done")
        .await;

    assert_eq!(moved, refused("PAY-133 needs one more approval first."));
    assert_eq!(column(&ports, "PAY-133").await, "In Review");
}

#[tokio::test]
async fn moving_to_an_unknown_place_is_refused() {
    let ports = ports(now());

    let story = ports
        .jira
        .move_story(&key("PAY-999"), "To Do", "Done")
        .await;
    let column = ports
        .jira
        .move_story(&key("PAY-155"), "To Do", "Later")
        .await;

    assert_eq!(story, refused("PAY-999 doesn't exist."));
    assert_eq!(column, refused("There is no column Later."));
}

#[tokio::test]
async fn ranking_reorders_and_renumbers_one_list() {
    let ports = ports(now());

    let first = ports
        .jira
        .rank(&key("PAY-161"), Some(&key("PAY-160")))
        .await;

    assert_eq!(first, Ok(()));
    assert_eq!(
        ranked(&ports, None).await,
        numbered(&["PAY-161", "PAY-160"])
    );
    assert_eq!(
        ranked(&ports, Some(43)).await,
        numbered(&["PAY-163", "PAY-164"])
    );
}

#[tokio::test]
async fn ranking_without_a_successor_puts_the_story_last() {
    let ports = ports(now());

    let last = ports.jira.rank(&key("PAY-163"), None).await;
    let unmoved = ports
        .jira
        .rank(&key("PAY-160"), Some(&key("PAY-160")))
        .await;

    assert_eq!((last, unmoved), (Ok(()), Ok(())));
    assert_eq!(
        ranked(&ports, Some(43)).await,
        numbered(&["PAY-164", "PAY-163"])
    );
    assert_eq!(
        ranked(&ports, None).await,
        numbered(&["PAY-160", "PAY-161"])
    );
}

#[tokio::test]
async fn ranking_against_the_wrong_story_is_refused() {
    let ports = ports(now());
    let before = jira(&ports).await;

    let unknown = ports.jira.rank(&key("PAY-999"), None).await;
    let successor = ports
        .jira
        .rank(&key("PAY-160"), Some(&key("PAY-998")))
        .await;
    let elsewhere = ports
        .jira
        .rank(&key("PAY-160"), Some(&key("PAY-163")))
        .await;

    assert_eq!(unknown, refused("PAY-999 doesn't exist."));
    assert_eq!(successor, refused("PAY-998 doesn't exist."));
    assert_eq!(elsewhere, refused("PAY-163 is in another list."));
    assert_eq!(jira(&ports).await, before);
}

#[tokio::test]
async fn setting_the_sprint_appends_the_stories_there() {
    let ports = ports(now());
    let keys = [key("PAY-161"), key("PAY-163")];

    let set = ports.jira.set_sprint(&keys, Some(43)).await;

    assert_eq!(set, Ok(()));
    assert_eq!(ranked(&ports, None).await, numbered(&["PAY-160"]));
    assert_eq!(
        ranked(&ports, Some(43)).await,
        numbered(&["PAY-163", "PAY-164", "PAY-161"])
    );
}

#[tokio::test]
async fn setting_an_unknown_sprint_or_story_changes_nothing() {
    let ports = ports(now());
    let before = jira(&ports).await;

    let sprint = ports.jira.set_sprint(&[key("PAY-160")], Some(99)).await;
    let story = ports
        .jira
        .set_sprint(&[key("PAY-160"), key("PAY-999")], Some(42))
        .await;

    assert_eq!(sprint, refused("There is no sprint 99."));
    assert_eq!(story, refused("PAY-999 doesn't exist."));
    assert_eq!(jira(&ports).await, before);
}

#[tokio::test]
async fn setting_no_sprint_moves_the_stories_into_the_backlog() {
    let ports = ports(now());
    let keys = [key("PAY-155"), key("PAY-142")];

    let set = ports.jira.set_sprint(&keys, None).await;

    assert_eq!(set, Ok(()));
    assert_eq!(
        ranked(&ports, None).await,
        numbered(&["PAY-160", "PAY-161", "PAY-155", "PAY-142"])
    );
    let active = ranked(&ports, Some(42)).await;
    assert!(active.iter().all(|(k, _)| k != "PAY-155" && k != "PAY-142"));
}

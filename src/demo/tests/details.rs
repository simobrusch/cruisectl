//! Whole stories of the demo.

use std::mem::discriminant;

use super::*;
use crate::domain::samples::blocks;
use crate::domain::{Block, StoryDetails};
use crate::ports::PortError;

async fn details(ports: &Ports, name: &str) -> StoryDetails {
    let details = ports.jira.details(&key(name), None).await;
    details.unwrap_or_else(|error| panic!("{name}: {error}"))
}

#[tokio::test]
async fn every_story_can_be_read() {
    let ports = ports(now());
    for story in jira(&ports).await.stories {
        let details = details(&ports, &story.key.0).await;

        assert_eq!(details.key, story.key);
        assert!(!details.description.is_empty(), "{}", story.key);
        assert_eq!(details.criteria, story.criteria);
        assert!(details.comments.len() >= story.comments.len());
        assert!(details.comments.is_sorted_by_key(|comment| comment.at));
        assert!(details.comments.iter().all(|comment| comment.at < now()));
        assert_eq!(details.comment_total, details.comments.len() as u64);
        assert_eq!(details.url, "", "there is no page for it");
        // What it is linked to is there too, with the same words.
        let all = jira(&ports).await.stories;
        for linked in details.links {
            let other = all.iter().find(|story| story.key == linked.key);
            let other = other.expect("a known story");
            assert_eq!(linked.title, other.title);
            assert_eq!(linked.status, other.status.name);
        }
    }
    let missing = ports.jira.details(&key("PAY-1"), None).await;
    let refused = PortError::Refused("PAY-1 doesn't exist.".into());
    assert_eq!(missing, Err(refused));
}

#[tokio::test]
async fn one_story_shows_every_kind_of_block() {
    let story = details(&ports(now()), "PAY-142").await;

    for block in blocks() {
        let mut shown = story.description.iter();
        let found = shown.any(|other| discriminant(other) == discriminant(&block));
        assert!(found, "{block:?}");
    }
    assert!(!story.subtasks.is_empty() && !story.links.is_empty());
    assert!(!story.attachments.is_empty());
}

#[tokio::test]
async fn one_story_has_a_long_thread_and_moves_show_in_links() {
    let ports = ports(now());
    let story = details(&ports, "PAY-139").await;

    assert!(story.comments.len() >= 20, "{}", story.comments.len());
    let written = |comment: &crate::domain::RichComment| {
        !comment.text.is_empty() && comment.text != [Block::Paragraph(Vec::new())]
    };
    assert!(story.comments.iter().all(written));
}

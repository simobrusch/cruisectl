//! Jira keeps sub-tasks in the same lists as stories.

use crossterm::event::KeyCode;
use cruisectl::domain::{Snapshot, Story};

use super::detail_support::{list, story};
use super::lists::{open, story_key};
use super::support::*;

/// PAY-151 is mine and an agent works on it, so every list shows it.
fn with_a_sub_task() -> Snapshot {
    let data = snapshot();
    let mark = |story: Story| {
        let is_it = story.key == story_key("PAY-151");
        let sub_task_of = is_it.then(|| story_key("PAY-1"));
        Story {
            sub_task_of,
            ..story
        }
    };
    let stories = data.stories.into_iter().map(mark).collect();
    Snapshot { stories, ..data }
}

#[test]
fn a_sub_task_does_not_look_like_a_story() {
    for command in [":work", ":board", ":backlog", ":agents"] {
        let mut ui = open(command, with_a_sub_task());
        if command == ":board" {
            // It's in the second column, and a narrow window shows one.
            ui.keys("l");
        }

        assert!(ui.shows("↳ Add rate limit"), "{command}\n{}", ui.text());
        assert_eq!(ui.text().matches('↳').count(), 1, "{command}");
    }
}

#[test]
fn a_sub_task_names_its_story_when_it_is_open() {
    let mut ui = list(with_a_sub_task(), &[story(151)]);
    ui.key(KeyCode::Enter);

    let title = "Sub-task of PAY-1: Add rate limit";
    assert!(ui.shows(title), "{}", ui.text());
}

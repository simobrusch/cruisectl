//! Totals of estimates.

use cruisectl::domain::{Snapshot, Story};
use insta::assert_snapshot;

use super::lists::*;
use super::support::*;

/// Three stories without an estimate, one of them in the backlog.
fn partly_estimated() -> Snapshot {
    let data = snapshot();
    let stories = data.stories.into_iter().map(|story| {
        let is_open = ["PAY-157", "PAY-158", "PAY-160"].contains(&story.key.0.as_str());
        Story {
            points: story.points.filter(|_| !is_open),
            ..story
        }
    });
    Snapshot {
        stories: stories.collect(),
        ..data
    }
}

/// As on a board between two sprints.
fn without_sprints() -> Snapshot {
    let data = partly_estimated();
    let stories = data.stories.into_iter().map(|story| Story {
        sprint: None,
        ..story
    });
    Snapshot {
        sprints: Vec::new(),
        stories: stories.collect(),
        ..data
    }
}

#[test]
fn a_total_counts_the_stories_without_an_estimate() {
    let ui = open(":backlog", partly_estimated());

    assert_shows(
        &ui,
        &["Sprint 42  active, 10 stories, 24 points, 2 without an estimate"],
    );
}

#[test]
fn the_backlog_adds_up_without_sprints() {
    let mut ui = open(":backlog", without_sprints());

    let total = "Backlog  14 stories, 37 points, 3 without an estimate";
    assert_shows(&ui, &[total, "PAY-155"]);
    ui.keys("b");
    assert_shows(&ui, &["No active sprint. Start one with :sprint start."]);
}

#[test]
fn without_any_estimate_there_are_no_points() {
    let data = snapshot();
    let stories = data.stories.into_iter().map(|story| Story {
        points: None,
        ..story
    });
    let ui = open(
        ":backlog",
        Snapshot {
            stories: stories.collect(),
            ..data
        },
    );

    let total = "Sprint 42  active, 10 stories, 0 points, 10 without an estimate";
    assert_shows(&ui, &[total]);
}

/// The story has the estimate, as in Jira.
#[test]
fn sub_tasks_are_no_stories_of_their_own() {
    let data = partly_estimated();
    // One of them with points, and one without.
    let stories = data.stories.into_iter().map(|story| {
        let is_sub_task = ["PAY-142", "PAY-157"].contains(&story.key.0.as_str());
        Story {
            sub_task_of: is_sub_task.then(|| story_key("PAY-1")),
            ..story
        }
    });
    let data = Snapshot {
        stories: stories.collect(),
        ..data
    };

    let ui = open(":backlog", data);

    let total = "Sprint 42  active, 8 stories, 19 points, 1 without an estimate";
    assert_shows(&ui, &[total, "PAY-142", "PAY-157"]);
}

#[test]
fn how_totals_look() {
    for size in [(80, 24), (160, 45)] {
        let mut ui = open(":backlog", partly_estimated());
        ui.size = size;
        assert_snapshot!(format!("totals_{}x{}", size.0, size.1), ui.text());
    }
}

/// GitHub and the agents are not connected, which is no error here.
#[test]
fn my_work_is_quiet_about_what_is_not_connected() {
    let github = "No connection to GitHub yet.";
    let agents = "No connection to any agent yet.";
    let data = Snapshot {
        demo: false,
        prs: Vec::new(),
        runs: Vec::new(),
        sessions: Vec::new(),
        problems: vec![github.into(), agents.into()],
        ..snapshot()
    };

    let ui = open(":work", data.clone());
    assert_shows(&ui, &["PAY-155", "No agent is working."]);
    assert!(!ui.shows("No connection"), "{}", ui.text());

    // Real problems are still there.
    let mut data = data;
    data.problems.push("The disk is full.".into());
    assert_eq!(open(":work", data.clone()).bottom(), " The disk is full.");
    assert_shows(&open(":pipelines", data), &[github]);
}

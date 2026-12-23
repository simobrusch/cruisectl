//! Where a service that is not connected is worth a line.

use cruisectl::domain::{ItemRef, Snapshot};

use super::detail_support::*;
use super::lists::*;
use super::support::*;

const GITHUB: &str = "No connection to GitHub yet.";
const AGENTS: &str = "No connection to any agent yet.";

fn only_jira() -> Snapshot {
    Snapshot {
        demo: false,
        problems: vec![GITHUB.into(), AGENTS.into()],
        ..snapshot()
    }
}

#[test]
fn github_is_only_missed_where_its_data_would_be() {
    for (command, is_said) in [
        (":work", false),
        (":board", false),
        (":backlog", false),
        (":log", false),
        (":pipelines", true),
    ] {
        let ui = open(command, only_jira());
        assert_eq!(ui.shows(GITHUB), is_said, "{command}\n{}", ui.text());
    }
    let mut ui = detail(only_jira(), story(142));
    for (tab, is_said) in [
        ("1", false),
        ("2", false),
        ("3", false),
        ("4", true),
        ("5", true),
        ("6", true),
    ] {
        ui.keys(tab);
        assert_eq!(ui.shows(GITHUB), is_said, "{tab}\n{}", ui.text());
    }
    // One without a story.
    let data = Snapshot {
        stories: Vec::new(),
        ..only_jira()
    };
    let pr = ItemRef::Pr(data.prs[0].id.clone());
    let mut ui = detail(data, pr);
    ui.keys("1");
    assert!(ui.shows(GITHUB), "{}", ui.text());
}

/// They only add to the stories there.
#[test]
fn agents_are_not_missed_on_the_screens_of_jira() {
    for command in [":work", ":board", ":backlog"] {
        let ui = open(command, only_jira());
        assert_eq!(ui.bottom().trim(), "", "{command}");
    }
    assert_shows(&open(":log", only_jira()), &[AGENTS]);
}

#[test]
fn real_problems_are_still_there() {
    let mut data = only_jira();
    data.problems.push("The disk is full.".into());
    for command in [":work", ":board", ":backlog"] {
        assert_eq!(open(command, data.clone()).bottom(), " The disk is full.");
    }
}

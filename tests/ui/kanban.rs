//! Boards without sprints, such as Kanban boards.

use cruisectl::domain::{BoardKind, Snapshot, Story};
use insta::assert_snapshot;

use super::detail_support::*;
use super::lists::*;
use super::support::*;

const KINDS: [BoardKind; 2] = [BoardKind::Columns, BoardKind::ColumnsAndBacklog];
const NOTE: &str = "The stories of the backlog are in these columns too.";

fn kanban(board: BoardKind) -> Snapshot {
    let data = snapshot();
    let stories = data.stories.into_iter().map(|story| Story {
        sprint: None,
        ..story
    });
    Snapshot {
        board,
        sprints: Vec::new(),
        stories: stories.collect(),
        ..data
    }
}

#[test]
fn the_board_shows_all_stories_in_its_columns() {
    for kind in KINDS {
        let mut ui = open(":board", kanban(kind));
        ui.size = (160, 45);

        // Two of these are in no sprint of the demo.
        assert_shows(&ui, &["PAY-155", "PAY-160", "PAY-161", "In Progress"]);
        assert_eq!(ui.shows(NOTE), kind == BoardKind::ColumnsAndBacklog);
        let moved = ui.keys("L");
        assert_eq!(moved.len(), 1, "a card can move: {}", ui.text());
    }
}

/// A board can be empty, and that is no reason to look for a sprint.
#[test]
fn an_empty_board_still_has_its_columns() {
    for kind in KINDS {
        let data = Snapshot {
            stories: Vec::new(),
            ..kanban(kind)
        };
        assert_shows(&open(":board", data), &["To Do 0", "In Progress 0"]);
    }
}

#[test]
fn nothing_speaks_of_sprints() {
    for kind in KINDS {
        let empty = Snapshot {
            board: kind,
            ..without_data(snapshot())
        };
        for data in [kanban(kind), empty] {
            for command in [":work", ":board", ":backlog"] {
                let mut ui = open(command, data.clone());
                assert!(!says_sprint(&ui), "{command}\n{}", ui.text());
                ui.keys("?");
                for _ in 0..60 {
                    assert!(!says_sprint(&ui), "{command}\n{}", ui.text());
                    ui.keys("j");
                }
            }
        }
        let ui = detail(kanban(kind), story(142));
        assert!(!says_sprint(&ui), "{}", ui.text());
    }
}

/// Whether there is a word about sprints besides our own name.
fn says_sprint(ui: &Ui) -> bool {
    let text = ui.text().to_lowercase().replace("cruisectl", "");
    text.contains("sprint")
}

#[test]
fn the_sprint_key_says_that_there_are_none() {
    for kind in KINDS {
        let mut ui = open(":backlog", kanban(kind));

        assert_eq!(ui.keys("b"), []);

        assert_eq!(ui.bottom(), " This board has no sprints.");
    }
}

#[test]
fn the_list_does_not_call_everything_a_backlog() {
    for (kind, name) in [
        (BoardKind::Columns, "All stories  14 stories"),
        (
            BoardKind::ColumnsAndBacklog,
            "Board and backlog  14 stories",
        ),
    ] {
        let ui = open(":backlog", kanban(kind));
        assert_shows(&ui, &[name, "PAY-155"]);
        assert!(!ui.shows("Select several"), "{}", ui.text());
    }
}

#[test]
fn a_board_with_sprints_still_asks_for_one() {
    let data = kanban(BoardKind::Sprints);
    let text = "No active sprint. Start one with :sprint start, or open :backlog.";
    assert_shows(&open(":board", data.clone()), &[text]);
    assert_shows(&open(":backlog", data), &["No active sprint"]);
}

#[test]
fn how_boards_without_sprints_look() {
    for (name, command, kind) in [
        ("kanban_board", ":board", BoardKind::Columns),
        (
            "kanban_board_with_backlog",
            ":board",
            BoardKind::ColumnsAndBacklog,
        ),
        ("kanban_list", ":backlog", BoardKind::Columns),
    ] {
        for size in [(80, 24), (160, 45)] {
            let mut ui = open(command, kanban(kind));
            ui.size = size;
            assert_snapshot!(format!("{name}_{}x{}", size.0, size.1), ui.text());
        }
    }
}

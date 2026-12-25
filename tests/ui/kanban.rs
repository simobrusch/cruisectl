//! Boards without sprints, such as Kanban boards.

use cruisectl::domain::{Action, BoardKind, Column, Denied, Limits, ON_BOARD, Right, Snapshot};
use cruisectl::domain::{Story, StoryAnswer, StoryKey, Unsaved, UnsavedStage};
use cruisectl::protocol::{ActionOutcome, ToUi};
use insta::assert_snapshot;
use ratatui::style::Color;

use super::backlog::set_sprint;
use super::detail_support::*;
use super::lists::*;
use super::new_story_support::{answer, asked, kept as is_kept, page, unsaved};
use super::support::*;

const KINDS: [BoardKind; 4] = [
    BoardKind::Columns,
    BoardKind::ColumnsAndBacklog,
    BoardKind::BacklogColumn,
    BoardKind::Unclear,
];
const NOTE: &str = "Stories of a backlog may be in these columns too.";

/// The stories without a sprint, PAY-160 and PAY-161, are in the backlog.
pub fn kanban(board: BoardKind) -> Snapshot {
    let mut data = snapshot();
    let is_column = board == BoardKind::BacklogColumn;
    if is_column {
        let backlog = Column {
            name: "Backlog".into(),
            statuses: vec![status("Backlog").id],
            limits: Limits::default(),
        };
        data.columns.insert(0, backlog);
    }
    for story in &mut data.stories {
        let is_in_backlog = story.sprint.is_none();
        if is_column && is_in_backlog {
            story.status = status("Backlog");
        }
        let is_apart = board == BoardKind::ColumnsAndBacklog;
        story.sprint = (is_apart && !is_in_backlog).then_some(ON_BOARD);
    }
    Snapshot {
        board,
        sprints: Vec::new(),
        ..data
    }
}

/// The board with limits for its columns, by their names.
fn with_limits(mut data: Snapshot, limits: &[(&str, Limits)]) -> Snapshot {
    for (name, limits) in limits {
        let mut columns = data.columns.iter_mut();
        let column = columns.find(|column| column.name == *name);
        column.expect("a column").limits = *limits;
    }
    data
}

fn most(count: u32) -> Limits {
    Limits {
        most: Some(count),
        ..Limits::default()
    }
}

fn least(count: u32) -> Limits {
    Limits {
        least: Some(count),
        ..Limits::default()
    }
}

fn one_draft() -> Vec<Unsaved> {
    unsaved(&[(7, None, UnsavedStage::Writing)]).unsaved
}

fn moved(id: u64, text: &str) -> ToUi {
    outcome(id, ActionOutcome::Done(text.into()))
}

/// Three stories are in progress, three in review and one is done.
fn limited() -> Snapshot {
    let limits = [
        ("In Progress", most(2)),
        ("In Review", most(3)),
        ("Done", least(2)),
    ];
    with_limits(kanban(BoardKind::ColumnsAndBacklog), &limits)
}

#[test]
fn the_board_shows_its_stories_in_their_columns() {
    for kind in KINDS {
        let mut ui = open(":board", kanban(kind));
        ui.size = (160, 45);

        assert_shows(&ui, &["PAY-155", "PAY-142", "In Progress"]);
        let has_backlog = matches!(
            kind,
            BoardKind::ColumnsAndBacklog | BoardKind::BacklogColumn
        );
        for story in ["PAY-160", "PAY-161"] {
            assert_eq!(ui.shows(story), !has_backlog, "{kind:?}\n{}", ui.text());
        }
        assert!(!ui.shows("Backlog 2"), "{}", ui.text());
        assert_eq!(ui.shows(NOTE), kind == BoardKind::Unclear);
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
fn the_sprint_key_says_why_it_does_nothing() {
    let unclear = " Jira didn't say yet whether this board has a backlog. Try again later.";
    for (kind, why) in [
        (
            BoardKind::Columns,
            " This board has no sprints and no backlog.",
        ),
        (BoardKind::Unclear, unclear),
    ] {
        let mut ui = open(":backlog", kanban(kind));

        assert_eq!(ui.keys("b"), []);

        assert_eq!(ui.bottom(), why);
    }
}

#[test]
fn the_help_has_the_backlog_key_only_where_it_does_something() {
    for kind in KINDS {
        // There is no hint for this key, so only the help can name it.
        let mut ui = open(":board", kanban(kind));
        // The whole help fits.
        ui.size = (160, 200);
        ui.keys("?");
        let is_there = ui.shows("Board or backlog");
        assert_eq!(is_there, kind.has_backlog(), "{kind:?}\n{}", ui.text());
    }
}

#[test]
fn sprint_commands_say_that_there_are_none() {
    for kind in KINDS {
        let none = " This board has no sprints.";
        for command in [
            ":sprint",
            ":sprint create",
            ":sprint start",
            ":sprint close",
        ] {
            let mut ui = open(":board", kanban(kind));

            assert_eq!(ui.command(command), []);

            assert_eq!(ui.bottom(), none, "{command}");
        }
        let mut ui = open(":board", kanban(kind));
        assert_eq!(ui.keys("B"), []);
        assert_eq!(ui.bottom(), none);
    }
    let mut ui = open(":board", snapshot());
    ui.command(":sprint start");
    assert!(!ui.shows("no sprints"), "{}", ui.text());
}

#[test]
fn the_list_does_not_call_everything_a_backlog() {
    for (kind, name) in [
        (BoardKind::Columns, "All stories  14 stories"),
        (BoardKind::Unclear, "Board and backlog  14 stories"),
    ] {
        let mut ui = open(":backlog", kanban(kind));
        assert_shows(&ui, &[name, "PAY-155"]);
        assert!(!ui.shows("Select several"), "{}", ui.text());
        ui.size = (160, 45);
        assert_eq!(ui.shows(" Backlog "), kind == BoardKind::Unclear);
    }
}

#[test]
fn a_backlog_stands_below_its_board() {
    for kind in [BoardKind::ColumnsAndBacklog, BoardKind::BacklogColumn] {
        let mut ui = open(":backlog", kanban(kind));
        ui.size = (160, 45);

        let text = ui.text();
        let at = |part: &str| text.find(part).unwrap_or_else(|| panic!("{part}\n{text}"));
        let board = at(" Board  12 stories");
        let backlog = at(" Backlog  2 stories");
        assert!(board < at("PAY-142") && at("PAY-142") < backlog);
        assert!(backlog < at("PAY-160") && backlog < at("PAY-161"));
        assert!(!text.contains("Other"), "{text}");
    }
}

#[test]
fn b_puts_stories_on_the_board_and_back() {
    let mut ui = open(":backlog", kanban(BoardKind::ColumnsAndBacklog));
    ui.size = (100, 40);

    go_to(&mut ui, "PAY-160");
    assert_shows(&ui, &["b Board or backlog"]);
    let there = set_sprint(1, &["PAY-160"], Some(ON_BOARD));
    assert_eq!(ui.keys("b"), [there]);

    go_to(&mut ui, "PAY-142");
    assert_eq!(ui.keys("b"), [set_sprint(2, &["PAY-142"], None)]);
}

#[test]
fn a_click_on_the_hint_does_the_same() {
    for kind in [BoardKind::ColumnsAndBacklog, BoardKind::BacklogColumn] {
        let mut ui = open(":backlog", kanban(kind));
        let by_key = open(":backlog", kanban(kind)).keys("b");
        assert_eq!(by_key.len(), 1);

        assert_eq!(ui.click("Board or backlog"), by_key, "{kind:?}");
    }
}

#[test]
fn several_stories_go_together_if_no_status_is_behind_it() {
    let mut ui = open(":backlog", kanban(BoardKind::ColumnsAndBacklog));
    ui.size = (100, 40);
    for key in ["PAY-161", "PAY-160"] {
        go_to(&mut ui, key);
        ui.keys("v");
    }

    let sent = set_sprint(1, &["PAY-160", "PAY-161"], Some(ON_BOARD));
    assert_eq!(ui.keys("b"), [sent]);
}

#[test]
fn a_status_leads_out_of_a_backlog_column_and_back() {
    let mut ui = open(":backlog", kanban(BoardKind::BacklogColumn));
    ui.size = (100, 40);
    let move_to = |id, name: &str, to: &str| {
        let action = Action::move_story(StoryKey(name.into()), status(to).id);
        act(id, action, false)
    };

    go_to(&mut ui, "PAY-160");
    assert_shows(&ui, &["b Board or backlog"]);
    assert_eq!(ui.keys("b"), [move_to(1, "PAY-160", "To Do")]);
    go_to(&mut ui, "PAY-142");
    assert_eq!(ui.keys("b"), [move_to(2, "PAY-142", "Backlog")]);
}

/// Each of them may need an answer to a question of Jira.
#[test]
fn stories_are_not_selected_where_they_move_one_by_one() {
    for kind in KINDS {
        let mut ui = open(":backlog", kanban(kind));
        let takes_several = kind == BoardKind::ColumnsAndBacklog;

        ui.keys("v");

        assert_eq!(ui.shows("1 selected"), takes_several, "{kind:?}");
        if !takes_several {
            assert_eq!(ui.bottom(), " On this board, stories go one at a time.");
        }
    }
}

#[test]
fn a_missing_right_is_named_before_jira_refuses() {
    for (kind, right, what) in [
        (BoardKind::ColumnsAndBacklog, Right::Plan, "plan"),
        (BoardKind::BacklogColumn, Right::Move, "move"),
    ] {
        let denied = vec![Denied {
            project: "PAY".into(),
            right,
        }];
        let mut ui = open(
            ":backlog",
            Snapshot {
                denied,
                ..kanban(kind)
            },
        );

        assert_eq!(ui.keys("b"), []);

        assert_shows(&ui, &[&format!("Your Jira account may not {what} stories")]);
    }
}

#[test]
fn ranks_stay_within_the_board_and_the_backlog() {
    for kind in [BoardKind::ColumnsAndBacklog, BoardKind::BacklogColumn] {
        let mut ui = open(":backlog", kanban(kind));
        ui.size = (100, 40);

        go_to(&mut ui, "PAY-160");
        assert_eq!(ui.keys("K"), [], "{kind:?}");
        assert_eq!(ui.bottom(), " Already first.");
        assert_eq!(ui.keys("J").len(), 1, "{kind:?}");
        go_to(&mut ui, "PAY-161");
        assert_eq!(ui.keys("J"), [], "{kind:?}");
    }
}

#[test]
fn a_story_says_whether_it_is_on_the_board() {
    for kind in KINDS {
        let has_backlog = matches!(
            kind,
            BoardKind::ColumnsAndBacklog | BoardKind::BacklogColumn
        );
        for (number, place) in [(142, "On the board"), (160, "In the backlog")] {
            let mut ui = detail(kanban(kind), story(number));
            ui.keys("1");
            assert_eq!(ui.shows(place), has_backlog, "{kind:?}\n{}", ui.text());
        }
    }
}

#[test]
fn a_column_shows_its_limit() {
    for size in [(80, 24), (160, 45)] {
        let mut ui = open(":board", limited());
        ui.size = size;
        let text = ui.text();
        for head in ["! 3/2", "3/3", "! 1 (min 2)"] {
            assert!(text.contains(head), "{head}\n{text}");
        }
        assert!(!text.contains("! 3/3"), "{text}");
    }
}

#[test]
fn only_a_column_beyond_its_limits_stands_out() {
    for size in [(80, 24), (160, 45)] {
        let mut ui = open(":board", limited());
        ui.size = size;
        let color_of = |text: &str| {
            let buffer = ui.buffer();
            let (x, y) = place_of(&ui, text);
            buffer[(x, y)].fg
        };
        assert_eq!(color_of("! 3/2"), Color::Magenta);
        assert_eq!(color_of("! 1 (min 2)"), Color::Magenta);
        assert_ne!(color_of("3/3"), Color::Magenta);
    }
}

/// Where the text begins.
fn place_of(ui: &Ui, text: &str) -> (u16, u16) {
    let found = ui.lines().into_iter().enumerate().find_map(|(y, line)| {
        let at = line.find(text)?;
        Some((line[..at].chars().count(), y))
    });
    let (x, y) = found.unwrap_or_else(|| panic!("{text}\n{}", ui.text()));
    let cell = |at: usize| u16::try_from(at).expect("a cell");
    (cell(x), cell(y))
}

/// Jira does the same: a limit is for people, not for the program.
#[test]
fn a_limit_blocks_no_move() {
    let data = with_limits(kanban(BoardKind::Columns), &[("In Progress", most(1))]);
    let mut ui = open(":board", data);

    assert_eq!(ui.keys("L").len(), 1);
}

#[test]
fn a_filter_does_not_hide_that_a_column_is_over_its_limit() {
    let mut ui = open(":board", limited());
    ui.size = (160, 45);

    ui.keys("/webhooks");

    assert_shows(&ui, &["! 1 of 3/2"]);
}

/// Drafts are only on this computer, so Jira counts without them.
#[test]
fn a_limit_counts_what_jira_counts() {
    let mut data = with_limits(kanban(BoardKind::Columns), &[("To Do", most(7))]);
    let in_to_do = |data: &Snapshot| {
        let stories = data.stories.iter();
        stories.filter(|x| x.status == status("To Do")).count()
    };
    assert_eq!(in_to_do(&data), 7);
    data.unsaved = one_draft();
    let mut ui = open(":board", data.clone());
    ui.size = (160, 45);
    assert_shows(&ui, &["7/7"]);
    assert!(!ui.shows("! 7/7"), "{}", ui.text());

    let parent = StoryKey("PAY-155".into());
    let mut to_do = data.stories.iter_mut();
    let child = to_do.find(|x| x.key == StoryKey("PAY-157".into()));
    child.expect("a story").sub_task_of = Some(parent);
    let limits = Limits {
        skips_sub_tasks: true,
        ..most(5)
    };
    let mut ui = open(":board", with_limits(data, &[("To Do", limits)]));
    ui.size = (160, 45);
    assert_shows(&ui, &["! 6/5"]);
}

/// A board with sprints can have limits as well.
#[test]
fn limits_are_for_the_active_sprint() {
    let data = with_limits(snapshot(), &[("To Do", most(3))]);
    let mut ui = open(":board", data);
    ui.size = (160, 45);
    assert_shows(&ui, &["3/3"]);
    assert!(!ui.shows("! 3/3"), "{}", ui.text());
}

#[test]
fn a_draft_waits_in_the_backlog() {
    for kind in [BoardKind::ColumnsAndBacklog, BoardKind::BacklogColumn] {
        let mut data = kanban(kind);
        data.unsaved = one_draft();

        let mut ui = open(":backlog", data.clone());
        ui.size = (160, 45);
        let text = ui.text();
        let backlog = text.find(" Backlog  3 stories").expect("the backlog");
        assert!(backlog < text.find("not saved").expect("the draft"));
        assert!(!open(":board", data).shows("not saved"));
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
    use BoardKind::{BacklogColumn, Columns, ColumnsAndBacklog, Unclear};
    for (name, command, data) in [
        ("kanban_board", ":board", kanban(Columns)),
        ("kanban_board_unclear", ":board", kanban(Unclear)),
        ("kanban_board_with_limits", ":board", limited()),
        ("kanban_list", ":backlog", kanban(Columns)),
        ("kanban_backlog", ":backlog", kanban(ColumnsAndBacklog)),
        ("kanban_backlog_column", ":backlog", kanban(BacklogColumn)),
    ] {
        for size in [(80, 24), (160, 45)] {
            let mut ui = open(command, data.clone());
            ui.size = size;
            assert_snapshot!(format!("{name}_{}x{}", size.0, size.1), ui.text());
        }
    }
}

/// The story leaves the backlog with the next data, and the cursor stays on it.
#[test]
fn how_a_story_gets_to_the_board_and_back() {
    let mut ui = open(":backlog", kanban(BoardKind::ColumnsAndBacklog));
    go_to(&mut ui, "PAY-160");
    assert_snapshot!("kanban_to_the_board_1_before_80x24", ui.text());
    ui.keys("b");
    let mut data = kanban(BoardKind::ColumnsAndBacklog);
    let mut stories = data.stories.iter_mut();
    let story: &mut Story = stories
        .find(|x| x.key == StoryKey("PAY-160".into()))
        .expect("a story");
    (story.sprint, story.rank) = (Some(ON_BOARD), 99);
    receive(&mut ui, data);
    ui.app.on_message(moved(1, "Moved PAY-160 to the board."));
    assert_snapshot!("kanban_to_the_board_2_after_80x24", ui.text());

    assert_eq!(ui.keys("b"), [set_sprint(2, &["PAY-160"], None)]);
    receive(&mut ui, kanban(BoardKind::ColumnsAndBacklog));
    ui.app.on_message(moved(2, "Moved PAY-160 to the backlog."));
    assert_snapshot!("kanban_to_the_board_3_back_80x24", ui.text());
}

#[test]
fn how_a_sprint_command_is_answered() {
    let mut ui = open(":board", kanban(BoardKind::BacklogColumn));
    ui.command(":sprint start");
    assert_snapshot!("kanban_sprint_command_80x24", ui.text());
}

/// More cards than there are would be odd.
#[test]
fn a_filter_finds_only_what_the_limit_counts() {
    let mut data = kanban(BoardKind::Columns);
    let parent = StoryKey("PAY-155".into());
    let to_do = data.stories.iter_mut();
    let to_do = to_do.filter(|x| x.status == status("To Do") && x.key != parent);
    for child in to_do.take(3) {
        child.sub_task_of = Some(parent.clone());
    }
    data.unsaved = one_draft();
    let limits = Limits {
        skips_sub_tasks: true,
        ..most(5)
    };
    let mut ui = open(":board", with_limits(data, &[("To Do", limits)]));
    ui.size = (160, 45);

    ui.keys("/PAY-1");

    assert_shows(&ui, &["4 of 4/5"]);
}

#[test]
fn a_finished_story_stays_on_the_board() {
    let mut ui = open(":backlog", kanban(BoardKind::ColumnsAndBacklog));
    ui.size = (160, 45);
    // It is in the last column.
    go_to(&mut ui, "PAY-130");
    assert!(!ui.shows("b Board or backlog"), "{}", ui.text());
    assert_eq!(ui.keys("b"), []);
    assert_eq!(ui.bottom(), " Finished stories stay on the board.");

    // Jira still takes the others, and says why this one stays.
    ui.keys("v");
    go_to(&mut ui, "PAY-142");
    ui.keys("v");
    let sent = set_sprint(1, &["PAY-142", "PAY-130"], None);
    assert_eq!(ui.keys("b"), [sent]);
}

#[test]
fn a_backlog_column_needs_a_board_beside_it() {
    let mut data = kanban(BoardKind::BacklogColumn);
    data.columns.truncate(1);
    let mut ui = open(":backlog", data);
    go_to(&mut ui, "PAY-160");

    assert_eq!(ui.keys("b"), []);

    let text = " This board has no column for that. Look at its settings in Jira.";
    assert_eq!(ui.bottom(), text);
}

#[test]
fn the_help_calls_a_list_without_a_backlog_a_list() {
    for kind in KINDS {
        let mut ui = open(":board", kanban(kind));
        ui.size = (160, 200);
        ui.keys("?");
        let is_list = kind == BoardKind::Columns;
        assert_eq!(ui.shows("Open the list of stories"), is_list, "{kind:?}");
    }
}

/// There is no sprint where it could be.
#[test]
fn a_kept_draft_is_only_in_the_backlog() {
    let kept = " Kept as a draft. It's in :backlog.";
    let new_form = || {
        let mut ui = open(":backlog", kanban(BoardKind::ColumnsAndBacklog));
        let (ask, _) = asked(&ui.keys("w"));
        answer(&mut ui, ask, StoryAnswer::Page(Box::new(page())));
        ui.keys("Pay by card");
        ui
    };
    let mut ui = new_form();
    let (ask, _) = asked(&ui.key(ESC));
    let mut data = kanban(BoardKind::ColumnsAndBacklog);
    data.unsaved = unsaved(&[(7, None, UnsavedStage::Writing)]).unsaved;
    ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    is_kept(&mut ui, ask);
    assert_eq!(ui.bottom(), kept);

    // Jira asks something after the form was closed.
    let mut ui = new_form();
    for _ in 0..3 {
        ui.key(TAB);
    }
    ui.key(ENTER);
    ui.keys("1");
    let (ask, _) = asked(&ui.ctrl('s'));
    ui.key(ESC);
    let problems = vec!["Still empty: Why.".to_string()];
    answer(&mut ui, ask, StoryAnswer::NeedsAgreement(problems));
    assert_eq!(ui.bottom(), kept);
}

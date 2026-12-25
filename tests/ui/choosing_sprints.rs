//! Moving stories into any sprint of the board, without a mouse.

use crossterm::event::KeyCode;
use cruisectl::domain::{BoardKind, Denied, Right, Snapshot, Sprint, UnsavedStage};
use insta::assert_snapshot;

use super::backlog::{backlog, set_sprint};
use super::dragging::{carry, tall};
use super::kanban::kanban;
use super::lists::*;
use super::new_story_support::unsaved;
use super::split_support::UP;
use super::support::*;

const GONE: &str = "This has changed, so nothing was done.";

/// The list of sprints for the story.
fn choosing(ui: &mut Ui, story: &str) {
    go_to(ui, story);
    assert_eq!(ui.keys("M"), [], "it only asks where to");
    assert_shows(ui, &["Move ", " to", "Esc Close"]);
}

fn sprint(id: u64) -> Sprint {
    let mut sprint = snapshot().sprints.remove(1);
    sprint.id = id;
    sprint.name = format!("Sprint {id}");
    sprint
}

#[test]
fn a_story_goes_into_a_sprint_that_is_not_active() {
    let mut ui = backlog();
    choosing(&mut ui, "PAY-155");
    assert_shows(&ui, &["Move PAY-155 to", "1  Sprint 43", "2  Backlog"]);
    assert_eq!(ui.keys("1"), [set_sprint(1, &["PAY-155"], Some(43))]);
    assert!(!ui.shows("Move PAY-155 to"), "{}", ui.text());

    choosing(&mut ui, "PAY-160");
    assert_shows(&ui, &["1  Sprint 42", "2  Sprint 43"]);
    // It is in the backlog already.
    assert_shows(&ui, &["1-2 Choose"]);
    ui.key(KeyCode::Down);
    ui.key(KeyCode::Down);
    assert_eq!(ui.key(ENTER), [set_sprint(2, &["PAY-160"], Some(43))]);
}

#[test]
fn it_sends_what_a_drop_on_the_sprint_sends() {
    for (story, onto, key) in [
        ("PAY-155", "Sprint 43  2", "1"),
        ("PAY-155", "Backlog  2", "2"),
        ("PAY-163", "Sprint 42  act", "1"),
    ] {
        let mut dragged = tall();
        let to = carry(&mut dragged, story, onto);
        let mut chosen = tall();
        choosing(&mut chosen, story);
        let sent = chosen.keys(key);
        assert_eq!(sent.len(), 1, "{story}");
        assert_eq!(sent, dragged.mouse(UP, to), "{story}");
    }
}

#[test]
fn it_works_without_an_active_sprint() {
    let mut data = snapshot();
    data.sprints.remove(0);
    data.stories.retain(|story| story.sprint != Some(42));
    let mut ui = open(":backlog", data);
    choosing(&mut ui, "PAY-160");
    assert_eq!(ui.keys("1"), [set_sprint(1, &["PAY-160"], Some(43))]);
}

#[test]
fn selected_stories_go_together() {
    let mut ui = tall();
    for story in ["PAY-155", "PAY-160"] {
        go_to(&mut ui, story);
        ui.keys("v");
    }
    // The cursor is on another one.
    choosing(&mut ui, "PAY-158");
    // One of them is in each of these two.
    assert_shows(
        &ui,
        &[
            "Move 2 selected stories to",
            "Sprint 42",
            "Sprint 43",
            "3  Backlog",
        ],
    );
    let keys = ["PAY-155", "PAY-160"];
    assert_eq!(ui.keys("2"), [set_sprint(1, &keys, Some(43))]);
    assert_shows(&ui, &["2 selected"]);

    let mut data = snapshot();
    data.pending = keys.map(story_key).to_vec();
    receive(&mut ui, data);
    assert!(!ui.shows("selected"), "on their way: {}", ui.text());
}

#[test]
fn esc_moves_nothing() {
    let mut ui = backlog();
    choosing(&mut ui, "PAY-155");
    assert_eq!(ui.key(ESC), []);
    assert!(!ui.shows("Move PAY-155 to"), "{}", ui.text());
}

/// The text of an entry, without its number.
fn entry(ui: &Ui, number: usize) -> String {
    let number = format!("│  {number}  ");
    let lines = ui.lines();
    let line = lines.iter().find_map(|line| line.split_once(&number));
    let (_, text) = line.unwrap_or_else(|| panic!("no {number} in\n{}", ui.text()));
    text.trim_end_matches('│').trim().to_string()
}

/// The backlog with these sprints behind the active one, from ID 43 on.
fn with_sprints(names: &[&str]) -> Snapshot {
    let mut data = snapshot();
    data.sprints.truncate(1);
    data.sprints
        .extend((43..).zip(names).map(|(id, name)| Sprint {
            name: (*name).into(),
            ..sprint(id)
        }));
    data
}

#[test]
fn each_entry_says_what_the_backlog_says_about_the_list() {
    let mut ui = backlog();
    choosing(&mut ui, "PAY-160");
    assert_eq!(entry(&ui, 1), "Sprint 42  active, 10 stories, 31 points");
    assert_eq!(entry(&ui, 2), "Sprint 43  2 stories, 5 points");
}

/// From the backlog into one of them no question follows.
#[test]
fn sprints_with_the_same_name_can_be_told_apart() {
    let long = "The sprint with a name that is far too long for the list";
    let ends = [format!("{long}, part 1"), format!("{long}, part 2")];
    for names in [
        ["Same", "Same"],
        // These only look the same.
        ["Same", " Same\u{200b} "],
        ["Same sprint", "Same\u{a0}sprint"],
        [&ends[0], &ends[1]],
    ] {
        // Nothing is in them, so they agree in everything else too.
        let mut data = with_sprints(&names);
        data.stories.retain(|story| story.sprint != Some(43));
        let mut ui = open(":backlog", data);
        ui.size = (120, 40);
        for id in ["  ID 43, 0 stories", "  ID 44, 0 stories"] {
            assert_shows(&ui, &[id]);
        }
        choosing(&mut ui, "PAY-160");
        for (number, id) in [(2, "  ID 43, "), (3, "  ID 44, ")] {
            let text = entry(&ui, number);
            assert!(text.contains(id), "{text}");
        }
        assert_eq!(ui.keys("3"), [set_sprint(1, &["PAY-160"], Some(44))]);
    }
}

#[test]
fn a_sprint_can_be_called_like_the_backlog() {
    let mut ui = open(":backlog", with_sprints(&["Backlog"]));
    choosing(&mut ui, "PAY-155");
    assert!(
        entry(&ui, 1).starts_with("Backlog  ID 43, "),
        "{}",
        ui.text()
    );
    assert!(!entry(&ui, 2).contains("ID"), "{}", ui.text());
}

#[test]
fn a_name_that_only_one_sprint_has_needs_no_id() {
    let mut ui = open(":backlog", with_sprints(&["Same", "same but longer"]));
    choosing(&mut ui, "PAY-160");
    assert!(!ui.shows("ID 4"), "{}", ui.text());
}

/// The chosen name can stand for another sprint by then.
#[test]
fn a_sprint_that_was_renamed_is_not_the_chosen_one() {
    for names in [["Two", "One"], ["Two", "Three"]] {
        let mut ui = open(":backlog", with_sprints(&["One", "Two"]));
        choosing(&mut ui, "PAY-160");
        receive(&mut ui, with_sprints(&names));
        assert_eq!(ui.keys("2"), [], "{names:?}");
        assert_shows(&ui, &[GONE]);
    }
}

/// The numbers beside a name change all the time and mean no other sprint.
#[test]
fn a_new_story_in_the_sprint_does_not_matter() {
    let mut ui = backlog();
    choosing(&mut ui, "PAY-160");
    let mut data = snapshot();
    data.stories.retain(|story| story.key.0 != "PAY-164");
    receive(&mut ui, data);
    assert_eq!(ui.keys("2"), [set_sprint(1, &["PAY-160"], Some(43))]);
}

#[test]
fn the_details_of_a_story_do_not_move_the_selected_ones() {
    let mut ui = backlog();
    go_to(&mut ui, "PAY-160");
    ui.keys("v");
    go_to(&mut ui, "PAY-155");
    ui.key(ENTER);
    assert_shows(&ui, &["Acceptance criteria"]);
    assert_eq!(ui.keys("M"), []);
    assert_shows(&ui, &["Use this in :backlog."]);
    assert!(!ui.shows("Move "), "{}", ui.text());
}

#[test]
fn without_an_engine_it_does_not_ask_first() {
    let mut ui = backlog();
    go_to(&mut ui, "PAY-155");
    ui.app.on_disconnect();
    assert_eq!(ui.keys("M"), []);
    assert_shows(&ui, &["The engine isn't running."]);
    assert!(!ui.shows("Move PAY-155 to"), "{}", ui.text());

    // An engine would not help here.
    ui.command(":board");
    assert_eq!(ui.keys("M"), []);
    assert_shows(&ui, &["Use this in :backlog."]);
}

/// Whoever chooses from an old list may mean something else.
#[test]
fn a_choice_from_before_a_change_does_nothing() {
    let changes: [fn(&mut Snapshot); 4] = [
        |data| data.stories.retain(|story| story.key.0 != "PAY-155"),
        |data| data.stories[0].sprint = Some(43),
        |data| data.stories[0].sprint = None,
        |data| drop(data.sprints.remove(1)),
    ];
    for (index, change) in changes.into_iter().enumerate() {
        let mut data = snapshot();
        assert_eq!(data.stories[0].key.0, "PAY-155");
        let mut ui = backlog();
        choosing(&mut ui, "PAY-155");
        change(&mut data);
        receive(&mut ui, data);
        assert_eq!(ui.keys("1"), [], "{index}");
        assert_shows(&ui, &[GONE]);
    }

    // What has nothing to do with it doesn't matter.
    let mut ui = backlog();
    choosing(&mut ui, "PAY-155");
    let mut data = snapshot();
    data.stories.retain(|story| story.key.0 != "PAY-164");
    receive(&mut ui, data);
    assert_eq!(ui.keys("1"), [set_sprint(1, &["PAY-155"], Some(43))]);
}

#[test]
fn it_says_why_there_is_nothing_to_choose() {
    let denied = Snapshot {
        denied: vec![Denied {
            project: "PAY".into(),
            right: Right::Plan,
        }],
        ..snapshot()
    };
    let mut alone = snapshot();
    alone.sprints.clear();
    alone.stories.retain(|story| story.sprint.is_none());
    let mut empty = snapshot();
    empty.stories.clear();
    let no_sprint = "There is no other sprint. Create one with :sprint create.";
    let use_b = "This board has no sprints. Use b for its backlog.";
    for (data, why) in [
        (denied, "Your Jira account may not plan stories of PAY."),
        (alone, no_sprint),
        (empty, "There is no story here."),
        (kanban(BoardKind::ColumnsAndBacklog), use_b),
        (kanban(BoardKind::BacklogColumn), use_b),
        (kanban(BoardKind::Columns), "This board has no sprints."),
    ] {
        let mut ui = open(":backlog", data);
        ui.size = (200, 30);
        assert!(!ui.shows("Move to a sprint"), "{why}\n{}", ui.text());
        assert_eq!(ui.keys("M"), []);
        assert_shows(&ui, &[why]);
        assert!(!ui.shows("Esc Close"), "{}", ui.text());
    }
}

#[test]
fn a_story_that_is_not_in_jira_stays() {
    let mut ui = open(":backlog", unsaved(&[(1, None, UnsavedStage::Writing)]));
    ui.size = (100, 40);
    go_to(&mut ui, "not saved");
    assert_eq!(ui.keys("M"), []);
    assert_shows(&ui, &["This story isn't in Jira yet."]);
}

#[test]
fn a_sprint_without_a_name_is_not_offered() {
    let mut data = snapshot();
    data.stories[0].sprint = Some(7);
    let mut ui = open(":backlog", data);
    ui.size = (100, 30);
    choosing(&mut ui, "PAY-155");
    assert_shows(&ui, &["1  Sprint 42", "2  Sprint 43", "3  Backlog"]);
    assert_shows(&ui, &["1-3 Choose"]);
}

#[test]
fn names_of_sprints_are_only_text() {
    let mut data = snapshot();
    data.sprints[1].name = "\u{1b}[31mEvil\u{7}".into();
    let mut ui = open(":backlog", data);
    choosing(&mut ui, "PAY-155");
    assert!(!ui.text().contains(['\u{1b}', '\u{7}']), "{}", ui.text());
}

#[test]
fn it_works_with_the_mouse() {
    let mut ui = backlog();
    ui.size = (200, 30);
    go_to(&mut ui, "PAY-155");
    assert_eq!(ui.click("M Move to a sprint"), []);
    assert_eq!(
        ui.click("1  Sprint 43"),
        [set_sprint(1, &["PAY-155"], Some(43))]
    );

    let mut ui = backlog();
    ui.right_click("PAY-157");
    ui.click("Move to a sprint (M)");
    assert_eq!(
        ui.click("1  Sprint 43"),
        [set_sprint(1, &["PAY-157"], Some(43))]
    );
}

#[test]
fn many_sprints_can_be_scrolled() {
    let mut data = snapshot();
    data.sprints.extend((44..80).map(sprint));
    let mut ui = open(":backlog", data);
    choosing(&mut ui, "PAY-155");
    ui.keys("G");
    assert_shows(&ui, &["Sprint 79", " Backlog  "]);
    ui.keys("k");
    assert_eq!(ui.key(ENTER), [set_sprint(1, &["PAY-155"], Some(79))]);
}

#[test]
fn elsewhere_it_says_where_it_works() {
    for screen in [":board", ":work"] {
        let mut ui = open(screen, snapshot());
        assert_eq!(ui.keys("M"), []);
        assert_shows(&ui, &["Use this in :backlog."]);
    }
}

#[test]
fn how_it_looks() {
    let mut ui = backlog();
    choosing(&mut ui, "PAY-155");
    assert_snapshot!("choose_sprint", ui.text());
}

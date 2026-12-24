//! Backlog: ranking stories and planning the sprint.

use cruisectl::domain::{Action, Column, Limits, Snapshot};
use cruisectl::ui::app::Effect;

use super::lists::*;
use super::support::*;

pub fn backlog() -> Ui {
    open(":backlog", snapshot())
}

fn rank(id: u64, key: &str, before: Option<&str>) -> Effect {
    let key = story_key(key);
    let before = before.map(story_key);
    act(id, Action::Rank { key, before }, false)
}

pub fn set_sprint(id: u64, keys: &[&str], sprint: Option<u64>) -> Effect {
    let keys = keys.iter().map(|key| story_key(key)).collect();
    act(id, Action::SetSprint { keys, sprint }, false)
}

#[test]
fn it_shows_the_sprints_then_the_rest_with_totals() {
    let mut data = snapshot();
    data.sprints.reverse();
    let mut ui = open(":backlog", data);
    ui.size = (80, 45);

    assert_order(
        &ui,
        &[
            "Sprint 42  active, 10 stories, 31 points",
            "PAY-155",
            "PAY-130",
            "Sprint 43  2 stories, 5 points",
            "PAY-163",
            "PAY-164",
            "Backlog  2 stories, 11 points",
            "PAY-160",
            "PAY-161",
        ],
    );
}

#[test]
fn stories_go_by_rank() {
    let mut data = snapshot();
    for story in &mut data.stories {
        story.rank = 100 - story.rank;
    }

    assert_order(&open(":backlog", data), &["PAY-130", "PAY-129", "PAY-155"]);
}

#[test]
fn totals_use_plain_words_and_numbers() {
    let mut data = snapshot();
    data.stories.retain(|story| story.sprint == Some(43));
    data.stories[0].points = Some(0.5);
    data.stories[1].points = None;
    let ui = open(":backlog", data.clone());
    assert_shows(
        &ui,
        &["Sprint 43  2 stories, 0.5 points", "Backlog  0 stories"],
    );

    data.stories.truncate(1);
    data.stories[0].points = Some(1.0);
    let ui = open(":backlog", data);
    assert_shows(&ui, &["Sprint 43  1 story, 1 point", "1 pt"]);
    assert_shows(
        &ui,
        &["No stories in this sprint.", "No stories in the backlog."],
    );
}

#[test]
fn a_row_shows_who_has_it_and_how_far_it_is() {
    let mut ui = backlog();
    ui.size = (80, 45);

    for (key, texts) in [
        (
            "PAY-142",
            ["Retry failed webhooks", "Alex", "In Progress", "5 pts"],
        ),
        ("PAY-161", ["Invoice PDF is slow", "", "too big", "8 pts"]),
        ("PAY-157", ["Improve errors", "Alex", "unclear", "5 pts"]),
    ] {
        go_to(&mut ui, key);
        let row = cursor_row(&ui);
        assert!(texts.iter().all(|text| row.contains(text)), "{row}");
    }
}

#[test]
fn the_filter_finds_people() {
    let mut ui = backlog();

    ui.keys("/lena");

    assert_shows(&ui, &["PAY-129"]);
    assert!(!ui.shows("PAY-130"));
}

#[test]
fn a_story_moves_down_behind_the_next_one() {
    let mut ui = backlog();

    go_to(&mut ui, "PAY-155");
    assert_eq!(ui.keys("J"), [rank(1, "PAY-155", Some("PAY-158"))]);
    // The last but one goes to the end.
    go_to(&mut ui, "PAY-160");
    assert_eq!(ui.keys("J"), [rank(2, "PAY-160", None)]);
}

#[test]
fn a_story_moves_up_before_the_one_above() {
    let mut ui = backlog();

    go_to(&mut ui, "PAY-158");
    assert_eq!(ui.keys("K"), [rank(1, "PAY-158", Some("PAY-157"))]);
    go_to(&mut ui, "PAY-161");
    assert_eq!(ui.keys("K"), [rank(2, "PAY-161", Some("PAY-160"))]);
}

#[test]
fn ranking_stops_at_the_ends_of_a_section() {
    let mut ui = backlog();

    for first in ["PAY-155", "PAY-163", "PAY-160"] {
        go_to(&mut ui, first);
        assert_eq!(ui.keys("K"), [], "{first}");
        assert_eq!(ui.bottom(), " Already first.", "{first}");
    }
    for last in ["PAY-130", "PAY-164", "PAY-161"] {
        go_to(&mut ui, last);
        assert_eq!(ui.keys("J"), [], "{last}");
        assert_eq!(ui.bottom(), " Already last.", "{last}");
    }
}

#[test]
fn with_a_filter_a_story_moves_past_the_next_visible_one() {
    let mut ui = backlog();
    // PAY-155, PAY-157, PAY-158, PAY-142, PAY-151 ... of which two match.
    ui.keys("/ate");
    ui.key(ENTER);
    assert_shows(&ui, &["PAY-158", "PAY-151", "PAY-148"]);

    go_to(&mut ui, "PAY-158");
    assert_eq!(ui.keys("J"), [rank(1, "PAY-158", Some("PAY-148"))]);
    go_to(&mut ui, "PAY-151");
    assert_eq!(ui.keys("K"), [rank(2, "PAY-151", Some("PAY-158"))]);
}

#[test]
fn the_cursor_stays_on_the_moved_story() {
    let mut data = snapshot();
    let mut ui = open(":backlog", data.clone());
    go_to(&mut ui, "PAY-155");
    ui.keys("J");

    for story in &mut data.stories {
        match story.key.0.as_str() {
            "PAY-155" => story.rank = 2,
            "PAY-157" => story.rank = 1,
            _ => {}
        }
    }
    receive(&mut ui, data);

    assert!(cursor_row(&ui).contains("PAY-155"));
    assert_order(&ui, &["PAY-157", "PAY-155", "PAY-158"]);
}

#[test]
fn hidden_selected_stories_are_always_counted() {
    let mut ui = backlog();
    ui.keys("vjv");
    let long = "zzz".repeat(40);
    for filter in ["lena", "zzz", &long] {
        ui.keys(&format!("/{filter}"));
        assert_shows(&ui, &["2 selected"]);
        ui.key(ENTER);
        assert_shows(&ui, &["2 selected"]);
    }
    assert_shows(&ui, &["Nothing matches"]);
}

#[test]
fn stories_of_an_unknown_sprint_come_last() {
    let mut data = snapshot();
    for story in &mut data.stories {
        match story.key.0.as_str() {
            "PAY-160" => story.sprint = Some(7),
            "PAY-161" => story.sprint = Some(8),
            _ => {}
        }
    }
    let mut ui = open(":backlog", data);
    ui.size = (80, 30);

    assert_order(
        &ui,
        &[
            "Backlog  0 stories",
            "Other sprints  2 stories, 11 points",
            "PAY-160",
            "PAY-161",
        ],
    );
    // They are neighbors here, but in different sprints.
    go_to(&mut ui, "PAY-160");
    assert_eq!(ui.keys("J"), []);
    go_to(&mut ui, "PAY-161");
    assert_eq!(ui.keys("K"), []);
    assert_eq!(ui.keys("b"), [set_sprint(1, &["PAY-161"], Some(42))]);
    assert!(!backlog().shows("Other sprints"));
}

#[test]
fn b_only_takes_stories_out_if_all_of_them_are_in() {
    let mut ui = backlog();
    go_to(&mut ui, "PAY-155");
    ui.keys("vjv");
    assert_eq!(ui.keys("b"), [set_sprint(1, &["PAY-155", "PAY-157"], None)]);

    let mut ui = backlog();
    go_to(&mut ui, "PAY-155");
    ui.keys("v");
    go_to(&mut ui, "PAY-160");
    ui.keys("v");
    assert_eq!(
        ui.keys("b"),
        [set_sprint(1, &["PAY-155", "PAY-160"], Some(42))]
    );
}

#[test]
fn b_without_an_active_sprint_says_why_not() {
    let mut data = snapshot();
    data.sprints.retain(|sprint| !sprint.active);
    let mut ui = open(":backlog", data);

    assert_eq!(ui.keys("b"), []);

    assert_eq!(
        ui.bottom().trim(),
        "No active sprint. Start one with :sprint start."
    );
}

#[test]
fn esc_clears_the_selection_before_the_filter() {
    let mut ui = backlog();
    ui.keys("/pay-16");
    ui.key(ENTER);
    ui.keys("v");
    assert_shows(&ui, &["1 selected   Filter: pay-16"]);

    ui.key(ESC);
    assert!(ui.shows("Filter: pay-16") && !ui.shows("selected"));
    ui.key(ESC);
    assert!(!ui.shows("Filter:"));
}

#[test]
fn a_pending_story_is_marked() {
    let mut data = snapshot();
    data.pending = vec![story_key("PAY-155")];

    assert_shows(&open(":backlog", data), &["PAY-155 …"]);
}

#[test]
fn the_actions_are_listed_only_where_they_work() {
    let hints = |data: Snapshot, keys: &str| {
        let mut ui = open(":backlog", data);
        ui.size = (200, 24);
        ui.keys(keys);
        ui.buffer();
        ui.lines().swap_remove(2)
    };

    let first = hints(snapshot(), "gg");
    assert!(
        first.contains("b Toggle sprint") && first.contains("J Rank down"),
        "{first}"
    );
    assert!(!first.contains("K Rank up"), "{first}");
    assert!(first.contains("v Select several"), "{first}");
    let last = hints(snapshot(), "G");
    assert!(
        last.contains("K Rank up") && !last.contains("J Rank down"),
        "{last}"
    );
    let empty = hints(without_data(snapshot()), "");
    assert!(
        !empty.contains("v Select") && !empty.contains("b Toggle"),
        "{empty}"
    );
}

/// Jira has not answered yet, but the engine shows the new place already.
#[test]
fn the_next_press_starts_from_the_place_that_is_shown() {
    let mut data = snapshot();
    let mut ui = backlog();
    go_to(&mut ui, "PAY-155");
    assert_eq!(ui.keys("J"), [rank(1, "PAY-155", Some("PAY-158"))]);
    for story in &mut data.stories {
        match story.key.0.as_str() {
            "PAY-155" => story.rank = 2,
            "PAY-157" => story.rank = 1,
            _ => {}
        }
    }
    data.pending = vec![story_key("PAY-155")];
    receive(&mut ui, data);

    assert_eq!(ui.keys("J"), [rank(2, "PAY-155", Some("PAY-142"))]);
}

/// Without columns nothing has begun; in the only one everything is done.
#[test]
fn the_state_follows_the_first_and_the_last_column() {
    let state = |columns: &[&str]| {
        let mut data = snapshot();
        data.columns = columns
            .iter()
            .map(|name| Column {
                name: (*name).into(),
                statuses: vec![status(name).id],
                limits: Limits::default(),
            })
            .collect();
        let mut ui = open(":backlog", data);
        go_to(&mut ui, "PAY-155");
        let row = cursor_row(&ui);
        ["ready", "To Do"].map(|word| row.contains(word))
    };

    assert_eq!(state(&["To Do", "Done"]), [true, false]);
    assert_eq!(state(&[]), [true, false]);
    assert_eq!(state(&["To Do"]), [false, true]);
}

#[test]
fn a_small_window_has_room_for_the_keys_of_the_backlog() {
    let mut ui = backlog();
    ui.keys("ggj");
    let hints = ui.lines().swap_remove(2);

    assert_shows(&ui, &["b Toggle sprint", "J Rank down", "K Rank up"]);
    assert!(hints.contains(": Type a command"), "{hints}");
}

#[test]
fn keys_for_a_story_say_so_if_there_is_none() {
    let mut empty = open(":backlog", without_data(snapshot()));
    let mut filtered = backlog();
    filtered.keys("/zzz");
    filtered.key(ENTER);
    for ui in [&mut empty, &mut filtered] {
        for key in ["J", "K", "b", "v"] {
            assert_eq!(ui.keys(key), []);
            assert_eq!(ui.bottom(), " There is no story here.", "{key}");
        }
    }
}

#[test]
fn a_story_with_an_unmapped_status_is_on_no_column_but_in_the_backlog() {
    let mut data = snapshot();
    let story = data.stories.iter_mut().find(|x| x.key.0 == "PAY-142");
    let story = story.expect("PAY-142");
    story.status = status("On hold");
    let story = story.clone();

    assert_eq!(data.column_of(&story), None);
    assert!(open(":work", data.clone()).shows("PAY-142"), "in My work");

    let mut ui = open(":backlog", data);
    go_to(&mut ui, "PAY-142");
    assert!(cursor_row(&ui).contains("On hold"), "{}", ui.text());
}

//! The list of actions that a right click opens.

use crossterm::event::KeyCode;
use cruisectl::domain::{Action, Snapshot, Story, StoryKey};
use cruisectl::protocol::ToEngine;
use cruisectl::ui::app::Effect;

use super::clicks::{SIZES, offers, press, split, without};
use super::detail_support::show;
use super::lists::{cursor_row, open};
use super::support::*;

#[test]
fn a_right_click_lists_the_actions_of_the_header() {
    for size in SIZES {
        for command in [":board", ":backlog", ":work"] {
            let start = || {
                let mut ui = open(command, snapshot());
                ui.size = size;
                ui.keys("j");
                ui
            };
            let mut ui = start();
            let offers = offers(&ui);
            let place = selected_place(&ui);
            ui.mouse(RIGHT, place);
            assert!(is_open(&ui), "{command}\n{}", ui.text());
            for offer in &offers {
                let (_, what) = split(offer);
                assert!(ui.shows(&format!("{what} (")), "{what}\n{}", ui.text());
            }

            for offer in &offers {
                let (mut clicked, mut pressed) = (start(), start());
                clicked.mouse(RIGHT, place);
                let (_, what) = split(offer);
                let effects = clicked.click(&format!("{what} ("));
                assert_eq!(effects, press(&mut pressed, offer), "{offer}");
                assert_eq!(clicked.text(), pressed.text(), "{offer}");
            }
        }
    }
}

/// Whether the list of actions is there.
fn is_open(ui: &Ui) -> bool {
    ui.shows("Type a command (")
}

/// Where the current row or card is.
fn selected_place(ui: &Ui) -> (u16, u16) {
    let card = ui.places_of("┃");
    let row = || {
        let row = cursor_row(ui);
        let text = row.trim();
        ui.place_of(text)
    };
    card.first().copied().unwrap_or_else(row)
}

/// What the list offers is for the item that was clicked.
#[test]
fn a_right_click_selects_first() {
    let mut ui = open(":backlog", snapshot());
    ui.right_click("PAY-151");
    assert!(is_open(&ui), "{}", ui.text());
    ui.key(ESC);
    assert!(cursor_row(&ui).contains("PAY-151"), "{}", ui.text());
}

#[test]
fn the_list_of_actions_works_with_keys_and_closes_with_esc() {
    let mut ui = open(":backlog", snapshot());
    ui.right_click("PAY-151");
    assert_eq!(ui.key(ESC), []);
    assert!(!is_open(&ui));
    assert_eq!(ui.bottom().trim(), "", "nothing was asked");

    ui.right_click("PAY-151");
    let number = ui.lines().iter().find_map(|line| {
        let (before, _) = line.split_once("  Toggle sprint (")?;
        before.chars().last()
    });
    let effects = ui.key(KeyCode::Char(number.expect("a number")));
    assert_eq!(effects.len(), 1, "{}", ui.text());
}

/// While the list is open, the item goes away and the cursor to another one.
#[test]
fn an_action_of_the_list_never_reaches_another_item() {
    let mut ui = open(":backlog", snapshot());
    ui.right_click("PAY-151");
    show(&mut ui, without("PAY-151"));

    assert_eq!(ui.click("Toggle sprint ("), []);

    assert!(!is_open(&ui), "{}", ui.text());
    assert_eq!(ui.bottom(), " This has changed, so nothing was done.");
}

const CHANGED: &str = " This has changed, so nothing was done.";

fn change(data: &mut Snapshot, name: &str, change: impl FnOnce(&mut Story)) {
    let mut stories = data.stories.iter_mut();
    change(stories.find(|story| story.key.0 == name).expect("a story"));
}

fn sent(effects: &[Effect]) -> Vec<Action> {
    let action = |effect: &Effect| match effect {
        Effect::Send(ToEngine::Act { action, .. }) => action.clone(),
        other => panic!("a change, not {other:?}"),
    };
    effects.iter().map(action).collect()
}

fn keys(names: &[&str]) -> Vec<StoryKey> {
    names.iter().map(|name| StoryKey((*name).into())).collect()
}

/// The same words would move the card on to the next column but one.
#[test]
fn a_card_that_changed_its_column_is_not_moved() {
    let mut ui = open(":board", snapshot());
    ui.size = (160, 45);
    ui.right_click("PAY-158");
    let mut data = snapshot();
    let status = data.columns[1].statuses[0].clone();
    change(&mut data, "PAY-158", |story| story.status.id = status);
    show(&mut ui, data);

    assert_eq!(ui.click("Card right ("), []);

    assert_eq!(ui.bottom(), CHANGED);
}

/// The same words would take it out again.
#[test]
fn a_story_that_was_planned_meanwhile_stays_in_the_sprint() {
    let mut ui = open(":backlog", snapshot());
    ui.right_click("PAY-163");
    let mut data = snapshot();
    let active = data.sprints.iter().find(|sprint| sprint.active);
    let active = active.expect("a sprint").id;
    change(&mut data, "PAY-163", |story| story.sprint = Some(active));
    show(&mut ui, data);

    assert_eq!(ui.click("Toggle sprint ("), []);

    assert_eq!(ui.bottom(), CHANGED);
}

/// It would end up behind another story than the user saw.
#[test]
fn a_rank_that_would_be_another_one_is_not_sent() {
    let mut ui = open(":backlog", snapshot());
    ui.right_click("PAY-151");
    show(&mut ui, without("PAY-139"));

    assert_eq!(ui.click("Rank down ("), []);

    assert_eq!(ui.bottom(), CHANGED);
}

/// It would be ranked in the backlog, and be last there as well.
#[test]
fn a_story_that_left_its_sprint_is_not_ranked() {
    let mut data = snapshot();
    let mut stories = data.stories.iter();
    let last = stories.find(|story| story.key.0 == "PAY-161");
    let rank = last.expect("the last one").rank;
    change(&mut data, "PAY-129", |story| {
        story.sprint = None;
        story.rank = rank;
    });

    let mut ui = open(":backlog", snapshot());
    ui.right_click("PAY-129");
    show(&mut ui, data.clone());
    assert_eq!(ui.click("Rank down ("), []);
    assert_eq!(ui.bottom(), CHANGED);

    // The same in the header.
    let mut ui = open(":backlog", snapshot());
    ui.size = (160, 45);
    ui.click("PAY-129");
    let place = ui.place_of("Rank down");
    show(&mut ui, data);
    assert_eq!(ui.blind_mouse(LEFT, place, 9000), []);
    assert_eq!(ui.bottom(), CHANGED);
    let in_backlog = Action::Rank {
        key: keys(&["PAY-129"]).remove(0),
        before: None,
    };
    assert_eq!(sent(&ui.click("Rank down")), [in_backlog]);
}

#[test]
fn other_new_data_does_not_keep_an_action_from_being_sent() {
    for (command, name, entry) in [
        (":board", "PAY-158", "Card right ("),
        (":backlog", "PAY-163", "Toggle sprint ("),
        (":backlog", "PAY-151", "Rank down ("),
    ] {
        let mut data = snapshot();
        change(&mut data, "PAY-155", |story| story.title = "New".into());
        let mut ui = open(command, snapshot());
        ui.right_click(name);
        show(&mut ui, data.clone());
        let effects = ui.click(entry);
        assert_eq!(effects.len(), 1, "{entry}\n{}", ui.text());

        // The same in the header.
        let mut ui = open(command, snapshot());
        ui.size = (160, 45);
        ui.click(name);
        let what = entry.trim_end_matches(" (");
        let place = ui.place_of(what);
        show(&mut ui, data);
        assert_eq!(ui.blind_mouse(LEFT, place, 9000), effects, "{entry}");
    }
}

#[test]
fn an_action_of_the_header_that_changed_says_so() {
    let mut ui = open(":board", snapshot());
    ui.size = (160, 45);
    ui.click("PAY-158");
    let place = ui.place_of("Card right");
    let mut data = snapshot();
    let status = data.columns[1].statuses[0].clone();
    change(&mut data, "PAY-158", |story| story.status.id = status);
    show(&mut ui, data);

    assert_eq!(ui.blind_mouse(LEFT, place, 9000), []);

    assert_eq!(ui.bottom(), CHANGED);
}

/// Two stories in the active sprint are selected.
fn selecting() -> Ui {
    let mut ui = open(":backlog", snapshot());
    ui.size = (80, 45);
    for name in ["PAY-151", "PAY-148"] {
        ui.click(name);
        ui.keys("v");
    }
    ui
}

#[test]
fn a_right_click_beside_the_selection_means_only_that_story() {
    let mut ui = selecting();
    ui.right_click("PAY-163");
    assert!(ui.shows(" PAY-163 ─"), "the title\n{}", ui.text());

    let effects = ui.click("Toggle sprint (");

    let [Action::SetSprint { keys: moved, .. }] = &sent(&effects)[..] else {
        panic!("a sprint, not {effects:?}")
    };
    assert_eq!(*moved, keys(&["PAY-163"]));
}

#[test]
fn a_right_click_on_the_selection_means_all_of_it() {
    let mut ui = selecting();
    ui.right_click("PAY-151");
    assert!(ui.shows(" 2 selected stories ─"), "{}", ui.text());
    // These would be for one of them only.
    for entry in ["Rank down (", "Rank up (", "Open (", "Select several"] {
        assert!(!ui.shows(entry), "{entry}\n{}", ui.text());
    }

    let effects = ui.click("Toggle sprint (");

    let [Action::SetSprint { keys: moved, .. }] = &sent(&effects)[..] else {
        panic!("a sprint, not {effects:?}")
    };
    assert_eq!(*moved, keys(&["PAY-151", "PAY-148"]));
}

#[test]
fn a_selection_that_lost_a_story_is_not_changed() {
    let both = || {
        let mut data = without("PAY-151");
        data.stories.retain(|story| story.key.0 != "PAY-148");
        data
    };
    for (clicked, data) in [
        ("PAY-151", without("PAY-148")),
        ("PAY-151", without("PAY-151")),
        ("PAY-151", both()),
    ] {
        let mut ui = selecting();
        ui.right_click(clicked);
        show(&mut ui, data);
        assert_eq!(ui.click("Toggle sprint ("), []);
        assert_eq!(ui.bottom(), CHANGED);
    }
}

#[test]
fn a_right_click_beside_the_stories_does_nothing() {
    for (command, size, text) in [
        (":board", (80, 24), "below"),
        (":board", (80, 24), "In Progress"),
        (":board", (160, 45), "In Progress"),
        (":backlog", (80, 24), "Sprint 42"),
        (":work", (80, 24), "To do  "),
    ] {
        let mut ui = open(command, long());
        ui.size = size;
        let before = ui.text();
        ui.right_click(text);
        assert_eq!(ui.text(), before, "{command} {text}");
    }
}

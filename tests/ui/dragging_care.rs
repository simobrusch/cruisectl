//! Dragging stories while something else changes: a drop does what the user saw,
//! or nothing.

use crossterm::event::MouseEventKind;
use cruisectl::domain::BoardKind;
use jiff::SignedDuration;

use super::dragging::{carry, carry_to, tall};
use super::kanban::kanban;
use super::lists::*;
use super::split_support::{DRAG, UP};
use super::support::*;

/// Nobody has seen the question yet, and the drop would go behind it.
#[test]
fn a_question_that_is_not_drawn_yet_cancels_the_drag() {
    let mut ui = tall();
    go_to(&mut ui, "PAY-155");
    ui.keys("b");
    let to = carry(&mut ui, "PAY-157", "PAY-142");
    ui.buffer();
    ui.app.on_message(asks(1));
    assert_eq!(ui.blind_mouse(UP, to, 900_000), []);
}

/// They let go of what they saw, and another story came there.
#[test]
fn a_drop_from_before_the_newest_frame_changes_nothing() {
    let mut ui = tall();
    let to = carry(&mut ui, "PAY-155", "PAY-142");
    ui.buffer_at(now() + SignedDuration::from_secs(20));
    let mut data = snapshot();
    data.stories.retain(|story| story.key.0 != "PAY-157");
    receive(&mut ui, data);
    ui.buffer_at(now() + SignedDuration::from_secs(22));
    assert_eq!(ui.blind_mouse(UP, to, 21_000), []);
    assert!(ui.shows("This has changed"), "{}", ui.text());
}

#[test]
fn a_drop_from_before_the_list_scrolled_changes_nothing() {
    let mut ui = open(":backlog", long());
    ui.buffer();
    let edge = (10, 21);
    carry_to(&mut ui, "PAY-155", edge);
    for at in [0, 400, 600] {
        let at = now() + SignedDuration::from_millis(20_000 + at);
        ui.app.on_tick(at);
        ui.buffer_at(at);
    }
    let sent = ui.blind_mouse(UP, edge, 20_550);
    assert_eq!(sent, [], "{}", ui.text());
}

#[test]
fn a_story_dropped_back_on_itself_stays() {
    let mut ui = tall();
    let from = ui.place_of("PAY-158");
    carry(&mut ui, "PAY-158", "PAY-151");
    ui.mouse(DRAG, from);
    assert_eq!(ui.mouse(UP, from), []);
}

#[test]
fn a_story_that_the_filter_hides_now_cancels_the_drag() {
    for (command, to) in [(":backlog", "PAY-151"), (":board", "Done")] {
        let mut ui = open(command, snapshot());
        ui.size = (160, 45);
        ui.keys("/ate");
        ui.key(ENTER);
        let to = carry(&mut ui, "PAY-158", to);
        let mut data = snapshot();
        for story in &mut data.stories {
            if story.key.0 == "PAY-158" {
                story.title = "Other".into();
            }
        }
        receive(&mut ui, data);
        assert_eq!(ui.mouse(UP, to), [], "{command}");
    }
}

/// A finished story among them doesn't hold the others back.
#[test]
fn a_mixed_selection_can_leave_the_board() {
    let mut ui = open(":backlog", kanban(BoardKind::ColumnsAndBacklog));
    ui.size = (100, 30);
    for story in ["PAY-129", "PAY-130"] {
        go_to(&mut ui, story);
        ui.keys("v");
    }
    let to = carry(&mut ui, "PAY-130", "Backlog  2");
    assert_eq!(ui.mouse(UP, to).len(), 1, "{}", ui.text());
}

/// The filter takes a row as well, also from a list that just fits.
#[test]
fn a_filtered_list_scrolls_to_its_end() {
    for height in 24..=27 {
        let mut ui = open(":backlog", snapshot());
        ui.size = (80, height);
        ui.keys("/pay");
        ui.key(ENTER);
        for _ in 0..20 {
            ui.mouse(MouseEventKind::ScrollDown, (10, 10));
        }
        assert!(ui.shows("PAY-161"), "{height} {}", ui.text());
    }
}

#[test]
fn a_drag_is_not_the_first_of_two_clicks() {
    let mut ui = tall();
    let from = ui.place_of("PAY-155");
    let to = ui.place_of("PAY-142");
    ui.buffer();
    ui.blind_mouse(LEFT, from, 1000);
    ui.blind_mouse(DRAG, to, 1050);
    ui.blind_mouse(DRAG, from, 1100);
    ui.blind_mouse(UP, from, 1150);
    ui.buffer();
    ui.blind_mouse(LEFT, from, 1250);
    assert!(!ui.shows("1 Overview"), "{}", ui.text());
}

//! Backlog: selecting stories and putting them into the sprint.

use cruisectl::domain::{Denied, Right, Snapshot};

use super::backlog::{backlog, set_sprint};
use super::lists::*;
use super::support::*;

#[test]
fn b_puts_the_story_under_the_cursor_into_the_active_sprint() {
    let mut ui = backlog();

    go_to(&mut ui, "PAY-160");
    assert_eq!(ui.keys("b"), [set_sprint(1, &["PAY-160"], Some(42))]);
    go_to(&mut ui, "PAY-163");
    assert_eq!(ui.keys("b"), [set_sprint(2, &["PAY-163"], Some(42))]);
}

#[test]
fn b_takes_a_story_out_of_the_active_sprint() {
    let mut ui = backlog();

    go_to(&mut ui, "PAY-158");
    assert_eq!(ui.keys("b"), [set_sprint(1, &["PAY-158"], None)]);
}

/// Selects PAY-160 and PAY-161 and sends them to the active sprint.
fn send_two(ui: &mut Ui) {
    ui.size = (80, 30);
    for key in ["PAY-161", "PAY-160"] {
        go_to(ui, key);
        ui.keys("v");
    }
    assert_shows(ui, &["2 selected", "✓ PAY-160", "✓ PAY-161"]);
    let sent = ui.keys("ggb");
    assert_eq!(sent, [set_sprint(1, &["PAY-160", "PAY-161"], Some(42))]);
}

#[test]
fn the_selection_ends_once_the_stories_are_on_their_way() {
    let keys = ["PAY-160", "PAY-161"].map(story_key);
    let mut pending = snapshot();
    pending.pending = keys.to_vec();
    let mut moved = snapshot();
    for story in &mut moved.stories {
        if keys.contains(&story.key) {
            story.sprint = Some(42);
        }
    }
    for data in [pending, moved] {
        let mut ui = backlog();
        send_two(&mut ui);
        assert_shows(&ui, &["2 selected"]);

        receive(&mut ui, data);

        assert!(!ui.shows("selected") && !ui.shows("✓"), "{}", ui.text());
    }
}

#[test]
fn the_selection_stays_if_nothing_happened() {
    // An unrelated sync, a refusal, and a "no" to the question.
    let mut ui = backlog();
    send_two(&mut ui);
    receive(&mut ui, snapshot());
    ui.app.on_message(failed(1, "You're offline."));
    assert_shows(&ui, &["2 selected"]);

    let mut ui = backlog();
    send_two(&mut ui);
    ui.app.on_message(asks(1));
    ui.keys("n");
    receive(&mut ui, snapshot());
    assert_shows(&ui, &["2 selected"]);

    let mut ui = backlog();
    go_to(&mut ui, "PAY-160");
    ui.keys("v");
    ui.app.on_disconnect();
    assert_eq!(ui.keys("b"), []);
    assert_shows(&ui, &["1 selected"]);
}

#[test]
fn an_older_change_on_its_way_does_not_end_the_selection() {
    let mut busy = snapshot();
    busy.pending = ["PAY-160", "PAY-161"].map(story_key).to_vec();
    let mut ui = open(":backlog", busy.clone());
    send_two(&mut ui);

    receive(&mut ui, busy);

    assert_shows(&ui, &["2 selected"]);
}

#[test]
fn a_selection_changed_after_sending_is_the_users_own() {
    let mut data = snapshot();
    let mut ui = backlog();
    go_to(&mut ui, "PAY-160");
    ui.keys("vb");
    ui.app.on_message(failed(1, "You're offline."));
    go_to(&mut ui, "PAY-163");
    ui.keys("v");
    go_to(&mut ui, "PAY-160");
    assert_eq!(ui.keys("J").len(), 1);

    data.pending = vec![story_key("PAY-160")];
    receive(&mut ui, data);

    assert_shows(&ui, &["2 selected", "✓ PAY-160 …", "✓ PAY-163"]);
}

#[test]
fn a_sent_story_that_is_gone_does_not_hold_the_others() {
    let mut data = snapshot();
    let mut ui = backlog();
    send_two(&mut ui);

    data.stories
        .retain(|story| story.key != story_key("PAY-161"));
    data.pending = vec![story_key("PAY-160")];
    receive(&mut ui, data);

    assert!(!ui.shows("selected"), "{}", ui.text());
}

fn denied(right: Right) -> Snapshot {
    let project = "PAY".into();
    Snapshot {
        denied: vec![Denied { project, right }],
        ..snapshot()
    }
}

#[test]
fn actions_without_permission_are_not_offered() {
    let cases = [
        (Right::Rank, &["J", "K"][..], "rank", "J Rank down"),
        (Right::Plan, &["b"][..], "plan", "b Toggle sprint"),
    ];
    for (right, keys, what, hint) in cases {
        for (data, is_offered) in [(snapshot(), true), (denied(right), false)] {
            let mut ui = open(":backlog", data);
            ui.size = (200, 24);
            go_to(&mut ui, "PAY-160");
            let hints = ui.lines().swap_remove(2);
            assert_eq!(hints.contains(hint), is_offered, "{hints}");
        }

        let mut ui = open(":backlog", denied(right));
        go_to(&mut ui, "PAY-160");
        for key in keys {
            assert_eq!(ui.keys(key), [], "{key}");
            assert_eq!(
                ui.bottom().trim(),
                format!(
                    "Your Jira account may not {what} stories of PAY. Ask a Jira administrator."
                )
            );
        }
    }
}

/// A selection goes to the sprint as one, so one story is enough.
#[test]
fn a_selection_with_a_story_of_a_denied_project_stays() {
    let mut data = denied(Right::Plan);
    for story in &mut data.stories {
        if story.key.0 == "PAY-160" {
            story.key.0 = "WEB-160".into();
        }
    }
    let mut ui = open(":backlog", data);
    go_to(&mut ui, "PAY-161");
    ui.keys("v");
    go_to(&mut ui, "WEB-160");

    assert_eq!(ui.keys("b"), []);

    assert_shows(&ui, &["may not plan stories of PAY", "1 selected"]);
}

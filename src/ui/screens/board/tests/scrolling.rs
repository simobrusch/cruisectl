//! Columns with more cards than fit.

use super::support::*;
use crate::domain::{Run, RunState, Snapshot, Story};

#[test]
fn a_column_scrolls_and_counts_what_is_hidden() {
    let mut ui = Ui::showing(tall_sprint(10), SMALL);
    assert!(ui.shows("↓ 5 below"), "{}", ui.text());
    assert!(!ui.shows("above"));

    ui.keys("jjjjj");
    assert_eq!(ui.card().as_deref(), Some("PAY-6"));
    assert!(ui.shows("↑ 1 above "), "{}", ui.text());
    assert!(ui.shows(" ↓ 4 below"), "{}", ui.text());
    ui.keys("G");
    assert!(ui.shows("↑ 5 above"));
    assert!(!ui.shows("below"));
}

#[test]
fn a_column_keeps_its_place_when_the_cursor_leaves_it() {
    let mut ui = Ui::showing(tall_sprint(30), LARGE);
    ui.keys("G");
    let above = ui.lines().last_chunk::<2>().map(|lines| lines[0].clone());
    ui.keys("l");

    let after = ui.lines().last_chunk::<2>().map(|lines| lines[0].clone());
    assert_eq!(above, after);
    assert!(ui.shows("PAY-30"));
}

/// The number before `word`, such as in `3 below`, or 0.
fn hidden(ui: &Ui, word: &str) -> usize {
    let text = ui.text();
    let words: Vec<&str> = text.split_whitespace().collect();
    let place = words.iter().position(|other| *other == word);
    let count = place.and_then(|place| words[place - 1].parse().ok());
    count.unwrap_or(0)
}

#[test]
fn cards_of_different_heights_scroll_with_the_cursor() {
    const COUNT: usize = 16;
    let snapshot = tall_sprint(COUNT);
    let stories = snapshot.stories.iter().cloned().map(|story| Story {
        title: "Words of a title ".repeat(story.rank as usize % 9),
        ..story
    });
    let snapshot = Snapshot {
        stories: stories.collect(),
        ..snapshot
    };
    for size in [SMALL, (100, 24), LARGE] {
        let mut ui = Ui::showing(snapshot.clone(), size);
        let down = (2..=COUNT).map(|number| ("j", number));
        let up = (1..COUNT).rev().map(|number| ("k", number));

        for (key, number) in down.chain(up) {
            ui.keys(key);
            assert_eq!(ui.card(), Some(format!("PAY-{number}")), "{}", ui.text());
            let visible = ui.text().matches("PAY-").count();
            let all = hidden(&ui, "above") + visible + hidden(&ui, "below");
            assert_eq!(all, COUNT, "{}", ui.text());
        }
    }
}

#[test]
fn a_card_that_is_too_tall_leaves_room_for_the_count() {
    let demo = demo_sprint();
    let failed = demo.runs[0].clone();
    // Each workflow gives the card one more reason.
    let runs = (1..=20).map(|id| Run {
        id,
        workflow: format!("Workflow {id}"),
        series: format!("workflow {id}"),
        branch: "main".into(),
        state: RunState::Failed,
        ..failed.clone()
    });
    let snapshot = Snapshot {
        runs: runs.collect(),
        sessions: Vec::new(),
        ..demo
    };
    let mut ui = Ui::showing(snapshot, (100, 24));
    ui.keys("lG");

    assert_eq!(ui.card().as_deref(), Some("PAY-148"));
    assert_eq!(hidden(&ui, "above"), 2, "{}", ui.text());
    ui.keys("h");
    assert_eq!(hidden(&ui, "above"), 2, "{}", ui.text());
}

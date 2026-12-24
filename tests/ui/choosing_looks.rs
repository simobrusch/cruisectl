//! How choices and required fields look over the board.

use insta::assert_snapshot;

use super::choosing::{field, needs, ways};
use super::support::*;

/// Moves the first card of the demo to the right, which gets this answer.
fn asked(size: (u16, u16), answer: cruisectl::protocol::ToUi) -> Ui {
    let mut ui = Ui::demo();
    ui.size = size;
    ui.command(":board");
    assert_eq!(ui.keys("L").len(), 1);
    ui.app.on_message(answer);
    ui
}

const SIZES: [(u16, u16); 2] = [(80, 24), (160, 45)];

#[test]
fn the_list_of_ways() {
    for size in SIZES {
        let ways = ways(1, &["Approve", "Approve without a second review", "Skip"]);
        let mut ui = asked(size, ways);
        if size.0 == 80 {
            assert_snapshot!("ways_unchosen_80x24", ui.text());
        }
        ui.keys("jj");
        let name = format!("ways_{}x{}", size.0, size.1);
        assert_snapshot!(name, ui.text());
    }
}

#[test]
fn an_undo_that_can_be_skipped() {
    let mut ui = Ui::demo();
    ui.command(":board");
    ui.app.on_message(can_undo(0, "PAY-155 to In Progress"));
    assert_eq!(ui.keys("u").len(), 1);
    ui.app.on_message(ways(1, &["Reopen", "Back to work"]));
    ui.keys("j");
    assert_snapshot!("skip_80x24", ui.text());
}

#[test]
fn a_required_field() {
    for size in SIZES {
        let fields = vec![field("Reason", &[]), field("Resolution", &["Fixed"])];
        let mut ui = asked(size, needs(1, fields));
        ui.keys("Only names changed");
        let name = format!("required_text_{}x{}", size.0, size.1);
        assert_snapshot!(name, ui.text());
    }
}

#[test]
fn a_long_list_of_values() {
    let values: Vec<String> = (1..=40).map(|n| format!("Release 2.{n}")).collect();
    let values: Vec<&str> = values.iter().map(String::as_str).collect();
    let mut ui = asked((80, 24), needs(1, vec![field("Fix version", &values)]));
    ui.ctrl('d');
    ui.ctrl('d');
    assert_snapshot!("long_list_80x24", ui.text());
}

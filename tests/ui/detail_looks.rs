//! What the detail view and the agents look like with the demo sprint, at a
//! fixed time in UTC.
//!
//! After a wanted change, run the tests with `INSTA_UPDATE=always` and look at
//! the changed files.

use cruisectl::domain::ItemRef;
use jiff::tz::TimeZone;

use super::detail_support::*;
use super::support::*;

const SIZES: [(u16, u16); 2] = [(80, 24), (160, 45)];

fn check(name: &str, item: ItemRef, keys: &str) {
    check_moved(name, item, keys, "");
}

/// The second keys are pressed once everything is read.
fn check_moved(name: &str, item: ItemRef, keys: &str, then: &str) {
    let items = [item];
    for size in SIZES {
        let mut ui = list(snapshot(), &items);
        ui.app = ui.app.with_time_zone(TimeZone::UTC);
        ui.size = size;
        ui.key(ENTER);
        ui.keys(keys);
        // The story has its own looks for the time before all of it is read.
        if keys != "2" {
            ui.read();
        }
        ui.keys(then);
        save(name, &ui);
    }
}

fn save(name: &str, ui: &Ui) {
    let (width, height) = ui.size;
    insta::assert_snapshot!(format!("{name}_{width}x{height}"), ui.text());
}

#[test]
fn overview() {
    check("overview", story(142), "1");
    check("overview_in_review", story(139), "1");
    check("overview_not_clean", story(148), "1");
}

/// One card for each answer: clean, not clean and not proven.
#[test]
fn the_board() {
    for size in SIZES {
        let mut ui = Ui::demo();
        ui.size = size;
        ui.command(":board");
        save("board", &ui);
        if size.0 < 100 {
            ui.keys("l");
            save("board_in_progress", &ui);
            ui.keys("l");
            save("board_in_review", &ui);
        }
    }
}

#[test]
fn the_story() {
    check("story", story(142), "2");
    check("story_unclear", story(157), "2");
}

#[test]
fn agent() {
    check("agent", story(142), "3");
}

#[test]
fn changes() {
    check_moved("changes", story(142), "4", "]c");
    check("changes_without_lines", story(133), "4");
}

#[test]
fn a_folded_file_and_selected_lines() {
    for size in SIZES {
        let mut ui = detail(snapshot(), story(142));
        ui.app = ui.app.with_time_zone(TimeZone::UTC);
        ui.size = size;
        ui.keys("4");
        ui.read();
        ui.keys("]c");
        ui.key(ENTER);
        ui.keys("]cVjj");
        save("changes_picked", &ui);
    }
}

#[test]
fn review() {
    check("review", story(142), "5");
    check("review_open", story(139), "5");
    check("review_of_an_ai", story(148), "5");
}

#[test]
fn the_form_for_an_answer() {
    for size in SIZES {
        let mut ui = detail(snapshot(), story(139));
        ui.app = ui.app.with_time_zone(TimeZone::UTC);
        ui.size = size;
        ui.keys("5");
        ui.read();
        ui.click("Finance imports");
        ui.keys("cUntil March, then the old name goes.");
        save("answer", &ui);
    }
}

#[test]
fn checks() {
    check("checks", story(148), "6");
    check("checks_without_pr", ItemRef::Run(2), "");
    check("checks_waiting", ItemRef::Run(3), "");
}

#[test]
fn agents() {
    for size in SIZES {
        let mut ui = Ui::demo();
        ui.size = size;
        ui.command(":agents");
        save("agents", &ui);
    }
}

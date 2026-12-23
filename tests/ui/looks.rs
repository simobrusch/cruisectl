//! What the lists look like with the demo sprint, at a fixed time in UTC.
//!
//! After a wanted change, run the tests with `INSTA_UPDATE=always` and look at
//! the changed files.

use super::lists::*;
use super::support::*;

const SMALL: (u16, u16) = (80, 24);
const LARGE: (u16, u16) = (160, 45);

fn check(screen: &str, keys: &str) {
    for size in [SMALL, LARGE] {
        let mut ui = open(&format!(":{screen}"), with_log(snapshot()));
        ui.size = size;
        ui.buffer();
        ui.keys(keys);
        ui.read();
        let name = format!("{screen}_{}x{}", size.0, size.1);
        insta::assert_snapshot!(name, ui.text());
    }
}

#[test]
fn work() {
    check("work", "");
}

#[test]
fn backlog() {
    check("backlog", "jvjv");
}

#[test]
fn pipelines() {
    check("pipelines", "");
}

#[test]
fn log() {
    check("log", "");
}

#[test]
fn pipeline_details_in_a_small_window() {
    let mut ui = open(":pipelines", snapshot());
    ui.buffer();
    ui.ctrl('w');
    ui.keys("l");
    ui.read();
    insta::assert_snapshot!("pipeline_details_80x24", ui.text());
}

/// Real titles are longer than those of the demo.
#[test]
fn work_with_long_titles_and_a_filter() {
    let mut data = snapshot();
    for story in &mut data.stories {
        story.title += " for customers with several billing addresses in different countries";
    }
    let mut ui = open(":work", data);
    ui.keys("/pay");
    ui.key(ENTER);
    insta::assert_snapshot!("work_long_80x24", ui.text());
}

#[test]
fn pipelines_at_100_columns() {
    let mut ui = open(":pipelines", snapshot());
    ui.size = (100, 24);
    ui.read();
    insta::assert_snapshot!("pipelines_100x24", ui.text());
}

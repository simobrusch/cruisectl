//! How panes look, and that nothing breaks at any size.

use super::split_support::*;
use super::support::*;

const SIZES: [(u16, u16); 4] = [(80, 24), (100, 30), (160, 45), (240, 60)];

fn sizes(name: &str, look: impl Fn((u16, u16)) -> Split) {
    for size in SIZES {
        let name = format!("{name}_{}x{}", size.0, size.1);
        insta::assert_snapshot!(name, look(size).ui.text());
    }
}

fn filled(size: (u16, u16), names: &[&str]) -> Split {
    let mut split = Split::columns(size, names);
    for name in names {
        split.write(name, &format!("$ cargo test\nall fine in {name}\n$ "));
    }
    split
}

#[test]
fn columns_look_like_this() {
    sizes("columns", |size| filled(size, &["alpha", "bravo"]));
}

#[test]
fn a_grid_looks_like_this() {
    sizes("grid", |size| {
        let mut split = filled(size, &["alpha", "bravo", "coral", "delta"]);
        split.window("3");
        split
    });
}

#[test]
fn rows_look_like_this() {
    sizes("rows", |size| {
        let mut split = filled(size, &["alpha", "bravo"]);
        split.window("2");
        split
    });
}

#[test]
fn a_story_beside_a_session_looks_like_this() {
    sizes("story", |size| {
        let mut split = filled(size, &["alpha"]);
        split.window("v");
        split.keys("/PAY-151");
        split.key(ENTER);
        split.keys("gs");
        split
    });
}

#[test]
fn two_tabs_look_like_this() {
    sizes("tabs", |size| {
        let mut split = filled(size, &["alpha"]);
        split.window("t");
        split.keys("/PAY");
        split.key(ENTER);
        split
    });
}

#[test]
fn typing_together_looks_like_this() {
    sizes("together", |size| {
        let mut split = filled(size, &["alpha", "bravo"]);
        split.window("2akajb");
        split.keys("i");
        split
    });
}

#[test]
fn a_drag_looks_like_this() {
    sizes("drag", |size| {
        let mut split = filled(size, &["alpha", "bravo"]);
        split.window("2");
        let (x, y) = split.title("bravo");
        split.mouse(LEFT, (x, y));
        split.mouse(DRAG, (3, 7));
        split
    });
}

/// A pane can be much narrower than the smallest window.
#[test]
fn every_size_can_be_drawn() {
    let mut split = filled((240, 60), &["alpha", "bravo", "coral", "delta"]);
    split.window("s");
    split.keys("/PAY-151");
    split.key(ENTER);
    split.keys("gs");
    split.window("s");
    for keys in ["", "1", "2", "3", "4"] {
        split.window(keys);
        for width in (80..240).step_by(7) {
            for height in [24, 25, 31, 60] {
                split.ui.size = (width, height);
                split.tick();
            }
        }
    }
}

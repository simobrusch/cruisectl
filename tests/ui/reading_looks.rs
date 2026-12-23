//! What whole stories look like, at a fixed time in UTC.

use cruisectl::domain::StoryDetails;

use super::reading::*;
use super::support::*;

const SIZES: [(u16, u16); 2] = [(80, 24), (160, 45)];

fn check(name: &str, mut ui: Ui, keys: &str) {
    for (width, height) in SIZES {
        ui.size = (width, height);
        ui.keys(keys);
        insta::assert_snapshot!(format!("{name}_{width}x{height}"), ui.text());
    }
}

/// All of it, in a window that no screen is high enough for.
#[test]
fn a_story_with_every_kind_of_block() {
    check("whole_story", reading(whole(142)), "gg");
    check("whole_story_end", reading(whole(142)), "G");
    for width in [80, 160] {
        let mut ui = reading(whole(142));
        ui.size = (width, 110);
        insta::assert_snapshot!(format!("whole_story_{width}_high"), ui.text());
    }
}

#[test]
fn a_long_thread() {
    let thread = StoryDetails {
        key: key(142),
        ..whole(139)
    };
    check("thread", reading(thread), "G");
}

#[test]
fn a_story_that_loads() {
    check("whole_story_loading", loading(142), "");
}

#[test]
fn a_story_that_could_not_be_loaded_again() {
    let mut ui = reading(whole(142));
    ui.app.on_tick(now() + jiff::SignedDuration::from_secs(20));
    let why = "The login was rejected. The token may be wrong or expired. \
               Create a new one and log in again.";
    answer(&mut ui, 2, 142, Err(why));
    check("whole_story_failed", ui, "");
}

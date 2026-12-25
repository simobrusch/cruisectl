//! Comments and logged time in the demo.

use std::fs;

use rustix::process::Signal;

use super::home::Home;
use super::ui::Ui;

const WIDE: (u16, u16) = (140, 50);

/// The text of a story.
fn story(home: &Home, key: &str) -> Ui {
    read(home.open_sized(&["--demo"], WIDE.0, WIDE.1), key)
}

fn read(mut ui: Ui, key: &str) -> Ui {
    ui.wait_for(&["Needs you"]);
    ui.press("/");
    ui.wait_for(&["/"]);
    ui.press(&format!("{key}\r"));
    // The list fills step by step after the start.
    ui.wait_for(&["1 of "]);
    ui.press("\r");
    ui.wait_for(&["1 Overview"]);
    ui.press("2");
    ui.wait_for(&["Description"]);
    ui
}

#[test]
fn a_comment_and_time_reach_the_story() {
    let home = Home::new();
    let mut ui = story(&home, "PAY-142");

    ui.press("c");
    ui.wait_for(&["Comment on PAY-142", "everybody who sees the story"]);
    ui.press("Ask @jon\r");
    ui.press("about it.\x13");
    ui.wait_for(&["Send this comment to PAY-142?", "Gets a message: “Jonas"]);
    ui.answer("y");
    ui.wait_for(&["Your comment is on PAY-142."]);

    ui.press("T");
    ui.wait_for(&["Log time on PAY-142", "The remaining estimate goes down"]);
    ui.press("1h 30m\x13");
    ui.wait_for(&["Log 1h 30m on PAY-142"]);
    ui.answer("y");
    ui.wait_for(&["Logged 1h 30m on PAY-142."]);

    ui.press("G");
    ui.wait_for(&["Ask @Jonas", "about it."]);
    ui.command(":log");
    ui.wait_for(&["log 1h 30m", "comment"]);
    assert!(!ui.shows("about it."), "{}", ui.text());
    ui.quit();
}

/// The demo loses the first answer for this story.
#[test]
fn a_comment_whose_answer_gets_lost_is_found() {
    let home = Home::new();
    let mut ui = story(&home, "PAY-148");

    ui.press("c");
    ui.wait_for(&["Comment on PAY-148", "Who sees it"]);
    ui.press("Only once.\x13");
    ui.wait_for(&["Send this comment to PAY-148?"]);
    ui.answer("y");
    ui.wait_for(&["Not sent yet", "looking for it in Jira"]);
    ui.wait_until("nothing is unsent any more", |text| {
        text.contains("Only once.") && !text.contains("Not sent yet")
    });
    ui.press("G");
    let times = ui.text().matches("Only once.").count();
    assert_eq!(times, 1, "{}", ui.text());
    ui.quit();
}

#[test]
fn a_text_is_still_there_after_a_restart() {
    let home = Home::new();
    let mut ui = story(&home, "PAY-142");
    ui.press("c");
    ui.wait_for(&["Comment on PAY-142", "Who sees it"]);
    ui.press("Half a thought");
    ui.press("\x1b");
    ui.wait_for(&["Kept as a draft"]);
    ui.quit();

    let mut ui = home.open_sized(&["--demo"], WIDE.0, WIDE.1);
    ui.wait_for(&["1 comment or log entry isn't in Jira yet"]);
    ui.command(":unsent");
    ui.wait_for(&["Comment on PAY-142: Half a thought"]);
    ui.answer("1");
    ui.wait_for(&["Who sees it", "Half a thought"]);
    ui.press("\x1b");
    ui.wait_for(&["Kept as a draft"]);
    ui.quit();
}

/// As on a full disk: nothing can be written into the folder of the comments.
#[test]
fn a_text_that_no_disk_took_is_saved_once_there_is_room() {
    let home = Home::new();
    let mut ui = story(&home, "PAY-142");
    let folder = home.path().join(".local/share/cruisectl/demo/comments");
    fs::remove_dir_all(&folder).ok();
    fs::write(&folder, "").expect("in the way");
    ui.press("c");
    ui.wait_for(&["Comment on PAY-142", "Who sees it"]);
    ui.press("Half a thought");
    ui.wait_for(&["Half a thought"]);
    ui.press("\x1b");
    let failed = "Not saved. Open it in :unsent to try again: Could not save this";
    ui.wait_for(&[failed]);

    let open_and_close = |ui: &mut Ui| {
        ui.command(":unsent");
        ui.wait_for(&["Comment on PAY-142: Half a thought"]);
        ui.answer("1");
        ui.wait_for(&["Who sees it", "Half a thought"]);
        ui.press("\x1b");
    };
    open_and_close(&mut ui);
    ui.wait_for(&[failed]);
    fs::remove_file(&folder).expect("room");
    open_and_close(&mut ui);
    ui.wait_for(&["Kept as a draft"]);
    let kept = fs::read_dir(&folder).expect("the folder").count();
    assert_eq!(kept, 1, "it is on disk");
    ui.quit();
}

/// Nobody waits until the last words are on disk, but the next window tells of
/// them.
#[test]
fn the_next_window_tells_of_words_typed_just_before_the_end() {
    let home = Home::new();
    let mut ui = story(&home, "PAY-142");
    ui.press("c");
    ui.wait_for(&["Comment on PAY-142", "Who sees it"]);
    ui.press("Half a thought");
    ui.wait_for(&["Half a thought"]);
    ui.signal(Signal::TERM);
    ui.ended();

    let ui = home.open_sized(&["--demo"], WIDE.0, WIDE.1);
    ui.wait_for(&["1 comment or log entry isn't in Jira yet"]);
    ui.quit();
}

/// The day and time are those of the user, not those of Greenwich.
#[test]
fn logged_time_begins_in_the_users_time_zone() {
    let home = Home::new();
    let env = [home.env(), vec![("TZ", "Asia/Tokyo".to_string())]].concat();
    let ui = Ui::start(home.program(), &["--demo"], &env, WIDE.0, WIDE.1);
    let mut ui = read(ui, "PAY-142");
    ui.press("T");
    ui.wait_for(&["Log time on PAY-142", "The remaining estimate goes down"]);
    ui.press("1h\x13");
    ui.wait_for(&["Log 1h on"]);
    assert!(!ui.shows("in the future"), "{}", ui.text());
    ui.answer("n");
    ui.press("\x1b");
    ui.wait_for(&["Kept as a draft"]);
    ui.quit();
}

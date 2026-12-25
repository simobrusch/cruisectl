//! How much of an open story is read again, and how the parts come together.

use cruisectl::domain::*;
use cruisectl::protocol::ToUi;
use cruisectl::ui::app::Effect;
use jiff::Timestamp;

use super::detail_support::*;
use super::reading::*;
use super::support::*;

/// The comments with these numbers, of `total` in the source.
fn thread(numbers: std::ops::RangeInclusive<i64>, total: u64) -> StoryDetails {
    let comment = |number: i64| RichComment {
        id: number.to_string(),
        author: person("Jonas"),
        at: Timestamp::from_second(number).expect("a time"),
        text: vec![paragraph(&format!("Comment {number}."))],
        audience: None,
    };
    let comments: Vec<_> = numbers.map(comment).collect();
    StoryDetails {
        older_comments: total.saturating_sub(comments.len() as u64),
        comment_total: total,
        comments,
        ..whole(142)
    }
}

fn asks_for_all(ask: u64, number: u32) -> [Effect; 1] {
    asks_again(ask, number, None)
}

/// Without any comment.
fn empty() -> StoryDetails {
    StoryDetails {
        comments: Vec::new(),
        ..thread(1..=1, 0)
    }
}

fn failing(details: StoryDetails) -> StoryDetails {
    StoryDetails {
        comments_problem: Some("Jira didn't answer in time.".into()),
        ..details
    }
}

fn high(mut ui: Ui) -> Ui {
    ui.size = (80, 400);
    ui
}

#[test]
fn the_whole_story_is_only_read_every_5_minutes() {
    let mut ui = reading(thread(1..=3, 3));

    for (ask, seconds) in (2..=15).zip((20..).step_by(20)) {
        let effects = ui.app.on_tick(at(seconds));
        assert_eq!(effects, asks_again(ask, 142, Some(3)), "{seconds}");
        answer(&mut ui, ask, 142, Ok(thread(2..=3, 3)));
    }

    assert_eq!(ui.app.on_tick(at(300)), asks_for_all(16, 142));
    answer(&mut ui, 16, 142, Ok(thread(1..=3, 3)));
    let effects = ui.app.on_tick(at(320));
    assert_eq!(effects, asks_again(17, 142, Some(3)));
}

#[test]
fn older_comments_stay_when_only_the_newest_are_read() {
    let mut ui = high(reading(thread(1..=3, 5)));
    ui.app.on_tick(at(20));
    // One was deleted and one was added.
    answer(&mut ui, 2, 142, Ok(thread(3..=4, 5)));

    for number in 1..=4 {
        assert_eq!(ui.text().matches(&format!("Comment {number}.")).count(), 1);
    }
    assert!(ui.shows("the newest 4 of 5"), "{}", ui.text());
}

#[test]
fn the_place_stays_among_comments_of_the_same_time() {
    let mut story = thread(1..=3, 3);
    for comment in &mut story.comments {
        comment.at = ago(5);
    }
    let mut ui = high(reading(story.clone()));
    ui.keys("/Comment 3");
    ui.key(ENTER);
    let line = cursor(&ui);
    assert!(line.contains("Comment 3."), "{line}");
    ui.app.on_tick(at(20));

    let more = [paragraph("One more line."), paragraph("And another one.")];
    story.comments[0].text.extend(more);
    answer(&mut ui, 2, 142, Ok(story));

    assert_eq!(cursor(&ui), line);
}

#[test]
fn another_number_of_comments_brings_all_of_them() {
    let mut ui = high(reading(thread(1..=3, 3)));
    ui.app.on_tick(at(290));
    answer(&mut ui, 2, 142, Ok(thread(2..=3, 2)));

    assert!(!ui.shows("Comment 1."), "it was deleted");
    assert!(ui.shows("Comment 2.") && !ui.shows("the newest"));
    let effects = ui.app.on_tick(at(310));
    assert_eq!(effects, asks_again(3, 142, Some(2)), "that was the whole");
}

#[test]
fn comments_that_failed_are_mentioned() {
    let mut ui = high(reading(failing(empty())));
    let text = "! The comments are missing. Jira didn't answer in time.";
    assert!(ui.shows(text), "{}", ui.text());
    assert!(!ui.shows("No comments."), "nobody knows that");
    assert!(ui.shows("on the status page"), "the rest is there");

    // Sooner than usual, but not every time: it may be slow again.
    assert_eq!(ui.app.on_tick(at(59)), asks_again(2, 142, Some(0)));
    answer(&mut ui, 2, 142, Ok(failing(empty())));
    assert_eq!(ui.app.on_tick(at(80)), asks_for_all(3, 142));
    answer(&mut ui, 3, 142, Ok(thread(1..=3, 3)));
    assert!(
        ui.shows("Comment 1.") && !ui.shows("missing."),
        "{}",
        ui.text()
    );

    // Now there are older ones, which stay.
    ui.app.on_tick(at(100));
    answer(&mut ui, 4, 142, Ok(failing(empty())));
    assert!(ui.shows("Comment 1."), "{}", ui.text());
    let text = "! Some comments may be missing. Jira didn't answer in time.";
    assert!(ui.shows(text), "{}", ui.text());
    assert_eq!(ui.app.on_tick(at(120)), asks_again(5, 142, Some(3)));
}

#[test]
fn a_key_reads_the_whole_story_again() {
    let mut ui = reading(thread(1..=3, 3));

    assert_eq!(ui.keys("R"), []);
    assert_eq!(ui.bottom().trim(), "Reading PAY-142 again.");
    assert_eq!(ui.app.on_tick(at(1)), asks_for_all(2, 142));
    assert!(ui.shows("Updating..."), "{}", ui.text());
    ui.keys("RRR");
    assert_eq!(ui.app.on_tick(at(2)), [], "it is on its way already");
    answer(&mut ui, 2, 142, Ok(thread(1..=3, 3)));

    // It takes the place of a smaller question.
    assert_eq!(ui.app.on_tick(at(21)), asks_again(3, 142, Some(3)));
    ui.keys("R");
    assert_eq!(ui.app.on_tick(at(22)), asks_for_all(4, 142));
}

#[test]
fn the_key_says_why_it_does_nothing() {
    let mut run = detail(snapshot(), ItemRef::Run(2));
    run.keys("R");
    assert_eq!(
        run.bottom().trim(),
        "Only stories can be read again so far."
    );

    let mut board = Ui::demo();
    board.command(":board");
    board.keys("R");
    let text = "Use this in the details of a story.";
    assert_eq!(board.bottom().trim(), text);

    let mut ui = reading(whole(142));
    ui.app.on_disconnect();
    ui.keys("jR");
    assert!(ui.bottom().contains("The engine isn't running."));
}

#[test]
fn the_key_is_listed_where_it_helps() {
    let mut ui = reading(whole(142));
    assert!(!ui.shows("R Reload"), "nothing is missing");
    ui.app.on_tick(at(20));
    answer(&mut ui, 2, 142, Err("You're offline."));
    assert!(ui.shows("R Reload"), "{}", ui.text());
    let mut ui = reading(failing(whole(142)));
    assert!(ui.shows("R Reload"), "{}", ui.text());
    ui.keys("?");
    ui.size = (160, 100);
    assert!(ui.shows("Read the story again"), "{}", ui.text());
}

#[test]
fn a_story_without_its_comments_looks_right() {
    let mut ui = reading(failing(empty()));
    ui.size = (80, 24);
    ui.keys("G");
    insta::assert_snapshot!("comments_missing_80x24", ui.text());
}

/// Such as for a token that may not read stories.
#[test]
fn a_story_that_nobody_may_read_is_only_asked_for_by_hand() {
    let mut ui = loading(142);
    let refuse = |ui: &mut Ui, ask| {
        ui.app.on_message(ToUi::Details {
            ask,
            key: key(142),
            answer: Err(Unread {
                why: "The token lacks a scope.".into(),
                is_final: true,
            }),
        });
    };
    refuse(&mut ui, 1);
    let text = "! Only the short text is here. The token lacks a scope.";
    assert!(ui.shows(text), "{}", ui.text());
    for seconds in [20, 300, 3600] {
        assert_eq!(ui.app.on_tick(at(seconds)), [], "{seconds}");
    }

    ui.keys("R");
    assert_eq!(ui.app.on_tick(at(3601)), asks_for_all(2, 142));
    refuse(&mut ui, 2);
    assert_eq!(ui.app.on_tick(at(3700)), []);

    ui.key(ESC);
    ui.key(ENTER);
    assert_eq!(ui.app.on_tick(at(3701)), asks_for_all(3, 142));
    answer(&mut ui, 3, 142, Ok(thread(1..=3, 3)));
    let effects = ui.app.on_tick(at(3721));
    assert_eq!(effects, asks_again(4, 142, Some(3)), "now it goes on");
}

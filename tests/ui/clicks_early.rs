//! Clicks that were read just before a frame and are handled after it. They
//! were meant for the frame before.

use crossterm::event::{KeyCode, MouseEventKind};
use cruisectl::domain::*;
use cruisectl::ui::app::Effect;

use super::choosing::{TWO, ways};
use super::clicks_timing::{draw_at, milliseconds};
use super::detail_support::show;
use super::lists::{cursor_row, open, with_log};
use super::reading::{answer, key, loading, paragraph, plain, reading, whole};
use super::support::*;
use super::way_back::{asked, follow};

/// Draws at 1000 ms, does something, draws at 1050 ms, and clicks with a time
/// between the two frames.
fn early(
    ui: &mut Ui,
    kind: MouseEventKind,
    place: (u16, u16),
    between: impl FnOnce(&mut Ui),
) -> Vec<Effect> {
    draw_at(ui, now() + milliseconds(1000));
    between(ui);
    draw_at(ui, now() + milliseconds(1050));
    ui.blind_mouse(kind, place, 1040)
}

fn nothing(_: &mut Ui) {}

fn backlog() -> Ui {
    let mut ui = open(":backlog", snapshot());
    ui.size = (160, 45);
    ui
}

/// The text of a story arrives right after it opened.
#[test]
fn an_early_click_on_back_goes_back_once() {
    let mut ui = loading(142);
    let place = ui.place_of("Esc Back");
    early(&mut ui, LEFT, place, |ui| {
        answer(ui, 1, 142, Ok(whole(142)));
    });
    assert!(!ui.shows("1 Overview"), "{}", ui.text());

    // The list has a filter, which a second click must not clear.
    let mut ui = open(":backlog", snapshot());
    ui.command("/PAY-1");
    ui.double_click("PAY-142");
    let place = ui.place_of("Esc Back");
    draw_at(&ui, now() + milliseconds(9000));
    draw_at(&ui, now() + milliseconds(9050));
    ui.blind_mouse(LEFT, place, 9040);
    ui.blind_mouse(LEFT, place, 9045);
    assert!(ui.shows("Filter: PAY-1"), "{}", ui.text());
}

#[test]
fn an_early_click_counts_if_both_frames_show_the_same() {
    let mut ui = backlog();
    let place = ui.place_of("PAY-151");
    early(&mut ui, LEFT, place, nothing);
    assert!(cursor_row(&ui).contains("PAY-151"), "{}", ui.text());

    let mut ui = backlog();
    let place = ui.place_of("PAY-151");
    early(&mut ui, RIGHT, place, nothing);
    assert!(ui.shows("Type a command ("), "{}", ui.text());

    let mut ui = backlog();
    let place = ui.place_of("J Rank down");
    assert_eq!(early(&mut ui, LEFT, place, nothing).len(), 1);
}

type Between<'a> = (&'a str, &'a str, &'a dyn Fn(&mut Ui));

#[test]
fn an_early_click_does_nothing_if_something_else_came() {
    let next = |ui: &mut Ui| {
        ui.app.on_key(KeyCode::Char('j').into(), now());
    };
    let cases: [Between; 8] = [
        ("another plan", "J Rank down", &next),
        ("another story to open", "Enter Open", &next),
        ("another story for the list", "…", &next),
        ("new data", "PAY-151", &|ui| show(ui, snapshot())),
        ("new data", "Backlog", &|ui| show(ui, snapshot())),
        ("a dialog", "PAY-151", &|ui| ui.app.on_message(asks(1))),
        ("another size", "PAY-151", &|ui| ui.app.on_resize()),
        ("another screen", "PAY-151", &|ui| {
            for key in ":board\r".chars() {
                let key = if key == '\r' {
                    ENTER
                } else {
                    KeyCode::Char(key)
                };
                ui.app.on_key(key.into(), now());
            }
        }),
    ];
    for (name, text, between) in cases {
        for kind in [LEFT, RIGHT] {
            let start = || {
                let mut ui = backlog();
                if text == "…" {
                    ui.size = (80, 45);
                }
                // Not the first row, where the header has other hints.
                assert_eq!(ui.keys("jjJ").len(), 1);
                ui
            };
            let (mut ui, mut other) = (start(), start());
            let place = ui.place_of(text);
            assert_eq!(early(&mut ui, kind, place, between), [], "{name}");
            between(&mut other);
            assert_eq!(ui.text(), other.text(), "{name}");
        }
    }
}

/// The list scrolled, so another row is there.
#[test]
fn an_early_click_does_nothing_on_another_row() {
    let mut ui = open(":backlog", long());
    let place = ui.place_of("PAY-151");
    early(&mut ui, LEFT, place, |ui| {
        ui.keys("G");
    });
    let last = cursor_row(&ui);
    ui.keys("G");
    assert_eq!(cursor_row(&ui), last);
}

/// Both questions have their yes at the same place.
#[test]
fn an_early_yes_is_not_for_the_next_question() {
    let mut ui = two_on_their_way();
    ui.app.on_message(asks(1));
    ui.app.on_message(asks(2));
    let place = ui.place_of("y Yes");
    let mut sent = Vec::new();
    draw_at(&ui, now() + milliseconds(1000));
    sent.extend(ui.blind_mouse(LEFT, place, 1010));
    draw_at(&ui, now() + milliseconds(1050));
    sent.extend(ui.blind_mouse(LEFT, place, 1040));
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(ui.shows("Question 2?"), "{}", ui.text());

    // A question that was there long enough takes an early answer.
    let mut ui = two_on_their_way();
    ui.app.on_message(asks(1));
    let place = ui.place_of("y Yes");
    assert_eq!(early(&mut ui, LEFT, place, nothing).len(), 1);
}

/// Both ask the same, but the second one has just come.
#[test]
fn an_early_click_selects_nothing_in_the_next_dialog() {
    let start = || {
        let mut ui = two_on_their_way();
        ui.app.on_message(ways(1, &TWO));
        ui.app.on_message(ways(2, &TWO));
        ui
    };
    let answer = |ui: &mut Ui| {
        let effects = ui
            .app
            .on_key(KeyCode::Char('1').into(), now() + milliseconds(1030));
        assert_eq!(effects.len(), 1);
    };
    let (mut ui, mut other) = (start(), start());
    let place = ui.place_of("Skip the review");
    early(&mut ui, LEFT, place, answer);
    other.text();
    answer(&mut other);
    assert_eq!(ui.text(), other.text());
}

/// The way back leads to a story with the same line at the same place.
#[test]
fn an_early_click_on_a_row_is_not_for_another_story() {
    let same = |links: Vec<Linked>| StoryDetails {
        description: vec![paragraph("The same.")],
        links,
        ..whole(142)
    };
    let start = || {
        let mut ui = open(":backlog", snapshot());
        ui.size = (80, 60);
        ui.double_click("PAY-142");
        for number in [142, 151] {
            ui.keys("2");
            let (ask, _) = asked(&mut ui, 0).expect("a question");
            let link = Linked {
                relation: "blocks".into(),
                key: key(151),
                title: "Linked".into(),
                status: "To Do".into(),
            };
            answer(&mut ui, ask, number, Ok(same(vec![link])));
            if number == 142 {
                follow(&mut ui, 151);
            }
        }
        ui
    };
    let back = |ui: &mut Ui| {
        ui.app.on_key(ESC.into(), now());
    };
    let (mut ui, mut other) = (start(), start());
    let place = ui.place_of("The same.");
    early(&mut ui, LEFT, place, back);
    back(&mut other);
    assert_eq!(other.place_of("The same."), place);
    assert_eq!(ui.text(), other.text());
}

#[test]
fn a_click_from_before_both_frames_does_nothing() {
    for (time, counts) in [(999, false), (1000, true)] {
        let mut ui = backlog();
        let place = ui.place_of("PAY-151");
        draw_at(&ui, now() + milliseconds(1000));
        draw_at(&ui, now() + milliseconds(1050));
        ui.blind_mouse(LEFT, place, time);
        assert_eq!(cursor_row(&ui).contains("PAY-151"), counts, "{time}");
    }
}

/// A dropped click came between them.
#[test]
fn an_early_click_that_does_nothing_parts_two_others() {
    let mut ui = backlog();
    let place = ui.place_of("PAY-151");
    draw_at(&ui, now() + milliseconds(1000));
    draw_at(&ui, now() + milliseconds(1000));
    ui.blind_mouse(LEFT, place, 1010);
    ui.blind_mouse(LEFT, place, 990);
    ui.blind_mouse(LEFT, place, 1020);
    assert!(!ui.shows("1 Overview"), "{}", ui.text());
}

/// The first click causes a frame, and the second one can be read just before
/// that.
#[test]
fn a_double_click_counts_across_its_own_frame() {
    let second = |ui: &mut Ui, place| {
        ui.blind_mouse(LEFT, place, 1000);
        draw_at(ui, now() + milliseconds(1050));
        ui.blind_mouse(LEFT, place, 1040)
    };
    let mut ui = backlog();
    let place = ui.place_of("PAY-151");
    second(&mut ui, place);
    assert!(ui.shows("1 Overview"), "{}", ui.text());

    let linked = StoryDetails {
        description: vec![Block::Paragraph(vec![Span {
            link: Some("https://shop.example/browse/PAY-1".into()),
            ..plain("The plan")
        }])],
        ..whole(142)
    };
    let mut ui = reading(linked);
    ui.app = ui.app.with_site(Some("shop.example".into()));
    let place = ui.place_of("The plan");
    assert_eq!(second(&mut ui, place).len(), 1);
}

/// The selected entry of the log takes more lines, so the first click moves
/// the rows below it.
#[test]
fn a_double_click_on_a_row_that_moves_counts_across_its_own_frame() {
    let start = || {
        let mut data = with_log(snapshot());
        data.log[0].result = "Jira needs one more approval first. ".repeat(6);
        let mut ui = open(":log", data);
        ui.keys("gg");
        let place = ui.place_of("PAY-158");
        ui.blind_mouse(LEFT, place, 1000);
        (ui, place)
    };
    let (ui, place) = start();
    assert_ne!(ui.place_of("PAY-158"), place, "{}", ui.text());

    let (mut ui, place) = start();
    draw_at(&ui, now() + milliseconds(1050));
    ui.blind_mouse(LEFT, place, 1040);
    assert!(ui.shows("1 Overview"), "{}", ui.text());
}

#[test]
fn an_early_second_click_repeats_no_change() {
    for text in ["J Rank down", "v Select several items", "Enter Open"] {
        let mut ui = backlog();
        ui.click("PAY-151");
        let place = ui.place_of(text);
        ui.blind_mouse(LEFT, place, 9000);
        draw_at(&ui, now() + milliseconds(9050));
        assert_eq!(ui.blind_mouse(LEFT, place, 9040), [], "{text}");
        let is_open = ui.shows("1 Overview");
        assert_eq!(is_open, text == "Enter Open", "{}", ui.text());
    }
}

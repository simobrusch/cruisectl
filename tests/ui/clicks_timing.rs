//! Clicks that come too soon, too late or twice.

use crossterm::event::MouseEvent;
use cruisectl::domain::*;
use cruisectl::protocol::{ActionOutcome, ToEngine};
use cruisectl::ui::app::Effect;
use jiff::{SignedDuration, Timestamp};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

use super::choosing::{TWO, field, needs, ways};
use super::detail_support::{detail, show, story, two_prs, with};
use super::lists::{cursor_row, open};
use super::reading::{answer, paragraph, reading, whole};
use super::support::*;

const CHANGED: &str = " This has changed, so nothing was done.";

/// Clicks at this time, whenever the last frame was.
fn click_at(ui: &mut Ui, (column, row): (u16, u16), at: Timestamp) -> Vec<Effect> {
    let event = MouseEvent {
        kind: LEFT,
        column,
        row,
        modifiers: crossterm::event::KeyModifiers::NONE,
    };
    ui.app.on_mouse(event, at)
}

pub fn draw_at(ui: &Ui, at: Timestamp) {
    let (width, height) = ui.size;
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("a terminal");
    terminal
        .draw(|frame| ui.app.draw(frame, at))
        .expect("a frame");
}

pub fn milliseconds(count: i64) -> SignedDuration {
    SignedDuration::from_millis(count)
}

/// The key counts at once, but the pointer may just have been there.
#[test]
fn a_click_on_no_or_close_waits_as_well() {
    let question = || {
        let mut ui = two_on_their_way();
        ui.app.on_message(asks(1));
        ui
    };
    let choice = || {
        let mut ui = two_on_their_way();
        ui.app.on_message(ways(1, &TWO));
        ui
    };
    let text = || {
        let mut ui = two_on_their_way();
        ui.app.on_message(needs(1, vec![field("Reason", &[])]));
        ui
    };
    let address = || {
        let mut ui = Ui::demo();
        ui.app.on_no_browser("https://shop.example/browse/PAY-1");
        ui
    };
    let menu = || {
        let mut ui = open(":backlog", snapshot());
        ui.right_click("PAY-151");
        ui
    };
    let all: [(&dyn Fn() -> Ui, &str); 5] = [
        (&question, "n No"),
        (&choice, "Esc Cancel"),
        (&text, "Esc Cancel"),
        (&address, "Esc Close"),
        (&menu, "Esc Close"),
    ];
    for (make, answer) in all {
        for (after, closes) in [(0, false), (399, false), (400, true)] {
            let mut ui = make();
            let place = ui.place_of(answer);
            ui.blind_mouse(LEFT, place, after);
            assert_eq!(!ui.shows(answer), closes, "{answer} after {after} ms");
        }
        let mut ui = make();
        ui.key_after(0, ESC);
        assert!(!ui.shows(answer), "{answer}: the key counts at once");
    }
}

#[test]
fn a_question_counts_from_its_first_frame() {
    let mut ui = two_on_their_way();
    ui.app.on_message(asks(1));
    let place = ui.place_of("y Yes");
    draw_at(&ui, now() + milliseconds(300));
    assert_eq!(click_at(&mut ui, place, now() + milliseconds(400)).len(), 1);
}

/// It waited behind the message that brought the question.
#[test]
fn a_click_from_before_a_frame_is_not_for_it() {
    let mut ui = two_on_their_way();
    ui.app.on_message(asks(1));
    let place = ui.place_of("y Yes");
    for before in [1, 900] {
        let at = now() - milliseconds(before);
        assert_eq!(click_at(&mut ui, place, at), [], "{before} ms before");
    }

    let mut ui = open(":backlog", snapshot());
    let (before, place) = (cursor_row(&ui), ui.place_of("PAY-151"));
    click_at(&mut ui, place, now() - milliseconds(1));
    assert_eq!(cursor_row(&ui), before);

    // A clock that was set back must not lock everything.
    click_at(&mut ui, place, now() - SignedDuration::from_hours(1));
    assert!(cursor_row(&ui).contains("PAY-151"), "{}", ui.text());
}

#[test]
fn a_new_size_makes_the_old_places_worthless() {
    let mut ui = open(":backlog", snapshot());
    let (before, place) = (cursor_row(&ui), ui.place_of("PAY-151"));
    ui.app.on_resize();
    ui.blind_mouse(LEFT, place, 1000);
    assert_eq!(cursor_row(&ui), before);
    ui.mouse(LEFT, place);
    assert!(cursor_row(&ui).contains("PAY-151"), "{}", ui.text());
}

#[test]
fn without_the_mouse_no_click_counts() {
    use crossterm::event::MouseEventKind::ScrollDown;
    let mut ui = open(":backlog", long());
    ui.app = ui.app.with_mouse(false);
    let (before, place) = (ui.text(), ui.place_of("PAY-151"));
    for kind in [LEFT, LEFT, RIGHT, ScrollDown] {
        assert_eq!(ui.mouse(kind, place), []);
        assert_eq!(ui.text(), before, "{kind:?}");
    }
}

/// Otherwise a double click would move the card by two columns.
#[test]
fn a_second_click_on_a_change_is_dropped() {
    let start = || {
        let mut ui = open(":board", snapshot());
        ui.size = (160, 45);
        ui
    };
    let mut ui = start();
    let place = ui.place_of("L Card right");
    assert_eq!(ui.blind_mouse(LEFT, place, 1000).len(), 1);
    // The board shows the move at once, so the next one would be another.
    let mut data = snapshot();
    let next = data.columns[1].statuses[0].clone();
    data.stories
        .iter_mut()
        .find(|story| story.key.0 == "PAY-155")
        .expect("the current one")
        .status
        .id = next;
    show(&mut ui, data);
    let place = ui.place_of("L Card right");
    assert_eq!(ui.blind_mouse(LEFT, place, 1400), []);
    assert_eq!(
        ui.bottom(),
        " The second click came too soon, so it did nothing."
    );
    assert_eq!(ui.blind_mouse(LEFT, place, 1401).len(), 1);

    // Another command is no second click.
    let mut ui = open(":backlog", snapshot());
    ui.size = (160, 45);
    ui.click("PAY-151");
    let [down, up] = ["J Rank down", "K Rank up"].map(|text| ui.place_of(text));
    assert_eq!(ui.blind_mouse(LEFT, down, 9000).len(), 1);
    ui.buffer();
    assert_eq!(ui.blind_mouse(LEFT, up, 9100).len(), 1);
}

/// What was under the pointer moves on with each click.
#[test]
fn quick_clicks_on_a_hint_at_hidden_cards_all_count() {
    let mut ui = open(":board", long());
    let place = ui.place_of("below");
    let above = |ui: &Ui| {
        let line = ui.lines()[22].clone();
        line.trim().trim_start_matches("↑ ").chars().next()
    };
    for (count, time) in [('1', 1000), ('2', 1100), ('3', 1200)] {
        ui.blind_mouse(LEFT, place, time);
        assert_eq!(above(&ui), Some(count), "{}", ui.text());
        assert_eq!(ui.place_of("below"), place);
    }
    assert!(!ui.shows("1 Overview"));

    let place = ui.place_of("above");
    ui.blind_mouse(LEFT, place, 2000);
    assert_eq!(ui.place_of("above"), place, "{}", ui.text());
}

/// The engine can answer an older action at any time.
#[test]
fn news_between_two_clicks_do_not_part_them() {
    let start = || {
        let mut ui = open(":backlog", snapshot());
        assert_eq!(ui.keys("J").len(), 1);
        let place = ui.place_of("PAY-151");
        ui.blind_mouse(LEFT, place, 1000);
        (ui, place)
    };
    let news = [
        ActionOutcome::Done("Ranked PAY-155.".into()),
        ActionOutcome::Done(String::new()),
        ActionOutcome::Failed("Jira said no.".into()),
    ];
    for outcome_of in news {
        let (mut ui, place) = start();
        ui.app.on_message(outcome(1, outcome_of.clone()));
        ui.buffer();
        ui.blind_mouse(LEFT, place, 1100);
        assert!(ui.shows("1 Overview"), "{outcome_of:?}\n{}", ui.text());
    }

    // New data can put something else under the pointer.
    let (mut ui, place) = start();
    show(&mut ui, snapshot());
    ui.blind_mouse(LEFT, place, 1100);
    assert!(!ui.shows("1 Overview"), "{}", ui.text());
}

/// A dialog covers what was clicked first.
#[test]
fn a_dialog_between_two_clicks_parts_them() {
    let start = || {
        let mut ui = open(":backlog", snapshot());
        assert_eq!(ui.keys("J").len(), 1);
        ui
    };
    let mut ui = start();
    ui.app.on_message(ways(1, &TWO));
    let place = ui.place_of("Skip the review");

    let mut ui = start();
    ui.blind_mouse(LEFT, place, 1000);
    ui.app.on_message(ways(1, &TWO));
    ui.buffer();
    ui.blind_mouse(LEFT, place, 1100);
    assert!(ui.shows("▌2  Skip the review"), "{}", ui.text());
}

type Act<'a> = &'a dyn Fn(&mut Ui) -> Vec<Effect>;

#[test]
fn a_click_that_fills_in_shutdown_makes_it_ask() {
    let stop = [Effect::Send(ToEngine::Shutdown)];
    let from_help = |ui: &mut Ui| {
        ui.size = (160, 45);
        ui.keys("?");
        ui.click(":shutdown");
        ui.key(ENTER)
    };
    let completed = |ui: &mut Ui| {
        ui.keys(":s");
        ui.click("shutdown");
        ui.key(ENTER)
    };
    let run = |ui: &mut Ui| {
        ui.keys(":shutdown");
        ui.click("Enter Run")
    };
    let all: [(&str, Act); 3] = [
        ("help", &from_help),
        ("completion", &completed),
        ("run", &run),
    ];
    for (name, act) in all {
        let mut ui = Ui::demo();
        assert_eq!(act(&mut ui), [], "{name}");
        assert!(ui.shows("Stop the engine?"), "{name}\n{}", ui.text());
        assert_eq!(ui.keys("y"), stop, "{name}");
    }
    assert_eq!(Ui::demo().command(":shutdown"), stop, "typed");
}

fn moved(id: u64) -> cruisectl::protocol::ToUi {
    outcome(
        id,
        ActionOutcome::Done("Moved PAY-158 to In Progress.".into()),
    )
}

/// A card was moved with the key.
fn after_a_move() -> Ui {
    let mut ui = open(":board", snapshot());
    ui.size = (160, 45);
    ui.click("PAY-158");
    assert_eq!(ui.keys("L").len(), 1);
    ui
}

/// Only the engine knows what an undo would take back.
#[test]
fn a_change_offers_no_undo() {
    let mut ui = after_a_move();
    ui.app.on_message(moved(1));
    assert_eq!(ui.bottom(), " Moved PAY-158 to In Progress.");
    ui.right_click("PAY-155");
    assert!(ui.shows("Card right ("), "{}", ui.text());
    assert!(!ui.shows("Undo"), "{}", ui.text());
}

#[test]
fn undo_in_the_help_says_what_to_do() {
    let mut ui = Ui::demo();
    ui.size = (160, 45);
    ui.keys("?");
    assert_eq!(ui.click("Undo"), []);
    assert_eq!(ui.bottom(), " Press u to undo the latest change.");
}

#[test]
fn an_action_for_a_row_that_is_gone_does_nothing() {
    let of = |text: &str| StoryDetails {
        description: vec![Block::Paragraph(vec![Span {
            link: Some("https://shop.example/browse/PAY-1".into()),
            ..super::reading::plain(text)
        }])],
        ..whole(142)
    };
    let mut ui = reading(of("The plan"));
    ui.app = ui.app.with_site(Some("shop.example".into()));
    ui.app.on_tick(super::reading::at(20));
    ui.right_click("The plan");
    answer(&mut ui, 2, 142, Ok(of("Something else")));

    assert_eq!(ui.click("Open (Enter)"), []);

    assert_eq!(ui.bottom(), CHANGED);
    // What isn't about the row still works.
    let mut ui = reading(of("The plan"));
    ui.app.on_tick(super::reading::at(20));
    ui.right_click("The plan");
    let other = StoryDetails {
        description: vec![paragraph("Something else")],
        ..whole(142)
    };
    answer(&mut ui, 2, 142, Ok(other));
    ui.click("Next tab (Tab)");
    assert_ne!(ui.bottom(), CHANGED);
}

#[test]
fn an_action_for_another_pull_request_or_tab_does_nothing() {
    let mut ui = detail(two_prs(), story(142));
    ui.keys("4");
    let shown = ui.lines()[7].clone();
    ui.mouse(RIGHT, (12, 12));
    assert!(ui.shows("Next tab ("), "{}", ui.text());
    let mut data = two_prs();
    let gone = data
        .prs
        .iter()
        .position(|pr| shown.contains(&format!("#{} ", pr.id.number)));
    data.prs.remove(gone.expect("the pull request"));
    show(&mut ui, data);
    ui.click("Next tab (");
    assert_eq!(ui.bottom(), CHANGED);

    let mut ui = detail(snapshot(), story(142));
    ui.keys("4");
    ui.mouse(RIGHT, (12, 12));
    show(&mut ui, with(|s| s.prs.clear()));
    ui.click("Next tab (");
    assert_eq!(ui.bottom(), CHANGED);
}

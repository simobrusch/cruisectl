//! `:queue`, the list of all works of agents.

use cruisectl::domain::work::{Change, Hold, LeftOver, Phase, WorkRequest};
use cruisectl::domain::{JiraAccount, Snapshot};
use cruisectl::protocol::ActionOutcome;

use super::detail_support::{ago, open_tab, show};
use super::support::*;
use super::works_support::*;

fn opened(s: Snapshot) -> Ui {
    let mut ui = Ui::showing(s);
    ui.command(":queue");
    ui
}

fn rows(ui: &Ui) -> Vec<String> {
    let lines = ui.lines();
    lines[4..lines.len() - 1].to_vec()
}

/// The number of the row with this text.
fn row_of(ui: &Ui, text: &str) -> usize {
    let row = rows(ui).iter().position(|row| row.contains(text));
    row.unwrap_or_else(|| panic!("no {text:?} in\n{}", ui.text()))
}

fn go_to(ui: &mut Ui, story: &str) {
    ui.click(story);
}

#[test]
fn works_are_listed_by_what_they_need() {
    let mut ui = opened(queue());
    ui.size = (80, 40);

    let order = [
        "Needs you",
        "PAY-133",
        "At work",
        "PAY-151",
        "Waits to begin",
        "PAY-155",
        "PAY-157",
        "PAY-158",
        "With the team",
        "PAY-142",
        "Ended",
        "PAY-148",
        "PAY-139",
    ];
    let places: Vec<usize> = order.iter().map(|text| row_of(&ui, text)).collect();
    assert!(places.is_sorted(), "{}", ui.text());
    assert!(
        rows(&ui)[row_of(&ui, "PAY-133")].contains("asks you"),
        "{}",
        ui.text()
    );
    assert!(
        rows(&ui)[row_of(&ui, "PAY-148")].contains("merged"),
        "{}",
        ui.text()
    );
}

/// It doesn't begin by itself, so moving it would change nothing.
#[test]
fn a_waiting_work_with_trouble_is_listed_only_once() {
    let mut s = queue();
    works_in(&mut s)[2].trouble = Some("The disk is full.".into());
    let mut ui = opened(s);
    ui.size = (80, 40);

    let places = |ui: &Ui| {
        let rows = rows(ui);
        let found = rows.iter().enumerate();
        let found = found.filter(|(_, row)| row.contains("PAY-155"));
        found.map(|(place, _)| place).collect::<Vec<_>>()
    };
    assert_eq!(places(&ui).len(), 1, "{}", ui.text());
    assert!(places(&ui)[0] < row_of(&ui, "At work"), "{}", ui.text());
}

#[test]
fn the_question_of_the_row_with_the_cursor_is_below_the_list() {
    let ui = opened(queue());
    assert!(
        ui.shows("The tests failed 3 times in a row."),
        "{}",
        ui.text()
    );
}

#[test]
fn enter_opens_the_work() {
    let mut ui = opened(queue());
    ui.key(ENTER);
    assert_eq!(open_tab(&ui), "3 Agent", "{}", ui.text());
    assert!(ui.shows("PAY-133"), "{}", ui.text());
}

#[test]
fn a_work_changes_its_place_with_a_key_and_with_the_mouse() {
    let moved = |effects: &[_], number, place| {
        let work = id(number);
        assert_eq!(asked_once(effects).1, WorkRequest::Move { work, place });
    };
    let mut ui = opened(queue());
    ui.size = (120, 40);
    go_to(&mut ui, "PAY-155");
    let effects = ui.keys("J");
    moved(&effects, 3, 1);
    ui.app.on_message(outcome(
        asked_once(&effects).0,
        ActionOutcome::Done(String::new()),
    ));

    go_to(&mut ui, "PAY-158");
    let effects = ui.click("K ");
    moved(&effects, 1, 1);
}

#[test]
fn a_second_move_waits_for_the_first_one() {
    let mut ui = opened(queue());
    go_to(&mut ui, "PAY-155");
    let effects = ui.keys("JJ");
    let (number, _) = asked_once(&effects);
    ui.app.on_message(failed(number, "The disk is full."));

    assert!(ui.bottom().contains("The disk is full."), "{}", ui.text());
    assert_eq!(asked_for(&ui.keys("J")).len(), 1);
}

#[test]
fn nothing_moves_beyond_the_ends_or_out_of_its_group() {
    let mut ui = opened(queue());
    for (story, key) in [("PAY-155", "K"), ("PAY-158", "J"), ("PAY-151", "J")] {
        go_to(&mut ui, story);
        assert_eq!(asked_for(&ui.keys(key)), [], "{story}");
        assert!(!ui.bottom().trim().is_empty(), "{story}");
        ui.key(ESC);
    }
}

/// Otherwise nothing would seem to happen.
#[test]
fn a_filtered_list_moves_a_work_past_those_that_it_shows() {
    let mut s = queue();
    works_in(&mut s)[4].repo = "shop/web".into();
    let mut ui = opened(s);
    ui.keys("/billing");
    ui.key(ENTER);
    go_to(&mut ui, "PAY-155");
    let (_, request) = asked_once(&ui.keys("J"));
    assert_eq!(
        request,
        WorkRequest::Move {
            work: id(3),
            place: 2
        }
    );
}

#[test]
fn works_of_other_sites_are_there_too() {
    let mut s = queue();
    works_in(&mut s)[3].account = Some(JiraAccount {
        site: "other.example.com".into(),
        email: "me@example.com".into(),
        board: 1,
    });
    let mut ui = opened(s);
    ui.size = (120, 40);
    assert!(ui.shows("PAY-133 at other.example.com"), "{}", ui.text());
    // The story of that key on this site is another one.
    let row = rows(&ui).swap_remove(row_of(&ui, "PAY-133"));
    assert!(row.contains("feat/PAY-133"), "{row}");
    ui.key(ENTER);
    assert!(ui.shows("The tests failed 3 times"), "{}", ui.text());
    assert!(!ui.shows("2 Story"), "{}", ui.text());
}

#[test]
fn what_isnt_known_is_not_called_empty() {
    let none = "No agent builds a story by itself.";
    assert!(opened(showing_works(real_snapshot(), &[])).shows(none));

    let ui = opened(Snapshot {
        works: None,
        ..real_snapshot()
    });
    assert!(!ui.shows(none), "{}", ui.text());
    assert!(ui.shows("It isn't known yet"), "{}", ui.text());

    let mut ui = Ui::demo();
    show(
        &mut ui,
        Snapshot {
            works: None,
            ..snapshot()
        },
    );
    ui.command(":queue");
    assert!(
        ui.shows("In a demo, no agent builds a story by itself."),
        "{}",
        ui.text()
    );
}

#[test]
fn news_keep_the_cursor_on_its_work() {
    let mut ui = opened(queue());
    go_to(&mut ui, "PAY-157");
    let mut s = queue();
    works_in(&mut s)[4].phase = Phase::Checking;
    works_in(&mut s)[4].hold = Some(Hold::Paused);
    works_in(&mut s)[4].place = None;
    show(&mut ui, s);
    ui.key(ENTER);
    assert!(ui.shows("PAY-157"), "{}", ui.text());
    assert!(ui.shows("Paused."), "{}", ui.text());
}

#[test]
fn the_header_leads_to_the_queue_once_there_is_a_work() {
    let mut ui = Ui::showing(queue());
    ui.click(" Queue ");
    assert!(ui.shows("Waits to begin"), "{}", ui.text());

    let mut ui = Ui::showing(real_snapshot());
    assert!(!ui.shows(" Queue "), "{}", ui.text());
    ui.command(":queue");
    assert!(ui.shows(" Queue "), "{}", ui.text());
}

#[test]
fn how_the_queue_looks() {
    for (width, height) in [(80, 24), (160, 45)] {
        let mut s = queue();
        for (work, minutes) in works_in(&mut s)
            .iter_mut()
            .zip([3, 8, 50, 130, 12, 200, 900, 4000])
        {
            work.since = ago(minutes);
            work.spent = spent(Some(1_230_000), true);
        }
        let mut ui = opened(s);
        ui.size = (width, height);
        insta::assert_snapshot!(format!("queue_{width}x{height}"), ui.text());
    }
}

/// Otherwise nothing could be moved any more after a lost connection.
#[test]
fn after_the_engine_was_gone_a_work_can_be_moved_again() {
    let mut ui = opened(queue());
    go_to(&mut ui, "PAY-157");
    asked_once(&ui.keys("K"));
    assert_eq!(asked_for(&ui.keys("K")), [], "the first one is on its way");
    ui.app.on_disconnect();
    ui.app.on_message(same_version());
    show(&mut ui, queue());
    asked_once(&ui.keys("K"));
}

#[test]
fn an_ended_work_says_what_it_has_left_behind() {
    let mut s = queue();
    works_in(&mut s)[7].left = Some(LeftOver {
        change: Change::Yes,
        ..LeftOver::default()
    });
    let mut ui = opened(s);
    ui.size = (120, 40);
    go_to(&mut ui, "PAY-139");
    assert!(
        ui.shows("Left behind: uncommitted changes"),
        "{}",
        ui.text()
    );
    go_to(&mut ui, "PAY-148");
    assert!(!ui.shows("Left behind"), "{}", ui.text());
}

//! Dragging stories: a card to another column, and a story of the backlog to
//! another place or into another sprint. Each drop sends what a key sends.

use crossterm::event::{KeyCode, MouseButton, MouseEventKind};
use cruisectl::domain::{Action, BoardKind, Denied, JiraAccount, Right, Snapshot, UnsavedStage};
use cruisectl::protocol::{ActionOutcome, ToUi};
use cruisectl::ui::app::Effect;
use insta::assert_snapshot;
use jiff::SignedDuration;

use super::backlog::{backlog, set_sprint};
use super::kanban::kanban;
use super::lists::*;
use super::new_story_support::unsaved;
use super::split_support::{DRAG, Split, UP, with_shells};
use super::support::*;

const SMALL: (u16, u16) = (80, 24);
const LARGE: (u16, u16) = (160, 45);
/// Where it happens, the story, and where that goes.
type Drop = (fn() -> Ui, &'static str, &'static str);
/// One of each kind.
const DROPS: [Drop; 3] = [
    (board, "PAY-155", "Done  "),
    (tall, "PAY-155", "PAY-142"),
    (tall, "PAY-155", "Sprint 43  2"),
];
const GONE: &str = " This has changed, so nothing was done.";

fn board() -> Ui {
    let mut ui = open(":board", snapshot());
    ui.size = LARGE;
    ui
}

/// The backlog in a window with room for all of it.
pub fn tall() -> Ui {
    let mut ui = backlog();
    ui.size = (100, 30);
    ui
}

fn move_to(id: u64, key: &str, to: &str) -> Effect {
    act(id, Action::move_story(story_key(key), status(to).id), false)
}

fn rank(id: u64, key: &str, before: Option<&str>) -> Effect {
    let (key, before) = (story_key(key), before.map(story_key));
    act(id, Action::Rank { key, before }, false)
}

/// Takes the story and holds it over the place with this text.
pub fn carry(ui: &mut Ui, story: &str, to: &str) -> (u16, u16) {
    let to = ui.place_of(to);
    carry_to(ui, story, to);
    assert_shows(ui, &["Esc Cancel"]);
    to
}

pub fn carry_to(ui: &mut Ui, story: &str, to: (u16, u16)) {
    let from = ui.place_of(story);
    assert_eq!(ui.mouse(LEFT, from), []);
    assert_eq!(ui.mouse(DRAG, to), []);
}

fn drag(ui: &mut Ui, story: &str, to: &str) -> Vec<Effect> {
    let to = carry(ui, story, to);
    ui.mouse(UP, to)
}

fn denying(right: Right) -> Snapshot {
    let project = "PAY".into();
    Snapshot {
        denied: vec![Denied { project, right }],
        ..snapshot()
    }
}

#[test]
fn a_dropped_card_asks_like_its_key() {
    let by_key = {
        let mut ui = board();
        ui.click("PAY-129");
        ui.keys("L")
    };
    let mut ui = board();
    let sent = drag(&mut ui, "PAY-129", "Done  ");
    assert_eq!(sent, by_key);
    assert_eq!(sent, [move_to(1, "PAY-129", "Done")]);

    let question = "PAY-129 is Lena's story. Move it anyway?";
    let asks = ActionOutcome::NeedsConfirmation(question.into());
    ui.app.on_message(outcome(1, asks));
    assert_shows(&ui, &[question]);
    let yes = Action::move_story(story_key("PAY-129"), status("Done").id);
    assert_eq!(ui.keys("y"), [act(1, yes, true)]);
}

#[test]
fn a_card_can_be_dropped_anywhere_on_a_column() {
    let ui = board();
    let name = ui.place_of("In Review");
    let sent = move_to(1, "PAY-155", "In Review");
    // On a card, on the space below, and on the line under the name.
    for to in [ui.place_of("PAY-133"), (name.0, 40), (name.0, name.1 + 1)] {
        let mut ui = board();
        carry_to(&mut ui, "PAY-155", to);
        assert_shows(&ui, &["PAY-155 goes to In Review."]);
        assert_eq!(ui.mouse(UP, to), std::slice::from_ref(&sent), "{to:?}");
    }
}

#[test]
fn in_a_small_window_a_card_goes_to_the_name_of_a_column() {
    let mut ui = open(":board", snapshot());
    assert_eq!(
        drag(&mut ui, "PAY-155", "In Review"),
        [move_to(1, "PAY-155", "In Review")]
    );
}

#[test]
fn a_card_in_its_own_column_stays() {
    let mut ui = board();
    assert_eq!(drag(&mut ui, "PAY-155", "PAY-158"), []);
    assert_eq!(ui.bottom(), "");
    // Beside the columns there is nothing to drop it on.
    carry_to(&mut ui, "PAY-155", (0, 20));
    assert_shows(&ui, &["Drop it on a column. Esc cancels."]);
    assert_eq!(ui.mouse(UP, (0, 20)), []);
    assert_eq!(ui.bottom(), "");
}

#[test]
fn no_card_goes_into_a_column_without_a_status() {
    let mut data = snapshot();
    data.columns.retain(|column| column.name != "In Review");
    let mut ui = open(":board", data);
    ui.size = LARGE;
    let why = "No card can go to Other.";
    let to = carry(&mut ui, "PAY-155", "Other");
    assert_shows(&ui, &[why, "Not here"]);
    assert_eq!(ui.mouse(UP, to), []);
    assert_shows(&ui, &[why]);
}

#[test]
fn a_drop_between_two_stories_changes_the_order() {
    // Down it goes behind the story there, and up before it.
    for (story, to, says, before) in [
        ("PAY-155", "PAY-158", "goes behind PAY-158", Some("PAY-142")),
        ("PAY-155", "PAY-130", "goes behind PAY-130", None),
        ("PAY-142", "PAY-157", "goes before PAY-157", Some("PAY-157")),
        ("PAY-142", "PAY-155", "goes before PAY-155", Some("PAY-155")),
    ] {
        let mut ui = tall();
        let place = carry(&mut ui, story, to);
        assert_shows(&ui, &[&format!("{story} {says}.")]);
        assert_eq!(ui.mouse(UP, place), [rank(1, story, before)], "{to}");
        assert!(cursor_row(&ui).contains(story), "{}", ui.text());
    }
}

#[test]
fn a_drop_on_the_next_story_is_the_same_as_the_key() {
    for (key, to) in [("J", "PAY-142"), ("K", "PAY-157")] {
        let mut by_key = tall();
        go_to(&mut by_key, "PAY-158");
        let mut ui = tall();
        assert_eq!(drag(&mut ui, "PAY-158", to), by_key.keys(key));
    }
}

#[test]
fn a_drop_on_a_sprint_changes_the_sprint() {
    for (story, to, says, sprint) in [
        ("PAY-160", "Sprint 42  act", "to Sprint 42", Some(42)),
        ("PAY-160", "Sprint 43  2", "to Sprint 43", Some(43)),
        ("PAY-155", "Sprint 43  2", "to Sprint 43", Some(43)),
        ("PAY-163", "Backlog  2", "to the backlog", None),
    ] {
        let mut ui = tall();
        let place = carry(&mut ui, story, to);
        assert_shows(&ui, &[&format!("{story} goes {says}."), "Here"]);
        assert_eq!(ui.mouse(UP, place), [set_sprint(1, &[story], sprint)]);
    }
}

/// Nothing else is there to drop a story on.
#[test]
fn a_story_can_go_to_an_empty_sprint() {
    let mut data = snapshot();
    for story in &mut data.stories {
        if story.sprint == Some(43) {
            story.sprint = None;
        }
    }
    for to in ["Sprint 43  0", "No stories in this sprint."] {
        let mut ui = open(":backlog", data.clone());
        ui.size = (100, 30);
        let sent = drag(&mut ui, "PAY-155", to);
        assert_eq!(sent, [set_sprint(1, &["PAY-155"], Some(43))], "{to}");
    }
}

#[test]
fn a_story_that_is_in_the_sprint_already_stays() {
    let mut ui = tall();
    let to = carry(&mut ui, "PAY-155", "Sprint 42  act");
    assert_shows(&ui, &["PAY-155 is in Sprint 42 already."]);
    assert_eq!(ui.mouse(UP, to), []);
    assert_eq!(ui.bottom(), "");
}

/// It would be two changes, and one undo takes back only one.
#[test]
fn a_drop_between_the_stories_of_another_sprint_says_what_to_do() {
    let mut ui = tall();
    for (story, to, name) in [
        ("PAY-160", "PAY-157", "Sprint 42"),
        ("PAY-155", "PAY-161", "the backlog"),
    ] {
        let place = carry(&mut ui, story, to);
        let what = format!("Drop it on the list's name to move {story} to {name}.");
        assert_shows(&ui, &[&what]);
        assert_eq!(ui.mouse(UP, place), []);
        assert_eq!(ui.bottom().trim(), what, "it stays after the drop");
    }
}

#[test]
fn a_selection_goes_to_a_sprint_together() {
    let mut ui = tall();
    for story in ["PAY-161", "PAY-160"] {
        go_to(&mut ui, story);
        ui.keys("v");
    }
    let to = carry(&mut ui, "PAY-161", "Sprint 42  act");
    assert_shows(&ui, &["2 stories go to Sprint 42."]);
    let both = set_sprint(1, &["PAY-160", "PAY-161"], Some(42));
    assert_eq!(ui.mouse(UP, to), [both]);

    // As with the key, it ends once the stories are on their way.
    assert_shows(&ui, &["2 selected"]);
    let mut data = snapshot();
    data.pending = ["PAY-160", "PAY-161"].map(story_key).to_vec();
    receive(&mut ui, data);
    assert!(!ui.shows("selected"), "{}", ui.text());
}

#[test]
fn a_story_beside_the_selection_goes_alone() {
    let mut ui = tall();
    go_to(&mut ui, "PAY-160");
    ui.keys("v");
    let sent = drag(&mut ui, "PAY-161", "Sprint 42  act");
    assert_eq!(sent, [set_sprint(1, &["PAY-161"], Some(42))]);
}

/// The keys pass what the filter hides, and so does the mouse.
#[test]
fn a_filtered_list_goes_past_hidden_stories_like_its_key() {
    for (story, to, key) in [("PAY-158", "PAY-151", "J"), ("PAY-151", "PAY-158", "K")] {
        let filtered = || {
            let mut ui = tall();
            ui.keys("/ate");
            ui.key(ENTER);
            ui
        };
        let mut by_key = filtered();
        go_to(&mut by_key, story);
        let by_key = by_key.keys(key);
        assert_eq!(by_key.len(), 1);
        assert_eq!(drag(&mut filtered(), story, to), by_key);
    }
}

#[test]
fn a_filtered_list_refuses_like_its_key() {
    for (right, key, to) in [
        (Right::Rank, "J", "PAY-151"),
        (Right::Plan, "b", "Backlog  2"),
        (Right::Plan, "b", "PAY-164"),
    ] {
        for filter in ["", "/e"] {
            let filtered = || {
                let mut ui = open(":backlog", denying(right));
                ui.size = (100, 30);
                if !filter.is_empty() {
                    ui.keys(filter);
                    ui.key(ENTER);
                }
                ui
            };
            let mut by_key = filtered();
            go_to(&mut by_key, "PAY-158");
            assert_eq!(by_key.keys(key), []);
            let why = by_key.bottom();
            assert!(why.contains("Your Jira account may not"), "{why}");

            let mut ui = filtered();
            let place = carry(&mut ui, "PAY-158", to);
            assert_shows(&ui, &[&why]);
            assert_eq!(ui.mouse(UP, place), []);
            assert_eq!(ui.bottom(), why);
        }
    }

    let mut by_key = open(":board", denying(Right::Move));
    by_key.keys("L");
    let mut ui = open(":board", denying(Right::Move));
    assert_eq!(drag(&mut ui, "PAY-155", "In Review"), []);
    assert_eq!(ui.bottom(), by_key.bottom());
}

#[test]
fn a_draft_can_not_be_dragged_and_is_no_neighbor() {
    let data = unsaved(&[(7, None, UnsavedStage::Writing)]);
    let mut ui = open(":backlog", data);
    ui.size = (100, 30);
    assert_eq!(drag(&mut ui, "not saved", "PAY-160"), []);
    assert_shows(&ui, &["This story isn't in Jira yet. Open it to go on."]);

    // Jira's list ends before it.
    let to = carry(&mut ui, "PAY-160", "not saved");
    assert_shows(&ui, &["PAY-160 goes to the end of the list."]);
    assert_eq!(ui.mouse(UP, to), [rank(1, "PAY-160", None)]);
    assert_eq!(drag(&mut ui, "PAY-161", "not saved"), []);
}

#[test]
fn without_sprints_a_story_goes_onto_the_board_and_off_it() {
    let mut ui = open(":backlog", kanban(BoardKind::ColumnsAndBacklog));
    ui.size = (100, 30);
    let sent = drag(&mut ui, "PAY-160", "Board  12");
    assert_eq!(sent, [set_sprint(1, &["PAY-160"], Some(0))]);
    let sent = drag(&mut ui, "PAY-142", "Backlog  2");
    assert_eq!(sent, [set_sprint(2, &["PAY-142"], None)]);
    // The only finished one.
    assert_eq!(drag(&mut ui, "PAY-130", "Backlog  2"), []);
    assert_shows(&ui, &["Finished stories stay on the board."]);

    let mut ui = open(":backlog", kanban(BoardKind::BacklogColumn));
    ui.size = (100, 30);
    let sent = drag(&mut ui, "PAY-160", "Board  12");
    assert_eq!(sent, [move_to(1, "PAY-160", "To Do")]);
    let sent = drag(&mut ui, "PAY-142", "Backlog  2");
    assert_eq!(sent, [move_to(2, "PAY-142", "Backlog")]);
    assert_eq!(drag(&mut ui, "PAY-142", "Board  12"), []);
}

#[test]
fn a_list_without_a_backlog_says_so_like_its_key() {
    for (kind, name) in [
        (BoardKind::Columns, "All stories"),
        (BoardKind::Unclear, "Board and backlog"),
    ] {
        let mut by_key = open(":backlog", kanban(kind));
        by_key.keys("b");
        let mut ui = open(":backlog", kanban(kind));
        assert_eq!(drag(&mut ui, "PAY-157", name), []);
        assert_eq!(ui.bottom(), by_key.bottom());
        let sent = drag(&mut ui, "PAY-157", "PAY-155");
        assert_eq!(sent, [rank(1, "PAY-157", Some("PAY-155"))]);
    }
}

#[test]
fn a_sprint_that_jira_did_not_name_takes_nothing() {
    let mut data = snapshot();
    let mut stories = data.stories.iter_mut();
    let story = stories.find(|story| story.key.0 == "PAY-160");
    story.expect("a story").sprint = Some(7);
    let mut ui = open(":backlog", data);
    ui.size = (100, 32);
    for to in ["Other sprints", "PAY-160"] {
        assert_eq!(drag(&mut ui, "PAY-155", to), [], "{to}");
        let why = " Jira didn't name this sprint. Move the story in Jira.";
        assert_eq!(ui.bottom(), why, "{to}");
    }
    let sent = drag(&mut ui, "PAY-160", "Sprint 43  2");
    assert_eq!(sent, [set_sprint(1, &["PAY-160"], Some(43))]);
}

#[test]
fn escape_sends_nothing() {
    for (open, story, to) in DROPS {
        let mut ui = open();
        ui.click(story);
        let before = ui.text();
        let place = carry(&mut ui, story, to);
        assert_shows(&ui, &["Esc Cancel"]);
        assert_eq!(ui.key(ESC), []);
        assert_eq!(ui.text(), before);
        assert_eq!(ui.mouse(DRAG, place), []);
        assert_eq!(ui.mouse(UP, place), []);
        assert_eq!(ui.text(), before);
    }
}

#[test]
fn whatever_interrupts_a_drag_cancels_it() {
    let interruptions: [fn(&mut Ui); 9] = [
        |ui| {
            ui.mouse(RIGHT, (30, 10));
        },
        |ui| {
            ui.mouse(MouseEventKind::Down(MouseButton::Middle), (30, 10));
        },
        |ui| {
            ui.mouse(MouseEventKind::Moved, (30, 10));
        },
        |ui| {
            ui.key(KeyCode::Char('j'));
        },
        |ui| {
            ui.key(KeyCode::Char('?'));
        },
        |ui| ui.app.on_resize(),
        |ui| ui.app.on_focus(false),
        |ui| {
            ui.size = (79, 24);
            ui.buffer();
            ui.size = (100, 30);
        },
        |ui| {
            ui.keys(":work");
            ui.key(ENTER);
            ui.keys(":backlog");
            ui.key(ENTER);
        },
    ];
    for (index, interrupt) in interruptions.into_iter().enumerate() {
        let mut ui = tall();
        let to = carry(&mut ui, "PAY-155", "PAY-142");
        interrupt(&mut ui);
        ui.app.on_tick(now());
        assert!(!ui.shows("Esc Cancel"), "{index}\n{}", ui.text());
        assert!(!ui.shows("goes behind"), "{index}\n{}", ui.text());
        assert_eq!(ui.mouse(DRAG, to), [], "{index}");
        assert_eq!(ui.mouse(UP, to), [], "{index}");
    }
}

#[test]
fn a_question_that_comes_up_cancels_the_drag() {
    let mut ui = tall();
    go_to(&mut ui, "PAY-155");
    assert_eq!(ui.keys("b").len(), 1);
    let to = carry(&mut ui, "PAY-157", "PAY-142");
    ui.app.on_message(asks(1));
    assert_eq!(ui.mouse(UP, to), []);
    assert_shows(&ui, &["Question 1?"]);
    ui.keys("n");
    assert_eq!(ui.mouse(UP, to), []);
}

#[test]
fn a_story_that_is_gone_cancels_the_drag() {
    for (mut ui, to) in [(board(), "Done  "), (tall(), "PAY-142")] {
        let place = carry(&mut ui, "PAY-155", to);
        let mut data = snapshot();
        data.stories.retain(|story| story.key.0 != "PAY-155");
        receive(&mut ui, data);
        assert!(!ui.shows("Esc Cancel"), "{}", ui.text());
        assert_shows(
            &ui,
            &["PAY-155 isn't here any more, so nothing was changed."],
        );
        // Not even if it comes back.
        receive(&mut ui, snapshot());
        assert_eq!(ui.mouse(UP, place), []);
    }
}

#[test]
fn an_unrelated_snapshot_does_not_disturb_the_drag() {
    let mut ui = tall();
    let place = carry(&mut ui, "PAY-155", "PAY-142");
    receive(&mut ui, snapshot());
    assert_shows(&ui, &["PAY-155 goes behind PAY-142."]);
    let sent = ui.mouse(UP, place);
    assert_eq!(sent, [rank(1, "PAY-155", Some("PAY-151"))]);
}

/// The next stories can have the same keys and be others.
#[test]
fn another_account_cancels_the_drag() {
    let of = |site: &str| Snapshot {
        account: Some(JiraAccount {
            site: site.into(),
            email: "alex@shop.example".into(),
            board: 7,
        }),
        ..snapshot()
    };
    let mut ui = open(":backlog", of("one"));
    let place = carry(&mut ui, "PAY-155", "PAY-142");
    receive(&mut ui, of("two"));
    assert!(!ui.shows("Esc Cancel"), "{}", ui.text());
    assert_eq!(ui.mouse(UP, place), []);
}

/// The user let go for what the last frame showed.
#[test]
fn a_drop_that_the_user_could_not_see_does_nothing() {
    let mut ui = tall();
    let place = carry(&mut ui, "PAY-155", "PAY-142");
    ui.buffer();
    let mut data = snapshot();
    data.stories.retain(|story| story.key.0 != "PAY-157");
    receive(&mut ui, data);
    assert_eq!(ui.blind_mouse(UP, place, 9000), []);
    assert_eq!(ui.bottom(), GONE);
}

#[test]
fn a_short_press_is_a_click() {
    let mut ui = tall();
    let from = ui.place_of("PAY-142");
    for to in [from, (from.0 + 1, from.1)] {
        assert_eq!(ui.mouse(LEFT, from), []);
        assert_eq!(ui.mouse(DRAG, to), []);
        assert!(!ui.shows("Esc Cancel"), "{}", ui.text());
        assert_eq!(ui.mouse(UP, to), []);
        assert!(cursor_row(&ui).contains("PAY-142"));
    }
    // Two of them open the story, and nothing is held then.
    ui.double_click("PAY-142");
    assert_eq!(ui.mouse(DRAG, (from.0, from.1 + 3)), []);
    assert_shows(&ui, &["1 Overview"]);
    assert!(!ui.shows("Esc Cancel"), "{}", ui.text());
}

#[test]
fn only_stories_of_the_board_and_the_backlog_can_be_dragged() {
    for (command, text) in [
        (":work", "PAY-133"),
        (":pipelines", "#90"),
        (":log", "Move up"),
    ] {
        let mut ui = open(command, with_log(snapshot()));
        ui.size = LARGE;
        let (x, y) = ui.place_of(text);
        ui.mouse(LEFT, (x, y));
        ui.mouse(DRAG, (x, y + 3));
        assert!(!ui.shows("Esc Cancel"), "{command}\n{}", ui.text());
        assert_eq!(ui.mouse(UP, (x, y + 3)), []);
    }
    let mut ui = tall();
    let from = ui.place_of("Sprint 43  2");
    ui.mouse(LEFT, from);
    ui.mouse(DRAG, (from.0, from.1 + 4));
    assert!(!ui.shows("Esc Cancel"), "a heading: {}", ui.text());
}

/// `u` takes back the change that the engine made of the drop.
#[test]
fn each_drop_can_be_undone() {
    for (open, story, to) in DROPS {
        let mut ui = open();
        assert_eq!(drag(&mut ui, story, to).len(), 1, "one change");
        ui.app.on_message(can_undo(1, "PAY-155"));
        let done = ActionOutcome::Done("PAY-155 has moved.".into());
        ui.app.on_message(outcome(1, done));
        assert_shows(&ui, &["PAY-155 has moved."]);
        assert_eq!(ui.keys("u"), [act(2, undo(), false)]);
    }
}

#[test]
fn without_an_engine_nothing_is_sent() {
    let mut ui = tall();
    ui.app.on_disconnect();
    assert_eq!(drag(&mut ui, "PAY-155", "PAY-142"), []);
    assert_shows(&ui, &["The engine isn't running."]);
}

#[test]
fn the_terminal_reports_moves_only_while_a_story_is_held() {
    let mut ui = tall();
    assert!(!ui.app.wants_drags());
    let place = carry(&mut ui, "PAY-155", "PAY-142");
    assert!(ui.app.wants_drags());
    ui.mouse(UP, place);
    assert!(!ui.app.wants_drags());
}

/// The first story in view, and the last one.
fn ends(ui: &Ui) -> (String, String) {
    let lines = ui.lines().into_iter();
    let keys = lines.filter_map(|line| {
        let at = line.find("PAY-")?;
        line.get(at..at + 7).map(String::from)
    });
    // The message names one too.
    let mut keys: Vec<String> = keys.collect();
    keys.pop();
    (keys.remove(0), keys.pop().expect("more"))
}

fn tick(ui: &mut Ui, milliseconds: i64) {
    let at = now() + SignedDuration::from_millis(milliseconds);
    ui.app.on_tick(at);
    ui.buffer();
    // The program does it after the drawing as well.
    ui.app.on_tick(at);
}

#[test]
fn at_the_edge_the_list_scrolls_at_a_steady_pace() {
    let mut ui = open(":backlog", long());
    ui.size = SMALL;
    ui.buffer();
    let below = (10, 22);
    carry_to(&mut ui, "PAY-155", below);
    tick(&mut ui, 0);
    let start = ends(&ui);
    assert!(ui.app.is_scrolling());
    // Whoever only passes by isn't carried off.
    tick(&mut ui, 200);
    assert_eq!(ends(&ui), start);

    let mut seen = vec![start.1];
    for tenth in 3..=12 {
        // However often the pointer trembles.
        for _ in 0..3 {
            ui.mouse(DRAG, (11, 22));
            tick(&mut ui, tenth * 100);
        }
        seen.push(ends(&ui).1);
    }
    let mut steps = seen.clone();
    steps.dedup();
    assert!((8..=11).contains(&steps.len()), "a row each time: {seen:?}");

    // The story is still held, although it is out of view.
    assert!(!ui.shows("PAY-155"), "{}", ui.text());
    let onto = ends(&ui).1;
    let place = ui.place_of(&onto);
    ui.mouse(DRAG, place);
    assert_shows(&ui, &["PAY-155 "]);
    tick(&mut ui, 1300);
}

#[test]
fn scrolling_ends_where_the_list_does() {
    let mut ui = open(":backlog", long());
    ui.size = SMALL;
    ui.buffer();
    carry_to(&mut ui, "PAY-155", (10, 22));
    for tenth in 0..80 {
        tick(&mut ui, tenth * 100);
    }
    assert!(ui.shows("PAY-161"), "the end: {}", ui.text());
    assert!(!ui.app.is_scrolling());
    // And back to the top.
    ui.mouse(DRAG, (10, 3));
    for tenth in 80..160 {
        tick(&mut ui, tenth * 100);
    }
    assert!(ui.shows("Sprint 42  act"), "{}", ui.text());
    assert!(!ui.app.is_scrolling());
}

#[test]
fn a_story_goes_to_a_place_that_was_out_of_view() {
    let mut ui = open(":backlog", long());
    ui.size = SMALL;
    ui.buffer();
    carry_to(&mut ui, "PAY-155", (10, 22));
    for tenth in 0..80 {
        tick(&mut ui, tenth * 100);
    }
    let to = ui.place_of("Sprint 43  2");
    ui.mouse(DRAG, to);
    let sent = ui.mouse(UP, to);
    assert_eq!(sent, [set_sprint(1, &["PAY-155"], Some(43))]);
    assert!(cursor_row(&ui).contains("PAY-155"), "{}", ui.text());
}

/// The number of selected stories takes a row, also from a list that just fits.
#[test]
fn a_list_scrolls_to_its_end_below_selected_stories() {
    let mut ui = backlog();
    ui.click("PAY-158");
    ui.keys("v");
    // Every height around the one that just fits.
    for height in 24..=27 {
        ui.size = (80, height);
        ui.buffer();
        carry_to(&mut ui, "PAY-155", (10, height - 2));
        for tenth in 0..30 {
            tick(&mut ui, tenth * 100);
        }
        assert_shows(&ui, &["PAY-161", "1 selected"]);
        assert!(!ui.app.is_scrolling(), "{height}: {}", ui.text());
        ui.key(ESC);
        ui.keys("g");
    }
}

#[test]
fn the_wheel_scrolls_while_a_story_is_held() {
    let mut ui = open(":backlog", long());
    ui.size = SMALL;
    ui.buffer();
    carry_to(&mut ui, "PAY-155", (10, 12));
    for _ in 0..20 {
        assert_eq!(ui.mouse(MouseEventKind::ScrollDown, (10, 12)), []);
    }
    let to = ui.place_of("Backlog  2");
    ui.mouse(DRAG, to);
    let sent = ui.mouse(UP, to);
    assert_eq!(sent, [set_sprint(1, &["PAY-155"], None)]);
}

#[test]
fn the_target_is_marked() {
    for (name, size) in [("80x24", SMALL), ("160x45", LARGE)] {
        let mut ui = open(":board", snapshot());
        ui.size = size;
        carry(&mut ui, "PAY-155", "In Review");
        assert_snapshot!(format!("drag_card_{name}"), ui.text());

        let mut ui = backlog();
        ui.size = size;
        carry(&mut ui, "PAY-155", "PAY-142");
        assert_snapshot!(format!("drag_story_{name}"), ui.text());
    }
    let mut ui = tall();
    carry(&mut ui, "PAY-160", "Sprint 43  2");
    assert_snapshot!("drag_to_a_sprint", ui.text());
    let mut ui = tall();
    carry(&mut ui, "PAY-160", "PAY-142");
    assert_snapshot!("drag_not_there", ui.text());
}

/// Dragging a session is as old as the panes, and ends in the same cases.
#[test]
fn whatever_interrupts_the_drag_of_a_session_cancels_it() {
    let interruptions: [fn(&mut Split); 4] = [
        |split| split.mouse(MouseEventKind::Down(MouseButton::Middle), (158, 20)),
        |split| split.ui.app.on_resize(),
        |split| split.ui.app.on_focus(false),
        |split| receive(&mut split.ui, with_shells(2)),
    ];
    for (index, interrupt) in interruptions.into_iter().enumerate() {
        let mut split = Split::new(LARGE);
        let from = split.ui.place_of("/work/coral");
        split.mouse(LEFT, from);
        split.mouse(DRAG, (158, 20));
        assert_shows(&split.ui, &["shell in coral opens here"]);
        interrupt(&mut split);
        split.mouse(UP, (158, 20));
        // A list alone has no title.
        let is_alone = !split.ui.shows("─ Sessions ─");
        assert!(is_alone, "{index}: {}", split.ui.text());
    }
}

#[test]
fn an_answer_to_something_else_does_not_end_the_drag() {
    let mut ui = tall();
    let place = carry(&mut ui, "PAY-155", "PAY-142");
    ui.app.on_message(ToUi::CanUndo(None));
    assert_eq!(ui.mouse(UP, place).len(), 1);
}

#[test]
fn a_drop_says_which_of_two_sprints_with_one_name_it_is() {
    let mut data = snapshot();
    for sprint in &mut data.sprints {
        sprint.name = "Sa\u{202e}me".into();
    }
    let mut ui = open(":backlog", data);
    ui.size = (100, 30);
    carry(&mut ui, "PAY-155", "Same  ID 43");
    let text = ui.bottom();
    assert!(text.contains("PAY-155 goes to Same (ID 43)."), "{text:?}");

    let mut data = snapshot();
    for sprint in &mut data.sprints {
        sprint.name = "決済".repeat(15);
    }
    let mut ui = open(":backlog", data);
    ui.size = (80, 24);
    carry(&mut ui, "PAY-155", "ID 43");
    assert!(ui.bottom().contains("… (ID 43)."), "{}", ui.text());
}

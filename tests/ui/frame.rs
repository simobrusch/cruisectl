//! What the frame around the screens shows.

use jiff::{SignedDuration, Timestamp, civil::date, tz};
use cruisectl::domain::{Readiness, Snapshot, Sprint};
use cruisectl::protocol::ActionOutcome;
use cruisectl::ui::app::App;
use cruisectl::ui::keymap::KeyMap;
use cruisectl::ui::theme::Theme;
use ratatui::style::{Color, Modifier};

use super::lists::without_data;
use super::support::*;

const SCREENS: [&str; 6] = ["My work", "Board", "Backlog", "Pipelines", "Agents", "Log"];

fn header(snapshot: Snapshot) -> String {
    Ui::showing(snapshot).lines()[..2].join("\n")
}

fn with_sprint(change: impl Fn(&mut Sprint)) -> String {
    let mut data = snapshot();
    data.sprints.iter_mut().for_each(change);
    header(data)
}

fn synced(at: Option<Timestamp>) -> String {
    header(Snapshot {
        synced_at: at,
        ..snapshot()
    })
}

#[test]
fn the_header_sums_up_the_sprint() {
    let header = header(snapshot());

    for part in [
        "DEMO",
        "Sprint 42",
        "4 days left",
        "need you",
        "2 working",
        "waiting",
        "synced 20s ago",
    ] {
        assert!(header.contains(part), "{part} in {header}");
    }
}

#[test]
fn a_single_item_needs_you() {
    let mut data = snapshot();
    data.prs.clear();
    data.sessions.clear();
    data.runs.clear();
    data.stories
        .iter_mut()
        .for_each(|s| s.readiness = Readiness::Ready);
    assert!(header(data.clone()).contains("0 need you"));

    data.stories[0].readiness = Readiness::Unclear("no criteria".into());
    data.stories.truncate(1);
    data.stories[0].column = data.columns[0].clone();
    data.stories[0].assignee = Some(data.me.clone());
    data.stories[0].sprint = Some(data.sprints[0].id);
    assert!(header(data).contains("1 needs you"));
}

#[test]
fn only_the_demo_says_demo() {
    let real = Snapshot {
        demo: false,
        ..snapshot()
    };

    assert!(!header(real).contains("DEMO"));
}

#[test]
fn the_days_left_are_counted_to_the_end_of_the_sprint() {
    for (ends, expected) in [
        (Some(date(2026, 3, 11)), "1 day left"),
        (Some(date(2026, 3, 10)), "last day"),
        (Some(date(2026, 3, 9)), "ended"),
    ] {
        let header = with_sprint(|sprint| sprint.ends = ends);
        assert!(header.contains(expected), "{expected} in {header}");
    }
    let open_end = with_sprint(|sprint| sprint.ends = None);
    assert!(!open_end.contains("left"), "{open_end}");
}

#[test]
fn the_days_left_do_not_depend_on_your_time_zone() {
    // The end of a sprint is a date in UTC, and at noon in UTC it is already
    // tomorrow on Kiritimati.
    let mut ui = Ui::fresh();
    ui.app = App::new(KeyMap::default()).with_time_zone(tz::offset(14).to_time_zone());
    ui.app
        .on_message(cruisectl::protocol::ToUi::Snapshot(Box::new(snapshot())));

    assert!(ui.shows("4 days left"), "{}", ui.text());
}

#[test]
fn a_missing_sprint_is_named() {
    let header = with_sprint(|sprint| sprint.active = false);

    assert!(header.contains("No active sprint"), "{header}");
}

#[test]
fn the_age_of_the_data_uses_the_largest_unit() {
    let ago = |seconds| Some(now() - SignedDuration::from_secs(seconds));

    for (at, expected) in [
        (ago(-30), "synced 0s ago"),
        (ago(59), "synced 59s ago"),
        (ago(60), "synced 1m ago"),
        (ago(3 * 3600), "synced 3h ago"),
        (ago(50 * 3600), "synced 2d ago"),
        (None, "not synced yet"),
    ] {
        let header = synced(at);
        assert!(header.contains(expected), "{expected} in {header}");
    }
}

#[test]
fn a_long_sprint_name_leaves_room_for_the_rest() {
    let header = with_sprint(|sprint| sprint.name = "Payments 日本語 ".repeat(20));

    assert!(header.contains('…'), "{header}");
    assert!(header.contains("4 days left"), "{header}");
    assert!(header.contains("synced 20s ago"), "{header}");
}

#[test]
fn names_from_jira_are_cleaned() {
    let header = with_sprint(|sprint| sprint.name = "Sp\x1b[31mrint\n9\u{202e}".into());

    assert!(header.contains("Sp[31mrint 9"), "{header}");
}

#[test]
fn the_screens_are_listed_without_numbers() {
    let tabs = Ui::demo().lines().swap_remove(1);

    let shown: Vec<_> = tabs
        .split("  ")
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .collect();
    assert_eq!(shown[..6], SCREENS);
    assert_eq!(shown[6..], ["synced 20s ago"]);
}

#[test]
fn the_open_screen_is_highlighted_without_relying_on_colour() {
    let mut ui = Ui::demo();
    ui.command(":backlog");
    let buffer = ui.buffer();

    let marked: String = (0..80)
        .filter(|x| buffer[(*x, 1)].modifier.contains(Modifier::REVERSED))
        .map(|x| buffer[(x, 1)].symbol())
        .collect();
    assert_eq!(marked.trim(), "Backlog");
}

#[test]
fn only_the_age_of_the_data_is_dimmed_beside_the_screens() {
    let buffer = Ui::demo().buffer();

    let dimmed: String = (0..80)
        .filter(|x| buffer[(*x, 1)].modifier.contains(Modifier::DIM))
        .map(|x| buffer[(x, 1)].symbol())
        .collect();
    assert_eq!(dimmed, "synced 20s ago");
}

#[test]
fn colours_are_used_unless_they_are_turned_off() {
    let coloured = |color| {
        let mut ui = Ui::with(App::new(KeyMap::default()).with_theme(Theme::new(color)));
        ui.app
            .on_message(cruisectl::protocol::ToUi::Snapshot(Box::new(snapshot())));
        let mut cells = ui.buffer().content.into_iter();
        cells.any(|cell| cell.fg != Color::Reset || cell.bg != Color::Reset)
    };

    assert!(coloured(true));
    assert!(!coloured(false));
}

#[test]
fn before_the_first_data_it_says_loading() {
    let ui = Ui::fresh();

    assert!(ui.shows("Loading..."));
    assert!(!ui.shows("available yet"), "{}", ui.text());
}

#[test]
fn problems_of_a_source_are_shown() {
    let ui = Ui::showing(Snapshot {
        problems: vec!["GitHub is\tslow.".into(), "Jira is slow.".into()],
        ..snapshot()
    });

    assert!(
        ui.bottom().contains("GitHub is slow. (1 more)"),
        "{}",
        ui.bottom()
    );
}

#[test]
fn the_same_failure_is_shown_once() {
    let mut ui = two_on_their_way();
    ui.app.on_message(failed(1, "Try again."));
    ui.app.on_message(failed(2, "Try again."));

    assert_eq!(ui.bottom().trim(), "Try again.");
    ui.keys("j");
    assert_eq!(ui.bottom(), "");
}

#[test]
fn an_outcome_without_a_text_leaves_the_message_line_alone() {
    let mut ui = two_on_their_way();
    for (id, text) in [(1, "Moved."), (2, "")] {
        ui.app
            .on_message(outcome(id, ActionOutcome::Done(text.into())));
    }

    assert_eq!(ui.bottom().trim(), "Moved.");
}

#[test]
fn before_the_first_sync_the_header_claims_nothing() {
    let unknown = Snapshot {
        synced_at: None,
        ..without_data(snapshot())
    };
    let shown = header(unknown.clone());
    for claim in ["No active sprint", "need you", "working", "waiting"] {
        assert!(!shown.contains(claim), "{claim} in {shown}");
    }
    assert!(shown.contains("not synced yet"), "{shown}");

    // What is there is true.
    let known = Snapshot {
        sessions: snapshot().sessions,
        sprints: snapshot().sprints,
        ..unknown
    };
    let shown = header(known);
    assert!(shown.contains("2 working"), "{shown}");
    assert!(shown.contains("Sprint 42"), "{shown}");
    assert!(!shown.contains("0 "), "{shown}");
}

/// Many terminals show blue too dark on black, and yellow too bright on white.
#[test]
fn no_color_is_hard_to_read_on_dark_or_light() {
    let mut ui = Ui::demo();
    ui.size = (160, 45);
    let mut seen = Vec::new();
    for keys in [":work", ":board", ":pipelines", ":agents", ":work", "/pay"] {
        ui.command(keys);
        seen.extend(
            ui.buffer()
                .content
                .iter()
                .flat_map(|cell| [cell.fg, cell.bg]),
        );
        ui.key(ENTER);
        seen.extend(
            ui.buffer()
                .content
                .iter()
                .flat_map(|cell| [cell.fg, cell.bg]),
        );
        ui.key(ESC);
    }
    for color in [Color::Blue, Color::Yellow, Color::White, Color::Black] {
        assert!(!seen.contains(&color), "{color}");
    }
    assert!(seen.contains(&Color::Magenta), "what needs you stands out");
}

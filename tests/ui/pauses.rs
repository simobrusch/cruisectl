//! The age of the data, and services that are not asked for a while.

use cruisectl::domain::{Ages, Pause, Snapshot};
use cruisectl::protocol::{ToEngine, ToUi};
use cruisectl::ui::app::{App, Effect};
use cruisectl::ui::keymap::KeyMap;
use jiff::{SignedDuration, Timestamp, tz};

use super::lists::without_data;
use super::support::*;

const BUSY: &str = "Jira wants no requests before 14:05:30.";

fn pause(service: &str, until: Option<Timestamp>) -> Pause {
    Pause {
        service: service.into(),
        until,
        is_shortened: false,
    }
}

/// Five and a half minutes from now.
fn soon() -> Timestamp {
    now() + SignedDuration::from_secs(330)
}

fn with_pauses(pauses: Vec<Pause>) -> Snapshot {
    Snapshot {
        pauses,
        ..snapshot()
    }
}

/// Two hours east of UTC.
fn showing(snapshot: Snapshot) -> Ui {
    let app = App::new(KeyMap::default()).with_time_zone(tz::offset(2).to_time_zone());
    let mut ui = Ui::with(app);
    ui.app.on_message(same_version());
    ui.app.on_message(ToUi::Snapshot(Box::new(snapshot)));
    ui
}

fn ages(jira: Timestamp) -> Ages {
    Ages {
        jira: Some(jira),
        ..Ages::default()
    }
}

#[test]
fn a_new_age_leaves_the_rest_as_it_is() {
    let mut ui = Ui::demo();
    ui.command(":board");
    let before = ui.text();
    assert!(before.contains("synced 20s ago"), "{before}");

    let at = now() - SignedDuration::from_secs(3);
    ui.app.on_message(ToUi::Synced(ages(at)));

    let after = ui.text();
    assert!(after.contains("synced 3s ago"), "{after}");
    let expected = before.replace("synced 20s ago", " synced 3s ago");
    assert_eq!(after, expected);
}

#[test]
fn an_age_before_the_first_snapshot_does_no_harm() {
    let mut ui = Ui::fresh();
    ui.app.on_message(same_version());

    ui.app.on_message(ToUi::Synced(ages(now())));

    assert!(ui.shows("Loading..."));
}

#[test]
fn a_busy_service_is_named_with_the_local_time() {
    let ui = showing(with_pauses(vec![pause("Jira", Some(soon()))]));

    assert_eq!(ui.bottom().trim(), BUSY);
    assert!(ui.shows("paused, synced 20s ago"), "{}", ui.text());
}

#[test]
fn only_a_pause_of_jira_is_told_with_the_age() {
    let data = Snapshot {
        problems: vec!["Jira: The login was rejected.".into()],
        ..with_pauses(vec![pause("GitHub", Some(soon()))])
    };
    let ui = showing(data);

    assert!(!ui.shows("paused"), "{}", ui.text());
    let line = "GitHub wants no requests before 14:05:30. (1 more)";
    assert_eq!(ui.bottom().trim(), line);
}

#[test]
fn a_sync_by_hand_says_until_when_it_waits() {
    let mut ui = showing(with_pauses(vec![pause("Jira", Some(soon()))]));

    let effects = ui.command(":sync");

    assert_eq!(effects, [Effect::Send(ToEngine::Sync)]);
    let line = format!("{BUSY} The sync waits until then.");
    assert_eq!(ui.bottom().trim(), line);
}

#[test]
fn a_sync_after_a_rejected_login_does_not_wait() {
    let problem = "Jira: The login was rejected.";
    let mut ui = showing(Snapshot {
        problems: vec![problem.into()],
        ..with_pauses(vec![pause("Jira", None)])
    });
    assert!(ui.shows("paused, synced 20s ago"), "{}", ui.text());

    let effects = ui.command(":sync");

    assert_eq!(effects, [Effect::Send(ToEngine::Sync)]);
    assert_eq!(ui.bottom().trim(), problem);
}

#[test]
fn without_an_engine_a_sync_promises_nothing() {
    let mut ui = showing(with_pauses(vec![pause("Jira", Some(soon()))]));
    ui.app.on_message(ToUi::Bye);

    assert_eq!(ui.command(":sync"), []);

    assert!(ui.bottom().contains("isn't running"), "{}", ui.bottom());
}

#[test]
fn a_pause_before_the_first_data_is_not_loading() {
    let data = Snapshot {
        synced_at: None,
        ..without_data(with_pauses(vec![pause("Jira", Some(soon()))]))
    };
    let mut ui = showing(data);
    ui.command(":board");

    assert!(ui.shows("No data from Jira yet."), "{}", ui.text());
    assert!(ui.shows("paused, not synced yet"), "{}", ui.text());
    assert_eq!(ui.bottom().trim(), BUSY);
}

#[test]
fn a_pause_that_ends_on_another_day_says_which() {
    // 14:00 plus ten hours is midnight.
    let midnight = now() + SignedDuration::from_hours(10);
    for (until, time) in [
        (midnight - SignedDuration::from_secs(1), "23:59:59"),
        (midnight, "DAY, 00:00:00"),
    ] {
        let mut ui = showing(with_pauses(vec![pause("Jira", Some(until))]));
        let day = until.to_zoned_datetime(tz::offset(2).to_time_zone());
        let time = time.replace("DAY", &day.strftime("%-d %b").to_string());
        let line = format!("Jira wants no requests before {time}.");
        assert_eq!(ui.bottom().trim(), line);

        ui.command(":sync");

        let line = format!("{line} The sync waits until then.");
        assert_eq!(ui.bottom().trim(), line);
    }
}

/// The engine may say a bit later that it's over.
#[test]
fn a_pause_whose_time_has_come_is_left_out() {
    for seconds in [0, 60] {
        let over = now() - SignedDuration::from_secs(seconds);
        let mut ui = showing(with_pauses(vec![pause("Jira", Some(over))]));

        assert!(!ui.shows("paused"), "{}", ui.text());
        assert!(!ui.shows("wants no requests"), "{}", ui.text());
        ui.command(":sync");
        assert!(!ui.shows("wants no requests"), "{}", ui.text());
    }
}

/// The service wants a longer pause than the engine makes.
#[test]
fn a_shortened_pause_says_when_jira_is_asked_again() {
    // 14:00 here.
    for (minutes, time) in [(30, "14:30"), (60, "15:00"), (601, "11 Mar, 00:01")] {
        let until = now() + SignedDuration::from_mins(minutes);
        let shortened = Pause {
            is_shortened: true,
            ..pause("Jira", Some(until))
        };
        let mut ui = showing(with_pauses(vec![shortened]));
        let line = format!("cruisectl asks Jira again at {time}.");
        assert_eq!(ui.bottom().trim(), line);

        ui.command(":sync");

        assert_eq!(
            ui.bottom().trim(),
            format!("{line} The sync waits until then.")
        );
    }
}

//! What My work, Backlog, Pipelines and Log have in common.

use cruisectl::domain::{Actor, ItemRef, LogEntry, Snapshot, Stage, StoryKey};
use cruisectl::protocol::ToUi;
use cruisectl::ui::app::App;
use cruisectl::ui::keymap::KeyMap;
use cruisectl::ui::screens;
use cruisectl::ui::{Cmd, ScreenId};
use jiff::{SignedDuration, Timestamp, tz::TimeZone};
use ratatui::style::Modifier;

use super::support::*;

/// The rows above the screen: sprint, tabs, keys and a rule.
const HEADER: u16 = 4;

pub fn ago(minutes: i64) -> Timestamp {
    now() - SignedDuration::from_mins(minutes)
}

pub fn story_key(name: &str) -> StoryKey {
    StoryKey(name.into())
}

/// One of the real screens, opened with its command.
pub fn open(command: &str, data: Snapshot) -> Ui {
    let mut ui = Ui::showing(data);
    ui.command(command);
    ui
}

/// Like [`open`], for someone in another time zone.
pub fn open_in(zone: TimeZone, command: &str, data: Snapshot) -> Ui {
    let app = App::new(KeyMap::default()).with_time_zone(zone);
    let mut ui = Ui::with(app);
    receive(&mut ui, data);
    ui.command(command);
    ui
}

pub fn receive(ui: &mut Ui, data: Snapshot) {
    ui.app.on_message(ToUi::Snapshot(Box::new(data)));
}

/// The highlighted row, or an empty text if there is none.
pub fn cursor_row(ui: &Ui) -> String {
    let buffer = ui.buffer();
    let is_on = |y: &u16| buffer[(1, *y)].modifier.contains(Modifier::REVERSED);
    let row = (HEADER..buffer.area.height).find(is_on);
    row.map(|y| lines(&buffer).swap_remove(usize::from(y)))
        .unwrap_or_default()
}

/// Moves the cursor from the top to the first row with the text.
pub fn go_to(ui: &mut Ui, text: &str) {
    ui.keys("gg");
    for _ in 0..40 {
        if cursor_row(ui).contains(text) {
            return;
        }
        ui.keys("j");
    }
    panic!("no row with {text:?} in\n{}", ui.text());
}

/// The number of the first line with the text.
pub fn line_of(ui: &Ui, text: &str) -> usize {
    let mut lines = ui.lines().into_iter();
    lines
        .position(|line| line.contains(text))
        .unwrap_or_else(|| panic!("no {text:?} in\n{}", ui.text()))
}

pub fn assert_order(ui: &Ui, texts: &[&str]) {
    let places: Vec<usize> = texts.iter().map(|text| line_of(ui, text)).collect();
    assert!(places.is_sorted(), "{texts:?} {places:?}\n{}", ui.text());
}

pub fn assert_shows(ui: &Ui, texts: &[&str]) {
    for text in texts {
        assert!(ui.shows(text), "no {text:?} in\n{}", ui.text());
    }
}

pub fn log_entry(minutes: i64, actor: Actor, what: &str, target: &str, result: &str) -> LogEntry {
    LogEntry {
        at: ago(minutes),
        actor,
        what: what.into(),
        target: Some(target.into()),
        result: result.into(),
        id: None,
        stage: Stage::Finished,
        site: None,
    }
}

/// A morning of work, newest first as the engine sends it.
pub fn with_log(mut data: Snapshot) -> Snapshot {
    let claude = || Actor::Agent("claude".into());
    data.log = vec![
        log_entry(
            3,
            Actor::Me,
            "Move to Done",
            "PAY-133",
            "PAY-133 needs one more approval first.",
        ),
        log_entry(35, claude(), "Finish the work", "PAY-142", "Done"),
        log_entry(36, Actor::Engine, "Push the branch", "PAY-142", "Done"),
        log_entry(95, Actor::Me, "Add to Sprint 42", "PAY-158", "Done"),
        log_entry(26 * 60, claude(), "Start the story", "PAY-142", "Done"),
        log_entry(5 * 24 * 60, Actor::Me, "Move up", "PAY-160", "Done"),
    ];
    data
}

pub fn without_data(data: Snapshot) -> Snapshot {
    Snapshot {
        sprints: Vec::new(),
        stories: Vec::new(),
        prs: Vec::new(),
        runs: Vec::new(),
        sessions: Vec::new(),
        log: Vec::new(),
        ..data
    }
}

#[test]
fn a_filter_without_matches_says_so_even_on_an_empty_screen() {
    for data in [with_log(snapshot()), without_data(snapshot())] {
        for command in [":work", ":backlog", ":pipelines", ":log"] {
            let mut ui = open(command, data.clone());
            ui.keys("/zzz");
            // Nothing else is on the screen, also after the prompt is closed.
            for _ in 0..2 {
                let body = &ui.lines()[usize::from(HEADER)..23];
                let mut texts = body.iter().filter(|line| !line.is_empty());
                let text = texts.next().map(|line| line.trim());
                assert_eq!(text, Some("Nothing matches \"zzz\"."), "{command}");
                assert_eq!(texts.next(), None, "{command}");
                ui.key(ENTER);
            }
        }
    }
}

#[test]
fn a_kept_filter_stays_visible_until_esc() {
    let cases = [
        (":work", "retry", "PAY-142", "PAY-139"),
        (":backlog", "PDF", "PAY-161", "PAY-160"),
        (":pipelines", "nightly", "Nightly e2e", "Deploy production"),
        (":log", "FINISH", "Finish the work", "Push the branch"),
    ];
    for (command, filter, shown, hidden) in cases {
        let mut ui = open(command, with_log(snapshot()));
        ui.keys(&format!("/{filter}"));
        ui.key(ENTER);
        assert_shows(&ui, &[&format!("Filter: {filter}"), "1 of 1", shown]);
        assert!(!ui.shows(hidden), "{command}\n{}", ui.text());
        assert!(cursor_row(&ui).contains(shown), "{command}");

        ui.key(ESC);
        assert!(!ui.shows("Filter:"), "{command}");
        assert_shows(&ui, &[hidden]);
    }
}

/// What `Enter` would open after some commands on a screen of its own.
fn current(id: ScreenId, data: &Snapshot, filter: &str, cmds: &[Cmd]) -> Option<ItemRef> {
    let mut pages = screens::all().into_iter();
    let mut page = pages.find(|page| page.id == id).expect("a known screen");
    page.screen.set_filter(filter);
    for cmd in cmds {
        page.screen.on_cmd(*cmd, data);
    }
    page.screen.current(data)
}

#[test]
fn enter_opens_the_item_under_the_cursor() {
    let story = |name: &str| Some(ItemRef::Story(story_key(name)));
    let down = [Cmd::MoveDown];
    let mut data = with_log(snapshot());

    assert_eq!(
        current(ScreenId::Work, &data, "", &[]),
        Some(ItemRef::Run(2))
    );
    assert_eq!(current(ScreenId::Work, &data, "", &down), story("PAY-129"));
    assert_eq!(
        current(ScreenId::Backlog, &data, "", &down),
        story("PAY-157")
    );
    let run = current(ScreenId::Pipelines, &data, "", &down);
    assert_eq!(run, Some(ItemRef::Run(2)));
    assert_eq!(current(ScreenId::Log, &data, "", &down), story("PAY-142"));
    // The same key can be another story there.
    data.log[1].site = Some("old.atlassian.net".into());
    assert_eq!(current(ScreenId::Log, &data, "", &down), None);

    let pr = data.prs[0].id.clone();
    data.log[0].target = Some(pr.to_string());
    assert_eq!(
        current(ScreenId::Log, &data, "", &[]),
        Some(ItemRef::Pr(pr))
    );
    data.log[0].target = Some("PAY-155, PAY-157".into());
    assert_eq!(current(ScreenId::Log, &data, "", &[]), None);
}

#[test]
fn enter_opens_nothing_that_the_filter_hides() {
    let data = with_log(snapshot());
    for id in [
        ScreenId::Work,
        ScreenId::Backlog,
        ScreenId::Pipelines,
        ScreenId::Log,
    ] {
        assert_eq!(current(id, &data, "zzz", &[Cmd::MoveDown]), None, "{id:?}");
    }
}

#[test]
fn headings_are_skipped() {
    for command in [":work", ":backlog", ":pipelines", ":log"] {
        let mut ui = open(command, with_log(snapshot()));
        ui.keys("gg");
        let mut rows = vec![cursor_row(&ui)];
        for _ in 0..20 {
            ui.keys("j");
            rows.push(cursor_row(&ui));
        }
        rows.dedup();
        assert!(rows.len() > 4, "{command} {rows:?}");
        assert!(rows.iter().all(|row| row.starts_with("   ")), "{rows:?}");
        ui.keys("gg");
        assert_eq!(cursor_row(&ui), rows[0]);
        ui.keys("G");
        assert_eq!(Some(cursor_row(&ui)), rows.pop());
    }
}

#[test]
fn a_long_list_scrolls_and_says_where_you_are() {
    let mut data = snapshot();
    let last = data.stories.last().expect("a story").clone();
    data.stories = (0..40)
        .map(|number| {
            let mut story = last.clone();
            story.key = story_key(&format!("LONG-{number}"));
            story.sprint = None;
            story.rank = number;
            story
        })
        .collect();
    data.sprints.clear();
    let mut ui = open(":backlog", data);
    assert_shows(&ui, &["Backlog", "LONG-0 ", "1 of 40"]);

    ui.keys("G");
    assert!(cursor_row(&ui).contains("LONG-39"), "{}", ui.text());
    assert_shows(&ui, &["40 of 40"]);
    ui.ctrl('u');
    assert_shows(&ui, &["31 of 40"]);
    ui.keys("gg");
    assert_shows(&ui, &["Backlog", "1 of 40"]);
}

#[test]
fn control_characters_never_reach_the_screen() {
    let evil = "\u{1b}[31mred\u{202e}\nnext";
    let mut data = with_log(snapshot());
    for story in &mut data.stories {
        story.title = evil.into();
        story.status.name = evil.into();
    }
    for sprint in &mut data.sprints {
        sprint.name = evil.into();
    }
    for run in &mut data.runs {
        run.workflow = evil.into();
        let jobs = run.jobs.iter_mut().flatten();
        jobs.for_each(|job| job.name = evil.into());
    }
    for entry in &mut data.log {
        entry.what = evil.into();
        entry.result = evil.into();
    }
    for command in [":work", ":backlog", ":pipelines", ":log"] {
        let mut ui = open(command, data.clone());
        ui.size = (120, 30);
        ui.read_changed(super::detail_support::log_of(vec![evil.into()]));
        assert_shows(&ui, &["[31mred"]);
        assert!(!ui.shows("\u{1b}") && !ui.shows("\u{202e}"), "{command}");
    }
}

#[test]
fn every_screen_draws_at_every_size() {
    let mut data = with_log(snapshot());
    for story in &mut data.stories {
        story.title = "日本語 👨‍👩‍👧‍👦 e\u{301}".repeat(9);
        story.key = StoryKey(format!("{}{}", "VERYLONG".repeat(4), story.key));
    }
    for command in [":work", ":backlog", ":pipelines", ":log"] {
        let mut ui = open(command, data.clone());
        for width in (80..=170).step_by(3) {
            for height in [24, 25, 30, 45] {
                ui.size = (width, height);
                ui.buffer();
            }
        }
    }
}

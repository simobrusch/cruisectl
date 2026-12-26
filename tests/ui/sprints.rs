//! Creating, starting and completing sprints.

use std::collections::BTreeSet;

use cruisectl::domain::{
    Denied, IssueId, Right, Snapshot, Sprint, SprintAnswer, SprintFacts, SprintItem, SprintReport,
    SprintRequest, SprintState, StoryKey,
};
use cruisectl::protocol::{ToEngine, ToUi};
use cruisectl::ui::app::Effect;
use insta::assert_snapshot;
use jiff::Timestamp;

use super::support::*;

fn at(time: &str) -> Timestamp {
    time.parse().expect("valid timestamp")
}

fn sprint(id: u64, state: SprintState) -> SprintFacts {
    SprintFacts {
        id,
        name: format!("Sprint {id}"),
        goal: "Pay by card".into(),
        state,
        starts: None,
        ends: None,
    }
}

fn item(key: &str, title: &str) -> SprintItem {
    SprintItem {
        id: IssueId(key.into()),
        key: StoryKey(key.into()),
        title: title.into(),
        is_done: false,
        sub_task_of: None,
        is_on_board: true,
    }
}

fn report() -> SprintReport {
    let other = SprintItem {
        is_on_board: false,
        ..item("WEB-12", "Show the new card logos in the shop")
    };
    SprintReport {
        sprint: sprint(42, SprintState::Active),
        done: 3,
        open: vec![
            item("PAY-129", "Pay by invoice"),
            item("PAY-142", "Refunds"),
        ],
        elsewhere: vec![other],
        sub_tasks: Vec::new(),
        blocking: Vec::new(),
    }
}

/// The only question to the engine, with its number.
#[track_caller]
fn asked(effects: &[Effect]) -> (u64, SprintRequest) {
    match effects {
        [Effect::Send(ToEngine::Sprint { ask, request, .. })] => (*ask, (**request).clone()),
        other => panic!("one question, not {other:?}"),
    }
}

fn answer(ui: &mut Ui, ask: u64, answer: SprintAnswer) {
    let answer = Box::new(answer);
    ui.app.on_message(ToUi::Sprint { ask, answer });
}

/// The same report about a sprint that shares its name.
fn called_same(id: u64) -> SprintReport {
    let mut report = report();
    report.sprint.id = id;
    report.sprint.name = "Same".into();
    report
}

/// The box after the engine has looked into Sprint 42.
fn told(report: &SprintReport, note: Option<&str>) -> Ui {
    let mut ui = Ui::demo();
    let (ask, request) = asked(&ui.command(":sprint close"));
    assert_eq!(request, SprintRequest::BeforeEnd { sprint: 42 });
    assert!(ui.shows("Looking at Sprint 42..."), "{}", ui.text());
    let report = report.clone();
    let note = note.map(Into::into);
    answer(&mut ui, ask, SprintAnswer::End { report, note });
    ui
}

/// The first page before Sprint 43 starts, while Sprint 42 is still active.
fn starting() -> Ui {
    let mut ui = Ui::demo();
    let (ask, request) = asked(&ui.command(":sprint start"));
    assert_eq!(request, SprintRequest::BeforeStart { sprint: 43 });
    let sprint = sprint(43, SprintState::Future);
    let active = vec!["Sprint 42".into()];
    answer(&mut ui, ask, SprintAnswer::Start { sprint, active });
    ui
}

fn write(ui: &mut Ui, text: &str) -> Vec<Effect> {
    ui.ctrl('u');
    ui.keys(text);
    ui.key(ENTER)
}

#[test]
fn a_sprint_is_completed_step_by_step() {
    let mut ui = told(&report(), None);
    for text in [
        "Sprint 42 has 3 stories that are done, and 3 not done.",
        "PAY-129 Pay by invoice",
        "PAY-142 Refunds",
        "WEB-12 Show the new card logos in the shop",
    ] {
        assert!(ui.shows(text), "{text}\n{}", ui.text());
    }

    assert_eq!(ui.keys("y"), []);
    assert!(ui.shows("Where do the 2 open stories go?"), "{}", ui.text());
    // The next sprint comes first, and the one that ends is no place at all.
    assert!(ui.shows("Sprint 43"));
    assert!(ui.shows("The backlog"));
    assert_eq!(ui.keys("1"), []);
    assert!(ui.shows("Complete Sprint 42 (2 of 2)"), "{}", ui.text());

    ui.keys("Sprint 42");
    let (ask, request) = asked(&ui.key(ENTER));
    let wanted = SprintRequest::Complete {
        seen: report(),
        to: Some(43),
        typed: "Sprint 42".into(),
    };
    assert_eq!(request, wanted);
    assert!(ui.shows("Completing Sprint 42..."), "{}", ui.text());

    answer(
        &mut ui,
        ask,
        SprintAnswer::Done("Completed Sprint 42.".into()),
    );
    assert_eq!(ui.bottom(), " Completed Sprint 42.");
    assert!(!ui.shows("Complete Sprint 42 ("), "{}", ui.text());
}

#[test]
fn the_open_stories_can_go_to_the_backlog() {
    let mut ui = told(&report(), None);
    ui.keys("y2");
    ui.keys("Sprint 42");
    let (_, request) = asked(&ui.key(ENTER));
    assert!(matches!(request, SprintRequest::Complete { to: None, .. }));
}

/// Nothing takes it back, so a wrong name does nothing.
#[test]
fn only_the_name_of_the_sprint_completes_it() {
    let mut ui = told(&report(), None);
    ui.keys("y1");

    assert_eq!(ui.key(ENTER), []);
    assert!(ui.shows("Please type something."), "{}", ui.text());
    assert_eq!(write(&mut ui, "Sprint 43"), []);
    assert!(
        ui.shows("That isn't the name of the sprint."),
        "{}",
        ui.text()
    );
    assert_eq!(write(&mut ui, " Sprint  42 ").len(), 1);
}

#[test]
fn without_open_stories_nobody_asks_where_they_go() {
    let done = SprintReport {
        open: Vec::new(),
        elsewhere: Vec::new(),
        ..report()
    };
    let mut ui = told(&done, None);
    ui.keys("y");
    assert!(ui.shows("Type the name to complete"), "{}", ui.text());
    ui.keys("Sprint 42");
    let (_, request) = asked(&ui.key(ENTER));
    assert!(matches!(request, SprintRequest::Complete { to: None, .. }));
}

/// Jira ends no sprint with these, so the only way on is another look.
#[test]
fn open_sub_tasks_of_done_stories_stop_the_end() {
    let sub_task = SprintItem {
        sub_task_of: Some(StoryKey("PAY-155".into())),
        ..item("PAY-156", "Tell the shops")
    };
    let mut ui = told(
        &SprintReport {
            blocking: vec![sub_task],
            ..report()
        },
        None,
    );
    ui.size = (80, 40);
    assert!(
        ui.shows("PAY-156 Tell the shops (of PAY-155)"),
        "{}",
        ui.text()
    );
    assert!(ui.shows("done. Finish them"), "{}", ui.text());

    let (_, request) = asked(&ui.keys("y"));
    assert_eq!(request, SprintRequest::BeforeEnd { sprint: 42 });
}

#[test]
fn a_sprint_that_changed_is_shown_again_with_the_reason() {
    let ui = told(&report(), Some("The sprint changed in the meantime."));
    assert!(
        ui.shows("The sprint changed in the meantime."),
        "{}",
        ui.text()
    );
}

#[test]
fn a_failed_end_is_told_in_full_and_offers_another_look() {
    let mut ui = told(&report(), None);
    ui.keys("y1");
    ui.keys("Sprint 42");
    let (ask, _) = asked(&ui.key(ENTER));
    let why = "Sprint 42 stays open. Jira didn't move PAY-129, and the others wait for you.";
    answer(&mut ui, ask, SprintAnswer::Failed(why.into()));

    assert!(ui.shows("others wait for you."), "{}", ui.text());
    let (_, request) = asked(&ui.keys("y"));
    assert_eq!(request, SprintRequest::BeforeEnd { sprint: 42 });
}

#[test]
fn a_sprint_starts_with_dates_and_a_goal_after_a_yes() {
    let mut ui = starting();
    assert!(ui.shows("Sprint 42 is still active."), "{}", ui.text());
    assert!(ui.shows("> 2026-03-10"), "today: {}", ui.text());
    assert_eq!(ui.key(ENTER), []);
    assert!(ui.shows("> 2026-03-24"), "two weeks later: {}", ui.text());
    assert_eq!(ui.key(ENTER), []);
    assert!(ui.shows("> Pay by card"), "{}", ui.text());
    let (ask, request) = asked(&write(&mut ui, "Pay by phone"));
    let start = |agreed| SprintRequest::Start {
        seen: sprint(43, SprintState::Future),
        goal: "Pay by phone".into(),
        // It starts now, and not at midnight.
        starts: at("2026-03-10T12:00:01Z"),
        ends: at("2026-03-24T12:00:00Z"),
        agreed,
    };
    assert_eq!(request, start(None));

    let question = "Sprint 42 is still active. Start Sprint 43 as well?";
    let needs = SprintAnswer::NeedsConfirmation {
        question: question.into(),
        active: vec![42],
    };
    answer(&mut ui, ask, needs);
    assert!(ui.shows(question), "{}", ui.text());
    assert!(!ui.shows("more)"), "the form is no question: {}", ui.text());
    let (ask, request) = asked(&ui.keys("y"));
    assert_eq!(request, start(Some(vec![42])));
    answer(
        &mut ui,
        ask,
        SprintAnswer::Done("Started Sprint 43.".into()),
    );
    assert_eq!(ui.bottom(), " Started Sprint 43.");
    assert!(!ui.shows("Start Sprint 43 ("), "{}", ui.text());
}

/// Who says no may only want another date.
#[test]
fn after_a_no_everything_typed_is_still_there() {
    let mut ui = starting();
    write(&mut ui, "2026-03-12");
    ui.key(ENTER);
    let (ask, request) = asked(&write(&mut ui, ""));
    let SprintRequest::Start { goal, starts, .. } = request else {
        panic!("a start")
    };
    assert_eq!((goal.as_str(), starts), ("", at("2026-03-12T00:00:00Z")));
    let needs = SprintAnswer::NeedsConfirmation {
        question: "Start it?".into(),
        active: vec![42],
    };
    answer(&mut ui, ask, needs);

    assert_eq!(ui.keys("n"), []);

    assert!(ui.shows("> 2026-03-12"), "{}", ui.text());
    assert!(ui.shows("Start Sprint 43 (1 of 3)"), "{}", ui.text());
}

/// Nobody wants to lose its lines only because a sprint starts.
#[test]
fn a_goal_of_several_lines_stays_as_it_is() {
    let mut ui = Ui::demo();
    let (ask, _) = asked(&ui.command(":sprint start"));
    let sprint = SprintFacts {
        goal: "Pay by card\nand by phone".into(),
        ..sprint(43, SprintState::Future)
    };
    let active = Vec::new();
    answer(&mut ui, ask, SprintAnswer::Start { sprint, active });
    ui.key(ENTER);
    ui.key(ENTER);
    let (_, request) = asked(&ui.key(ENTER));
    let SprintRequest::Start { goal, .. } = request else {
        panic!("a start")
    };
    assert_eq!(goal, "Pay by card\nand by phone");
}

#[test]
fn days_that_make_no_sense_are_not_sent() {
    let mut ui = starting();
    assert_eq!(write(&mut ui, "tomorrow"), []);
    assert!(ui.shows("Write the day like 2026-01-31."), "{}", ui.text());
    write(&mut ui, "2026-03-12");
    assert_eq!(write(&mut ui, "2026-03-12"), []);
    assert!(ui.shows("The last day has to be after"), "{}", ui.text());
    write(&mut ui, "2026-03-13");
    assert!(ui.shows("(3 of 3)"), "{}", ui.text());
}

/// The box for the start of a sprint that already has these days.
fn planned(starts: &str, ends: &str) -> Ui {
    let mut ui = Ui::demo();
    let (ask, _) = asked(&ui.command(":sprint start"));
    let sprint = SprintFacts {
        starts: Some(at(starts)),
        ends: Some(at(ends)),
        ..sprint(43, SprintState::Future)
    };
    let active = Vec::new();
    answer(&mut ui, ask, SprintAnswer::Start { sprint, active });
    ui
}

#[test]
fn the_planned_days_of_a_sprint_are_offered() {
    let mut ui = planned("2026-03-16T09:00:00Z", "2026-03-27T16:00:00Z");
    assert!(ui.shows("> 2026-03-16"), "{}", ui.text());
    ui.key(ENTER);
    assert!(ui.shows("> 2026-03-27"), "{}", ui.text());
}

/// The next sprint is the usual place, and the backlog the last resort.
#[test]
fn a_future_sprint_is_offered_before_an_active_one() {
    let mut data = snapshot();
    let active = data.sprints.iter().find(|x| x.active).expect("a sprint");
    let other = Sprint {
        id: 41,
        name: "Sprint 41".into(),
        ..active.clone()
    };
    data.sprints.insert(0, other);
    let mut ui = Ui::showing(data);
    ui.command(":sprint close");
    let (ask, _) = asked(&ui.click("Complete Sprint 42"));
    let end = SprintAnswer::End {
        report: report(),
        note: None,
    };
    answer(&mut ui, ask, end);
    ui.keys("y");

    let text = ui.text();
    let at = |name: &str| text.find(name).unwrap_or_else(|| panic!("{name}\n{text}"));
    assert!(at("1  Sprint 43") < at("2  Sprint 41"), "{text}");
    assert!(at("2  Sprint 41") < at("3  The backlog"), "{text}");
}

/// Once the sprint has ended, nobody can take back where they went.
#[test]
fn open_stories_go_to_the_chosen_one_of_two_sprints_with_the_same_name() {
    for (key, id) in [("1", 43), ("2", 44)] {
        let mut ui = Ui::showing(with_sprints(1, &["Sprint 42", "Same", "Same", "Other"]));
        let (ask, _) = asked(&ui.command(":sprint close"));
        let end = SprintAnswer::End {
            report: report(),
            note: None,
        };
        answer(&mut ui, ask, end);
        ui.keys("y");
        let entries = ["1  Same  ID 43", "2  Same  ID 44", "3  Other  "];
        for entry in entries {
            assert!(ui.shows(entry), "{entry}\n{}", ui.text());
        }
        assert!(!ui.shows("Other  ID"), "{}", ui.text());

        ui.keys(key);
        ui.keys("Sprint 42");
        let (_, request) = asked(&ui.key(ENTER));
        let to_chosen = matches!(request, SprintRequest::Complete { to: Some(to), .. } if to == id);
        assert!(to_chosen, "{request:?}");
    }
}

#[test]
fn a_day_that_no_clock_reaches_keeps_the_box() {
    let mut ui = starting();
    assert_eq!(write(&mut ui, "9999-12-31"), []);
    assert!(ui.shows("That day is too far away."), "{}", ui.text());
    write(&mut ui, "2026-03-12");
    assert_eq!(write(&mut ui, "9999-12-31"), []);
    assert!(ui.shows("That day is too far away."), "{}", ui.text());
    assert!(ui.shows("> 9999-12-31"), "{}", ui.text());
}

/// A wrong year is easy to type, and the whole team would see it.
#[test]
fn a_sprint_that_is_already_over_does_not_start() {
    let mut ui = starting();
    // It may have begun without anybody telling Jira.
    write(&mut ui, "2025-03-10");
    assert_eq!(write(&mut ui, "2025-03-24"), []);
    assert!(ui.shows("That day is already over."), "{}", ui.text());
    write(&mut ui, "2026-03-09");
    assert!(ui.shows("That day is already over."), "{}", ui.text());
    write(&mut ui, "2026-03-10");
    assert!(ui.shows("(3 of 3)"), "{}", ui.text());
}

#[test]
fn open_sub_tasks_that_go_with_their_story_are_shown() {
    let sub_task = SprintItem {
        sub_task_of: Some(StoryKey("PAY-129".into())),
        ..item("PAY-130", "Print the invoice")
    };
    let all = SprintReport {
        sub_tasks: vec![sub_task],
        ..report()
    };
    let mut ui = told(&all, None);
    ui.size = (80, 40);
    let text = "PAY-130 Print the invoice (of PAY-129)";
    assert!(ui.shows(text), "{}", ui.text());
    // They aren't stories.
    assert!(ui.shows("and 3 not done."), "{}", ui.text());
}

#[test]
fn a_new_sprint_gets_the_next_number_and_keeps_its_text_if_jira_refuses() {
    let mut ui = Ui::demo();
    assert_eq!(ui.command(":sprint create"), []);
    assert!(ui.shows("> Sprint 44"), "{}", ui.text());
    ui.key(ENTER);
    let (ask, request) = asked(&write(&mut ui, "Refunds"));
    let wanted = SprintRequest::Create {
        name: "Sprint 44".into(),
        goal: "Refunds".into(),
    };
    assert_eq!(request, wanted);

    let why = "There is a Sprint 44 already. Pick another name.";
    answer(&mut ui, ask, SprintAnswer::Failed(why.into()));
    assert!(ui.shows(why), "{}", ui.text());
    write(&mut ui, "Sprint 45");
    assert!(ui.shows("> Refunds"), "{}", ui.text());
    assert_eq!(asked(&ui.key(ENTER)).0, ask + 1);
}

#[test]
fn the_key_lists_everything_that_can_be_done() {
    let mut ui = Ui::demo();
    assert_eq!(ui.keys("B"), []);
    for entry in ["Complete Sprint 42", "Start Sprint 43", "Create a sprint"] {
        assert!(ui.shows(entry), "{entry}\n{}", ui.text());
    }
    let (_, request) = asked(&ui.keys("1"));
    assert_eq!(request, SprintRequest::BeforeEnd { sprint: 42 });
}

/// The sprints of a board, from ID 42 on. Only the first ones are active.
fn with_sprints(active: usize, names: &[&str]) -> Snapshot {
    let sprints = (42..).zip(names).enumerate();
    let sprints = sprints.map(|(at, (id, name))| Sprint {
        id,
        name: (*name).into(),
        goal: String::new(),
        ends: None,
        active: at < active,
    });
    Snapshot {
        sprints: sprints.collect(),
        ..snapshot()
    }
}

#[test]
fn the_list_tells_sprints_with_the_same_name_apart() {
    let long = "The sprint with a name that is far too long for the list";
    let ends = [format!("{long}, part 1"), format!("{long}, part 2")];
    for [one, other] in [
        ["Same", "Same"],
        // These only look the same.
        ["Same", " Same\u{200b} "],
        [&ends[0], &ends[1]],
    ] {
        let mut ui = Ui::showing(with_sprints(1, &["Sprint 42", one, other]));
        ui.keys("B");
        let lines = ui.lines();
        for start in ["2  Start ", "3  Start "] {
            let id = if start.starts_with('2') {
                "ID 43"
            } else {
                "ID 44"
            };
            let line = lines.iter().find(|line| line.contains(start));
            assert!(line.is_some_and(|x| x.contains(id)), "{}", ui.text());
        }
        let (_, request) = asked(&ui.keys("3"));
        assert_eq!(request, SprintRequest::BeforeStart { sprint: 44 });
    }
}

#[test]
fn the_commands_tell_sprints_with_the_same_name_apart_too() {
    for (command, active) in [(":sprint start", 0), (":sprint close", 2)] {
        let mut ui = Ui::showing(with_sprints(active, &["Same", "Same"]));
        assert_eq!(ui.command(command), []);
        assert!(ui.shows("Same  ID 42"), "{command}\n{}", ui.text());
        let (_, request) = asked(&ui.click("Same  ID 43"));
        let expected = match active {
            0 => SprintRequest::BeforeStart { sprint: 43 },
            _ => SprintRequest::BeforeEnd { sprint: 43 },
        };
        assert_eq!(request, expected, "{command}");
    }
}

/// What there is to choose from, without the numbers and as a reader sees it.
fn entries(ui: &Ui) -> Vec<String> {
    let lines = ui.lines();
    let lines = lines.iter().filter_map(|line| {
        let text = line.split('│').max_by_key(|part| part.len())?.trim();
        let entry = text.strip_prefix(|c: char| c.is_ascii_digit())?;
        let words: Vec<&str> = entry.strip_prefix("  ")?.split_whitespace().collect();
        Some(words.join(" "))
    });
    lines.collect()
}

/// The list of `B`, and the question where the open stories of Sprint 42 go.
fn both_lists(names: &[&str]) -> [Vec<String>; 2] {
    let all: Vec<&str> = ["Sprint 42"].iter().chain(names).copied().collect();
    let mut ui = Ui::showing(with_sprints(1, &all));
    ui.keys("B");
    let steps = entries(&ui);
    let (ask, _) = asked(&ui.keys("1"));
    let end = SprintAnswer::End {
        report: report(),
        note: None,
    };
    answer(&mut ui, ask, end);
    ui.keys("y");
    let places = entries(&ui);
    // To complete one, to create one, and the backlog.
    assert_eq!(steps.len(), names.len() + 2, "{steps:?}");
    assert_eq!(places.len(), names.len() + 1, "{places:?}");
    [steps, places]
}

#[test]
fn no_two_entries_look_the_same() {
    let long = "x".repeat(29);
    let [one, other] = [1, 2].map(|end| format!("{long}{end}"));
    for names in [
        // The space is no reason to cut the last letter.
        [&*format!("{one} "), &*format!("{other} ")].as_slice(),
        &[&*format!(" {one}"), &*format!(" {other}")],
        // Nobody sees which spaces there are.
        &["Team A", "Team\u{a0}A"],
        &["Team A", "Team  A"],
        // The name of one looks like the entry of the other.
        &["Same", "Same", "Same  ID 44"],
        &["Backlog", "The backlog"],
    ] {
        for list in both_lists(names) {
            let all: BTreeSet<&String> = list.iter().collect();
            assert_eq!(all.len(), list.len(), "{names:?}: {list:#?}");
        }
    }
}

/// A slip of one key chooses the other one, and nothing takes the end back.
#[test]
fn every_box_says_which_of_two_sprints_with_the_same_name_ends() {
    let mut ui = Ui::showing(with_sprints(2, &["Same", "Same"]));
    ui.command(":sprint close");
    let (ask, request) = asked(&ui.keys("2"));
    assert_eq!(request, SprintRequest::BeforeEnd { sprint: 43 });
    assert!(ui.shows("┌ Complete Same  ID 43 ─"), "{}", ui.text());

    let end = SprintAnswer::End {
        report: called_same(43),
        note: None,
    };
    answer(&mut ui, ask, end);
    for text in ["Same (ID 43) has 3 stories", "completing Same (ID 43)?"] {
        assert!(ui.shows(text), "{text}\n{}", ui.text());
    }
    ui.keys("y");
    let title = "┌ Complete Same  ID 43 (1 of 2) ─";
    assert!(ui.shows(title), "{}", ui.text());
    ui.keys("1");
    let title = "┌ Complete Same  ID 43 (2 of 2) ─";
    assert!(ui.shows(title), "{}", ui.text());

    assert_eq!(write(&mut ui, "Same ID 43").len(), 1);
    assert!(ui.shows("┌ Complete Same  ID 43 ─"), "{}", ui.text());
    ui.app.on_disconnect();
    let unclear = "It's unclear whether Same (ID 43) was completed.";
    assert!(ui.bottom().contains(unclear), "{}", ui.bottom());
}

/// The name fits the wrong one as well, so it says nothing about which one is meant.
#[test]
fn the_name_alone_does_not_end_one_of_two_sprints_with_the_same_name() {
    // It doesn't matter whether the other one is active.
    for active in [1, 2] {
        let mut ui = Ui::showing(with_sprints(active, &["Same", "Same"]));
        let effects = ui.command(":sprint close");
        let (ask, _) = asked(&if active == 1 { effects } else { ui.keys("1") });
        let report = SprintReport {
            open: Vec::new(),
            ..called_same(42)
        };
        let end = SprintAnswer::End {
            report: report.clone(),
            note: None,
        };
        answer(&mut ui, ask, end);
        ui.keys("y");
        let question = "Type the name and the ID to complete the sprint";
        assert!(ui.shows(question), "{}", ui.text());
        assert!(ui.shows("Same ID 42 "), "{}", ui.text());

        for typed in ["Same", "42", "ID 42", "Same 42", "Same ID 43", "Same ID 4"] {
            assert_eq!(write(&mut ui, typed), [], "{typed}");
            let problem = "That isn't the name with the ID of the sprint.";
            assert!(ui.shows(problem), "{typed}\n{}", ui.text());
        }
        let (_, request) = asked(&write(&mut ui, " Same  ID 42 "));
        let wanted = SprintRequest::Complete {
            seen: report,
            to: None,
            // The engine compares it with the name in Jira.
            typed: "Same".into(),
        };
        assert_eq!(request, wanted);
    }
}

#[test]
fn every_box_says_which_of_two_sprints_with_the_same_name_starts() {
    let mut ui = Ui::showing(with_sprints(1, &["Same", "Same"]));
    let (ask, request) = asked(&ui.command(":sprint start"));
    assert_eq!(request, SprintRequest::BeforeStart { sprint: 43 });
    assert!(ui.shows("┌ Start Same  ID 43 ─"), "{}", ui.text());
    let sprint = SprintFacts {
        name: "Same".into(),
        ..sprint(43, SprintState::Future)
    };
    let active = vec!["Sa\u{202e}me (ID 42)".into()];
    answer(&mut ui, ask, SprintAnswer::Start { sprint, active });
    assert!(ui.shows("┌ Start Same  ID 43 (1 of 3) ─"), "{}", ui.text());
    for part in [
        "Same (ID 42) is still active.",
        "first day of",
        "Same (ID 43)?",
    ] {
        assert!(ui.shows(part), "{}", ui.text());
    }
    ui.key(ENTER);
    ui.key(ENTER);
    let (ask, _) = asked(&ui.key(ENTER));
    let needs = SprintAnswer::NeedsConfirmation {
        question: "Same (ID 42) is still active. Start Same (ID 43) as well?".into(),
        active: vec![42],
    };
    answer(&mut ui, ask, needs);
    assert!(ui.shows("Same (ID 42) is still active."), "{}", ui.text());
    assert!(!ui.shows("This is about"), "{}", ui.text());
}

#[test]
fn a_sprint_with_a_name_of_its_own_is_listed_without_an_id() {
    let mut ui = Ui::showing(with_sprints(1, &["Same", "same but longer"]));
    ui.keys("B");
    assert!(ui.shows("Start same but longer"), "{}", ui.text());
    assert!(!ui.shows("ID 4"), "{}", ui.text());
}

#[test]
fn the_mouse_completes_a_sprint_too() {
    let mut ui = Ui::demo();
    ui.command(":backlog");
    ui.size = (200, 45);
    assert_eq!(ui.click("B Sprints"), []);
    let (ask, _) = asked(&ui.click("Complete Sprint 42"));
    let end = SprintAnswer::End {
        report: report(),
        note: None,
    };
    answer(&mut ui, ask, end);
    assert_eq!(ui.click("y Yes"), []);
    assert_eq!(ui.double_click("The backlog"), []);
    ui.buffer();
    ui.app.on_paste("Sprint 42");
    let (ask, request) = asked(&ui.click("Enter Go on"));
    assert!(matches!(request, SprintRequest::Complete { to: None, .. }));
    assert_eq!(ui.click("Esc Close"), []);
    assert!(ui.bottom().contains("still on its way"), "{}", ui.bottom());

    // The box is gone, but the user still hears how it ends.
    answer(
        &mut ui,
        ask,
        SprintAnswer::Failed("Sprint 42 stays open.".into()),
    );
    assert!(
        ui.bottom().contains("Sprint 42 stays open."),
        "{}",
        ui.bottom()
    );
}

#[test]
fn a_closed_box_takes_no_late_look() {
    let mut ui = Ui::demo();
    let (ask, _) = asked(&ui.command(":sprint close"));
    ui.key(ESC);
    let end = SprintAnswer::End {
        report: report(),
        note: None,
    };
    answer(&mut ui, ask, end);
    assert!(!ui.shows("Please confirm"), "{}", ui.text());
}

#[test]
fn without_a_sprint_for_it_the_command_says_what_to_do() {
    let with = |active: bool| {
        let mut data = snapshot();
        data.sprints.retain(|sprint| sprint.active == active);
        Ui::showing(data)
    };
    let mut ui = with(true);
    assert_eq!(ui.command(":sprint start"), []);
    assert!(ui.bottom().contains("Create one with :sprint create."));
    let mut ui = with(false);
    assert_eq!(ui.command(":sprint close"), []);
    assert!(
        ui.bottom().contains("No sprint is active"),
        "{}",
        ui.bottom()
    );
}

#[test]
fn who_may_not_change_sprints_hears_it_before_typing() {
    let mut ui = Ui::showing(Snapshot {
        denied: vec![Denied {
            project: "PAY".into(),
            right: Right::Sprints,
        }],
        ..snapshot()
    });
    for command in [":sprint create", ":sprint start", ":sprint close"] {
        assert_eq!(ui.command(command), []);
        assert!(ui.bottom().contains("may not change sprints of PAY"));
    }
}

#[test]
fn what_is_lost_with_the_engine_is_unclear() {
    let mut ui = Ui::demo();
    ui.command(":sprint create");
    ui.key(ENTER);
    assert_eq!(ui.key(ENTER).len(), 1);
    ui.app.on_disconnect();
    assert!(
        ui.bottom()
            .contains("unclear whether Sprint 44 was created"),
        "{}",
        ui.bottom()
    );
    assert_eq!(ui.command(":sprint create"), []);
    assert!(ui.bottom().contains("The engine isn't running."));
}

#[test]
fn how_the_boxes_look() {
    let mut ui = told(&report(), None);
    for size in [(80, 24), (160, 45)] {
        ui.size = size;
        assert_snapshot!(format!("sprint_report_{}x{}", size.0, size.1), ui.text());
    }
    ui.size = (80, 24);
    ui.keys("y");
    assert_snapshot!("sprint_places_80x24", ui.text());
    ui.keys("1");
    assert_snapshot!("sprint_name_80x24", ui.text());
    assert_snapshot!("sprint_start_80x24", starting().text());
}

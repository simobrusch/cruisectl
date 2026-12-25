//! Sprints that are created, started and completed.

use jiff::Timestamp;

use super::fake::{Reply, after, failing};
use super::*;
use crate::domain::{
    Denied, Right, SprintAnswer, SprintFacts, SprintItem, SprintReport, SprintRequest, SprintState,
};
use crate::ports::NewSprint;

/// Long after any day on which these tests run.
const START: i64 = 4_000_000_000;
const END: i64 = 4_001_000_000;

pub(super) async fn ask(t: &Setup, request: SprintRequest) -> SprintAnswer {
    let answer = t.engine.sprint(None, request).await;
    t.engine.saved().await;
    answer
}

pub(super) async fn report(t: &Setup) -> SprintReport {
    match ask(t, SprintRequest::BeforeEnd { sprint: 42 }).await {
        SprintAnswer::End { report, note: None } => report,
        other => panic!("a report, not {other:?}"),
    }
}

pub(super) async fn complete(t: &Setup, seen: SprintReport, to: Option<u64>) -> SprintAnswer {
    let typed = "Sprint 42".into();
    ask(t, SprintRequest::Complete { seen, to, typed }).await
}

pub(super) fn names(items: &[SprintItem]) -> Vec<&str> {
    items.iter().map(|item| item.key.0.as_str()).collect()
}

pub(super) fn failure(answer: SprintAnswer) -> String {
    match answer {
        SprintAnswer::Failed(why) => why,
        other => panic!("a failure, not {other:?}"),
    }
}

/// What Jira was told to change.
pub(super) fn changes(t: &Setup) -> Vec<String> {
    let mut calls = t.fake.changes();
    calls.retain(|call| !call.starts_with("look into"));
    calls
}

pub(super) async fn state_of(t: &Setup, id: u64) -> SprintState {
    let sprint = t.fake.world.jira.sprint(id).await;
    sprint.expect("a sprint").state
}

pub(super) fn sub_task(name: &str, of: &str) -> SprintItem {
    SprintItem {
        id: IssueId(name.into()),
        key: key(name),
        title: "Tell the shop".into(),
        is_done: false,
        sub_task_of: Some(key(of)),
        is_on_board: false,
    }
}

pub(super) fn done_story(t: &Setup) -> String {
    let now = t.now();
    let mut stories = now.stories.iter().filter(|x| x.sprint == Some(42));
    let done = stories.find(|x| now.column_of(x) == now.done_column());
    done.expect("a story that is done").key.0.clone()
}

#[tokio::test(start_paused = true)]
async fn unfinished_stories_move_before_the_sprint_closes() {
    let t = synced_engine().await;
    let before = report(&t).await;
    let open: Vec<String> = names(&before.open).into_iter().map(String::from).collect();
    assert!(open.len() > 3 && before.done > 0);
    let later = t.ranked(Some(43));

    let answer = complete(&t, before, Some(43)).await;

    let text = format!(
        "Completed Sprint 42. {} stories went to Sprint 43. WEB-12 of another board went to its \
         backlog.",
        open.len()
    );
    assert_eq!(answer, SprintAnswer::Done(text));
    let moved = format!("sprint {}: Some(43)", open.join(" "));
    assert_eq!(changes(&t), [&moved, "drop 1 from 42", "close Sprint 42"]);
    assert_eq!(
        t.fake
            .calls()
            .iter()
            .rev()
            .find(|x| *x != "fetch")
            .map(String::as_str),
        Some("close Sprint 42")
    );
    assert_eq!(state_of(&t, 42).await, SprintState::Closed);
    assert_eq!(t.ranked_in_jira(Some(43)).await, [later, open].concat());
    // The user sees it at once.
    let sprints: Vec<u64> = t.now().sprints.iter().map(|sprint| sprint.id).collect();
    assert_eq!(sprints, [43]);
}

#[tokio::test(start_paused = true)]
async fn unfinished_stories_can_go_to_the_backlog() {
    let t = synced_engine().await;
    let before = report(&t).await;
    let open = names(&before.open).len();

    let answer = complete(&t, before, None).await;

    let SprintAnswer::Done(text) = answer else {
        panic!("{answer:?}")
    };
    let moved = format!("{open} stories went to the backlog.");
    assert!(text.contains(&moved), "{text}");
}

#[tokio::test(start_paused = true)]
async fn a_failed_move_keeps_the_sprint_open() {
    let lost = || PortError::NoAnswer("Jira didn't answer in time.".into());
    let replies = [
        failing(PortError::Refused("No.".into())),
        failing(PortError::Offline),
        failing(lost()),
        Reply {
            takes: 2,
            ..failing(lost())
        },
        Reply {
            refuses: &["PAY-155"],
            ..Reply::default()
        },
    ];
    for reply in replies {
        let t = synced_engine().await;
        let before = report(&t).await;
        t.fake.on_change(reply);

        let why = failure(complete(&t, before, Some(43)).await);

        assert!(why.starts_with("Sprint 42 stays open"), "{why}");
        assert_eq!(state_of(&t, 42).await, SprintState::Active, "{why}");
        assert!(!changes(&t).contains(&"close Sprint 42".into()));
        assert!(t.now().sprints.iter().any(|sprint| sprint.id == 42));
    }
}

#[tokio::test(start_paused = true)]
async fn open_subtasks_are_named() {
    let t = synced_engine().await;
    t.fake.put_beside(sub_task("WEB-7", &done_story(&t)));

    let before = report(&t).await;
    assert_eq!(names(&before.blocking), ["WEB-7"]);
    let why = failure(complete(&t, before, Some(43)).await);

    assert!(why.contains("WEB-7"), "{why}");
    assert_eq!(changes(&t), Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn stories_of_other_boards_are_shown() {
    let t = synced_engine().await;

    let report = report(&t).await;

    assert_eq!(names(&report.elsewhere), ["WEB-12"]);
    assert!(!names(&report.open).contains(&"WEB-12"));
}

#[tokio::test(start_paused = true)]
async fn only_the_typed_name_ends_a_sprint() {
    for typed in ["", "Sprint 4", "sprint 42", "Sprint 43"] {
        let t = synced_engine().await;
        let request = SprintRequest::Complete {
            seen: report(&t).await,
            to: Some(43),
            typed: typed.into(),
        };

        let why = failure(ask(&t, request).await);

        assert_eq!(
            why,
            "That isn't the name of the sprint, so nothing was changed."
        );
        assert_eq!(changes(&t), Vec::<String>::new());
    }
}

#[tokio::test(start_paused = true)]
async fn what_changed_since_the_user_looked_is_shown_again() {
    let t = synced_engine().await;
    let before = report(&t).await;
    t.elsewhere(set_sprint(&["PAY-160"], Some(42))).await;

    let answer = complete(&t, before.clone(), Some(43)).await;

    let SprintAnswer::End { report, note } = answer else {
        panic!("{answer:?}")
    };
    assert_eq!(report.open.len(), before.open.len() + 1);
    let text = "The sprint changed in the meantime. Nothing was done. Look at it again.";
    assert_eq!(note.as_deref(), Some(text));
    assert_eq!(changes(&t), Vec::<String>::new());

    // The board doesn't know that story yet, and it moves nevertheless.
    let answer = complete(&t, report, Some(43)).await;
    assert!(matches!(answer, SprintAnswer::Done(_)), "{answer:?}");
}

#[tokio::test(start_paused = true)]
async fn a_story_that_comes_while_the_others_move_keeps_the_sprint_open() {
    let t = synced_engine().await;
    let before = report(&t).await;
    t.fake.on_change(after(2));
    let engine = t.engine.clone();
    let request = SprintRequest::Complete {
        seen: before,
        to: Some(43),
        typed: "Sprint 42".into(),
    };
    let task = tokio::spawn(async move { engine.sprint(None, request).await });
    wait_ms(1000).await;
    t.elsewhere(set_sprint(&["PAY-160"], Some(42))).await;

    let why = failure(task.await.expect("an answer"));

    let text = "Sprint 42 stays open, because PAY-160 is still open in it. Look at it again. \
        These stories are already gone from it: ";
    assert!(why.starts_with(text), "{why}");
    assert_eq!(state_of(&t, 42).await, SprintState::Active);
}

/// Jira's search can lag behind our own change.
#[tokio::test(start_paused = true)]
async fn the_sprint_waits_until_jira_has_seen_that_the_stories_left() {
    for (looks, closes) in [(1, true), (9, false)] {
        let t = synced_engine().await;
        let before = report(&t).await;
        // The first look compares it with what the user saw.
        t.fake.lag(1 + looks);

        let answer = complete(&t, before, Some(43)).await;

        let is_done = matches!(answer, SprintAnswer::Done(_));
        assert_eq!(is_done, closes, "{looks}: {answer:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn after_a_lost_answer_jira_says_whether_the_sprint_is_closed() {
    for (takes, state) in [(1, SprintState::Closed), (0, SprintState::Active)] {
        let t = synced_engine().await;
        let before = report(&t).await;
        t.fake.on_sprint(Reply {
            takes,
            ..failing(PortError::NoAnswer("Jira didn't answer in time.".into()))
        });

        let answer = complete(&t, before, Some(43)).await;

        assert_eq!(state_of(&t, 42).await, state);
        let is_done = matches!(answer, SprintAnswer::Done(_));
        assert_eq!(is_done, state == SprintState::Closed, "{answer:?}");
        let closings = changes(&t).into_iter().filter(|x| x == "close Sprint 42");
        assert_eq!(closings.count(), 1);
    }
}

pub(super) async fn next_sprint(t: &Setup) -> (SprintFacts, Vec<String>) {
    match ask(t, SprintRequest::BeforeStart { sprint: 43 }).await {
        SprintAnswer::Start { sprint, active } => (sprint, active),
        other => panic!("a sprint to start, not {other:?}"),
    }
}

pub(super) async fn start(t: &Setup, seen: SprintFacts, agreed: Option<Vec<u64>>) -> SprintAnswer {
    let at = |second| Timestamp::from_second(second).expect("a time");
    let request = SprintRequest::Start {
        seen,
        goal: "Invoices".into(),
        starts: at(START),
        ends: at(END),
        agreed,
    };
    ask(t, request).await
}

#[tokio::test(start_paused = true)]
async fn a_second_active_sprint_is_named_first() {
    let t = synced_engine().await;
    let (sprint, active) = next_sprint(&t).await;
    assert_eq!(active, ["Sprint 42"]);

    let asked = SprintAnswer::NeedsConfirmation {
        question: "Sprint 42 is still active. Start Sprint 43 as well? The whole team sees this."
            .into(),
        active: vec![42],
    };
    for agreed in [None, Some(vec![])] {
        assert_eq!(start(&t, sprint.clone(), agreed).await, asked);
        assert_eq!(state_of(&t, 43).await, SprintState::Future);
    }

    let started = start(&t, sprint, Some(vec![42])).await;
    assert_eq!(started, SprintAnswer::Done("Started Sprint 43.".into()));
    assert_eq!(state_of(&t, 43).await, SprintState::Active);
    let now = t.now();
    let sprint = now.sprints.iter().find(|x| x.id == 43).expect("a sprint");
    assert!(sprint.active && sprint.goal == "Invoices");
}

#[tokio::test(start_paused = true)]
async fn every_start_asks_first() {
    let t = synced_engine().await;
    let before = report(&t).await;
    complete(&t, before, None).await;
    let (sprint, active) = next_sprint(&t).await;
    assert_eq!(active, Vec::<String>::new());

    let asked = SprintAnswer::NeedsConfirmation {
        question: "Start Sprint 43? The whole team sees this.".into(),
        active: vec![],
    };
    assert_eq!(start(&t, sprint, None).await, asked);
}

#[tokio::test(start_paused = true)]
async fn a_sprint_only_starts_if_it_is_as_the_user_saw_it() {
    let t = synced_engine().await;
    let (sprint, _) = next_sprint(&t).await;
    let seen = SprintFacts {
        goal: "Something else".into(),
        ..sprint.clone()
    };
    let why = failure(start(&t, seen, Some(vec![42])).await);
    assert_eq!(
        why,
        "Somebody changed Sprint 43 in the meantime. Look at it again."
    );

    start(&t, sprint.clone(), Some(vec![42])).await;
    let why = failure(start(&t, sprint, Some(vec![42])).await);
    assert_eq!(why, "Sprint 43 is active already.");
    assert_eq!(changes(&t), ["start Sprint 43"]);
}

#[tokio::test(start_paused = true)]
async fn a_sprint_ends_after_it_starts() {
    let t = synced_engine().await;
    let (seen, _) = next_sprint(&t).await;
    let at = Timestamp::from_second(START).expect("a time");
    let request = SprintRequest::Start {
        seen,
        goal: String::new(),
        starts: at,
        ends: at,
        agreed: Some(vec![42]),
    };

    assert_eq!(
        failure(ask(&t, request).await),
        "The sprint has to end after it starts."
    );
    assert_eq!(changes(&t), Vec::<String>::new());
}

async fn create(t: &Setup, name: &str) -> SprintAnswer {
    let request = SprintRequest::Create {
        name: name.into(),
        goal: String::new(),
    };
    ask(t, request).await
}

#[tokio::test(start_paused = true)]
async fn a_sprint_is_created_only_once() {
    let t = synced_engine().await;

    let created = SprintAnswer::Done("Created Sprint 44.".into());
    assert_eq!(create(&t, " Sprint  44 ").await, created);
    assert!(
        t.now()
            .sprints
            .iter()
            .any(|sprint| sprint.name == "Sprint 44")
    );

    let why = failure(create(&t, "Sprint 44").await);
    assert_eq!(why, "There is a Sprint 44 already. Pick another name.");
    assert_eq!(failure(create(&t, " ").await), "The sprint needs a name.");
    assert_eq!(changes(&t), ["create Sprint 44"]);
}

#[tokio::test(start_paused = true)]
async fn after_a_lost_answer_the_board_says_whether_the_sprint_is_there() {
    for takes in [1, 0] {
        let t = synced_engine().await;
        t.fake.on_sprint(Reply {
            takes,
            ..failing(PortError::NoAnswer("Jira didn't answer in time.".into()))
        });

        let answer = create(&t, "Sprint 44").await;

        let is_done = matches!(answer, SprintAnswer::Done(_));
        assert_eq!(is_done, takes == 1, "{answer:?}");
        assert_eq!(changes(&t), ["create Sprint 44"]);
    }
}

#[tokio::test(start_paused = true)]
async fn without_the_right_nothing_is_moved() {
    let t = synced_engine().await;
    let seen = report(&t).await;
    t.engine.lock().board.denied.push(Denied {
        project: "PAY".into(),
        right: Right::Sprints,
    });

    let text = "Your Jira account may not change sprints of PAY. Ask a Jira administrator.";
    assert_eq!(failure(complete(&t, seen, Some(43)).await), text);
    assert_eq!(failure(create(&t, "Sprint 44").await), text);
    assert_eq!(changes(&t), Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn the_log_has_every_change_of_a_sprint() {
    let t = synced_engine().await;
    create(&t, "Sprint 44").await;
    let (sprint, _) = next_sprint(&t).await;
    start(&t, sprint, Some(vec![42])).await;
    t.fake.on_sprint(failing(PortError::Refused("No.".into())));
    let seen = report(&t).await;
    let why = failure(complete(&t, seen, None).await);
    assert!(why.starts_with("Sprint 42 stays open. No. "), "{why}");

    let log = t.now().log.clone();
    let lines = log.iter().filter(|line| line.what.ends_with("a sprint"));
    let lines: Vec<_> = lines
        .map(|x| (x.what.as_str(), x.target.as_deref(), x.result.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            ("complete a sprint", Some("Sprint 42"), "No."),
            ("start a sprint", Some("Sprint 43"), "ok"),
            ("create a sprint", Some("Sprint 44"), "ok"),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn only_one_sprint_changes_at_a_time() {
    let t = synced_engine().await;
    let seen = report(&t).await;
    t.fake.on_change(after(2));
    let engine = t.engine.clone();
    let request = SprintRequest::Complete {
        seen,
        to: Some(43),
        typed: "Sprint 42".into(),
    };
    let task = tokio::spawn(async move { engine.sprint(None, request).await });
    wait_ms(1000).await;

    let why = failure(create(&t, "Sprint 44").await);

    assert_eq!(
        why,
        "Another change of a sprint is still on its way. Try again in a moment."
    );
    assert!(matches!(task.await, Ok(SprintAnswer::Done(_))));
}

/// A closed sprint takes nothing back.
#[tokio::test(start_paused = true)]
async fn the_moves_out_of_a_closed_sprint_cant_be_undone() {
    let t = synced_engine().await;
    let seen = report(&t).await;
    complete(&t, seen, Some(43)).await;

    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
}

/// Sprint 44 has the name of Sprint 42.
async fn with_same_names() -> Setup {
    let t = synced_engine().await;
    let new = NewSprint {
        name: "Sprint 42".into(),
        goal: String::new(),
    };
    t.fake.world.jira.create_sprint(&new).await.expect("made");
    t.engine.sync().await;
    t.engine.saved().await;
    t
}

fn last_target(t: &Setup) -> Option<String> {
    t.now()
        .log
        .iter()
        .max_by_key(|entry| entry.id)?
        .target
        .clone()
}

#[tokio::test(start_paused = true)]
async fn the_end_of_a_sprint_says_which_of_two_with_one_name_it_is() {
    let t = with_same_names().await;
    let before = report(&t).await;
    t.fake.on_change(failing(PortError::Refused("No.".into())));
    let why = failure(complete(&t, before.clone(), Some(44)).await);
    assert!(why.starts_with("Sprint 42 (ID 42) stays open. "), "{why}");
    t.fake.on_change(after(0));

    let open = names(&before.open).len();
    let answer = complete(&t, before, Some(44)).await;

    let text = format!(
        "Completed Sprint 42 (ID 42). {open} stories went to Sprint 42 (ID 44). WEB-12 of \
         another board went to its backlog."
    );
    assert_eq!(answer, SprintAnswer::Done(text));
    assert_eq!(last_target(&t).as_deref(), Some("Sprint 42 (ID 42)"));
}

#[tokio::test(start_paused = true)]
async fn the_start_of_a_sprint_says_which_of_two_with_one_name_it_is() {
    let t = with_same_names().await;
    let before = SprintRequest::BeforeStart { sprint: 44 };
    let SprintAnswer::Start { sprint, active } = ask(&t, before).await else {
        panic!("a sprint to start")
    };
    assert_eq!(active, ["Sprint 42 (ID 42)"]);
    // It is not a part of the name.
    assert_eq!(sprint.name, "Sprint 42");

    let asked = SprintAnswer::NeedsConfirmation {
        question: "Sprint 42 (ID 42) is still active. Start Sprint 42 (ID 44) as well? The whole \
                   team sees this."
            .into(),
        active: vec![42],
    };
    assert_eq!(start(&t, sprint.clone(), None).await, asked);
    let started = start(&t, sprint.clone(), Some(vec![42])).await;
    let text = "Started Sprint 42 (ID 44).";
    assert_eq!(started, SprintAnswer::Done(text.into()));
    assert_eq!(last_target(&t).as_deref(), Some("Sprint 42 (ID 44)"));

    let text = "Sprint 42 (ID 44) is active already.";
    let again = start(&t, sprint, Some(vec![42])).await;
    assert_eq!(failure(again), text);
    let look = ask(&t, SprintRequest::BeforeStart { sprint: 44 }).await;
    assert_eq!(failure(look), text);
}

#[tokio::test(start_paused = true)]
async fn a_moved_story_says_which_of_two_sprints_with_one_name_it_went_to() {
    let t = with_same_names().await;

    let moved = t.act(set_sprint(&["PAY-160"], Some(44))).await;

    let text = "Moved PAY-160 to Sprint 42 (ID 44).";
    assert_eq!(moved, ActionOutcome::Done(text.into()));
}

//! Changes that wait for another change of the same story.

use super::fake::{Reply, after};
use super::*;

/// Every call takes 700 ms.
pub fn slow() -> Reply {
    Reply {
        wait: Duration::from_millis(350),
        delay: Duration::from_millis(350),
        ..Reply::default()
    }
}

pub async fn slow_engine() -> Setup {
    let t = synced_engine().await;
    t.fake.on_change(slow());
    t
}

pub fn place(t: &Setup, name: &str) -> usize {
    let list = t.ranked(Some(42));
    let place = list.iter().position(|other| other == name);
    place.expect("in the sprint")
}

/// What the UI sends for one place down, seen from what it shows.
pub fn down(t: &Setup, name: &str) -> Action {
    let list = t.ranked(Some(42));
    let next = list.get(place(t, name) + 2);
    rank(name, next.map(String::as_str))
}

fn up(t: &Setup, name: &str) -> Action {
    let list = t.ranked(Some(42));
    rank(name, Some(&list[place(t, name) - 1]))
}

/// Starts it and lets some time pass, as between two key presses.
pub async fn press(t: &Setup, action: Action) -> JoinHandle<ActionOutcome> {
    let task = t.start(action).await;
    wait_ms(299).await;
    task
}

pub async fn all(tasks: Vec<JoinHandle<ActionOutcome>>) -> Vec<ActionOutcome> {
    let mut outcomes = Vec::new();
    for task in tasks {
        outcomes.push(task.await.expect("act"));
    }
    outcomes
}

/// What of it the user gets to read.
pub fn told(outcomes: &[ActionOutcome]) -> Vec<&ActionOutcome> {
    outcomes.iter().filter(|o| **o != done("")).collect()
}

#[tokio::test(start_paused = true)]
async fn four_quick_presses_move_a_story_four_places() {
    let t = slow_engine().await;
    let start = place(&t, "PAY-155");
    let mut tasks = Vec::new();

    for number in 1..=4 {
        tasks.push(press(&t, down(&t, "PAY-155")).await);
        assert_eq!(place(&t, "PAY-155"), start + number, "shown at once");
        assert_eq!(t.pending(), ["PAY-155"]);
    }

    let outcomes = all(tasks).await;
    assert!(
        outcomes.iter().all(|o| matches!(o, Done(_))),
        "{outcomes:?}"
    );
    assert_eq!(place(&t, "PAY-155"), start + 4);
    t.assert_order_as_in_jira("at the end").await;
    assert!(t.pending().is_empty());
    // The third press replaced the second one, which was not sent yet.
    assert_eq!(t.fake.changes().len(), 3);
    assert_eq!(t.now().log.len(), 3);
}

#[tokio::test(start_paused = true)]
async fn a_held_key_sends_and_logs_little() {
    let t = slow_engine().await;
    let mut tasks = Vec::new();
    for number in 0..33 {
        let action = if number % 2 == 0 {
            down(&t, "PAY-155")
        } else {
            up(&t, "PAY-155")
        };
        tasks.push(t.start(action).await);
        wait_ms(29).await;
    }

    all(tasks).await;

    assert_eq!(t.fake.changes().len(), 3);
    assert_eq!(t.now().log.len(), 3);
    assert_eq!(place(&t, "PAY-155"), 1);
    t.assert_order_as_in_jira("at the end").await;
}

#[tokio::test(start_paused = true)]
async fn moves_over_two_columns_and_ranks_add_up() {
    let t = slow_engine().await;
    let start = place(&t, "PAY-155");

    let tasks = vec![
        press(&t, move_to("PAY-155", "In Progress")).await,
        press(&t, move_to("PAY-155", "In Review")).await,
        press(&t, down(&t, "PAY-155")).await,
    ];
    assert_eq!(t.column("PAY-155"), "In Review");
    assert_eq!(place(&t, "PAY-155"), start + 1);
    all(tasks).await;

    let calls = t.fake.changes();
    assert_eq!(
        calls[..2],
        [
            "move PAY-155: To Do > In Progress",
            "move PAY-155: In Progress > In Review"
        ]
    );
    assert_eq!(calls.len(), 3);
    assert_eq!(t.column("PAY-155"), "In Review");
    t.assert_order_as_in_jira("at the end").await;
}

/// The third press replaces the second one, which was never sent.
#[tokio::test(start_paused = true)]
async fn quick_presses_move_a_story_over_three_columns() {
    let t = slow_engine().await;
    let mut tasks = Vec::new();
    for column in ["In Progress", "In Review", "Done"] {
        tasks.push(press(&t, move_to("PAY-155", column)).await);
        assert_eq!(t.column("PAY-155"), column, "shown at once");
    }

    let outcomes = all(tasks).await;

    assert_eq!(outcomes[2], done("Moved PAY-155 to Done."));
    assert_eq!(
        t.fake.changes(),
        [
            "move PAY-155: To Do > In Progress",
            "move PAY-155: In Progress > Done"
        ]
    );
}

/// There and back again while the first change is on its way.
#[tokio::test(start_paused = true)]
async fn a_move_to_where_the_story_is_by_then_is_not_sent() {
    let t = slow_engine().await;
    let first = press(&t, move_to("PAY-155", "In Progress")).await;
    let second = t.start(move_to("PAY-155", "In Review")).await;
    let third = t.start(move_to("PAY-155", "In Progress")).await;

    let outcomes = all(vec![first, second, third]).await;

    assert_eq!(told(&outcomes), [&done("Moved PAY-155 to In Progress.")]);
    assert_eq!(t.fake.changes().len(), 1);
    assert_eq!(t.now().log.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_that_worked_does_not_stop_what_waits() {
    let t = synced_engine().await;
    t.fake.on_change(after(60));
    let first = t.start(move_to("PAY-155", "In Progress")).await;
    let second = t.start(move_to("PAY-155", "In Review")).await;
    t.fake.on_change(Reply::default());

    all(vec![first, second]).await;

    assert_eq!(t.column("PAY-155"), "In Review");
    assert_eq!(t.fake.changes().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_question_comes_before_the_waiting() {
    let t = slow_engine().await;
    let first = press(&t, down(&t, "PAY-155")).await;
    let sprint = set_sprint(&["PAY-155"], Some(43));

    let asked = t.engine.act(t.me, 0, sprint.clone(), false).await;

    assert!(matches!(asked, NeedsConfirmation(_)), "{asked:?}");
    assert_eq!(t.pending(), ["PAY-155"]);
    let second = t.start(sprint).await;
    assert!(t.ranked(Some(43)).contains(&"PAY-155".to_string()));
    let outcomes = all(vec![first, second]).await;
    assert_eq!(outcomes[1], done("Moved PAY-155 to Sprint 43."));
    t.assert_order_as_in_jira("at the end").await;
}

/// The story becomes a colleague's while the change waits.
#[tokio::test(start_paused = true)]
async fn a_question_that_comes_up_later_is_asked_too() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let first = t.start(rank("PAY-155", None)).await;
    let engine = t.engine.clone();
    let me = t.me;
    let unasked = move_to("PAY-155", "In Progress");
    let second = tokio::spawn(async move { engine.act(me, 0, unasked, false).await });
    wait_ms(1).await;
    let lena = Some(crate::domain::Person {
        id: "lena".into(),
        name: "Lena".into(),
    });
    t.engine.change(|state| {
        let mut stories = state.board.stories.iter_mut();
        let story = stories.find(|story| story.key == key("PAY-155"));
        story.expect("story").assignee = lena;
    });

    let outcomes = all(vec![first, second]).await;

    assert_eq!(
        outcomes[1],
        asks("PAY-155 is Lena's story. Move it anyway?")
    );
    assert_eq!(t.fake.changes().len(), 1);
    assert_eq!(t.column("PAY-155"), "To Do");
}

/// One change of two stories, and one more for each of them.
#[tokio::test(start_paused = true)]
async fn a_change_of_two_stories_waits_for_both_and_keeps_its_turn() {
    let t = slow_engine().await;
    let first = t.start(move_to("PAY-155", "In Progress")).await;
    let both = t.start(set_sprint(&["PAY-155", "PAY-158"], Some(43))).await;
    let last = t.start(rank("PAY-158", Some("PAY-163"))).await;
    assert_eq!(t.pending(), ["PAY-155", "PAY-158"]);
    assert_eq!(t.ranked(Some(43))[0], "PAY-158");

    all(vec![first, both, last]).await;

    assert_eq!(
        t.fake.changes(),
        [
            "move PAY-155: To Do > In Progress",
            "sprint PAY-155 PAY-158: Some(43)",
            "rank PAY-158: PAY-163",
        ]
    );
    t.assert_order_as_in_jira("at the end").await;
}

#[tokio::test(start_paused = true)]
async fn the_neighbour_of_a_waiting_rank_is_busy() {
    let t = slow_engine().await;
    let first = t.start(move_to("PAY-155", "In Progress")).await;
    let second = t.start(rank("PAY-155", Some("PAY-142"))).await;
    let logged = t.now().log.len();

    let neighbour = t.act(rank("PAY-142", None)).await;

    let busy = "PAY-142 is still being changed. Try again in a moment.";
    assert_eq!(neighbour, failed(busy));
    assert_eq!(t.now().log.len(), logged, "such a refusal is not logged");
    all(vec![first, second]).await;
    t.assert_order_as_in_jira("at the end").await;
}

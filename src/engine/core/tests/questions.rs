//! What happens to a story while the user thinks about a question.

use super::fake::{Reply, after, failing};
use super::*;
use crate::domain::{Choice, Person};
use crate::engine::call::Call;

pub const REQUEST: u64 = 7;

fn ways() -> Vec<Choice> {
    vec![Choice {
        via: "51".into(),
        label: "Approve".into(),
    }]
}

/// The move that the user wants, or its answer.
pub fn finish(via: Option<&str>) -> Action {
    Action::MoveStory {
        key: key("PAY-142"),
        to: status("Done").id,
        via: via.map(Into::into),
        fields: Vec::new(),
    }
}

/// The question says what it is about, so the number does not matter.
pub fn undo_via(via: &str) -> Action {
    Action::Undo {
        change: 0,
        via: Some(via.into()),
        fields: Vec::new(),
    }
}

pub async fn ask(t: &Setup, action: Action, confirmed: bool) -> ActionOutcome {
    t.engine.act(t.me, REQUEST, action, confirmed).await
}

/// Jira wants to know the way for this action.
pub async fn choosing(t: &Setup, action: Action, confirmed: bool) {
    t.fake.on_change(failing(PortError::Choose(ways())));
    let outcome = ask(t, action, confirmed).await;
    assert!(
        matches!(outcome, ActionOutcome::Choose { .. }),
        "{outcome:?}"
    );
    t.fake.on_change(Reply::default());
}

/// Someone gives the story to this person.
fn give_to(t: &Setup, story: &str, name: &str) {
    let person = Person {
        id: name.to_lowercase(),
        name: name.into(),
    };
    t.engine.change(|state| {
        let mut stories = state.board.stories.iter_mut();
        let story = stories.find(|x| x.key == key(story));
        story.expect("on the board").assignee = Some(person);
    });
}

async fn colleague_moves_it(t: &Setup) {
    t.moved_elsewhere("PAY-142", "In Progress", "In Review")
        .await;
    t.engine.sync().await;
}

fn theirs() -> ActionOutcome {
    failed("PAY-142 is now in In Review.")
}

fn whose(name: &str) -> ActionOutcome {
    asks(&format!("PAY-142 is {name}'s story. Move it anyway?"))
}

pub fn last_via(t: &Setup) -> Option<String> {
    match t.fake.sent().last() {
        Some(Call::Move(change)) => change.via.clone(),
        other => panic!("{other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_does_not_overwrite_the_move_of_a_colleague() {
    let t = synced_engine().await;
    choosing(&t, finish(None), false).await;
    colleague_moves_it(&t).await;
    let sent = t.fake.changes().len();

    assert_eq!(ask(&t, finish(Some("51")), false).await, theirs());

    assert_eq!(t.fake.changes().len(), sent);
    assert_eq!(t.column("PAY-142"), "In Review");
}

#[tokio::test(start_paused = true)]
async fn a_yes_does_not_overwrite_the_move_of_a_colleague() {
    let t = synced_engine().await;
    give_to(&t, "PAY-142", "Lena");
    assert_eq!(ask(&t, finish(None), false).await, whose("Lena"));
    colleague_moves_it(&t).await;

    assert_eq!(ask(&t, finish(None), true).await, theirs());

    assert_eq!(t.fake.changes(), [""; 0]);
}

/// Jira's own answer was slower than the colleague.
#[tokio::test(start_paused = true)]
async fn a_move_during_the_call_counts_too() {
    let t = synced_engine().await;
    t.fake.on_change(Reply {
        delay: Duration::from_secs(5),
        ..failing(PortError::Choose(ways()))
    });
    let (engine, me) = (t.engine.clone(), t.me);
    let first = tokio::spawn(async move { engine.act(me, REQUEST, finish(None), false).await });
    wait_ms(1).await;
    t.moved_elsewhere("PAY-142", "In Progress", "In Review")
        .await;
    first.await.expect("act");
    t.engine.sync().await;
    t.fake.on_change(Reply::default());

    assert_eq!(ask(&t, finish(Some("51")), false).await, theirs());
}

#[tokio::test(start_paused = true)]
async fn choosing_a_way_is_no_yes_to_the_story_of_a_colleague() {
    let t = synced_engine().await;
    choosing(&t, finish(None), false).await;
    give_to(&t, "PAY-142", "Lena");
    let sent = t.fake.changes().len();

    assert_eq!(ask(&t, finish(Some("51")), false).await, whose("Lena"));
    assert_eq!(t.fake.changes().len(), sent);

    let moved = ask(&t, finish(Some("51")), true).await;
    assert_eq!(moved, done("Moved PAY-142 to Done."));
    assert_eq!(last_via(&t).as_deref(), Some("51"));
}

#[tokio::test(start_paused = true)]
async fn a_yes_is_only_for_the_owner_in_the_question() {
    let t = synced_engine().await;
    give_to(&t, "PAY-142", "Lena");
    assert_eq!(ask(&t, finish(None), false).await, whose("Lena"));
    give_to(&t, "PAY-142", "Jonas");

    assert_eq!(ask(&t, finish(None), true).await, whose("Jonas"));
    assert_eq!(t.fake.changes(), [""; 0]);

    // Nobody is asked twice about the same owner.
    choosing(&t, finish(None), true).await;
    let moved = ask(&t, finish(Some("51")), false).await;
    assert_eq!(moved, done("Moved PAY-142 to Done."));
}

#[tokio::test(start_paused = true)]
async fn an_answer_about_a_story_that_is_gone_says_so() {
    let t = synced_engine().await;
    choosing(&t, finish(None), false).await;
    t.engine.change(|state| {
        let stories = &mut state.board.stories;
        stories.retain(|story| story.key != key("PAY-142"));
    });

    let outcome = ask(&t, finish(Some("51")), false).await;

    assert_eq!(outcome, failed("Can't find PAY-142."));
}

/// The own change before it was still on its way when the question came.
#[tokio::test(start_paused = true)]
async fn an_own_change_in_between_is_no_colleague() {
    let t = synced_engine().await;
    give_to(&t, "PAY-142", "Lena");
    t.fake.on_change(Reply {
        delay: Duration::from_secs(5),
        ..failing(PortError::Refused("No.".into()))
    });
    let first = t.start(move_to("PAY-142", "In Review")).await;
    assert_eq!(ask(&t, finish(None), false).await, whose("Lena"));
    first.await.expect("act");
    assert_eq!(t.column("PAY-142"), "In Progress", "it was refused");
    t.fake.on_change(Reply::default());

    let moved = ask(&t, finish(None), true).await;

    assert_eq!(moved, done("Moved PAY-142 to Done."));
}

#[tokio::test(start_paused = true)]
async fn an_undo_asks_again_about_a_new_owner() {
    let t = synced_engine().await;
    t.act(finish(None)).await;
    choosing(&t, t.latest_undo(), false).await;
    give_to(&t, "PAY-142", "Lena");

    assert_eq!(ask(&t, undo_via("51"), false).await, whose("Lena"));

    let undone = ask(&t, undo_via("51"), true).await;
    assert_eq!(undone, done("Undone: moved PAY-142 to In Progress."));
    assert_eq!(last_via(&t).as_deref(), Some("51"));
}

#[tokio::test(start_paused = true)]
async fn an_answered_undo_leaves_the_move_of_a_colleague() {
    let t = synced_engine().await;
    t.act(finish(None)).await;
    choosing(&t, t.latest_undo(), false).await;
    t.moved_elsewhere("PAY-142", "Done", "In Review").await;
    t.engine.sync().await;
    let sent = t.fake.changes().len();

    assert_eq!(ask(&t, undo_via("51"), false).await, theirs());

    assert_eq!(t.fake.changes().len(), sent);
    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO), "it is over");
}

#[tokio::test(start_paused = true)]
async fn the_answers_of_an_undo_outlive_a_busy_story() {
    let t = synced_engine().await;
    t.act(finish(None)).await;
    choosing(&t, t.latest_undo(), false).await;
    t.fake.on_change(after(5));
    let engine = t.engine.clone();
    let action = rank("PAY-142", None);
    let theirs = tokio::spawn(async move { engine.act(Uuid::new_v4(), 1, action, true).await });
    wait_ms(1).await;

    assert_eq!(ask(&t, undo_via("51"), false).await, busy("PAY-142"));
    theirs.await.expect("act");

    let undone = ask(&t, undo_via("51"), false).await;
    assert_eq!(undone, done("Undone: moved PAY-142 to In Progress."));
}

/// One change after another, so that there are two to undo.
async fn two_changes(t: &Setup) {
    t.act(move_to("PAY-155", "In Progress")).await;
    t.act(finish(None)).await;
}

#[tokio::test(start_paused = true)]
async fn a_skipped_undo_makes_room_for_the_one_before_it() {
    let t = synced_engine().await;
    two_changes(&t).await;
    choosing(&t, t.latest_undo(), false).await;
    let sent = t.fake.changes().len();

    let undone = ask(&t, Action::SkipUndo, false).await;

    assert_eq!(undone, done("Undone: moved PAY-155 to To Do."));
    assert_eq!(
        t.fake.changes()[sent..],
        ["move PAY-155: In Progress > To Do"]
    );
    assert_eq!(t.column("PAY-142"), "Done", "it stays as it is");
    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
}

/// The yes was for the undo that is skipped now.
#[tokio::test(start_paused = true)]
async fn the_undo_after_a_skipped_one_asks_for_itself() {
    let t = synced_engine().await;
    two_changes(&t).await;
    choosing(&t, t.latest_undo(), true).await;
    give_to(&t, "PAY-155", "Lena");
    let sent = t.fake.changes().len();

    let outcome = ask(&t, Action::SkipUndo, false).await;

    let question = "PAY-155 is Lena's story. Move it anyway?";
    assert_eq!(outcome, asks(question));
    assert_eq!(t.fake.changes().len(), sent);
    let undone = ask(&t, t.latest_undo(), true).await;
    assert_eq!(undone, done("Undone: moved PAY-155 to To Do."));
}

#[tokio::test(start_paused = true)]
async fn skipping_the_last_undo_sends_nothing() {
    let t = synced_engine().await;
    t.act(finish(None)).await;
    choosing(&t, t.latest_undo(), false).await;
    let sent = t.fake.changes().len();

    let outcome = ask(&t, Action::SkipUndo, false).await;

    assert_eq!(outcome, failed("There is no older change to undo."));
    assert_eq!(t.fake.changes().len(), sent);
    let undone = done("Undone: moved PAY-142 to In Progress.");
    assert_eq!(t.undo().await, undone, "it wasn't forgotten");
}

#[tokio::test(start_paused = true)]
async fn an_undo_is_only_skipped_once_the_one_before_it_starts() {
    let t = synced_engine().await;
    two_changes(&t).await;
    choosing(&t, t.latest_undo(), false).await;
    t.fake.on_change(after(5));
    let engine = t.engine.clone();
    let action = rank("PAY-155", None);
    let theirs = tokio::spawn(async move { engine.act(Uuid::new_v4(), 1, action, true).await });
    wait_ms(1).await;

    assert_eq!(ask(&t, Action::SkipUndo, false).await, busy("PAY-155"));

    theirs.await.expect("act");
    let undone = done("Undone: moved PAY-142 to In Progress.");
    assert_eq!(t.undo().await, undone, "the skipped one is still there");
}

/// Cancelled ones are never answered, and nobody says so.
#[tokio::test(start_paused = true)]
async fn only_the_last_ten_questions_of_a_client_are_kept() {
    let t = synced_engine().await;
    give_to(&t, "PAY-142", "Lena");
    let other = Uuid::new_v4();
    let ask = async |client, number| t.engine.act(client, number, finish(None), false).await;
    assert_eq!(ask(other, 1).await, whose("Lena"));
    for number in 1..=25 {
        assert_eq!(ask(t.me, number).await, whose("Lena"));
    }

    t.engine.change(|state| {
        let mut kept: Vec<_> = state.questions.keys().copied().collect();
        kept.sort_by_key(|(client, number)| (*client == t.me, *number));
        let mine = (16..=25).map(|number| (t.me, number));
        let expected: Vec<_> = [(other, 1)].into_iter().chain(mine).collect();
        assert_eq!(kept, expected);
    });
}

/// It came in between, so nobody means it.
#[tokio::test(start_paused = true)]
async fn skipping_never_takes_back_a_newer_change() {
    let t = synced_engine().await;
    two_changes(&t).await;
    choosing(&t, t.latest_undo(), false).await;
    t.engine
        .act(t.me, 8, move_to("PAY-158", "In Progress"), true)
        .await;

    let undone = ask(&t, Action::SkipUndo, false).await;

    assert_eq!(undone, done("Undone: moved PAY-155 to To Do."));
    assert_eq!(t.column("PAY-158"), "In Progress");
}

#[tokio::test(start_paused = true)]
async fn without_a_question_there_is_nothing_to_skip() {
    let t = synced_engine().await;
    t.act(finish(None)).await;

    assert_eq!(
        ask(&t, Action::SkipUndo, true).await,
        failed(NOTHING_TO_UNDO)
    );

    assert_eq!(t.column("PAY-142"), "Done");
}

//! What the engine tells a client that it can undo, and which number it takes.

use super::fake::{Reply, after, failing};
use super::shape::refusing;
use super::*;

/// What the offer names.
fn offered(t: &Setup) -> Option<String> {
    t.offer().map(|offer| offer.what)
}

/// Like [`Setup::act`], with a number of its own as in the UI.
async fn act(t: &Setup, request: u64, action: Action) -> ActionOutcome {
    t.engine.act(t.me, request, action, true).await
}

/// Starts it and returns once it waits for Jira.
async fn start(t: &Setup, request: u64, action: Action) -> JoinHandle<ActionOutcome> {
    let (engine, me) = (t.engine.clone(), t.me);
    let task = tokio::spawn(async move { engine.act(me, request, action, true).await });
    wait_ms(1).await;
    task
}

#[tokio::test(start_paused = true)]
async fn the_offer_names_the_story_and_its_place() {
    let four = ["PAY-151", "PAY-155", "PAY-157", "PAY-158"];
    for (action, what) in [
        (move_to("PAY-142", "Done"), "PAY-142 to Done"),
        (rank("PAY-151", Some("PAY-157")), "PAY-151 before PAY-157"),
        (rank("PAY-151", None), "PAY-151 to the end"),
        (
            set_sprint(&["PAY-160", "PAY-161"], Some(43)),
            "PAY-160, PAY-161 to Sprint 43",
        ),
        (set_sprint(&four, None), "4 stories to the backlog"),
    ] {
        let t = synced_engine().await;
        assert_eq!(t.offer(), None);

        act(&t, 5, action).await;

        let offer = t.offer().expect(what);
        assert_eq!((offer.request, offer.what.as_str()), (5, what));
    }
}

/// Those that were there already did not move, so they don't go back.
#[tokio::test(start_paused = true)]
async fn the_offer_names_only_the_stories_that_moved() {
    let t = synced_engine().await;

    t.act(set_sprint(&["PAY-142", "PAY-160"], Some(42))).await;

    assert_eq!(offered(&t).as_deref(), Some("PAY-160 to Sprint 42"));
}

#[tokio::test(start_paused = true)]
async fn a_change_that_moved_nothing_offers_no_undo() {
    let nothing = [
        move_to("PAY-142", "In Progress"),
        rank("PAY-142", Some("PAY-151")),
        set_sprint(&["PAY-142"], Some(42)),
    ];
    for action in nothing {
        let t = synced_engine().await;
        t.fake.on_change(after(5));
        let task = t.start(action.clone()).await;
        assert_eq!(t.offer(), None, "{action:?} is on its way");
        task.await.expect("act");
        assert_eq!(t.offer(), None, "{action:?}");

        // The change before it can still be undone.
        t.fake.on_change(Reply::default());
        t.act(move_to("PAY-155", "In Progress")).await;
        let before = t.offer().expect("a change");
        t.act(action).await;
        assert_eq!(t.offer(), Some(before));
        assert_eq!(t.undo().await, done("Undone: moved PAY-155 to To Do."));
    }
}

#[tokio::test(start_paused = true)]
async fn a_dropped_change_offers_no_undo() {
    let t = synced_engine().await;
    t.fake.on_change(Reply {
        delay: Duration::from_secs(5),
        ..failing(PortError::Refused("No.".into()))
    });
    let first = start(&t, 1, move_to("PAY-155", "In Progress")).await;
    let second = start(&t, 2, move_to("PAY-155", "In Review")).await;
    assert!(t.offer().is_some(), "nobody knows yet");

    assert_eq!(first.await.expect("act"), failed("No."));

    let dropped = second.await.expect("act");
    assert!(matches!(dropped, Failed(_)), "{dropped:?}");
    assert_eq!(t.offer(), None);
    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
}

#[tokio::test(start_paused = true)]
async fn a_change_refused_in_part_offers_the_part_that_was_done() {
    let t = synced_engine().await;
    t.fake.on_change(refusing(&["PAY-161"]));

    t.act(set_sprint(&["PAY-160", "PAY-161"], Some(43))).await;

    assert_eq!(offered(&t).as_deref(), Some("PAY-160 to Sprint 43"));
    t.fake.on_change(refusing(&["PAY-155"]));
    t.act(set_sprint(&["PAY-155"], Some(43))).await;
    let still = Some("PAY-160 to Sprint 43");
    assert_eq!(offered(&t).as_deref(), still, "nothing of it was done");
}

#[tokio::test(start_paused = true)]
async fn an_older_number_is_refused() {
    let t = synced_engine().await;
    t.act(move_to("PAY-155", "In Progress")).await;
    let old = t.latest_undo();
    t.act(move_to("PAY-142", "Done")).await;
    let sent = t.fake.changes().len();

    let outcome = t.act(old.clone()).await;

    let why = "There is a newer change now: PAY-142 to Done. Nothing was undone.";
    assert_eq!(outcome, failed(why));
    assert_eq!(t.fake.changes().len(), sent);
    assert_eq!(t.now().log[0].result, why);
    // Once the newer one is taken back, the older one is the latest again.
    assert!(matches!(t.undo().await, Done(_)));
    assert_eq!(t.latest_undo(), old);
    assert_eq!(t.act(old).await, done("Undone: moved PAY-155 to To Do."));
}

/// The user saw an offer, so that nothing is there to undo would be no answer.
#[tokio::test(start_paused = true)]
async fn a_number_that_is_gone_says_so_without_an_older_change() {
    let t = synced_engine().await;
    t.act(move_to("PAY-142", "Done")).await;
    let latest = t.latest_undo();
    assert!(matches!(t.act(latest.clone()).await, Done(_)));

    assert_eq!(t.act(latest).await, failed(UNDO_GONE));

    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO), "without a number");
}

/// What goes back with the newer change may include the one that was asked for.
#[tokio::test(start_paused = true)]
async fn the_refusal_names_only_the_newest_of_several_changes() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let first = start(&t, 1, move_to("PAY-155", "In Progress")).await;
    let old = t.latest_undo();
    let second = start(&t, 2, set_sprint(&["PAY-155"], Some(43))).await;
    let what = "the last changes of PAY-155";
    assert_eq!(offered(&t).as_deref(), Some(what));

    let outcome = act(&t, 3, old).await;

    let why = "There is a newer change now: PAY-155 to Sprint 43. Nothing was undone.";
    assert_eq!(outcome, failed(why));
    first.await.expect("act");
    second.await.expect("act");
}

/// The one on its way moves nothing, so there is nothing of it to take back.
#[tokio::test(start_paused = true)]
async fn a_change_that_waits_for_one_that_moves_nothing_can_be_undone() {
    let t = synced_engine().await;
    let own = t
        .engine
        .lock()
        .board
        .stories
        .iter()
        .find_map(|story| (story.key.0 == "PAY-155").then_some(story.sprint));
    t.fake.on_change(after(5));
    let first = start(&t, 1, set_sprint(&["PAY-155"], own.expect("a story"))).await;
    let second = start(&t, 2, move_to("PAY-155", "In Progress")).await;
    assert_eq!(offered(&t).as_deref(), Some("PAY-155 to In Progress"));

    let undone = act(&t, 3, t.latest_undo()).await;

    let text = "The change of PAY-155 wasn't sent yet, so it was dropped.";
    assert_eq!(undone, done(text));
    first.await.expect("act");
    second.await.expect("act");
    assert_eq!(t.column("PAY-155"), "To Do");
}

/// Nobody saw what the change before it was.
#[tokio::test(start_paused = true)]
async fn a_number_that_is_gone_does_not_undo_the_change_before_it() {
    let t = synced_engine().await;
    t.act(move_to("PAY-155", "In Progress")).await;
    t.act(move_to("PAY-142", "Done")).await;
    let latest = t.latest_undo();
    assert!(matches!(t.act(latest.clone()).await, Done(_)));
    let sent = t.fake.changes().len();

    let outcome = t.act(latest).await;

    assert_eq!(outcome, failed(UNDO_GONE));
    assert_eq!(t.fake.changes().len(), sent);
    assert_eq!(t.column("PAY-155"), "In Progress");
}

#[tokio::test(start_paused = true)]
async fn an_older_number_is_refused_while_the_newer_change_is_on_its_way() {
    let t = synced_engine().await;
    t.act(move_to("PAY-155", "In Progress")).await;
    let old = t.latest_undo();
    t.fake.on_change(after(5));
    let newer = t.start(move_to("PAY-142", "Done")).await;

    let outcome = t.act(old).await;

    let why = "There is a newer change now: PAY-142 to Done. Nothing was undone.";
    assert_eq!(outcome, failed(why));
    assert_eq!(newer.await.expect("act"), done("Moved PAY-142 to Done."));
    assert_eq!(t.column("PAY-155"), "In Progress");
}

#[tokio::test(start_paused = true)]
async fn two_changes_ending_out_of_order_undo_the_right_one() {
    let t = synced_engine().await;
    t.fake.on_change(after(9));
    let slow = start(&t, 1, move_to("PAY-151", "Done")).await;
    t.fake.on_change(Reply::default());

    act(&t, 2, move_to("PAY-142", "Done")).await;

    // The other one is not finished, but it is older.
    let offer = t.offer().expect("a change");
    assert_eq!((offer.request, &*offer.what), (2, "PAY-142 to Done"));
    let undone = act(&t, 3, t.latest_undo()).await;
    assert_eq!(undone, done("Undone: moved PAY-142 to In Progress."));
    assert_eq!(offered(&t).as_deref(), Some("PAY-151 to Done"));

    assert_eq!(slow.await.expect("act"), done("Moved PAY-151 to Done."));
    assert_eq!(t.column("PAY-151"), "Done");
    assert_eq!(offered(&t).as_deref(), Some("PAY-151 to Done"));
    let undone = act(&t, 4, t.latest_undo()).await;
    assert_eq!(undone, done("Undone: moved PAY-151 to In Progress."));
}

/// Before they are sent, several changes of a story go back together.
#[tokio::test(start_paused = true)]
async fn the_offer_tells_when_it_takes_back_more_than_one_change() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let both = ["PAY-160", "PAY-161"];
    let first = start(&t, 1, set_sprint(&both, Some(42))).await;
    let what = "PAY-160, PAY-161 to Sprint 42";
    assert_eq!(offered(&t).as_deref(), Some(what));

    let second = start(&t, 2, move_to("PAY-160", "Done")).await;

    let what = "the last changes of PAY-160, PAY-161";
    assert_eq!(offered(&t).as_deref(), Some(what));
    first.await.expect("act");
    assert_eq!(offered(&t).as_deref(), Some("PAY-160 to Done"));
    second.await.expect("act");
    assert_eq!(offered(&t).as_deref(), Some("PAY-160 to Done"));
}

#[tokio::test(start_paused = true)]
async fn an_undo_on_its_way_is_not_offered_again() {
    let t = synced_engine().await;
    t.act(move_to("PAY-155", "In Progress")).await;
    t.act(move_to("PAY-142", "Done")).await;
    t.fake.on_change(after(5));

    let undo = t.start(t.latest_undo()).await;

    assert_eq!(t.offer(), None);
    undo.await.expect("act");
    assert_eq!(offered(&t).as_deref(), Some("PAY-155 to In Progress"));
}

/// Then the change before it is the latest one.
#[tokio::test(start_paused = true)]
async fn after_an_undo_that_can_not_work_its_offer_is_gone() {
    for is_synced in [false, true] {
        let t = synced_engine().await;
        t.act(move_to("PAY-155", "In Progress")).await;
        t.act(move_to("PAY-142", "Done")).await;
        t.moved_elsewhere("PAY-142", "Done", "In Review").await;
        if is_synced {
            t.engine.sync().await;
        }

        assert!(matches!(t.undo().await, Failed(_)));

        assert_eq!(offered(&t).as_deref(), Some("PAY-155 to In Progress"));
    }
}

#[tokio::test(start_paused = true)]
async fn an_undo_that_can_be_tried_again_is_still_offered() {
    let t = synced_engine().await;
    t.act(move_to("PAY-142", "Done")).await;
    let offer = t.offer();
    let refused = failing(PortError::Refused("Not now.".into()));
    t.fake.on_change(refused);

    assert_eq!(t.undo().await, failed("Not now."));

    assert!(offer.is_some());
    assert_eq!(t.offer(), offer);
}

#[tokio::test(start_paused = true)]
async fn a_client_is_only_offered_its_own_changes() {
    let t = synced_engine().await;
    t.act(move_to("PAY-142", "Done")).await;

    let other = Uuid::new_v4();

    assert_eq!(t.engine.undo_offer(other), None);
    let outcome = t.engine.act(other, 0, t.latest_undo(), true).await;
    assert_eq!(outcome, failed(UNDO_GONE));
    assert_eq!(t.column("PAY-142"), "Done");
}

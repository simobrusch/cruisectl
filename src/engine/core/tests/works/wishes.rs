//! What the user wants from works that are there.

use jiff::SignedDuration;

use super::*;
use crate::domain::work::{FindingId, Open};
use crate::store::NoteKind;

const NOTHING_CHANGED: &str = "That isn't possible at this point, so nothing was changed. Look at \
    the work again.";

#[tokio::test(start_paused = true)]
async fn a_wish_is_seen_as_soon_as_it_is_answered() {
    let office = Office::open(Plan::default()).await;
    let id = office.begin().await;

    assert_eq!(office.tell(id, UserWish::Pause).await, done(""));
    assert_eq!(office.works()[0].hold, Some(Hold::Paused));
    assert_eq!(office.tell(id, UserWish::Go).await, done(""));
    assert_eq!(office.works()[0].hold, None);

    let nobody = WorkId(Uuid::nil());
    let gone = office.tell(nobody, UserWish::Pause).await;
    assert_eq!(gone, failed("This work isn't there any more."));
}

/// Two windows can be open, and the question can be another one by the time of the key.
#[tokio::test(start_paused = true)]
async fn an_answer_counts_only_for_the_question_that_the_user_saw() {
    let office = Office::open(Plan::default()).await;
    let id = office.begin().await;
    let before = office.works()[0].since;
    sleep(Duration::from_secs(2)).await;
    assert_eq!(office.tell(id, UserWish::Pause).await, done(""));
    let now = office.works()[0].since;
    assert_ne!(before, now);

    let text = "This work has moved on since you looked, so nothing was changed. Look at it again.";
    for wish in [UserWish::Go, UserWish::CheckAgain] {
        let old = office.tell_about(id, before, wish).await;
        assert_eq!(old, failed(text));
    }
    assert_eq!(office.works()[0].hold, Some(Hold::Paused));
    let new = office.tell_about(id, now, UserWish::Go).await;
    assert_eq!(new, done(""));
    // Nobody has to read anything to end a work.
    let drop = office.tell_about(id, before, UserWish::Drop).await;
    assert_eq!(drop, done(""));
}

/// The reviewer can have said something else about the same point by then.
#[tokio::test(start_paused = true)]
async fn a_decision_about_a_finding_counts_only_for_what_the_user_saw() {
    let office = Office::open(Plan::default()).await;
    let id = office.begin().await;
    office.until_phase(Phase::Clean).await;
    let now = office.works()[0].since;
    let before = now - SignedDuration::from_secs(1);
    let point = Open::Finding(FindingId("gone".into()));
    for leave in [None, Some("It is fine.".to_string())] {
        let wish = UserWish::Decide {
            point: point.clone(),
            leave,
        };

        let old = office.tell_about(id, before, wish.clone()).await;
        let new = office.tell_about(id, now, wish).await;

        let text =
            "This work has moved on since you looked, so nothing was changed. Look at it again.";
        assert_eq!(old, failed(text));
        assert_ne!(new, failed(text));
    }
}

/// Only the engine can see which files there are.
#[tokio::test(start_paused = true)]
async fn a_folder_that_is_handed_back_is_looked_at() {
    let office = Office::open(Plan::default()).await;
    let id = office.begin().await;
    let early = office.tell(id, UserWish::HandBack).await;
    assert_eq!(early, failed(NOTHING_CHANGED));
    office
        .until_work("a branch", |work| work.pr.is_some())
        .await;
    office.until_phase(Phase::Clean).await;

    assert_eq!(office.tell(id, UserWish::TakeOver).await, done(""));
    assert_eq!(office.works()[0].hold, Some(Hold::TakenOver));
    let branch = office.works()[0].branch.clone();
    let folder = |edit: &str| {
        let mut truth = office.world.truth();
        let folder = truth.folders.get_mut(&branch).expect("a folder");
        folder.files.push_str(edit);
    };
    folder("+mine");
    assert_eq!(office.tell(id, UserWish::HandBack).await, done(""));

    assert_eq!(office.works()[0].hold, None);
    office.until_phase(Phase::Clean).await;
    let remote = office.world.truth().remote[&branch].clone();
    assert!(remote.files.ends_with("+mine"), "{}", remote.files);
}

/// The reason is asked for later, so it has to be there with the yes.
#[tokio::test(start_paused = true)]
async fn an_accepted_check_is_saved_with_the_reason_of_the_user() {
    let plan = Plan {
        weakened: Some("w1".into()),
        ..Plan::default()
    };
    let office = Office::open(plan).await;
    let id = office.begin().await;
    let held = office.until_work("held", |work| work.hold.is_some()).await;
    let Some(Hold::Weakened(checks)) = held.hold else {
        panic!("{:?}", held.hold);
    };
    let accept = |reason: &str| UserWish::Accept {
        checks: checks.clone(),
        reason: reason.into(),
    };
    let text = "Write why this is fine.";
    assert_eq!(office.tell(id, accept(" \n")).await, failed(text));
    let notes = || {
        let store = open_store(&office.t.dir);
        store.notes(NoteKind::Accepted, id).expect("load").items
    };
    assert_eq!(notes(), []);

    assert_eq!(
        office.tell(id, accept("It was a bad test.")).await,
        done("")
    );

    let [note] = &notes()[..] else {
        panic!("one note");
    };
    assert_eq!((&*note.id, note.version), ("w1", 1));
    assert_eq!(note.json["reason"], "It was a bad test.");
    office.until_phase(Phase::Clean).await;
    // One that nobody asked about is not accepted.
    assert_eq!(office.tell(id, accept("x")).await, failed(NOTHING_CHANGED));
    assert_eq!(notes().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_user_decides_which_story_comes_first() {
    let office = Office::open(Plan::default()).await;
    *office.settings.lock().expect("no panic") = Ok(format!("{}[loop]\nagents = 1\n", of_repo("")));
    sleep(MINUTE + Duration::from_secs(1)).await;
    for story in ["PAY-155", "PAY-157", "PAY-158"] {
        let start = HandOver {
            story: key(story),
            ..office.handing_over()
        };
        let outcome = office.t.engine.work(WorkRequest::Start(start)).await;
        assert!(matches!(outcome, Done(_)), "{outcome:?}");
    }
    office
        .until_work("a step", |work| work.step.is_some())
        .await;
    let place = |story: &str| {
        let works = office.works();
        let work = works.iter().find(|work| work.story == key(story));
        work.expect("a work").place
    };
    assert_eq!(
        ["PAY-155", "PAY-157", "PAY-158"].map(place),
        [None, Some(0), Some(1)]
    );

    let last = office.works()[2].id;
    let request = WorkRequest::Move {
        work: last,
        place: 0,
    };
    assert_eq!(office.t.engine.work(request).await, done(""));

    assert_eq!(["PAY-157", "PAY-158"].map(place), [Some(1), Some(0)]);
}

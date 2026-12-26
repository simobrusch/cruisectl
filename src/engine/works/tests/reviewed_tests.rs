//! What people read in the pull request about the review of a second agent.

use serde_json::json;

use super::draft_tests::{says as says_about, with_message};
use super::review_tests::{finding, finds_nothing, finds_one, office_in, rejects, review, says};
use super::*;
use crate::secrets::Secret;

/// Our part of the pull request once the work is clean after these turns.
async fn told(is_public: bool, turns: impl IntoIterator<Item = Turn>) -> String {
    let (stage, id) = reviewed(is_public, turns).await;
    part_of(&stage, id).await
}

async fn reviewed(is_public: bool, turns: impl IntoIterator<Item = Turn>) -> (Stage, WorkId) {
    let message = if is_public {
        "Change by an agent"
    } else {
        "PAY-1 Pay by card"
    };
    let plan = Plan {
        is_public,
        message: Some(message.into()),
        ..Plan::default()
    };
    let (stage, id) = office_in(plan, turns).await;
    let team = stage.team.as_ref().expect("a team");
    team.hidden.add(vec![Secret::new("Hunter22")]);
    (stage, id)
}

async fn part_of(stage: &Stage, id: WorkId) -> String {
    stage.until_phase(id, Phase::Clean).await;
    stage.world.truth().prs[0].part.clone().expect("our part")
}

fn small(words: &str) -> Turn {
    review("met", &json!([finding(words, "low")]), &json!([]))
}

#[tokio::test(start_paused = true)]
async fn people_read_what_the_reviewer_has_found() {
    let part = told(false, [small("It forgets yen")]).await;

    let expected = "\
* Another agent has reviewed it and found 1 point: 1 open.

### What the reviewing agent says

Whether the criteria of the story are met:

* `Visa works`: met, see the test `pays` in `src/pay.rs`

Its points that nobody has fixed:

* `It forgets yen` (`src/pay.rs`, line 2). Open.

It has checked:

* `The form`
";
    assert!(part.contains(expected), "{part}");
}

#[tokio::test(start_paused = true)]
async fn people_read_who_has_rejected_a_point() {
    let turns = [finds_one(), rejects("Nobody pays in yen"), says("gone")];
    let part = told(false, turns).await;

    let found = "found 1 point: 1 rejected by the agent that wrote the change, and the reviewer \
        agrees.";
    assert!(part.contains(found), "{part}");
    let line = "Rejected by the agent that wrote the change, and the reviewer agrees: \
        `Nobody pays in yen`";
    assert!(part.contains(line), "{part}");
}

/// The reviewer compares the change with the story, so it quotes that all the time.
#[tokio::test(start_paused = true)]
async fn a_public_repo_gets_no_words_of_a_review() {
    for words in [
        "The criterion \"Visa works\" isn't met",
        "The story PAY-1 says that V&#105;sa works",
        "It should take the cards that the story names",
    ] {
        let part = told(true, [small(words)]).await;
        assert!(part.contains("* Criterion 1: met\n"), "{part}");
        assert!(part.contains("* `src/pay.rs`, line 2. Open.\n"), "{part}");
        assert!(
            part.contains("what the agents say about this stays"),
            "{part}"
        );
        for word in ["isa", "says that", "should take", "The form"] {
            assert!(!part.contains(word), "{word} is in:\n{part}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_public_repo_gets_no_reason_for_a_rejection() {
    let turns = [
        finds_one(),
        rejects("The story only says Visa works"),
        says("gone"),
    ];
    let part = told(true, turns).await;

    let line = "Rejected by the agent that wrote the change, and the reviewer agrees.\n";
    assert!(part.contains(line), "{part}");
    assert!(!part.contains("Visa"), "{part}");
}

/// What the first agent says is no reason to hide the places of the second one.
#[tokio::test(start_paused = true)]
async fn in_public_the_places_stay_without_the_words_of_the_writer() {
    for (title, summary) in [
        ("Pay by card", "It logs Hunt~~er~~22"),
        // Only together with our own words before it, this is the title.
        ("Check cards", "Cards are taken"),
    ] {
        let said = json!({ "title": "", "summary": summary, "sections": [] });
        let turns = [Turn::plans(), says_about(&said), small("It forgets yen")];
        let plan = Plan {
            is_public: true,
            ..with_message("Change by an agent")
        };
        let team = Team::with_pr(turns);
        team.hidden.add(vec![Secret::new("Hunter22")]);
        team.change_story(|story| story.title = title.into());
        let stage = Stage::with_team(plan, settings(), Some(team));
        stage.start().await;
        let id = stage.works.add(new_work(1)).await.expect("add");

        let part = part_of(&stage, id).await;

        assert!(!part.contains("Hunt") && !part.contains("taken"), "{part}");
        assert!(part.contains("cruisectl left its words out"), "{part}");
        assert!(part.contains("* `src/pay.rs`, line 2. Open.\n"), "{part}");
    }
}

#[tokio::test(start_paused = true)]
async fn words_that_still_show_something_private_are_left_out() {
    let part = told(false, [small("It logs Hunt~~er~~22")]).await;

    assert!(!part.contains("Hunt"), "{part}");
    assert!(part.contains("found 1 point: 1 open."), "{part}");
    assert!(part.contains("cruisectl left their words out"), "{part}");
}

/// What the description would say now about this work.
async fn text_for(stage: &Stage, saved: &SavedWork) -> String {
    let steps = stage.steps(saved.work.id).into_iter();
    let mut steps = steps.filter_map(|line| match line.part {
        StepPart::Began(record) if record.step == Step::Describe => Some(record),
        _ => None,
    });
    let mut record = steps.next_back().expect("a description");
    record.before.head.clone_from(&saved.work.pushed);
    match stage.words().deed(saved, &record).await {
        Ok(LoopDeed::Describe { part, .. }) => part,
        _ => panic!("no text"),
    }
}

/// Nobody may take a review that can't be read for one that found nothing, or for none.
#[tokio::test(start_paused = true)]
async fn a_review_that_is_not_whole_is_not_known() {
    let unknown = "cruisectl doesn't know whether another agent has reviewed it.";
    let (stage, id) = reviewed(false, [finds_nothing()]).await;
    let part = part_of(&stage, id).await;
    assert!(part.contains("found nothing to change"), "{part}");

    let mut without = stage.saved(id);
    without.work.rejected.push(Rejection {
        point: Open::Finding(FindingId("lost".into())),
        reason: "It is fine".into(),
    });
    let part = text_for(&stage, &without).await;
    assert!(part.contains(unknown), "{part}");

    {
        let mut store = stage.store.lock().expect("the store");
        let mut notes = store.notes(NoteKind::Finding, id).expect("load").items;
        notes.push(Note {
            id: "f1".into(),
            version: 99,
            json: json!("?"),
        });
        store
            .save_notes(NoteKind::Finding, id, &notes)
            .expect("save");
    }
    let part = text_for(&stage, &stage.saved(id)).await;
    assert!(part.contains(unknown), "{part}");
}

#[tokio::test(start_paused = true)]
async fn a_review_of_an_older_commit_says_nothing_about_this_one() {
    let (stage, id) = reviewed(false, [finds_nothing()]).await;
    stage.until_phase(id, Phase::Clean).await;
    let mut saved = stage.saved(id);
    saved.work.pushed = Some(Sha("newer".into()));

    let part = text_for(&stage, &saved).await;

    assert!(
        part.contains("No other agent has reviewed it yet."),
        "{part}"
    );
    assert!(!part.contains("The form"), "{part}");
}

/// Or an answer would stand beside a criterion that nobody has asked about.
#[tokio::test(start_paused = true)]
async fn a_criterion_that_changed_after_the_review_is_not_named() {
    let (stage, id) = reviewed(false, [finds_nothing()]).await;
    stage.until_step(id, Step::Describe).await;
    let team = stage.team.as_ref().expect("a team");
    team.change_story(|story| story.criteria = vec!["Yen work".into()]);

    let part = text_for(&stage, &stage.saved(id)).await;

    assert!(part.contains("* Criterion 1: met"), "{part}");
    assert!(!part.contains("Yen"), "{part}");
}

#[tokio::test(start_paused = true)]
async fn the_text_does_not_wait_long_for_the_story() {
    let (stage, id) = reviewed(false, [finds_nothing()]).await;
    stage.until_phase(id, Phase::Clean).await;
    let team = stage.team.as_ref().expect("a team");
    team.is_silent.store(true, Ordering::Relaxed);
    let began = Instant::now();

    let part = text_for(&stage, &stage.saved(id)).await;

    assert!(part.contains("* Criterion 1: met"), "{part}");
    assert!(began.elapsed() < Duration::from_secs(60));
}

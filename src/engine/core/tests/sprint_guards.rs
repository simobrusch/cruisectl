//! What keeps stories from being lost from sight when a sprint ends.

use std::collections::BTreeMap;

use jiff::Timestamp;

use super::fake::{Reply, failing};
use super::sprints::{
    ask, changes, complete, done_story, failure, names, next_sprint, report, start, state_of,
    sub_task,
};
use super::*;
use crate::domain::{
    Denied, NewStory, Right, SprintAnswer, SprintFacts, SprintItem, SprintRequest, SprintState,
};

fn lost() -> PortError {
    PortError::NoAnswer("Jira didn't answer in time.".into())
}

fn story_beside(name: &str, is_done: bool) -> SprintItem {
    SprintItem {
        is_done,
        sub_task_of: None,
        ..sub_task(name, "")
    }
}

fn may_not(project: &str, right: Right) -> Denied {
    Denied {
        project: project.into(),
        right,
    }
}

/// The open stories of Sprint 42 as a text names them.
fn listed(names: &[&str]) -> String {
    let (last, first) = names.split_last().expect("a story");
    format!("{} and {last}", first.join(", "))
}

/// More open stories in Sprint 42 than Jira takes at once.
async fn crowded() -> (Setup, Vec<String>) {
    let t = synced_engine().await;
    let mut keys = Vec::new();
    for number in 1..=51 {
        let story = NewStory {
            project: "PAY".into(),
            kind: "Story".into(),
            title: format!("Part {number}"),
            text: String::new(),
            fields: BTreeMap::new(),
            estimate: None,
            mark: Uuid::new_v4(),
        };
        let created = t.fake.world.jira.create(&story).await.expect("a story");
        keys.push(created.key.0);
    }
    let names: Vec<&str> = keys.iter().map(String::as_str).collect();
    t.elsewhere(set_sprint(&names, Some(42))).await;
    t.engine.sync().await;
    (t, keys)
}

/// Jira's search can lag, and only the stories are named in it.
#[tokio::test(start_paused = true)]
async fn an_open_sub_task_may_leave_a_little_later_than_its_story() {
    for (looks, closes) in [(1, true), (9, false)] {
        let t = synced_engine().await;
        let story = names(&report(&t).await.open)[0].to_string();
        t.fake.put_beside(sub_task("PAY-900", &story));
        let before = report(&t).await;
        assert_eq!(names(&before.sub_tasks), ["PAY-900"]);
        t.fake.stray(looks);

        let answer = complete(&t, before, Some(43)).await;

        if closes {
            assert!(matches!(answer, SprintAnswer::Done(_)), "{answer:?}");
        } else {
            let why = failure(answer);
            assert!(why.contains("PAY-900 is still open in it"), "{why}");
            assert_eq!(state_of(&t, 42).await, SprintState::Active);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn after_a_refused_end_the_user_hears_where_the_stories_are() {
    let t = synced_engine().await;
    let before = report(&t).await;
    let open = listed(&names(&before.open));
    let why = "You need the manage sprints permission.";
    t.fake.on_sprint(failing(PortError::Refused(why.into())));

    let answer = complete(&t, before, Some(43)).await;

    let text = format!(
        "Sprint 42 stays open. {why} These stories are already gone from it: {open} to Sprint 43, \
         and WEB-12 to its own backlog."
    );
    assert_eq!(failure(answer), text);
}

#[tokio::test(start_paused = true)]
async fn if_the_stories_of_other_boards_stay_the_user_hears_where_theirs_are() {
    let refusal = Reply {
        refuses: &["20012"],
        ..Reply::default()
    };
    for reply in [refusal, failing(PortError::Refused("No.".into()))] {
        let t = synced_engine().await;
        let before = report(&t).await;
        let open = listed(&names(&before.open));
        t.fake.on_drop(reply);

        let why = failure(complete(&t, before, None).await);

        assert!(why.starts_with("Sprint 42 stays open. "), "{why}");
        let gone = format!("These stories are already gone from it: {open} to the backlog.");
        assert!(why.ends_with(&gone), "{why}");
        assert_eq!(changes(&t).len(), 2, "nothing was closed");
        assert_eq!(state_of(&t, 42).await, SprintState::Active);
    }
}

#[tokio::test(start_paused = true)]
async fn only_what_has_really_moved_is_called_gone() {
    let t = synced_engine().await;
    let before = report(&t).await;
    let all = names(&before.open).join(" ");
    let first = listed(&names(&before.open)[..2]);
    t.fake.on_change(Reply {
        takes: 2,
        ..failing(lost())
    });
    let why = failure(complete(&t, before.clone(), Some(43)).await);
    let gone = format!("These stories are already gone from it: {first} to Sprint 43.");
    assert!(why.ends_with(&gone), "{why}\n{all}");

    for error in [PortError::Offline, PortError::Refused("No.".into())] {
        let t = synced_engine().await;
        let before = report(&t).await;
        t.fake.on_change(failing(error));
        let why = failure(complete(&t, before, Some(43)).await);
        assert!(!why.contains("already gone"), "{why}");
    }
}

#[tokio::test(start_paused = true)]
async fn more_stories_than_jira_takes_move_in_parts() {
    let (t, _) = crowded().await;
    let before = report(&t).await;
    let open = before.open.len();
    for number in 1..=50 {
        let name = format!("WEB-9{number:02}");
        t.fake.put_beside(story_beside(&name, false));
    }
    let before = report(&t).await;
    assert_eq!((before.open.len(), before.elsewhere.len()), (open, 51));

    let answer = complete(&t, before, Some(43)).await;

    assert!(matches!(answer, SprintAnswer::Done(_)), "{answer:?}");
    let changes = changes(&t);
    let moves = changes.iter().filter(|x| x.starts_with("sprint "));
    let moved: Vec<usize> = moves.map(|x| x.matches("PAY-").count()).collect();
    assert_eq!(moved, [50, open - 50]);
    let drops = changes.iter().filter(|x| x.starts_with("drop "));
    let drops: Vec<&String> = drops.collect();
    assert_eq!(drops, ["drop 50 from 42", "drop 1 from 42"]);
}

#[tokio::test(start_paused = true)]
async fn if_a_later_part_fails_the_earlier_ones_are_called_gone() {
    let (t, keys) = crowded().await;
    let before = report(&t).await;
    assert_eq!(names(&before.open).last(), Some(&keys[50].as_str()));
    // Only the last one is in the second part.
    let last = Box::leak(keys[50].clone().into_boxed_str());
    let refuses: &'static [&'static str] = Box::leak(Box::new([&*last]));
    t.fake.on_change(Reply {
        refuses,
        ..Reply::default()
    });

    let why = failure(complete(&t, before, Some(43)).await);

    let (_, gone) = why.split_once("already gone from it: ").expect("a list");
    assert!(gone.contains(&keys[0]), "{why}");
    assert!(!gone.contains(&*last), "{why}");
}

#[tokio::test(start_paused = true)]
async fn after_a_lost_answer_jira_says_whether_the_other_stories_left() {
    for takes in [1, 0] {
        let t = synced_engine().await;
        let before = report(&t).await;
        t.fake.on_drop(Reply {
            takes,
            ..failing(lost())
        });

        let answer = complete(&t, before, Some(43)).await;

        if takes == 1 {
            assert!(matches!(answer, SprintAnswer::Done(_)), "{answer:?}");
        } else {
            let why = failure(answer);
            let unclear = "Jira didn't answer in time. It's unclear whether WEB-12 left it.";
            assert!(why.contains(unclear), "{why}");
            assert!(!why.contains("WEB-12 to its own backlog"), "{why}");
            assert_eq!(state_of(&t, 42).await, SprintState::Active);
        }
        assert_eq!(
            changes(&t).iter().filter(|x| x.starts_with("drop")).count(),
            1
        );
    }
}

#[tokio::test(start_paused = true)]
async fn if_the_look_after_a_lost_answer_fails_it_is_unclear_which_stories_left() {
    let t = synced_engine().await;
    let before = report(&t).await;
    t.fake.on_drop(Reply {
        takes: 1,
        ..failing(lost())
    });
    // The first look compares it with what the user saw.
    t.fake.on_looks([None, Some(PortError::Offline)]);

    let why = failure(complete(&t, before, Some(43)).await);

    let unclear = "Jira didn't answer in time. It's unclear whether WEB-12 left it.";
    assert!(why.contains(unclear), "{why}");
    assert!(!why.contains("WEB-12 to its own backlog"), "{why}");
    assert_eq!(state_of(&t, 42).await, SprintState::Active);
}

/// Jira would only say so once the stories have moved.
#[tokio::test(start_paused = true)]
async fn a_missing_right_in_another_project_stops_the_end_before_anything_moves() {
    for (project, right, what) in [
        ("WEB", Right::Sprints, "change sprints"),
        ("WEB", Right::Plan, "plan stories"),
        // Everything of this one is done, but the sprint can't end without the right.
        ("OPS", Right::Sprints, "change sprints"),
    ] {
        let t = synced_engine().await;
        t.fake.put_beside(story_beside("OPS-7", true));
        let before = report(&t).await;
        t.fake.on_rights(Ok(vec![may_not(project, right)]));

        let text =
            format!("Your Jira account may not {what} of {project}. Ask a Jira administrator.");
        assert_eq!(failure(complete(&t, before, Some(43)).await), text);
        assert_eq!(changes(&t), Vec::<String>::new());
        // The user hears it before typing the name.
        let look = ask(&t, SprintRequest::BeforeEnd { sprint: 42 }).await;
        assert_eq!(failure(look), text);
    }
}

/// Each denied right is compared with all stories.
#[tokio::test(start_paused = true)]
async fn a_right_that_doesnt_matter_hides_no_other_one() {
    let t = synced_engine().await;
    t.fake.put_beside(story_beside("OPS-7", true));
    let before = report(&t).await;
    let denied = ["OPS", "WEB"].map(|project| may_not(project, Right::Plan));
    t.fake.on_rights(Ok(denied.into()));

    let why = failure(complete(&t, before, Some(43)).await);

    assert!(why.contains("may not plan stories of WEB"), "{why}");
    assert_eq!(changes(&t), Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn only_rights_that_the_end_needs_are_asked_for() {
    let t = synced_engine().await;
    t.fake.put_beside(story_beside("OPS-7", true));
    let others = [
        // Nothing of this project has to move.
        may_not("OPS", Right::Plan),
        may_not("WEB", Right::Move),
        may_not("SHOP", Right::Sprints),
    ];
    t.fake.on_rights(Ok(others.into()));

    let before = report(&t).await;
    let answer = complete(&t, before, Some(43)).await;

    assert!(matches!(answer, SprintAnswer::Done(_)), "{answer:?}");
}

/// The user typed the name for the sprint as it was before.
#[tokio::test(start_paused = true)]
async fn a_sprint_that_somebody_edited_is_shown_again() {
    let edits: [fn(&mut SprintFacts); 2] = [
        |sprint| sprint.ends = "2030-01-31T12:00:00Z".parse().ok(),
        |sprint| sprint.name = "Sprint 42b".into(),
    ];
    for edit in edits {
        let t = synced_engine().await;
        let before = report(&t).await;
        t.fake.edit_sprint(edit);
        let mut now = before.sprint.clone();
        edit(&mut now);

        let answer = complete(&t, before, Some(43)).await;

        let SprintAnswer::End { report, note } = answer else {
            panic!("{answer:?}")
        };
        assert_eq!(report.sprint, now);
        let text = "The sprint changed in the meantime. Nothing was done. Look at it again.";
        assert_eq!(note.as_deref(), Some(text));
        assert_eq!(changes(&t), Vec::<String>::new());
    }
}

/// Somebody ranks a story while the user types the name.
#[tokio::test(start_paused = true)]
async fn another_order_is_no_change_of_the_sprint() {
    let t = synced_engine().await;
    let before = report(&t).await;
    let last = names(&before.open).last().expect("a story").to_string();
    let first = names(&before.open)[0];
    t.elsewhere(rank(&last, Some(first))).await;

    let answer = complete(&t, before, Some(43)).await;

    assert!(matches!(answer, SprintAnswer::Done(_)), "{answer:?}");
}

#[tokio::test(start_paused = true)]
async fn the_open_stories_only_go_to_a_sprint_that_is_there() {
    for to in [42, 99] {
        let t = synced_engine().await;
        let before = report(&t).await;

        let why = failure(complete(&t, before, Some(to)).await);

        let text = "The sprint for the open stories isn't on the board any more, so nothing was \
            changed. Pick another place.";
        assert_eq!(why, text, "{to}");
        assert_eq!(changes(&t), Vec::<String>::new());
    }
}

#[tokio::test(start_paused = true)]
async fn if_jira_cant_show_every_story_after_the_move_it_is_asked_again() {
    let not_yet = || Some(PortError::NotYet("Try again in a moment.".into()));
    let t = synced_engine().await;
    let before = report(&t).await;
    // The first look compares it with what the user saw.
    t.fake.on_looks([None, not_yet(), not_yet()]);

    let answer = complete(&t, before, Some(43)).await;

    assert!(matches!(answer, SprintAnswer::Done(_)), "{answer:?}");
}

#[tokio::test(start_paused = true)]
async fn after_a_lost_answer_jira_says_whether_the_sprint_has_started() {
    for (takes, state) in [(1, SprintState::Active), (0, SprintState::Future)] {
        let t = synced_engine().await;
        let (sprint, _) = next_sprint(&t).await;
        t.fake.on_sprint(Reply {
            takes,
            ..failing(lost())
        });

        let answer = start(&t, sprint, Some(vec![42])).await;

        assert_eq!(state_of(&t, 43).await, state);
        let is_done = matches!(answer, SprintAnswer::Done(_));
        assert_eq!(is_done, state == SprintState::Active, "{answer:?}");
        assert_eq!(changes(&t), ["start Sprint 43"]);
    }
}

#[tokio::test(start_paused = true)]
async fn without_the_right_no_sprint_starts() {
    let t = synced_engine().await;
    let (sprint, _) = next_sprint(&t).await;
    let denied = may_not("PAY", Right::Sprints);
    t.engine.lock().board.denied.push(denied);

    let why = failure(start(&t, sprint, Some(vec![42])).await);

    let text = "Your Jira account may not change sprints of PAY. Ask a Jira administrator.";
    assert_eq!(why, text);
    assert_eq!(changes(&t), Vec::<String>::new());
}

/// A wrong year is easy to type, and the whole team would see it.
#[tokio::test(start_paused = true)]
async fn a_sprint_that_is_long_over_does_not_start() {
    let t = synced_engine().await;
    let (seen, _) = next_sprint(&t).await;
    let at = |time: &str| time.parse::<Timestamp>().expect("a time");
    let request = SprintRequest::Start {
        seen,
        goal: String::new(),
        starts: at("2025-03-10T00:00:00Z"),
        ends: at("2025-03-24T12:00:00Z"),
        agreed: Some(vec![42]),
    };

    let why = failure(ask(&t, request).await);

    assert_eq!(why, "The last day of the sprint is already over.");
    assert_eq!(changes(&t), Vec::<String>::new());
}

/// The story of this one is done, so it can't go anywhere.
#[tokio::test(start_paused = true)]
async fn only_sub_tasks_of_open_stories_go_along() {
    let t = synced_engine().await;
    t.fake.put_beside(sub_task("PAY-900", &done_story(&t)));

    let report = report(&t).await;

    assert_eq!(names(&report.sub_tasks), Vec::<&str>::new());
    assert_eq!(names(&report.blocking), ["PAY-900"]);
}

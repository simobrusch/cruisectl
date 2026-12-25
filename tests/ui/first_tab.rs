//! On which tab the detail view opens.

use cruisectl::domain::*;

use super::detail_support::*;
use super::support::*;

/// The name of the open tab, right after the item was opened.
fn first_tab(item: &ItemRef, s: &Snapshot) -> String {
    let open = open_tab(&detail(s.clone(), item.clone()));
    open.trim_start_matches(|c: char| !c.is_alphabetic()).into()
}

fn quiet(change: impl FnOnce(&mut Snapshot)) -> Snapshot {
    with(|s| {
        s.sessions.clear();
        change(s);
    })
}

#[test]
fn the_demo_items_open_where_it_matters() {
    for (item, tab) in [
        // CI failed, although an agent is on it.
        (story(148), "Checks"),
        (pr(90), "Checks"),
        // Colleagues commented.
        (story(139), "Review"),
        // A review was requested from a colleague.
        (story(133), "Review"),
        // Lena waits for my review.
        (story(129), "Changes"),
        (pr(91), "Changes"),
        // An agent is working.
        (story(151), "Agent"),
        // An agent finished.
        (story(142), "Overview"),
        // Unclear, and not started.
        (story(157), "Story"),
        (story(155), "Story"),
        (story(160), "Story"),
        // Done.
        (story(130), "Overview"),
        (ItemRef::Run(2), "Checks"),
    ] {
        assert_eq!(first_tab(&item, &snapshot()), tab, "{item:?}");
    }
}

#[test]
fn only_the_newest_result_of_a_workflow_counts() {
    let rerun = |state, minutes| {
        with(|s| {
            let failed = s.runs[0].clone();
            s.runs.push(Run {
                id: 99,
                state,
                // Those of the copied run have failed.
                jobs: None,
                at: ago(minutes),
                ..failed
            });
        })
    };

    let first = |s: Snapshot| first_tab(&story(148), &s);
    assert_eq!(first(rerun(RunState::Passed, 1)), "Agent");
    assert_eq!(first(rerun(RunState::Running, 1)), "Checks");
    assert_eq!(first(rerun(RunState::Passed, 9)), "Checks");
}

#[test]
fn comments_that_need_no_answer_do_not_count() {
    let change = |change: fn(&mut RemarkHead)| {
        let s = quiet(|s| {
            let pr = pr_in(s, 85);
            pr.reviewers.clear();
            pr.remarks.iter_mut().flatten().for_each(change);
        });
        first_tab(&story(139), &s)
    };

    assert_eq!(change(|_| {}), "Review");
    assert_eq!(change(|c| c.open = false), "Overview");
    assert_eq!(change(|c| c.from_ai = true), "Overview");
    assert_eq!(change(|c| c.author.id = "github-alex".into()), "Overview");
}

#[test]
fn requested_changes_open_the_review() {
    let s = quiet(|s| {
        let pr = pr_in(s, 83);
        pr.reviewers.retain(|review| review.person.name == "Lena");
        pr.reviewers[0].verdict = Verdict::ChangesRequested;
    });

    assert_eq!(first_tab(&story(133), &s), "Review");
}

#[test]
fn a_merged_pull_request_asks_for_nothing() {
    let s = quiet(|s| pr_in(s, 85).state = PrState::Merged(now()));

    assert_eq!(first_tab(&story(139), &s), "Overview");
}

#[test]
fn an_agent_that_needs_help_opens_the_agent() {
    for (state, tab) in [
        (SessionState::Waiting(Why::asks("Which one?")), "Agent"),
        (SessionState::Failed("No network".into()), "Agent"),
        (SessionState::Stalled, "Agent"),
        (SessionState::Finished, "Overview"),
    ] {
        let s = with(|s| session_in(s, 151).state = state.clone());
        assert_eq!(first_tab(&story(151), &s), tab, "{state:?}");
    }
}

#[test]
fn only_the_newest_session_counts() {
    let s = with(|s| {
        let older = session_in(s, 151).clone();
        s.sessions.push(Session {
            id: uuid::Uuid::from_u128(1),
            state: SessionState::Finished,
            since: ago(300),
            ..older
        });
    });

    assert_eq!(first_tab(&story(151), &s), "Agent");
}

#[test]
fn an_unclear_story_opens_the_story_even_when_started() {
    let s = with(|s| {
        let mut stories = s.stories.iter_mut();
        let unclear = stories.find(|story| story.key.0 == "PAY-157");
        unclear.expect("PAY-157").status = status("In Progress");
    });

    assert_eq!(first_tab(&story(157), &s), "Story");
}

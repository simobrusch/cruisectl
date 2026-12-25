//! What the overview says about the state and the next steps.

use cruisectl::domain::*;

use super::detail_support::*;
use super::support::*;

fn overview(number: u32) -> Ui {
    tab(snapshot(), story(number), "1")
}

/// The value next to a label.
fn value(ui: &Ui, label: &str) -> String {
    let lines = body(ui);
    let mut texts = lines.iter().map(|line| line.trim_matches(['▌', ' ']));
    let found = texts.find_map(|line| line.strip_prefix(label));
    let found = found.unwrap_or_else(|| panic!("no {label} in\n{}", ui.text()));
    found.trim().to_string()
}

#[test]
fn the_overview_shows_the_state() {
    let ui = overview(142);

    for (label, text) in [
        ("Status", "In Progress"),
        ("Person", "Alex (you)"),
        ("Points", "5"),
        ("Sprint", "Sprint 42"),
        ("Readiness", "Not checked yet"),
        ("Agent", "claude   ✓ finished   35m"),
        ("Pull request", "#88 Retry failed webhooks   draft"),
        ("Checks", "✓ 14 passed"),
        ("Reviews", "Nobody was asked yet"),
        ("Comments", "6 resolved"),
    ] {
        assert_eq!(value(&ui, label), text, "{}", ui.text());
    }
}

#[test]
fn the_overview_counts_what_is_open() {
    let ui = overview(139);
    assert_eq!(value(&ui, "Checks"), "● 1 running, 2 queued, 1 passed");
    assert_eq!(value(&ui, "Reviews"), "● Jonas waiting");
    assert_eq!(value(&ui, "Comments"), "2 open");
    assert_eq!(value(&ui, "Agent"), "None");

    let ui = overview(133);
    assert_eq!(value(&ui, "Reviews"), "● Lena waiting   ✓ Jonas approved");
    assert_eq!(value(&ui, "Checks"), "None ran yet");
    assert_eq!(value(&ui, "Comments"), "None");

    let ui = overview(148);
    assert_eq!(value(&ui, "Checks"), "✗ 1 failed, 1 cancelled, 2 passed");
}

#[test]
fn the_overview_names_what_makes_a_story_unready() {
    assert!(value(&overview(157), "Readiness").starts_with("! Unclear"));
    assert!(value(&overview(161), "Readiness").starts_with("! Too big"));
    assert_eq!(value(&overview(155), "Readiness"), "✓ Ready");
}

#[test]
fn the_overview_says_who_has_to_act() {
    for (number, who, what) in [
        (142, "You", "Check what claude did"),
        (139, "You", "Answer 2 comments on #85"),
        (139, "Jonas", "Review #85"),
        (133, "Lena", "Review #83"),
        (129, "You", "Review #91"),
        (151, "claude", "Works on it"),
        (148, "copilot", "Works on it"),
        (157, "You", "Clarify the story"),
        (155, "You", "Start the story"),
        (158, "Anyone", "Take the story"),
    ] {
        let ui = overview(number);
        let lines = body(&ui);
        let row = format!("{who} ");
        let found = lines.iter().any(|line| {
            let line = line.trim_matches(['▌', ' ']);
            line.starts_with(&row) && line.contains(what)
        });
        assert!(found, "PAY-{number} {who}: {what}\n{}", ui.text());
    }
    assert!(overview(130).shows("Nobody. This story is done."));
}

#[test]
fn an_agent_can_wait_for_an_answer_or_for_help() {
    for (state, what) in [
        (SessionState::Waiting(Why::asks("Which?")), "Answer claude"),
        (SessionState::Failed("x".into()), "Help claude, it failed"),
        (SessionState::Stalled, "Help claude, it stalled"),
        (waiting(Wants::Permission), "Give claude permission"),
        (waiting(Wants::Login), "Log in claude"),
        (waiting(Wants::Turn), "Go on with claude"),
        (
            SessionState::Ended(How::EngineLost),
            "Check on claude, it ended",
        ),
    ] {
        let s = with(|s| session_in(s, 151).state = state);
        let ui = tab(s, story(151), "1");
        assert!(value(&ui, "You").starts_with(what), "{}", ui.text());
    }
}

#[test]
fn my_approved_pull_request_waits_for_its_merge() {
    let s = with(|s| {
        let pr = pr_in(s, 83);
        pr.reviewers.retain(|r| r.person.name == "Jonas");
        pr.merge = MergeState::Ready;
    });

    let ui = tab(s, story(133), "1");
    assert!(value(&ui, "You").starts_with("Merge #83"), "{}", ui.text());
}

#[test]
fn a_story_with_only_merged_work_waits_to_be_moved() {
    let s = with(|s| pr_in(s, 85).state = PrState::Merged(now()));

    let ui = tab(s, story(139), "1");
    assert_eq!(value(&ui, "You"), "Move the story to Done");
    assert!(value(&ui, "Pull request").ends_with("merged"));
}

#[test]
fn a_pull_request_without_a_story_names_its_author() {
    let s = with(|s| {
        let pr = pr_in(s, 91);
        pr.story = None;
        pr.reviewers.clear();
    });
    let ui = tab(s, pr(91), "1");

    assert_eq!(value(&ui, "Author"), "Lena");
    assert_eq!(value(&ui, "Lena"), "Go on with #91");
    assert!(!ui.shows("Agent") && !ui.shows("Points"), "{}", ui.text());
}

#[test]
fn a_deployment_waits_for_my_approval() {
    let s = with(|s| {
        let mut runs = s.runs.iter_mut();
        let run = runs.find(|run| run.id == 3).expect("a deployment");
        run.pr = Some(pr_id(83));
    });
    let ui = tab(s, story(133), "1");

    assert!(value(&ui, "You").starts_with("Approve Deploy production"));
    assert!(value(&ui, "Checks").starts_with("! 1 waiting for approval"));
}

#[test]
fn a_merge_waits_for_the_checks() {
    let approved = |states: &[RunState]| {
        let s = with(|s| {
            let pr = pr_in(s, 83);
            pr.reviewers.retain(|r| r.person.name == "Jonas");
            pr.merge = MergeState::Ready;
            if states.iter().any(|state| *state != RunState::Passed) {
                pr.merge = MergeState::Blocked {
                    by: vec![MergeBlock::CheckMissing("CI 101".into())],
                    gaps: Vec::new(),
                };
            }
            let passed = s.runs[4].clone();
            for (id, state) in (100..).zip(states) {
                s.runs.push(Run {
                    id,
                    workflow: format!("CI {id}"),
                    branch: "PAY-133-audit-log-endpoint".into(),
                    pr: Some(pr_id(83)),
                    state: *state,
                    ..passed.clone()
                });
            }
        });
        tab(s, story(133), "1")
    };

    assert!(approved(&[]).shows("Merge #83"));
    let passed = RunState::Passed;
    assert!(approved(&[passed, passed]).shows("Merge #83"));
    for (state, who, what) in [
        (RunState::Queued, "CI 101", "Waits to start for #83"),
        (RunState::Running, "CI 101", "Runs for #83"),
        (RunState::Cancelled, "You", "Run again for #83: CI 101"),
        (RunState::Failed, "You", "Fix the checks of #83"),
    ] {
        let ui = approved(&[passed, state]);
        assert!(!ui.shows("Merge"), "{state:?}\n{}", ui.text());
        assert!(value(&ui, who).starts_with(what), "{}", ui.text());
    }
}

#[test]
fn failed_checks_and_requested_changes_wait_for_the_author() {
    let s = with(|s| {
        s.sessions.clear();
        pr_in(s, 90).reviewers = vec![Review {
            person: person("Lena"),
            verdict: Verdict::ChangesRequested,
            asked: Some(ago(60)),
            is_team: false,
            commit: None,
            ai: None,
        }];
    });
    let ui = tab(s, story(148), "1");

    assert!(ui.shows("Fix the checks of #90"), "{}", ui.text());
    assert!(ui.shows("Change #90 as Lena wants"));
}

/// Somebody else's pull request can have the same branch, for example in a fork.
#[test]
fn a_run_belongs_only_to_the_pull_request_it_names() {
    let s = with(|s| {
        let other = pr_in(s, 91).id.clone();
        let branch = pr_in(s, 83).branch.clone();
        let mut run = s.runs[0].clone();
        run.id = 100;
        run.state = RunState::Failed;
        run.repo = other.repo.clone();
        run.branch = branch;
        run.pr = Some(other);
        s.runs.push(run);
    });
    let ui = tab(s.clone(), story(133), "1");
    assert!(!ui.shows("Fix the checks of #83"), "{}", ui.text());

    let mut ui = Ui::showing(s);
    ui.size = (160, 45);
    ui.command(":board");
    ui.keys("/pay-133");
    assert!(!ui.shows("checks failed"), "{}", ui.text());
}

#[test]
fn a_story_on_a_board_without_columns_can_be_started() {
    let ui = tab(with(|s| s.columns.clear()), story(155), "1");

    assert_eq!(value(&ui, "You"), "Start the story");
}

/// The overview after this change to #85, which Alex opened.
fn with_pr(change: impl FnOnce(&mut Pr)) -> Ui {
    let mut data = snapshot();
    let pr = data.prs.iter_mut().find(|pr| pr.id.number == 85);
    change(pr.expect("#85"));
    tab(data, story(139), "1")
}

#[test]
fn comments_that_nobody_has_read_are_not_shown_as_none() {
    for (open, text) in [
        (None, "Not read yet"),
        (Some(0), "No open threads, the rest is not read yet"),
        (Some(1), "1 open thread, not read yet"),
        (Some(3), "3 open threads, not read yet"),
    ] {
        let ui = with_pr(|pr| {
            pr.remarks = None;
            pr.open_threads = open;
        });
        assert_eq!(value(&ui, "Comments"), text);
        let waits = open.is_some_and(|open| open > 0);
        assert_eq!(ui.shows("Look at"), waits, "{}", ui.text());
    }
}

#[test]
fn a_team_is_marked_and_needs_no_time() {
    let ui = with_pr(|pr| {
        pr.reviewers = vec![Review {
            person: pr.author.clone(),
            is_team: true,
            verdict: Verdict::Waiting,
            asked: None,
            commit: None,
            ai: None,
        }];
    });

    assert_eq!(value(&ui, "Reviews"), "● Alex (team) waiting");
    let lines = body(&ui);
    let row = lines.iter().find(|line| line.contains("Review #85"));
    let row = row.expect("somebody has to review");
    assert!(row.contains("Alex (team)"), "{row}");
}

/// The demo sprint, where these repos were never read.
fn unread(is_it: impl Fn(&Repo) -> bool) -> Snapshot {
    with(|s| {
        let repos = s.repos.iter_mut().filter(|repo| is_it(repo));
        repos.for_each(|repo| repo.synced_at = None);
    })
}

#[test]
fn checks_that_nobody_has_read_are_not_called_missing() {
    let unknown = with(|s| s.repos.clear());
    for data in [unread(|repo| repo.id == REPO), unknown] {
        let overview = tab(data.clone(), story(133), "1");
        assert_eq!(value(&overview, "Checks"), "Not read yet");
        let checks = tab(data, story(133), "6");
        assert!(checks.shows("Not read yet."), "{}", checks.text());
        assert!(!checks.shows("No checks ran yet."), "{}", checks.text());
    }
    // What another repo lacks says nothing about this one.
    let mut of_other = unread(|repo| repo.id != REPO);
    of_other.repos.sort_by_key(|repo| repo.id == REPO);
    let overview = tab(of_other.clone(), story(133), "1");
    assert_eq!(value(&overview, "Checks"), "None ran yet");
    assert!(tab(of_other, story(133), "6").shows("No checks ran yet."));
}

/// A check of #83 that ended like this in a run of GitHub Actions, or elsewhere.
fn check(name: &str, state: CheckState, run: Option<u64>) -> Check {
    Check {
        name: name.into(),
        workflow: None,
        workflow_id: None,
        event: None,
        pr: None,
        app: None,
        run,
        attempt: None,
        state,
        need: Need::Optional,
        job: None,
        url: None,
        at: Some(ago(60)),
    }
}

/// Only the newest runs of a repo are read, and other services have none at all.
#[test]
fn checks_without_a_known_run_are_shown() {
    let in_run = |run| Check {
        workflow_id: Some(7),
        event: Some("pull_request".into()),
        pr: Some(83),
        app: Some(1),
        attempt: Some(1),
        ..check("e2e", CheckState::Failed, Some(run))
    };
    let data = with(|s| {
        pr_in(s, 83).checks = vec![
            check("cover\u{202e}age", CheckState::Passed, None),
            // The later one replaces it.
            in_run(998),
            in_run(999),
        ];
    });
    let overview = tab(data.clone(), story(133), "1");
    assert_eq!(value(&overview, "Checks"), "✗ 1 failed, 1 passed");

    let checks = tab(data.clone(), story(133), "6");
    let place = |text: &str| {
        checks
            .text()
            .find(text)
            .unwrap_or_else(|| panic!("no {text}"))
    };
    assert!(place("✗ e2e") < place("✓ coverage"), "{}", checks.text());
    for wrong in ["No checks ran yet.", "Not read yet.", "\u{202e}"] {
        assert!(!checks.shows(wrong), "{}", checks.text());
    }

    // The same if nobody could read the runs.
    let unread = with(|s| {
        s.repos.clear();
        pr_in(s, 83).checks = pr_in(&mut data.clone(), 83).checks.clone();
    });
    let overview = tab(unread, story(133), "1");
    assert_eq!(value(&overview, "Checks"), "✗ 1 failed, 1 passed");
}

/// Beside runs that are known, so that nothing looks better than it is.
#[test]
fn a_check_counts_once_beside_the_known_runs() {
    let data = with(|s| {
        let other = check("Preview", CheckState::Failed, None);
        pr_in(s, 88).checks.push(other);
    });
    let overview = tab(data.clone(), story(142), "1");
    assert_eq!(value(&overview, "Checks"), "✗ 1 failed, 14 passed");
    let checks = tab(data, story(142), "6");
    assert!(checks.shows("Other checks"), "{}", checks.text());
    assert!(checks.shows("✗ Preview"), "{}", checks.text());
    let checks = tab(snapshot(), story(142), "6");
    assert!(!checks.shows("Other checks"), "{}", checks.text());
}

/// A run of the only workflow of #83, without its jobs.
fn run_of(id: u64, state: RunState, head: &str, minutes: i64) -> Run {
    let mut data = snapshot();
    let pr = pr_in(&mut data, 83).clone();
    Run {
        id,
        repo: pr.id.repo,
        workflow: "CI".into(),
        series: "7".into(),
        branch: pr.branch,
        head: Sha(head.into()),
        pr: None,
        state,
        jobs: None,
        at: ago(minutes),
        ..data.runs[0].clone()
    }
}

/// Its branch goes on, as `develop` does after each release.
#[test]
fn a_merged_pull_request_keeps_its_own_checks() {
    let data = with(|s| {
        let pr = pr_in(s, 83);
        pr.head = Sha("aaa".into());
        pr.state = PrState::Merged(ago(50));
        pr.clean = Cleanliness::Unknown(vec![Gap::NotReadYet]);
        pr.checks = vec![check("test", CheckState::Passed, Some(501))];
        s.runs.extend([
            run_of(501, RunState::Passed, "aaa", 100),
            run_of(502, RunState::Failed, "bbb", 10),
        ]);
    });

    let overview = tab(data.clone(), story(133), "1");
    assert_eq!(value(&overview, "Checks"), "✓ 1 passed");
    let checks = tab(data, story(133), "6");
    assert!(!checks.shows("Earlier runs"), "{}", checks.text());
}

/// The run that fixed it is behind the newest ones, so only its check is known.
#[test]
fn a_failure_of_an_older_commit_gives_way_to_a_newer_check() {
    let data = with(|s| {
        let pr = pr_in(s, 83);
        pr.head = Sha("bbb".into());
        pr.checks = vec![Check {
            workflow_id: Some(7),
            ..check("test", CheckState::Passed, Some(502))
        }];
        s.runs.push(run_of(501, RunState::Failed, "aaa", 100));
    });

    let overview = tab(data.clone(), story(133), "1");
    assert_eq!(value(&overview, "Checks"), "✓ 1 passed");
    assert!(!overview.shows("Fix the checks"), "{}", overview.text());
    let checks = tab(data.clone(), story(133), "6");
    let place = |text: &str| {
        checks
            .text()
            .find(text)
            .unwrap_or_else(|| panic!("no {text}"))
    };
    assert!(place("✓ test") < place("Earlier runs"), "{}", checks.text());
    assert!(place("Earlier runs") < place("✗ CI"), "{}", checks.text());

    let mut board = Ui::showing(data);
    board.size = (160, 45);
    board.command(":board");
    board.keys("/pay-133");
    assert!(!board.shows("checks failed"), "{}", board.text());
}

/// Such as with a token that may not read checks.
#[test]
fn no_check_is_only_claimed_if_github_says_so() {
    let data = with(|s| {
        let gaps = vec![Gap::NotReadYet, Gap::ChecksNotReadable];
        pr_in(s, 83).clean = Cleanliness::Unknown(gaps);
    });
    let overview = tab(data.clone(), story(133), "1");
    assert_eq!(value(&overview, "Checks"), "None among the newest runs");
    let checks = tab(data, story(133), "6");
    assert!(
        checks.shows("None among the newest runs."),
        "{}",
        checks.text()
    );
    assert!(!checks.shows("No checks ran yet."), "{}", checks.text());
}

#[test]
fn an_open_view_follows_when_the_checks_are_read() {
    for (number, before, after) in [
        ("1", "Not read yet", "None ran yet"),
        ("6", "Not read yet.", "No checks ran yet."),
    ] {
        let mut ui = tab(unread(|_| true), story(133), number);
        assert!(ui.shows(before), "{}", ui.text());

        show(&mut ui, snapshot());

        assert!(ui.shows(after), "{}", ui.text());
    }
}

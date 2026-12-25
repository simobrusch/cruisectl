//! What the detail view says about whether a pull request is clean, and what stops
//! its merge.

use cruisectl::domain::*;

use super::detail_support::*;
use super::support::*;

fn overview(s: Snapshot) -> Ui {
    tab(s, story(133), "1")
}

/// #83 after a change, with nobody asked and no agent.
fn with_pr(change: impl FnOnce(&mut Pr)) -> Snapshot {
    with(|s| {
        let pr = pr_in(s, 83);
        pr.reviewers.clear();
        change(pr);
    })
}

fn remark(id: &str) -> RemarkId {
    RemarkId(id.into())
}

/// The rows of a field, without the label and the space around them.
fn rows_of(ui: &Ui, label: &str) -> Vec<String> {
    let lines = body(ui);
    let mut lines = lines.iter().map(|line| line.trim_start_matches('▌'));
    let first = lines.by_ref().find(|line| line.trim().starts_with(label));
    let first = first.unwrap_or_else(|| panic!("no {label} in\n{}", ui.text()));
    let first = first.trim().trim_start_matches(label);
    let more = lines.take_while(|line| line.starts_with("              "));
    let rows = [first].into_iter().chain(more);
    rows.map(|row| row.trim().to_string()).collect()
}

#[test]
fn a_clean_pull_request_says_so() {
    let ui = overview(with_pr(|pr| {
        pr.clean = Cleanliness::Clean(pr.head.clone());
        pr.merge = MergeState::Ready;
    }));

    assert_eq!(rows_of(&ui, "State"), ["✓ Clean"], "{}", ui.text());
    assert_eq!(rows_of(&ui, "Merge"), ["✓ GitHub would merge this"]);
}

#[test]
fn every_flaw_and_every_gap_is_listed() {
    let ui = overview(with_pr(|pr| {
        pr.clean = Cleanliness::NotClean {
            flaws: vec![Flaw::Conflict, Flaw::CheckFailed("lint".into())],
            gaps: vec![Gap::RequiredMissing("build".into())],
        };
        pr.merge = MergeState::Blocked {
            by: vec![MergeBlock::Conflict, MergeBlock::ReviewMissing],
            gaps: Vec::new(),
        };
    }));

    assert_eq!(
        rows_of(&ui, "State"),
        [
            "✗ Not clean",
            "✗ The branch has conflicts with its target. Resolve them.",
            "✗ The check \"lint\" didn't pass. Open it to see why.",
            "? The required check \"build\" hasn't started. Find out what it",
            "waits for.",
        ],
        "{}",
        ui.text()
    );
    assert_eq!(
        rows_of(&ui, "Merge"),
        ["! Blocked: conflicts, an approval is missing"]
    );
}

/// "Clean" and "may be merged" are two things.
#[test]
fn a_merge_is_told_apart_from_clean() {
    let ui = overview(with_pr(|pr| {
        pr.clean = Cleanliness::Clean(pr.head.clone());
        pr.merge = MergeState::Blocked {
            by: vec![MergeBlock::ReviewMissing],
            gaps: Vec::new(),
        };
    }));
    assert_eq!(rows_of(&ui, "State"), ["✓ Clean"]);
    assert_eq!(rows_of(&ui, "Merge"), ["! Blocked: an approval is missing"]);

    let ui = overview(with_pr(|pr| {
        pr.clean = Cleanliness::Unknown(vec![Gap::NoCheckRan]);
        pr.merge = MergeState::Ready;
    }));
    let rows = [
        "? Not proven",
        "? No check has really run. Start one, or test it yourself.",
    ];
    assert_eq!(rows_of(&ui, "State"), rows);
    assert_eq!(rows_of(&ui, "Merge"), ["✓ GitHub would merge this"]);
}

/// What is unknown about the merge alone is written out, so that it is clear what
/// to do.
#[test]
fn an_unknown_merge_says_what_to_do() {
    let ui = overview(with_pr(|pr| {
        pr.clean = Cleanliness::Unknown(vec![Gap::MergeStatePending]);
        pr.merge = MergeState::Unknown(vec![Gap::QueueUnknown, Gap::MergeStatePending]);
    }));

    assert_eq!(
        rows_of(&ui, "Merge"),
        [
            "? Unknown: merge queue unknown, conflicts not known yet",
            "? It's unknown whether there is a merge queue. Look at the pull",
            "request on GitHub.",
        ],
        "{}",
        ui.text()
    );
}

#[test]
fn the_same_reason_is_listed_once() {
    let ui = overview(with_pr(|pr| {
        pr.clean = Cleanliness::NotClean {
            flaws: ["a", "b", "c"]
                .map(|id| Flaw::OpenAiRemark(remark(id)))
                .into(),
            gaps: ["d", "e"].map(|id| Gap::FixUnconfirmed(remark(id))).into(),
        };
    }));

    assert_eq!(
        rows_of(&ui, "State"),
        [
            "✗ Not clean",
            "✗ A comment of an AI is open. Fix it, or reject it with a",
            "reason. (3 times)",
            "? It's unknown whether the branch has the fix for a comment of",
            "an AI. Look at the fix. (2 times)",
        ],
        "{}",
        ui.text()
    );
}

#[test]
fn a_closed_pull_request_has_no_state_any_more() {
    for state in [PrState::Merged(ago(5)), PrState::Closed(ago(5))] {
        let ui = overview(with_pr(|pr| pr.state = state));
        assert!(ui.shows("#83"), "{}", ui.text());
        assert!(!ui.shows("Not proven") && !ui.shows("Merge "));
    }
}

#[test]
fn the_author_is_told_what_stops_the_merge() {
    let blocked = |by: &[MergeBlock]| MergeState::Blocked {
        by: by.to_vec(),
        gaps: Vec::new(),
    };
    let open = |ids: &[&str]| Cleanliness::NotClean {
        flaws: ids
            .iter()
            .map(|id| Flaw::OpenAiRemark(remark(id)))
            .collect(),
        gaps: Vec::new(),
    };
    let unknown = || Cleanliness::Unknown(vec![Gap::NoCheckRan]);
    for (clean, merge, hint) in [
        (
            unknown(),
            blocked(&[MergeBlock::Conflict]),
            "Resolve the conflicts of #83",
        ),
        (
            unknown(),
            blocked(&[MergeBlock::Behind]),
            "Bring #83 up to date",
        ),
        (
            unknown(),
            blocked(&[MergeBlock::ReviewMissing]),
            "Ask for a review of #83",
        ),
        (
            unknown(),
            blocked(&[MergeBlock::CodeOwnerMissing]),
            "Ask for a review of #83",
        ),
        (
            unknown(),
            blocked(&[MergeBlock::LastPushNotApproved]),
            "Ask for a review of #83",
        ),
        (
            open(&["a"]),
            blocked(&[]),
            "Look at 1 comment of an AI on #83",
        ),
        (
            open(&["a", "b"]),
            blocked(&[]),
            "Look at 2 comments of an AI on #83",
        ),
    ] {
        let ui = overview(with_pr(|pr| {
            pr.clean = clean;
            pr.merge = merge;
        }));
        let row = value(&ui, "You");
        assert!(row.starts_with(hint), "{hint}\n{}", ui.text());
    }
}

/// Whoever was asked is waited for already, and nobody reviews a draft.
#[test]
fn a_review_is_not_asked_for_twice() {
    let missing = || MergeState::Blocked {
        by: vec![MergeBlock::ReviewMissing],
        gaps: Vec::new(),
    };
    let asked = with(|s| pr_in(s, 83).merge = missing());
    let draft = with_pr(|pr| {
        pr.draft = true;
        pr.merge = missing();
    });
    for s in [asked, draft] {
        let ui = overview(s);
        assert!(!ui.shows("Ask for a review"), "{}", ui.text());
    }
}

/// They are the agent's turn, like everything but the comments of people.
#[test]
fn an_agent_at_work_resolves_the_conflicts_itself() {
    let s = with(|s| {
        pr_in(s, 90).merge = MergeState::Blocked {
            by: vec![MergeBlock::Conflict],
            gaps: Vec::new(),
        };
    });
    let ui = tab(s, story(148), "1");
    assert!(!ui.shows("Resolve the conflicts"), "{}", ui.text());
}

/// Such a comment may be nothing to fix, so it doesn't hide that it can be merged.
#[test]
fn a_comment_of_an_ai_does_not_hide_the_merge() {
    let ui = overview(with_pr(|pr| {
        pr.clean = Cleanliness::NotClean {
            flaws: vec![Flaw::OpenAiRemark(remark("a"))],
            gaps: Vec::new(),
        };
        pr.merge = MergeState::Ready;
    }));
    assert!(ui.shows("Merge #83"), "{}", ui.text());
    assert!(ui.shows("Look at 1 comment of an AI on #83"));
}

/// The list of checks has nothing about those, so without this they look fine.
#[test]
fn required_checks_that_never_started_are_among_the_checks() {
    let missing = |name: &str| Gap::RequiredMissing(name.into());
    let with_missing = |checks: Vec<Check>| {
        with_pr(|pr| {
            pr.checks = checks;
            pr.clean = Cleanliness::Unknown(vec![missing("build"), missing("li\u{202e}nt")]);
            pr.merge = MergeState::Blocked {
                by: vec![
                    MergeBlock::CheckMissing("build".into()),
                    MergeBlock::CheckMissing("e2e".into()),
                ],
                gaps: Vec::new(),
            };
        })
    };
    let passed = check("Preview", CheckState::Passed, None);
    for s in [with_missing(Vec::new()), with_missing(vec![passed])] {
        let ui = tab(s, story(133), "6");
        assert!(ui.shows("Required, but not started"), "{}", ui.text());
        for name in ["○ build", "○ lint", "○ e2e"] {
            let rows = body(&ui).iter().filter(|row| row.contains(name)).count();
            assert_eq!(rows, 1, "{name}\n{}", ui.text());
        }
    }
    let ui = tab(snapshot(), story(142), "6");
    assert!(!ui.shows("not started"), "{}", ui.text());
}

/// PAY-133, whose only reviewer was asked this many hours ago. It is Tuesday noon.
fn asked(hours: i64) -> Snapshot {
    with(|s| {
        let reviewers = &mut pr_in(s, 83).reviewers;
        reviewers.retain(|review| review.verdict == Verdict::Waiting);
        reviewers[0].asked = Some(ago(hours * 60));
    })
}

/// The row of a story in a list, or the card and all that follows.
fn from(ui: &Ui, key: &str) -> String {
    let text = ui.text();
    let at = text
        .find(key)
        .unwrap_or_else(|| panic!("no {key} in\n{text}"));
    text[at..].to_string()
}

/// Two days, and the weekend doesn't count.
#[test]
fn a_review_that_takes_too_long_stands_out_everywhere() {
    for (hours, waited, is_too_long) in [
        (24, "1d", false),
        (95, "3d", false),
        (97, "4d", true),
        (240, "10d", true),
    ] {
        let ui = overview(asked(hours));
        let mark = if is_too_long { ", too long" } else { "" };
        let row = value(&ui, "Lena");
        assert_eq!(row, format!("Review #83   {waited}{mark}"));

        let mut ui = Ui::showing(asked(hours));
        ui.size = (160, 45);
        ui.command(":board");
        let shown = from(&ui, "PAY-133").contains(&format!("waits too long: {waited}"));
        assert_eq!(shown, is_too_long, "{hours}\n{}", ui.text());

        ui.command(":work");
        let row = from(&ui, "PAY-133");
        let row = row.lines().next().expect("a row");
        let mark = if is_too_long { "!" } else { "" };
        assert!(row.ends_with(&format!("  {waited}{mark}")), "{row}");
    }
}

/// Only what somebody is asked for is late. A story may well take a week.
#[test]
fn nothing_else_takes_too_long() {
    let s = with(|s| {
        session_in(s, 142).since = ago(60 * 240);
        let pr = pr_in(s, 88);
        pr.updated = ago(60 * 240);
        for remark in pr.remarks.iter_mut().flatten() {
            remark.at = ago(60 * 240);
        }
    });
    let ui = tab(s.clone(), story(142), "1");
    assert!(value(&ui, "You").ends_with("10d"), "{}", ui.text());
    assert!(!ui.shows("too long"), "{}", ui.text());
    let mut ui = Ui::showing(s);
    ui.size = (160, 45);
    ui.command(":work");
    assert!(ui.shows("10d") && !ui.shows("10d!"), "{}", ui.text());
}

#[test]
fn a_comment_without_an_answer_takes_too_long_too() {
    let s = with(|s| {
        let pr = pr_in(s, 85);
        for remark in pr.remarks.iter_mut().flatten() {
            remark.at = ago(60 * 100);
        }
    });
    let ui = tab(s, story(139), "1");
    let row = value(&ui, "You");
    assert_eq!(row, "Answer 2 comments on #85   4d, too long");
    // Jonas was only asked just now.
    assert!(value(&ui, "Jonas").ends_with("50m"), "{}", ui.text());
}

use super::*;
use crate::domain::fixtures::{pr, run, snapshot};
use crate::domain::samples::{deeds, sha};
use crate::domain::{Cleanliness, Flaw, Gap, MergeBlock, MergeState, Pr, Run, RunState, Snapshot};

/// The snapshot knows the pull request and the run of all the sample deeds.
fn known(change: impl FnOnce(Pr) -> Pr) -> Snapshot {
    let deed_pr = crate::domain::samples::pr();
    let deed_run = crate::domain::samples::run();
    Snapshot {
        prs: vec![change(Pr {
            title: "Add card form".into(),
            head: Sha("a1b2c3d4e5".into()),
            base: "main".into(),
            id: deed_pr.id.clone(),
            ..pr(1)
        })],
        runs: vec![Run {
            id: deed_run.id,
            repo: deed_run.repo,
            workflow: "deploy".into(),
            branch: "main".into(),
            ..run(1, RunState::Failed)
        }],
        ..snapshot()
    }
}

fn merge_at(head: &str) -> Deed {
    Deed::Merge {
        pr: crate::domain::samples::pr_id(),
        head: Sha(head.into()),
        base: "main".into(),
        method: Some(MergeMethod::Squash),
        title: String::new(),
        body: String::new(),
    }
}

fn text(deed: &Deed, s: &Snapshot) -> String {
    match question(deed, s) {
        Some(Ask::Yes(text) | Ask::Word { question: text, .. }) => text,
        None => String::new(),
    }
}

/// Also reviewing, deploying, and all else that is a judgment about a commit.
#[test]
fn merging_always_names_a_head() {
    for deed in deeds() {
        let is_about_a_commit = matches!(
            deed,
            Deed::Merge { .. }
                | Deed::Review { .. }
                | Deed::Deploy { .. }
                | Deed::SetDraft { .. }
                | Deed::AskReviewers { .. }
                | Deed::AskCopilot { .. }
                | Deed::DeleteBranch { .. }
        );
        assert_eq!(deed.head().is_some(), is_about_a_commit, "{deed:?}");
        let is_only_a_draft = matches!(deed, Deed::SetDraft { draft: true, .. });
        if let Some(head) = deed.head().filter(|_| !is_only_a_draft) {
            let text = text(&deed, &known(|pr| pr));
            assert!(text.contains(&head.0), "{text}");
        }
    }
}

#[test]
fn every_deed_that_others_see_asks_first() {
    for s in [snapshot(), known(|pr| pr)] {
        for deed in deeds() {
            let is_local = matches!(
                deed,
                Deed::Link { .. }
                    | Deed::ForgetLink { .. }
                    | Deed::Answer { .. }
                    | Deed::ForgetAnswer { .. }
            );
            let ask = question(&deed, &s);
            assert_eq!(ask.is_none(), is_local, "{deed:?}");
            let is_met = |consent| ask.as_ref().is_none_or(|ask| ask.is_met_by(&consent));
            assert_eq!(is_met(Consent::None), is_local, "{deed:?}");
        }
    }
}

#[test]
fn a_deployment_needs_the_typed_name() {
    let deed = |approve| Deed::Deploy {
        repo: crate::domain::samples::run().repo,
        run: 7,
        attempt: 1,
        head: Sha("a1b2c3d4e5".into()),
        environments: vec![(5, "production".into())],
        approve,
        comment: String::new(),
    };
    let s = known(|pr| pr);

    let ask = question(&deed(true), &s).expect("a question");
    let question_text = "Let \"deploy\" in shop/pay on \"main\" (run 7, attempt 1) \
        at a1b2c3d go to \"production\"? Type production to go on.";
    let expected = Ask::Word {
        question: question_text.into(),
        word: "production".into(),
    };
    assert_eq!(ask, expected);
    assert!(!ask.is_met_by(&Consent::Yes));
    assert!(!ask.is_met_by(&Consent::Typed("Production".into())));
    assert!(!ask.is_met_by(&Consent::Typed(String::new())));
    assert!(ask.is_met_by(&Consent::Typed(" production ".into())));

    let ask = question(&deed(false), &s).expect("a question");
    let expected = "Reject \"production\" for \"deploy\" in shop/pay on \"main\" \
        (run 7, attempt 1) at a1b2c3d? That ends the run.";
    assert_eq!(ask, Ask::Yes(expected.into()));
    assert!(ask.is_met_by(&Consent::Yes));
    assert!(!ask.is_met_by(&Consent::Typed("production".into())));
}

#[test]
fn an_empty_name_never_counts_as_typed() {
    let nothing = Ask::Word {
        question: "Go to nowhere?".into(),
        word: String::new(),
    };

    assert!(!nothing.is_met_by(&Consent::Typed(String::new())));
}

fn unclean() -> Cleanliness {
    Cleanliness::NotClean {
        flaws: vec![Flaw::Conflict, Flaw::CheckFailed("test".into())],
        gaps: vec![Gap::StillRunning("lint".into()), Gap::NoCheckRan],
    }
}

const ALL_OF_IT: &str = "It isn't clean:\n\
    - The branch has conflicts with its target. Resolve them.\n\
    - The check \"test\" didn't pass. Open it to see why.\n\
    - The check \"lint\" isn't finished. Wait for it.\n\
    - No check has really run. Start one, or test it yourself.";

#[test]
fn an_unclean_pr_names_everything_before_it_goes_out() {
    let s = |clean| known(|pr| Pr { clean, ..pr });
    let id = crate::domain::samples::pr_id();
    let head = Sha("a1b2c3d4e5".into());
    let send = Deed::SetDraft {
        pr: id.clone(),
        head: head.clone(),
        draft: false,
    };
    let start = "Send shop/pay#12 \"Add card form\" at a1b2c3d to the team? \
        Its reviewers get a message.";
    assert_eq!(text(&send, &s(unclean())), format!("{start}\n{ALL_OF_IT}"));
    let gaps = Cleanliness::Unknown(vec![Gap::NoCheckRan]);
    assert_eq!(
        text(&send, &s(gaps)),
        format!(
            "{start}\nNobody knows whether it is clean:\n\
             - No check has really run. Start one, or test it yourself."
        )
    );
    let clean = || Cleanliness::Clean(head.clone());
    assert_eq!(text(&send, &s(clean())), start);

    // Whoever gets a message is named before the list.
    let both = Errand {
        then: Some(Deed::AskReviewers {
            pr: id,
            head: head.clone(),
            people: vec!["lena".into()],
        }),
        ..send.into()
    };
    let Some(Ask::Yes(both)) = question_about(&both, &s(unclean())) else {
        panic!("a yes is enough");
    };
    let people = "After that: Ask \"lena\" to review";
    assert!(both.contains(&format!("\n{people}")), "{both}");
    assert!(both.ends_with(ALL_OF_IT), "{both}");
}

#[test]
fn a_merge_says_what_speaks_against_it() {
    let head = "a1b2c3d4e5";
    let with = |clean, merge| known(|pr| Pr { clean, merge, ..pr });
    let clean = |sha: &str| Cleanliness::Clean(Sha(sha.into()));
    let start = "Merge shop/pay#12 \"Add card form\" at a1b2c3d into \"main\" as one commit?";
    let ready = || MergeState::Ready;
    let blocked = MergeState::Blocked {
        by: vec![MergeBlock::Conflict, MergeBlock::ReviewMissing],
        gaps: Vec::new(),
    };
    for (clean, merge, doubts) in [
        (clean(head), ready(), String::new()),
        (
            clean("0ld"),
            ready(),
            "\nNobody knows whether it is clean.".into(),
        ),
        (unclean(), ready(), format!("\n{ALL_OF_IT}")),
        // What is said already isn't said twice.
        (
            unclean(),
            blocked,
            format!(
                "\n{ALL_OF_IT}\nGitHub may refuse it:\n\
                 - An approval is missing. Ask for a review."
            ),
        ),
        (
            clean(head),
            MergeState::Unknown(vec![Gap::MergeStatePending]),
            "\nGitHub may refuse it:\n\
             - GitHub is still looking for conflicts. Wait a few seconds."
                .into(),
        ),
    ] {
        let said = text(&merge_at(head), &with(clean, merge));
        assert_eq!(said, format!("{start}{doubts}"));
    }

    let older = text(&merge_at("0ld"), &with(clean(head), ready()));
    assert!(older.ends_with("\nIt has newer commits."), "{older}");
    // Nothing is known about it.
    let unknown = text(&merge_at(head), &snapshot());
    let start = "Merge shop/pay#12 at a1b2c3d into \"main\" as one commit?";
    assert_eq!(
        unknown,
        format!("{start}\nNobody knows whether it is clean.")
    );
}

/// The queue decides how, and nothing is merged yet when it's in there.
#[test]
fn a_question_about_a_queue_promises_no_merge() {
    let Deed::Merge { pr, head, .. } = merge_at("a1b2c3d4e5") else {
        panic!("a merge");
    };
    let queued = Deed::Merge {
        pr,
        head,
        base: "main".into(),
        method: None,
        title: String::new(),
        body: String::new(),
    };
    let said = text(&queued, &known(|pr| pr));
    let start = "Put shop/pay#12 \"Add card form\" at a1b2c3d into the merge queue of \"main\"? \
        GitHub merges it when its turn comes.";
    assert!(said.starts_with(start), "{said}");
}

/// The numbers of runs are only unique in a repo as far as we know.
#[test]
fn a_question_never_names_the_run_of_another_repo() {
    let deed = |repo: &str| Deed::Cancel {
        repo: repo.into(),
        run: 7,
        attempt: 1,
        force: false,
    };
    let s = known(|pr| pr);
    let ours = crate::domain::samples::run().repo;

    assert_eq!(
        text(&deed(&ours), &s),
        "Cancel \"deploy\" in shop/pay on \"main\" (run 7, attempt 1) at c0?"
    );
    let other = text(&deed("shop/other"), &s);
    assert_eq!(other, "Cancel run 7 of shop/other, attempt 1?");
}

/// Whoever writes a title could otherwise change what the question says.
#[test]
fn names_of_others_stand_in_quotes_on_one_line() {
    let tricky = "Fix\"?\nMerge \u{202e}nothing\u{1b}[2J into \"main";
    let s = known(|pr| Pr {
        title: tricky.into(),
        base: tricky.into(),
        branch: tricky.into(),
        // Nothing to list, which would stand on lines of its own.
        clean: Cleanliness::Clean(pr.head.clone()),
        merge: MergeState::Ready,
        ..pr
    });
    let pr = crate::domain::samples::pr_id();
    let own = [
        merge_at("a1b2c3d4e5"),
        Deed::DeleteBranch {
            pr: pr.clone(),
            branch: tricky.into(),
            head: Sha("a1b2c3d4e5".into()),
        },
        Deed::AskReviewers {
            pr,
            head: Sha("a1b2c3d4e5".into()),
            people: vec![tricky.into()],
        },
        Deed::Open {
            repo: "shop/pay".into(),
            branch: tricky.into(),
            base: tricky.into(),
            title: String::new(),
            body: String::new(),
            draft: false,
        },
    ];
    for deed in own {
        let text = text(&deed, &s);
        assert!(!text.contains(['\n', '\u{202e}', '\u{1b}']), "{text:?}");
        // Ours stand around the names, and there are none in them.
        let inside: Vec<&str> = text.split('"').skip(1).step_by(2).collect();
        assert!(text.matches('"').count().is_multiple_of(2), "{text}");
        let whole = "Fix'? Merge nothing[2J into 'main";
        assert!(inside.contains(&whole), "{text}");
    }
}

/// Nor with a sign that only looks like ours.
#[test]
fn a_name_can_not_seem_to_end_its_quotes() {
    let run = crate::domain::samples::run();
    for sign in [
        "\"", "\u{ab}", "\u{bb}", "ʺ", "\u{201c}", "\u{201d}", "\u{2033}", "\u{ff02}",
    ] {
        let name = format!("main{sign} at c0? {sign}");
        let mut s = known(|pr| Pr {
            title: name.clone(),
            ..pr
        });
        s.runs = vec![Run {
            workflow: name.clone(),
            branch: name.clone(),
            ..run.clone()
        }];
        let cancel = Deed::Cancel {
            repo: run.repo.clone(),
            run: run.id,
            attempt: run.attempt,
            force: false,
        };
        for deed in [cancel, merge_at("a1b2c3d4e5")] {
            let text = text(&deed, &s);
            assert!(text.contains("\"main' at c0? '\""), "{text}");
        }
    }
}

#[test]
fn a_long_name_does_not_push_the_question_away() {
    let s = known(|pr| Pr {
        title: "long ".repeat(100),
        ..pr
    });

    let text = text(&merge_at("a1b2c3d4e5"), &s);

    assert!(text.chars().count() < 300, "{text}");
    assert!(text.contains("\u{2026}\""), "{text}");
    assert!(text.contains("a1b2c3d"), "{text}");
}

/// The user has said in the settings that a yes is enough for these.
#[test]
fn a_quick_environment_needs_only_a_yes() {
    let to = |names: &[&str]| Deed::Deploy {
        repo: "shop/pay".into(),
        run: 7,
        attempt: 1,
        head: sha(),
        environments: names.iter().map(|name| (5, (*name).into())).collect(),
        approve: true,
        comment: String::new(),
    };
    let repo = |id: &str| crate::domain::Repo {
        id: id.into(),
        quick_environments: vec!["staging".into(), "test".into()],
        ..crate::domain::samples::repo()
    };
    let needs_word = |deed: &Deed, id: &str| {
        let s = Snapshot {
            repos: vec![repo(id)],
            ..known(|pr| pr)
        };
        matches!(question(deed, &s), Some(Ask::Word { .. }))
    };

    assert!(!needs_word(&to(&["staging"]), "shop/pay"));
    assert!(!needs_word(&to(&["staging", "test"]), "shop/pay"));
    // One that isn't among them is enough, and so is another repo.
    assert!(needs_word(&to(&["staging", "production"]), "shop/pay"));
    assert!(needs_word(&to(&["Staging"]), "shop/pay"));
    assert!(needs_word(&to(&["staging"]), "shop/other"));
    assert!(needs_word(&to(&[]), "shop/pay"));
}

#[test]
fn an_identity_tells_every_deed_and_login_apart() {
    let all = deeds();
    let ids: std::collections::HashSet<DeedId> =
        all.iter().map(|deed| DeedId::of(Some("1"), deed)).collect();
    assert_eq!(ids.len(), all.len());

    let deed = &all[3];
    let id = DeedId::of(Some("1"), deed);
    assert_eq!(id, DeedId::of(Some("1"), &deed.clone()));
    assert_ne!(id, DeedId::of(Some("2"), deed));
    assert_ne!(id, DeedId::of(None, deed));
    assert_ne!(id, DeedId::of(Some("1"), &deed.without_text()));
    // It is what a file may have instead of the text.
    assert!(id.0.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn a_deed_without_its_texts_has_none_left() {
    for deed in deeds() {
        let bare = deed.without_text();
        assert!(!bare.has_text(), "{bare:?}");
        assert_eq!(bare.head(), deed.head());
    }
}

/// Every repo has a `CI` on `main`, and nobody sees the form any more.
#[test]
fn the_question_about_a_run_names_its_repo_and_commit() {
    let mut s = known(|pr| pr);
    s.runs[0].head = Sha("a1b2c3d4e5".into());
    let cancel = |force| Deed::Cancel {
        repo: s.runs[0].repo.clone(),
        run: s.runs[0].id,
        attempt: 1,
        force,
    };
    let run = "\"deploy\" in shop/pay on \"main\" (run 7, attempt 1) at a1b2c3d";
    assert_eq!(text(&cancel(false), &s), format!("Cancel {run}?"));
    assert_eq!(
        text(&cancel(true), &s),
        format!("Force {run} to end? Its jobs can't clean up then.")
    );
}

/// They can have the same workflow, branch and commit.
#[test]
fn two_runs_are_never_asked_about_with_the_same_words() {
    let mut s = known(|pr| pr);
    let mut other = s.runs[0].clone();
    other.id = 8;
    s.runs.push(other);
    let repo = &s.runs[0].repo;
    let deploy = |run, attempt, approve| Deed::Deploy {
        repo: repo.clone(),
        run,
        attempt,
        head: s.runs[0].head.clone(),
        environments: vec![(5, "production".into())],
        approve,
        comment: String::new(),
    };
    let (cancel, rerun) = (
        |run, attempt, force| Deed::Cancel {
            repo: repo.clone(),
            run,
            attempt,
            force,
        },
        |run, attempt| Deed::Rerun {
            repo: repo.clone(),
            run,
            attempt,
            what: RerunWhat::All,
        },
    );

    // The attempt is the one that the user decided about, whichever is known by now.
    for (run, attempt) in [(7, 1), (8, 1), (8, 2), (9, 2)] {
        for deed in [
            cancel(run, attempt, false),
            cancel(run, attempt, true),
            rerun(run, attempt),
            deploy(run, attempt, true),
            deploy(run, attempt, false),
        ] {
            let Some(Ask::Yes(text) | Ask::Word { question: text, .. }) = question(&deed, &s)
            else {
                panic!("no question about {deed:?}");
            };
            assert!(text.contains(&format!("run {run}")), "{text}");
            assert!(text.contains(&format!("attempt {attempt}")), "{text}");
        }
    }
}

fn start(branch: &str, inputs: &[(&str, &str)]) -> Deed {
    let inputs = inputs.iter();
    let inputs = inputs.map(|(name, value)| ((*name).into(), (*value).into()));
    Deed::Start {
        repo: "shop/pay".into(),
        workflow: 3,
        branch: branch.into(),
        inputs: inputs.collect(),
    }
}

/// What the user is asked before a start, with these names of the workflow.
fn asked(deed: Deed, workflow: &str, unset: &[&str]) -> String {
    let errand = Errand {
        start: Some(StartNames {
            workflow: workflow.into(),
            file: "deploy.yml".into(),
            unset: unset.iter().map(|name| (*name).into()).collect(),
        }),
        ..deed.into()
    };
    match question_about(&errand, &snapshot()) {
        Some(Ask::Yes(text)) => text,
        other => panic!("{other:?}"),
    }
}

/// Nobody sees the form any more when they say yes.
#[test]
fn the_question_before_a_start_names_all_that_is_sent() {
    let deed = start("feat/card", &[("environment", "staging"), ("why", "")]);

    assert_eq!(
        asked(deed.clone(), "Deploy", &["size", "notes"]),
        "Start \"Deploy\" (\"deploy.yml\") in shop/pay on \"feat/card\"?\n\
         \u{2502} \"environment\": \"staging\"\n\
         \u{2502} \"why\": \"\"\n\
         These have no value and aren't sent: \"size\", \"notes\"."
    );
    // Without a name, its number at least can be looked up.
    let unknown = text(&deed, &snapshot());
    let first = "Start the workflow 3 in shop/pay on \"feat/card\"?\n";
    assert!(unknown.starts_with(first), "{unknown}");
}

/// The end of a branch can be the only part that differs.
#[test]
fn the_question_before_a_start_shows_its_branch_and_values_whole() {
    let long = "word ".repeat(100);
    let long = long.trim();
    let branch = format!("dependabot/{}", "deep/".repeat(30));

    let text = asked(start(&branch, &[("notes", long)]), "Deploy", &[]);

    assert!(text.contains(&format!("on \"{branch}\"?")), "{text}");
    assert!(text.contains(&format!("\"{long}\"")), "{text}");
}

/// Otherwise the user would agree to something else than what is sent.
#[test]
fn two_different_values_never_read_the_same() {
    let mut read: Vec<String> = Vec::new();
    for (value, shown) in [
        ("{\"env\": \"prod\"}", r#"{\"env\": \"prod\"}"#),
        ("{'env': 'prod'}", "{'env': 'prod'}"),
        (r#"{\"env\": \"prod\"}"#, r#"{\\\"env\\\": \\\"prod\\\"}"#),
        ("a b", "a b"),
        (" a  b ", "<space>a <space>b<space>"),
        ("<space>a", r"\<space>a"),
        ("a\nb", r"a\nb"),
        (r"a\nb", r"a\\nb"),
        ("a\r\nb\tc", r"a\r\nb\tc"),
        ("main\u{202e}x", "main<U+202E>x"),
        ("main<U+202E>x", r"main\<U+202E>x"),
        ("mainx", "mainx"),
        ("a\u{a0}b", "a<U+00A0>b"),
        ("a\u{2028}b", "a<U+2028>b"),
        ("\u{1b}[2J", "<U+001B>[2J"),
        ("a < b", "a < b"),
    ] {
        let text = asked(start("main", &[("value", value)]), "Deploy", &[]);
        let (_, line) = text.split_once('\n').expect("a line for the value");
        assert_eq!(line, format!("\u{2502} \"value\": \"{shown}\""));
        // The window makes it safe once more, which must not change it.
        assert_eq!(crate::clean::clean(line), line);
        assert!(!read.contains(&text), "{text}");
        read.push(text);
    }
}

/// Whoever expects their latest commit to run would wait for nothing.
#[test]
fn the_question_before_a_rerun_names_its_old_commit() {
    let rerun = |what, run| Deed::Rerun {
        repo: crate::domain::samples::run().repo,
        run,
        attempt: 1,
        what,
    };
    let mut s = known(|pr| pr);
    s.runs[0].head = Sha("a1b2c3d4e5".into());
    s.runs[0].jobs = Some(vec![crate::domain::Job {
        id: 31,
        name: "lint".into(),
        state: RunState::Failed,
        seconds: None,
        steps: Vec::new(),
    }]);
    let after = "of \"deploy\" in shop/pay on \"main\" (run 7, attempt 1) again? It uses the same \
                 commit as before, a1b2c3d.";
    for (what, named) in [
        (RerunWhat::All, "all jobs"),
        (RerunWhat::Failed, "the failed jobs"),
        (
            RerunWhat::Job(31),
            "the job \"lint\" and those that need it",
        ),
        (RerunWhat::Job(32), "this job and those that need it"),
    ] {
        assert_eq!(text(&rerun(what, 7), &s), format!("Run {named} {after}"));
    }
    let unknown = text(&rerun(RerunWhat::All, 8), &s);
    assert!(unknown.ends_with("again? It uses the same commit as before."));
}

/// An app can have nearly the same name.
#[test]
fn only_the_whole_name_is_that_of_copilot() {
    for name in [
        "Copilot",
        "@copilot",
        "copilot[bot]",
        "copilot-pull-request-reviewer",
        "Copilot-Pull-Request-Reviewer[bot]",
    ] {
        assert!(is_copilot(name), "{name}");
    }
    for name in [
        "copilot-pull-request-reviewer-pro",
        "copilot-pull-request-reviewer1",
        "copilot-pull-request-reviewer-pro[bot]",
        "copilot-swe-agent",
        "my-copilot",
        "",
    ] {
        assert!(!is_copilot(name), "{name}");
    }
}

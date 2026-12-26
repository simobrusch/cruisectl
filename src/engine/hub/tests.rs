use super::*;
use crate::domain::fixtures::{alex, at, lena, pr, pr_id, remark, run};
use crate::domain::{
    Answered, Cleanliness, Flaw, MergePlan, MergeState, Person, PrState, Remark, RemarkHead,
    Repeat, RepoRight, RunState, SeenRemark, Talk, Thread, ThreadHead, ThreadKind, ThreadRights,
};
use crate::ports::GitHubItem;

mod names;
mod plans;
mod runs;

const DAY: i64 = 24 * 60 * 60;
/// The repo of the fixtures.
fn repo_id() -> String {
    pr_id(1).repo
}

fn repo(id: &str) -> Repo {
    Repo {
        id: id.into(),
        default_branch: Some("main".into()),
        right: RepoRight::Write,
        synced_at: None,
        knows_prs: false,
        quick_environments: Vec::new(),
    }
}

/// A pull request and a run in each of these repos.
fn data(repos: &[&str], number: u32) -> GitHubData {
    let of = |repo: &&str| Pr {
        id: PrId {
            repo: (*repo).into(),
            number,
        },
        ..pr(number)
    };
    let runs = (0..).zip(repos).map(|(index, repo)| Run {
        repo: (*repo).into(),
        ..run(u64::from(number) * 10 + index, RunState::Passed)
    });
    GitHubData {
        me: Some(alex()),
        repos: repos.iter().map(|id| repo(id)).collect(),
        prs: repos.iter().map(of).collect(),
        runs: runs.collect(),
    }
}

fn fetched(data: GitHubData, missing: Vec<GitHubPart>) -> GitHubFetched {
    GitHubFetched {
        data: Some(data),
        missing,
        cut: Vec::new(),
        gone: Vec::new(),
        problems: Vec::new(),
    }
}

fn plan_with(remarks: Vec<RemarkHead>, clean: Cleanliness) -> MergePlan {
    MergePlan {
        head: pr(1).head,
        base: "main".into(),
        merge: MergeState::Ready,
        clean,
        remarks: Some(remarks),
        ways: Vec::new(),
        has_queue: false,
        is_stacked: false,
        deletes_branch: false,
    }
}

/// What is shown of the plan while the list has these remarks.
fn shown_plan(hub: &Hub, plan: MergePlan) -> Cleanliness {
    let at = Subject::MergePlan(pr_id(1));
    match hub.with_answers(&at, Content::MergePlan(plan)) {
        Content::MergePlan(plan) => plan.clean,
        other => panic!("{other:?}"),
    }
}

fn hub_with(remarks: Vec<RemarkHead>) -> Hub {
    let listed = Pr {
        remarks: Some(remarks),
        ..pr(1)
    };
    Hub::of_saved(GitHubData {
        prs: vec![listed.remembering(None)],
        ..GitHubData::default()
    })
}

fn of_ai(number: i64) -> RemarkHead {
    RemarkHead {
        from_ai: true,
        ..remark(lena(), number)
    }
}

fn not_clean(open: &RemarkHead) -> Cleanliness {
    Cleanliness::NotClean {
        flaws: vec![Flaw::OpenAiRemark(open.id.clone())],
        gaps: Vec::new(),
    }
}

#[test]
fn the_plan_for_a_merge_knows_the_own_answers() {
    let remark = of_ai(1);
    let mut hub = hub_with(vec![remark.clone()]);
    let answer = OwnAnswer {
        answer: Answered::Rejected("We need it.".into()),
        at: Timestamp::UNIX_EPOCH,
        edited: None,
    };
    hub.load_answers([(pr_id(1), remark.id.clone(), answer)]);

    let plan = plan_with(vec![remark.clone()], not_clean(&remark));
    assert_eq!(shown_plan(&hub, plan), Cleanliness::Clean(pr(1).head));

    // The list doesn't know yet that the AI has changed it since.
    let edited = RemarkHead {
        edited: Some(at(5)),
        ..remark.clone()
    };
    let plan = plan_with(vec![edited], not_clean(&remark));
    assert_eq!(shown_plan(&hub, plan), not_clean(&remark));
}

/// The second of these remarks says what the first one has said, and it was the first one
/// that the user has rejected.
fn hub_with_repeat(old: &RemarkHead, new: &RemarkHead) -> Hub {
    let mut hub = hub_with(vec![old.clone(), new.clone()]);
    let known = &mut hub.data.prs[0];
    known.clean = not_clean(new);
    known.repeats = vec![Repeat {
        remark: seen(new),
        of: vec![seen(old)],
    }];
    let answer = OwnAnswer {
        answer: Answered::Rejected("We need it.".into()),
        at: Timestamp::UNIX_EPOCH,
        edited: None,
    };
    hub.load_answers([(pr_id(1), old.id.clone(), answer)]);
    hub
}

fn talk_of(head: &RemarkHead) -> Talk {
    let remark = Remark {
        id: head.id.clone(),
        author: head.author.clone(),
        from_ai: head.from_ai,
        kind: head.kind,
        at: head.at,
        edited: head.edited,
        text: "This can panic.".into(),
        is_cut: false,
        answer: None,
        open: true,
    };
    let thread = Thread {
        id: ThreadId("PRRT_1".into()),
        kind: ThreadKind::Lines,
        place: None,
        lines: Vec::new(),
        about: None,
        is_resolved: false,
        is_outdated: false,
        can: ThreadRights {
            reply: true,
            resolve: true,
            reopen: false,
        },
        remarks: vec![remark],
    };
    Talk {
        threads: vec![thread],
        has_pending_review: false,
        is_cut: false,
        is_refused: false,
    }
}

fn seen(remark: &RemarkHead) -> SeenRemark {
    SeenRemark {
        id: remark.id.clone(),
        edited: remark.edited,
    }
}

#[test]
fn a_repeated_comment_keeps_its_answer() {
    let (old, new) = (of_ai(1), of_ai(2));
    let hub = hub_with_repeat(&old, &new);
    let clean = Cleanliness::Clean(pr(1).head);

    let shown = hub.shown_prs().remove(0);
    assert_eq!(shown.clean, clean);
    let remarks = shown.remarks.expect("remarks");
    assert!(remarks.iter().all(|remark| !remark.open), "{remarks:?}");
    assert_eq!(shown.repeats, [], "no window needs them");

    let plan = plan_with(vec![old.clone(), new.clone()], not_clean(&new));
    assert_eq!(shown_plan(&hub, plan), clean);

    let content = Content::Talk(talk_of(&new));
    let Content::Talk(talk) = hub.with_answers(&Subject::Talk(pr_id(1)), content) else {
        panic!("no talk");
    };
    let remark = &talk.threads[0].remarks[0];
    let why = Answered::Rejected("We need it.".into());
    assert_eq!((&remark.answer, remark.open), (&Some(why), false));

    // It was changed since, and the list doesn't know that yet.
    let edited = RemarkHead {
        edited: Some(at(9)),
        ..new.clone()
    };
    let plan = plan_with(vec![old, edited], not_clean(&new));
    assert_eq!(shown_plan(&hub, plan), not_clean(&new));
}

/// GitHub leaves the thread resolved, and the list hasn't read the new remark yet.
#[test]
fn the_plan_for_a_merge_sees_a_remark_that_the_list_lacks() {
    let resolved = |number| RemarkHead {
        open: false,
        thread: Some(ThreadHead {
            id: ThreadId("PRRT_1".into()),
            is_resolved: true,
        }),
        ..of_ai(number)
    };
    let (old, new) = (resolved(1), resolved(2));
    let hub = hub_with(vec![old.clone()]);
    let clean = Cleanliness::Clean(pr(1).head);

    let same = plan_with(vec![old.clone()], clean.clone());
    assert_eq!(shown_plan(&hub, same), clean);
    let later = plan_with(vec![old, new.clone()], clean);
    assert_eq!(shown_plan(&hub, later), not_clean(&new));
}

/// Asks, takes the answer, and returns the question.
fn sync(hub: &mut Hub, answer: GitHubFetched, second: i64) -> GitHubAsk {
    let ask = hub.next_ask(at(second));
    hub.take(&ask, answer, at(second)).expect("data");
    ask
}

fn numbers(hub: &Hub) -> Vec<(String, u32)> {
    let ids = hub.data.prs.iter().map(|pr| pr.id.clone());
    let mut numbers: Vec<_> = ids.map(|id| (id.repo, id.number)).collect();
    numbers.sort();
    numbers
}

fn is_there(repo: &str, number: u32) -> (String, u32) {
    (repo.into(), number)
}

#[test]
fn a_missing_repo_keeps_its_old_prs() {
    let (a, b) = ("shop/pay", "shop/web");
    for with_entry in [true, false] {
        let mut hub = Hub::of_saved(data(&[a, b], 1));
        let mut new = data(&[a], 2);
        if with_entry {
            new.repos.push(repo(b));
        }
        let missing = vec![GitHubPart::Prs(b.into()), GitHubPart::Runs(b.into())];

        sync(&mut hub, fetched(new, missing), 5);

        assert!(
            numbers(&hub).contains(&is_there(b, 1)),
            "{:?}",
            numbers(&hub)
        );
        assert!(numbers(&hub).contains(&is_there(a, 2)));
        assert_eq!(hub.data.repos.len(), 2);
        let runs: Vec<_> = hub
            .data
            .runs
            .iter()
            .map(|run| (run.repo.as_str(), run.id))
            .collect();
        assert_eq!(runs, [(a, 20), (b, 11)]);
        // It may still be open, so nobody has to look for it.
        let changed = hub.next_ask(at(0)).changed;
        assert!(changed.iter().all(|id| id.repo == a), "{changed:?}");
    }
}

#[test]
fn what_was_read_of_a_missing_part_counts() {
    let a = "shop/pay";
    let mut hub = Hub::of_saved(data(&[a], 1));
    let mut new = data(&[a], 1);
    new.prs[0].title = "New title".into();
    new.prs.push(Pr {
        id: PrId {
            repo: a.into(),
            number: 2,
        },
        ..pr(2)
    });

    sync(&mut hub, fetched(new, vec![GitHubPart::Prs(a.into())]), 5);

    assert_eq!(numbers(&hub), [is_there(a, 1), is_there(a, 2)]);
    assert_eq!(hub.data.prs[0].title, "New title");
}

#[test]
fn a_repo_that_is_no_longer_watched_goes() {
    let mut hub = Hub::of_saved(data(&["shop/pay", "shop/web"], 1));

    sync(&mut hub, fetched(data(&["shop/pay"], 1), Vec::new()), 5);

    assert_eq!(numbers(&hub), [is_there("shop/pay", 1)]);
    assert_eq!((hub.data.repos.len(), hub.data.runs.len()), (1, 1));
}

#[test]
fn a_pull_request_that_left_the_open_list_is_read_once_more() {
    let repo = repo_id();
    let mut hub = Hub::of_saved(data(&[&repo], 1));
    let without = || GitHubData {
        prs: Vec::new(),
        ..data(&[&repo], 1)
    };

    let ask = sync(&mut hub, fetched(without(), Vec::new()), 5);
    assert_eq!(ask.changed, []);
    assert_eq!(numbers(&hub), [is_there(&repo, 1)], "nobody knows yet");

    let merged = GitHubData {
        prs: vec![Pr {
            state: PrState::Merged(at(6)),
            ..pr(1)
        }],
        ..without()
    };
    let ask = sync(&mut hub, fetched(merged, Vec::new()), 7);
    assert_eq!(ask.changed, [pr_id(1)]);

    let ask = sync(&mut hub, fetched(without(), Vec::new()), 13 * DAY);
    assert_eq!(ask.changed, [], "it was read");
    assert!(hub.data.prs[0].is_merged());

    sync(&mut hub, fetched(without(), Vec::new()), 14 * DAY + 6);
    assert_eq!(numbers(&hub), []);
}

#[test]
fn a_pull_request_that_cannot_be_found_goes() {
    let repo = repo_id();
    let mut hub = Hub::of_saved(data(&[&repo], 1));

    sync(&mut hub, fetched(without_prs(&repo), Vec::new()), 5);
    // The question for it got no answer, so it may still be there.
    sync(&mut hub, fetched(without_prs(&repo), Vec::new()), 6);
    assert_eq!(numbers(&hub), [is_there(&repo, 1)]);

    let gone = GitHubFetched {
        gone: vec![GitHubItem::Pr(pr_id(1))],
        ..fetched(without_prs(&repo), Vec::new())
    };
    let ask = sync(&mut hub, gone, 7);
    assert_eq!(ask.changed, [pr_id(1)], "asked again");
    assert_eq!(numbers(&hub), []);
    assert_eq!(hub.next_ask(at(0)).changed, []);
}

/// The lists take turns, so one answer seldom has both.
#[test]
fn a_repo_is_as_old_as_its_oldest_part() {
    let id = "shop/pay";
    let mut hub = Hub::default();
    let mut take = |second, missing: &[fn(String) -> GitHubPart]| {
        let read = Repo {
            synced_at: Some(at(second)),
            ..repo(id)
        };
        let data = GitHubData {
            repos: vec![read],
            ..data(&[id], 1)
        };
        let missing = missing.iter().map(|part| part(id.into())).collect();
        sync(&mut hub, fetched(data, missing), second);
        hub.data.repos[0].synced_at
    };

    assert_eq!(take(1, &[GitHubPart::Runs]), None, "nobody read its runs");
    assert_eq!(take(2, &[GitHubPart::Prs]), Some(at(1)));
    assert_eq!(take(3, &[GitHubPart::Prs]), Some(at(1)));
    assert_eq!(take(4, &[GitHubPart::Runs]), Some(at(3)));
    assert_eq!(take(5, &[GitHubPart::Runs, GitHubPart::Prs]), Some(at(3)));
    assert_eq!(take(6, &[]), Some(at(6)));
}

#[test]
fn another_login_does_not_make_the_old_data_new() {
    let id = "shop/pay";
    let mut hub = Hub::default();
    let of = |me: Person, second| GitHubData {
        me: Some(me),
        repos: vec![Repo {
            synced_at: Some(at(second)),
            ..repo(id)
        }],
        ..data(&[id], 1)
    };
    sync(&mut hub, fetched(of(alex(), 1), Vec::new()), 1);

    let missing = vec![GitHubPart::Runs(id.into())];
    sync(&mut hub, fetched(of(lena(), 2), missing), 2);

    assert_eq!(hub.data.repos[0].synced_at, None);

    // The same after a logout, although the same person comes back.
    sync(&mut hub, fetched(of(lena(), 3), Vec::new()), 3);
    hub.empty();
    let missing = vec![GitHubPart::Runs(id.into())];
    sync(&mut hub, fetched(of(lena(), 4), missing), 4);

    assert_eq!(hub.data.repos[0].synced_at, None);
}

fn without_prs(repo: &str) -> GitHubData {
    GitHubData {
        prs: Vec::new(),
        ..data(&[repo], 1)
    }
}

#[test]
fn runs_that_a_cut_list_lacks_stay() {
    let repo = repo_id();
    let runs = |seconds: &[i64]| {
        let run = |second: &i64| Run {
            at: at(*second),
            ..run(u64::try_from(*second).expect("positive"), RunState::Passed)
        };
        GitHubData {
            runs: seconds.iter().map(run).collect(),
            ..data(&[&repo], 1)
        }
    };
    let ids = |hub: &Hub| hub.data.runs.iter().map(|run| run.id).collect::<Vec<_>>();
    let cut = |data| GitHubFetched {
        cut: vec![GitHubPart::Runs(repo.clone())],
        ..fetched(data, Vec::new())
    };
    let mut hub = Hub::of_saved(runs(&[10, 20, 30]));

    sync(&mut hub, cut(runs(&[20, 40])), 50);
    assert_eq!(ids(&hub), [20, 40, 10, 30], "only a whole list has all");

    sync(&mut hub, cut(runs(&[20, 40])), 14 * DAY + 30);
    assert_eq!(ids(&hub), [20, 40], "too old by now");
    sync(&mut hub, fetched(runs(&[40]), Vec::new()), 50);
    assert_eq!(ids(&hub), [40]);
}

#[test]
fn a_closed_pull_request_stays_for_two_weeks() {
    let repo = repo_id();
    for state in [PrState::Merged(at(5)), PrState::Closed(at(5))] {
        let closed = GitHubData {
            prs: vec![Pr { state, ..pr(1) }],
            ..data(&[&repo], 1)
        };
        let mut hub = Hub::of_saved(closed);
        let answer = || fetched(without_prs(&repo), Vec::new());

        sync(&mut hub, answer(), 14 * DAY + 4);
        assert_eq!(numbers(&hub).len(), 1, "{state:?}");
        sync(&mut hub, answer(), 14 * DAY + 5);
        assert_eq!(numbers(&hub), [], "{state:?}");
    }
}

/// Its age is that of the part that could not be read.
#[test]
fn a_repo_that_could_not_be_read_keeps_what_was_known() {
    let id = "shop/pay";
    let with = |repo: Repo| GitHubData {
        repos: vec![repo],
        ..data(&[id], 1)
    };
    let known = Repo {
        synced_at: Some(at(1)),
        ..repo(id)
    };
    let unread = Repo {
        default_branch: None,
        right: RepoRight::Unknown,
        synced_at: Some(at(9)),
        ..repo(id)
    };
    for part in [GitHubPart::Prs(id.into()), GitHubPart::Runs(id.into())] {
        let mut hub = Hub::of_saved(with(known.clone()));
        sync(&mut hub, fetched(with(unread.clone()), vec![part]), 9);
        assert_eq!(hub.data.repos, std::slice::from_ref(&known));
    }

    let mut hub = Hub::of_saved(with(known));
    let read = Repo {
        right: RepoRight::Read,
        ..unread
    };
    sync(&mut hub, fetched(with(read.clone()), Vec::new()), 9);
    assert_eq!(hub.data.repos, [read]);
}

/// Such as with a login that may not read the runs.
#[test]
fn whoever_never_reads_the_runs_still_knows_the_pull_requests() {
    let id = "shop/pay";
    let of = |knows_prs| GitHubData {
        repos: vec![Repo {
            knows_prs,
            ..repo(id)
        }],
        ..data(&[id], 1)
    };
    let mut hub = Hub::default();
    let runs = || GitHubPart::Runs(id.into());
    sync(&mut hub, fetched(of(true), vec![runs()]), 1);
    assert!(hub.data.repos[0].knows_prs);

    let missing = vec![GitHubPart::Prs(id.into()), runs()];
    sync(&mut hub, fetched(of(false), missing), 2);

    assert!(hub.data.repos[0].knows_prs, "it still does");
    assert_eq!(hub.data.repos[0].synced_at, None);
}

#[test]
fn nothing_new_only_counts_after_an_answer_that_was_taken() {
    let mut hub = Hub::default();
    let nothing = || GitHubFetched {
        data: None,
        missing: Vec::new(),
        cut: Vec::new(),
        gone: Vec::new(),
        problems: vec!["Slow today.".into()],
    };
    let ask = hub.next_ask(at(0));
    assert!(ask.whole);
    assert!(hub.take(&ask, nothing(), at(1)).is_err());

    let ask = sync(&mut hub, fetched(data(&["shop/pay"], 1), Vec::new()), 2);
    assert!(ask.whole);
    let ask = hub.next_ask(at(0));
    assert!(!ask.whole);
    let problems = hub.take(&ask, nothing(), at(3)).expect("fine");
    assert_eq!(problems, ["Slow today."]);
    assert_eq!(hub.data.prs.len(), 1);

    // The answer to this one never comes.
    hub.next_ask(at(0));
    assert!(hub.next_ask(at(0)).whole);
}

#[test]
fn my_name_stays_when_an_answer_lacks_it() {
    let mut hub = Hub::of_saved(data(&["shop/pay"], 1));
    let nameless = GitHubData {
        me: None,
        ..data(&["shop/pay"], 1)
    };
    sync(&mut hub, fetched(nameless, Vec::new()), 5);
    assert_eq!(hub.data.me, Some(alex()));
}

#[test]
fn another_login_starts_with_nothing() {
    let (mine, both) = (["shop/pay"], ["shop/pay", "shop/web"]);
    let mut hub = Hub::of_saved(data(&both, 1));
    assert_eq!(hub.me_now, None, "a saved name may be old");
    let other = GitHubData {
        me: Some(lena()),
        prs: Vec::new(),
        ..data(&mine, 1)
    };
    let missing = vec![GitHubPart::Prs(mine[0].into())];

    sync(&mut hub, fetched(other, missing), 5);

    assert_eq!(hub.data.me, Some(lena()));
    assert_eq!(numbers(&hub), []);
    assert_eq!(hub.me_now, Some(lena().id));
    hub.login_changed();
    assert_eq!(hub.me_now, None);
    assert!(hub.next_ask(at(0)).whole);
}

#[test]
fn the_newest_item_on_a_screen_is_asked_for() {
    let (first, second) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let on_screen = |hub: &mut Hub| hub.next_ask(at(0)).on_screen;
    let mut hub = Hub::default();
    hub.show(first, Some(ItemRef::Run(1)));
    hub.show(second, Some(ItemRef::Run(2)));
    assert_eq!(on_screen(&mut hub), Some(ItemRef::Run(2)));

    hub.show(first, Some(ItemRef::Run(3)));
    assert_eq!(on_screen(&mut hub), Some(ItemRef::Run(3)));
    hub.show(first, None);
    assert_eq!(on_screen(&mut hub), Some(ItemRef::Run(2)));
    hub.forget_client(second);
    assert_eq!(on_screen(&mut hub), None);
    assert!(hub.next_ask(at(0)).watched, "the first one is still there");
    hub.forget_client(first);
    assert!(!hub.next_ask(at(0)).watched);
}

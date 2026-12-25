//! What the engine keeps of GitHub, and what it does if nothing is new.

use jiff::{SignedDuration, Timestamp};

use super::hanging_disk::hang;
use super::noted::run_sql;
use super::*;
use crate::domain::{Answered, Consent, Deed, Pr, PrId, RemarkHead, RemarkId, RemarkKind, Repo};
use crate::ports::{GitHubAsk, GitHubData, GitHubFetched};

pub(super) async fn of_demo(t: &Setup) -> GitHubData {
    let github = t.fake.ports().github;
    let fetched = github.fetch(&GitHubAsk::default()).await;
    fetched.expect("GitHub").data.expect("data")
}

pub(super) fn tell(t: &Setup, data: GitHubData) {
    t.fake.tell_github(GitHubFetched {
        data: Some(data),
        missing: Vec::new(),
        cut: Vec::new(),
        gone: Vec::new(),
        problems: Vec::new(),
    });
}

const NOT_SAVED: &str = "Your answer counts for now, but it isn't saved yet. If the engine stops \
    before that, it is lost.";

/// What the next engine shows before its first sync.
pub(super) async fn after_restart(t: &Setup) -> Arc<Snapshot> {
    t.engine.saved().await;
    let engine = Engine::new(t.fake.ports(), open_store(&t.dir), true);
    engine.subscribe().borrow().clone()
}

#[tokio::test(start_paused = true)]
async fn all_of_github_is_there_after_a_restart() {
    let t = synced_engine().await;
    let now = t.now();

    let saved = after_restart(&t).await;

    assert!(now.github_me.is_some() && !now.repos.is_empty());
    assert_eq!(saved.github_me, now.github_me);
    assert_eq!(saved.repos, now.repos);
    assert_eq!(saved.prs, now.prs);
    assert_eq!(saved.runs, now.runs);
}

/// The user may have taken it out of the settings since then.
#[tokio::test(start_paused = true)]
async fn old_data_never_says_that_a_yes_is_enough() {
    let t = synced_engine().await;
    let mut data = of_demo(&t).await;
    data.repos[0].quick_environments = vec!["staging".into()];
    tell(&t, data);
    t.engine.sync().await;
    assert_eq!(t.now().repos[0].quick_environments, ["staging"]);

    let saved = after_restart(&t).await;

    assert!(saved.repos[0].quick_environments.is_empty());
}

#[tokio::test(start_paused = true)]
async fn news_of_github_are_saved_too() {
    let t = synced_engine().await;
    let mut data = of_demo(&t).await;
    data.prs[0].title = "New title".into();
    tell(&t, data);

    t.engine.sync().await;

    assert_eq!(t.now().prs[0].title, "New title");
    assert_eq!(after_restart(&t).await.prs[0].title, "New title");
}

/// They change with every answer of GitHub.
#[tokio::test(start_paused = true)]
async fn ages_of_repos_alone_make_no_snapshot_and_save_nothing() {
    let t = synced_engine().await;
    let before = t.now();
    let mut ages = t.engine.subscribe_ages();
    ages.mark_unchanged();
    let later = Timestamp::now() + SignedDuration::from_hours(1);
    let data = of_demo(&t).await;
    let repos = data.repos.iter().map(|repo| Repo {
        synced_at: Some(later),
        ..repo.clone()
    });
    let repos = repos.collect();
    tell(&t, GitHubData { repos, ..data });

    t.engine.sync().await;

    assert_eq!(t.now().revision, before.revision);
    assert_eq!(t.now().repos[0].synced_at, Some(later));
    assert!(ages.has_changed().expect("open"));
    assert_eq!(ages.borrow().repos[0].1, Some(later));
    assert_eq!(after_restart(&t).await.repos, before.repos);
}

/// Open remarks of an AI, one in each pull request.
fn with_open_remarks(data: GitHubData) -> GitHubData {
    let prs = data.prs.into_iter().zip(1_u32..).map(|(pr, number)| {
        let remark = RemarkHead {
            id: RemarkId(format!("AI_{number}")),
            author: pr.author.clone(),
            from_ai: true,
            kind: RemarkKind::Thread,
            at: pr.updated,
            place: None,
            open: true,
            edited: None,
            thread: None,
        };
        Pr {
            remarks: Some(vec![remark]),
            ..pr
        }
    });
    GitHubData {
        prs: prs.collect(),
        ..data
    }
}

fn open_remarks(s: &Snapshot) -> Vec<(PrId, RemarkId)> {
    let of_pr = |pr: &Pr| {
        let open = pr.remarks.iter().flatten().filter(|remark| remark.open);
        let ids = open.map(|remark| (pr.id.clone(), remark.id.clone()));
        ids.collect::<Vec<_>>()
    };
    s.prs.iter().flat_map(of_pr).collect()
}

fn answering(
    t: &Setup,
    me: &str,
    (pr, remark): (PrId, RemarkId),
) -> impl Future<Output = ActionOutcome> + use<> {
    let answer = Answered::Rejected("We need it.".into());
    saying(
        t,
        me,
        Deed::Answer {
            pr,
            remark,
            answer,
            edited: None,
        },
    )
}

fn saying(t: &Setup, me: &str, deed: Deed) -> impl Future<Output = ActionOutcome> + use<> {
    let (engine, me) = (t.engine.clone(), me.to_string());
    async move {
        let (client, yes) = (Uuid::nil(), Consent::Yes);
        engine
            .do_deed(client, 1, Some(&me), deed.into(), &yes)
            .await
    }
}

/// An engine with these open remarks, and the ID of the user.
async fn with_remarks() -> (Setup, String, Vec<(PrId, RemarkId)>) {
    let t = synced_engine().await;
    tell(&t, with_open_remarks(of_demo(&t).await));
    t.engine.sync().await;
    t.engine.saved().await;
    let me = t.now().github_me.clone().expect("a login").id;
    let open = open_remarks(&t.now());
    (t, me, open)
}

/// Nobody may believe that something is settled which is lost.
#[tokio::test(start_paused = true)]
async fn an_answer_during_the_stop_is_refused() {
    let (t, me, open) = with_remarks().await;
    t.engine.give_up_running();

    let outcome = answering(&t, &me, open[0].clone()).await;

    assert_eq!(outcome, failed("The engine is stopping."));
    assert_eq!(open_remarks(&t.now()), open);
}

#[tokio::test(start_paused = true)]
async fn an_answer_is_done_once_it_is_on_the_disk() {
    let (t, me, open) = with_remarks().await;
    let release = hang(&t).await;
    let task = tokio::spawn(answering(&t, &me, open[0].clone()));
    for _ in 0..100 {
        tokio::task::yield_now().await;
    }
    assert!(!task.is_finished(), "it is not saved yet");
    assert_eq!(open_remarks(&t.now()), open[1..], "but shown");

    drop(release);

    assert_eq!(task.await.expect("answer"), Done(String::new()));
    let store = open_store(&t.dir);
    assert_eq!(store.answers().expect("read").items.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_is_not_saved_is_not_done() {
    let (t, me, open) = with_remarks().await;
    let release = hang(&t).await;
    let task = tokio::spawn(answering(&t, &me, open[0].clone()));
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(16)).await;
    for _ in 0..100 {
        tokio::task::yield_now().await;
    }
    assert!(task.is_finished(), "nobody waits forever");
    assert_eq!(task.await.expect("answer"), failed(NOT_SAVED));
    drop(release);
    t.engine.saved().await;

    run_sql(&t, "ALTER TABLE remark_answers RENAME TO away");
    let outcome = answering(&t, &me, open[1].clone()).await;
    assert_eq!(outcome, failed(NOT_SAVED));
    // The next one takes it along.
    run_sql(&t, "ALTER TABLE away RENAME TO remark_answers");
    let outcome = answering(&t, &me, open[2].clone()).await;
    assert_eq!(outcome, Done(String::new()));
    assert_eq!(open_remarks(&*after_restart(&t).await), open[3..]);
}

#[tokio::test(start_paused = true)]
async fn an_answer_can_be_taken_back() {
    let (t, me, open) = with_remarks().await;
    let (pr, remark) = open[0].clone();
    let forget = Deed::ForgetAnswer { pr, remark };
    answering(&t, &me, open[0].clone()).await;
    assert_eq!(open_remarks(&t.now()), open[1..]);

    let outcome = saying(&t, &me, forget.clone()).await;

    assert_eq!(outcome, Done(String::new()));
    assert_eq!(open_remarks(&t.now()), open);
    assert_eq!(open_remarks(&*after_restart(&t).await), open);

    // The order counts, also if the disk gets both at once.
    let release = hang(&t).await;
    let first = tokio::spawn(answering(&t, &me, open[0].clone()));
    tokio::task::yield_now().await;
    let second = tokio::spawn(saying(&t, &me, forget));
    tokio::task::yield_now().await;
    drop(release);
    for task in [first, second] {
        assert_eq!(task.await.expect("answer"), Done(String::new()));
    }
    assert_eq!(open_remarks(&*after_restart(&t).await), open);
}

#[tokio::test(start_paused = true)]
async fn a_rejected_remark_needs_a_reason() {
    let (t, me, open) = with_remarks().await;
    let (pr, remark) = open[0].clone();
    let answer = Answered::Rejected(" \n".into());

    let outcome = saying(
        &t,
        &me,
        Deed::Answer {
            pr,
            remark,
            answer,
            edited: None,
        },
    )
    .await;

    let why = "Nothing was changed. Say why you reject this, or nobody can tell later.";
    assert_eq!(outcome, failed(why));
    assert_eq!(open_remarks(&t.now()), open);
}

#[tokio::test(start_paused = true)]
async fn an_answer_is_saved_only_once() {
    let (t, me, open) = with_remarks().await;
    answering(&t, &me, open[0].clone()).await;
    t.engine.saved().await;
    run_sql(&t, "DELETE FROM remark_answers");

    answering(&t, &me, open[1].clone()).await;
    t.engine.saved().await;

    let saved = open_store(&t.dir).answers().expect("read").items;
    let saved: Vec<_> = saved.into_iter().map(|x| (x.pr, x.remark)).collect();
    assert_eq!(saved, open[1..2], "the first one was not written again");
}

#[tokio::test(start_paused = true)]
async fn every_answer_to_a_remark_is_there_after_a_restart() {
    let t = synced_engine().await;
    tell(&t, with_open_remarks(of_demo(&t).await));
    t.engine.sync().await;
    let open = open_remarks(&t.now());
    assert_eq!(open.len(), 5);
    let me = t.now().github_me.clone().expect("a login").id;

    let tasks: Vec<_> = open
        .into_iter()
        .map(|open| tokio::spawn(answering(&t, &me, open)))
        .collect();
    for task in tasks {
        assert_eq!(task.await.expect("answer"), Done(String::new()));
    }

    assert_eq!(open_remarks(&t.now()), []);
    assert_eq!(open_remarks(&*after_restart(&t).await), []);
    t.engine.sync().await;
    assert_eq!(open_remarks(&t.now()), [], "GitHub still says open");
}

//! What stays open or settled after a thread was resolved or opened again.

use super::*;
use crate::domain::fixtures::lena;
use crate::domain::{
    Answered, Flaw, RemarkHead, RemarkId, RemarkKind, Repeat, SeenRemark, ThreadHead, ThreadId,
};
use crate::ports::GitHubPart;

pub(super) fn id(name: &str) -> RemarkId {
    RemarkId(name.into())
}

fn seen_remark(name: &str) -> SeenRemark {
    SeenRemark {
        id: id(name),
        edited: None,
    }
}

fn thread() -> ThreadId {
    ThreadId("PRRT_1".into())
}

pub(super) fn turn(pr: &PrId, resolved: bool, seen: &[&str]) -> Deed {
    Deed::Resolve {
        pr: pr.clone(),
        thread: thread(),
        resolved,
        seen: seen.iter().map(|name| seen_remark(name)).collect(),
    }
}

impl World {
    pub(super) async fn tell_talk(&self, is_resolved: bool, names: &[&str]) {
        self.tell_of_talk(is_resolved, names).await;
        self.t.engine.sync().await;
        self.t.engine.saved().await;
    }

    /// GitHub has these remarks of an AI now, all in one thread. Nobody has read them yet.
    pub(super) async fn tell_of_talk(&self, is_resolved: bool, names: &[&str]) {
        self.tell_with_repeats(is_resolved, names, &[]).await;
    }

    async fn tell_with_repeats(&self, is_resolved: bool, names: &[&str], repeats: &[Repeat]) {
        let pr = self.pr().id;
        let head = |name: &&str| RemarkHead {
            id: id(name),
            author: lena(),
            from_ai: true,
            kind: RemarkKind::Thread,
            at: Timestamp::now(),
            place: None,
            open: !is_resolved,
            edited: None,
            thread: Some(ThreadHead {
                id: thread(),
                is_resolved,
            }),
        };
        let heads: Vec<_> = names.iter().map(head).collect();
        self.tell(|data| {
            for pr in data.prs.iter_mut().filter(|known| known.id == pr) {
                let open = heads.iter().filter(|head| head.open);
                let open: Vec<_> = open.map(|head| head.id.clone()).collect();
                pr.clean = crate::domain::Cleanliness::Clean(pr.head.clone());
                pr.clean = pr.clean.with_open(&pr.head, &open);
                pr.remarks = Some(heads.clone());
                pr.repeats = repeats.to_vec();
            }
        })
        .await;
    }

    /// The remarks that keep the pull request from being clean.
    pub(super) fn open(&self) -> Vec<RemarkId> {
        let flaws = self.pr().clean.flaws().to_vec().into_iter();
        let open = flaws.map(|flaw| match flaw {
            Flaw::OpenAiRemark(id) => id,
            other => panic!("{other:?}"),
        });
        open.collect()
    }

    pub(super) async fn reject(&self, name: &str) {
        let deed = Deed::Answer {
            pr: self.pr().id,
            remark: id(name),
            answer: Answered::Rejected("No, thanks.".into()),
            edited: None,
        };
        assert_eq!(self.say(9, &deed, &YES).await, Done(String::new()));
    }
}

#[tokio::test(start_paused = true)]
async fn what_an_ai_writes_in_a_resolved_thread_is_open_after_a_restart_too() {
    let w = World::new().await;
    w.tell_talk(true, &["1"]).await;
    assert_eq!(w.open(), []);

    w.tell_talk(true, &["1", "2"]).await;
    assert_eq!(w.open(), [id("2")]);
    let w = w.after_a_crash().await;
    assert_eq!(w.open(), [id("2")]);

    // A "thanks" needs no more than a reason.
    w.reject("2").await;
    assert_eq!(w.open(), []);
    let w = w.after_a_crash().await;
    assert_eq!(w.open(), []);
}

/// The next reading can already have more than the user saw.
#[tokio::test(start_paused = true)]
async fn whoever_resolves_a_thread_settles_only_what_they_saw() {
    for answer in [Ok(Made::Done), Err(lost())] {
        let w = World::new().await;
        w.tell_talk(false, &["1"]).await;
        w.hands.answer(answer);
        w.hands.find(Ok(Found::Made(Made::Done)));

        let outcome = w.agree(1, &turn(&w.pr().id, true, &["1"])).await;

        assert!(matches!(outcome, ActionOutcome::Made { .. }), "{outcome:?}");
        w.t.engine.saved().await;
        let w = w.after_a_crash().await;
        w.tell_talk(true, &["1", "2"]).await;
        assert_eq!(w.open(), [id("2")]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_thread_that_the_user_opens_again_is_open_whatever_they_said() {
    let w = World::new().await;
    w.tell_talk(false, &["1", "2"]).await;
    w.reject("1").await;
    w.reject("2").await;
    w.tell_talk(true, &["1", "2"]).await;
    assert_eq!(w.open(), []);

    w.agree(1, &turn(&w.pr().id, false, &["1", "2"])).await;
    w.tell_talk(false, &["1", "2"]).await;

    assert_eq!(w.open(), [id("1"), id("2")]);
    let w = w.after_a_crash().await;
    assert_eq!(w.open(), [id("1"), id("2")]);
}

impl World {
    /// GitHub has the remarks 1 and 2 of an AI, and the second says the same once more.
    async fn tell_repeat(&self, is_resolved: bool) {
        let repeat = Repeat {
            remark: seen_remark("2"),
            of: vec![seen_remark("1")],
        };
        self.tell_with_repeats(is_resolved, &["1", "2"], &[repeat])
            .await;
        self.t.engine.sync().await;
        self.t.engine.saved().await;
    }
}

/// The user sees one answer, wherever it was given.
#[tokio::test(start_paused = true)]
async fn the_answer_to_a_repeated_remark_can_be_taken_back() {
    let w = World::new().await;
    w.tell_talk(false, &["1"]).await;
    w.reject("1").await;
    w.tell_repeat(false).await;
    assert_eq!(w.open(), []);
    let w = w.after_a_crash().await;
    assert_eq!(w.open(), [], "it is still known after a restart");

    let forget = Deed::ForgetAnswer {
        pr: w.pr().id,
        remark: id("2"),
    };
    assert_eq!(w.say(1, &forget, &YES).await, Done(String::new()));

    assert_eq!(w.open(), [id("1"), id("2")]);
    w.t.engine.saved().await;
    let w = w.after_a_crash().await;
    assert_eq!(w.open(), [id("1"), id("2")]);
}

#[tokio::test(start_paused = true)]
async fn a_repeated_remark_is_open_once_its_thread_is_opened_again() {
    let w = World::new().await;
    w.tell_talk(false, &["1"]).await;
    w.reject("1").await;
    w.tell_repeat(true).await;

    w.agree(1, &turn(&w.pr().id, false, &["2"])).await;
    w.tell_repeat(false).await;

    assert_eq!(w.open(), [id("1"), id("2")]);
}

/// The engine crashed on the way, and finds out later that GitHub did it.
#[tokio::test(start_paused = true)]
async fn a_thread_that_was_opened_before_a_crash_is_open_too() {
    let w = World::new().await;
    w.tell_talk(false, &["1"]).await;
    w.reject("1").await;
    w.tell_talk(true, &["1"]).await;
    w.hands.take_seconds(10);
    let deed = turn(&w.pr().id, false, &["1"]);
    let _running = w.begin(1, &deed).await;
    let w = w.after_a_crash().await;
    w.hands.find(Ok(Found::Made(Made::Done)));

    w.say(1, &deed, &Consent::None).await;
    w.tell_talk(false, &["1"]).await;

    assert_eq!(w.open(), [id("1")]);
}

impl World {
    /// GitHub does it, but can't be reached any more to say so.
    async fn turn_in_doubt(&self, resolved: bool, seen: &[&str]) {
        self.hands.answer(Err(lost()));
        for _ in 0..3 {
            self.hands.find(Ok(Found::Unclear));
        }
        self.agree(1, &turn(&self.pr().id, resolved, seen)).await;
        self.t.engine.saved().await;
        assert_eq!(self.doubts(), 1);
    }

    fn doubts(&self) -> usize {
        self.t.now().doubts.len()
    }
}

/// The next reading that has the thread resolved is the first one with the new remark.
#[tokio::test(start_paused = true)]
async fn whoever_resolves_a_thread_in_doubt_settles_only_what_they_saw() {
    for crashes in [false, true] {
        let w = World::new().await;
        w.tell_talk(false, &["1"]).await;
        w.turn_in_doubt(true, &["1"]).await;
        let w = if crashes { w.after_a_crash().await } else { w };

        w.tell_talk(true, &["1", "2"]).await;

        assert_eq!(w.open(), [id("2")], "{crashes}");
        assert_eq!(w.doubts(), 0);
        let w = w.after_a_crash().await;
        assert_eq!(w.open(), [id("2")], "{crashes}");
    }
}

/// Only once, or the user could never reject it again.
#[tokio::test(start_paused = true)]
async fn a_thread_that_was_opened_in_doubt_is_open_once_github_shows_it() {
    for crashes in [false, true] {
        let w = World::new().await;
        w.tell_talk(false, &["1"]).await;
        w.reject("1").await;
        w.tell_talk(true, &["1"]).await;
        w.turn_in_doubt(false, &["1"]).await;
        let w = if crashes { w.after_a_crash().await } else { w };

        w.tell_talk(false, &["1"]).await;
        assert_eq!(w.open(), [id("1")], "{crashes}");
        assert_eq!(w.doubts(), 0);

        w.reject("1").await;
        w.tell_talk(false, &["1", "2"]).await;
        assert_eq!(w.open(), [id("2")], "{crashes}");
    }
}

/// It can still be on its way there.
#[tokio::test(start_paused = true)]
async fn a_thread_that_github_shows_unchanged_stays_in_doubt() {
    let w = World::new().await;
    w.tell_talk(false, &["1"]).await;
    w.turn_in_doubt(true, &["1"]).await;

    w.tell_talk(false, &["1", "2"]).await;

    assert_eq!(w.doubts(), 1);
    assert_eq!(w.open(), [id("1"), id("2")]);
}

/// GitHub showed it while the deed was still on its way. What is known then can be older
/// than the deed, so only an answer about this pull request counts.
#[tokio::test(start_paused = true)]
async fn a_doubt_is_settled_by_an_answer_about_its_pull_request_only() {
    let w = World::new().await;
    w.tell_talk(false, &["1"]).await;
    w.hands.take_seconds(10);
    w.hands.answer(Err(lost()));
    for _ in 0..3 {
        w.hands.find(Ok(Found::Unclear));
    }
    let resolving = w.begin(1, &turn(&w.pr().id, true, &["1"])).await;
    w.tell_talk(true, &["1", "2"]).await;
    let lacking = GitHubFetched {
        data: None,
        missing: vec![GitHubPart::Prs(w.pr().id.repo)],
        cut: Vec::new(),
        gone: Vec::new(),
        problems: Vec::new(),
    };
    w.t.fake.tell_github(lacking.clone());
    resolving.await.expect("no panic");
    w.t.engine.sync().await;
    assert_eq!(w.doubts(), 1);

    // Without news, all is as it was.
    w.t.fake.tell_github(GitHubFetched {
        missing: Vec::new(),
        ..lacking
    });
    w.t.engine.sync().await;
    assert_eq!(w.doubts(), 0);
    assert_eq!(w.open(), [id("2")]);
}

/// They looked at GitHub themselves.
#[tokio::test(start_paused = true)]
async fn what_the_user_saw_on_github_counts_like_an_answer() {
    let w = World::new().await;
    w.tell_talk(false, &["1"]).await;
    w.reject("1").await;
    w.tell_talk(true, &["1"]).await;
    w.turn_in_doubt(false, &["1"]).await;

    let doubt = w.t.now().doubts[0].clone();
    w.t.engine.settle(&doubt.id, doubt.at, true).await;
    w.tell_talk(false, &["1"]).await;

    assert_eq!(w.open(), [id("1")]);
}

/// Then the older one says nothing about what the user has seen.
#[tokio::test(start_paused = true)]
async fn a_later_try_that_worked_ends_the_doubt_about_an_older_one() {
    let w = World::new().await;
    w.tell_talk(false, &["1"]).await;
    w.turn_in_doubt(true, &["1"]).await;
    w.tell_talk(false, &["1", "2"]).await;

    w.agree(2, &turn(&w.pr().id, true, &["1", "2"])).await;

    assert_eq!(w.doubts(), 0);
    let lines = w.t.now().log.len();
    w.tell_talk(true, &["1", "2"]).await;
    assert_eq!(w.open(), []);
    assert_eq!(w.t.now().log.len(), lines);
}

/// The tab shows the thread as open before the next reading does.
#[tokio::test(start_paused = true)]
async fn a_reason_from_after_the_click_stays() {
    for is_settled_by_hand in [false, true] {
        let w = World::new().await;
        w.tell_talk(false, &["1", "2"]).await;
        w.reject("1").await;
        w.reject("2").await;
        w.tell_talk(true, &["1", "2"]).await;
        w.turn_in_doubt(false, &["1", "2"]).await;

        w.reject("1").await;
        if is_settled_by_hand {
            let doubt = w.t.now().doubts[0].clone();
            w.t.engine.settle(&doubt.id, doubt.at, true).await;
        }
        w.tell_talk(false, &["1", "2"]).await;

        assert_eq!(w.open(), [id("2")]);
        let w = w.after_a_crash().await;
        assert_eq!(w.open(), [id("2")]);
    }
}

/// Nobody knows any more what came first, so too much is open rather than too little.
#[tokio::test(start_paused = true)]
async fn after_the_clock_was_set_back_an_opened_thread_is_open() {
    let w = World::new().await;
    w.tell_talk(false, &["1"]).await;
    w.reject("1").await;
    w.tell_talk(true, &["1"]).await;
    let later = Timestamp::now() + SignedDuration::from_hours(1);
    let sql = format!("UPDATE remark_answers SET json = json_set(json, '$.at', '{later}')");
    run_sql(&w.t, &sql);
    let w = w.after_a_crash().await;

    w.agree(1, &turn(&w.pr().id, false, &["1"])).await;
    w.tell_talk(false, &["1"]).await;

    assert_eq!(w.open(), [id("1")]);
}

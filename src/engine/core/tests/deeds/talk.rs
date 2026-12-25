//! What stays open or settled after a thread was resolved or opened again.

use super::*;
use crate::domain::fixtures::lena;
use crate::domain::{Answered, Flaw, RemarkHead, RemarkId, RemarkKind, ThreadHead, ThreadId};

fn id(name: &str) -> RemarkId {
    RemarkId(name.into())
}

fn thread() -> ThreadId {
    ThreadId("PRRT_1".into())
}

fn turn(pr: &PrId, resolved: bool, seen: &[&str]) -> Deed {
    Deed::Resolve {
        pr: pr.clone(),
        thread: thread(),
        resolved,
        seen: seen.iter().map(|name| id(name)).collect(),
    }
}

impl World {
    /// GitHub has these remarks of an AI now, all in one thread.
    async fn tell_talk(&self, is_resolved: bool, names: &[&str]) {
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
            }
        })
        .await;
        self.t.engine.sync().await;
        self.t.engine.saved().await;
    }

    /// The remarks that keep the pull request from being clean.
    fn open(&self) -> Vec<RemarkId> {
        let flaws = self.pr().clean.flaws().to_vec().into_iter();
        let open = flaws.map(|flaw| match flaw {
            Flaw::OpenAiRemark(id) => id,
            other => panic!("{other:?}"),
        });
        open.collect()
    }

    async fn reject(&self, name: &str) {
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

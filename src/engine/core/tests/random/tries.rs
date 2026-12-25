//! An undo tries its second half several times, which is one call to the user.

use super::super::fake::{Answer, Got};
use super::*;

/// How long after an answer the next try comes, and how long after the first
/// answer the last one may.
const PAUSE: Duration = Duration::from_secs(2);
const PATIENCE: Duration = Duration::from_secs(10);

/// The ranks that may be tried again: those of an undo, once its stories are
/// back in their lists.
#[derive(Default)]
pub struct Tries {
    /// Each with the number of calls that Jira had got before it.
    ranks: Vec<(String, usize)>,
}

impl Tries {
    pub fn allow(&mut self, undo: &[String], before: usize) {
        let later = undo.iter().skip(1);
        let ranks = later.filter(|call| call.starts_with("rank"));
        self.ranks.extend(ranks.map(|call| (call.clone(), before)));
    }

    /// Each step stands where its first try was, with the answer to the last
    /// one. A call that comes at another time, or after another answer, is no
    /// try but a call of its own.
    pub fn as_one(&self, got: &[Got]) -> Vec<(String, Answer)> {
        let mut steps: Vec<(Vec<&Got>, String)> = Vec::new();
        for (number, call) in got.iter().enumerate() {
            let text = call.text();
            let mut ranks = self.ranks.iter();
            let may_be_a_try = ranks.any(|(rank, before)| *rank == text && *before <= number);
            let same = steps.iter_mut().rev().find(|step| step.1 == text);
            match same {
                Some((tries, _)) if may_be_a_try && is_next_try(tries, call) => tries.push(call),
                _ => steps.push((vec![call], text)),
            }
        }
        let last = |tries: Vec<&Got>| tries.last().and_then(|got| got.answer.clone());
        let steps = steps.into_iter();
        steps.map(|(tries, text)| (text, last(tries))).collect()
    }
}

fn is_next_try(tries: &[&Got], next: &Got) -> bool {
    let (first, last) = (tries[0], tries[tries.len() - 1]);
    let is_early = matches!(
        last.answer,
        Some(Err(PortError::Changed { .. } | PortError::NotYet(_)))
    );
    let (Some(first), Some(answered)) = (first.answered_at, last.answered_at) else {
        return false;
    };
    let due = answered + PAUSE;
    is_early && last.call == next.call && next.sent_at == due && due <= first + PATIENCE
}

/// An undo of a plan, of which a colleague takes a story away before its rank.
async fn play_refused_undo(names: &[&str]) {
    let t = synced_engine().await;
    let mut watcher = Watcher::default();
    t.fake.on_change(quick());
    watcher.start(&t, set_sprint(names, Some(43))).await;
    watcher.pass(&t, 100).await;
    watcher.check(&t, "planned").await;

    t.fake.on_change(Reply {
        delay: Duration::from_millis(100),
        ..quick()
    });
    watcher.start(&t, t.latest_undo()).await;
    watcher.pass(&t, 50).await;
    let last = names.last().expect("a story");
    let stories = t.fake.stories().await;
    let away = set_sprint(&[last], None);
    watcher.change_elsewhere(&t, away, &stories).await;
    for second in 0..15 {
        watcher.pass(&t, 1_000).await;
        watcher.check(&t, &format!("second {second}")).await;
    }

    watcher.assert_all_answered();
    let calls = t.fake.changes();
    let ranks = calls.iter().filter(|call| call.starts_with("rank"));
    assert!(ranks.count() > 1, "{calls:?}");
}

#[tokio::test(start_paused = true)]
async fn an_undo_may_ask_for_the_same_place_again() {
    play_refused_undo(&["PAY-155"]).await;
}

#[tokio::test(start_paused = true)]
async fn all_tries_of_a_place_count_as_one_step() {
    play_refused_undo(&["PAY-155", "PAY-157"]).await;
}

/// Without this, a call that is sent twice by mistake would look like a try.
#[tokio::test(start_paused = true)]
async fn only_a_try_at_the_right_time_belongs_to_the_one_before() {
    let t = synced_engine().await;
    let stories = t.fake.stories().await;
    let step = Step::rank(&stories, key("PAY-155"), Some(key("PAY-157")));
    let call = Call::of(&step, &stories).expect("known stories");
    let refused = || Some(Err(PortError::Changed { now: "Done".into() }));
    let start = Instant::now();
    let at = |ms: u64, answer: Answer| Got {
        call: call.clone(),
        sent_at: start + Duration::from_millis(ms),
        answered_at: answer.is_some().then(|| start + Duration::from_millis(ms)),
        answer,
    };
    let undo = [
        "sprint PAY-155: Some(42)".into(),
        "rank PAY-155: PAY-157".into(),
    ];
    let mut tries = Tries::default();
    let count = |tries: &Tries, got: &[Got]| tries.as_one(got).len();
    let two = [at(0, refused()), at(2_000, None)];
    assert_eq!(count(&tries, &two), 2, "nobody undoes anything");
    tries.allow(&undo, 0);

    assert_eq!(tries.as_one(&two), [("rank PAY-155: PAY-157".into(), None)]);
    assert_eq!(count(&tries, &[at(0, refused()), at(1_000, None)]), 2);
    assert_eq!(count(&tries, &[at(0, refused()), at(3_000, None)]), 2);
    assert_eq!(count(&tries, &[at(0, None), at(2_000, None)]), 2);
    assert_eq!(
        count(&tries, &[at(0, Some(Ok(Vec::new()))), at(2_000, None)]),
        2
    );
    let many: Vec<Got> = (0..=6).map(|n| at(n * 2_000, refused())).collect();
    assert_eq!(count(&tries, &many), 2, "the last one is too late");
}

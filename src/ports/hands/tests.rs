use std::sync::Mutex;

use super::*;
use crate::domain::samples::{at, pr_id, sha};

/// Notes what it was asked for.
#[derive(Default)]
struct Noted(Mutex<Vec<(String, Deed)>>);

impl Noted {
    fn note(&self, me: &str, deed: &Deed) {
        let mut deeds = self.0.lock().expect("lock");
        deeds.push((me.into(), deed.clone()));
    }
}

#[async_trait]
impl GitHubHands for Noted {
    async fn make(&self, me: &str, deed: &Deed) -> Result<Made, PortError> {
        self.note(me, deed);
        Ok(Made::Done)
    }

    async fn find_out(&self, me: &str, deed: &Deed, _: &Sent) -> Result<Found, PortError> {
        self.note(me, deed);
        Ok(Found::Unclear)
    }

    async fn now(&self) -> Option<Timestamp> {
        Some(at(7))
    }
}

fn for_github() -> Vec<LoopDeed> {
    vec![
        LoopDeed::Open {
            repo: "shop/pay".into(),
            branch: "feat/pay-1".into(),
            base: "main".into(),
            title: "Pay by card".into(),
            body: "A form".into(),
        },
        LoopDeed::Describe {
            pr: pr_id(),
            part: "Clean".into(),
            was: PartHash(None),
        },
        LoopDeed::AskCopilot {
            pr: pr_id(),
            head: sha(),
            effort: Effort::Lite,
        },
        LoopDeed::Rerun {
            repo: "shop/pay".into(),
            run: 5,
            attempt: 1,
            what: RerunWhat::Failed,
        },
    ]
}

fn answer() -> LoopDeed {
    LoopDeed::Answer {
        pr: pr_id(),
        remark: RemarkId("IC_1".into()),
        answer: Answered::Rejected("It is on purpose".into()),
        edited: None,
    }
}

/// Whether a person has to do it.
fn is_for_people(deed: &Deed) -> bool {
    !matches!(
        deed,
        Deed::Open { draft: true, .. }
            | Deed::Describe { .. }
            | Deed::AskCopilot { .. }
            | Deed::Rerun { .. }
            | Deed::Answer { .. }
    )
}

#[tokio::test]
async fn the_loop_cannot_merge() {
    let noted = Arc::new(Noted::default());
    let hands = FewHands::new(noted.clone());
    for deed in for_github() {
        assert_eq!(hands.make("a1", &deed).await, Ok(Made::Done));
        let found = hands.find_out("a1", &deed, &Sent::default()).await;
        assert_eq!(found, Ok(Found::Unclear));
    }
    assert_eq!(hands.now().await, Some(at(7)));

    let asked = noted.0.lock().expect("lock").clone();
    assert_eq!(asked.len(), 2 * for_github().len());
    for (me, deed) in asked {
        assert_eq!(me, "a1");
        assert!(!is_for_people(&deed), "{deed:?}");
    }
}

#[tokio::test]
async fn an_answer_to_a_comment_never_gets_to_github() {
    let noted = Arc::new(Noted::default());
    let hands = FewHands::new(noted.clone());

    let made = hands.make("a1", &answer()).await;
    let found = hands.find_out("a1", &answer(), &Sent::default()).await;

    assert!(matches!(made, Err(PortError::NotSent(_))));
    assert!(matches!(found, Err(PortError::NotSent(_))));
    assert_eq!(*noted.0.lock().expect("lock"), []);
}

#[test]
fn what_is_printed_of_a_deed_has_none_of_its_texts() {
    let deeds = for_github().into_iter().chain([answer()]);
    let text = format!("{:?}", deeds.collect::<Vec<_>>());
    assert_eq!(text, "[Open, Describe, AskCopilot, Rerun, Answer]");
}

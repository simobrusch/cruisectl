//! Sprints over the connection.

use super::*;
use crate::domain::{SprintAnswer, SprintRequest};

async fn told(client: &mut DuplexStream) -> (u64, SprintAnswer) {
    loop {
        match read(client).await.expect("should stay connected") {
            ToUi::Sprint { ask, answer } => return (ask, *answer),
            ToUi::Bye => panic!("the engine stopped"),
            _ => {}
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_client_gets_an_answer_to_each_question_about_a_sprint() {
    let setup = Setup::synced().await;
    let (mut client, _served) = setup.connect(1 << 20).await;
    let look = |ask, sprint| ToEngine::Sprint {
        ask,
        account: None,
        request: Box::new(SprintRequest::BeforeEnd { sprint }),
    };

    send(&mut client, look(1, 42)).await;
    let (1, SprintAnswer::End { report, note }) = told(&mut client).await else {
        panic!("a report")
    };
    assert_eq!((report.sprint.name.as_str(), note), ("Sprint 42", None));

    send(&mut client, look(2, 99)).await;
    let answer = told(&mut client).await;
    assert!(matches!(answer, (2, SprintAnswer::Failed(_))), "{answer:?}");
}

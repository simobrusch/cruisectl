//! What clients ask about the works of agents. All else about them is tested in the
//! engine.

use super::*;
use crate::domain::samples::work_requests;

#[tokio::test(start_paused = true)]
async fn a_demo_answers_that_no_agent_works_for_real() {
    let setup = Setup::synced().await;
    let (mut client, _served) = setup.connect(1 << 20).await;

    for (id, request) in (1..).zip(work_requests()) {
        let request = Box::new(request);
        send(&mut client, ToEngine::Work { id, request }).await;
        let text = "In the demo, no agent builds a story for real. Nothing was changed.";
        let expected = ActionOutcome::Failed(text.into());
        assert_eq!(outcome(&mut client, id).await.0, expected);
    }
}

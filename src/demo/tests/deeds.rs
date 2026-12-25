//! What the user does with the runs of the demo changes them there.

use super::*;
use crate::domain::{Deed, Made, RerunWhat, Run, RunState, Sha};
use crate::ports::PortError;

const REPO: &str = "shop/billing-api";
const FAILED: u64 = 1;
const GOING: u64 = 4;

struct Demo(Ports);

impl Demo {
    fn new() -> Self {
        Self(ports(now()))
    }

    async fn runs(&self) -> Vec<Run> {
        github(&self.0).await.runs
    }

    async fn run(&self, id: u64) -> Run {
        let mut runs = self.runs().await.into_iter();
        runs.find(|run| run.id == id).expect("a known run")
    }

    async fn make(&self, deed: &Deed) -> Result<Made, PortError> {
        let me = github(&self.0).await.me.expect("a login");
        self.0.hands.make(&me.id, deed).await
    }

    /// Nothing may be different after a refusal.
    async fn refuses(&self, deed: &Deed) {
        let before = self.runs().await;
        let made = self.make(deed).await;
        assert!(matches!(made, Err(PortError::Refused(_))), "{made:?}");
        assert_eq!(self.runs().await, before);
    }
}

fn cancel(run: u64, attempt: u32) -> Deed {
    Deed::Cancel {
        repo: REPO.into(),
        run,
        attempt,
        force: false,
    }
}

fn rerun(run: u64, attempt: u32, what: RerunWhat) -> Deed {
    Deed::Rerun {
        repo: REPO.into(),
        run,
        attempt,
        what,
    }
}

fn states(run: &Run) -> Vec<RunState> {
    run.known_jobs().iter().map(|job| job.state).collect()
}

#[tokio::test]
async fn a_run_of_the_demo_can_be_cancelled_once() {
    use RunState::{Cancelled, Passed};
    let demo = Demo::new();

    assert_eq!(demo.make(&cancel(GOING, 1)).await, Ok(Made::Done));

    let run = demo.run(GOING).await;
    assert_eq!(run.state, Cancelled);
    assert_eq!(states(&run), [Passed, Cancelled, Cancelled, Cancelled]);
    demo.refuses(&cancel(GOING, 1)).await;
    demo.refuses(&cancel(999, 1)).await;
}

#[tokio::test]
async fn a_run_of_the_demo_runs_again() {
    use RunState::{Failed, Passed, Queued};
    let demo = Demo::new();
    let before = demo.run(FAILED).await;
    demo.refuses(&rerun(GOING, 1, RerunWhat::All)).await;
    demo.refuses(&rerun(FAILED, 2, RerunWhat::All)).await;
    demo.refuses(&rerun(FAILED, 1, RerunWhat::Job(9))).await;

    let failed = rerun(FAILED, 1, RerunWhat::Failed);
    assert_eq!(demo.make(&failed).await, Ok(Made::Done));

    let run = demo.run(FAILED).await;
    assert_eq!((run.attempt, run.state), (2, Queued));
    assert_eq!(run.head, before.head);
    // What didn't come to its end runs again too.
    assert_eq!(states(&run), [Passed, Passed, Queued, Queued]);
    demo.refuses(&failed).await;
    // The pull request shows the new checks.
    let prs = github(&demo.0).await.prs;
    let mut checks = prs.iter().flat_map(|pr| &pr.checks);
    assert!(checks.any(|check| check.run == Some(FAILED) && check.attempt == Some(2)));

    let demo = Demo::new();
    let lint = before.known_jobs()[1].id;
    let job = demo.make(&rerun(FAILED, 1, RerunWhat::Job(lint))).await;
    assert_eq!(job, Ok(Made::Done));
    let run = demo.run(FAILED).await;
    assert_eq!(states(&run)[..3], [Passed, Queued, Failed]);

    let demo = Demo::new();
    let all = demo.make(&rerun(FAILED, 1, RerunWhat::All)).await;
    assert_eq!(all, Ok(Made::Done));
    assert_eq!(states(&demo.run(FAILED).await), [Queued; 4]);
}

#[tokio::test]
async fn a_workflow_of_the_demo_starts() {
    let demo = Demo::new();
    let start = |workflow, inputs: &[(&str, &str)]| Deed::Start {
        repo: REPO.into(),
        workflow,
        branch: "PAY-142-retry-webhooks".into(),
        inputs: inputs
            .iter()
            .map(|(name, value)| ((*name).into(), (*value).into()))
            .collect(),
    };
    // The CI can't be started by hand, and staging needs a version.
    demo.refuses(&start(1, &[])).await;
    demo.refuses(&start(9, &[])).await;
    demo.refuses(&start(3, &[("size", "small")])).await;
    let known = demo.runs().await;

    let made = demo.make(&start(3, &[("version", "main")])).await;

    let Ok(Made::Started(Some(id))) = made else {
        panic!("{made:?}");
    };
    assert!(known.iter().all(|run| run.id != id));
    let run = demo.run(id).await;
    assert_eq!(run.workflow, "Deploy staging");
    assert_eq!(run.series, demo.run(6).await.series);
    assert_eq!(run.branch, "PAY-142-retry-webhooks");
    assert_eq!(
        run.head,
        Sha("c3f8a916e07b42d59184ce6fb02ad7935e61840f".into())
    );
    assert_eq!(run.event, "workflow_dispatch");
    assert_eq!(run.state, RunState::Queued);
    assert!(run.url.ends_with(&format!("/{id}")));
}

//! What the user does with the runs of the demo changes them there.

use super::*;
use crate::domain::{
    Content, Deed, Made, PrId, RemarkId, RerunWhat, Run, RunState, SeenRemark, Sha, Subject, Talk,
    ThreadId, ThreadKind,
};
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

const WAITING: u64 = 3;

fn deploy(attempt: u32, environment: (u64, &str), approve: bool) -> Deed {
    Deed::Deploy {
        repo: REPO.into(),
        run: WAITING,
        attempt,
        head: Sha("2a95cf7e108b4d36f1e7a05c9d82b64e730fc1a9".into()),
        environments: vec![(environment.0, environment.1.into())],
        approve,
        comment: String::new(),
    }
}

#[tokio::test]
async fn a_deployment_of_the_demo_is_answered_once() {
    use RunState::{Failed, Passed, Running};
    const PRODUCTION: (u64, &str) = (7, "production");
    for (approve, state) in [(true, Running), (false, Failed)] {
        let demo = Demo::new();
        demo.refuses(&deploy(2, PRODUCTION, approve)).await;
        demo.refuses(&deploy(1, (8, "production"), approve)).await;
        demo.refuses(&deploy(1, (7, "staging"), approve)).await;
        let mut other = deploy(1, PRODUCTION, approve);
        if let Deed::Deploy { head, .. } = &mut other {
            *head = Sha("ffff".into());
        }
        demo.refuses(&other).await;

        let deed = deploy(1, PRODUCTION, approve);
        assert_eq!(demo.make(&deed).await, Ok(Made::Done));

        let run = demo.run(WAITING).await;
        assert_eq!(run.state, state);
        assert_eq!(states(&run), [Passed, Passed, Passed, state]);
        demo.refuses(&deed).await;
        let mut none = deed;
        if let Deed::Deploy { environments, .. } = &mut none {
            environments.clear();
        }
        demo.refuses(&none).await;
        let at = Subject::Deployments {
            repo: REPO.into(),
            run: WAITING,
        };
        let look = demo.0.github.look(&at).await;
        assert!(
            matches!(&look, Ok(Content::Deployments(found)) if found.waiting.is_empty()),
            "{look:?}"
        );
    }
}

fn pr(number: u32) -> PrId {
    PrId {
        repo: REPO.into(),
        number,
    }
}

impl Demo {
    async fn talk(&self, number: u32) -> Talk {
        match self.0.github.look(&Subject::Talk(pr(number))).await {
            Ok(Content::Talk(talk)) => talk,
            other => panic!("{other:?}"),
        }
    }

    /// How many remarks of it still wait.
    async fn open(&self, number: u32) -> usize {
        let prs = github(&self.0).await.prs;
        let known = prs.iter().find(|known| known.id == pr(number));
        let remarks = known.and_then(|pr| pr.remarks.as_ref());
        let remarks = remarks.expect("they are known").iter();
        remarks.filter(|remark| remark.open).count()
    }
}

#[tokio::test]
async fn a_reply_settles_what_a_colleague_said() {
    let demo = Demo::new();
    let before = demo.talk(85).await;
    let mut threads = before.threads.iter();
    let asks = threads.find(|thread| thread.kind == ThreadKind::Lines);
    let asks = asks.expect("a thread about lines").clone();
    assert_eq!(demo.open(85).await, 2);

    let reply = Deed::Reply {
        pr: pr(85),
        thread: asks.id.clone(),
        body: "Yes, both stay.".into(),
    };
    let made = demo.make(&reply).await.expect("the demo takes it");

    let talk = demo.talk(85).await;
    let thread = talk.threads.iter().find(|thread| thread.id == asks.id);
    let thread = thread.expect("it is still there");
    let last = thread.remarks.last().expect("a remark");
    assert_eq!(last.text, "Yes, both stay.");
    assert_eq!(made, Made::Commented(last.id.clone()));
    assert_eq!(demo.open(85).await, 1);
}

#[tokio::test]
async fn a_conversation_of_the_demo_closes_and_opens() {
    let demo = Demo::new();
    let resolve = |resolved| Deed::Resolve {
        pr: pr(85),
        thread: ThreadId("PRRT_8530".into()),
        resolved,
        seen: vec![SeenRemark {
            id: RemarkId("PRRC_8530".into()),
            edited: None,
        }],
    };
    let unread = Deed::Resolve {
        pr: pr(85),
        thread: ThreadId("PRRT_8530".into()),
        resolved: true,
        seen: Vec::new(),
    };

    demo.refuses(&unread).await;

    assert_eq!(demo.make(&resolve(true)).await, Ok(Made::Done));
    assert_eq!(demo.open(85).await, 1);
    demo.refuses(&resolve(true)).await;
    assert_eq!(demo.make(&resolve(false)).await, Ok(Made::Done));
    assert_eq!(demo.open(85).await, 2);
}

#[tokio::test]
async fn a_comment_of_the_demo_stands_below_the_pull_request() {
    let demo = Demo::new();
    let count = demo.talk(91).await.threads.len();
    let comment = |number| Deed::Comment {
        pr: pr(number),
        body: "Nice.".into(),
    };

    let made = demo.make(&comment(91)).await;

    assert!(matches!(made, Ok(Made::Commented(_))), "{made:?}");
    let talk = demo.talk(91).await;
    assert_eq!(talk.threads.len(), count + 1);
    let last = talk.threads.last().expect("a comment");
    assert_eq!(last.kind, ThreadKind::Conversation);
    demo.refuses(&comment(7)).await;
}
mod pulls {
    use super::*;
    use crate::domain::{MergeMethod, MergeState, Pr, PrId, ReviewKind, Verdict};

    fn id(number: u32) -> PrId {
        PrId {
            repo: REPO.into(),
            number,
        }
    }

    async fn pr(demo: &Demo, number: u32) -> Pr {
        let mut prs = github(&demo.0).await.prs.into_iter();
        prs.find(|pr| pr.id == id(number)).expect("a known one")
    }

    #[tokio::test]
    async fn a_pull_request_of_the_demo_is_reviewed_merged_and_its_branch_deleted() {
        let demo = Demo::new();
        let head = pr(&demo, 91).await.head;
        let merge = |head: &Sha| Deed::Merge {
            pr: id(91),
            head: head.clone(),
            base: "main".into(),
            method: Some(MergeMethod::Squash),
            title: "Token refresh (#91)".into(),
            body: String::new(),
        };
        let delete = Deed::DeleteBranch {
            pr: id(91),
            branch: "PAY-129-token-refresh".into(),
            head: head.clone(),
        };
        demo.refuses(&merge(&head)).await;
        demo.refuses(&delete).await;

        let review = Deed::Review {
            pr: id(91),
            head: head.clone(),
            verdict: ReviewKind::Approve,
            body: String::new(),
            lines: Vec::new(),
        };
        assert_eq!(demo.make(&review).await, Ok(Made::Done));
        let approved = pr(&demo, 91).await;
        assert_eq!(approved.reviewers[0].verdict, Verdict::Approved);
        assert_eq!(approved.merge, MergeState::Ready);

        demo.refuses(&merge(&Sha("feed".into()))).await;
        assert!(matches!(
            demo.make(&merge(&head)).await,
            Ok(Made::Merged(_))
        ));
        assert!(pr(&demo, 91).await.is_merged());
        assert_eq!(demo.make(&delete).await, Ok(Made::Done));
        demo.refuses(&merge(&head)).await;
    }

    #[tokio::test]
    async fn a_new_pull_request_of_the_demo_goes_to_the_team() {
        let demo = Demo::new();
        let open = Deed::Open {
            repo: REPO.into(),
            branch: "PAY-151-rate-limit".into(),
            base: "main".into(),
            title: "Limit the rate".into(),
            body: String::new(),
            draft: true,
        };
        let Ok(Made::Opened(new)) = demo.make(&open).await else {
            panic!("not opened");
        };
        demo.refuses(&open).await;
        let opened = pr(&demo, new.number).await;
        assert!(opened.draft && opened.is_open());

        let ready = Deed::SetDraft {
            pr: new.clone(),
            head: opened.head.clone(),
            draft: false,
        };
        let ask = Deed::AskReviewers {
            pr: new.clone(),
            head: opened.head,
            people: vec!["lena".into()],
        };
        assert_eq!(demo.make(&ready).await, Ok(Made::Done));
        assert_eq!(demo.make(&ask).await, Ok(Made::Done));
        let sent = pr(&demo, new.number).await;
        assert!(!sent.draft);
        assert_eq!(sent.reviewers[0].person.name, "lena");
    }
}

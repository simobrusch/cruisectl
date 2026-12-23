//! Questions about what is too long for a snapshot, and how their answers travel.

use super::pace::{Syncing, in_seconds, seconds};
use super::*;
use crate::domain::{ChangeBody, Content, PrId, Subject};
use crate::jira::refused;
use crate::ports::LoginProblem;

fn pr() -> PrId {
    PrId {
        repo: "shop/billing-api".into(),
        number: 88,
    }
}

fn failure() -> Subject {
    Subject::Failure {
        repo: pr().repo,
        run: 1,
        attempt: 1,
    }
}

fn look(ask: u64, at: Subject) -> ToEngine {
    ToEngine::Look { ask, at }
}

type Told = (u64, Subject, Result<Box<Content>, String>);

async fn told(client: &mut DuplexStream) -> Told {
    loop {
        match read(client).await.expect("should stay connected") {
            ToUi::Look { ask, at, answer } => return (ask, at, answer),
            ToUi::Bye => panic!("the engine stopped"),
            _ => {}
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_client_gets_what_it_looks_at() {
    let setup = Setup::synced().await;
    setup.jira.looks.add_permits(2);
    let (mut client, _served) = setup.connect(1 << 20).await;

    send(&mut client, look(1, failure())).await;
    let (ask, at, answer) = told(&mut client).await;
    assert_eq!((ask, at), (1, failure()));
    let Ok(Content::Failure(failure)) = answer.map(|content| *content) else {
        panic!("no failure");
    };
    assert_eq!(failure.jobs[0].name, "unit tests");

    let unknown = Subject::Deployments {
        repo: pr().repo,
        run: 999,
    };
    send(&mut client, look(2, unknown.clone())).await;
    let missing = Err("The demo doesn't have this.".into());
    assert_eq!(told(&mut client).await, (2, unknown, missing));
}

#[tokio::test(start_paused = true)]
async fn only_the_last_look_counts_and_a_story_does_not_end_it() {
    let setup = Setup::synced().await;
    let (mut client, _served) = setup.connect(1 << 20).await;
    for ask in 1..=20 {
        send(&mut client, look(ask, failure())).await;
    }
    let story = ToEngine::Details {
        ask: 21,
        key: StoryKey(STORY.into()),
        known_comments: None,
    };
    send(&mut client, story).await;
    sleep(Duration::from_secs(1)).await;
    setup.jira.looks.add_permits(10_000);

    assert_eq!(told(&mut client).await.0, 20);
}

#[tokio::test(start_paused = true)]
async fn a_refused_login_is_not_tried_by_every_look() {
    let setup = Setup::synced().await;
    setup.jira.looks.add_permits(10);
    let refused = refused(LoginProblem::Rejected);
    *setup.jira.github_error.lock().expect("lock") = Some(refused.clone());
    let (mut client, _served) = setup.connect(1 << 20).await;

    for ask in 1..=3 {
        send(&mut client, look(ask, failure())).await;
        assert_eq!(told(&mut client).await.2, Err(refused.to_string()));
    }

    assert_eq!(setup.jira.looks.available_permits(), 9, "one question");
}

/// The user sees why nothing comes, and nobody asks before that time.
#[tokio::test(start_paused = true)]
async fn a_look_that_github_puts_off_stops_everything_for_a_while() {
    let mut syncing = Syncing::with(None).await;
    let github = syncing.setup.jira.clone();
    github.looks.add_permits(10);
    let until = in_seconds(600);
    let busy = PortError::Busy { until };
    *github.github_error.lock().expect("lock") = Some(busy.clone());

    for ask in 1..=3 {
        send(&mut syncing.client, look(ask, failure())).await;
        assert_eq!(told(&mut syncing.client).await.2, Err(busy.to_string()));
    }
    assert_eq!(github.looks.available_permits(), 9, "one question");
    let pauses = syncing.now().pauses.clone();
    assert_eq!((pauses.len(), pauses[0].until), (1, Some(until)));
    assert_eq!(pauses[0].service, "GitHub");

    *github.github_error.lock().expect("lock") = None;
    seconds(590).await;
    assert_eq!(syncing.github_fetches(), 1);
    seconds(20).await;
    assert_eq!(syncing.github_fetches(), 2);
    assert_eq!(syncing.now().pauses, []);
    send(&mut syncing.client, look(4, failure())).await;
    assert!(told(&mut syncing.client).await.2.is_ok());
}

/// The login is fine, it only may not do this.
#[tokio::test(start_paused = true)]
async fn a_look_that_is_not_allowed_leaves_the_rest_alone() {
    for problem in [LoginProblem::MissingScope, LoginProblem::Sso] {
        let mut syncing = Syncing::with(None).await;
        let github = syncing.setup.jira.clone();
        github.looks.add_permits(10);
        *github.github_error.lock().expect("lock") = Some(refused(problem));

        send(&mut syncing.client, look(1, failure())).await;
        assert!(told(&mut syncing.client).await.2.is_err());

        *github.github_error.lock().expect("lock") = None;
        assert_eq!(syncing.now().pauses, [], "{problem:?}");
        seconds(60).await;
        assert!(syncing.github_fetches() > 2, "{problem:?}");
        send(&mut syncing.client, look(2, failure())).await;
        assert!(told(&mut syncing.client).await.2.is_ok());
    }
}

#[tokio::test(start_paused = true)]
async fn what_is_too_large_leaves_the_connection_open() {
    let setup = Setup::synced().await;
    setup.jira.looks.add_permits(2);
    let mut contents = crate::domain::samples::contents().into_iter();
    let Some(Content::Changes(mut changes)) = contents.next() else {
        panic!("the changes come first");
    };
    if let ChangeBody::Rows(hunks) = &mut changes.files[0].body {
        hunks[0].lines[0].text = "x".repeat(17 << 20);
    }
    *setup.jira.large_look.lock().expect("lock") = Some(Content::Changes(changes));
    let (mut client, _served) = setup.connect(1 << 20).await;

    send(&mut client, look(1, Subject::Changes(pr()))).await;
    let answer = told(&mut client).await.2;

    let text = "This is too large to show here. Open it on GitHub.";
    assert_eq!(answer, Err(text.into()));
    *setup.jira.large_look.lock().expect("lock") = None;
    send(&mut client, look(2, failure())).await;
    assert!(told(&mut client).await.2.is_ok());
}

/// Texts of a pull request and of its logs, as the demo has them.
async fn long_texts(github: &dyn GitHub, snapshot: &Snapshot) -> Vec<String> {
    let of_pr = |pr: &crate::domain::Pr| {
        let id = &pr.id;
        [Subject::Changes(id.clone()), Subject::Talk(id.clone())]
    };
    let failures = snapshot.runs.iter().map(|run| Subject::Failure {
        repo: run.repo.clone(),
        run: run.id,
        attempt: run.attempt,
    });
    let subjects = snapshot.prs.iter().flat_map(of_pr).chain(failures);
    let mut texts = Vec::new();
    for at in subjects {
        match github.look(&at).await.expect("the demo has it") {
            Content::Changes(changes) => {
                for file in changes.files {
                    if let ChangeBody::Rows(hunks) = file.body {
                        let rows = hunks.into_iter().flat_map(|hunk| hunk.lines);
                        texts.extend(rows.map(|row| row.text));
                    }
                }
            }
            Content::Talk(talk) => {
                let remarks = talk.threads.into_iter().flat_map(|thread| thread.remarks);
                texts.extend(remarks.map(|remark| remark.text));
            }
            Content::Failure(failure) => {
                let lines = failure.jobs.into_iter().flat_map(|job| job.log.lines);
                texts.extend(lines.map(|line| line.text));
            }
            other => panic!("unexpected: {other:?}"),
        }
    }
    // Short ones, such as "}", are in other texts too.
    let texts = texts.into_iter().map(|text| text.trim().to_string());
    texts.filter(|text| text.len() > 12).collect()
}

/// They can be long, and a snapshot goes to every client again and again.
#[tokio::test(start_paused = true)]
async fn no_patch_or_log_is_in_a_snapshot() {
    let setup = Setup::synced().await;
    let (mut client, _served) = setup.connect(1 << 20).await;
    let Some(ToUi::Snapshot(snapshot)) = read(&mut client).await else {
        panic!("a snapshot should come first");
    };

    let texts = long_texts(&*setup.jira.demo.github, &snapshot).await;

    let of_github = (&snapshot.prs, &snapshot.runs, &snapshot.repos);
    let sent = serde_json::to_string(&of_github).expect("JSON");
    assert!(texts.len() > 40, "{}", texts.len());
    for text in texts {
        let text = serde_json::to_string(&text).expect("JSON");
        assert!(!sent.contains(text.trim_matches('"')), "{text}");
    }
}

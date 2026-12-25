//! Why a run failed, if a part of the answer is missing, large or late.

use std::time::Duration;

use serde_json::Value;
use tokio::time::Instant;

use super::failure::*;
use super::*;
use crate::domain::{Failure, NoJobs, NoLog, Source};
use crate::github::fake::STORAGE;
use crate::github::fake::failures::*;

const JOBS: &str = "/repos/shop/pay/actions/runs/5/attempts/2/jobs";
const STEP_LOG: &str = "/repos/shop/pay/actions/jobs/51/steps/3/logs";
const JOB_LOG: &str = "/repos/shop/pay/actions/jobs/51/logs";

/// The log of a step that ends with this message.
fn ends_with(message: &str) -> String {
    format!("{TIME} ##[error]{message}\n{TIME} ##[error]Process completed with exit code 1.\n")
}

/// The two parts of a log of 5 MB that ends like this.
fn large(end: &str) -> Vec<Reply> {
    let size = 5 * MB;
    let mut last = vec![b'x'; 2 * MB - end.len() - 1];
    last.push(b'\n');
    last.extend(end.as_bytes());
    let range = format!("bytes {}-{}/{size}", 3 * MB, size - 1);
    let last = Reply::text(206, last).header("Content-Range", &range);
    vec![part(0..2 * MB, size), last]
}

fn first_text(failure: &Failure) -> (&str, bool) {
    let finding = failure.jobs[0].finding.as_ref().expect("a finding");
    (&finding.text[0], finding.is_sure)
}

/// The requests that count, by whether they went to the host of the logs.
fn from_storage(fake: &Fake) -> usize {
    let seen = asked(fake);
    seen.iter()
        .filter(|seen| seen.url.host_str() == Some(STORAGE))
        .count()
}

#[tokio::test(start_paused = true)]
async fn an_older_annotation_from_the_missing_part_is_the_better_guess() {
    // The newest first.
    let second = note("failure", ".github", 9, "could not upload");
    let first = note("failure", "src/pay.rs", 12, "expected 5, got 4");
    let sum = note("failure", ".github", 1, "1 failed, 22 passed");
    for (notes, expected) in [
        (json!([second, first]), "expected 5, got 4"),
        // Nobody knows what the missing part says.
        (json!([second]), "could not upload"),
        // It only counts what failed.
        (json!([second, sum]), "could not upload"),
        // It came later, and stands nowhere.
        (json!([first, second]), "could not upload"),
    ] {
        let data = one_failed().notes(51, notes);
        let (_fake, client) = with_log(data, large(&ends_with("could not upload"))).await;

        let failure = failure(&client).await.expect("a failure");

        assert_eq!(first_text(&failure), (expected, false));
    }
}

#[tokio::test(start_paused = true)]
async fn a_log_that_the_login_may_not_read_is_not_asked_for_again_and_again() {
    let (fake, client) = with_log(one_failed(), ok(log_of_tests())).await;
    let refused = Reply::says(403, "Must have admin rights to Repository.");
    fake.on("GET", API, STEP_LOG, refused);

    // The answer from `with_log` comes first.
    assert!(log_of(&client, 51, Some(3)).await.is_ok());
    for _ in 0..3 {
        let failure = failure(&client).await.expect("a failure");
        let Some(NoLog::Refused(why)) = &failure.jobs[0].log.missing else {
            panic!("{failure:?}");
        };
        assert!(why.contains("Must have admin rights"), "{why}");
        // Somebody can give the right.
        assert!(!failure.is_final());
        let log = log_of(&client, 51, None).await;
        assert!(matches!(log, Err(Failed::MissingRight { .. })), "{log:?}");
    }
    assert_eq!(count(&fake, STEP_LOG), 2);

    tokio::time::advance(Duration::from_secs(120)).await;
    let _ = failure(&client).await;
    assert_eq!(count(&fake, STEP_LOG), 3);
}

#[tokio::test(start_paused = true)]
async fn every_refusal_that_stays_says_why() {
    let sso = Reply::says(403, "Resource protected by organization SAML enforcement.")
        .header("X-GitHub-SSO", "required");
    let moved = |to| Reply::text(302, "").header("Location", to);
    for (reply, text) in [
        (sso, "log in through it first"),
        (moved("http://10.0.0.5/x"), "isn't safe"),
        (Reply::says(451, "Not here."), "Not here."),
    ] {
        let (fake, client) = start(one_failed()).await;
        fake.on("GET", API, STEP_LOG, reply);

        let failure = failure(&client).await.expect("a failure");

        let Some(NoLog::Refused(why)) = &failure.jobs[0].log.missing else {
            panic!("{failure:?}");
        };
        assert!(why.contains(text), "{why}");
    }
}

/// A list of jobs whose next page has this answer.
fn first_page(fake: &Fake, jobs: &[Value], next: Reply) {
    let at = format!("{JOBS}/next");
    let link = format!("<http://{API}{at}>; rel=\"next\"");
    let page = Reply::json(200, &json!({"total_count": 130, "jobs": jobs}));
    fake.on("GET", API, JOBS, page.header("Link", &link));
    fake.on("GET", API, &at, next.header("Link", &link));
}

fn too_late() -> Reply {
    Reply::text(200, "").after(Duration::from_secs(60))
}

/// GitHub itself can say so too, before it names the host of the logs.
#[tokio::test(start_paused = true)]
async fn a_log_that_github_calls_gone_is_no_refusal() {
    let gone = || Reply::says(410, "Logs for this run have expired.");
    let (fake, client) = start(one_failed()).await;
    fake.on("GET", API, STEP_LOG, gone());
    fake.on("GET", API, JOB_LOG, gone());
    tells_time(&fake, "10:13");

    let read = failure(&client).await.expect("a failure");

    assert_eq!(read.jobs[0].log.missing, Some(NoLog::Gone));
    assert!(read.is_final());
    for step in [Some(3), None] {
        let log = log_of(&client, 51, step).await.expect("an answer");
        assert_eq!(log.missing, Some(NoLog::Gone));
    }
}

#[tokio::test(start_paused = true)]
async fn the_log_of_the_job_stands_in_for_one_that_github_calls_gone() {
    let (fake, client) = start(one_failed()).await;
    fake.on("GET", API, STEP_LOG, Reply::says(410, "Gone."));
    put_log(&fake, 51, None, ok(ends_with("expected 5, got 4")));

    let read = failure(&client).await.expect("a failure");

    assert_eq!(first_text(&read).0, "expected 5, got 4");
}

#[tokio::test(start_paused = true)]
async fn jobs_that_did_not_come_may_have_failed_first() {
    let jobs = [failed_job(51, "unit tests", 50)];
    let (fake, client) = with_log(alex().attempt(FAILED, &jobs), ok(log_of_tests())).await;
    first_page(&fake, &jobs, too_late());

    let read = failure(&client).await.expect("a failure");

    assert_eq!((read.jobs.len(), read.missing), (1, Some(NoJobs::Failed)));
    assert!(!read.is_final());
}

/// Another look brings the same ones.
#[tokio::test(start_paused = true)]
async fn too_many_jobs_are_not_read_again_and_again() {
    let mut jobs: Vec<Value> = (100..199).map(|id| job(id, "ok", PASSED, 1, &[])).collect();
    jobs.push(failed_job(51, "unit tests", 50));
    let (fake, client) = with_log(alex().attempt(FAILED, &jobs), ok(log_of_tests())).await;
    first_page(&fake, &jobs, Reply::json(200, &json!({"jobs": jobs})));

    let read = failure(&client).await.expect("a failure");

    assert_eq!(read.missing, Some(NoJobs::TooMany));
    assert!(read.is_final());
}

#[tokio::test(start_paused = true)]
async fn an_empty_list_without_an_end_is_no_broken_workflow() {
    let (fake, client) = start(alex().attempt(FAILED, &[])).await;
    first_page(&fake, &[], too_late());

    let read = failure(&client).await;

    assert!(matches!(read, Err(Failed::NoAnswer(_))), "{read:?}");
}

/// They come first, so nobody knows yet whether the log has the reason.
#[tokio::test(start_paused = true)]
async fn without_the_annotations_the_log_is_only_a_guess_for_now() {
    let notes = json!([note("failure", "src/pay.rs", 12, "expected 5, got 4")]);
    let data = one_failed().notes(51, notes.clone());
    let (fake, client) = with_log(data, ok(ends_with("expected 5, got 4"))).await;
    fake.on("GET", API, &notes_at(51), Reply::text(502, ""));
    fake.on("GET", API, &notes_at(51), Reply::json(200, &notes));

    let read = failure(&client).await.expect("a failure");
    assert_eq!(first_text(&read), ("expected 5, got 4", false));
    assert!(read.jobs[0].lacks_notes && !read.is_final());

    let read = failure(&client).await.expect("a failure");
    let finding = read.jobs[0].finding.as_ref().expect("a finding");
    assert_eq!((finding.from, finding.is_sure), (Source::Annotation, true));
    assert!(read.is_final());
}

#[tokio::test(start_paused = true)]
async fn a_log_that_could_not_be_read_is_read_again() {
    let (fake, client) = with_log(one_failed(), vec![Reply::text(500, "")]).await;
    put_log(&fake, 51, Some(3), ok(log_of_tests()));

    let read = failure(&client).await.expect("a failure");
    assert_eq!(read.jobs[0].log.missing, Some(NoLog::Failed));

    let read = failure(&client).await.expect("a failure");
    assert!(read.jobs[0].finding.is_some() && read.is_final());
}

/// GitHub can note more until it ends.
#[tokio::test(start_paused = true)]
async fn a_job_that_still_runs_is_read_again() {
    let steps = [PASSED, PASSED, FAILED, RUNNING];
    let running = [job(51, "unit tests", RUNNING, 0, &steps)];
    let log = vec![Reply::text(200, log_of_tests()); 2];
    let (fake, client) = with_log(alex().attempt(RUNNING, &running), log).await;
    assert!(failure(&client).await.is_ok());

    let notes = json!([note("failure", "src/pay.rs", 12, "expected 5, got 4")]);
    fake.on("GET", API, &notes_at(51), Reply::json(200, &notes));
    let read = failure(&client).await.expect("a failure");

    let finding = read.jobs[0].finding.as_ref().expect("a finding");
    assert_eq!(finding.from, Source::Annotation);
}

#[tokio::test(start_paused = true)]
async fn a_job_that_ended_comes_before_one_that_still_runs() {
    let steps = [PASSED, PASSED, FAILED, RUNNING];
    let jobs = [
        job(51, "still runs", RUNNING, 0, &steps),
        failed_job(52, "over", 50),
    ];
    let (_fake, client) = start(alex().attempt(RUNNING, &jobs)).await;

    let read = failure(&client).await.expect("a failure");

    let names: Vec<_> = read.jobs.iter().map(|job| job.name.as_str()).collect();
    assert_eq!(names, ["over", "still runs"]);
}

#[tokio::test(start_paused = true)]
async fn a_run_that_waits_for_an_approval_is_not_over() {
    let jobs = [failed_job(51, "unit tests", 3)];
    let data = alex().attempt(WAITING, &jobs);
    let (_fake, client) = with_log(data, ok(log_of_tests())).await;

    let read = failure(&client).await.expect("a failure");

    assert!(read.is_running && !read.is_final());
}

#[tokio::test(start_paused = true)]
async fn the_whole_look_ends_while_somebody_still_waits_for_it() {
    let jobs = [51, 52, 53].map(|id| failed_job(id, "unit tests", 3));
    let (fake, client) = start(alex().attempt(FAILED, &jobs)).await;
    for id in [51, 52, 53] {
        let slow = Reply::json(200, &json!([])).after(Duration::from_secs(12));
        fake.on("GET", API, &notes_at(id), slow);
    }

    let begin = Instant::now();
    let _ = failure(&client).await;

    let took = begin.elapsed();
    assert!(took <= Duration::from_millis(30_100), "{took:?}");
}

#[tokio::test(start_paused = true)]
async fn after_a_limit_nothing_else_is_asked() {
    let jobs = [51, 52, 53].map(|id| failed_job(id, "unit tests", 3));
    let (fake, client) = start(alex().attempt(FAILED, &jobs)).await;
    let limit = Reply::says(403, "API rate limit exceeded").left("core", 0, 600);
    fake.on("GET", API, STEP_LOG, limit);

    let read = failure(&client).await;

    assert!(matches!(read, Err(Failed::Limit { .. })), "{read:?}");
    assert_eq!(paths_with(&fake, "/actions/jobs/"), 1);
}

#[tokio::test(start_paused = true)]
async fn a_connection_that_ends_meanwhile_is_told() {
    let jobs = [51, 52].map(|id| failed_job(id, "unit tests", 3));
    let (fake, client) = start(alex().attempt(FAILED, &jobs)).await;
    // After this answer, there is no open connection left to use.
    let last = Reply::json(200, &json!([])).without_length();
    let last = last.after(Duration::from_secs(5));
    fake.on("GET", API, &notes_at(51), last);
    let ends = async {
        while count(&fake, &notes_at(51)) == 0 {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        fake.disappear();
    };

    let (read, ()) = tokio::join!(failure(&client), ends);

    assert_eq!(read, Err(Failed::Offline));
}

/// The lines of a step with 1.5 MB.
fn many_lines(step: u32) -> String {
    format!("{TIME} step {step} {}\n", "x".repeat(1000)).repeat(1500)
}

#[tokio::test(start_paused = true)]
async fn of_many_finished_steps_only_the_newest_are_read() {
    let steps = [PASSED, PASSED, PASSED, SKIPPED, RUNNING];
    let running = [job(51, "unit tests", RUNNING, 0, &steps)];
    let (fake, client) = start(alex().attempt(RUNNING, &running)).await;
    for step in 1..=3 {
        put_log(&fake, 51, Some(step), ok(many_lines(step)));
    }

    let log = log_of(&client, 51, None).await.expect("a log");

    assert_eq!(
        (log.before, log.missing.clone()),
        (None, Some(NoLog::StillRunning))
    );
    assert!(texts(&log).iter().any(|text| text.starts_with("step 2")));
    for step in [1, 4, 5] {
        assert_eq!(
            paths_with(&fake, &format!("/pay/actions/jobs/51/steps/{step}/")),
            0
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_step_without_its_start_makes_the_whole_log_one_without_it() {
    let running = [job(51, "unit tests", RUNNING, 0, &[PASSED, RUNNING])];
    let (fake, client) = start(alex().attempt(RUNNING, &running)).await;
    put_log(&fake, 51, Some(1), large(&format!("{TIME} the end\n")));

    let log = log_of(&client, 51, None).await.expect("a log");

    assert_eq!(texts(&log), ["Set up job", "the end"]);
    assert_eq!(log.before, None);
}

/// Each broken byte becomes a character with three.
#[tokio::test(start_paused = true)]
async fn a_text_that_grows_while_it_is_read_stays_small() {
    let mut bytes = [vec![0xff; 999], vec![b'\n']].concat().repeat(2000);
    bytes.extend(b"the end\n");
    let (_fake, client) = with_log(one_failed(), ok(bytes)).await;

    let log = log_of(&client, 51, Some(3)).await.expect("a log");

    let size: usize = texts(&log).iter().map(|text| text.len()).sum();
    assert!((3 * MB..=4 * MB).contains(&size), "{size}");
    assert_eq!(
        (log.before, log.missing.clone()),
        (None, Some(NoLog::TooLarge))
    );
    assert_eq!(texts(&log).last(), Some(&"the end"));
}

#[tokio::test(start_paused = true)]
async fn a_host_that_sends_all_of_a_log_is_asked_once() {
    let line = format!("{TIME} {}\n", "x".repeat(1000));
    let log = line.repeat(10_000) + TIME + " the end\n";
    let (fake, client) = with_log(one_failed(), ok(log)).await;

    let log = log_of(&client, 51, Some(3)).await.expect("a log");

    assert_eq!(from_storage(&fake), 1);
    assert_eq!(
        (log.before, log.missing.clone()),
        (None, Some(NoLog::TooLarge))
    );
    let size: usize = texts(&log).iter().map(|text| text.len()).sum();
    assert!((MB..=2 * MB).contains(&size), "{size}");
    assert_eq!(texts(&log).last(), Some(&"the end"));
}

#[tokio::test(start_paused = true)]
async fn a_log_that_says_nothing_is_called_empty() {
    for log in ["", "\n \n\n"] {
        let (_fake, client) = with_log(one_failed(), ok(log)).await;

        let read = failure(&client).await.expect("a failure");

        assert!(read.jobs[0].log.is_empty(), "{read:?}");
        assert!(read.is_final());
    }
}

#[tokio::test(start_paused = true)]
async fn empty_lines_at_the_end_do_not_hide_the_others() {
    let log = format!("the end\n{}", "\n".repeat(30));
    let (_fake, client) = with_log(one_failed(), ok(log)).await;

    let read = failure(&client).await.expect("a failure");

    assert_eq!(texts(&read.jobs[0].log), ["the end"]);
}

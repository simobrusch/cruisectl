//! Why a run failed, and the logs of its jobs.

use std::fmt::Write;

use serde_json::Value;

use super::*;
use crate::domain::{FailedStep, Failure, FilePlace, LineKind, Log, NoLog, Source};
use crate::github::failure::{log as read_log, read as read_failure};
use crate::github::fake::STORAGE;
use crate::github::fake::failures::*;
use crate::github::reader::Reader;

pub(super) const TIME: &str = "2026-12-24T10:01:00.0000000Z";

/// The log of a step whose 30th line of output says why it failed.
pub(super) fn log_of_tests() -> String {
    let mut log = format!("{TIME} ##[group]Run cargo test\n{TIME} ##[endgroup]\n");
    for number in 1..=60 {
        let text = match number {
            30 => "##[error]expected 5, got 4".to_string(),
            number => format!("line {number}"),
        };
        writeln!(log, "{TIME} {text}").expect("a text");
    }
    log + TIME + " ##[error]Process completed with exit code 1.\n"
}

pub(super) fn ok(text: impl Into<Vec<u8>>) -> Vec<Reply> {
    vec![Reply::text(200, text)]
}

pub(super) fn gone(status: u16) -> Vec<Reply> {
    vec![Reply::text(status, "<Error/>")]
}

fn reader(client: &Client) -> Reader {
    Reader::new(client.clone()).for_user()
}

pub(super) async fn failure(client: &Client) -> Result<Failure, Failed> {
    read_failure(&reader(client), "shop/pay", RUN, 2).await
}

pub(super) async fn log_of(client: &Client, job: u64, step: Option<u32>) -> Result<Log, Failed> {
    read_log(&reader(client), "shop/pay", RUN, job, step).await
}

/// One failed job with this log of its failed step.
pub(super) async fn with_log(data: Data, storage: Vec<Reply>) -> (Fake, Client) {
    let (fake, client) = start(data).await;
    put_log(&fake, 51, Some(3), storage);
    (fake, client)
}

pub(super) fn one_failed() -> Data {
    let mut data = alex().attempt(FAILED, &[failed_job(51, "unit tests", 3)]);
    // Only `tells_time` says it.
    data.time = None;
    data
}

/// What GitHub answers tells this time of the day on which the job ended.
pub(super) fn tells_time(fake: &Fake, time: &str) {
    let date = format!("Thu, 24 Dec 2026 {time}:00 GMT");
    let limits = Reply::json(200, &json!({})).header("Date", &date);
    fake.on("GET", API, "/rate_limit", limits);
}

pub(super) fn texts(log: &Log) -> Vec<&str> {
    log.lines.iter().map(|line| line.text.as_str()).collect()
}

fn names(failure: &Failure) -> Vec<&str> {
    failure.jobs.iter().map(|job| job.name.as_str()).collect()
}

/// How often this path was asked for.
pub(super) fn count(fake: &Fake, path: &str) -> usize {
    let seen = asked(fake);
    seen.iter().filter(|seen| seen.url.path() == path).count()
}

pub(super) fn paths_with(fake: &Fake, part: &str) -> usize {
    let seen = asked(fake);
    seen.iter().filter(|x| x.url.path().contains(part)).count()
}

#[tokio::test(start_paused = true)]
async fn the_annotation_is_shown_first() {
    let notes = json!([
        note(
            "failure",
            ".github",
            1,
            "Process completed with exit code 1."
        ),
        note("warning", ".github", 1, "Node 20 is deprecated"),
        note("failure", "src/pay.rs", 12, "expected 5, got 4"),
    ]);
    let (_fake, client) = with_log(one_failed().notes(51, notes), ok(log_of_tests())).await;

    let failure = failure(&client).await.expect("a failure");

    let job = &failure.jobs[0];
    let step = FailedStep {
        number: 3,
        name: "Run tests".into(),
    };
    assert_eq!((job.name.as_str(), &job.step), ("unit tests", &Some(step)));
    let finding = job.finding.as_ref().expect("a finding");
    assert_eq!(
        (&finding.text[..], finding.from),
        (&["expected 5, got 4".to_string()][..], Source::Annotation)
    );
    let place = FilePlace {
        path: "src/pay.rs".into(),
        line: Some(12),
    };
    assert_eq!(finding.place, Some(place));
    // The lines around it come along.
    let at = finding.index_in(&job.log.lines).expect("a marked line");
    assert_eq!(job.log.lines[at].text, "expected 5, got 4");
    assert!(texts(&job.log).contains(&"line 31"));
}

#[tokio::test(start_paused = true)]
async fn twenty_lines_stand_around_the_message() {
    let (_fake, client) = with_log(one_failed(), ok(log_of_tests())).await;

    let failure = failure(&client).await.expect("a failure");

    let job = &failure.jobs[0];
    let finding = job.finding.as_ref().expect("a finding");
    let Source::Log(at) = finding.from else {
        panic!("{finding:?}")
    };
    assert_eq!(
        (at, job.log.lines[at].text.as_str()),
        (10, "expected 5, got 4")
    );
    let texts = texts(&job.log);
    assert_eq!(
        (texts.len(), texts[0], texts[20]),
        (21, "line 20", "line 40")
    );
    // Two lines of the group and 19 others.
    assert_eq!((job.log.before, job.log.missing.clone()), (Some(21), None));
}

#[tokio::test(start_paused = true)]
async fn without_a_message_the_end_of_the_log_is_there() {
    let quiet: String = (1..=50)
        .map(|number| format!("{TIME} line {number}\n"))
        .collect();
    let (_fake, client) = with_log(one_failed(), ok(quiet)).await;

    let failure = failure(&client).await.expect("a failure");

    let job = &failure.jobs[0];
    assert_eq!(job.finding, None);
    let texts = texts(&job.log);
    assert_eq!(
        (texts.len(), texts[19], job.log.before),
        (20, "line 50", Some(30))
    );
}

#[tokio::test(start_paused = true)]
async fn the_first_failed_job_wins() {
    let jobs = [
        failed_job(51, "third", 9),
        job(52, "cancelled", CANCELLED, 1, &[PASSED, CANCELLED]),
        job(53, "skipped", SKIPPED, 1, &[]),
        failed_job(54, "first", 2),
        job(55, "passed", PASSED, 1, &[PASSED]),
        failed_job(56, "second", 5),
        failed_job(57, "last", 10),
    ];
    let (fake, client) = start(alex().attempt(FAILED, &jobs)).await;
    for id in [51, 54, 56, 57] {
        put_log(&fake, id, Some(3), ok(log_of_tests()));
    }

    let failure = failure(&client).await.expect("a failure");

    assert_eq!(names(&failure), ["first", "second", "third", "last"]);
    assert!(failure.is_final());
    // Each costs two requests, and nobody looks at the tenth.
    let is_read: Vec<_> = failure
        .jobs
        .iter()
        .map(|job| job.finding.is_some())
        .collect();
    assert_eq!(is_read, [true, true, true, false]);
    let last = &failure.jobs[3];
    assert_eq!((last.step.is_some(), &last.log), (true, &Log::default()));
}

#[tokio::test(start_paused = true)]
async fn a_job_that_took_too_long_names_the_step_it_was_stopped_in() {
    let took_too_long = ("completed", Some("timed_out"));
    let steps = [PASSED, CANCELLED, CANCELLED];
    let jobs = [job(51, "unit tests", took_too_long, 9, &steps)];
    let (fake, client) = start(alex().attempt(FAILED, &jobs)).await;
    put_log(&fake, 51, Some(2), ok("the last sign of life\n"));

    let failure = failure(&client).await.expect("a failure");

    let job = &failure.jobs[0];
    let step = job.step.as_ref().expect("a step");
    assert_eq!((step.number, step.name.as_str()), (2, "Check out"));
    assert_eq!(texts(&job.log), ["the last sign of life"]);
}

#[tokio::test(start_paused = true)]
async fn a_broken_workflow_file_is_named() {
    let startup = ("completed", Some("startup_failure"));
    for (outcome, is_broken) in [
        (startup, true),
        (FAILED, true),
        (CANCELLED, false),
        (RUNNING, false),
    ] {
        let (_fake, client) = start(alex().attempt(outcome, &[])).await;

        let failure = failure(&client).await.expect("a failure");

        assert_eq!(
            (failure.is_workflow_broken, failure.jobs.len()),
            (is_broken, 0),
            "{outcome:?}"
        );
        assert_eq!(failure.is_final(), outcome != RUNNING);
    }
}

#[tokio::test(start_paused = true)]
async fn an_expired_log_says_so() {
    for status in [404, 410] {
        let notes = json!([note("failure", "src/pay.rs", 12, "expected 5, got 4")]);
        let (fake, client) = with_log(one_failed().notes(51, notes), gone(status)).await;
        put_log(&fake, 51, None, gone(status));
        tells_time(&fake, "10:13");

        let failure = failure(&client).await.expect("a failure");
        let job = &failure.jobs[0];
        assert_eq!(
            (job.log.missing.clone(), job.log.lines.len()),
            (Some(NoLog::Gone), 0)
        );
        assert!(job.finding.is_some(), "the annotation stays");
        assert!(failure.is_final());

        for step in [Some(3), None] {
            let log = log_of(&client, 51, step).await.expect("an answer");
            assert_eq!((log.missing, log.lines.len()), (Some(NoLog::Gone), 0));
        }
    }
}

/// GitHub needs a moment to put it there.
#[tokio::test(start_paused = true)]
async fn a_log_of_a_job_that_just_ended_is_not_called_expired() {
    // It ended at 10:03. The clock of this computer says something else, and without an
    // answer that tells the time, nobody knows it.
    for time in [Some("10:12"), None] {
        let (fake, client) = with_log(one_failed(), gone(404)).await;
        put_log(&fake, 51, None, gone(404));
        if let Some(time) = time {
            tells_time(&fake, time);
        }

        let failure = failure(&client).await.expect("a failure");
        assert_eq!(failure.jobs[0].log.missing, Some(NoLog::Failed));
        assert!(!failure.is_final());
        let log = log_of(&client, 51, Some(3)).await.expect("an answer");
        assert_eq!(log.missing, Some(NoLog::Failed));
    }
}

#[tokio::test(start_paused = true)]
async fn the_log_of_the_job_stands_in_for_one_of_a_step() {
    let (fake, client) = with_log(one_failed(), gone(404)).await;
    put_log(&fake, 51, None, ok(log_of_tests()));

    let failure = failure(&client).await.expect("a failure");

    assert!(failure.jobs[0].finding.is_some());
    assert_eq!(failure.jobs[0].log.missing, None);
}

#[tokio::test(start_paused = true)]
async fn a_running_job_shows_finished_steps() {
    let tests = job(
        51,
        "unit tests",
        RUNNING,
        0,
        &[PASSED, PASSED, RUNNING, QUEUED],
    );
    let (fake, client) = start(alex().attempt(RUNNING, &[tests])).await;
    put_log(&fake, 51, None, gone(404));
    put_log(&fake, 51, Some(1), ok(format!("{TIME} hello\n")));
    put_log(&fake, 51, Some(2), ok(format!("{TIME} world\n")));
    put_log(&fake, 51, Some(3), gone(404));

    let log = log_of(&client, 51, None).await.expect("a log");

    assert_eq!(texts(&log), ["Set up job", "hello", "Check out", "world"]);
    assert_eq!(log.lines[0].kind, LineKind::Group);
    assert_eq!(
        (log.before, log.missing.clone()),
        (Some(0), Some(NoLog::StillRunning))
    );
    assert_eq!(paths_with(&fake, "/steps/3/"), 0);

    // The logs of these steps stay as they are.
    let again = log_of(&client, 51, None).await;
    assert_eq!(again, Ok(log));
    assert_eq!(paths_with(&fake, "/pay/actions/jobs/51/steps/"), 2);

    let step = log_of(&client, 51, Some(3)).await.expect("an answer");
    assert_eq!(
        (step.missing, step.lines.len()),
        (Some(NoLog::StillRunning), 0)
    );
}

#[tokio::test(start_paused = true)]
async fn a_step_that_failed_counts_before_its_job_is_over() {
    let steps = [PASSED, PASSED, FAILED, RUNNING];
    let jobs = [
        job(50, "build", RUNNING, 0, &[PASSED, RUNNING]),
        job(51, "unit tests", RUNNING, 0, &steps),
    ];
    let (_fake, client) = with_log(alex().attempt(RUNNING, &jobs), ok(log_of_tests())).await;

    let failure = failure(&client).await.expect("a failure");

    assert_eq!(names(&failure), ["unit tests"]);
    assert!(failure.jobs[0].finding.is_some());
    assert!(!failure.is_final());
}

/// A part of this many bytes, all in lines of ten.
pub(super) fn part(range: std::ops::Range<usize>, size: usize) -> Reply {
    let line = b"123456789\n";
    let bytes: Vec<u8> = range.clone().map(|at| line[at % 10]).collect();
    let range = format!("bytes {}-{}/{size}", range.start, range.end - 1);
    Reply::text(206, bytes).header("Content-Range", &range)
}

pub(super) const MB: usize = 1024 * 1024;

#[tokio::test(start_paused = true)]
async fn a_huge_log_stays_small_in_memory() {
    let size = 50_000_000;
    let start_of_end = size - 2 * MB;
    let parts = vec![part(0..2 * MB, size), part(start_of_end..size, size)];
    let (fake, client) = with_log(one_failed(), parts).await;

    let log = log_of(&client, 51, Some(3)).await.expect("a log");

    let seen = asked(&fake);
    let is_storage = |seen: &&Seen| seen.url.host_str() == Some(STORAGE);
    let ranges: Vec<_> = seen
        .iter()
        .filter(is_storage)
        .map(|x| x.headers["range"].clone())
        .collect();
    let end = format!("bytes={start_of_end}-{}", size - 1);
    assert_eq!(ranges, [format!("bytes=0-{}", 2 * MB - 1), end]);
    assert_eq!((log.before, log.missing), (None, Some(NoLog::TooLarge)));
    assert!(log.lines.iter().all(|line| line.text == "123456789"));
    // It has to go through a socket in one piece.
    assert_eq!(log.lines.len(), 50_000);
}

/// Then nobody knows how much more comes.
#[tokio::test(start_paused = true)]
async fn a_host_without_parts_is_not_heard_to_the_end() {
    let notes = json!([note("failure", "src/pay.rs", 12, "expected 5, got 4")]);
    let data = one_failed().notes(51, notes);
    let (_fake, client) = with_log(data, ok(vec![b'x'; 33 * MB])).await;

    let log = log_of(&client, 51, Some(3)).await.expect("an answer");
    assert_eq!((log.lines.len(), log.missing), (0, Some(NoLog::TooLarge)));

    let failure = failure(&client).await.expect("a failure");
    let finding = failure.jobs[0].finding.as_ref().expect("the annotation");
    assert!(!finding.is_sure, "nobody read the log");
}

/// The first message may stand in what was left out.
#[tokio::test(start_paused = true)]
async fn a_finding_at_the_end_of_a_huge_log_is_a_guess() {
    let size = 5 * MB;
    let end = format!(
        "{TIME} ##[error]expected 5, got 4\n{TIME} ##[error]Process completed with exit code 1.\n"
    );
    let mut last = vec![b'x'; 2 * MB - end.len() - 1];
    last.push(b'\n');
    last.extend(end.as_bytes());
    let range = format!("bytes {}-{}/{size}", 3 * MB, size - 1);
    let last = Reply::text(206, last).header("Content-Range", &range);
    let (_fake, client) = with_log(one_failed(), vec![part(0..2 * MB, size), last]).await;

    let failure = failure(&client).await.expect("a failure");

    let job = &failure.jobs[0];
    let finding = job.finding.as_ref().expect("a finding");
    assert!(!finding.is_sure && finding.text.contains(&"expected 5, got 4".to_string()));
    assert_eq!(
        (job.log.before, job.log.missing.clone()),
        (None, Some(NoLog::TooLarge))
    );
    // Half a line at the start says nothing.
    assert_eq!(texts(&job.log)[0], "expected 5, got 4");
}

/// Tokens for single repos can't get the right to read them.
#[tokio::test(start_paused = true)]
async fn annotations_that_nobody_may_read_leave_the_log() {
    let (fake, client) = with_log(one_failed(), ok(log_of_tests())).await;
    let refused = Reply::says(403, "Resource not accessible by personal access token");
    fake.on("GET", API, &notes_at(51), refused);

    let failure = failure(&client).await.expect("a failure");

    assert!(matches!(
        failure.jobs[0].finding.as_ref().expect("a finding").from,
        Source::Log(_)
    ));
    assert!(failure.is_final());
}

#[tokio::test(start_paused = true)]
async fn what_could_not_be_read_is_not_called_expired() {
    // Neither the log nor the annotations.
    let (fake, client) = with_log(one_failed(), vec![Reply::text(500, "")]).await;
    let read = failure(&client).await.expect("a failure");
    assert_eq!(read.jobs[0].log.missing, Some(NoLog::Failed));
    assert!(!read.is_final());
    assert!(log_of(&client, 51, Some(3)).await.is_err());
    drop(fake);

    // Only the annotations, one of which may say why.
    let (fake, client) = with_log(one_failed(), gone(404)).await;
    put_log(&fake, 51, None, gone(404));
    tells_time(&fake, "10:13");
    fake.on("GET", API, &notes_at(51), Reply::text(502, ""));
    let read = failure(&client).await.expect("a failure");
    let job = &read.jobs[0];
    assert_eq!(
        (job.log.missing.clone(), job.lacks_notes),
        (Some(NoLog::Gone), true)
    );
    assert!(!read.is_final());
}

/// Whoever looks has to log in again, and not wait for a log.
#[tokio::test(start_paused = true)]
async fn a_login_that_ends_meanwhile_is_told() {
    let (fake, client) = start(one_failed()).await;
    let step = "/repos/shop/pay/actions/jobs/51/steps/3/logs";
    fake.on("GET", API, step, Reply::says(401, "Bad credentials"));

    let read = failure(&client).await;

    assert!(matches!(read, Err(Failed::Login(_))), "{read:?}");
}

#[tokio::test(start_paused = true)]
async fn a_job_that_is_over_is_read_once() {
    let (fake, client) = with_log(one_failed(), ok(log_of_tests())).await;

    let first = failure(&client).await;
    let second = failure(&client).await;

    assert!(first.is_ok() && first == second);
    assert_eq!(paths_with(&fake, "/pay/actions/jobs/51/steps/3/logs"), 1);
    assert_eq!(count(&fake, &notes_at(51)), 1);
}

/// A failed job may be among those that are missing.
#[tokio::test(start_paused = true)]
async fn a_list_without_an_end_is_no_proof_that_nothing_failed() {
    let passed: Vec<Value> = (0..100).map(|id| job(id, "ok", PASSED, 1, &[])).collect();
    let (fake, client) = start(alex().attempt(FAILED, &passed)).await;
    let jobs = "/repos/shop/pay/actions/runs/5/attempts/2/jobs";
    let next = format!("<http://{API}{jobs}?page=2>; rel=\"next\"");
    let page = Reply::json(200, &json!({"total_count": 101, "jobs": passed}));
    fake.on("GET", API, jobs, page.header("Link", &next));

    let read = failure(&client).await;

    assert!(matches!(read, Err(Failed::NoAnswer(_))), "{read:?}");
}

#[tokio::test(start_paused = true)]
async fn nothing_that_is_shown_holds_codes() {
    let bad = "a\u{1b}]0;title\u{7}b\u{202e}c\u{1b}[31md";
    let mut job = failed_job(51, bad, 3);
    job["steps"][2]["name"] = bad.into();
    let notes = json!([note("failure", bad, 1, bad)]);
    let log = format!("{TIME} {bad}\n{TIME} ##[error]{bad}\n");
    let data = alex().attempt(FAILED, &[job]).notes(51, notes);
    let (_fake, client) = with_log(data, ok(log)).await;

    let failure = failure(&client).await.expect("a failure");
    let log = log_of(&client, 51, Some(3)).await.expect("a log");

    let all = format!("{failure:?} {log:?}");
    assert!(all.contains("unit") || all.contains('a'));
    for code in ['\u{1b}', '\u{7}', '\u{202e}'] {
        assert!(!all.contains(&code.escape_debug().to_string()), "{all}");
    }
}

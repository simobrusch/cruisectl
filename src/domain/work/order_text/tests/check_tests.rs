//! Failed checks and their logs.

use std::ops::Range;

use super::*;
use crate::domain::{NoJobs, NoLog};

/// The first job of the first check.
fn told(job: FailedJob) -> Value {
    Case::with_job(job).data()["failed_checks"][0]["jobs"][0].clone()
}

fn texts(told: &Value) -> Vec<&str> {
    let parts = told["log"].as_array().expect("a log");
    parts
        .iter()
        .filter_map(|part| part["text"].as_str())
        .collect()
}

fn lines(told: &Value) -> Vec<&str> {
    texts(told).into_iter().flat_map(str::lines).collect()
}

fn with_error_at(at: usize, count: usize) -> FailedJob {
    let texts = (0..count).map(|line| format!("line {line}")).collect();
    let mut job = job(9, log_of(texts));
    job.finding.as_mut().expect("a finding").from = Source::Log(at);
    job
}

fn sure(is_sure: bool, log: Log) -> FailedJob {
    let mut job = job(9, log);
    let finding = job.finding.as_mut().expect("a finding");
    (finding.is_sure, finding.from) = (is_sure, Source::Annotation);
    job
}

#[test]
fn the_log_of_the_step_is_in_the_order() {
    let told = told(job(9, log(150)));

    assert_eq!(told["step"], "Run tests");
    assert_eq!(lines(&told).len(), 150);
    assert_eq!(lines(&told).last(), Some(&ERROR));
}

#[test]
fn a_long_log_has_its_end_and_what_is_around_the_first_error() {
    let told = told(with_error_at(100, 1_000));

    let log = told["log"].as_array().expect("a log");
    let gaps: Vec<&Value> = log.iter().map(|part| &part["left_out_before"]).collect();
    assert_eq!(gaps, [75, 674]);
    let ends = |text: &str| {
        let first = text.lines().next().map(ToOwned::to_owned);
        (first, text.lines().last().map(ToOwned::to_owned))
    };
    let part = |from: &str, to: &str| (Some(from.to_owned()), Some(to.to_owned()));
    let parts: Vec<_> = texts(&told).into_iter().map(ends).collect();
    let expected = [part("line 75", "line 125"), part("line 800", "line 999")];
    assert_eq!(parts, expected);
}

#[test]
fn lines_that_nobody_read_are_counted_too() {
    let with_before = |before| {
        let log = Log { before, ..log(300) };
        told(job(9, log))["log"][0]["left_out_before"].clone()
    };
    assert_eq!(with_before(Some(40)), 140);
    assert_eq!(with_before(None), Value::Null);
}

#[test]
fn blank_lines_at_the_end_take_no_room() {
    let mut texts: Vec<String> = (0..300).map(|line| format!("line {line}")).collect();
    texts.extend(vec![" ".into(); 250]);
    let mut job = job(9, log_of(texts));
    job.finding = None;

    let told = told(job);

    assert_eq!(lines(&told).len(), 200);
    assert_eq!(lines(&told).last(), Some(&"line 299"));
}

#[test]
fn all_logs_together_stay_small() {
    let texts = |id: u64| {
        (0..400)
            .map(|line| format!("{id} {line} {}", "ä".repeat(200)))
            .collect()
    };
    let mut case = Case::with_job(job(9, log(3)));
    let jobs = (0..12).map(|id| job(id, log_of(texts(id)))).collect();
    case.failures = vec![(7, failure(jobs))];
    let of_job = |id| Open::Check {
        name: format!("tests {id}"),
        run: Some(7),
        job: Some(id),
    };
    case.told = (0..12).map(of_job).collect();

    let data = case.data();

    let checks = data["failed_checks"].as_array().expect("checks");
    let sizes: Vec<usize> = (checks.iter())
        .map(|check| {
            texts_of(&check["jobs"][0])
                .iter()
                .map(|text| text.len())
                .sum()
        })
        .collect();
    let sum: usize = sizes.iter().sum();
    assert!(sum <= 64 * 1024 && sum > 55 * 1024, "{sum}");
    for (id, check) in checks.iter().enumerate() {
        // Each has its fair share, with the newest lines.
        assert!(sizes[id] > 4_000, "{sizes:?}");
        let last = lines(&check["jobs"][0])
            .last()
            .map(|line| line.starts_with(&format!("{id} 399 ")));
        assert_eq!(last, Some(true));
    }
}

fn texts_of(told: &Value) -> Vec<&str> {
    texts(told)
}

#[test]
fn a_small_log_leaves_its_room_to_the_others() {
    let long = |id| job(id, log_of(vec!["x".repeat(450); 300]));
    let size_after = |first: FailedJob| {
        let mut case = Case::with_job(first);
        case.failures[0].1.jobs.push(long(10));
        case.told = vec![Open::Check {
            name: "CI".into(),
            run: Some(7),
            job: None,
        }];
        let told = case.data()["failed_checks"][0]["jobs"][1].clone();
        texts(&told).iter().map(|text| text.len()).sum::<usize>()
    };
    assert!(size_after(job(9, log(3))) > 60_000);
    assert!(size_after(long(9)) < 33_000);
}

#[test]
fn where_there_is_little_room_the_error_and_the_end_come_first() {
    let texts = (0..400)
        .map(|line| format!("line {line} {}", "x".repeat(480)))
        .collect();
    let mut job = job(9, log_of(texts));
    job.finding.as_mut().expect("a finding").from = Source::Log(50);

    let told = told(job);

    let has = |number: usize| {
        lines(&told)
            .iter()
            .any(|line| line.starts_with(&format!("line {number} ")))
    };
    assert!(has(50) && has(40) && has(60) && has(399) && has(350));
    assert!(!has(200) && !has(10));
}

#[test]
fn a_very_long_line_is_cut_and_says_so() {
    let told = told(job(9, log_of(vec!["ü".repeat(401), "ü".repeat(400)])));
    let expected = [format!("{}…", "ü".repeat(400)), "ü".repeat(400)];
    assert_eq!(lines(&told), expected);
}

#[test]
fn a_guess_never_goes_alone() {
    let gone = || Log {
        missing: Some(NoLog::Gone),
        ..Log::default()
    };
    let expected = json!({ "text": ERROR, "file": "src/cards.rs", "line": 12 });

    // The lines beside it can show that it is wrong.
    assert_eq!(told(sure(false, log(3)))["probably"], expected);
    assert_eq!(told(sure(false, gone())).get("probably"), None);
    assert_eq!(told(sure(true, gone()))["probably"], expected);
}

#[test]
fn a_blank_log_shows_no_lines() {
    let told = told(sure(false, log_of(vec![" ".into(), String::new()])));

    assert_eq!(told.get("log"), None);
    assert_eq!(told.get("probably"), None);
    assert_eq!(told["missing"], json!(["The log says nothing"]));
}

/// Of many failed jobs, only the first ones are read.
#[test]
fn a_log_that_nobody_read_is_not_called_silent() {
    let unread = FailedJob {
        finding: None,
        ..job(9, Log::default())
    };
    let told = told(unread);
    assert_eq!(told.get("log"), None);
    assert_eq!(told["missing"], json!(["Nobody has read the log"]));
}

const FEW: &str = "Only the lines near the error, or the last ones, were read";

#[test]
fn without_the_whole_log_the_few_lines_are_called_that() {
    let mut case = Case::with_job(with_error_at(100, 300));
    case.are_logs_read = false;

    let told = case.data()["failed_checks"][0]["jobs"][0].clone();

    assert_eq!(lines(&told).len(), 21);
    assert_eq!(told["log"][0]["left_out_before"], 90);
    assert_eq!(told["missing"], json!([FEW]));
}

/// The place of the error belongs to the few lines of the failure.
#[test]
fn another_log_is_not_taken_for_the_whole_one() {
    let (failures, _) = as_read(&[(7, failure(vec![with_error_at(100, 300)]))]);
    let other = |line| log_of((0..300).map(|at| format!("{line} {at}")).collect());
    let mut case = Case::with_job(job(9, log(3)));
    case.failures = failures;
    let told = |logs: &[(u64, Log)]| {
        let known = PointFacts {
            wanted: &[],
            head: &head(),
            failures: &case.failures,
            logs,
            talk: None,
            review: None,
            criteria: &[],
            hide: &ToOwned::to_owned,
        };
        fix_order(&[check()], &known).data["failed_checks"][0]["jobs"][0].clone()
    };

    // Of another attempt, for example.
    let strange = told(&[(9, other("other"))]);
    assert_eq!(lines(&strange).len(), 21);
    assert_eq!(strange["missing"], json!([FEW]));
    // Of another job.
    assert_eq!(told(&[(8, other("line"))]), strange);

    let whole = told(&[(9, other("line"))]);
    assert_eq!(lines(&whole).len(), 225);
    assert_eq!(whole.get("missing"), None);
}

/// Nobody has looked for the error in it, but the log was read afterwards.
#[test]
fn the_whole_log_of_an_unread_job_is_told() {
    let few = FailedJob {
        finding: None,
        ..job(9, Log::default())
    };
    let told = |log: Log| {
        let known = PointFacts {
            wanted: &[],
            head: &head(),
            failures: &[(7, failure(vec![few.clone()]))],
            logs: &[(9, log)],
            talk: None,
            review: None,
            criteria: &[],
            hide: &ToOwned::to_owned,
        };
        fix_order(&[check()], &known).data["failed_checks"][0]["jobs"][0].clone()
    };
    let whole = told(log(300));
    assert_eq!(lines(&whole).len(), 200);
    assert_eq!(whole.get("missing"), None);

    // Now somebody has read it.
    let blank = log_of(vec![" ".into()]);
    let missing = |log| told(log)["missing"].clone();
    assert_eq!(missing(blank.clone()), json!(["The log says nothing"]));
    let end = Log {
        before: None,
        ..blank
    };
    let text = "The lines that were read say nothing";
    assert_eq!(missing(end), json!([text]));
}

#[test]
fn of_very_many_failed_jobs_the_rest_is_counted() {
    let mut case = Case::with_told(vec![whole_run(), check()]);
    let jobs = (0..1_000).map(|id| job(id, log(3))).collect();
    case.failures = vec![(7, failure(jobs))];

    let data = case.data();

    let run = &data["failed_checks"][0];
    assert_eq!(run["jobs"].as_array().map(Vec::len), Some(50));
    // The other check has one of them.
    assert_eq!(run["more_jobs"], 949);
    assert_eq!(data["failed_checks"][1]["jobs"][0]["job"], "tests 9");
    assert_eq!(data["failed_checks"][1].get("more_jobs"), None);

    // Several runs share the names.
    let other = Open::Check {
        name: "Nightly".into(),
        run: Some(8),
        job: None,
    };
    let mut case = Case::with_told(vec![whole_run(), other]);
    let jobs = |ids: Range<u64>| failure(ids.map(|id| job(id, log(3))).collect());
    case.failures = vec![(7, jobs(0..30)), (8, jobs(30..60))];
    let run = case.data()["failed_checks"][1].clone();
    assert_eq!(run["jobs"].as_array().map(Vec::len), Some(20));
    assert_eq!(run["more_jobs"], 10);
}

#[test]
fn too_many_checks_wait_for_the_next_round() {
    let check = |job| Open::Check {
        name: format!("tests {job}"),
        run: Some(7),
        job: Some(job),
    };
    let mut case = Case::with_told((0..60).map(check).collect());
    case.failures = vec![(7, failure((0..60).map(|id| job(id, log(3))).collect()))];

    let order = case.order();

    assert_eq!(
        order.data["failed_checks"].as_array().map(Vec::len),
        Some(50)
    );
    let waiting: Vec<_> = (50..60).map(|id| (check(id), NotTold::TooMany)).collect();
    assert_eq!(order.not_told, waiting);
}

#[test]
fn long_reasons_and_names_stay_small() {
    let long = |id| {
        let mut job = job(id, log(3));
        job.name = "🦀".repeat(5_000);
        job.step.as_mut().expect("a step").name = "🦀".repeat(5_000);
        job.finding.as_mut().expect("a finding").text = vec!["🦀".repeat(5_000)];
        job
    };
    let mut case = Case::with_told(vec![whole_run()]);
    case.failures = vec![(7, failure((0..50).map(long).collect()))];

    let data = case.data();

    let jobs = data["failed_checks"][0]["jobs"].as_array().expect("jobs");
    let sizes = |of: fn(&Value) -> &Value| -> Vec<usize> {
        let texts = jobs.iter().filter_map(|job| of(job).as_str());
        texts.map(str::len).collect()
    };
    let reasons = sizes(|job| &job["probably"]["text"]);
    let sum: usize = reasons.iter().sum();
    assert!(sum > 30 * 1024 && sum < 33 * 1024, "{sum}");
    assert!(reasons.iter().all(|size| *size > 600), "{reasons:?}");
    assert_eq!(sizes(|job| &job["job"]), vec![803; 50]);
    assert_eq!(sizes(|job| &job["step"]), vec![803; 50]);

    // Those without one leave their share to the others.
    let silent = |id| FailedJob {
        finding: None,
        ..job(id, log(3))
    };
    let jobs = (0..40).map(silent).chain((40..50).map(long)).collect();
    case.failures = vec![(7, failure(jobs))];
    let data = case.data();
    let last = &data["failed_checks"][0]["jobs"][49]["probably"]["text"];
    assert!(last.as_str().is_some_and(|text| text.len() > 3_000));

    // One alone has the room of all.
    let one = told(long(9));
    let text = one["probably"]["text"].as_str().map(str::len);
    assert_eq!(text, Some(16_003));
}

#[test]
fn a_long_message_is_cut() {
    let mut job = job(9, log(3));
    job.finding.as_mut().expect("a finding").text = vec!["x".repeat(3_000), "y".repeat(3_000)];

    let text = told(job)["probably"]["text"]
        .as_str()
        .map(|text| text.chars().count());

    assert_eq!(text, Some(4_001));
}

#[test]
fn what_nobody_could_read_is_said() {
    let missing = |reason| {
        let log = Log {
            missing: Some(reason),
            ..Log::default()
        };
        told(job(9, log))["missing"][0].clone()
    };
    assert_eq!(missing(NoLog::Gone), "GitHub has deleted the log");
    assert_eq!(missing(NoLog::Failed), "Nobody could read the log");
    let refused = NoLog::Refused("Ask an\u{202e} admin.".into());
    assert_eq!(missing(refused), "Nobody could read the log: Ask an admin.");
    let running = "The job still runs, so only its finished steps are here";
    assert_eq!(missing(NoLog::StillRunning), running);
    let large = "The log is very long, so only its end was read";
    assert_eq!(missing(NoLog::TooLarge), large);

    assert_eq!(told(job(9, log(3))).get("missing"), None);
    let mut job = job(9, log(3));
    job.lacks_notes = true;
    let notes = "Nobody could read what GitHub noted about it, which may name another reason";
    assert_eq!(told(job)["missing"], json!([notes]));
}

#[test]
fn a_check_that_nobody_could_look_into_is_still_told() {
    let nobody = json!([{
        "check": "tests",
        "jobs": [],
        "missing": ["Nobody could read why it failed"],
    }]);
    let mut case = Case::with_job(job(5, log(3)));
    assert_eq!(case.data()["failed_checks"], nobody);

    // Such as the check of another service.
    case.told = vec![Open::Check {
        name: "tests".into(),
        run: None,
        job: None,
    }];
    assert_eq!(case.data()["failed_checks"], nobody);
}

#[test]
fn a_failed_run_has_the_jobs_that_no_other_check_tells() {
    let mut case = Case::with_job(job(9, log(3)));
    case.failures[0].1.jobs.push(job(10, log(3)));
    let run = Open::Check {
        name: "CI".into(),
        run: Some(7),
        job: None,
    };
    // Also if the run comes first.
    case.told = vec![run, check()];

    let data = case.data();

    let names = |check: usize| {
        let jobs = data["failed_checks"][check]["jobs"]
            .as_array()
            .expect("jobs");
        jobs.iter()
            .map(|job| job["job"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(0), ["tests 10"]);
    assert_eq!(names(1), ["tests 9"]);

    // All of its jobs are at the other check.
    case.failures[0].1.jobs.pop();
    let check = case.data()["failed_checks"][0].clone();
    assert_eq!(
        check["missing"],
        json!(["Its failed jobs are at the other checks"])
    );
}

#[test]
fn a_run_says_why_jobs_are_missing() {
    let missing = |failure: Failure| {
        let mut case = Case::with_told(vec![Open::Check {
            name: "CI".into(),
            run: Some(7),
            job: None,
        }]);
        case.failures = vec![(7, failure)];
        case.data()["failed_checks"][0]["missing"].clone()
    };
    let broken = Failure {
        is_workflow_broken: true,
        ..failure(Vec::new())
    };
    let text = "GitHub can't read the file of the workflow, so there are no jobs";
    assert_eq!(missing(broken), json!([text]));
    let with_job = |why| Failure {
        missing: why,
        ..failure(vec![job(9, log(3))])
    };
    let text = "Other jobs of the run may have failed too, but nobody could read them";
    assert_eq!(missing(with_job(Some(NoJobs::Failed))), json!([text]));
    assert_eq!(missing(with_job(Some(NoJobs::TooMany))), json!([text]));
    assert_eq!(missing(with_job(None)), Value::Null);
    let text = "Nobody could read why it failed";
    assert_eq!(missing(failure(Vec::new())), json!([text]));
}

#[test]
fn of_very_many_failed_jobs_only_the_first_have_a_log() {
    let mut jobs: Vec<FailedJob> = (0..25).map(|id| job(id, log(3))).collect();
    jobs[21] = FailedJob {
        id: 21,
        ..sure(false, log(3))
    };
    let mut case = Case::with_told(vec![Open::Check {
        name: "CI".into(),
        run: Some(7),
        job: None,
    }]);
    case.failures = vec![(7, failure(jobs))];

    let data = case.data();

    let jobs = data["failed_checks"][0]["jobs"].as_array().expect("jobs");
    let has_log: Vec<bool> = jobs.iter().map(|job| job.get("log").is_some()).collect();
    assert_eq!(has_log, [vec![true; 20], vec![false; 5]].concat());
    assert_eq!(
        jobs[20]["missing"],
        json!(["The log was left out, since too many jobs failed"])
    );
    // Nobody could compare a guess with its log.
    let has_reason: Vec<bool> = (jobs[20..].iter())
        .map(|job| job.get("probably").is_some())
        .collect();
    assert_eq!(has_reason, [true, false, true, true, true]);
}

#[test]
fn even_the_smallest_room_has_the_error_and_the_end() {
    // Four bytes for each sign.
    let line = |line: usize| format!("{line} {}", "🦀".repeat(400));
    let jobs = (0..20).map(|id| {
        let mut job = job(id, log_of((0..300).map(line).collect()));
        job.finding.as_mut().expect("a finding").from = Source::Log(20);
        job
    });
    let mut case = Case::with_told(vec![Open::Check {
        name: "CI".into(),
        run: Some(7),
        job: None,
    }]);
    case.failures = vec![(7, failure(jobs.collect()))];

    let data = case.data();

    for job in data["failed_checks"][0]["jobs"].as_array().expect("jobs") {
        let lines = lines(job);
        let has = |number: &str| lines.iter().any(|line| line.starts_with(number));
        assert!(has("20 ") && has("299 "));
    }
}

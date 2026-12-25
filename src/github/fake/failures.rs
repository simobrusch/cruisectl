//! A made-up pipeline run with its jobs, their logs and what GitHub noted.

use serde_json::{Value, json};

use super::{API, Data, Fake, Reply, STORAGE};

pub(crate) const RUN: u64 = 5;
const ATTEMPT: &str = "/repos/shop/pay/actions/runs/5/attempts/2";

/// A `status` of GitHub, with its `conclusion` once it's over.
pub(crate) type Outcome = (&'static str, Option<&'static str>);

pub(crate) const PASSED: Outcome = ("completed", Some("success"));
pub(crate) const FAILED: Outcome = ("completed", Some("failure"));
pub(crate) const CANCELLED: Outcome = ("completed", Some("cancelled"));
pub(crate) const SKIPPED: Outcome = ("completed", Some("skipped"));
pub(crate) const RUNNING: Outcome = ("in_progress", None);
pub(crate) const QUEUED: Outcome = ("queued", None);
pub(crate) const WAITING: Outcome = ("waiting", None);

/// A job that ended at this minute, if it's over. Its steps count from 1.
pub(crate) fn job(id: u64, name: &str, outcome: Outcome, minute: u32, steps: &[Outcome]) -> Value {
    let step = |(index, (status, conclusion)): (usize, &Outcome)| {
        let name = ["Set up job", "Check out", "Run tests"][index.min(2)];
        json!({"number": index + 1, "name": name, "status": status, "conclusion": conclusion})
    };
    let (status, conclusion) = outcome;
    json!({
        "id": id,
        "name": name,
        "run_attempt": 2,
        "status": status,
        "conclusion": conclusion,
        "started_at": "2026-12-24T10:00:00Z",
        "completed_at": conclusion.map(|_| format!("2026-12-24T10:{minute:02}:00Z")),
        "steps": steps.iter().enumerate().map(step).collect::<Vec<_>>(),
    })
}

/// A job whose third step failed.
pub(crate) fn failed_job(id: u64, name: &str, minute: u32) -> Value {
    job(id, name, FAILED, minute, &[PASSED, PASSED, FAILED])
}

impl Data {
    /// The second attempt of the run.
    pub(crate) fn attempt(self, (status, conclusion): Outcome, jobs: &[Value]) -> Self {
        let run = json!({"id": RUN, "status": status, "conclusion": conclusion});
        let list = json!({"total_count": jobs.len(), "jobs": jobs});
        let mut data = self.page(ATTEMPT, run);
        data.put(&format!("{ATTEMPT}/jobs"), list);
        for job in jobs {
            data.put(
                &format!("/repos/shop/pay/actions/jobs/{}", job["id"]),
                job.clone(),
            );
            data.put(&notes_at(job["id"].as_u64().expect("an ID")), json!([]));
        }
        data
    }

    /// The newest first, as GitHub delivers them.
    pub(crate) fn notes(self, job: u64, notes: Value) -> Self {
        self.page(&notes_at(job), notes)
    }
}

pub(crate) fn notes_at(job: u64) -> String {
    format!("/repos/shop/pay/check-runs/{job}/annotations")
}

pub(crate) fn note(level: &str, path: &str, line: u32, message: &str) -> Value {
    json!({
        "path": path,
        "start_line": line,
        "end_line": line,
        "annotation_level": level,
        "title": null,
        "message": message,
        "raw_details": null,
    })
}

/// The log of a step, or of the whole job. Several answers are given one by one.
pub(crate) fn put_log(fake: &Fake, job: u64, step: Option<u32>, storage: Vec<Reply>) {
    let step = step
        .map(|step| format!("/steps/{step}"))
        .unwrap_or_default();
    let below = format!("/{job}{step}/logs");
    let there = format!("http://{STORAGE}{below}?sig=made-up");
    let moved = Reply::text(302, "").header("Location", &there);
    fake.on(
        "GET",
        API,
        &format!("/repos/shop/pay/actions/jobs{below}"),
        moved,
    );
    for reply in storage {
        fake.on("GET", STORAGE, &below, reply);
    }
}

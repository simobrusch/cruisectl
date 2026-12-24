//! Why a run failed, and the logs of its jobs.

use super::cloud::not_yet;
use super::error::Failed;
use super::reader::Reader;
use crate::domain::{Failure, Log};

pub(super) async fn read(
    _: &Reader,
    _repo: &str,
    _run: u64,
    _attempt: u32,
) -> Result<Failure, Failed> {
    not_yet().await
}

/// Without a step, all of the job.
pub(super) async fn log(
    _: &Reader,
    _repo: &str,
    _run: u64,
    _job: u64,
    _step: Option<u32>,
) -> Result<Log, Failed> {
    not_yet().await
}

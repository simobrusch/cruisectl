//! What a run waits for before it goes on.

use super::cloud::not_yet;
use super::error::Failed;
use super::reader::Reader;
use crate::domain::Deployments;

pub(super) async fn read(_: &Reader, _repo: &str, _run: u64) -> Result<Deployments, Failed> {
    not_yet().await
}

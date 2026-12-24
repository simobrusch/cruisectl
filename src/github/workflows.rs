//! The workflows that can be started by hand, and what they ask for.

use super::cloud::not_yet;
use super::error::Failed;
use super::reader::Reader;
use crate::domain::{Inputs, Workflows};

pub(super) async fn list(_: &Reader, _repo: &str) -> Result<Workflows, Failed> {
    not_yet().await
}

pub(super) async fn inputs(
    _: &Reader,
    _repo: &str,
    _workflow: u64,
    _branch: &str,
) -> Result<Inputs, Failed> {
    not_yet().await
}

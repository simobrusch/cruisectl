//! What people and AIs said about a pull request.

use super::cloud::not_yet;
use super::error::Failed;
use super::reader::Reader;
use crate::domain::{PrId, Talk};

pub(super) async fn read(_: &Reader, _: &PrId) -> Result<Talk, Failed> {
    not_yet().await
}

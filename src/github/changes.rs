//! The changed files of a pull request.

use super::cloud::not_yet;
use super::error::Failed;
use super::reader::Reader;
use crate::domain::{Changes, PrId};

pub(super) async fn read(_: &Reader, _: &PrId) -> Result<Changes, Failed> {
    not_yet().await
}

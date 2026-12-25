//! What a branch asks for before something is merged into it.

use super::cloud::not_yet;
use super::error::Failed;
use super::reader::Reader;
use crate::domain::{MergePlan, PrId};

pub(super) async fn plan(_: &Reader, _: &PrId) -> Result<MergePlan, Failed> {
    not_yet().await
}

//! All repos of the settings, as the engine keeps them.

use super::cloud::not_yet;
use super::error::Failed;
use super::reader::Reader;
use crate::ports::{GitHubAsk, GitHubFetched};

pub(super) async fn fetch(_: &Reader, _: &GitHubAsk) -> Result<GitHubFetched, Failed> {
    not_yet().await
}

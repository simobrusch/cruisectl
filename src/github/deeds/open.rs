//! Opens a pull request, and describes it.

use crate::domain::{Deed, Made, NewPr};
use crate::github::cloud::not_yet;
use crate::github::error::Failed;
use crate::github::reader::{Hands, Reader};
use crate::ports::{Found, Sent};

pub(super) async fn make(_: &Hands<'_>, _: &Deed) -> Result<Made, Failed> {
    not_yet().await
}

pub(super) async fn find(_: &Reader, _: &Deed, _: &Sent) -> Result<Found, Failed> {
    not_yet().await
}

/// What a new pull request of this branch would start with.
pub(in crate::github) async fn plan(
    _: &Reader,
    _repo: &str,
    _branch: &str,
) -> Result<NewPr, Failed> {
    not_yet().await
}

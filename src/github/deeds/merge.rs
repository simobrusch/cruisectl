//! Merges a pull request, and deletes its branch afterwards.

use crate::domain::{Deed, Made};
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

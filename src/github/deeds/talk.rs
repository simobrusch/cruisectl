//! Comments, answers, and conversations that are over.

use jiff::Timestamp;

use crate::domain::{Deed, Made};
use crate::github::cloud::not_yet;
use crate::github::error::Failed;
use crate::github::reader::{Hands, Reader};
use crate::ports::Found;

pub(super) async fn make(_: &Hands<'_>, _: &Deed) -> Result<Made, Failed> {
    not_yet().await
}

pub(super) async fn find(_: &Reader, _: &Deed, _since: Timestamp) -> Result<Found, Failed> {
    not_yet().await
}

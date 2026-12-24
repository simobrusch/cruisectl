//! A new pull request.

use super::{NOT_YET, Opened};
use crate::domain::{Snapshot, StoryKey};

/// For `:pr`, with the story that the user is on.
pub fn open(_: Option<&StoryKey>, _: &Snapshot) -> Result<Opened, String> {
    Err(NOT_YET.into())
}

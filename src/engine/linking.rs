//! Which story a pull request belongs to.

use super::disk::Disk;
use super::state::State;
use crate::domain::Deed;

const NOT_YET: &str = "Nothing was changed. Linking stories is not available yet.";

/// Keeps what the user said about the story of a pull request, for
/// [`Deed::Link`] and [`Deed::ForgetLink`]. Returns the disk that saves it now.
pub fn link(_: &mut State, _: &Deed) -> Result<Disk, String> {
    Err(NOT_YET.into())
}

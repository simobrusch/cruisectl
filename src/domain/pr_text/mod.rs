//! What the engine writes into the description of a pull request of an agent.

mod part;

pub use part::{PartMissing, add_part, own_part, part_hash, replace_part};

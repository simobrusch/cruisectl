//! The only owner of the state: it syncs, applies actions and undoes them.

mod board;
mod change;
mod core;
mod ending;
pub mod lifecycle;
pub(crate) mod lock;
pub(crate) mod log;
mod order;
mod server;
pub(crate) mod socket;
mod state;
mod stop;
mod sync;
mod text;
mod undo;
mod undoing;
mod wish;

pub use self::core::Engine;
pub(crate) use self::server::LONGEST_STOP;

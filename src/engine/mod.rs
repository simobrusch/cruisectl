//! The only owner of the state: it syncs, applies actions and undoes them.

mod action_log;
mod answer;
mod board;
mod call;
mod change;
mod core;
mod disk;
mod ending;
mod failure;
pub mod lifecycle;
pub(crate) mod lock;
pub(crate) mod log;
mod order;
mod recent;
mod save_queue;
mod saving;
mod server;
pub(crate) mod socket;
mod state;
mod stop;
mod sync;
mod text;
mod turns;
mod undo;
mod undoing;
mod wish;

pub use self::core::Engine;
pub(crate) use self::server::LONGEST_STOP;

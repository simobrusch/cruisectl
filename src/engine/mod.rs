//! The only owner of the state: it syncs, applies actions and undoes them.

pub(crate) mod account;
mod action_log;
mod answer;
pub(crate) mod blocking;
mod board;
mod call;
#[cfg(test)]
mod captured;
mod change;
mod core;
mod create;
mod deeds;
mod details;
mod disk;
mod ending;
mod failure;
pub(crate) mod github_account;
pub(crate) mod hub;
pub mod lifecycle;
mod linking;
pub(crate) mod lock;
pub(crate) mod log;
mod login;
mod look;
mod order;
mod pace;
mod parts;
mod questions;
mod recent;
mod save_queue;
mod saving;
mod server;
pub(crate) mod sessions;
pub(crate) mod socket;
mod state;
mod stop;
mod sync;
mod text;
mod trouble;
mod turns;
mod undo;
mod undoing;
mod wish;

pub use self::core::Engine;
pub use self::create::Desk;
pub(crate) use self::server::LONGEST_STOP;

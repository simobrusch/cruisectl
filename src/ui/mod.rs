//! The terminal user interface.

mod actions;
pub mod app;
pub mod client;
pub mod command;
pub mod key;
pub mod keymap;
pub mod link;
pub mod screens;
mod suggest;
pub mod terminal;
pub mod text;
pub mod theme;

pub use command::{Cmd, ScreenId};

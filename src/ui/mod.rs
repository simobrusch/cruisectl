//! The terminal user interface.

mod actions;
pub mod app;
mod browser;
pub mod client;
pub mod command;
pub mod editor;
pub mod forms;
pub mod hits;
pub mod inbox;
pub mod keeper;
pub mod key;
pub mod keymap;
pub mod layout;
pub mod link;
pub mod pane;
pub mod screens;
mod suggest;
pub mod terminal;
pub mod text;
pub mod theme;
mod unsaved;

pub use command::{Cmd, PaneCmd, ScreenId, SprintCmd};

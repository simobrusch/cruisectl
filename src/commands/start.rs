//! Opens the UI.

use std::path::Path;
use std::sync::mpsc::{Sender, channel};

use super::typing::leave_signals_to_ui;
use super::{Context, connect, is_missing};
use crate::config::{Config, ConfigProblem, explain};
use crate::ui::app::App;
use crate::ui::keymap::{KeyMap, KeyProblem};
use crate::ui::link::Link;
use crate::ui::terminal::{self, Input};

const NEEDS_TERMINAL: &str = "cruisectl needs a terminal, so run it without a pipe or redirect.";
/// What tells a terminal to empty the line of the cursor.
const ERASE_LINE: &str = "\x1b[2K";

/// Shows the UI until the user quits. Starts the engine if none runs, but only
/// after everything else is known to be fine.
pub(super) fn start(context: &mut Context, demo: bool) -> Result<(), String> {
    let (keymap, config) = if demo {
        (KeyMap::default(), Config::default())
    } else {
        read_settings(&context.paths.config_file, &context.flags)?
    };
    if !(context.interactive && context.has_screen) {
        return Err(NEEDS_TERMINAL.to_string());
    }
    if !demo {
        connect::offer(context, &config)?;
    }
    terminal::end_on_panic();
    let (sender, inputs) = channel();
    let link = open_link(context, demo, sender.clone())?;
    let app = App::new(keymap)
        .for_demo(demo)
        .with_warnings(config.warnings);
    leave_signals_to_ui();
    let result = terminal::run(app, sender, &inputs, |effect| link.on_effect(effect));
    link.close();
    result.map_err(|error| format!("Could not use this terminal: {}. Try again.", error.kind()))
}

/// Says so if it takes long, and takes that back in the end.
fn open_link(context: &mut Context, demo: bool, inputs: Sender<Input>) -> Result<Link, String> {
    let output = &mut context.output;
    let mut said = false;
    let link = Link::open(context.paths, demo, inputs, || {
        said = true;
        // It only informs, so a failure does not matter.
        let _ = write!(output, "Waiting for the engine...").and_then(|()| output.flush());
    });
    if said {
        let _ = write!(output, "\r{ERASE_LINE}").and_then(|()| output.flush());
    }
    link.map_err(|error| error.to_string())
}

/// Without a file, everything is as usual.
fn read_settings(file: &Path, flags: &str) -> Result<(KeyMap, Config), String> {
    if is_missing(file) {
        return Ok((KeyMap::default(), Config::default()));
    }
    let config = Config::load(file).map_err(|problems| explain(file, &problems, flags))?;
    let keymap = KeyMap::with(&config.keys).map_err(|problems| {
        let locate = |problem: KeyProblem| ConfigProblem {
            line: config.key_lines.get(&problem.action).copied().unwrap_or(0),
            message: problem.message,
        };
        let mut problems: Vec<_> = problems.into_iter().map(locate).collect();
        problems.sort_by_key(|problem| problem.line);
        explain(file, &problems, flags)
    })?;
    Ok((keymap, config))
}

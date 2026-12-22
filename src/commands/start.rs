//! Opens the UI.

use std::path::Path;
use std::sync::mpsc::{Sender, channel};

use super::Context;
use crate::config::{Config, ConfigProblem};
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
    let (keymap, warnings) = if demo {
        (KeyMap::default(), Vec::new())
    } else {
        read_settings(&context.paths.config_file)?
    };
    if !(context.interactive && context.has_screen) {
        return Err(NEEDS_TERMINAL.to_string());
    }
    terminal::end_on_panic();
    let (sender, inputs) = channel();
    let link = connect(context, demo, sender.clone())?;
    let app = App::new(keymap).for_demo(demo).with_warnings(warnings);
    let result = terminal::run(app, sender, &inputs, |effect| link.on_effect(effect));
    link.close();
    result.map_err(|error| format!("Could not use this terminal: {}. Try again.", error.kind()))
}

/// Says so if it takes long, and takes that back in the end.
fn connect(context: &mut Context, demo: bool, inputs: Sender<Input>) -> Result<Link, String> {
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

/// The keys and the warnings. Checks all the settings, although only the keys
/// are used so far.
fn read_settings(file: &Path) -> Result<(KeyMap, Vec<String>), String> {
    let config = Config::load(file).map_err(|problems| explain(file, &problems))?;
    let keymap = KeyMap::with(&config.keys).map_err(|problems| {
        let locate = |problem: KeyProblem| ConfigProblem {
            line: config.key_lines.get(&problem.action).copied().unwrap_or(0),
            message: problem.message,
        };
        let mut problems: Vec<_> = problems.into_iter().map(locate).collect();
        problems.sort_by_key(|problem| problem.line);
        explain(file, &problems)
    })?;
    Ok((keymap, config.warnings))
}

fn explain(file: &Path, problems: &[ConfigProblem]) -> String {
    let file = file.display();
    match problems {
        // It names the file itself.
        [problem] if problem.line == 0 => problem.message.clone(),
        [problem] => format!("There is a mistake in {file}, {problem}"),
        _ => {
            let lines: Vec<_> = problems
                .iter()
                .map(|problem| format!("\n{problem}"))
                .collect();
            format!(
                "There are {} mistakes in {file}:{}",
                problems.len(),
                lines.concat()
            )
        }
    }
}

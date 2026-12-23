//! Opens the UI.

use std::path::Path;
use std::sync::mpsc::{Sender, channel};

use super::typing::leave_signals_to_ui;
use super::{Context, connect, is_missing};
use crate::config::{Config, ConfigProblem, explain};
use crate::ui::app::App;
use crate::ui::editor::Editor;
use crate::ui::keymap::{KeyMap, KeyProblem};
use crate::ui::link::Link;
use crate::ui::terminal::{self, Input};

const NEEDS_TERMINAL: &str = "cruisectl needs a terminal, so run it without a pipe or redirect.";
/// What tells a terminal to empty the line of the cursor.
const ERASE_LINE: &str = "\x1b[2K";

/// Shows the UI until the user quits. Starts the engine if none runs, but only
/// after everything else is known to be fine.
pub(super) fn start(context: &mut Context, demo: bool) -> Result<(), String> {
    let settings = if demo {
        Settings::default()
    } else {
        read_settings(&context.paths.config_file, &context.flags)?
    };
    if !(context.interactive && context.has_screen) {
        return Err(NEEDS_TERMINAL.to_string());
    }
    if !demo {
        connect::offer(context, &settings.config)?;
    }
    terminal::end_on_panic();
    let (sender, inputs) = channel();
    let link = open_link(context, demo, sender.clone())?;
    let app = App::new(settings.keymap)
        .for_demo(demo)
        .with_site(settings.site)
        .with_mouse(settings.config.mouse)
        .with_warnings(settings.config.warnings);
    leave_signals_to_ui();
    let editor = Editor::of_user(context.paths, |name| std::env::var_os(name));
    let on_effect = |effect| link.on_effect(effect);
    let result = terminal::run(app, sender, &inputs, &editor, on_effect);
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

/// What the UI needs of the settings.
#[derive(Default)]
struct Settings {
    keymap: KeyMap,
    /// The host name of Jira.
    site: Option<String>,
    config: Config,
}

/// Checks all the settings, also those that the UI doesn't need. Without a file,
/// everything is as usual.
fn read_settings(file: &Path, flags: &str) -> Result<Settings, String> {
    if is_missing(file) {
        return Ok(Settings::default());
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
    Ok(Settings {
        keymap,
        site: config.jira.as_ref().map(|jira| jira.site.clone()),
        config,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ui_gets_the_site_of_jira_from_the_settings() {
        let folder = tempfile::tempdir().expect("temp dir");
        let file = folder.path().join("config.toml");
        let text = "[jira]\nsite = \"example.atlassian.net\"\nemail = \"me@shop.example\"\n";
        std::fs::write(&file, text).expect("write");

        let settings = read_settings(&file, "").expect("valid settings");

        assert_eq!(settings.site.as_deref(), Some("example.atlassian.net"));
    }
}

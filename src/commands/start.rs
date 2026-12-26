//! Opens the UI.

use std::io::Write;
use std::path::{Path, PathBuf};

use super::typing::leave_signals_to_ui;
use super::{Context, connect};
use crate::config::{Config, ConfigProblem, explain};
use crate::files::is_missing;
use crate::ui::app::{App, Effect};
use crate::ui::editor::Editor;
use crate::ui::inbox::{Sender, channel};
use crate::ui::keeper::{self, Keeper};
use crate::ui::keymap::{KeyMap, KeyProblem};
use crate::ui::link::Link;
use crate::ui::pane::way_out::WayOut;
use crate::ui::terminal;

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
    let folders = settings.config.repos.iter().map(|repo| repo.path.clone());
    let folders = folders.collect();
    let (way_out, wrong) = way_out(settings.config.leave_terminal.as_deref());
    let warnings = settings.config.warnings.into_iter().chain(wrong).collect();
    let panes = keeper::file_in(&context.paths.data_dir);
    let kept = keeper::read(&panes);
    let keeper = Keeper::start(panes, sender.clone());
    let app = App::new(settings.keymap)
        .for_demo(demo)
        .with_site(settings.site)
        .with_mouse(settings.config.mouse)
        .with_folders(folders, home())
        .with_way_out(way_out)
        .with_warnings(warnings)
        .with_kept_panes(kept.as_deref());
    leave_signals_to_ui();
    let editor = Editor::of_user(context.paths, |name| std::env::var_os(name));
    let on_effect = |effect| match effect {
        Effect::KeepPanes(text) => keeper.keep(text),
        effect => link.on_effect(effect),
    };
    let result = terminal::run(app, sender, &inputs, &editor, on_effect);
    close(keeper, context.output);
    link.close();
    result.map_err(|error| format!("Could not use this terminal: {}. Try again.", error.kind()))
}

/// The key that leads out of a terminal, and what is wrong with the setting.
fn way_out(setting: Option<&str>) -> (WayOut, Option<String>) {
    match setting.map(WayOut::parse) {
        None => (WayOut::default(), None),
        Some(Ok(way_out)) => (way_out, None),
        Some(Err(problem)) => {
            let usual = WayOut::default();
            let shown = usual.shown();
            let warning = format!("leave_terminal: {problem} {shown} leads out until then.");
            (usual, Some(warning))
        }
    }
}

/// For shells without a repo.
fn home() -> PathBuf {
    std::env::home_dir()
        .filter(|home| home.is_absolute())
        .unwrap_or_else(|| "/".into())
}

/// Lets the last arrangement of panes reach the disk. If it doesn't, the user
/// hears of it, but nothing else has failed.
fn close(keeper: Keeper, output: &mut dyn Write) {
    let mut said = false;
    let kept = keeper.close(|| {
        said = true;
        terminal::end_on_ctrl_c();
        say(output, "Saving your panes and tabs...");
    });
    if said {
        say(output, &format!("\r{ERASE_LINE}"));
    }
    if let Err(why) = kept {
        let text = "Next time, you may see older ones.";
        say(
            output,
            &format!("Could not save your panes and tabs: {why}. {text}\n"),
        );
    }
}

/// It only informs, so a failure does not matter.
fn say(output: &mut dyn Write, text: &str) {
    let _ = write!(output, "{text}").and_then(|()| output.flush());
}

/// Says so if it takes long, and takes that back in the end.
fn open_link(context: &mut Context, demo: bool, inputs: Sender) -> Result<Link, String> {
    let output = &mut context.output;
    let mut said = false;
    let link = Link::open(context.paths, demo, inputs, || {
        said = true;
        say(output, "Waiting for the engine...");
    });
    if said {
        say(output, &format!("\r{ERASE_LINE}"));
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
    use std::thread;
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_way_out_can_be_set_and_a_wrong_one_changes_nothing() {
        assert_eq!(way_out(None), (WayOut::default(), None));
        let (chosen, problem) = way_out(Some("f12"));
        assert_eq!((chosen.shown().as_str(), problem), ("F12", None));

        let (chosen, problem) = way_out(Some("q"));
        assert_eq!(chosen, WayOut::default());
        let problem = problem.expect("a warning");
        assert!(problem.starts_with("leave_terminal: \"q\" is needed for typing."));
        assert!(
            problem.ends_with("Ctrl+q leads out until then."),
            "{problem}"
        );

        // It would be a part of what the user pastes.
        let (chosen, problem) = way_out(Some("ctrl+j"));
        assert_eq!(chosen, WayOut::default());
        assert!(problem.expect("a warning").contains("the same as"));
    }

    #[test]
    fn panes_that_could_not_be_saved_are_told_after_the_end() {
        let folder = tempfile::tempdir().expect("temp dir");
        let end = |file: PathBuf| {
            let (sender, _inputs) = channel();
            let keeper = Keeper::start(file, sender);
            keeper.keep("{}".into());
            let mut output = Vec::new();
            close(keeper, &mut output);
            String::from_utf8(output).expect("text")
        };

        let told = end(folder.path().join("missing").join("panes.json"));
        let expected = "Could not save your panes and tabs: entity not found. \
                        Next time, you may see older ones.\n";
        assert!(told.ends_with(expected), "{told}");

        let told = end(folder.path().join("panes.json"));
        assert!(!told.contains("Could not"), "{told}");
    }

    #[test]
    fn a_slow_end_says_what_it_waits_for() {
        let (sender, _inputs) = channel();
        let write = |_: &str| {
            thread::sleep(Duration::from_millis(1100));
            Ok(())
        };
        let keeper = Keeper::with(write, sender);
        keeper.keep("{}".into());
        let mut output = Vec::new();

        close(keeper, &mut output);

        let expected = format!("Saving your panes and tabs...\r{ERASE_LINE}");
        assert_eq!(String::from_utf8(output).expect("text"), expected);
        assert!(terminal::ends_on_ctrl_c(), "nobody has to wait");
    }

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

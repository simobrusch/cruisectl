//! The works with what this computer has for them.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::folders::{Beside, GitFolders};
use super::live::Live;
use super::sources::Now;
use super::{Host, ReadSettings};
use crate::agent::Runner;
use crate::config::{Config, explain};
use crate::engine::Engine;
use crate::engine::log::Hidden;
use crate::engine::works::{Folders, Outside, RealClock, Words};
use crate::paths::Paths;
use crate::ports::FewHands;

const NOT_YET: &str = "cruisectl can't hand a story to an agent yet.";

impl Host {
    /// Nothing begins by itself: only the works go on that the user has started.
    /// `hidden` has the logins that nobody else may read.
    pub fn of_computer(engine: &Engine, paths: &Paths, hidden: Hidden) -> Self {
        // One for all steps, since it knows the logins that they had.
        let runner = Arc::new(Runner::new(&paths.data_dir, environment()));
        let (file, flags) = (paths.config_file.clone(), paths.profile.flags());
        let settings = settings_in(file, flags);
        let folders = GitFolders::new(&paths.data_dir, runner.clone(), settings.clone());
        let folders = Arc::new(Beside::new(folders));
        let live = Live::new(folders.clone(), runner.clone(), &paths.data_dir);
        let folders: Arc<dyn Folders> = folders;
        let book = Arc::new(engine.book());
        let ports = engine.ports();
        let script = Words {
            sources: Arc::new(Now::new(engine, settings.clone())),
            folders: folders.clone(),
            book: book.clone(),
            github: ports.github.clone(),
            clock: Arc::new(RealClock),
            hidden,
        };
        let outside = Outside {
            runner: runner.clone(),
            folders,
            github: ports.github.clone(),
            hands: Arc::new(FewHands::new(ports.hands.clone())),
            clock: Arc::new(RealClock),
            script: Arc::new(script),
            book,
        };
        let host = Self::new(outside, runner, settings);
        host.closed(NOT_YET).with_live(live)
    }
}

/// If settings are gone that were there once, the usual ones must not count: those of the
/// user can be stricter.
fn settings_in(file: PathBuf, flags: String) -> ReadSettings {
    let were_there = AtomicBool::default();
    Arc::new(move |are_there| match Config::load_if_there(&file) {
        Ok(Some(config)) => {
            were_there.store(true, Ordering::Relaxed);
            Ok(config)
        }
        Ok(None) if are_there || were_there.load(Ordering::Relaxed) => {
            let file = file.display();
            Err(format!(
                "{file} is gone. Put it back, or run: cruisectl setup{flags}"
            ))
        }
        Ok(None) => Ok(Config::default()),
        Err(problems) => {
            were_there.store(true, Ordering::Relaxed);
            Err(explain(&file, &problems, &flags))
        }
    })
}

/// What isn't text is nothing that an agent needs.
fn environment() -> Vec<(String, String)> {
    let all = std::env::vars_os();
    all.filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .collect()
}

#[cfg(test)]
mod tests;

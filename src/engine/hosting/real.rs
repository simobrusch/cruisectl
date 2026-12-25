//! The works with what this computer has for them.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::folders::GitFolders;
use super::unbuilt::Unbuilt;
use super::{Host, ReadSettings};
use crate::agent::Runner;
use crate::config::{Config, explain};
use crate::engine::Engine;
use crate::engine::works::{Outside, RealClock};
use crate::paths::Paths;
use crate::ports::FewHands;

const NOT_YET: &str = "cruisectl can't hand a story to an agent yet.";

impl Host {
    /// Nothing begins by itself: only the works go on that the user has started.
    pub fn of_computer(engine: &Engine, paths: &Paths) -> Self {
        // One for all steps, since it knows the logins that they had.
        let runner = Arc::new(Runner::new(&paths.data_dir, environment()));
        let (file, flags) = (paths.config_file.clone(), paths.profile.flags());
        let settings = settings_in(file, flags, engine.has_open_works());
        let folders = GitFolders::new(&paths.data_dir, runner.clone(), settings.clone());
        let ports = engine.ports();
        let outside = Outside {
            runner: runner.clone(),
            folders: Arc::new(folders),
            github: ports.github.clone(),
            hands: Arc::new(FewHands::new(ports.hands.clone())),
            clock: Arc::new(RealClock),
            script: Arc::new(Unbuilt),
            book: Arc::new(engine.book()),
        };
        Self::new(outside, runner, settings).closed(NOT_YET)
    }
}

/// `were_there` is whether the user surely had settings before. If they are gone, the
/// usual ones must not count: those of the user can be stricter.
fn settings_in(file: PathBuf, flags: String, were_there: bool) -> ReadSettings {
    let were_there = AtomicBool::new(were_there);
    Arc::new(move || match Config::load_if_there(&file) {
        Ok(Some(config)) => {
            were_there.store(true, Ordering::Relaxed);
            Ok(config)
        }
        Ok(None) if were_there.load(Ordering::Relaxed) => {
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

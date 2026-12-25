//! The works with what this computer has for them.

use std::sync::Arc;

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
        let ports = engine.ports();
        let unbuilt = Arc::new(Unbuilt);
        let outside = Outside {
            runner: runner.clone(),
            folders: unbuilt.clone(),
            github: ports.github.clone(),
            hands: Arc::new(FewHands::new(ports.hands.clone())),
            clock: Arc::new(RealClock),
            script: unbuilt,
            book: Arc::new(engine.book()),
        };
        let (file, flags) = (paths.config_file.clone(), paths.profile.flags());
        let settings: ReadSettings = Arc::new(move || {
            if file.exists() {
                let config = Config::load(&file);
                config.map_err(|problems| explain(&file, &problems, &flags))
            } else {
                Ok(Config::default())
            }
        });
        Self::new(outside, runner, settings).closed(NOT_YET)
    }
}

/// What isn't text is nothing that an agent needs.
fn environment() -> Vec<(String, String)> {
    let all = std::env::vars_os();
    all.filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .collect()
}

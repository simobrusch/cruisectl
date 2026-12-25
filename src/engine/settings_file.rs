//! The settings file, for those who look at it again and again on the thread of the
//! engine.

use std::path::PathBuf;
use std::time::Duration;

use super::blocking::{NoAnswer, Repeated};
use super::text::SLOW_DISK;
use crate::config::{Config, explain};
use crate::ports::PortError;

/// The engine does nothing else meanwhile, but only once if a disk hangs.
const LIMIT: Duration = Duration::from_secs(2);

type Found = Result<Config, PortError>;

pub struct SettingsFile {
    file: PathBuf,
    /// The profile as an option for the commands in messages, or empty.
    flags: String,
    calls: Repeated<Found>,
}

impl SettingsFile {
    pub fn new(file: PathBuf, flags: &str) -> Self {
        Self {
            file,
            flags: flags.into(),
            calls: Repeated::default(),
        }
    }

    /// Reads it anew. To look at the folders of the repos is up to `finish`, since they
    /// can be on a disk that is gone. Without a file, there are the usual settings.
    pub fn read(&self, finish: fn(Config) -> Config) -> Result<Found, NoAnswer> {
        let (file, flags) = (self.file.clone(), self.flags.clone());
        self.calls.within(LIMIT, move || {
            let config = Config::load_if_there(&file)
                .map_err(|problems| PortError::Refused(explain(&file, &problems, &flags)))?;
            Ok(finish(config.unwrap_or_default()))
        })
    }
}

/// For those who can't go on with what was read before.
pub fn too_slow(_: NoAnswer) -> PortError {
    PortError::Refused(SLOW_DISK.into())
}

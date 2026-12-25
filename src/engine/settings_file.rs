//! The settings file, for those who look at it again and again.

use std::path::PathBuf;
use std::time::Duration;

use super::blocking::{NoAnswer, Repeated};
use super::text::SLOW_DISK;
use crate::config::{Config, explain};
use crate::ports::PortError;

/// How long the engine waits on its own thread, on which it does nothing else meanwhile.
/// Nobody notices that, and mostly it's enough.
pub const SOON: Duration = Duration::from_millis(200);
/// For the start of the engine, when nobody can want anything yet, and for others who wait
/// on a thread of their own.
const PATIENCE: Duration = Duration::from_secs(2);

type Found = Result<Config, PortError>;

/// Why somebody looks at the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// The engine starts.
    First,
    /// They may be other ones by now. If the disk is slow, the settings of a moment ago do
    /// as well.
    Again,
    /// The user has just changed them.
    Changed,
    /// Only those of now will do. Don't ask on the thread of the engine.
    Strict,
}

pub struct SettingsFile {
    file: PathBuf,
    /// The profile as an option for the commands in messages, or empty.
    flags: String,
    calls: Repeated<Found>,
    /// Apart from the others, which must not wait for these.
    strict: Repeated<Found>,
    soon: Duration,
}

impl SettingsFile {
    pub fn new(file: PathBuf, flags: &str) -> Self {
        Self {
            file,
            flags: flags.into(),
            calls: Repeated::default(),
            strict: Repeated::default(),
            soon: SOON,
        }
    }

    /// For a computer that is busy with other tests.
    #[cfg(test)]
    pub fn waiting(self, soon: Duration) -> Self {
        Self { soon, ..self }
    }

    /// To look at the folders of the repos is up to `finish`, since they can be on a disk
    /// that is slow or gone. Without a file, there are the usual settings.
    pub fn read(&self, look: Look, finish: fn(Config) -> Config) -> Result<Found, NoAnswer> {
        let (file, flags) = (self.file.clone(), self.flags.clone());
        let read = move || {
            let config = Config::load_if_there(&file)
                .map_err(|problems| PortError::Refused(explain(&file, &problems, &flags)))?;
            Ok(finish(config.unwrap_or_default()))
        };
        match look {
            Look::First => self.calls.within(PATIENCE, read),
            Look::Again => self.calls.lately(self.soon, read),
            Look::Changed => self.calls.within(self.soon, read),
            Look::Strict => self.strict.within(PATIENCE, read),
        }
    }
}

/// For those who can't go on with what was read before.
pub fn too_slow(_: NoAnswer) -> PortError {
    PortError::Refused(SLOW_DISK.into())
}

#[cfg(test)]
mod tests {
    use std::convert::identity;
    use std::thread::sleep;

    use tempfile::TempDir;

    use super::*;
    use crate::engine::blocking::tests::slow_down;

    #[test]
    fn after_a_change_the_settings_of_before_do_not_count() {
        let folder = TempDir::new().expect("tempdir");
        let file = folder.path().join("config.toml");
        slow_down(&file, Duration::from_millis(200), "");
        let settings = SettingsFile::new(file, "").waiting(Duration::from_millis(50));
        // Each look begins a read, and this one has the answer to an earlier one.
        while settings.read(Look::Again, identity).is_err() {
            sleep(Duration::from_millis(20));
        }
        sleep(Duration::from_millis(600));

        assert!(settings.read(Look::Changed, identity).is_err());
    }
}

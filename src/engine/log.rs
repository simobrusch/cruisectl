//! The engine's log: one file per day, the last seven days, without tokens.

use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use tracing::Level;

use crate::secrets::{Secret, redact};

const KEPT_FILES: usize = 7;
const PREFIX: &str = "engine-";
const SUFFIX: &str = ".log";
/// How much of the end of a log is worth showing.
const TAIL_BYTES: u64 = 4096;
const TAIL_LINES: usize = 10;

/// What the log blacks out. Clones share the same list, so that a token which
/// turns up later can be added before anyone uses it.
#[derive(Clone, Debug, Default)]
pub struct Hidden(Arc<Mutex<Vec<Secret>>>);

impl Hidden {
    /// Nothing is ever taken away, since an old token may still be valid.
    pub fn add(&self, forms: Vec<Secret>) {
        let mut hidden = self.list();
        for form in forms {
            if hidden.iter().all(|known| known.expose() != form.expose()) {
                hidden.push(form);
            }
        }
    }

    pub(super) fn redact(&self, text: &str) -> String {
        redact(text, &self.list())
    }

    fn list(&self) -> MutexGuard<'_, Vec<Secret>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Sends everything the program logs from now on to files in `folder`, which
/// must exist.
pub fn start(folder: &Path, hidden: Hidden) -> io::Result<()> {
    let log = DailyLog::open(folder, hidden, today)?;
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_target(false)
        .with_max_level(Level::INFO)
        .with_writer(Mutex::new(log))
        .finish();
    // This only fails if the process has a log already, which then stays.
    let _ = tracing::subscriber::set_global_default(subscriber);
    Ok(())
}

/// The days of the files and the times in the lines are both in UTC.
fn today() -> Date {
    TimeZone::UTC.to_datetime(Timestamp::now()).date()
}

struct DailyLog {
    folder: PathBuf,
    hidden: Hidden,
    today: fn() -> Date,
    day: Date,
    file: File,
}

impl DailyLog {
    fn open(folder: &Path, hidden: Hidden, today: fn() -> Date) -> io::Result<Self> {
        let day = today();
        let file = open_day(folder, day)?;
        Ok(Self {
            folder: folder.to_path_buf(),
            hidden,
            today,
            day,
            file,
        })
    }
}

impl Write for DailyLog {
    /// Gets whole entries, so that no token is split between two calls.
    fn write(&mut self, entry: &[u8]) -> io::Result<usize> {
        let day = (self.today)();
        // If the new file cannot be opened, the old one goes on, and the next
        // entry tries again.
        if day != self.day
            && let Ok(file) = open_day(&self.folder, day)
        {
            self.file = file;
            self.day = day;
        }
        let clean = self.hidden.redact(&String::from_utf8_lossy(entry));
        self.file.write_all(clean.as_bytes())?;
        Ok(entry.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// Opens the file of this day and removes the oldest ones.
fn open_day(folder: &Path, day: Date) -> io::Result<File> {
    let mut file = OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(folder.join(format!("{PREFIX}{day}{SUFFIX}")))?;
    file.set_permissions(Permissions::from_mode(0o600))?;
    // Too many logs are better than none.
    if let Err(error) = delete_old(folder) {
        writeln!(file, "could not delete old logs: {}", error.kind())?;
    }
    Ok(file)
}

/// Tries all of them, and returns the last error.
fn delete_old(folder: &Path) -> io::Result<()> {
    let mut result = Ok(());
    for old in files(folder)?.iter().rev().skip(KEPT_FILES) {
        if let Err(error) = fs::remove_file(old) {
            result = Err(error);
        }
    }
    result
}

/// The log files, oldest first.
fn files(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        let day = name
            .to_str()
            .and_then(|name| name.strip_prefix(PREFIX)?.strip_suffix(SUFFIX));
        if day.is_some_and(|day| day.parse::<Date>().is_ok()) {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

/// The end of the log at one moment, to tell later what is new.
pub struct Mark {
    newest: Option<PathBuf>,
    length: u64,
}

impl Mark {
    pub fn now(folder: &Path) -> Self {
        let newest = files(folder).ok().and_then(|files| files.last().cloned());
        let length = newest.as_ref().and_then(|file| file.metadata().ok());
        Self {
            newest,
            length: length.map_or(0, |metadata| metadata.len()),
        }
    }

    /// The last lines that were written since, or nothing if there are none.
    pub fn new_lines(&self, folder: &Path) -> io::Result<String> {
        let Some(newest) = files(folder)?.pop() else {
            return Ok(String::new());
        };
        let known = if self.newest.as_ref() == Some(&newest) {
            self.length
        } else {
            0
        };
        let mut file = File::open(newest)?;
        let end = file.metadata()?.len();
        file.seek(SeekFrom::Start(known.max(end.saturating_sub(TAIL_BYTES))))?;
        let mut bytes = Vec::new();
        file.take(TAIL_BYTES).read_to_end(&mut bytes)?;
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        Ok(lines[lines.len().saturating_sub(TAIL_LINES)..].join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use jiff::civil::date;
    use tempfile::TempDir;

    use super::*;

    thread_local! {
        static DAY: Cell<i8> = const { Cell::new(1) };
    }

    fn test_day() -> Date {
        date(2026, 12, DAY.get())
    }

    fn open(folder: &TempDir) -> DailyLog {
        DailyLog::open(folder.path(), Hidden::default(), test_day).expect("should open")
    }

    fn names(folder: &TempDir) -> Vec<String> {
        let files = files(folder.path()).expect("should list");
        let name = |file: &PathBuf| Some(file.file_name()?.to_str()?.to_string());
        files.iter().filter_map(name).collect()
    }

    #[test]
    fn every_day_gets_a_private_file_and_seven_are_kept() {
        let folder = TempDir::new().expect("temp dir");
        let other = folder.path().join("engine-notes.log");
        fs::write(&other, "mine").expect("write");
        let mut log = open(&folder);

        for day in 1..=9 {
            DAY.set(day);
            writeln!(log, "day {day}").expect("should write");
        }

        let names = names(&folder);
        assert_eq!(names.len(), 7, "{names:?}");
        assert_eq!(names[0], "engine-2026-12-03.log");
        let last = folder.path().join(&names[6]);
        assert_eq!(fs::read_to_string(&last).expect("read"), "day 9\n");
        let mode = last.metadata().expect("metadata").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(other.exists(), "other files stay");
    }

    #[test]
    fn a_log_that_cannot_be_deleted_stops_nothing() {
        let folder = TempDir::new().expect("temp dir");
        // Folders cannot be deleted like files.
        for day in 1..=3 {
            let name = format!("engine-2026-11-0{day}.log");
            fs::create_dir(folder.path().join(name)).expect("create");
        }
        let mut log = open(&folder);

        for day in 1..=9 {
            DAY.set(day);
            writeln!(log, "day {day}").expect("should write");
        }

        let names = names(&folder);
        assert_eq!(names.len(), 3 + 7, "the others are deleted: {names:?}");
        let text = fs::read_to_string(folder.path().join(&names[9])).expect("read");
        assert!(text.starts_with("could not delete old logs: "), "{text}");
        assert!(text.ends_with("day 9\n"), "{text}");
    }

    #[test]
    fn the_old_file_goes_on_until_the_new_one_can_be_opened() {
        let folder = TempDir::new().expect("temp dir");
        let first = folder.path().join("engine-2026-12-01.log");
        let second = folder.path().join("engine-2026-12-02.log");
        let mut log = open(&folder);
        fs::create_dir(&second).expect("create");
        DAY.set(2);

        writeln!(log, "blocked").expect("should write");
        fs::remove_dir(&second).expect("remove");
        writeln!(log, "free").expect("should write");

        assert_eq!(fs::read_to_string(first).expect("read"), "blocked\n");
        assert_eq!(fs::read_to_string(second).expect("read"), "free\n");
    }

    #[test]
    fn a_restart_adds_to_the_file_and_makes_it_private() {
        let folder = TempDir::new().expect("temp dir");
        let file = folder.path().join("engine-2026-12-01.log");
        fs::write(&file, "before\n").expect("write");
        fs::set_permissions(&file, Permissions::from_mode(0o644)).expect("chmod");

        writeln!(open(&folder), "after").expect("should write");

        assert_eq!(fs::read_to_string(&file).expect("read"), "before\nafter\n");
        let mode = file.metadata().expect("metadata").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn tokens_are_blacked_out() {
        let folder = TempDir::new().expect("temp dir");
        let hidden = Hidden::default();
        hidden.add(vec![Secret::new("abc123")]);
        let mut log = DailyLog::open(folder.path(), hidden.clone(), test_day).expect("should open");

        log.write_all(b"login with abc123 failed\n").expect("write");
        // As after a new login while the engine runs.
        hidden.add(vec![Secret::new("new-one"), Secret::new("abc123")]);
        log.write_all(b"abc123, new-one\n").expect("write");

        let file = folder.path().join("engine-2026-12-01.log");
        let text = fs::read_to_string(file).expect("read");
        assert_eq!(text, "login with *** failed\n***, ***\n");
        assert_eq!(hidden.list().len(), 2);
    }

    #[test]
    fn a_mark_shows_only_what_is_new() {
        let folder = TempDir::new().expect("temp dir");
        let nothing = Mark::now(folder.path());
        assert_eq!(nothing.new_lines(folder.path()).expect("read"), "");
        let mut log = open(&folder);
        writeln!(log, "old").expect("write");
        let mark = Mark::now(folder.path());

        for number in 1..=12 {
            writeln!(log, "line {number}").expect("write");
        }

        let new = mark.new_lines(folder.path()).expect("read");
        assert!(new.starts_with("line 3\n"), "{new}");
        assert!(new.ends_with("line 12"), "{new}");
        DAY.set(2);
        writeln!(log, "tomorrow").expect("write");
        assert_eq!(mark.new_lines(folder.path()).expect("read"), "tomorrow");
        assert_eq!(nothing.new_lines(folder.path()).expect("read"), "tomorrow");
    }
}

//! Whether a program gets on: its text is another one, or a file is.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::terminal::View;

const MAX_TIME: Duration = Duration::from_secs(5);

/// Stands for the text of a view. Only its letters count, since clocks, counters
/// and turning signs also change while nothing happens.
pub fn fingerprint(view: &View, history: usize) -> u64 {
    let mut hasher = DefaultHasher::new();
    history.hash(&mut hasher);
    for row in &view.rows {
        for run in &row.runs {
            let letters = run.text.chars().filter(|c| c.is_alphabetic());
            letters.for_each(|letter| letter.hash(&mut hasher));
        }
        // Otherwise a text that moves by a row would look the same.
        '\n'.hash(&mut hasher);
    }
    hasher.finish()
}

/// What a look at a folder found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    News,
    Nothing,
    /// There is too much to look at, so nobody can tell.
    TooMuch,
}

/// Whether something in the folder is newer than this. The look goes through no
/// more than `most` files and folders.
pub fn look_for_news(folder: &Path, since: SystemTime, most: usize) -> Found {
    let start = Instant::now();
    let mut seen = 0;
    let mut folders: Vec<PathBuf> = vec![folder.into()];
    while let Some(folder) = folders.pop() {
        // Of a folder that can't be read, nobody can tell.
        let Ok(entries) = fs::read_dir(folder) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > most || start.elapsed() > MAX_TIME {
                return Found::TooMuch;
            }
            // Links are not followed, so this always ends.
            let Ok(data) = entry.metadata() else {
                continue;
            };
            if data.modified().is_ok_and(|changed| changed > since) {
                return Found::News;
            }
            if data.is_dir() {
                folders.push(entry.path());
            }
        }
    }
    Found::Nothing
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::{Screen, Size};

    fn of(text: &str) -> u64 {
        let size = Size {
            columns: 40,
            rows: 4,
        };
        let mut screen = Screen::new(size, 100);
        screen.feed(text.as_bytes());
        fingerprint(&screen.view(), screen.history_len())
    }

    #[test]
    fn only_other_letters_are_another_text() {
        let first = of("⠋ Building (12 s)");

        assert_eq!(first, of("\x1b[31m⠙ Building (13 s)"));
        assert_ne!(first, of("⠋ Testing (12 s)"));
        assert_ne!(of("a\r\nb"), of("ab"));
        assert_ne!(of(""), of("\n\n\n\n\n\n"), "lines went into the history");
    }

    #[test]
    fn a_new_file_is_found_in_every_folder_but_not_behind_a_link() {
        let (dir, other) = (
            tempfile::tempdir().expect("temp dir"),
            tempfile::tempdir().expect("temp dir"),
        );
        let inner = dir.path().join("a/b");
        fs::create_dir_all(&inner).expect("create");
        std::os::unix::fs::symlink(other.path(), inner.join("link")).expect("link");
        let now = SystemTime::now() + Duration::from_secs(10);
        let later = now + Duration::from_secs(10);
        let look = |since| look_for_news(dir.path(), since, 100);
        let write = |path: PathBuf| {
            let file = fs::File::create(path).expect("create");
            file.set_modified(later).expect("set the time");
        };

        assert_eq!(look(now), Found::Nothing);
        write(other.path().join("file"));
        assert_eq!(look(now), Found::Nothing);
        write(inner.join("file"));
        assert_eq!(look(now), Found::News);
        assert_eq!(look(later), Found::Nothing);
    }

    #[test]
    fn a_folder_that_is_gone_has_nothing_new() {
        let folder = Path::new("/no/such/folder");
        let found = look_for_news(folder, SystemTime::UNIX_EPOCH, 100);
        assert_eq!(found, Found::Nothing);
    }

    #[test]
    fn it_says_if_there_is_too_much_to_look_at() {
        let dir = tempfile::tempdir().expect("temp dir");
        for number in 0..3 {
            fs::write(dir.path().join(number.to_string()), "").expect("write");
        }
        let later = SystemTime::now() + Duration::from_secs(10);

        assert_eq!(look_for_news(dir.path(), later, 3), Found::Nothing);
        assert_eq!(look_for_news(dir.path(), later, 2), Found::TooMuch);
    }
}

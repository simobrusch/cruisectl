//! Keeps the arrangement of panes in a file, on a thread of its own: a slow disk
//! must not hold up the screen.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use super::inbox::Sender;
use super::terminal::Input;
use crate::files;

/// How long the last arrangement may take when the UI closes.
const PATIENCE: Duration = Duration::from_secs(1);
/// Far more than all the panes that there can be.
const MOST: u64 = 1024 * 1024;

/// The file with the arrangement, in the folder for data.
pub fn file_in(data_dir: &Path) -> PathBuf {
    data_dir.join("panes.json")
}

/// The arrangement of the last time, and `None` if there is none. If it can't be
/// read, the text is empty, which stands for a damaged one.
pub fn read(file: &Path) -> Option<String> {
    let text = File::open(file).and_then(|file| {
        let mut text = String::new();
        // One more shows that it is too long.
        file.take(MOST + 1).read_to_string(&mut text)?;
        Ok(text)
    });
    match text {
        Ok(text) if text.len() as u64 > MOST => Some(String::new()),
        Ok(text) => Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(_) => Some(String::new()),
    }
}

/// Writes what it gets. Of several that wait, only the newest counts.
pub struct Keeper {
    texts: mpsc::Sender<String>,
    /// Closed once the thread has ended.
    ended: mpsc::Receiver<()>,
    patience: Duration,
}

impl Keeper {
    /// `inputs` hears of the first failure.
    pub fn start(file: PathBuf, inputs: Sender) -> Self {
        let (texts, to_keep) = mpsc::channel::<String>();
        let (end, ended) = mpsc::channel();
        thread::spawn(move || {
            let _end: mpsc::Sender<()> = end;
            let mut has_failed = false;
            while let Ok(text) = to_keep.recv() {
                let text = to_keep.try_iter().last().unwrap_or(text);
                let Err(error) = files::replace(&file, text) else {
                    has_failed = false;
                    continue;
                };
                if !std::mem::replace(&mut has_failed, true) {
                    // If the UI has closed, nobody needs to know.
                    let _ = inputs.send(Input::NotKept(error.kind().to_string()));
                }
            }
        });
        Self {
            texts,
            ended,
            patience: PATIENCE,
        }
    }

    /// Never blocks.
    pub fn keep(&self, text: String) {
        // The thread only ends early by a panic, which ends the program.
        let _ = self.texts.send(text);
    }

    /// Lets the last arrangement reach the disk.
    pub fn close(self) {
        drop(self.texts);
        let _ = self.ended.recv_timeout(self.patience);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::inbox::channel;

    const SOON: Duration = Duration::from_secs(10);

    /// A busy disk can take longer than a user would wait.
    fn patient(file: PathBuf, inputs: Sender) -> Keeper {
        let mut keeper = Keeper::start(file, inputs);
        keeper.patience *= 60;
        keeper
    }

    #[test]
    fn the_newest_arrangement_is_in_the_file_in_the_end() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = file_in(folder.path());
        assert_eq!(read(&file), None);
        let (sender, _inputs) = channel();
        let keeper = patient(file.clone(), sender);
        (0..50).for_each(|number| keeper.keep(number.to_string()));
        keeper.close();
        assert_eq!(read(&file).as_deref(), Some("49"));
    }

    #[test]
    fn a_failure_is_told_once() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("missing").join("panes.json");
        let (sender, inputs) = channel();
        let keeper = patient(file, sender);
        keeper.keep("one".into());
        let told = inputs.recv_timeout(SOON).expect("a failure");
        assert!(matches!(told, Input::NotKept(_)), "{told:?}");
        keeper.keep("two".into());
        keeper.close();
        assert!(inputs.try_iter().next().is_none());
    }

    #[test]
    fn what_cannot_be_read_counts_as_damaged() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = file_in(folder.path());
        std::fs::write(&file, [0xff, 0xfe]).expect("write");
        assert_eq!(read(&file).as_deref(), Some(""));
        let long = usize::try_from(MOST + 1).expect("small");
        std::fs::write(&file, "x".repeat(long)).expect("write");
        assert_eq!(read(&file).as_deref(), Some(""));
        std::fs::remove_file(&file).expect("remove");
        std::fs::create_dir(&file).expect("a folder");
        assert_eq!(read(&file).as_deref(), Some(""));
    }
}

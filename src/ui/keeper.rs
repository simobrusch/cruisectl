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

/// When the user hears that closing takes longer.
const NOTICEABLE: Duration = Duration::from_secs(1);
/// How long the last arrangement may take when the UI closes. After that the user
/// gets the shell back, even if the disk never answers.
const PATIENCE: Duration = Duration::from_secs(10);
const TOO_SLOW: &str = "the disk takes too long";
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
    /// Gets how the last write went, once all are done.
    ended: mpsc::Receiver<Result<(), String>>,
    patience: Duration,
}

impl Keeper {
    /// `inputs` hears of the first failure.
    pub fn start(file: PathBuf, inputs: Sender) -> Self {
        Self::with(move |text| files::replace(&file, text), inputs)
    }

    /// Writes in another way than to a file.
    pub(crate) fn with(
        mut write: impl FnMut(String) -> io::Result<()> + Send + 'static,
        inputs: Sender,
    ) -> Self {
        let (texts, to_keep) = mpsc::channel::<String>();
        let (end, ended) = mpsc::channel();
        thread::spawn(move || {
            let mut last = Ok(());
            while let Ok(text) = to_keep.recv() {
                let text = to_keep.try_iter().last().unwrap_or(text);
                let written = write(text).map_err(|error| error.kind().to_string());
                if let (Ok(()), Err(why)) = (&last, &written) {
                    // If the UI has closed, nobody needs to know.
                    let _ = inputs.send(Input::NotKept(why.clone()));
                }
                last = written;
            }
            let _ = end.send(last);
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

    /// Lets the last arrangement reach the disk, and says why if it doesn't.
    /// `on_wait` is called if that takes long.
    pub fn close(self, on_wait: impl FnOnce()) -> Result<(), String> {
        drop(self.texts);
        let soon = self.ended.recv_timeout(NOTICEABLE.min(self.patience));
        let kept = soon.or_else(|_| {
            on_wait();
            self.ended
                .recv_timeout(self.patience.saturating_sub(NOTICEABLE))
        });
        kept.unwrap_or_else(|_| Err(TOO_SLOW.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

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
        assert_eq!(keeper.close(|| {}), Ok(()));
        assert_eq!(read(&file).as_deref(), Some("49"));
    }

    #[test]
    fn a_failure_is_told_once_and_again_when_closing() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("missing").join("panes.json");
        let (sender, inputs) = channel();
        let keeper = patient(file, sender);
        keeper.keep("one".into());
        let told = inputs.recv_timeout(SOON).expect("a failure");
        assert!(matches!(told, Input::NotKept(_)), "{told:?}");
        keeper.keep("two".into());
        assert_eq!(keeper.close(|| {}), Err("entity not found".to_string()));
        assert!(inputs.try_iter().next().is_none());
    }

    #[test]
    fn a_failure_is_over_once_a_later_arrangement_is_kept() {
        let folder = tempfile::tempdir().expect("a folder");
        let place = folder.path().join("later");
        let file = file_in(&place);
        let (sender, inputs) = channel();
        let keeper = patient(file.clone(), sender);
        keeper.keep("one".into());
        inputs.recv_timeout(SOON).expect("a failure");
        std::fs::create_dir(&place).expect("a folder");
        keeper.keep("two".into());
        assert_eq!(keeper.close(|| {}), Ok(()));
        assert_eq!(read(&file).as_deref(), Some("two"));
    }

    /// Writes nothing before the other end sends something or is gone.
    fn stuck() -> (Keeper, mpsc::Sender<()>) {
        let (go_on, wait) = mpsc::channel();
        let write = move |_| {
            let _ = wait.recv();
            Ok(())
        };
        let (sender, _inputs) = channel();
        let keeper = Keeper::with(write, sender);
        keeper.keep("one".into());
        (keeper, go_on)
    }

    #[test]
    fn a_slow_disk_gets_more_time_and_the_user_hears_of_it() {
        let (keeper, go_on) = stuck();
        let kept = keeper.close(|| go_on.send(()).expect("still waits"));
        assert_eq!(kept, Ok(()));
    }

    #[test]
    fn a_disk_that_never_answers_does_not_keep_the_window_open() {
        let (mut keeper, _go_on) = stuck();
        keeper.patience = Duration::from_millis(50);
        let begin = Instant::now();
        assert_eq!(keeper.close(|| {}), Err(TOO_SLOW.to_string()));
        assert!(begin.elapsed() < SOON);
        assert!(PATIENCE <= Duration::from_secs(10), "nobody waits longer");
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

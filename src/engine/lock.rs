//! One engine per database: a lock next to it, which also names the socket.

use std::ffi::OsString;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{FileExt, FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use uuid::Uuid;

/// Someone who asks for the holder has the lock for a moment, so one try is
/// not enough.
const TRIES: u32 = 10;
const TRY_PAUSE: Duration = Duration::from_millis(20);
/// Longer than a run and any socket path.
const READ_LIMIT: usize = 4096;

#[derive(Debug, thiserror::Error)]
pub enum LockError {
    #[error(
        "This folder's file system does not support locks: {}. \
         Set XDG_DATA_HOME to a folder on a local disk.",
        .0.display()
    )]
    Unsupported(PathBuf),
    #[error("Could not use {}: {source}. Check the folder and its permissions.", path.display())]
    File { path: PathBuf, source: io::Error },
}

impl LockError {
    fn new(path: &Path, source: io::Error) -> Self {
        let no_locks = rustix::io::Errno::NOLCK.raw_os_error();
        let is_unsupported = source.kind() == io::ErrorKind::Unsupported;
        if is_unsupported || source.raw_os_error() == Some(no_locks) {
            return Self::Unsupported(path.parent().unwrap_or(path).to_path_buf());
        }
        let path = path.to_path_buf();
        Self::File { path, source }
    }
}

/// The system drops the lock when the process ends, however it ends. Programs
/// that the engine starts do not inherit the file.
#[derive(Debug)]
pub struct Lock {
    file: File,
    run: Uuid,
}

impl Lock {
    /// Returns `None` if another engine holds it. Blocks for a moment then.
    pub fn take(path: &Path) -> Result<Option<Self>, LockError> {
        Self::try_take(path).map_err(|error| LockError::new(path, error))
    }

    fn try_take(path: &Path) -> io::Result<Option<Self>> {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(false).mode(0o600);
        let file = options.open(path)?;
        for _ in 0..TRIES {
            match file.try_lock() {
                Ok(()) => {
                    let run = Uuid::new_v4();
                    let lock = Self { file, run };
                    lock.write(b"")?;
                    return Ok(Some(lock));
                }
                Err(TryLockError::WouldBlock) => sleep(TRY_PAUSE),
                Err(TryLockError::Error(error)) => return Err(error),
            }
        }
        Ok(None)
    }

    /// Tells everyone where to find this engine from now on.
    pub fn announce(&self, socket: &Path) -> io::Result<()> {
        // The line end shows that the path is complete.
        self.write(&[socket.as_os_str().as_bytes(), b"\n"].concat())
    }

    /// Writes the run and the given rest. What was there goes first, so that a
    /// reader in between finds too little, but never old and new together.
    fn write(&self, rest: &[u8]) -> io::Result<()> {
        self.file.set_len(0)?;
        let text = [self.run.to_string().as_bytes(), b"\n", rest].concat();
        self.file.write_all_at(&text, 0)
    }
}

/// The engine that holds the lock.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Holder {
    /// Differs for every start. Unknown for a moment while the file changes.
    pub run: Option<Uuid>,
    /// Missing while the engine starts, stops or moves its socket.
    pub socket: Option<PathBuf>,
    /// Whether it has never named a socket so far.
    pub is_starting: bool,
}

/// Finds the running engine, from whatever environment it was started.
pub fn holder(path: &Path) -> Result<Option<Holder>, LockError> {
    look(path).map_err(|error| LockError::new(path, error))
}

fn look(path: &Path) -> io::Result<Option<Holder>> {
    let file = match File::open(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        file => file?,
    };
    match file.try_lock_shared() {
        Ok(()) => return Ok(None),
        Err(TryLockError::WouldBlock) => {}
        Err(TryLockError::Error(error)) => return Err(error),
    }
    // In one go, so that the file does not change between two reads.
    let mut text = vec![0; READ_LIMIT];
    let length = file.read_at(&mut text, 0)?;
    Ok(Some(parse(&text[..length])))
}

/// Trusts nothing: anyone may have written the file.
fn parse(text: &[u8]) -> Holder {
    let mut parts = text.splitn(2, |byte| *byte == b'\n');
    let run = parts.next().and_then(|run| Uuid::try_parse_ascii(run).ok());
    let rest = parts.next();
    let socket = rest
        .and_then(|rest| rest.strip_suffix(b"\n"))
        .map(|path| PathBuf::from(OsString::from_vec(path.to_vec())))
        .filter(|path| run.is_some() && is_own_socket(path));
    Holder {
        run,
        socket,
        is_starting: run.is_some() && rest == Some(b""),
    }
}

fn is_own_socket(path: &Path) -> bool {
    let user = rustix::process::getuid().as_raw();
    path.is_absolute()
        && path
            .symlink_metadata()
            .is_ok_and(|file| file.file_type().is_socket() && file.uid() == user)
}

/// A program that another test starts right now has a copy of the lock until it
/// really runs, so a lock can seem held for a moment longer.
#[cfg(test)]
pub fn wait_until_free(path: &Path) {
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while holder(path).expect("should look").is_some() {
        assert!(std::time::Instant::now() < end, "the lock is still held");
        sleep(Duration::from_millis(1));
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::os::unix::net::UnixListener;
    use std::process::{Command, Stdio};

    use tempfile::TempDir;

    use super::*;

    fn take(path: &Path) -> Option<Lock> {
        Lock::take(path).expect("should try")
    }

    fn found(path: &Path) -> Holder {
        holder(path).expect("should look").expect("held")
    }

    fn bind(path: &Path) -> UnixListener {
        UnixListener::bind(path).expect("bind")
    }

    #[test]
    fn a_started_program_does_not_keep_the_lock() {
        let folder = TempDir::new().expect("temp dir");
        let path = folder.path().join("engine.lock");
        let held = take(&path);
        // Runs until its input is closed.
        let mut child = Command::new("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .expect("should start");

        let second = take(&path);
        drop(held);
        let third = take(&path);

        drop(child.stdin.take());
        child.wait().expect("should end");
        assert!(second.is_none());
        assert!(third.is_some());
    }

    #[test]
    fn the_holder_is_found_while_it_holds_the_lock() {
        let folder = TempDir::new().expect("temp dir");
        let path = folder.path().join("engine.lock");
        let socket = folder.path().join("a socket");
        let _listener = bind(&socket);
        assert_eq!(holder(&path).expect("should look"), None, "no file yet");

        let lock = take(&path).expect("free");
        let starting = found(&path);
        lock.announce(&socket).expect("should write");
        let running = found(&path);

        assert_eq!((starting.run, starting.socket), (Some(lock.run), None));
        assert_eq!(running.run, Some(lock.run));
        assert_eq!(running.socket, Some(socket));
        // The path in the file is out of date now.
        drop(lock);
        wait_until_free(&path);
        let next = take(&path).expect("free");
        assert_ne!(Some(next.run), running.run);
        assert_eq!(found(&path).socket, None, "nothing old is left");
    }

    #[test]
    fn an_engine_is_starting_until_it_names_a_socket() {
        let folder = TempDir::new().expect("temp dir");
        let path = folder.path().join("engine.lock");
        let socket = folder.path().join("sock");
        let listener = bind(&socket);
        let lock = take(&path).expect("free");
        assert!(found(&path).is_starting);

        lock.announce(&socket).expect("should write");
        assert!(!found(&path).is_starting, "it runs");

        drop(listener);
        fs::remove_file(&socket).expect("remove");
        assert_eq!(found(&path).socket, None);
        assert!(!found(&path).is_starting, "it stops");

        // As for a moment while the file changes, or of somebody else.
        for text in ["", "\n", "nobody\n", &lock.run.to_string()] {
            fs::write(&path, text).expect("write");
            assert!(!found(&path).is_starting, "{text:?}");
        }
    }

    #[test]
    fn a_new_path_leaves_nothing_of_the_old_one() {
        let folder = TempDir::new().expect("temp dir");
        let path = folder.path().join("engine.lock");
        let (short, long) = (folder.path().join("s"), folder.path().join("s-and-more"));
        let _listeners = (bind(&short), bind(&long));
        let lock = take(&path).expect("free");

        for socket in [&long, &short, &long] {
            lock.announce(socket).expect("should write");

            assert_eq!(found(&path).socket.as_ref(), Some(socket));
            let text = fs::read_to_string(&path).expect("read");
            assert_eq!(text, format!("{}\n{}\n", lock.run, socket.display()));
        }
    }

    #[test]
    fn only_a_run_and_a_whole_path_to_an_own_socket_are_used() {
        let folder = TempDir::new().expect("temp dir");
        let path = folder.path().join("engine.lock");
        let socket = folder.path().join("sock");
        let _listener = bind(&socket);
        let link = folder.path().join("link");
        symlink(&socket, &link).expect("link");
        let lock = take(&path).expect("free");
        let (run, socket, link) = (lock.run, socket.display(), link.display());

        let cases = [
            String::new(),
            run.to_string(),
            format!("{run}\n"),
            format!("{run}\n{socket}"),
            format!("{run}\n{link}\n"),
            format!("{run}\n{}\n", path.display()),
            format!("{run}\nengine.sock\n"),
            format!("{run}\n/missing\n"),
            format!("{run}\n{socket}\nmore\n"),
            format!("{socket}\n"),
            format!("nobody\n{socket}\n"),
            "\n".repeat(5000),
        ];

        for text in cases {
            fs::write(&path, &text).expect("write");
            assert_eq!(found(&path).socket, None, "{text:?}");
        }
    }

    #[test]
    fn a_file_system_without_locks_is_named_as_the_reason() {
        let path = Path::new("/net/alex/engine.lock");
        let text = |error| LockError::new(path, error).to_string();
        let unsupported = "This folder's file system does not support locks: /net/alex. \
            Set XDG_DATA_HOME to a folder on a local disk.";

        for error in [rustix::io::Errno::NOLCK, rustix::io::Errno::OPNOTSUPP] {
            assert_eq!(text(error.into()), unsupported);
        }
        let denied = text(io::ErrorKind::PermissionDenied.into());
        assert!(
            denied.ends_with("Check the folder and its permissions."),
            "{denied}"
        );
    }
}

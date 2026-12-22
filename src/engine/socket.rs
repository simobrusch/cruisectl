//! The socket of the engine, which stays reachable as long as it runs.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Display, Path, PathBuf};
use std::time::Duration;

use rustix::fs::{Mode, fchmod};
use tokio::net::{UnixListener, UnixSocket, UnixStream};
use tokio::time::{Instant, Interval, MissedTickBehavior, interval, sleep};

use super::lock::Lock;
use crate::paths::Paths;

/// How many clients may wait to be let in.
const BACKLOG: u32 = 128;
/// How soon a lost socket is noticed. Clients wait longer than this.
const CHECK_PAUSE: Duration = Duration::from_secs(1);
/// How long to try to make a lost socket again, and the longest pause.
const RESTORE_LIMIT: Duration = Duration::from_secs(10 * 60);
const RESTORE_PAUSE: Duration = Duration::from_secs(30);
/// The pause after a failed accept, such as when there are too many open files.
const ACCEPT_PAUSE: Duration = Duration::from_millis(200);

pub struct Socket<'a> {
    paths: &'a Paths,
    /// Names the socket for everyone who looks for the engine.
    lock: &'a Lock,
    file: SocketFile,
    checks: Interval,
}

struct SocketFile {
    path: PathBuf,
    listener: UnixListener,
    /// Tells this file from another one at the same path.
    id: FileId,
}

type FileId = (u64, u64);

impl<'a> Socket<'a> {
    /// Replaces the socket of an engine that was killed. Whoever holds the
    /// lock can be sure that no engine is using it.
    pub fn open(paths: &'a Paths, lock: &'a Lock) -> io::Result<Self> {
        let file = listen_somewhere(paths, lock)?;
        let mut checks = interval(CHECK_PAUSE);
        checks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Ok(Self {
            paths,
            lock,
            file,
            checks,
        })
    }

    /// The next connection of this user. If the socket was deleted or replaced,
    /// as at a logout, it is made again; the error is that this failed for long.
    pub async fn accept(&mut self) -> io::Result<UnixStream> {
        loop {
            tokio::select! {
                accepted = self.file.listener.accept() => match accepted {
                    Ok((stream, _)) if is_mine(&stream) => return Ok(stream),
                    Ok(_) => tracing::warn!("refused a connection of another user"),
                    Err(error) => {
                        tracing::warn!("could not accept a connection: {}", error.kind());
                        sleep(ACCEPT_PAUSE).await;
                    }
                },
                _ = self.checks.tick() => if !self.file.is_there() {
                    self.restore().await?;
                },
            }
        }
    }

    /// Tries for a while, with growing pauses.
    async fn restore(&mut self) -> io::Result<()> {
        let end = Instant::now() + RESTORE_LIMIT;
        let mut pause = CHECK_PAUSE;
        let mut is_first = true;
        loop {
            let error = match listen_somewhere(self.paths, self.lock) {
                Ok(file) => {
                    self.file = file;
                    tracing::warn!("the socket was gone and is now in {}", self.file.folder());
                    return Ok(());
                }
                Err(error) => error,
            };
            if Instant::now() >= end {
                return Err(error);
            }
            if is_first {
                let kind = error.kind();
                tracing::warn!("the socket is gone and could not be made again: {kind}");
            }
            is_first = false;
            sleep(pause).await;
            pause = (pause * 2).min(RESTORE_PAUSE);
        }
    }

    /// Stops listening and removes the file, unless it is no longer ours.
    pub fn close(self) {
        if self.file.is_there()
            && let Err(error) = fs::remove_file(&self.file.path)
        {
            tracing::warn!("could not remove the socket: {}", error.kind());
        }
    }
}

impl SocketFile {
    fn is_there(&self) -> bool {
        id_of(&self.path).is_ok_and(|id| id == self.id)
    }

    fn folder(&self) -> Display<'_> {
        self.path.parent().unwrap_or(&self.path).display()
    }
}

/// Listens in the runtime folder, or else in the first spare one that works,
/// and tells everyone. At a logout, systemd usually deletes the runtime folder
/// but lets the engine live, unless `KillUserProcesses=yes` is set.
fn listen_somewhere(paths: &Paths, lock: &Lock) -> io::Result<SocketFile> {
    let mut result = listen_in(&paths.runtime_dir, paths);
    for folder in &paths.spare_socket_dirs {
        if result.is_ok() {
            break;
        }
        // If nothing works, the runtime folder is the one to repair.
        result = listen_in(folder, paths).or(result);
    }
    let file = result?;
    lock.announce(&file.path)?;
    Ok(file)
}

fn listen_in(folder: &Path, paths: &Paths) -> io::Result<SocketFile> {
    paths.create_socket_dir(folder)?;
    let name = paths.socket.file_name().unwrap_or_default();
    listen(&folder.join(name))
}

fn id_of(path: &Path) -> io::Result<FileId> {
    let file = path.symlink_metadata()?;
    Ok((file.dev(), file.ino()))
}

fn listen(path: &Path) -> io::Result<SocketFile> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let socket = UnixSocket::new_stream()?;
    // On Linux the file gets the mode of the socket, so it is never open to
    // others, not even between this line and the next.
    fchmod(&socket, Mode::RUSR | Mode::WUSR)?;
    socket.bind(path)?;
    Ok(SocketFile {
        path: path.to_path_buf(),
        id: id_of(path)?,
        listener: socket.listen(BACKLOG)?,
    })
}

/// Whether the other side is a process of this user. The folder keeps others
/// out already; this is the second lock.
pub fn is_mine(stream: &UnixStream) -> bool {
    let peer = stream.peer_cred().map(|peer| peer.uid());
    is_user(peer, rustix::process::getuid().as_raw())
}

fn is_user(peer: io::Result<u32>, user: u32) -> bool {
    peer.is_ok_and(|peer| peer == user)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::sync::Mutex;

    use tempfile::TempDir;
    use tokio::time::timeout;

    use super::*;
    use crate::engine::lock::holder;
    use crate::paths::{Folders, Profile};

    fn paths(temp: &TempDir) -> Paths {
        let folders = Folders {
            config: temp.path().join("config"),
            data: temp.path().join("data"),
            runtime: Some(temp.path().join("run")),
            temp: temp.path().to_path_buf(),
        };
        let user = rustix::process::getuid().as_raw();
        let paths = Paths::in_folders(&folders, user, &Profile::default());
        paths.create_dirs().expect("folders");
        paths
    }

    fn lock(paths: &Paths) -> Lock {
        Lock::take(&paths.lock).expect("lock").expect("free")
    }

    fn announced(paths: &Paths) -> Option<PathBuf> {
        holder(&paths.lock)
            .expect("should look")
            .expect("held")
            .socket
    }

    /// Puts files where folders should be, so that nothing works there.
    fn block(folders: &[PathBuf]) {
        for folder in folders {
            fs::create_dir_all(folder.parent().expect("a parent")).expect("create");
            fs::write(folder, "in the way").expect("write");
        }
    }

    /// The paused clock jumps, so this limit costs no time.
    async fn accept(socket: &mut Socket<'_>) -> io::Result<UnixStream> {
        let accepted = timeout(2 * RESTORE_LIMIT, socket.accept()).await;
        accepted.expect("should not wait forever")
    }

    /// Tries until someone listens.
    async fn connect(path: &Path) {
        let trying = async {
            while UnixStream::connect(path).await.is_err() {
                sleep(Duration::from_millis(100)).await;
            }
        };
        let connected = timeout(2 * RESTORE_LIMIT, trying).await;
        connected.expect("someone should listen");
    }

    #[tokio::test]
    async fn it_is_private_from_the_start_and_replaces_a_stale_one() {
        let temp = TempDir::new().expect("temp dir");
        let paths = paths(&temp);
        let lock = lock(&paths);
        paths.create_socket_dir(&paths.runtime_dir).expect("folder");
        fs::write(&paths.socket, "left behind").expect("write");

        let socket = Socket::open(&paths, &lock).expect("should open");

        let mode = paths.socket.metadata().expect("there").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        socket.close();
        assert!(!paths.socket.exists());
    }

    #[tokio::test(start_paused = true)]
    async fn a_replaced_socket_is_made_again() {
        let temp = TempDir::new().expect("temp dir");
        let paths = paths(&temp);
        let lock = lock(&paths);
        let mut socket = Socket::open(&paths, &lock).expect("should open");
        fs::remove_file(&paths.socket).expect("remove");
        fs::write(&paths.socket, "something else").expect("write");

        let (accepted, ()) = tokio::join!(accept(&mut socket), connect(&paths.socket));

        assert!(accepted.is_ok(), "{accepted:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn it_moves_to_the_first_spare_folder_that_works() {
        let temp = TempDir::new().expect("temp dir");
        let paths = paths(&temp);
        let lock = lock(&paths);
        let mut socket = Socket::open(&paths, &lock).expect("should open");
        let [in_data, in_temp] = [0, 1].map(|at| paths.spare_socket_dirs[at].clone());
        fs::remove_dir_all(&paths.runtime_dir).expect("remove");
        block(&[paths.runtime_dir.clone(), in_data]);
        let name = paths.socket.file_name().expect("a name");
        let moved = in_temp.join(name);

        let (accepted, ()) = tokio::join!(accept(&mut socket), connect(&moved));

        assert!(accepted.is_ok(), "{accepted:?}");
        assert_eq!(announced(&paths).as_ref(), Some(&moved));
        let mode = |path: &Path| path.metadata().expect("there").permissions().mode() & 0o777;
        assert_eq!((mode(&moved), mode(&in_temp)), (0o600, 0o700));
        socket.close();
        assert!(!moved.exists());
    }

    #[tokio::test]
    async fn it_starts_in_a_spare_folder_if_the_runtime_folder_does_not_work() {
        let temp = TempDir::new().expect("temp dir");
        let paths = paths(&temp);
        let lock = lock(&paths);
        let elsewhere = temp.path().join("elsewhere");
        fs::create_dir(&elsewhere).expect("create");
        let above = paths.runtime_dir.parent().expect("a parent");
        fs::create_dir_all(above).expect("create");
        // A link could lead to a folder that others can open.
        symlink(&elsewhere, &paths.runtime_dir).expect("link");

        let _socket = Socket::open(&paths, &lock).expect("should open");

        let used = announced(&paths).expect("a socket");
        assert_eq!(used.parent(), Some(&*paths.spare_socket_dirs[0]));
        assert_eq!(fs::read_dir(&elsewhere).expect("list").count(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn it_keeps_trying_and_stays_where_it_got_to() {
        let temp = TempDir::new().expect("temp dir");
        let mut paths = paths(&temp);
        paths.spare_socket_dirs.truncate(1);
        let lock = lock(&paths);
        let mut socket = Socket::open(&paths, &lock).expect("should open");
        let spare = paths.spare_socket_dirs[0].clone();
        fs::remove_dir_all(&paths.runtime_dir).expect("remove");
        block(&[paths.runtime_dir.clone(), spare.clone()]);
        let moved = spare.join(paths.socket.file_name().expect("a name"));
        let unblock = async {
            sleep(Duration::from_secs(5 * 60)).await;
            fs::remove_file(&spare).expect("remove");
            connect(&moved).await;
        };
        let (accepted, ()) = tokio::join!(accept(&mut socket), unblock);
        assert!(accepted.is_ok(), "{accepted:?}");

        fs::remove_file(&paths.runtime_dir).expect("remove");
        let later = timeout(Duration::from_secs(60), socket.accept()).await;

        assert!(later.is_err(), "nobody connects");
        assert_eq!(announced(&paths), Some(moved));
    }

    #[tokio::test(start_paused = true)]
    async fn it_gives_up_after_ten_minutes_and_logs_that_once() {
        let temp = TempDir::new().expect("temp dir");
        let mut paths = paths(&temp);
        paths.spare_socket_dirs.clear();
        let lock = lock(&paths);
        let mut socket = Socket::open(&paths, &lock).expect("should open");
        fs::remove_dir_all(&paths.runtime_dir).expect("remove");
        block(std::slice::from_ref(&paths.runtime_dir));
        // `tracing` remembers for each line whether anyone listens. If another
        // test were the first to log this one, our subscriber could miss it.
        accept(&mut socket).await.expect_err("nothing works");
        let log = temp.path().join("log");
        let subscriber = tracing_subscriber::fmt()
            .with_writer(Mutex::new(fs::File::create(&log).expect("create")))
            .finish();
        let logging = tracing::subscriber::set_default(subscriber);
        let start = Instant::now();

        let result = accept(&mut socket).await;

        drop(logging);
        assert!(result.is_err());
        assert!((600..=632).contains(&start.elapsed().as_secs()));
        let log = fs::read_to_string(log).expect("read");
        assert_eq!(log.lines().count(), 1, "{log}");
    }

    #[tokio::test]
    async fn closing_leaves_a_file_of_someone_else() {
        let temp = TempDir::new().expect("temp dir");
        let paths = paths(&temp);
        let lock = lock(&paths);
        let socket = Socket::open(&paths, &lock).expect("should open");
        // Moving keeps the old file, so its number is not used again.
        fs::rename(&paths.socket, temp.path().join("old")).expect("move");
        fs::write(&paths.socket, "something else").expect("write");

        socket.close();

        assert!(paths.socket.exists());
    }

    #[test]
    fn only_the_same_user_may_connect() {
        let unknown = Err(io::Error::from(io::ErrorKind::Unsupported));

        assert!(is_user(Ok(501), 501));
        assert!(!is_user(Ok(502), 501));
        assert!(!is_user(unknown, 501));
    }
}

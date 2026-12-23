//! Runs a short program of our own and waits for it, but not for long.

use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::Instant;

use rustix::io::Errno;
use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, waitid};

use crate::family::signal_group;

/// In bytes. A version or a reason is never longer.
const MOST_TEXT: u64 = 16 * 1024;

pub(super) struct Said {
    pub status: ExitStatus,
    /// Both outputs, the normal one first.
    pub text: [String; 2],
}

/// Runs this until the deadline, and then ends it with its group.
pub(super) fn run(mut command: Command, deadline: Instant) -> io::Result<Said> {
    command.stdin(Stdio::null()).process_group(0);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let result = talk(&mut child, deadline);
    // Nobody has waited for it yet, so the group is still its own.
    if let Ok(id) = id_of(child.id()) {
        signal_group(id, Signal::KILL);
    }
    let status = child.wait()?;
    let text = result?;
    Ok(Said { status, text })
}

fn talk(child: &mut Child, deadline: Instant) -> io::Result<[String; 2]> {
    let (sender, exit) = channel();
    watch_exit(id_of(child.id())?, move || {
        let _ = sender.send(());
    })?;
    let texts = [read(child.stdout.take())?, read(child.stderr.take())?];
    wait(&exit, deadline)?;
    let [first, second] = texts;
    Ok([wait(&first, deadline)?, wait(&second, deadline)?])
}

fn wait<T>(receiver: &Receiver<T>, deadline: Instant) -> io::Result<T> {
    let left = deadline.saturating_duration_since(Instant::now());
    receiver.recv_timeout(left).map_err(|error| match error {
        RecvTimeoutError::Timeout => io::ErrorKind::TimedOut.into(),
        RecvTimeoutError::Disconnected => io::Error::other("a helper gave no answer"),
    })
}

fn read(pipe: Option<impl Read + Send + 'static>) -> io::Result<Receiver<String>> {
    let (sender, receiver) = channel();
    let name = "helper reader".to_string();
    thread::Builder::new().name(name).spawn(move || {
        let mut text = Vec::new();
        if let Some(pipe) = pipe {
            let _ = pipe.take(MOST_TEXT).read_to_end(&mut text);
        }
        let _ = sender.send(String::from_utf8_lossy(&text).into_owned());
    })?;
    Ok(receiver)
}

pub(super) fn id_of(id: u32) -> io::Result<Pid> {
    let id = i32::try_from(id).ok().and_then(Pid::from_raw);
    id.ok_or_else(|| io::Error::other("the program has no id"))
}

/// Says when a child has ended, but leaves its exit code for later, so that its
/// number stays taken. The thread waits as long as the child runs.
pub(super) fn watch_exit(id: Pid, then: impl FnOnce() + Send + 'static) -> io::Result<()> {
    let name = "program watcher".to_string();
    thread::Builder::new().name(name).spawn(move || {
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
        while matches!(waitid(WaitId::Pid(id), options), Err(Errno::INTR)) {}
        then();
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn sh(script: &str, limit: Duration) -> io::Result<Said> {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        run(command, Instant::now() + limit)
    }

    #[test]
    fn it_says_everything_and_how_it_ended() {
        let said = sh("echo one; echo two >&2; exit 3", Duration::from_secs(30));
        let said = said.expect("should run");
        assert_eq!(said.text, ["one\n", "two\n"]);
        assert_eq!(said.status.code(), Some(3));
    }

    #[test]
    fn it_never_takes_longer_than_it_may() {
        // The second one has ended, but something holds its output open.
        for script in ["sleep 1000", "sleep 1000 & exit 0"] {
            let start = Instant::now();
            let error = sh(script, Duration::from_millis(300)).err();
            let kind = error.expect("should be stopped").kind();
            assert_eq!(kind, io::ErrorKind::TimedOut, "{script}");
            assert!(start.elapsed() < Duration::from_secs(10), "{script}");
        }
    }
}

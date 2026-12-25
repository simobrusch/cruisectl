//! Lets a program in a sandbox start only when it surely ends with this process.
//!
//! `bwrap --die-with-parent` ends everything with the *thread* that started it, but
//! `bwrap` and the first process in the sandbox ask for that only after a while. If
//! that thread ended before, nobody would tell them any more. A look at whether this
//! process still lives doesn't help: the threads of a killed process end one after
//! the other, so for a moment it seems to live while that thread is gone.
//!
//! So the last step in the sandbox says when all is tied, and waits. Only the thread
//! that started it may answer. If it can, it still lived when all was tied, and from
//! then on its end is the end of everything. Each start has two pipes of its own, so
//! that no answer reaches another one.
//!
//! If the program has a way out, the last step opens it before that, and the engine
//! takes its sockets before it answers. See [`WayOut`].

use std::io::{self, PipeReader, PipeWriter, Read, Write, pipe};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, poll};
use rustix::process::{Pid, Signal};
use rustix::time::Timespec;

use super::network::WayOut;
use super::starter::on_lasting_thread;
use crate::family::Process;

/// How long a start may take. The sandbox itself gives up earlier, see
/// [`WITH_LIMIT`], and before it, systemd may take some seconds.
const MOST_TIME: Duration = Duration::from_secs(60);
/// How often to look whether the program is still there, in nanoseconds.
const PAUSE: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 500_000_000,
};

/// Opens the filter and the ends of our pipes, which are the first arguments, and
/// closes what else is open:
/// `bwrap` hands on files that this process got from whoever started it. Only
/// bash can close those with a number above 9.
///
/// The next two are only for a way out, and otherwise empty: this program itself, and
/// the real standard input, or nothing if that is the terminal. The socket for the
/// way out has had its place until here.
pub(super) const WITH_FILTER: &str = r#"exec 3<"$1" 4<"$2" 5>"$3" || exit 1
last=5
if [ -n "$4" ]; then
    last=7
    exec 6<&0 7<"$4" || exit 1
    if [ -n "$5" ]; then exec <"$5" || exit 1; else exec <&1; fi
fi
shift 5
for file in /proc/self/fd/*; do
    fd=${file##*/}
    [ "$fd" -le "$last" ] || exec {fd}<&-
done
exec "$@""#;
/// Runs inside. There, the limit only counts what is in the sandbox (since Linux
/// 5.14; before, it counts all processes of the user). It fails if less is
/// allowed already. The second is for the size of a single file, in kB.
///
/// Before anything starts, all has to be tied to the engine. `bwrap` itself is, or
/// this would not run yet. The first process asks for that late, and then it gets the
/// filter, which we have already. So as soon as it has as many filters, that is done.
/// `bwrap` does it in this order in all versions since 0.8. Older systems (before
/// Linux 5.9) don't show the filters, so nobody waits there.
///
/// Then it says so, and only a line of the engine lets it go on. Each wait is a read
/// of the engine's pipe: it takes no processor, ends at once if the engine is gone,
/// and has a limit. The program gets neither of the pipes.
///
/// The first argument says how many of the next ones are the command that opens the
/// way out. It gets the socket, and the program gets nothing of that either.
pub(super) const WITH_LIMIT: &str = r#"ulimit -u 4096 2>/dev/null
ulimit -f 8388608 2>/dev/null
filters() {
    count=
    while read -r name value; do
        case $name in Seccomp_filters:) count=$value ;; esac
    done <"/proc/$1/status"
}
filters self
ours=$count
tries=0
until filters 1; [ "$count" = "$ours" ]; do
    if [ "$tries" -ge 500 ]; then
        echo "the first process of the sandbox was not ready in time, so nothing was started" >&2
        exit 1
    fi
    tries=$((tries + 1))
    read -r -t 0.01 -u 4
    [ "$?" -gt 128 ] || exit 1
done
words=$1
shift
if [ "$words" -gt 0 ]; then
    if ! "${@:1:words}" <&6 >/dev/null; then
        echo "the way to the network could not be opened, so nothing was started" >&2
        exit 1
    fi
    shift "$words"
    exec 6<&- 7<&-
fi
echo >&5 || exit 1
exec 5>&-
read -r -t 30 -u 4
answer=$?
if [ "$answer" -gt 128 ]; then
    echo "there was no go-ahead in time, so nothing was started" >&2
fi
[ "$answer" -eq 0 ] || exit 1
exec 4<&-
exec "$@""#;

/// The variable that keeps bash from reading its settings. It would do that if its
/// standard input is a socket, since it takes that for a login from elsewhere.
pub(super) const NO_LOGIN: (&str, &str) = ("SHLVL", "1");

/// Our ends of both pipes, and those that the sandbox opens by their paths. No
/// program inherits any of them.
pub(super) struct GoAhead {
    ready: (PipeReader, PipeWriter),
    go: (PipeReader, PipeWriter),
    /// `None` if the program may reach nothing.
    pub way_out: Option<WayOut>,
}

impl GoAhead {
    pub fn new(way_out: Option<WayOut>) -> io::Result<Self> {
        Ok(Self {
            ready: pipe()?,
            go: pipe()?,
            way_out,
        })
    }

    /// Where a program that this process starts can open its ends: the one that
    /// brings the answer, and the one to say that it is ready.
    pub fn paths(&self) -> [PathBuf; 2] {
        let ends = [self.go.0.as_raw_fd(), self.ready.1.as_raw_fd()];
        ends.map(|end| format!("/proc/{}/fd/{end}", std::process::id()).into())
    }

    /// Has to be called on the lasting thread, right after it has started this
    /// program. It doesn't wait. If nothing is ready in time, the program is ended.
    pub fn give(self, program: Pid) -> io::Result<()> {
        // It can have ended already, and then nothing needs an answer.
        let Some(program) = Process::of(program) else {
            return Ok(());
        };
        self.give_within(MOST_TIME, program, thread::current().id())
    }

    /// `starter` is the thread that has started the program.
    fn give_within(self, limit: Duration, program: Process, starter: ThreadId) -> io::Result<()> {
        let deadline = Instant::now() + limit;
        self.answer(move |mut all| {
            if !all.wait(deadline, || program.is_there()) {
                program.send(Signal::KILL);
                return;
            }
            // Before the program starts, or it could find nobody there.
            if let Some(Err(error)) = all.way_out.take().map(WayOut::open) {
                tracing::warn!("a sandbox got no way out: {}", error.kind());
                program.send(Signal::KILL);
                return;
            }
            let answered = on_lasting_thread(move || {
                // Another thread knows nothing about the end of that one. And without
                // the outer `bwrap`, nothing in the sandbox hears of it.
                if thread::current().id() == starter && program.is_there() {
                    all.go_on();
                }
            });
            if let Err(error) = answered {
                tracing::warn!("a program could not go on: {}", error.kind());
            }
        })
    }

    /// For something that does nothing, so that it may outlive this process.
    pub fn give_to_harmless(self, deadline: Instant) -> io::Result<()> {
        self.answer(move |mut all| {
            if all.wait(deadline, || true) {
                all.go_on();
            }
        })
    }

    /// Whoever starts programs may not wait for one of them, and neither may the
    /// runtime, so this has a thread of its own.
    fn answer(self, work: impl FnOnce(Self) + Send + 'static) -> io::Result<()> {
        let name = "go-ahead".to_string();
        thread::Builder::new().name(name).spawn(|| work(self))?;
        Ok(())
    }

    /// Whether the sandbox says in time that it is ready.
    fn wait(&mut self, deadline: Instant, is_there: impl Fn() -> bool) -> bool {
        while Instant::now() < deadline && is_there() {
            let mut ready = [PollFd::new(&self.ready.0, PollFlags::IN)];
            // An error is a signal in between, or shows up as the deadline.
            if poll(&mut ready, Some(&PAUSE)).is_ok_and(|count| count > 0) {
                return self.ready.0.read(&mut [0]).is_ok_and(|count| count > 0);
            }
        }
        false
    }

    /// If the sandbox has ended, nobody reads it.
    fn go_on(&mut self) {
        let _ = self.go.1.write_all(b"\n");
    }
}

#[cfg(test)]
mod tests;

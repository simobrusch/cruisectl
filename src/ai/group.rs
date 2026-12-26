//! A program and its children, which end as a whole, even if this process is
//! killed.
//!
//! The program leads a session of its own, so it has no terminal. A child that
//! leaves its group is found as well, but only on Linux, and only if it kept
//! our mark in its environment or its parents still run. If this process is
//! killed, or has no time to wait, the guard does the same, but only knows the
//! mark. It ends the group if one of it has the mark. Where nobody can see that,
//! as on macOS, it trusts the number that the program has written into our
//! private folder.

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use process_wrap::tokio::{ChildWrapper, CommandWrap, ProcessSession};
use rustix::process::{
    Pid, Signal, WaitId, WaitIdOptions, kill_process_group, test_kill_process_group, waitid,
};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::sync::oneshot;
use tokio::time::{sleep, timeout};

use super::Limits;
use super::folder::RunFolder;
use crate::family::Family;
use crate::pty::watch_exit;

/// Children inherit this variable from the program.
const VARIABLE: &str = "CRUISECTL_AI_RUN";

/// Waits until its input closes. That happens when this process ends, however
/// it ends. Moving the folder decides a race: a program that has not written
/// its number yet can't start any more. What it has begun to write follows soon.
const GUARD: &str = r#"trap '' INT TERM HUP
read -r _
mark=$1
shift
folder=$1
mv -- "$1" "$1.old" && folder=$1.old
shift
tries=0
while [ -e "$folder/pid" ] && [ ! -s "$folder/pid" ] && [ "$tries" -lt 100 ]; do
    sleep 0.01
    tries=$((tries + 1))
done
# Others could have this number by now, and 0 and 1 stand for many groups.
id=$(cat "$folder/pid")
case $id in 0* | 1 | *[!0-9]*) id= ;; esac
[ -e /proc/self/environ ] || [ -z "$id" ] || kill -s KILL -- "-$id"
group_of() {
    stat=$(cat "/proc/$1/stat")
    # The name before it may contain anything.
    set -- ${stat##*) }
    echo "$3"
}
# A line in the value of another variable is no match, so the ends of lines go.
mark=$(printf %s "$mark" | tr '\n' '\1')
for try in 1 2 3; do
    for file in $(grep -lF -- "$mark" /proc/[0-9]*/environ); do
        tr '\n\0' '\1\n' <"$file" | grep -Fxq -- "$mark" || continue
        one=${file#/proc/}
        one=${one%/environ}
        [ -n "$id" ] && [ "$(group_of "$one")" = "$id" ] && kill -s KILL -- "-$id"
        kill -s KILL "$one"
    done
done
rm -rf -- "$folder" "$@" || { sleep 1; rm -rf -- "$folder" "$@"; }"#;
/// Tells the guard its number, then becomes the program.
const START: &str = r#"echo "$$" >"$1" || exit 126
shift
exec "$@""#;
/// How long a killed process may take to disappear.
const LAST_WAIT: Duration = Duration::from_secs(2);
const PAUSE: Duration = Duration::from_millis(10);
/// How many pauses to wait before the next search for processes.
const PAUSES: usize = 10;

/// How our variable looks in `/proc`. The name of the folder is random, so
/// nothing else has it.
fn mark(folder: &Path) -> OsString {
    let start = [VARIABLE, "="].concat();
    [start.as_ref(), folder.as_os_str()].into_iter().collect()
}

pub(super) struct Group {
    guard: Child,
    /// Only `end` may wait for it, see `signal`.
    child: Box<dyn ChildWrapper>,
    id: Pid,
    exit: oneshot::Receiver<()>,
    has_exited: bool,
    family: Family,
    is_over: bool,
}

impl Group {
    /// Starts `file` with what `prepare` adds, in the folder of this run.
    pub fn start(
        folder: &RunFolder,
        file: &Path,
        prepare: impl FnOnce(&mut Command),
    ) -> io::Result<Self> {
        let guard = guard(folder)?;
        let mut command = Command::new("/bin/sh");
        command.args(["-c", START, "sh"]).arg(folder.pid_file());
        command.arg(file).current_dir(folder.work());
        prepare(&mut command);
        command
            .env(VARIABLE, folder.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut command = CommandWrap::from(command);
        // What it wraps waits for the group in a way we don't need.
        let child = command.wrap(ProcessSession).spawn()?.into_inner();
        let id = child.id().and_then(|id| i32::try_from(id).ok());
        let id = id.and_then(Pid::from_raw);
        let id = id.ok_or_else(|| io::Error::other("the program has no id"))?;
        let (sender, exit) = oneshot::channel();
        watch_exit(id, move || {
            let _ = sender.send(());
        })?;
        Ok(Self {
            guard,
            child,
            id,
            exit,
            has_exited: false,
            family: Family::new(id, mark(folder.path())),
            is_over: false,
        })
    }

    /// The input of the program, its output and its errors. Only once.
    pub fn streams(&mut self) -> (Option<ChildStdin>, Option<ChildStdout>, Option<ChildStderr>) {
        let child = &mut self.child;
        let input = child.stdin().take();
        (input, child.stdout().take(), child.stderr().take())
    }

    /// Waits until the program has ended, but not its children. This says its
    /// exit code, or `None` if a signal has ended it.
    pub async fn exited(&mut self) -> io::Result<Option<i32>> {
        if !self.has_exited {
            // An error means the same: nobody watches it any more.
            let _ = (&mut self.exit).await;
            self.has_exited = true;
        }
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        let status = waitid(WaitId::Pid(self.id), options)?;
        Ok(status.and_then(|status| status.exit_status()))
    }

    /// Ends everything at once.
    pub async fn kill(&mut self) {
        // First those that would be harder to find without their parents.
        self.family.look_aside().await;
        self.kill_known();
    }

    fn kill_known(&self) {
        self.signal(Signal::KILL);
        self.family.kill();
    }

    /// The number of the group stays taken until somebody waits for the program.
    /// Later it can belong to others, so they never get a signal. Nothing is left
    /// for one then: `end` only waits after it has killed the whole group.
    fn signal(&self, signal: Signal) {
        if self.child.id().is_some() {
            let _ = kill_process_group(self.id, signal);
        }
    }

    /// Gives the program the time to end by itself.
    pub async fn ask_to_end(&mut self, limits: &Limits) {
        let steps = [
            (Signal::INT, limits.interrupt),
            (Signal::TERM, limits.terminate),
        ];
        for (signal, patience) in steps {
            // Later, its children may have lost their parents.
            self.family.look_aside().await;
            self.signal(signal);
            if timeout(patience, self.exited()).await.is_ok() {
                return;
            }
        }
    }

    /// Ends what is left, and waits until it is gone, but not for long.
    pub async fn end(&mut self) {
        // On a busy computer a search can take long. The time only counts from the
        // first kill, or else it could be over before anything was killed.
        self.kill().await;
        let ending = async {
            loop {
                let _ = self.child.wait().await;
                for _ in 0..PAUSES {
                    if self.is_gone() {
                        break;
                    }
                    sleep(PAUSE).await;
                }
                self.kill().await;
                // Only a search that finds nobody is the last one.
                if self.family.found_nobody() && self.is_gone() {
                    break;
                }
            }
        };
        if timeout(LAST_WAIT, ending).await.is_err() {
            tracing::warn!("a stopped AI program has not ended yet");
            // Dropping this lets the guard search for the rest, as long as it takes.
            return;
        }
        self.is_over = true;
        let _ = self.guard.kill().await;
    }

    fn is_gone(&self) -> bool {
        test_kill_process_group(self.id).is_err() && self.family.is_gone()
    }
}

/// For a run that is given up in the middle, or takes too long to end. There is
/// no time for a search here, but the guard does one.
impl Drop for Group {
    fn drop(&mut self) {
        if !self.is_over {
            self.kill_known();
        }
    }
}

/// It writes nothing, so its output can hold the lock of the run: the next run
/// waits until the guard is done.
fn guard(folder: &RunFolder) -> io::Result<Child> {
    let lock = folder.lock()?.map_or_else(Stdio::null, Stdio::from);
    Command::new("/bin/sh")
        .args(["-c", GUARD, "sh"])
        .arg(mark(folder.path()))
        .arg(folder.path())
        .args(folder.traces())
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .current_dir("/")
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(lock)
        .stderr(Stdio::null())
        .spawn()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::thread;

    use tempfile::TempDir;

    use super::*;
    use crate::ai::tests::fake::wait_until;
    use crate::family::fake::{
        LINK, Link, Started, finish_searches, hold_searches, process, slow_runtime,
    };

    /// Runs the guard with a `kill` that only writes down what it would do. A
    /// real one could end everything of this user if a safeguard is missing.
    fn killed(number: &str, mark: &str) -> Vec<String> {
        let parent = tempfile::tempdir().expect("temp dir");
        let (run, log) = (parent.path().join("run"), parent.path().join("log"));
        fs::create_dir(&run).expect("create");
        fs::write(run.join("pid"), format!("{number}\n")).expect("write");
        fs::write(&log, "").expect("write");
        let script = format!("kill() {{ echo \"$*\" >>'{}'; }}\n{GUARD}", log.display());
        let status = Command::new("/bin/sh")
            .args(["-c", &script, "sh", mark])
            .arg(&run)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .status();
        assert!(status.expect("should run").success());
        let log = fs::read_to_string(log).expect("read");
        log.lines().map(String::from).collect()
    }

    #[test]
    fn the_guard_only_ends_a_group_with_our_mark() {
        let folder = tempfile::tempdir().expect("temp dir");
        let mark = mark(folder.path()).into_string().expect("text");
        let mut other = Command::new("sleep");
        let other = other.arg("1000").process_group(0);
        let mut other = other.spawn().expect("should start");
        let mut ours = Command::new("sleep");
        let ours = ours.arg("1000").process_group(0);
        let ours = ours.env(VARIABLE, folder.path());
        let mut ours = ours.spawn().expect("should start");
        let (id, group) = (ours.id().to_string(), format!("-s KILL -- -{}", ours.id()));

        let wrong = [
            &other.id().to_string(),
            "1",
            "0",
            "-1",
            "01",
            "x",
            "1 1",
            "",
        ];
        let wrong = wrong.map(|number| killed(number, &mark));
        let right = killed(&id, &mark);

        for child in [&mut other, &mut ours] {
            child.kill().expect("should kill");
            child.wait().expect("should end");
        }
        for log in wrong {
            let is_single = |line: &String| *line == format!("-s KILL {id}");
            assert!(!log.is_empty() && log.iter().all(is_single), "{log:?}");
        }
        assert!(right.contains(&group), "{right:?}");
    }

    /// Starts this script, which writes the ids of all that it starts into the
    /// file `$0`.
    async fn start(folder: &RunFolder, script: &str) -> (Group, Started) {
        let parent = tempfile::tempdir().expect("temp dir");
        let ids = parent.path().join("ids");
        let group = Group::start(folder, Path::new("/bin/sh"), |command| {
            command.args(["-c", script]).arg(&ids);
        });
        let group = group.expect("should start");
        let read = || fs::read_to_string(&ids).unwrap_or_default();
        wait_until(|| read().ends_with('\n')).await;
        let all = read().split_whitespace().map(process).collect();
        (group, Started(all))
    }

    /// The folder of a run, and the one that it is in.
    fn folder(parent: &TempDir) -> (RunFolder, impl Fn() -> bool) {
        let runs = parent.path().join("runs");
        let folder = RunFolder::create(&runs, Vec::new(), None).expect("a folder");
        let is_empty = move || fs::read_dir(&runs).expect("read").next().is_none();
        (folder, is_empty)
    }

    /// One in a session of its own, with the mark of this run. It stands for one
    /// that was started while everything else was ended.
    fn late(folder: &RunFolder, script: &str) -> Command {
        let mut command = Command::new("setsid");
        command.args(["sh", "-c", script]);
        command.env(VARIABLE, folder.path());
        command
    }

    /// One child stays, one leaves the group, and one also loses the mark, so only
    /// its parent leads to it.
    #[test]
    fn a_program_ends_even_if_the_search_for_it_takes_long() {
        let parent = tempfile::tempdir().expect("temp dir");
        let (folder, _) = folder(&parent);
        let script = "sleep 1000 & one=$!; setsid sleep 1000 & two=$!; \
                      env -u CRUISECTL_AI_RUN setsid sleep 1000 & \
                      echo \"$$ $one $two $!\" >\"$0\"; wait";
        slow_runtime().block_on(async {
            let (mut group, all) = start(&folder, script).await;
            assert_eq!(all.0.len(), 4);
            let release = hold_searches();
            thread::spawn(move || {
                thread::sleep(LAST_WAIT + Duration::from_secs(1));
                drop(release);
            });

            group.end().await;

            assert!(all.is_gone());
        });
    }

    #[test]
    fn the_guard_ends_what_was_not_found_in_time() {
        let parent = tempfile::tempdir().expect("temp dir");
        let (folder, is_empty) = folder(&parent);
        slow_runtime().block_on(async {
            let (mut group, mut all) = start(&folder, "echo $$ >\"$0\"; sleep 1000").await;
            let meanwhile = async {
                // The first search has begun already.
                let release = hold_searches();
                wait_until(|| all.is_gone()).await;
                let late = late(&folder, "exec sleep 1000").spawn().expect("start");
                all.0.push(process(&late.id().to_string()));
                (release, late)
            };
            let ((), (_release, mut late)) = tokio::join!(group.end(), meanwhile);
            assert!(!all.is_gone());

            drop(group);
            folder.close();

            wait_until(|| all.is_gone() && is_empty()).await;
            late.wait().expect("should end");
        });
    }

    #[test]
    fn what_is_started_during_a_search_is_ended_too() {
        let parent = tempfile::tempdir().expect("temp dir");
        let (folder, _) = folder(&parent);
        slow_runtime().block_on(async {
            let (mut group, mut all) = start(&folder, "echo $$ >\"$0\"; sleep 1000").await;
            let meanwhile = async {
                let release = hold_searches();
                wait_until(|| all.is_gone()).await;
                let (mut link, input, output) = Link::new();
                let mut first = late(&folder, &format!("exec 3<&0; {LINK}"));
                let mut first = first.stdin(input).stdout(output).spawn().expect("start");
                let one = process(&first.id().to_string());
                // Until the second search waits as well.
                sleep(3 * PAUSE * u32::try_from(PAUSES).expect("few")).await;
                drop(release);
                finish_searches();
                // It is found, but starts another one and ends before it is killed.
                all.0.push(link.go_on(&one));
                first.wait().expect("should end");
            };

            tokio::join!(group.end(), meanwhile);
            drop(group);

            wait_until(|| all.is_gone()).await;
        });
    }

    /// Without the mark and its parent, only the number of the group leads to it. It
    /// writes its number itself, since it still has the mark until `env` has run.
    const ORPHAN: &str = "env -u CRUISECTL_AI_RUN \
        sh -c 'echo $$ >\"$0\"; exec sleep 1000' \"$0\" & exit 3";

    #[tokio::test]
    async fn the_group_is_ended_also_after_its_program() {
        let parent = tempfile::tempdir().expect("temp dir");
        let (folder, _) = folder(&parent);
        let (mut group, all) = start(&folder, ORPHAN).await;
        let limits = Limits {
            interrupt: LAST_WAIT,
            ..Limits::default()
        };
        assert_eq!(group.exited().await.expect("its code"), Some(3));
        group.ask_to_end(&limits).await;
        assert!(!all.is_gone());

        group.end().await;

        assert!(all.is_gone());
    }

    /// Here it isn't, but nobody could tell. The sleeper stands for others.
    #[tokio::test]
    async fn a_group_whose_number_may_belong_to_others_gets_no_signal() {
        let parent = tempfile::tempdir().expect("temp dir");
        let (folder, is_empty) = folder(&parent);
        let (mut group, others) = start(&folder, ORPHAN).await;
        group.child.wait().await.expect("should end");

        group.kill().await;
        drop(group);

        // The guard does this last.
        wait_until(is_empty).await;
        assert!(!others.is_gone());
    }
}

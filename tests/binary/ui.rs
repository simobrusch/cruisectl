//! The program in a pseudo-terminal, as a person sees and uses it.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write, sink};
use std::num::NonZeroU16;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use portable_pty::{Child, CommandBuilder, PtyPair, PtySize, native_pty_system};
use rustix::fs::OFlags;
use rustix::process::{Pid, Signal, kill_process};
use rustix::termios::{Action, tcflow};
use vt100::{MouseProtocolMode, Parser};

use super::home::{PATIENCE, until};

pub struct Ui {
    /// Both ends stay open, so that the settings of the terminal can be read
    /// after the program has ended.
    terminal: PtyPair,
    /// The settings of the terminal before the program started.
    before: String,
    child: Box<dyn Child + Send + Sync>,
    keys: Keys,
    screen: Arc<Mutex<Parser>>,
    /// Everything that the program has written.
    written: Arc<Mutex<Vec<u8>>>,
    drawing: Option<JoinHandle<()>>,
    /// Whether the window of the terminal was closed.
    is_closed: Arc<AtomicBool>,
}

type Keys = Arc<Mutex<Box<dyn Write + Send>>>;

/// The last question at the start, which every terminal answers.
const WHAT_ARE_YOU: &[u8] = b"\x1b[c";
/// This one has a dark background and Kitty's protocol.
const ANSWERS: &[u8] = b"\x1b]11;rgb:1010/2020/3030\x1b\\\x1b[?0u\x1b[?62;22c";
/// What the UI turns on, and how it goes off again.
const MODES: [(&str, &str); 7] = [
    ("\x1b[?1049h", "\x1b[?1049l"),
    ("\x1b[?2004h", "\x1b[?2004l"),
    ("\x1b[?1000h", "\x1b[?1000l"),
    ("\x1b[?1002h", "\x1b[?1002l"),
    ("\x1b[?1006h", "\x1b[?1006l"),
    ("\x1b[?1004h", "\x1b[?1004l"),
    ("\x1b[>7u", "\x1b[<1u"),
];

impl Ui {
    pub fn start(
        program: &Path,
        args: &[&str],
        env: &[(&str, String)],
        columns: u16,
        rows: u16,
    ) -> Self {
        Self::start_in(program, args, env, (columns, rows), ANSWERS)
    }

    /// In a terminal of 80x24 that answers no question by itself.
    pub fn start_unanswered(program: &Path, args: &[&str], env: &[(&str, String)]) -> Self {
        Self::start_in(program, args, env, (80, 24), b"")
    }

    fn start_in(
        program: &Path,
        args: &[&str],
        env: &[(&str, String)],
        (columns, rows): (u16, u16),
        answers: &'static [u8],
    ) -> Self {
        let size = PtySize {
            rows,
            cols: columns,
            ..PtySize::default()
        };
        let terminal = native_pty_system().openpty(size).expect("open");
        let mut command = CommandBuilder::new(program);
        command.args(args);
        command.env_clear();
        for (name, value) in env {
            command.env(name, value);
        }
        command.cwd(std::env::temp_dir());
        let before = settings(&terminal);
        let screen = Arc::new(Mutex::new(Parser::new(
            above_zero(rows),
            above_zero(columns),
            0,
        )));
        let output = terminal.master.try_clone_reader().expect("reader");
        let keys = terminal.master.take_writer().expect("writer");
        let keys: Keys = Arc::new(Mutex::new(keys));
        let written = Arc::default();
        let is_closed = Arc::<AtomicBool>::default();
        let (shown, noted, typed) = (screen.clone(), Arc::clone(&written), keys.clone());
        let ends = is_closed.clone();
        let drawing = thread::spawn(move || show(output, &shown, &noted, &typed, answers, &ends));
        let child = terminal.slave.spawn_command(command).expect("start");
        Self {
            terminal,
            before,
            child,
            keys,
            screen,
            written,
            drawing: Some(drawing),
            is_closed,
        }
    }

    /// Everything that the program has written so far.
    pub fn written(&self) -> String {
        String::from_utf8_lossy(&self.written.lock().expect("lock")).into_owned()
    }

    fn screen(&self) -> MutexGuard<'_, Parser> {
        self.screen.lock().expect("lock")
    }

    pub fn text(&self) -> String {
        self.screen().screen().contents()
    }

    pub fn shows(&self, text: &str) -> bool {
        self.text().contains(text)
    }

    /// Waits until all the texts are on the screen together.
    pub fn wait_for(&self, texts: &[&str]) {
        self.wait_until(&format!("{texts:?}"), |screen| {
            texts.iter().all(|text| screen.contains(text))
        });
    }

    pub fn wait_until(&self, what: &str, fits: impl Fn(&str) -> bool) {
        let end = Instant::now() + PATIENCE;
        while !fits(&self.text()) {
            assert!(Instant::now() < end, "no {what} in:\n{}", self.text());
            thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn press(&mut self, keys: &str) {
        let mut terminal = self.keys.lock().expect("lock");
        terminal.write_all(keys.as_bytes()).expect("should type");
        terminal.flush().expect("should type");
    }

    /// Clicks on the first place that shows the text, as terminals report it.
    pub fn click(&mut self, text: &str) {
        let screen = self.text();
        let mut lines = screen.lines().zip(1..);
        let place = lines.find_map(|(line, row)| {
            let start = line.find(text)?;
            Some((line[..start].chars().count() + 1, row))
        });
        let (column, row) = place.unwrap_or_else(|| panic!("no {text:?} in:\n{screen}"));
        self.press(&format!("\x1b[<0;{column};{row}M\x1b[<0;{column};{row}m"));
    }

    /// Whether the terminal was asked to send clicks.
    pub fn has_mouse(&self) -> bool {
        self.screen().screen().mouse_protocol_mode() != MouseProtocolMode::None
    }

    /// Answers a question that is on the screen. A key that comes too soon after
    /// it does not count.
    pub fn answer(&mut self, keys: &str) {
        thread::sleep(Duration::from_millis(600));
        self.press(keys);
    }

    /// Types a command such as `:board`.
    pub fn command(&mut self, command: &str) {
        self.press(&format!("{command}\r"));
    }

    pub fn pid(&self) -> Pid {
        let pid = self.child.process_id().expect("should run");
        let pid = Pid::from_raw(pid.try_into().expect("a process ID"));
        pid.expect("a process ID")
    }

    pub fn signal(&self, signal: Signal) {
        kill_process(self.pid(), signal).expect("should signal");
    }

    /// Waits for the end and returns the exit code.
    pub fn ended(&mut self) -> u32 {
        let mut code = None;
        until("the program ends", || {
            code = self.child.try_wait().expect("should wait");
            code.is_some()
        });
        code.expect("ended").exit_code()
    }

    /// Returns what is on the screen afterwards.
    pub fn quit(mut self) -> String {
        self.command(":q");
        assert_eq!(self.ended(), 0);
        self.assert_normal_terminal();
        self.text()
    }

    /// Like Ctrl+S in a terminal: whoever writes to it has to wait.
    pub fn pause_output(&self) {
        tcflow(self.side_of_program(), Action::OOff).expect("should pause");
    }

    fn side_of_program(&self) -> File {
        let path = self.terminal.master.tty_name().expect("a name");
        let mut options = OpenOptions::new();
        options
            .write(true)
            .custom_flags(OFlags::NOCTTY.bits().cast_signed());
        options.open(path).expect("open")
    }

    /// The terminal is gone, as when its window is closed: the system tells the
    /// program, and whatever that writes from now on fails.
    pub fn close_window(&mut self) {
        let mut theirs = self.side_of_program();
        self.is_closed.store(true, Ordering::SeqCst);
        // The thread that draws has our side as well, and waits for this.
        theirs.write_all(b" ").expect("should write");
        let drawing = self.drawing.take().expect("a window");
        drawing.join().expect("should end");
        *self.keys.lock().expect("lock") = Box::new(sink());
        let size = PtySize::default();
        self.terminal = native_pty_system().openpty(size).expect("open");
    }

    /// Waits until the terminal doesn't show what is typed.
    pub fn wait_until_hidden(&self) {
        until("typing is hidden", || {
            settings(&self.terminal) != self.before
        });
    }

    /// Keys are read and shown as before the program started.
    pub fn assert_normal_keys(&self) {
        assert_eq!(settings(&self.terminal), self.before);
    }

    /// Nothing of the UI is left: neither its screen nor its way of reading keys.
    pub fn assert_normal_terminal(&self) {
        self.assert_normal_keys();
        let is_normal = |parser: &Parser| {
            let screen = parser.screen();
            let has_mouse = screen.mouse_protocol_mode() != MouseProtocolMode::None;
            let is_changed = screen.alternate_screen() || screen.bracketed_paste();
            !(is_changed || has_mouse || screen.hide_cursor())
        };
        // The last output may still be on its way.
        until("the terminal is normal", || is_normal(&self.screen()));
        until("everything is off", || is_all_off(&self.written()));
    }
}

impl Drop for Ui {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn above_zero(number: u16) -> NonZeroU16 {
    NonZeroU16::new(number).expect("above zero")
}

fn settings(terminal: &PtyPair) -> String {
    format!("{:?}", terminal.master.get_termios().expect("settings"))
}

/// Whether each mode went off after it last went on. The keys belong to the other
/// screen, so they have to go before it does.
fn is_all_off(written: &str) -> bool {
    let is_off = |(on, off): &(&str, &str)| written.rfind(on) <= written.rfind(off);
    let keys = written.rfind("\x1b[<1u");
    let shape = written.rfind("\x1b[0 q") >= written.rfind("\x1b[6 q");
    MODES.iter().all(is_off) && keys <= written.rfind("\x1b[?1049l") && shape
}

/// Draws the output until the terminal is closed, and answers as a terminal does.
fn show(
    mut output: impl Read,
    screen: &Mutex<Parser>,
    written: &Mutex<Vec<u8>>,
    keys: &Mutex<Box<dyn Write + Send>>,
    answers: &[u8],
    is_closed: &AtomicBool,
) {
    let mut bytes = [0; 4096];
    let mut has_answered = false;
    while let Ok(count) = output.read(&mut bytes) {
        if count == 0 || is_closed.load(Ordering::SeqCst) {
            return;
        }
        screen.lock().expect("lock").process(&bytes[..count]);
        let mut written = written.lock().expect("lock");
        written.extend_from_slice(&bytes[..count]);
        let is_asked = || {
            written
                .windows(WHAT_ARE_YOU.len())
                .any(|x| x == WHAT_ARE_YOU)
        };
        if !has_answered && is_asked() {
            has_answered = true;
            let mut keys = keys.lock().expect("lock");
            // The program may have ended already.
            let _ = keys.write_all(answers).and_then(|()| keys.flush());
        }
    }
}

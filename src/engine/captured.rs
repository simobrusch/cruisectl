//! What the current thread logs during a test, also if all tests share a process.

use std::io::{self, Write};
use std::sync::{Arc, Mutex, OnceLock};

use tracing::Dispatch;
use tracing::subscriber::{DefaultGuard, set_default};

/// `tracing` remembers for each line whether anyone listens. With one subscriber
/// in the process, it only asks the thread that reaches the line first, which
/// can be one of another test. With a second one, it asks all of them.
static SECOND: OnceLock<Dispatch> = OnceLock::new();

#[derive(Clone, Default)]
struct Written(Arc<Mutex<Vec<u8>>>);

impl Write for Written {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("lock").extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub struct Captured {
    written: Written,
    _logging: DefaultGuard,
}

impl Captured {
    pub fn start() -> Self {
        SECOND.get_or_init(|| Dispatch::new(tracing_subscriber::fmt().finish()));
        let written = Written::default();
        let writer = written.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .finish();
        Self {
            written,
            _logging: set_default(subscriber),
        }
    }

    pub fn text(&self) -> String {
        let bytes = self.written.0.lock().expect("lock").clone();
        String::from_utf8(bytes).expect("text")
    }
}

#[test]
fn a_line_that_another_thread_reached_first_is_captured() {
    let log = || tracing::error!("a line of a test");
    let captured = Captured::start();
    std::thread::spawn(log).join().expect("log");

    log();

    assert_eq!(captured.text().lines().count(), 1);
}

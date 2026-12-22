//! A stop while the database is locked. The clock is real here, because the one
//! of the other tests stands still while something is saved.

use std::io::Write;
use std::sync::Mutex;

use rusqlite::Connection;

use super::*;

#[derive(Clone, Default)]
struct Written(Arc<Mutex<Vec<u8>>>);

impl Write for Written {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("lock").extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_stop_with_a_locked_database_ends_in_time_and_names_what_is_lost() {
    let written = Written::default();
    let writer = written.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .finish();
    let _logging = tracing::subscriber::set_default(subscriber);
    let setup = Setup::synced().await;
    let other = Connection::open(setup.folder.path().join("test.db")).expect("open");
    other.execute_batch("BEGIN IMMEDIATE").expect("lock");
    let start = Instant::now();

    setup.server.engine.sync().await;
    setup.server.close().await;

    let elapsed = start.elapsed();
    assert!(elapsed <= FAREWELL + Duration::from_secs(1), "{elapsed:?}");
    let log = String::from_utf8(written.0.lock().expect("lock").clone()).expect("text");
    let line = log.lines().find(|line| line.contains("could not save"));
    let line = line.unwrap_or_else(|| panic!("nothing is named in {log:?}"));
    assert!(line.contains("the board"), "{line}");
    // Nothing goes on in the background.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!setup.server.engine.lock().store.is_in_use());
}

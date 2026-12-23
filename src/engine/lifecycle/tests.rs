use std::sync::{Mutex, mpsc};
use std::thread;

use tempfile::TempDir;

use super::*;
use crate::engine::lock::{holder, wait_until_free};
use crate::paths::Folders;
use crate::secrets::SecretError;
use crate::secrets::tests::MemoryStore;

/// Notes whether the lock was still held when it went away.
struct Witness {
    lock: PathBuf,
    held: mpsc::Sender<bool>,
}

impl Drop for Witness {
    fn drop(&mut self) {
        let holder = holder(&self.lock).expect("should look");
        self.held.send(holder.is_some()).expect("send");
    }
}

#[test]
fn the_lock_outlives_tasks_that_did_not_end() {
    let folder = TempDir::new().expect("temp dir");
    let path = folder.path().join("engine.lock");
    let lock = Lock::take(&path).expect("should try").expect("free");
    let (held, was_held) = mpsc::channel();
    let witness = Witness {
        lock: path.clone(),
        held,
    };

    let stuck = async |_: &Lock| {
        tokio::spawn(async move {
            let _witness = witness;
            std::future::pending::<()>().await;
        });
        tokio::task::yield_now().await;
        Ok(())
    };
    run_holding(lock, BLOCKING_LIMIT, stuck).expect("should end");

    assert_eq!(was_held.recv(), Ok(true));
    wait_until_free(&path);
}

/// A keyring that waits for its owner, who is not there.
struct Locked(Mutex<mpsc::Receiver<()>>);

impl SecretStore for Locked {
    fn get(&self, _: Service) -> Result<Option<Secret>, SecretError> {
        let unlocked = self.0.lock().expect("lock").recv();
        unlocked.map(|()| None).map_err(|_| SecretError)
    }

    fn set(&self, _: Service, _: &Secret) -> Result<(), SecretError> {
        Err(SecretError)
    }

    fn delete(&self, _: Service) -> Result<bool, SecretError> {
        Err(SecretError)
    }
}

#[test]
fn a_keyring_that_hangs_does_not_stop_the_engine() {
    let folder = TempDir::new().expect("temp dir");
    let path = folder.path().join("engine.lock");
    let lock = Lock::take(&path).expect("should try").expect("free");
    let (unlock, unlocked) = mpsc::channel();
    let keyring = Locked(Mutex::new(unlocked));
    let (ended, has_ended) = mpsc::channel();

    thread::spawn(move || {
        let asking = async |_: &Lock| {
            tokio::task::spawn_blocking(move || keyring.get(Service::Jira));
            tokio::task::yield_now().await;
            Ok(())
        };
        let result = run_holding(lock, Duration::from_millis(50), asking);
        ended.send(result.is_ok()).expect("send");
    });

    assert_eq!(has_ended.recv_timeout(Duration::from_secs(5)), Ok(true));
    let holder = holder(&path).expect("should look");
    assert!(holder.is_some(), "the call still runs");
    drop(unlock);
}

#[test]
fn a_disk_that_hangs_does_not_stop_the_end() {
    let folder = TempDir::new().expect("temp dir");
    let path = folder.path().join("engine.lock");
    let lock = Lock::take(&path).expect("should try").expect("free");
    let (release, released) = mpsc::channel::<()>();
    let (ended, has_ended) = mpsc::channel();

    thread::spawn(move || {
        let saving = async |_: &Lock| {
            tokio::task::spawn_blocking(move || released.recv());
            tokio::task::yield_now().await;
            Ok(())
        };
        let result = run_holding(lock, Duration::from_millis(50), saving);
        // Nobody listens any more if it took too long.
        let _ = ended.send(result.is_ok());
    });

    assert_eq!(has_ended.recv_timeout(Duration::from_secs(5)), Ok(true));
    let holder = holder(&path).expect("should look");
    assert!(holder.is_some(), "the disk may still change the database");
    drop(release);
}

#[test]
fn the_lock_is_free_if_a_slow_disk_ends_in_time() {
    let folder = TempDir::new().expect("temp dir");
    let path = folder.path().join("engine.lock");
    let lock = Lock::take(&path).expect("should try").expect("free");

    let saving = async |_: &Lock| {
        tokio::task::spawn_blocking(|| thread::sleep(Duration::from_millis(50)));
        tokio::task::yield_now().await;
        Ok(())
    };
    run_holding(lock, BLOCKING_LIMIT, saving).expect("should end");

    wait_until_free(&path);
}

#[test]
fn deleting_a_missing_database_is_fine() {
    let folder = TempDir::new().expect("temp dir");
    let database = folder.path().join("cruisectl.db");
    delete_database(&database).expect("nothing to delete");
    fs::write(&database, "old").expect("write");
    fs::write(folder.path().join("cruisectl.db-wal"), "old").expect("write");

    delete_database(&database).expect("should delete");

    assert_eq!(fs::read_dir(folder.path()).expect("list").count(), 0);
}

fn exposed(secrets: &[Secret]) -> Vec<&str> {
    secrets.iter().map(Secret::expose).collect()
}

#[test]
fn tokens_from_the_keyring_are_hidden_in_all_forms() {
    let store = MemoryStore::default();
    let (jira, github) = (Secret::new("jira-token"), Secret::new("github-token"));
    store.set(Service::Jira, &jira).expect("set");
    store.set(Service::Github, &github).expect("set");

    let tokens = stored(store, Duration::from_secs(30));
    let forms = all_forms("alex@example.com", &tokens);

    let forms = exposed(&forms);
    for form in [
        "jira-token",
        "amlyYS10b2tlbg",
        "YWxleEBleGFtcGxlLmNvbTpqaXJhLXRva2Vu",
        "github-token",
        "Z2l0aHViLXRva2Vu",
    ] {
        assert!(forms.contains(&form), "{form} is not in {forms:?}");
    }
}

#[test]
fn a_demo_leaves_the_settings_alone() {
    let folder = TempDir::new().expect("temp dir");
    let folders = Folders {
        config: folder.path().join("config"),
        data: folder.path().join("data"),
        runtime: None,
        temp: folder.path().join("temp"),
    };
    let paths = Paths::in_folders(&folders, 1, &Profile::demo());
    let settings = "[jira]\nsite = \"example.atlassian.net\"\nemail = \"alex@example.com\"\n";
    fs::create_dir_all(&folders.config).expect("create");
    fs::write(&paths.config_file, settings).expect("write");

    assert_eq!(jira_email(&paths, false), "alex@example.com");
    assert_eq!(jira_email(&paths, true), "");
}

/// Notes what it's asked for.
struct Counting(mpsc::Sender<Service>);

impl SecretStore for Counting {
    fn get(&self, service: Service) -> Result<Option<Secret>, SecretError> {
        self.0.send(service).expect("send");
        Ok(None)
    }

    fn set(&self, _: Service, _: &Secret) -> Result<(), SecretError> {
        Err(SecretError)
    }

    fn delete(&self, _: Service) -> Result<bool, SecretError> {
        Err(SecretError)
    }
}

#[test]
fn the_keyring_is_asked_once_for_each_token() {
    let (sender, asked) = mpsc::channel();

    let tokens = stored(Counting(sender), Duration::from_secs(30));

    assert!(tokens.is_empty());
    assert_eq!(asked.iter().collect::<Vec<_>>(), SERVICES);
}

/// As when the owner has to unlock it first.
struct Stuck;

impl SecretStore for Stuck {
    fn get(&self, service: Service) -> Result<Option<Secret>, SecretError> {
        if service == Service::Github {
            thread::sleep(Duration::from_secs(600));
        }
        Ok(Some(Secret::new("jira-token")))
    }

    fn set(&self, _: Service, _: &Secret) -> Result<(), SecretError> {
        Err(SecretError)
    }

    fn delete(&self, _: Service) -> Result<bool, SecretError> {
        Err(SecretError)
    }
}

#[test]
fn a_stuck_keyring_does_not_stop_the_start() {
    let tokens = stored(Stuck, Duration::from_millis(200));

    assert_eq!(tokens.len(), 1, "what came in time counts");
    assert_eq!(tokens[0].1.expose(), "jira-token");
}

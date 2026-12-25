use std::os::unix::fs::PermissionsExt;

use jiff::Timestamp;
use tempfile::TempDir;

use super::*;
use crate::domain::samples::kept_text;
use crate::paths::{Folders, Paths, Profile};

fn store(home: &TempDir, profile: &str) -> DraftStore {
    let folder = |name: &str| home.path().join(name);
    let folders = Folders {
        config: folder("config"),
        data: folder("data"),
        runtime: None,
        temp: folder("temp"),
    };
    let profile = Profile::parse(profile).expect("a valid name");
    DraftStore::new(&Paths::in_folders(&folders, 501, &profile))
}

fn text(id: u128, second: i64) -> KeptText {
    KeptText {
        notes: Vec::new(),
        id: Uuid::from_u128(id),
        at: Timestamp::from_second(second).expect("a time"),
        ..kept_text()
    }
}

fn all(store: &DraftStore) -> Vec<KeptText> {
    let found = store.texts().expect("reads");
    assert_eq!(found.unreadable, []);
    found.texts
}

#[test]
fn a_text_is_kept_until_it_is_dropped() {
    let home = TempDir::new().expect("temp dir");
    let store = store(&home, "default");
    assert_eq!(all(&store), []);
    let (old, new) = (text(1, 10), text(2, 20));
    store.keep_text(&new).expect("saves");
    store.keep_text(&old).expect("saves");
    assert_eq!(all(&store), [new.clone(), old.clone()]);

    let changed = text(1, 30);
    store.keep_text(&changed).expect("saves");
    assert_eq!(all(&store), [changed, new.clone()]);

    store.drop_text(old.id).expect("drops");
    store.drop_text(old.id).expect("is gone already");
    assert_eq!(all(&store), [new]);
    store.clear().expect("clears");
    assert_eq!(all(&store), []);
}

#[test]
fn only_the_user_can_read_a_text() {
    let home = TempDir::new().expect("temp dir");
    let store = store(&home, "default");
    store.keep_text(&text(1, 10)).expect("saves");
    let mode = |path: &Path| fs::metadata(path).expect("there").permissions().mode() & 0o777;
    assert_eq!(mode(&store.text_path(Uuid::from_u128(1))), 0o600);
    assert_eq!(mode(&store.texts_folder()), 0o700);
}

#[test]
fn a_text_is_no_draft_of_a_story() {
    let home = TempDir::new().expect("temp dir");
    let store = store(&home, "default");
    store.keep_text(&text(1, 10)).expect("saves");
    let drafts = store.all().expect("lists");
    assert_eq!((drafts.drafts.len(), drafts.unreadable), (0, vec![]));
}

#[test]
fn a_file_that_cannot_be_read_is_told_and_stays() {
    let home = TempDir::new().expect("temp dir");
    let store = store(&home, "default");
    let good = text(1, 10);
    store.keep_text(&good).expect("saves");
    let bytes = fs::read_to_string(store.text_path(good.id)).expect("reads");
    let bad = [
        (2, "{".to_string()),
        (3, bytes.replace("\"version\": 1", "\"version\": 2")),
        (4, bytes.replace("\"default\"", "\"other\"")),
        // Its name is that of another text.
        (5, bytes.clone()),
    ];
    for (id, bytes) in &bad {
        fs::write(store.text_path(Uuid::from_u128(*id)), bytes).expect("writes");
    }

    let found = store.texts().expect("reads");

    assert_eq!(found.texts, [good]);
    let reasons: Vec<&str> = found.unreadable.iter().map(|x| x.reason.as_str()).collect();
    assert_eq!(reasons.len(), 4, "{reasons:?}");
    assert!(reasons[0].starts_with("It is damaged"), "{reasons:?}");
    assert!(reasons[1].contains("newer cruisectl"), "{reasons:?}");
    assert!(reasons[2].contains("another profile"), "{reasons:?}");
    assert!(reasons[3].contains("name doesn't fit"), "{reasons:?}");
}

#[test]
fn what_a_crash_left_of_a_save_is_not_in_the_way() {
    let home = TempDir::new().expect("temp dir");
    let store = store(&home, "default");
    let text = text(1, 10);
    store.keep_text(&text).expect("saves");
    let partial = store.texts_folder().join(format!(".{}{PARTIAL}", text.id));
    fs::write(&partial, "half").expect("writes");
    assert_eq!(all(&store), std::slice::from_ref(&text));

    store.keep_text(&text).expect("saves");

    assert!(!partial.exists());
    assert_eq!(all(&store), [text]);
}

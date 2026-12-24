//! `store_tests/` is a folder of its own, since the disk and the windows need
//! many cases.

mod created;
mod disk;
mod recovery;
mod sending;
mod story_way;
mod windows;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde_json::{Value, json};
use tempfile::TempDir;
use uuid::Uuid;

use super::super::plan::CopyReason;
use super::super::remove::Removal;
use super::super::stage::DraftStage;
use super::super::template::{Sources, Template};
use super::*;
use crate::paths::{Folders, Profile};

struct Home(TempDir);

impl Home {
    fn new() -> Self {
        Self(TempDir::new().expect("temp dir"))
    }

    fn store(&self, profile: &str) -> DraftStore {
        let folder = |name: &str| self.0.path().join(name);
        let folders = Folders {
            config: folder("config"),
            data: folder("data"),
            runtime: None,
            temp: folder("temp"),
        };
        let profile = Profile::parse(profile).expect("a valid name");
        DraftStore::new(&Paths::in_folders(&folders, 501, &profile))
    }
}

fn draft(text: &str) -> Draft {
    let (template, _) = Template::load("Story", &Sources::default());
    let draft = Draft::new("PAY", "Story", &template);
    with_text(&draft, text)
}

fn with_text(draft: &Draft, text: &str) -> Draft {
    let text = text.into();
    Draft {
        text,
        ..draft.clone()
    }
}

fn save(store: &DraftStore, draft: &Draft) -> Draft {
    let saved = store.save(draft).expect("saves");
    assert_eq!(saved.copied, None, "{draft:?}");
    draft.after(&saved)
}

fn all(store: &DraftStore) -> Vec<Draft> {
    let found = store.all().expect("lists");
    assert_eq!(found.unreadable, []);
    found.drafts
}

fn texts(store: &DraftStore) -> Vec<String> {
    let mut texts: Vec<_> = all(store).into_iter().map(|draft| draft.text).collect();
    texts.sort();
    texts
}

fn at(stage: DraftStage, draft: &Draft) -> Draft {
    Draft {
        stage,
        ..draft.clone()
    }
}

fn sent(draft: &Draft) -> Draft {
    at(DraftStage::Sent, draft)
}

fn refused(draft: &Draft) -> Draft {
    at(DraftStage::Refused("No such field.".into()), draft)
}

fn remove(store: &DraftStore, draft: &Draft) {
    assert_eq!(store.remove(draft).expect("removes"), Removal::Gone);
}

/// All files in the folder but the lock, also hidden ones.
fn files(store: &DraftStore) -> Vec<String> {
    let entries = fs::read_dir(&store.folder).expect("the folder");
    let names = entries.map(|entry| entry.expect("entry").file_name().into_string());
    let mut names: Vec<_> = names.map(|name| name.expect("text")).collect();
    names.retain(|name| name != ".lock");
    names.sort();
    names
}

fn file(store: &DraftStore, draft: &Draft) -> PathBuf {
    store.folder.join(format!("{}.json", draft.id))
}

/// Changes what a file says, as another version of cruisectl would.
fn rewrite(path: &Path, change: impl FnOnce(&mut Value)) -> String {
    let mut json = serde_json::from_slice(&fs::read(path).expect("read")).expect("JSON");
    change(&mut json);
    let text = json.to_string();
    fs::write(path, &text).expect("write");
    text
}

/// The one file that can't be read, and why.
fn unreadable(store: &DraftStore) -> (PathBuf, String) {
    let found = store.all().expect("lists");
    assert_eq!(found.drafts, []);
    let [file] = found.unreadable.try_into().expect("one file");
    let shown = file.to_string();
    let path = file.path.display().to_string();
    assert!(
        shown.contains(&path) && shown.contains(&file.reason),
        "{shown}"
    );
    (file.path, file.reason)
}

#[test]
fn a_draft_comes_back_as_it_was() {
    let home = Home::new();
    let fields = [("customfield_1", json!(2.5)), ("labels", json!(["api"]))];
    let draft = Draft {
        title: "Pay by \u{202e} card".into(),
        fields: fields.map(|(id, value)| (id.to_string(), value)).into(),
        stage: DraftStage::Refused("No such field.".into()),
        ..draft("a\r\n\t<!-- b --> \u{0}é\n")
    };

    let saved = save(&home.store("work"), &draft);

    assert_eq!(all(&home.store("work")), std::slice::from_ref(&saved));
    assert_eq!((saved.id, saved.mark), (draft.id, draft.mark));
    assert_eq!(with_text(&saved, &draft.text).after_nothing(), draft);
}

impl Draft {
    /// As before the first save.
    fn after_nothing(self) -> Self {
        Self { last: None, ..self }
    }
}

#[test]
fn a_later_save_takes_the_place_of_the_earlier_one() {
    let home = Home::new();
    let store = home.store("work");
    let first = save(&store, &draft("a"));

    let second = save(&store, &with_text(&first, "b"));

    assert_eq!(all(&store), std::slice::from_ref(&second));
    assert_eq!(files(&store).len(), 1);
}

#[test]
fn without_a_folder_there_are_no_drafts() {
    let home = Home::new();
    let store = home.store("work");

    assert!(all(&store).is_empty());
    remove(&store, &draft("a"));
}

#[test]
fn the_draft_saved_last_comes_first() {
    let home = Home::new();
    let store = home.store("work");
    let [a, b, c] = ["a", "b", "c"].map(|text| save(&store, &draft(text)));
    let a = save(&store, &a);

    let order: Vec<_> = all(&store).into_iter().map(|draft| draft.id).collect();

    assert_eq!(order, [a.id, c.id, b.id]);
}

/// Such as after a change of the time zone by hand.
#[test]
fn the_order_does_not_depend_on_the_clock() {
    let home = Home::new();
    let mut store = home.store("work");
    store.disk.now = || "2030-01-01T00:00:00Z".parse().expect("a time");
    let a = save(&store, &draft("a"));
    store.disk.now = || "2020-01-01T00:00:00Z".parse().expect("a time");
    let b = save(&store, &draft("b"));
    let c = save(&store, &draft("c"));

    let order: Vec<_> = all(&store).into_iter().map(|draft| draft.id).collect();

    assert_eq!(order, [c.id, b.id, a.id]);
}

#[test]
fn numbers_come_back_exactly() {
    let home = Home::new();
    let store = home.store("work");
    let mut random = fastrand::Rng::with_seed(7);
    let numbers: Vec<f64> = (0..5_000)
        .map(|_| random.f64() * 1e9_f64.powf(random.f64()))
        .collect();
    let fields = [("customfield_1".to_string(), json!(numbers))].into();

    let saved = save(
        &store,
        &Draft {
            fields,
            ..draft("a")
        },
    );

    assert_eq!(all(&store), [saved]);
}

/// The link could lead anywhere.
#[test]
fn a_link_is_no_draft() {
    let home = Home::new();
    let store = home.store("work");
    let saved = save(&store, &draft("a"));
    let path = file(&store, &saved);
    let elsewhere = home.0.path().join("elsewhere.json");
    fs::rename(&path, &elsewhere).expect("move");
    std::os::unix::fs::symlink(&elsewhere, &path).expect("link");

    assert_eq!(
        unreadable(&store),
        (path, "It is not a normal file.".into())
    );
}

#[test]
fn a_file_over_4_mb_is_no_draft() {
    let home = Home::new();
    let store = home.store("work");
    let saved = save(&store, &draft("a"));
    let path = file(&store, &saved);
    let json = fs::read(&path).expect("read");
    fs::write(&path, [json, vec![b' '; 4 << 20]].concat()).expect("write");

    assert_eq!(unreadable(&store), (path, "It is larger than 4 MB.".into()));
}

#[test]
fn drafts_are_private_files() {
    let home = Home::new();
    let store = home.store("work");
    let mode = |path: &Path| fs::metadata(path).expect("exists").permissions().mode() & 0o777;
    fs::create_dir_all(&store.folder).expect("create");
    fs::set_permissions(&store.folder, fs::Permissions::from_mode(0o755)).expect("open");

    let draft = save(&store, &draft("a"));

    assert_eq!(mode(&store.folder), 0o700);
    assert_eq!(mode(&file(&store, &draft)), 0o600);
    assert_eq!(mode(&store.folder.join(".lock")), 0o600);
}

#[test]
fn a_removed_draft_is_gone() {
    let home = Home::new();
    let store = home.store("work");
    let [a, b] = ["a", "b"].map(|text| save(&store, &draft(text)));

    remove(&store, &a);
    // It is gone already.
    remove(&store, &a);

    assert_eq!(all(&store), [b]);
}

#[test]
fn a_draft_of_another_profile_is_never_shown() {
    let home = Home::new();
    let (work, client) = (home.store("work"), home.store("client"));
    let draft = save(&work, &draft("a secret"));

    assert!(all(&client).is_empty());

    // Also not if its file gets there.
    fs::create_dir_all(&client.folder).expect("create");
    fs::copy(file(&work, &draft), file(&client, &draft)).expect("copy");
    let (path, reason) = unreadable(&client);
    assert_eq!(path, file(&client, &draft));
    assert_eq!(reason, "It belongs to another profile.");
}

#[test]
fn an_unreadable_draft_is_kept_and_named() {
    let home = Home::new();
    let store = home.store("work");
    let saved = save(&store, &draft("a"));
    let path = file(&store, &saved);
    let whole = fs::read(&path).expect("read");

    for content in [&whole[..whole.len() / 2], b"", b"\xff", b"{}", b"[1]"] {
        fs::write(&path, content).expect("write");

        let (named, reason) = unreadable(&store);

        assert_eq!(named, path);
        assert!(reason.starts_with("It is damaged"), "{reason}");
        store.remove(&saved).expect_err("is kept");
        assert_eq!(fs::read(&path).expect("read"), content);
    }
}

/// A stage we don't know may mean that the story was sent.
#[test]
fn a_draft_with_an_unknown_stage_is_unreadable() {
    let home = Home::new();
    let store = home.store("work");
    let saved = save(&store, &draft("a"));

    rewrite(&file(&store, &saved), |json| {
        json["draft"]["stage"] = "Sending".into();
    });

    assert!(unreadable(&store).1.starts_with("It is damaged"));
}

/// Its version number says that it lacks what drafts have by now.
#[test]
fn a_draft_that_an_older_cruisectl_created_can_be_read() {
    let home = Home::new();
    let store = home.store("work");
    let saved = save(&store, &draft("a"));
    let path = file(&store, &saved);

    rewrite(&path, |json| {
        assert_eq!(json["version"], 3);
        json["version"] = 1.into();
        let draft = json["draft"].as_object_mut().expect("a draft");
        for new in ["version", "names", "account", "estimate", "sprint", "ai"] {
            draft.remove(new);
        }
    });

    let drafts = store.all().expect("reads").drafts;
    assert_eq!((drafts.len(), &*drafts[0].text), (1, "a"));
}

#[test]
fn a_draft_from_a_newer_version_is_kept_and_named() {
    let home = Home::new();
    let store = home.store("work");
    let saved = save(&store, &draft("a"));
    let path = file(&store, &saved);
    let newer = rewrite(&path, |json| {
        json["version"] = 4.into();
        json["draft"] = "something new".into();
    });

    let (_, reason) = unreadable(&store);

    let expected = "It was made by a newer cruisectl. Please update.";
    assert_eq!(reason, expected);
    let copy = store.save(&with_text(&saved, "b")).expect("saves");
    assert_eq!(copy.copied, Some(CopyReason::Unreadable));
    assert_eq!(fs::read_to_string(&path).expect("read"), newer);
}

/// Else one draft could be there twice, and a save would change only one file.
#[test]
fn a_file_with_a_wrong_name_is_named() {
    let home = Home::new();
    let store = home.store("work");
    let saved = save(&store, &draft("a"));
    let id = saved.id;
    let upper = id.to_string().to_uppercase();
    let names = [
        "copy".into(),
        upper,
        id.simple().to_string(),
        format!("{{{id}}}"),
    ];
    let mut copies = names.map(|name| store.folder.join(format!("{name}.json")));
    for copy in &copies {
        fs::copy(file(&store, &saved), copy).expect("copy");
    }
    fs::write(store.folder.join("notes.txt"), "mine").expect("write");

    let found = store.all().expect("lists");

    assert_eq!(found.drafts, [saved]);
    copies.sort();
    let paths: Vec<_> = found.unreadable.iter().map(|file| &file.path).collect();
    assert_eq!(paths, copies.iter().collect::<Vec<_>>());
    for file in &found.unreadable {
        assert_eq!(file.reason, "Its name doesn't fit the draft in it.");
    }
}

#[test]
fn what_is_no_file_is_named_at_once() {
    let home = Home::new();
    let store = home.store("work");
    fs::create_dir_all(&store.folder).expect("create");
    let path = store.folder.join(format!("{}.json", Uuid::new_v4()));
    let mode = rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR;
    let kind = rustix::fs::FileType::Fifo;
    rustix::fs::mknodat(rustix::fs::CWD, &path, kind, mode, 0).expect("pipe");
    let (tell, told) = std::sync::mpsc::channel();

    std::thread::spawn(move || tell.send(unreadable(&store)));

    let found = told.recv_timeout(std::time::Duration::from_secs(10));
    let (named, reason) = found.expect("no blocking");
    assert_eq!((named, &*reason), (path, "It is not a normal file."));
}

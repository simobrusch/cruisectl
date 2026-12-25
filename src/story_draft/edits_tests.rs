use std::os::unix::fs::PermissionsExt;

use serde_json::json;

use super::*;
use crate::domain::{Base, IssueId, StoryKey, TITLE};
use crate::paths::{Folders, Profile};

fn store(home: &Path) -> EditStore {
    let folders = Folders {
        config: home.join("config"),
        data: home.join("data"),
        runtime: None,
        temp: home.join("temp"),
    };
    EditStore::new(&Paths::in_folders(&folders, 501, &Profile::demo()))
}

fn edit(title: &str) -> StoryEdit {
    let story = OpenStory {
        id: IssueId("1".into()),
        key: StoryKey("PAY-1".into()),
        project: "PAY".into(),
        kind: "Story".into(),
        url: String::new(),
        base: Base::new([(TITLE.to_string(), json!("Old"))].into(), String::new()),
        fields: Vec::new(),
        locked: [].into(),
    };
    let mut input = story.input();
    input.title = title.into();
    StoryEdit {
        id: Uuid::new_v4(),
        was: Vec::new(),
        account: None,
        story,
        input,
        version: Uuid::new_v4(),
        state: EditState::Writing,
        to_show: None,
        may_arrive: false,
        since: Timestamp::now(),
    }
}

#[test]
fn an_edit_comes_back_as_it_was_and_only_the_user_can_read_it() {
    let home = tempfile::tempdir().expect("temp dir");
    let store = store(home.path());
    assert_eq!(store.all(), (Vec::new(), Vec::new()));

    let mut one = edit("New");
    store.save(&one).expect("saved");
    one.input.title = "Newer".into();
    store.save(&one).expect("saved again");
    // A crash left this.
    fs::write(store.folder.join("x.partial"), "half").expect("written");

    assert_eq!(store.all(), (vec![one.clone()], Vec::new()));
    let mode = |path: &Path| fs::metadata(path).expect("there").permissions().mode() & 0o777;
    assert_eq!(mode(&store.path(one.id)), 0o600);
    assert_eq!(mode(&store.folder), 0o700);

    store.remove(one.id).expect("removed");
    store.remove(one.id).expect("nothing to remove");
    assert_eq!(store.all(), (Vec::new(), Vec::new()));
}

#[test]
fn a_story_that_was_only_opened_is_forgotten_after_two_months() {
    let home = tempfile::tempdir().expect("temp dir");
    let store = store(home.path());
    let days = |days: i64| Timestamp::now() - SignedDuration::from_hours(24 * days);
    let (mut new, mut old, mut typed) = (edit("Old"), edit("Old"), edit("New"));
    // A window can be open for weeks.
    new.since = days(30);
    (old.since, typed.since) = (days(61), days(62));
    for edit in [&new, &old, &typed] {
        store.save(edit).expect("saved");
    }
    assert_eq!(store.all().0, [typed, new]);
}

#[test]
fn what_can_t_be_read_stays_and_is_named() {
    let home = tempfile::tempdir().expect("temp dir");
    let store = store(home.path());
    store.save(&edit("New")).expect("saved");
    let broken = [("a.json", "half"), ("b.json", r#"{"version": 99}"#)];
    for (name, text) in broken {
        fs::write(store.folder.join(name), text).expect("written");
    }
    let (edits, mut problems) = store.all();
    problems.sort();
    assert_eq!(edits.len(), 1);
    assert_eq!(problems.len(), 2);
    assert!(problems[0].contains("It is damaged"), "{problems:?}");
    assert!(problems[1].contains("newer cruisectl"), "{problems:?}");
    assert!(store.folder.join("a.json").exists());
}

#[test]
fn a_failed_save_says_so() {
    let home = tempfile::tempdir().expect("temp dir");
    let store = store(home.path());
    fs::create_dir_all(store.folder.parent().expect("a parent")).expect("a folder");
    fs::write(&store.folder, "no folder").expect("written");
    let why = store.save(&edit("New")).expect_err("no place for it");
    assert!(why.starts_with("Could not save the change"), "{why}");
}

/// The disk hung, and nobody waits for the older ones any more.
#[test]
fn a_late_save_never_undoes_a_newer_one() {
    let home = tempfile::tempdir().expect("temp dir");
    let store = store(home.path());
    for round in 0..40 {
        let old = edit("Old words");
        let hold = store.order.hold();
        let count = store.order.count();
        let late = [(); 3].map(|()| {
            let (store, old) = (store.clone(), old.clone());
            std::thread::spawn(move || store.save(&old).expect("saved"))
        });
        while store.order.count() < count + 3 {
            std::thread::yield_now();
        }
        drop(hold);
        let new = StoryEdit {
            input: edit("New words").input,
            ..old.clone()
        };
        let is_removed = round % 2 == 1;
        if is_removed {
            store.remove(old.id).expect("removed");
        } else {
            store.save(&new).expect("saved");
        }
        for one in late {
            one.join().expect("done");
        }
        let left = if is_removed { vec![] } else { vec![new] };
        assert_eq!(store.all().0, left, "round {round}");
        store.remove(old.id).expect("removed");
    }
}

/// A crash came after the new file and before the old one was removed.
#[test]
fn an_edit_that_another_one_goes_on_with_does_not_come_back() {
    let home = tempfile::tempdir().expect("temp dir");
    let store = store(home.path());
    let old = edit("Mine");
    let new = StoryEdit {
        was: vec![old.id],
        since: old.since,
        ..edit("Mine and newer")
    };
    for edit in [&old, &new] {
        store.save(edit).expect("saved");
    }
    assert_eq!(store.all(), (vec![new], Vec::new()));
    assert!(!store.path(old.id).exists());
}

/// The disk hung while the user threw the change away. They typed on meanwhile.
#[test]
fn a_late_removal_never_takes_newer_words() {
    let home = tempfile::tempdir().expect("temp dir");
    let store = store(home.path());
    for round in 0..40 {
        let older = edit("Older words");
        let old = StoryEdit {
            was: [older.id].into_iter().filter(|_| round % 2 == 1).collect(),
            ..edit("Old words")
        };
        store.save(&old).expect("saved");
        let hold = store.order.hold();
        let count = store.order.count();
        let wait_for = |more| {
            while store.order.count() < count + more {
                std::thread::yield_now();
            }
        };
        let removal = {
            let (store, old) = (store.clone(), old.clone());
            std::thread::spawn(move || store.remove_with_older(&old).expect("removed"))
        };
        wait_for(1);
        let new = StoryEdit {
            input: edit("New words").input,
            ..old
        };
        let save = {
            let (store, new) = (store.clone(), new.clone());
            std::thread::spawn(move || store.save(&new).expect("saved"))
        };
        wait_for(2);
        drop(hold);
        removal.join().expect("done");
        save.join().expect("done");

        let id = new.id;
        assert_eq!(store.all().0, [new], "round {round}");
        store.remove(id).expect("removed");
    }
}

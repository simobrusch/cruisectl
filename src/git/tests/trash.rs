use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use jiff::Timestamp;

use super::world::{BRANCH, World};
use crate::git::{Agreed, GitError, Kept, Taken};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

#[tokio::test]
async fn a_removed_work_folder_can_be_restored() {
    let world = World::new().await;
    let folder = world.pushed().await;
    world.remove(&folder).await.expect("remove");
    let trash = world.folders.trash().await.expect("trash");
    assert_eq!(trash.len(), 1);
    assert_eq!(trash[0].branch, BRANCH);

    let restored = world.folders.restore(&trash[0]).await;

    assert_eq!(restored, Ok(folder.clone()));
    assert_eq!(world.git_in(folder.path(), &["status", "--porcelain"]), "");
    assert!(folder.path().join("round.rs").exists());
    assert_eq!(world.folders.trash().await, Ok(vec![]));
    assert!(world.folders.restore(&trash[0]).await.is_err(), "only once");
}

#[tokio::test]
async fn a_new_work_folder_is_not_replaced_by_an_old_one() {
    let world = World::new().await;
    let folder = world.pushed().await;
    let trashed = world.remove(&folder).await.expect("remove");
    let new = world.folders.adopt(BRANCH).await.expect("adopt").folder;

    let restored = world.folders.restore(&trashed).await;

    let taken = Taken::WorkFolder(new);
    assert_eq!(restored, Err(GitError::Taken(taken)));
    assert!(trashed.path.exists());
}

#[tokio::test]
async fn the_trash_is_deleted_after_two_weeks() {
    let world = World::new().await;
    let precious = world.path("home/precious");
    fs::create_dir(&precious).expect("folder");
    fs::write(precious.join("notes"), "mine").expect("write");
    let later = Timestamp::now() + DAY * 20;
    for (branch, days) in [("feat/old", 15), ("feat/new", 13), ("feat/later", 0)] {
        let folder = world.create_for(branch).await;
        world.push(&folder).await.expect("push");
        let trashed = world.remove(&folder).await.expect("remove");
        symlink(&precious, trashed.path.join("link")).expect("link");
        let since = later - DAY * days;
        let name = format!("{}~{}", since.as_millisecond(), branch.replace('/', "~"));
        fs::rename(&trashed.path, trashed.path.with_file_name(name)).expect("rename");
    }

    let count = world.folders.clean_up(later).await;

    assert_eq!(count, Ok(1));
    let left = world.folders.trash().await.expect("trash");
    let left: Vec<&str> = left.iter().map(|trashed| trashed.branch.as_str()).collect();
    assert_eq!(left, ["feat/later", "feat/new"]);
    assert!(precious.join("notes").exists(), "links are not followed");
    assert_eq!(world.leftovers(), 0);
}

#[tokio::test]
async fn folders_that_are_closed_can_be_deleted() {
    let world = World::new().await;
    let folder = world.pushed().await;
    let trashed = world.remove(&folder).await.expect("remove");
    let closed = trashed.path.join("cache/deep");
    fs::create_dir_all(&closed).expect("folder");
    fs::write(closed.join("file"), "x").expect("write");
    for path in [closed.as_path(), closed.parent().expect("folder")] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o500)).expect("chmod");
    }
    // The changes above were made before that.
    let since = Timestamp::now().as_millisecond() + 1;
    let old = trashed.path.with_file_name(format!("{since}~feat~old"));
    fs::rename(&trashed.path, &old).expect("rename");

    assert_eq!(
        world.folders.clean_up(Timestamp::now() + DAY * 15).await,
        Ok(1)
    );

    assert!(!old.exists());
    assert_eq!(world.leftovers(), 0);
}

/// Deeper than the number of files that a program may have open.
#[tokio::test]
async fn folders_that_are_very_deep_can_go_with_a_word_of_the_user() {
    let world = World::new().await;
    let folder = world.pushed().await;
    // In parts, since no path may be that long.
    let part: PathBuf = std::iter::repeat_n("d", 500).collect();
    for number in 1..=3 {
        let new = folder.path().join(number.to_string());
        fs::create_dir_all(new.join(&part)).expect("folders");
        let last = folder.path().join((number - 1).to_string());
        if last.exists() {
            fs::rename(last, new.join(&part).join("d")).expect("move");
        }
    }

    let kept = world.remove(&folder).await.expect_err("should stay");

    let Kept::TooDeep(paths) = kept else {
        panic!("should name them: {kept:?}");
    };
    assert!(folder.path().join(&paths[0]).exists());
    let state = world.folders.state(&folder, None).await.expect("state");
    assert_eq!(state.unseen, paths);
    let agreed = Agreed {
        too_deep: paths,
        ..Agreed::default()
    };
    let trashed = world.folders.remove(&folder, &agreed, None).await;
    let trashed = trashed.expect("remove");
    // The changes above were made before that.
    let since = Timestamp::now().as_millisecond() + 1;
    let old = trashed.path.with_file_name(format!("{since}~feat~old"));
    fs::rename(&trashed.path, &old).expect("rename");
    assert_eq!(
        world.folders.clean_up(Timestamp::now() + DAY * 15).await,
        Ok(1)
    );
    assert_eq!(world.leftovers(), 0);
}

/// A terminal or an editor goes along when its folder is moved, and nobody says so.
#[tokio::test]
async fn what_somebody_has_changed_in_the_trash_is_never_deleted() {
    type Change = fn(&Path);
    let changes: [(&str, Change); 4] = [
        ("a file", |folder| {
            fs::write(folder.join("total.rs"), "hours of work").expect("write");
        }),
        ("an old file from elsewhere", |folder| {
            let file = folder.join("deep/er/notes");
            fs::create_dir_all(file.parent().expect("a folder")).expect("folder");
            fs::write(&file, "mine").expect("write");
            let file = fs::File::options().write(true).open(file).expect("open");
            file.set_modified(SystemTime::UNIX_EPOCH).expect("old");
        }),
        ("a commit", |folder| {
            fs::write(folder.join(".git/refs/heads/mine"), "0".repeat(40)).expect("write");
        }),
        ("rights", |folder| {
            let all = fs::Permissions::from_mode(0o755);
            fs::set_permissions(folder.join("total.rs"), all).expect("chmod");
        }),
    ];
    let world = World::new().await;
    let mut folders = Vec::new();
    for (number, (what, change)) in changes.into_iter().enumerate() {
        let folder = world.create_for(&format!("feat/{number}")).await;
        let trashed = world.remove(&folder).await.expect("remove");
        change(&trashed.path);
        folders.push((what, trashed));
    }
    let same = world.create_for("feat/same").await;
    let same = world.remove(&same).await.expect("remove");

    let count = world.folders.clean_up(same.since + DAY * 15).await;

    for (what, trashed) in folders {
        assert!(trashed.path.exists(), "{what}");
    }
    assert!(!same.path.exists());
    assert_eq!(count, Ok(1));
}

/// So deep that a look at a work folder leaves it out.
#[tokio::test]
async fn a_change_far_below_in_the_trash_counts_too() {
    let world = World::new().await;
    let folder = world.pushed().await;
    let trashed = world.remove(&folder).await.expect("remove");
    let deep: PathBuf = std::iter::repeat_n("d", 700).collect();
    let deep = trashed.path.join(deep);
    fs::create_dir_all(&deep).expect("folders");
    // All but the last one were there before.
    let since = Timestamp::now().as_millisecond() + 50;
    let old = trashed.path.with_file_name(format!("{since}~feat~old"));
    fs::rename(&trashed.path, &old).expect("rename");
    tokio::time::sleep(Duration::from_millis(100)).await;
    let deep: PathBuf = std::iter::repeat_n("d", 700).collect();
    fs::write(old.join(deep).join("notes"), "mine").expect("write");

    let count = world.folders.clean_up(Timestamp::now() + DAY * 15).await;

    assert_eq!(count, Ok(0));
    assert!(old.exists());
}

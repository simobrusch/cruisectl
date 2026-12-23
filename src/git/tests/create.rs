use std::fs;

use super::world::{BRANCH, World};
use crate::git::{Address, Commit, GitError, Head, Store, Taken, WorkFolders};

#[tokio::test]
async fn a_story_gets_a_clone_with_its_own_branch() {
    let world = World::new().await;
    let base = world.commit_of("remote", "main");
    let before = world.git_in("repo", &["for-each-ref"]);

    let created = world.folders.create(BRANCH, &base).await.expect("create");

    let folder = created.folder;
    let path = world.path("data/work/shop/pay/feat~PAY-142-round-totals");
    assert_eq!((folder.path(), folder.branch()), (path.as_path(), BRANCH));
    assert!(!created.has_filters && created.submodules.is_empty());
    let text = fs::read_to_string(path.join("total.rs")).expect("checked out");
    assert_eq!(text, "one\n");
    // Git itself is content with it.
    let git = |words: &[&str]| world.git_in(&path, words);
    assert_eq!(git(&["branch", "--show-current"]), BRANCH);
    assert_eq!(git(&["status", "--porcelain"]), "");
    assert_eq!(world.commit_of(&path, "HEAD"), base);
    assert_eq!(world.commit_of(&path, "origin/main"), base);
    git(&["fsck", "--strict"]);
    git(&["fetch", "--quiet"]);
    // The user's repo doesn't know about it.
    assert_eq!(world.git_in("repo", &["for-each-ref"]), before);
    assert!(!world.path("repo/.git/worktrees").exists());
    assert_eq!(world.folders.list().await, Ok(vec![folder]));
    assert_eq!(world.leftovers(), 0);
}

#[tokio::test]
async fn nothing_needs_the_repo_of_the_user_later() {
    let world = World::new().await;
    fs::remove_dir_all(world.path("repo")).expect("delete");

    let folder = world.pushed().await;
    world.git_in(folder.path(), &["fsck", "--strict"]);

    assert!(world.remove(&folder).await.is_ok());
}

#[tokio::test]
async fn an_existing_work_folder_is_offered_and_not_replaced() {
    let world = World::new().await;
    let folder = world.create().await;
    fs::write(folder.path().join("new.rs"), "new").expect("write");
    let base = world.commit_of("remote", "main");

    let again = world.folders.create(BRANCH, &base).await;
    let adopted = world.folders.adopt(BRANCH).await.expect("adopt");

    let taken = Taken::WorkFolder(folder.clone());
    assert_eq!(again, Err(GitError::Taken(taken)));
    assert_eq!(adopted.folder, folder);
    assert!(folder.path().join("new.rs").exists());
}

#[tokio::test]
async fn a_branch_at_the_remote_is_offered_with_its_commits() {
    let world = World::new().await;
    world.git_in("remote", &["branch", BRANCH, "main"]);
    let theirs = world.colleague_pushes(BRANCH);
    world.folders.store().fetch().await.expect("fetch");
    let base = world.commit_of("remote", "main");

    let error = world.folders.create(BRANCH, &base).await;
    let taken = Taken::Branch(theirs.clone());
    assert_eq!(error, Err(GitError::Taken(taken)));

    let adopted = world.folders.adopt(BRANCH).await.expect("adopt");
    assert_eq!(world.commit_of(adopted.folder.path(), "HEAD"), theirs);
}

/// The branches in the user's repo are the user's own.
#[tokio::test]
async fn a_branch_that_only_the_user_has_is_not_in_the_way() {
    let world = World::new().await;
    world.git_in("repo", &["checkout", "--quiet", "-b", BRANCH]);
    let mine = ["commit", "--quiet", "--allow-empty", "-m", "mine"];
    world.git_in("repo", &mine);
    let mine = world.commit_of("repo", BRANCH);

    let folder = world.create().await;

    assert_ne!(world.commit_of(folder.path(), "HEAD"), mine);
    assert_eq!(world.commit_of("repo", BRANCH), mine);
}

#[tokio::test]
async fn something_else_in_its_place_is_left_alone() {
    let world = World::new().await;
    let name = "data/work/shop/pay/feat~PAY-142-round-totals";
    world.write(&format!("{name}/notes"), "mine");
    let base = world.commit_of("remote", "main");
    let taken = Err(GitError::Taken(Taken::Path(world.path(name))));

    assert_eq!(world.folders.create(BRANCH, &base).await, taken);
    assert_eq!(world.folders.adopt(BRANCH).await, taken);

    assert!(world.path(name).join("notes").exists());
    assert_eq!(world.folders.list().await, Ok(vec![]));
}

#[tokio::test]
async fn shared_branches_and_bad_names_get_no_work_folder() {
    let mut world = World::new().await;
    world.repo.default_branch = "develop".to_string();
    world.link().await;
    let base = world.commit_of("remote", "main");

    for branch in ["main", "master", "develop", "Main"] {
        let protected = Err(GitError::Protected(branch.to_string()));
        assert_eq!(world.folders.create(branch, &base).await, protected);
        assert_eq!(world.folders.adopt(branch).await, protected);
    }
    for branch in ["--force", "../../x", "a..b", "a~b", ""] {
        let error = world.folders.create(branch, &base).await;
        assert!(matches!(error, Err(GitError::Name(_))), "{branch}");
    }
}

#[tokio::test]
async fn a_base_that_the_remote_lacks_is_named() {
    let world = World::new().await;
    let unknown = Commit::parse(&"1".repeat(40)).expect("commit");
    let folder = world.create().await;
    let unpushed = world.work(&folder, "round.rs");

    for base in [unknown, unpushed] {
        let created = world.folders.create("feat/b", &base).await;
        assert_eq!(created, Err(GitError::NoCommit(base.to_string())));
    }
    let adopted = world.folders.adopt("feat/b").await;
    assert!(matches!(adopted, Err(GitError::NoCommit(_))), "{adopted:?}");
}

#[tokio::test]
async fn new_commits_of_the_remote_are_in_every_work_folder() {
    let world = World::new().await;
    let folder = world.create().await;
    let new = world.colleague_pushes("main");
    let show = ["cat-file", "-e", new.as_str()];
    assert!(!world.try_git(folder.path(), &show).status.success());

    world.folders.store().fetch().await.expect("fetch");

    let tip = world.folders.store().tip("main").await;
    assert_eq!(tip, Ok(Some(new.clone())));
    world.git_in(folder.path(), &show);
    world.git_in(folder.path(), &["merge", "--quiet", new.as_str()]);
}

#[tokio::test]
async fn many_stories_can_start_at_once() {
    let world = World::new().await;
    let base = world.commit_of("remote", "main");
    let names: Vec<String> = (1..=4).map(|number| format!("feat/PAY-{number}")).collect();
    let create = |index: usize| world.folders.create(&names[index], &base);

    let created = tokio::join!(create(0), create(1), create(2), create(3));

    for created in [created.0, created.1, created.2, created.3] {
        let folder = created.expect("should create").folder;
        let state = world.folders.state(&folder, Some(&base)).await;
        let state = state.expect("state");
        assert_eq!(state.head, Head::Branch(folder.branch().to_string()));
        assert_eq!((state.changed, state.untracked), (0, 0));
    }
}

/// Also two processes: each opens the store for itself.
#[tokio::test]
async fn of_two_starts_for_one_story_one_wins() {
    let world = World::new().await;
    let data = world.path("data");
    let store = Store::open(world.git.clone(), &data, &world.repo).await;
    let second = WorkFolders::new(store.expect("open"));
    let base = world.commit_of("remote", "main");

    for round in 0..15 {
        let branch = format!("feat/PAY-{round}");
        let (one, two) = tokio::join!(
            world.folders.create(&branch, &base),
            second.create(&branch, &base)
        );

        let (won, lost) = if one.is_ok() { (one, two) } else { (two, one) };
        let folder = won.expect("one wins").folder;
        let taken = GitError::Taken(Taken::WorkFolder(folder.clone()));
        assert_eq!(lost, Err(taken));
        assert_eq!(world.commit_of(folder.path(), &branch), base);
        world.git_in(folder.path(), &["fsck", "--strict"]);
    }
}

#[tokio::test]
async fn a_work_folder_that_was_moved_by_hand_still_works() {
    let world = World::new().await;
    let folder = world.create().await;
    world.work(&folder, "round.rs");
    let moved = world.path("moved");
    fs::rename(folder.path(), &moved).expect("move");

    let missing = GitError::Missing(folder.path().to_path_buf());
    assert_eq!(world.folders.list().await, Ok(vec![]));
    assert_eq!(world.folders.state(&folder, None).await, Err(missing));
    assert_eq!(world.git_in(&moved, &["status", "--porcelain"]), "");

    // Its place is free, and it can come back once that is so again.
    let new = world.create().await;
    fs::remove_dir_all(new.path()).expect("delete");
    fs::rename(&moved, folder.path()).expect("move");
    assert_eq!(world.folders.list().await, Ok(vec![folder]));
}

/// With Git's own command, the user can use the folder like any other clone.
#[tokio::test]
async fn a_worktree_of_the_user_for_the_same_branch_is_not_in_the_way() {
    let world = World::new().await;
    let words = ["worktree", "add", "--quiet", "-b", BRANCH, "../else where"];
    world.git_in("repo", &words);

    let folder = world.pushed().await;

    assert!(world.path("else where/total.rs").exists());
    assert!(world.remove(&folder).await.is_ok());
    assert!(world.path("else where/total.rs").exists());
}

#[tokio::test]
async fn a_login_does_not_reach_the_work_folder() {
    let mut world = World::new().await;
    let short = format!("[url \"{}/\"]\ninsteadOf = https://", world.root.display());
    world.append("home/settings", &short);
    let address = Address::parse("https://alex@remote").expect("address");
    let setting = format!(
        "[url \"{}\"]\ninsteadOf = https://alex@remote",
        world.path("remote").display()
    );
    world.append("home/settings", &setting);
    world.repo.address = address;
    world.link().await;

    let folder = world.create().await;

    let config = fs::read_to_string(folder.path().join(".git/config")).expect("config");
    assert!(config.contains("url = \"https://remote\""), "{config}");
}

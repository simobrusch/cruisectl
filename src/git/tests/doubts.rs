//! Files that no commit takes, and those that the user has to look at first.

use std::fs;
use std::path::PathBuf;

use super::finish::in_conflict;
use super::story::{Story, key_file};
use super::world::has_sandbox;
use crate::git::{Doubt, Doubtful, GitError, Refused};

fn refused<T>(why: Refused) -> Result<T, GitError> {
    Err(GitError::Refused(why))
}

fn asks_about<T>(files: &[(&str, Doubtful)]) -> Result<T, GitError> {
    let doubts = files.iter().map(|(path, why)| Doubt {
        path: path.into(),
        why: *why,
    });
    refused(Refused::Doubts(doubts.collect()))
}

#[tokio::test]
async fn an_ignored_file_stays_out() {
    let story = Story::new().await;
    story.write("run.log", "ignored\n");
    story.write("target/app", "built\n");
    story.write("new.rs", "new\n");
    story.world.write("home/git/ignore", "*.mine\n");
    story.write("notes.mine", "the user's own list counts too\n");

    let committed = story.try_commit(&story.start).await.expect("commit");

    assert_eq!(committed.left_out, [] as [PathBuf; 0]);
    let commit = committed.commit.expect("a commit");
    let files = [".gitignore", "new.rs", "src/tax.rs", "total.rs"];
    assert_eq!(story.files_in(commit.as_str()), files);
    assert!(story.path("run.log").exists());
}

#[tokio::test]
async fn keys_and_logins_stay_out_and_are_named() {
    let story = Story::with_files(&[(".env.example", "URL=\n")]).await;
    let key = key_file("OPENSSH PRIVATE KEY");
    story.write(".env", "URL=x\n");
    story.write("deploy/.env.local", "URL=x\n");
    story.write("deploy/id_ed25519", "text\n");
    story.write("deploy/server.key", "text\n");
    story.write("notes.txt", format!("copied:\n{key}"));
    story.write(".env.example", "URL=\nPORT=\n");
    story.write("env.rs", "new\n");
    story.write("cert.pem", "-----BEGIN CERTIFICATE-----\n");

    let committed = story.try_commit(&story.start).await.expect("commit");

    let left_out = [
        ".env",
        "deploy/.env.local",
        "deploy/id_ed25519",
        "deploy/server.key",
        "notes.txt",
    ];
    assert_eq!(committed.left_out, left_out.map(PathBuf::from));
    let files = story.files_in(committed.tree.as_str());
    assert!(files.contains(&"env.rs".into()) && files.contains(&"cert.pem".into()));
    assert!(files.iter().all(|file| !left_out.contains(&file.as_str())));
    assert_eq!(story.read(".env").as_deref(), Some("URL=x\n"));
}

#[tokio::test]
async fn a_big_new_file_asks_first() {
    let story = Story::new().await;
    let size = 5 * 1024 * 1024 + 1;
    story.write("film.bin", vec![1; size]);
    story.write("new.rs", "new\n");

    let asks = story.try_commit(&story.start).await;

    let path = PathBuf::from("film.bin");
    let why = Doubtful::Large(size as u64);
    let doubt = Doubt {
        path: path.clone(),
        why,
    };
    assert_eq!(asks, refused(Refused::Doubts(vec![doubt])));
    assert_eq!(story.head(), story.start);
    let folders = &story.world.folders;
    let paths = [path];
    let agreed = folders.commit_all(&story.folder, &story.start, "film", &paths);
    let agreed = agreed.await.expect("commit");
    assert!(agreed.commit.is_some());
    assert!(story.files_in("HEAD").contains(&"film.bin".into()));
}

/// Nobody took these files out before the agent committed them.
#[tokio::test]
async fn doubtful_files_in_commits_of_the_agent_ask_first() {
    let story = Story::new().await;
    if !has_sandbox(&story.world.git) {
        return;
    }
    let agent = story.world.prepare(&story.folder).await;
    let ask = |words: &[&str]| story.world.agent_git(&agent, words);
    story.write(".env", "URL=x\n");
    story.write("a.txt", key_file("PRIVATE KEY"));
    story.write("run.log", "ignored\n");
    ask(&["add", "--force", "."]);
    ask(&["commit", "--quiet", "-m", "all"]);
    // It stays in the history.
    ask(&["rm", "--quiet", ".env"]);
    ask(&["commit", "--quiet", "-m", "without it"]);

    let asks = story.try_commit(&story.start).await;

    let doubt = |path: &str, why| Doubt {
        path: path.into(),
        why,
    };
    let doubts = vec![
        doubt(".env", Doubtful::Private),
        doubt("a.txt", Doubtful::Private),
        doubt("run.log", Doubtful::Ignored),
    ];
    assert_eq!(asks, refused(Refused::Doubts(doubts.clone())));
    let agreed: Vec<PathBuf> = doubts.into_iter().map(|doubt| doubt.path).collect();
    let folders = &story.world.folders;
    let taken = folders.commit_all(&story.folder, &story.start, "x", &agreed);
    assert_eq!(taken.await.expect("commit").commit, Some(story.head()));
}

#[tokio::test]
async fn files_that_the_user_hides_from_git_stay_out() {
    let story = Story::new().await;
    story.git(&["update-index", "--assume-unchanged", "total.rs"]);
    story.git(&["update-index", "--skip-worktree", "src/tax.rs"]);
    story.write("total.rs", "only here\n");
    fs::remove_file(story.path("src/tax.rs")).expect("delete");
    story.write("new.rs", "new\n");

    let committed = story.try_commit(&story.start).await.expect("commit");

    let hidden = ["src/tax.rs", "total.rs"].map(PathBuf::from);
    assert_eq!(committed.hidden, hidden, "the tests saw something else");
    let commit = committed.commit.expect("a commit");
    let changed = story.git(&["show", "--format=", "--name-only", commit.as_str()]);
    assert_eq!(changed, "new.rs");
    let marks = story.git(&["ls-files", "-v", "total.rs", "src/tax.rs"]);
    assert_eq!(marks, "S src/tax.rs\nh total.rs");
}

/// They were private to the user until now.
#[tokio::test]
async fn files_that_are_no_longer_ignored_ask_first() {
    let config = [
        (".gitignore", "target\n*.log\nconfig/local.yml\n"),
        ("sub/.gitignore", "/mine\n"),
    ];
    let story = Story::with_files(&config).await;
    story.write(".git/info/exclude", "own.txt\n");
    story.world.write("home/git/ignore", "*.mine\n");
    for file in [
        "config/local.yml",
        "sub/mine",
        "own.txt",
        "a.mine",
        "new.rs",
    ] {
        story.write(file, "text\n");
    }
    // The rules in the files count more than those of the user.
    story.write(".gitignore", "target\n*.log\n!own.txt\n!*.mine\n");
    story.write("sub/.gitignore", "/other\n");

    let asks = story.try_commit(&story.start).await;

    let files = ["a.mine", "config/local.yml", "own.txt", "sub/mine"];
    let doubts = files.map(|file| (file, Doubtful::Ignored));
    assert_eq!(asks, asks_about(&doubts));
    assert_eq!(story.head(), story.start);
    let agreed = files.map(PathBuf::from);
    let folders = &story.world.folders;
    let taken = folders.commit_all(&story.folder, &story.start, "x", &agreed);
    taken.await.expect("commit");
}

/// The agent commits the new rules and the file together.
#[tokio::test]
async fn ignored_files_in_commits_with_new_rules_ask_first() {
    let story = Story::new().await;
    if !has_sandbox(&story.world.git) {
        return;
    }
    let agent = story.world.prepare(&story.folder).await;
    let ask = |words: &[&str]| story.world.agent_git(&agent, words);
    story.write("run.log", "ignored until now\n");
    story.write(".gitignore", "target\n");
    ask(&["add", "."]);
    ask(&["commit", "--quiet", "-m", "all"]);

    let asks = story.try_commit(&story.start).await;

    assert_eq!(asks, asks_about(&[("run.log", Doubtful::Ignored)]));
}

#[tokio::test]
async fn files_that_main_no_longer_ignores_ask_first() {
    let story = Story::new().await;
    story.write("total.rs", "ours\n");
    story.write("run.log", "ignored until now\n");
    let ours = story.commit(&story.start).await;
    let files = [("total.rs", "main\n"), (".gitignore", "target\n")];
    let main = story.main_moves(&files, &[]).await;
    story.merge(&ours, &main).await.expect("merge");
    story.write("total.rs", "both\n");

    let asks = story.finish(&ours, &main).await;

    assert_eq!(asks, asks_about(&[("run.log", Doubtful::Ignored)]));
}

/// The rule came with main, and went again before the merge was ended.
#[tokio::test]
async fn files_that_only_main_ignores_ask_first() {
    let story = Story::new().await;
    story.write("total.rs", "ours\n");
    let ours = story.commit(&story.start).await;
    let rules = "target\n*.log\n*.data\n";
    let files = [("total.rs", "main\n"), (".gitignore", rules)];
    let main = story.main_moves(&files, &[]).await;
    story.merge(&ours, &main).await.expect("merge");
    story.write("total.rs", "both\n");
    story.write("run.data", "for the user\n");
    story.write(".gitignore", "target\n*.log\n*.tmp\n");

    let asks = story.finish(&ours, &main).await;

    assert_eq!(asks, asks_about(&[("run.data", Doubtful::Ignored)]));
}

#[tokio::test]
async fn a_known_file_that_gets_a_key_asks_first() {
    let known = key_file("EC PRIVATE KEY");
    let story = Story::with_files(&[("sample.txt", &known)]).await;
    story.write("sample.txt", format!("{known}more\n"));
    story.write("total.rs", key_file("PRIVATE KEY"));

    let asks = story.try_commit(&story.start).await;

    assert_eq!(asks, asks_about(&[("total.rs", Doubtful::Private)]));
    if !has_sandbox(&story.world.git) {
        return;
    }
    let agent = story.world.prepare(&story.folder).await;
    let commit = ["commit", "--quiet", "--all", "-m", "all"];
    story.world.agent_git(&agent, &commit);
    let asks = story.try_commit(&story.start).await;
    assert_eq!(asks, asks_about(&[("total.rs", Doubtful::Private)]));
}

/// An attribute that isn't in the commit changes what Git saves. The tests ran
/// with the line that is missing there.
#[tokio::test]
async fn a_file_that_git_would_change_asks_first() {
    let story = Story::new().await;
    story.write(".git/info/exclude", ".gitattributes\n");
    story.write("src/.gitattributes", "*.rs ident\n*.txt text\n*.pic text\n");
    story.write("src/a.rs", "/* $Id: */ do_it(); /* $ */\n");
    story.write("src/fine.txt", "one\r\ntwo\r\n");
    story.write("src/a.pic", "\0\r\n\u{1}");

    let asks = story.try_commit(&story.start).await;

    let doubts = ["src/a.pic", "src/a.rs"].map(|file| (file, Doubtful::Converted));
    assert_eq!(asks, asks_about(&doubts));
}

/// Some servers take files that GitHub refuses.
#[tokio::test]
async fn a_large_file_that_main_has_stops_nothing() {
    let (story, ours, main) = in_conflict().await;
    story.write("total.rs", "both\n");
    let merged = story.finish(&ours, &main).await.expect("finish").commit;
    let file = fs::File::create(story.world.path("repo/film.bin")).expect("create");
    file.set_len(101 * 1024 * 1024).expect("size");
    let main = story.main_moves(&[], &[]).await;
    let ours = merged.expect("a commit");
    story.merge(&ours, &main).await.expect("merge");
    let ours = story.head();
    story.write("new.rs", "new\n");

    let committed = story.try_commit(&ours).await;

    assert!(committed.is_ok(), "{committed:?}");
    let file = fs::File::create(story.path("film.bin")).expect("create");
    file.set_len(102 * 1024 * 1024).expect("size");
    let bigger = story.try_commit(&story.head()).await;
    assert_eq!(bigger, refused(Refused::FileTooBig("film.bin".into())));
}

/// Whoever wrote it: nobody can tell once the program has ended.
#[tokio::test]
async fn a_file_that_is_named_as_a_rescued_one_asks_first() {
    let known = [("old.rs.cruisectl-7", "one\n"), ("same.cruisectl-1", "")];
    let story = Story::with_files(&known).await;
    story.write("old.rs.cruisectl-7", "two\n");
    story.write("total.rs.cruisectl-12", "late\n");
    story.write("run.log.cruisectl-1", "the original is ignored\n");
    story.write("deploy.key.cruisectl-1", "text\n");
    story.write(".env.cruisectl-2.cruisectl-1", "URL=x\n");
    for other in ["a.cruisectl-", "a.cruisectl-1.rs", "cruisectl-1"] {
        story.write(other, "no such name\n");
    }

    let asks = story.try_commit(&story.start).await;

    let names = [
        "old.rs.cruisectl-7",
        "run.log.cruisectl-1",
        "total.rs.cruisectl-12",
    ];
    assert_eq!(
        asks,
        asks_about(&names.map(|file| (
            file,
            Doubtful::Rescued {
                loses_filter: false
            }
        )))
    );
    let folders = &story.world.folders;
    let agreed = names.map(PathBuf::from);
    let committed = folders.commit_all(&story.folder, &story.start, "all", &agreed);
    let committed = committed.await.expect("commit");
    // Those that look like a key are in no commit at all.
    let keys = [".env.cruisectl-2.cruisectl-1", "deploy.key.cruisectl-1"];
    assert_eq!(committed.left_out, keys.map(PathBuf::from));
}

#[tokio::test]
async fn a_rescued_file_that_the_agent_commits_asks_first() {
    let story = Story::with_files(&[("old.cruisectl-1", "one\n")]).await;
    if !has_sandbox(&story.world.git) {
        return;
    }
    let agent = story.world.prepare(&story.folder).await;
    story.write("old.cruisectl-1", "two\n");
    story.write("total.rs.cruisectl-1", "late\n");
    story.write("id_rsa.cruisectl-1", "text\n");
    story.world.agent_git(&agent, &["add", "--all"]);
    let commit = ["commit", "--quiet", "-m", "all"];
    story.world.agent_git(&agent, &commit);

    let asks = story.try_commit(&story.start).await;

    let doubts = [
        ("id_rsa.cruisectl-1", Doubtful::Private),
        (
            "old.cruisectl-1",
            Doubtful::Rescued {
                loses_filter: false,
            },
        ),
        (
            "total.rs.cruisectl-1",
            Doubtful::Rescued {
                loses_filter: false,
            },
        ),
    ];
    assert_eq!(asks, asks_about(&doubts));
}

/// The rule of the picture is for its old name.
#[tokio::test]
async fn a_rescued_file_without_its_filter_says_so() {
    let rules = "*.psd filter=lfs\nraw* filter=lfs\n";
    let story = Story::with_files(&[(".gitattributes", rules)]).await;
    story.write("a.psd.cruisectl-1", "a whole picture\n");
    story.write("raw.cruisectl-1", "another one\n");
    story.write("b.rs.cruisectl-1", "text\n");

    let asks = story.try_commit(&story.start).await;

    let Err(GitError::Refused(Refused::Doubts(doubts))) = &asks else {
        panic!("{asks:?}");
    };
    let lost: Vec<bool> = doubts
        .iter()
        .map(|doubt| doubt.why == Doubtful::Rescued { loses_filter: true })
        .collect();
    assert_eq!(lost, [true, false, false]);
    let text = asks.expect_err("it asks").to_string();
    let reason =
        "without their filter, since its rule doesn't fit the new name: a.psd.cruisectl-1.";
    assert!(text.ends_with(reason), "{text}");
}

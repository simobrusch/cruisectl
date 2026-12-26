//! The work folder of a story while its agent works in a terminal.

use super::*;
use crate::agent::AgentPlace;
use crate::engine::hosting::folders::live::{LiveFolders, Opening};
use crate::git::AgentGit;

impl Site {
    async fn open(&self) -> Opening {
        let opening = LiveFolders::open(&self.folders, &place()).await;
        opening.expect("opens")
    }

    /// The commit that is checked out in the work folder, as Git of the user sees it.
    fn head(&self, place: &AgentPlace) -> Sha {
        Sha(self.world.commit_of(&place.folder, "HEAD").to_string())
    }

    fn user_git(&self, place: &AgentPlace, words: &[&str]) -> String {
        self.world.git_in(&place.folder, words)
    }

    async fn remarks(&self) -> Vec<String> {
        let look = self.folders.look(&place()).await.expect("a look");
        assert!(look.commit.is_some(), "{look:?}");
        look.remarks
    }
}

/// What the sandbox of the agent shows.
fn git_of(place: &AgentPlace) -> AgentGit {
    AgentGit {
        folder: place.folder.clone(),
        git: place.git.clone(),
        reads: place.reads.clone(),
        submodules: place.covered.clone(),
        left_behind: crate::git::LeftBehind::default(),
    }
}

#[tokio::test]
async fn a_story_without_a_folder_gets_one_with_the_newest_main() {
    let site = Site::with("package_servers = [\"registry.npmjs.org\"]").await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    let main = site.main_moves("total.rs", "newer\n");

    let opening = site.open().await;

    assert_eq!(opening.commit, main);
    assert_eq!(opening.notes, Vec::<String>::new());
    assert_eq!(opening.place.folder, site.folder().await);
    assert_eq!(opening.place.network.hosts, ["registry.npmjs.org"]);
    assert_ne!(opening.place.git, opening.place.folder.join(".git"));
    assert!(opening.place.temp.is_dir());
    assert_eq!(site.read("total.rs").await, "newer\n");
    assert_eq!(site.on_github(BRANCH), None, "nothing is pushed");

    site.folders.leave(&opening.place).await;
    assert!(!opening.place.temp.exists());
    assert!(opening.place.folder.exists(), "the work stays");
}

/// They would be found out only when the build fails.
#[tokio::test]
async fn the_user_hears_what_a_new_folder_lacks() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    site.main_moves(".gitattributes", "*.bin filter=lfs\n");
    fs::create_dir_all(site.world.path("repo/libs/tax")).expect("folder");
    let commit = site.world.commit_of("repo", "HEAD");
    let link = format!("160000,{commit},libs/tax");
    site.world
        .git_in("repo", &["update-index", "--add", "--cacheinfo", &link]);
    site.main_moves("logo.bin", "a pointer\n");

    let notes = site.open().await.notes;

    let [filters, repos] = &notes[..] else {
        panic!("{notes:?}");
    };
    assert!(filters.contains("Git LFS"), "{filters}");
    assert_eq!(
        repos,
        "Other repos inside of this one stay empty: libs/tax."
    );
}

/// Also files that nobody has committed: the user sees them there and goes on with them.
#[tokio::test]
async fn an_agent_goes_on_in_the_folder_that_is_there() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    let first = site.open().await;
    fs::write(first.place.folder.join("half.rs"), "half\n").expect("write");
    site.main_moves("other.rs", "other\n");

    let second = site.open().await;

    assert_eq!(second.place.folder, first.place.folder);
    assert_eq!(second.commit, first.commit);
    assert_eq!(site.read("half.rs").await, "half\n");
}

#[tokio::test]
async fn a_branch_that_is_on_github_is_gone_on_with_and_the_user_hears_it() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    site.world
        .git_in("repo", &["checkout", "--quiet", "-b", BRANCH]);
    site.world.write("repo/early.rs", "early\n");
    site.world.git_in("repo", &["add", "."]);
    site.world
        .git_in("repo", &["commit", "--quiet", "-m", "early"]);
    site.world
        .git_in("repo", &["push", "--quiet", "origin", BRANCH]);
    site.world.git_in("repo", &["checkout", "--quiet", "main"]);
    site.world
        .git_in("repo", &["branch", "--quiet", "-D", BRANCH]);

    let opening = site.open().await;

    assert_eq!(Some(&opening.commit), site.on_github(BRANCH).as_ref());
    assert_eq!(site.read("early.rs").await, "early\n");
    let told = format!("The branch {BRANCH} was on GitHub already, so the agent goes on with it.");
    assert_eq!(opening.notes, [told]);
}

#[tokio::test]
async fn no_agent_starts_beside_a_program_that_still_runs_there() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    let opening = site.open().await;
    let program = in_sandbox(&opening.place.folder);

    let refused = LiveFolders::open(&site.folders, &place()).await;
    let failure = refused.expect_err("not yet");
    assert!(failure.again, "{failure:?}");
    assert!(failure.why.contains("still runs"), "{failure:?}");
    let failure = site.folders.take_over(&place()).await;
    assert!(failure.expect_err("not yet").again);

    drop(program);
    site.open().await;
}

#[tokio::test]
async fn a_look_sees_what_is_checked_out() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    let opening = site.open().await;
    let commit = async || site.folders.look(&place()).await.expect("a look").commit;
    assert_eq!(commit().await, Some(opening.commit.clone()));

    // The agent has a Git folder of its own.
    let agent = git_of(&opening.place);
    site.world.agent_work(&agent, "agent.rs");
    assert_eq!(commit().await, Some(opening.commit.clone()));

    let git = |words: &[&str]| site.user_git(&opening.place, words);
    git(&["commit", "--quiet", "--allow-empty", "-m", "own"]);
    let own = site.head(&opening.place);
    assert_ne!(own, opening.commit);
    assert_eq!(commit().await, Some(own));

    git(&["checkout", "--quiet", "-b", "another"]);
    assert_eq!(commit().await, None);
}

/// Git of the user would obey the settings in there.
#[tokio::test]
async fn a_look_warns_of_other_repos_in_the_folder() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    let opening = site.open().await;
    assert_eq!(site.remarks().await, Vec::<String>::new());

    let deep: PathBuf = std::iter::repeat_n("d", 210).collect();
    fs::create_dir_all(opening.place.folder.join(deep)).expect("folders");
    let remarks = site.remarks().await;
    let [remark] = &remarks[..] else {
        panic!("{remarks:?}");
    };
    assert!(
        remark.starts_with("Nobody could look into d/d/"),
        "{remark}"
    );
    fs::remove_dir_all(opening.place.folder.join("d")).expect("remove");

    let git = git_of(&opening.place);
    for name in ["a", "b", "c", "d"] {
        site.world
            .agent_git(&git, &["init", "--quiet", &format!("libs/{name}\u{1b}")]);
    }

    let remarks = site.remarks().await;
    let [remark] = &remarks[..] else {
        panic!("{remarks:?}");
    };
    assert!(
        remark.contains("libs/a, libs/b, libs/c, 1 more"),
        "{remark}"
    );
    assert!(remark.contains("Don't use Git inside of them"), "{remark}");
}

#[tokio::test]
async fn the_commits_of_an_agent_get_onto_the_branch_after_its_end() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    let opening = site.open().await;
    assert_eq!(site.folders.take_over(&place()).await, Ok(None));
    let agent = git_of(&opening.place);
    let commit = Sha(site.world.agent_work(&agent, "agent.rs").to_string());

    let told = site.folders.take_over(&place()).await;

    let text = format!("Its commits are on the branch {BRANCH}.");
    assert_eq!(told, Ok(Some(text)));
    assert_eq!(site.head(&opening.place), commit);
    assert_eq!(site.on_github(BRANCH), None, "nothing is pushed");
    assert_eq!(
        site.folders.take_over(&place()).await,
        Ok(None),
        "only once"
    );
}

/// The words tell what really helps.
#[tokio::test]
async fn commits_of_both_are_kept_and_the_user_can_merge_them() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    let opening = site.open().await;
    let agent = git_of(&opening.place);
    site.world.agent_work(&agent, "agent.rs");
    let git = |words: &[&str]| site.user_git(&opening.place, words);
    fs::write(opening.place.folder.join("own.rs"), "own\n").expect("write");
    git(&["add", "own.rs"]);
    git(&["commit", "--quiet", "-m", "own"]);
    let own = site.head(&opening.place);

    let told = site.folders.take_over(&place()).await.expect("a look");

    let told = told.expect("words");
    assert!(
        told.contains("You and the agent both made commits"),
        "{told}"
    );
    assert_eq!(site.head(&opening.place), own, "nothing is replaced");
    let (_, command) = told.split_once("git ").expect("a command");
    fs::remove_file(opening.place.folder.join("agent.rs")).expect("remove");
    git(&command.split(' ').collect::<Vec<_>>());
    assert!(git(&["log", "--format=%s"]).contains("agent.rs"));
}

/// The next agent gets its own Git folder, but nothing of the last one is lost.
#[tokio::test]
async fn work_that_never_got_onto_the_branch_is_named_at_the_next_start() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    let opening = site.open().await;
    let agent = git_of(&opening.place);
    let ask = |words: &[&str]| site.world.agent_git(&agent, words);
    ask(&["checkout", "--quiet", "--detach"]);
    site.world.agent_work(&agent, "lost.rs");
    ask(&["checkout", "--quiet", BRANCH]);

    let next = site.open().await;

    let [note] = &next.notes[..] else {
        panic!("{:?}", next.notes);
    };
    let (_, folder) = note.split_once("keeps them in ").expect("a place");
    assert!(Path::new(folder.trim_end_matches('.')).exists(), "{note}");
}

#[tokio::test]
async fn a_work_folder_is_known_by_its_path() {
    let site = Site::new().await;
    site.make().await;
    let folder = site.folder().await;
    let branch = async |path: &Path| site.folders.branch_at("shop/pay", path).await;
    assert_eq!(branch(&folder).await, Ok(Some(BRANCH.into())));
    assert_eq!(branch(&site.world.path("repo")).await, Ok(None));
}

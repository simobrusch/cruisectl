//! The work folder of a story while its agent works in a terminal.

use super::*;
use crate::agent::AgentPlace;
use crate::engine::hosting::folders::Beside;
use crate::engine::hosting::folders::live::{LiveFolders, MERGE, Opening};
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
async fn an_agent_in_a_terminal_gets_the_programs_that_the_settings_name() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    let tools = site.world.path("home/tools");
    let more = format!("tools = [\"{}\"]", tools.display());
    site.write_settings(settings(&site.world, &more));

    let refused = LiveFolders::open(&site.folders, &place()).await;
    let why = refused.err().expect("the folder is missing").why;
    assert!(why.contains("tools is missing"), "{why}");

    fs::create_dir_all(&tools).expect("folder");
    assert_eq!(site.open().await.place.tools, [tools]);
}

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

    let first = site.open().await;
    // The first agent may not have started, and the second one lacks the same.
    let second = site.open().await;

    let [filters, repos] = &first.notes[..] else {
        panic!("{:?}", first.notes);
    };
    assert!(filters.contains("Git LFS"), "{filters}");
    assert_eq!(
        repos,
        "Other repos inside of this one are empty for the agent: libs/tax."
    );
    assert_eq!(second.notes, first.notes);
}

/// The failure of a start that the user can do something about.
async fn refused(site: &Site) -> String {
    let refused = LiveFolders::open(&site.folders, &place()).await;
    let failure = refused.expect_err("a refusal");
    assert!(!failure.again, "{failure:?}");
    failure.why
}

/// What stands between these words.
fn between<'a>(text: &'a str, before: &str, after: &str) -> &'a str {
    let part = text
        .split_once(before)
        .and_then(|(_, rest)| rest.split_once(after));
    let Some((part, _)) = part else {
        panic!("{text}");
    };
    part
}

/// The agent of before was stopped for it, so the user reads this right after that.
#[tokio::test]
async fn after_another_checkout_the_user_hears_how_an_agent_can_start_again() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    let opening = site.open().await;
    let git = |words: &[&str]| site.user_git(&opening.place, words);
    git(&["checkout", "--quiet", "-b", "another"]);

    let why = refused(&site).await;

    let folder = opening.place.folder.display().to_string();
    assert_eq!(between(&why, "in the work folder ", ". Run"), folder);
    let command = between(&why, "Run \"git ", "\" there");
    git(&command.split(' ').collect::<Vec<_>>());
    site.open().await;
}

/// A session has no work that could be dropped.
#[tokio::test]
async fn without_its_repo_a_session_only_says_to_bring_it_back() {
    let site = Site::new().await;
    site.write_settings(String::new());
    let folders = Beside::new(site.folders);
    let text = "Your settings have no repo shop/pay any more, or its folder is missing. Bring it \
         back";
    let whys = [
        LiveFolders::open(&folders, &place()).await.err(),
        folders.look(&place()).await.err(),
        folders.take_over(&place()).await.err(),
        folders.branch_at("shop/pay", Path::new("/pay")).await.err(),
    ];
    for failure in whys {
        assert_eq!(failure.expect("a refusal").why, text);
    }
}

/// A file with a secret in it would stay in the history, also if a later commit deletes it.
#[test]
fn the_user_looks_at_the_files_before_all_of_them_are_committed() {
    let (look, rest) = MERGE.split_once("move away").expect("what to do with them");
    assert_eq!(commands_in(look), ["status"]);
    let rest = commands_in(rest);
    assert_eq!(
        rest,
        ["add --all", "commit -m agent", "merge refs/agent/head"]
    );
}

/// Both have commits and files that nobody has committed, and the agent has a new file and a
/// changed one.
fn both_work(site: &Site, place: &AgentPlace) {
    let agent = git_of(place);
    site.world.agent_work(&agent, "agent.rs");
    site.world.agent_work(&agent, "total.rs");
    let own = place.folder.join("own.rs");
    fs::write(&own, "own\n").expect("write");
    site.user_git(place, &["add", "own.rs"]);
    site.user_git(place, &["commit", "--quiet", "-m", "own"]);
    fs::write(own, "own and later\n").expect("write");
}

fn commands_in(told: &str) -> Vec<&str> {
    let parts = told.split('"');
    parts.filter_map(|part| part.strip_prefix("git ")).collect()
}

/// Runs the commands of a text as they stand there, and nothing else.
fn do_as_told(site: &Site, place: &AgentPlace, told: &str) {
    let commands = commands_in(told);
    assert_eq!(commands.len(), 4, "{told}");
    for command in commands {
        site.user_git(place, &command.split(' ').collect::<Vec<_>>());
    }
}

#[track_caller]
fn has_all_of_both(site: &Site, place: &AgentPlace) {
    let log = site.user_git(place, &["log", "--format=%s"]);
    for work in ["agent.rs", "total.rs", "own"] {
        assert!(log.lines().any(|line| line == work), "{work}: {log}");
    }
    let files = [
        ("agent.rs", "agent.rs"),
        ("total.rs", "total.rs"),
        ("own.rs", "own and later\n"),
    ];
    for (file, text) in files {
        let now = fs::read_to_string(place.folder.join(file)).expect("a file");
        assert_eq!(now, text, "{file}");
    }
}

#[tokio::test]
async fn after_commits_of_both_the_user_hears_how_an_agent_can_start_again() {
    for wants_them in [true, false] {
        let site = Site::new().await;
        if !has_sandbox(&site.world.git) {
            return;
        }
        let opening = site.open().await;
        both_work(&site, &opening.place);

        let why = refused(&site).await;

        let folder = opening.place.folder.display().to_string();
        assert_eq!(between(&why, "The folder for that is ", ". If"), folder);
        if wants_them {
            do_as_told(&site, &opening.place, &why);
            has_all_of_both(&site, &opening.place);
        } else {
            let own = between(&why, "on purpose, move ", " away");
            fs::rename(own, site.world.path("aside")).expect("move");
        }
        site.open().await;
        let log = site.user_git(&opening.place, &["log", "--format=%s"]);
        assert_eq!(log.contains("agent.rs"), wants_them);
    }
}

/// Such as a branch of its own.
#[tokio::test]
async fn after_other_work_of_an_agent_the_user_hears_how_the_next_one_can_start() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    let opening = site.open().await;
    let agent = git_of(&opening.place);
    let ask = |words: &[&str]| site.world.agent_git(&agent, words);
    ask(&["checkout", "--quiet", "-b", "spare"]);
    site.world.agent_work(&agent, "spare.rs");
    ask(&["checkout", "--quiet", BRANCH]);

    let why = refused(&site).await;

    let own = between(&why, "after you have moved ", " away");
    fs::rename(own, site.world.path("aside")).expect("move");
    site.open().await;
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
    both_work(&site, &opening.place);
    let own = site.head(&opening.place);

    let told = site.folders.take_over(&place()).await.expect("a look");

    let told = told.expect("words");
    assert!(
        told.contains("You and the agent both made commits"),
        "{told}"
    );
    assert_eq!(site.head(&opening.place), own, "nothing is replaced");
    do_as_told(&site, &opening.place, &told);
    has_all_of_both(&site, &opening.place);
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

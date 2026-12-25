//! The steps of a work with real Git, a bare repo as GitHub and real tests.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::time::sleep;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::*;
use crate::agent::Runner;
use crate::config::{Config, explain};
use crate::domain::Sha;
use crate::domain::fixtures::key;
use crate::domain::weakened::{WeakChange, WeakKind};
use crate::domain::work::{Merged, WorkId, WorkPlace};
use crate::engine::works::{Cut, Folders};
use crate::git::tests::world::{World, environment, has_sandbox};
use crate::git::{Address, Repo, Store, WorkFolders};
use crate::pty::Network;

mod crashes;
mod failures;
mod leftovers;
mod live;

const BRANCH: &str = "feat/PAY-142-round-totals";

pub struct Site {
    pub world: World,
    pub folders: GitFolders,
    /// The settings of the user, as text.
    pub settings: Arc<Mutex<String>>,
}

impl Site {
    async fn new() -> Self {
        Self::with("").await
    }

    /// With this in the settings of the repo.
    pub async fn with(more: &str) -> Self {
        let world = World::new().await;
        world.append(
            "home/settings",
            "[user]\nname = Robin\nemail = robin@example.com",
        );
        fs::create_dir(world.path("shop")).expect("folder");
        symlink(world.path("remote"), world.path("shop/pay")).expect("link");
        let site = Self {
            settings: Arc::new(Mutex::new(settings(&world, more))),
            folders: folders(&world, &Arc::default()),
            world,
        };
        site.set_remote("shop/pay");
        Self {
            folders: folders(&site.world, &site.settings),
            ..site
        }
    }

    fn set_remote(&self, name: &str) {
        let remote = self.world.path(name).display().to_string();
        let words = ["remote", "set-url", "origin", &remote];
        self.world.git_in("repo", &words);
    }

    fn write_settings(&self, text: String) {
        *self.settings.lock().expect("no panic") = text;
    }

    /// Where the work folders of the engine are.
    async fn folder(&self) -> PathBuf {
        self.folder_of(BRANCH).await
    }

    pub async fn folder_of(&self, branch: &str) -> PathBuf {
        let repo = Repo {
            address: Address::parse(self.world.path("shop/pay").to_str().expect("text"))
                .expect("address"),
            ..self.world.repo.clone()
        };
        let store = Store::open(self.world.git.clone(), &self.world.path("works"), &repo).await;
        let folder = WorkFolders::new(store.expect("open")).find(branch).await;
        folder.expect("a look").expect("a folder").path().into()
    }

    async fn write(&self, name: &str, text: &str) {
        let file = self.folder().await.join(name);
        fs::create_dir_all(file.parent().expect("a folder")).expect("folder");
        fs::write(file, text).expect("write");
    }

    async fn read(&self, name: &str) -> String {
        fs::read_to_string(self.folder().await.join(name)).expect("read")
    }

    async fn make(&self) -> Sha {
        self.folders.make(&place()).await.expect("make").base
    }

    /// Commits all files as they are now.
    async fn commit(&self, since: &Sha) -> Sha {
        let tree = self.folders.tree(&place()).await.expect("tree");
        let committed = self.folders.commit(&place(), since, &tree, "Round").await;
        committed.expect("commit").expect("a commit")
    }

    /// Somebody changes main on GitHub.
    fn main_moves(&self, name: &str, text: &str) -> Sha {
        self.world.write(&format!("repo/{name}"), text);
        self.world.git_in("repo", &["add", "."]);
        self.world
            .git_in("repo", &["commit", "--quiet", "-m", "main moves"]);
        self.world
            .git_in("repo", &["push", "--quiet", "origin", "main"]);
        self.on_github("main").expect("a commit")
    }

    fn on_github(&self, branch: &str) -> Option<Sha> {
        let has_it = self.world.has_branch("remote", branch);
        has_it.then(|| Sha(self.world.commit_of("remote", branch).to_string()))
    }
}

fn settings(world: &World, more: &str) -> String {
    let path = world.path("repo").display().to_string();
    format!("[[repos]]\npath = \"{path}\"\ngithub = \"shop/pay\"\n{more}\n")
}

/// In a data folder of its own, so that nothing is linked yet.
fn folders(world: &World, text: &Arc<Mutex<String>>) -> GitFolders {
    let (text, home) = (text.clone(), world.path("home"));
    let read = move |_| {
        let text = text.lock().expect("no panic").clone();
        let config = Config::parse(&text, Some(&home));
        config.map_err(|problems| explain(Path::new("config.toml"), &problems, ""))
    };
    let env = environment(&world.root, &[]);
    let text = |part: std::ffi::OsString| part.into_string().expect("text");
    let env = env
        .into_iter()
        .map(|(name, value)| (text(name), text(value)));
    let data = world.path("works");
    let runner = Runner::new(&data, env.collect());
    GitFolders::new(&data, Arc::new(runner), Arc::new(read)).with_git(world.git.clone())
}

fn place() -> WorkPlace {
    WorkPlace {
        id: WorkId(Uuid::from_u128(7)),
        story: key("PAY-142"),
        repo: "shop/pay".into(),
        branch: BRANCH.into(),
    }
}

#[tokio::test]
async fn a_new_work_begins_with_the_newest_files_of_main() {
    let site = Site::new().await;
    let main = site.main_moves("total.rs", "newer\n");

    let start = site.folders.make(&place()).await.expect("make");

    assert_eq!(start.base, main);
    assert_eq!(site.read("total.rs").await, "newer\n");
    let tree = site.folders.tree(&place()).await;
    assert_eq!(tree, Ok(start.tree.clone()));
    assert_eq!(site.folders.find(&place()).await, Ok(Some(start)));
    assert_eq!(site.on_github(BRANCH), None);
}

/// As after a crash between the folder and the note of it.
#[tokio::test]
async fn a_folder_that_was_just_made_is_found() {
    let site = Site::new().await;
    assert_eq!(site.folders.find(&place()).await, Ok(None));
    let first = site.folders.make(&place()).await.expect("make");
    site.main_moves("other.rs", "other\n");
    assert_eq!(site.folders.find(&place()).await, Ok(Some(first)));
}

/// What a dropped work left on the same branch isn't taken over unseen.
#[tokio::test]
async fn a_folder_with_changes_is_a_question() {
    let site = Site::new().await;
    let base = site.make().await;
    site.write("new.rs", "new\n").await;
    let is_asked = async || {
        assert_eq!(site.folders.find(&place()).await, Ok(None));
        let failure = site.folders.make(&place()).await.expect_err("a question");
        assert!(!failure.again, "{failure:?}");
        let folder = site.folder().await.display().to_string();
        assert!(failure.why.contains(&folder), "{failure:?}");
    };
    is_asked().await;
    site.commit(&base).await;
    is_asked().await;
    assert_eq!(site.read("new.rs").await, "new\n");
}

#[tokio::test]
async fn a_branch_that_is_on_github_already_is_a_question() {
    let site = Site::new().await;
    let refs = format!("refs/heads/main:refs/heads/{BRANCH}");
    site.world
        .git_in("repo", &["push", "--quiet", "origin", &refs]);
    let failure = site.folders.make(&place()).await.expect_err("a question");
    assert_eq!(failure.why, "The branch exists at the remote already");
    assert!(!failure.again);
}

#[tokio::test]
async fn the_files_are_committed_and_pushed() {
    let site = Site::new().await;
    let base = site.make().await;
    site.write("new.rs", "new\n").await;

    let commit = site.commit(&base).await;

    let newest = site.folders.newest(&place()).await.expect("a look");
    assert_eq!(
        (&newest.commit, &newest.parents[..]),
        (&commit, &[base][..])
    );
    assert_eq!(site.folders.tree(&place()).await, Ok(newest.tree.clone()));
    assert_eq!(site.folders.remote(&place()).await, Ok(None));
    assert_eq!(site.folders.push(&place(), &commit).await, Ok(()));
    let remote = site.folders.remote(&place()).await;
    assert_eq!(remote, Ok(Some(commit.clone())));
    assert_eq!(site.on_github(BRANCH), Some(commit.clone()));
    let place = place();
    let again = site.folders.commit(&place, &commit, &newest.tree, "Round");
    assert_eq!(again.await, Ok(None));
}

#[tokio::test]
async fn files_that_changed_after_the_tests_are_not_committed() {
    let site = Site::new().await;
    let base = site.make().await;
    site.write("new.rs", "tested\n").await;
    let tested = site.folders.tree(&place()).await.expect("tree");
    site.write("new.rs", "not tested\n").await;

    let refused = site.folders.commit(&place(), &base, &tested, "Round").await;

    let failure = refused.expect_err("a question");
    assert!(failure.why.contains("hand it back"), "{failure:?}");
    assert!(!failure.again);
    let newest = site.folders.newest(&place()).await.expect("a look");
    assert_eq!(newest.commit, base);
}

/// The next look at GitHub finds the commit, and that is the better question.
#[tokio::test]
async fn a_commit_of_somebody_else_stops_the_push() {
    let site = Site::new().await;
    let base = site.make().await;
    site.write("new.rs", "new\n").await;
    let commit = site.commit(&base).await;
    site.folders.push(&place(), &commit).await.expect("push");
    let theirs = Sha(site.world.colleague_pushes(BRANCH).to_string());
    site.write("new.rs", "newer\n").await;
    let next = site.commit(&commit).await;

    let failure = site.folders.push(&place(), &next).await.expect_err("no");

    assert!(failure.again, "{failure:?}");
    assert_eq!(site.on_github(BRANCH), Some(theirs.clone()));
    assert_eq!(site.folders.remote(&place()).await, Ok(Some(theirs)));
}

#[tokio::test]
async fn main_is_merged_as_it_is_on_github_now() {
    let site = Site::new().await;
    let base = site.make().await;
    let nothing = site.folders.merge_main(&place(), &base).await;
    assert_eq!(nothing, Ok(Merged::Nothing));
    site.write("new.rs", "new\n").await;
    let head = site.commit(&base).await;
    let main = site.main_moves("other.rs", "other\n");

    let merged = site.folders.merge_main(&place(), &head).await;

    let newest = site.folders.newest(&place()).await.expect("a look");
    let expected = Merged::Done {
        commit: newest.commit,
        tree: newest.tree,
    };
    assert_eq!(merged, Ok(expected));
    assert_eq!(newest.parents, [head, main]);
    assert_eq!(site.read("other.rs").await, "other\n");
}

#[tokio::test]
async fn a_conflict_waits_for_the_agent_and_ends_with_the_commit() {
    let site = Site::new().await;
    let base = site.make().await;
    site.write("total.rs", "ours\n").await;
    let head = site.commit(&base).await;
    let main = site.main_moves("total.rs", "theirs\n");
    let merged = site.folders.merge_main(&place(), &head).await;
    let tree = site.folders.tree(&place()).await.expect("tree");
    let files = vec!["total.rs".into()];
    assert_eq!(merged, Ok(Merged::Conflict { files, tree }));

    // It is left, and nothing of it stays.
    let left = site.folders.leave_merge(&place(), Some(&head)).await;
    assert_eq!(left, Ok(()));
    assert_eq!(site.read("total.rs").await, "ours\n");
    let again = site.folders.leave_merge(&place(), Some(&head)).await;
    assert_eq!(again, Ok(()), "there is none any more");

    let merged = site.folders.merge_main(&place(), &head).await;
    assert!(matches!(merged, Ok(Merged::Conflict { .. })), "{merged:?}");
    site.write("total.rs", "ours\ntheirs\n").await;
    let commit = site.commit(&head).await;
    let newest = site.folders.newest(&place()).await.expect("a look");
    assert_eq!((newest.commit, newest.parents), (commit, vec![head, main]));
}

#[tokio::test]
async fn a_repo_is_only_used_as_long_as_the_settings_have_it() {
    let site = Site::new().await;
    site.make().await;
    site.write_settings(String::new());
    let failure = site.folders.tree(&place()).await.expect_err("no");
    let text = "Your settings have no repo shop/pay any more, or its folder is missing. Bring it \
         back, or drop this work";
    assert_eq!((&*failure.why, failure.again), (text, false));
}

#[tokio::test]
async fn settings_that_can_not_be_read_are_tried_again() {
    let site = Site::new().await;
    site.make().await;
    site.write_settings("repos = 1".into());
    let failure = site.folders.tree(&place()).await.expect_err("no");
    assert!(failure.again, "{failure:?}");
}

#[tokio::test]
async fn a_folder_that_pushes_to_another_repo_is_refused() {
    let site = Site::new().await;
    fs::create_dir(site.world.path("robin")).expect("folder");
    symlink(site.world.path("remote"), site.world.path("robin/pay")).expect("link");
    site.set_remote("robin/pay");
    let failure = site.folders.make(&place()).await.expect_err("no");
    assert!(!failure.again);
    let text = "doesn't push to shop/pay. Its remote is";
    assert!(failure.why.contains(text), "{failure:?}");
}

#[tokio::test]
async fn the_tests_of_the_settings_decide() {
    for (command, passes) in [("test -f total.rs", true), ("test -f gone.rs", false)] {
        let site = Site::with(&format!("test = \"{command}\"")).await;
        if !has_sandbox(&site.world.git) {
            return;
        }
        site.make().await;
        let stop = CancellationToken::new();
        let tested = site.folders.test(&place(), stop.clone()).await;
        assert_eq!(tested, Ok(Cut::Done(passes)), "{command}");
        stop.cancel();
        let stopped = site.folders.test(&place(), stop).await;
        assert_eq!(stopped, Ok(Cut::Stopped));
    }
}

#[tokio::test]
async fn without_a_test_command_nothing_fails() {
    let site = Site::new().await;
    site.make().await;
    let stop = CancellationToken::new();
    let tested = site.folders.test(&place(), stop).await;
    assert_eq!(tested, Ok(Cut::Done(true)));
}

#[tokio::test]
async fn each_step_gets_an_empty_folder_for_its_own_files() {
    let site = Site::with("package_servers = [\"registry.npmjs.org\"]").await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    site.make().await;
    let first = site.folders.agent_place(&place()).await.expect("a place");
    assert_eq!(first.folder, site.folder().await);
    assert_eq!(first.network.hosts, ["registry.npmjs.org"]);
    fs::create_dir(first.temp.join("deep")).expect("folder");
    fs::write(first.temp.join("deep/left.txt"), "left").expect("write");

    let second = site.folders.agent_place(&place()).await.expect("a place");

    let mut left = fs::read_dir(&second.temp).expect("a folder");
    assert!(left.next().is_none());
    assert!(!first.folder.starts_with(&second.temp));
    assert!(!second.temp.starts_with(&first.folder));
}

struct Ended(Child);

impl Drop for Ended {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A program that runs until this is dropped, and is shown this folder.
fn in_sandbox(folder: &Path) -> Ended {
    let mut command = Command::new("bwrap");
    command.args(["--die-with-parent", "--unshare-pid", "--ro-bind", "/", "/"]);
    command.arg("--bind").arg(folder).arg(folder);
    command.args(["sh", "-c", "echo on && exec sleep 100"]);
    let mut program = Ended(command.stdout(Stdio::piped()).spawn().expect("bwrap"));
    let mut told = [0; 3];
    let output = program.0.stdout.as_mut().expect("output");
    std::io::Read::read_exact(output, &mut told).expect("it runs");
    program
}

#[tokio::test]
async fn a_program_in_the_sandbox_of_the_folder_is_noticed() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    site.make().await;
    assert_eq!(site.folders.is_quiet(&place()).await, Ok(true));
    let folder = site.folder().await;
    let program = in_sandbox(&folder);

    assert_eq!(site.folders.is_quiet(&place()).await, Ok(false));

    drop(program);
    let began = Instant::now();
    while site.folders.is_quiet(&place()).await != Ok(true) {
        assert!(began.elapsed() < Duration::from_secs(20), "it still runs");
        sleep(Duration::from_millis(50)).await;
    }
}

/// With the sandbox that agents and tests really get, and a Git folder that is made up.
#[tokio::test]
async fn the_sandbox_of_a_step_is_noticed() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    site.make().await;
    let (git, temp) = (site.world.path("made-up"), site.world.path("temp"));
    fs::create_dir(&git).expect("folder");
    fs::create_dir(&temp).expect("folder");
    let agent = AgentPlace {
        folder: site.folder().await,
        git,
        covered: Vec::new(),
        reads: Vec::new(),
        temp,
        network: Network::default(),
    };
    let (stop, limit) = (CancellationToken::new(), Duration::from_secs(60));
    let runner = &site.folders.runner;
    let run = runner.run_test(&agent, "sleep 30", limit, stop.clone());
    let look = async {
        let began = Instant::now();
        while site.folders.is_quiet(&place()).await == Ok(true) {
            assert!(began.elapsed() < Duration::from_secs(20), "never noticed");
            sleep(Duration::from_millis(50)).await;
        }
        stop.cancel();
    };
    let (end, ()) = tokio::join!(run, look);
    assert!(end.is_ok());
    assert_eq!(site.folders.is_quiet(&place()).await, Ok(true));
}

const TESTS: &str = "#[test]\nfn it_rounds() {\n    assert_eq!(1, 1);\n}\n\
     #[test]\nfn it_adds() {\n    assert_eq!(2, 2);\n}\n";

#[tokio::test]
async fn a_test_that_is_gone_is_a_weakened_check() {
    let site = Site::new().await;
    site.main_moves("tests/total.rs", TESTS);
    let base = site.make().await;
    site.write("new.rs", "pub fn new() {}\n").await;
    let head = site.commit(&base).await;
    assert_eq!(site.folders.inspect(&place()).await, Ok(vec![]));

    let one = TESTS.split_inclusive("}\n").next().expect("a test");
    site.write("tests/total.rs", one).await;
    let head = site.commit(&head).await;
    let weak = site.folders.inspect(&place()).await.expect("a look");
    let [WeakChange::Check(gone)] = &weak[..] else {
        panic!("one test: {weak:?}");
    };
    assert_eq!(
        (gone.kind, &*gone.path),
        (WeakKind::TestGone, "tests/total.rs")
    );
    assert!(gone.words.contains("it_adds"), "{}", gone.words);

    // The same again, and with a workflow it is one more.
    site.write("other.rs", "pub fn other() {}\n").await;
    let head = site.commit(&head).await;
    assert_eq!(site.folders.inspect(&place()).await, Ok(weak.clone()));
    site.write(".github/workflows/ci.yml", "on: push\n").await;
    site.commit(&head).await;
    let more = site.folders.inspect(&place()).await.expect("a look");
    assert_eq!((more.len(), &more[..1]), (2, &weak[..]));
}

/// An agent can have worked for hours since the folder was made.
#[tokio::test]
async fn checks_that_main_got_meanwhile_count() {
    let site = Site::new().await;
    site.main_moves("scripts/check.sh", "cargo test\n");
    let base = site.make().await;
    let steps = "jobs:\n  a:\n    runs-on: x\n    steps:\n      - run: ./scripts/check.sh\n";
    site.main_moves(".github/workflows/ci.yml", &format!("on: push\n{steps}"));
    site.write("scripts/check.sh", "true\n").await;
    site.commit(&base).await;
    let weak = site.folders.inspect(&place()).await.expect("a look");
    assert_eq!(weak.len(), 1);
}

/// It must not be taken for one in which nothing was weakened.
#[tokio::test]
async fn without_the_newest_main_nobody_inspects() {
    let site = Site::new().await;
    site.make().await;
    fs::rename(site.world.path("remote"), site.world.path("away")).expect("rename");
    let failure = site.folders.inspect(&place()).await.expect_err("no");
    assert!(failure.again, "{failure:?}");
}

/// An agent could name it nowhere any more, so what main says counts.
#[tokio::test]
async fn a_script_that_the_checks_of_main_run_is_one_of_the_checks() {
    let site = Site::with("test = \"./scripts/check.sh\"").await;
    site.main_moves("scripts/check.sh", "cargo test\n");
    let base = site.make().await;
    site.write("scripts/check.sh", "true\n").await;
    site.commit(&base).await;
    let weak = site.folders.inspect(&place()).await.expect("a look");
    assert_eq!(weak.len(), 1);
}

/// The change itself has nothing to do with it, but nobody can know that.
#[tokio::test]
async fn a_script_of_main_that_is_no_text_makes_every_change_ask() {
    let site = Site::with("test = \"./scripts/check.sh\"").await;
    site.main_moves("scripts/check.sh", "cargo test\0\n");
    let base = site.make().await;
    site.write("new.rs", "pub fn new() {}\n").await;
    site.commit(&base).await;
    let weak = site.folders.inspect(&place()).await.expect("a look");
    let [WeakChange::Controls(controls)] = &weak[..] else {
        panic!("one question: {weak:?}");
    };
    let words = &controls.files[0].words;
    assert!(
        words.iter().any(|words| words.contains("is no text")),
        "{words:?}"
    );
}

/// Whether it is still the same test, nobody can say.
#[tokio::test]
async fn a_test_that_nobody_can_read_any_more_asks() {
    let site = Site::new().await;
    site.main_moves("tests/total.rs", TESTS);
    let base = site.make().await;
    site.write("tests/total.rs", "\0").await;
    site.commit(&base).await;
    let weak = site.folders.inspect(&place()).await.expect("a look");
    let [WeakChange::Check(gone)] = &weak[..] else {
        panic!("one test: {weak:?}");
    };
    assert_eq!(gone.kind, WeakKind::Unreadable);
}

/// The change is in the file that the link leads to.
#[tokio::test]
async fn a_script_behind_a_link_is_one_of_the_checks() {
    for (link, to, script) in [
        ("scripts", "tools", "tools/check.sh"),
        ("scripts/check.sh", "../tools/real", "tools/real"),
    ] {
        let site = Site::with("test = \"./scripts/check.sh\"").await;
        let link = site.world.path(&format!("repo/{link}"));
        fs::create_dir_all(link.parent().expect("a folder")).expect("folder");
        symlink(to, link).expect("link");
        site.main_moves(script, "cargo test\n");
        let base = site.make().await;
        site.write(script, "true\n").await;
        site.commit(&base).await;
        let weak = site.folders.inspect(&place()).await.expect("a look");
        let [WeakChange::Controls(controls)] = &weak[..] else {
            panic!("one question: {weak:?}");
        };
        assert_eq!(controls.files[0].path, script);
    }
}

#[tokio::test]
async fn settings_in_an_old_character_set_still_name_files() {
    let site = Site::new().await;
    let settings = b"// f\xfcr\nmodule.exports = { setupFilesAfterEnv: ['./qa/setup.js'] };\n";
    fs::write(site.world.path("repo/jest.config.js"), settings).expect("write");
    site.main_moves("qa/setup.js", "beforeEach(failOnConsole);\n");
    let base = site.make().await;
    site.write("new.rs", "pub fn new() {}\n").await;
    let head = site.commit(&base).await;
    assert_eq!(site.folders.inspect(&place()).await, Ok(vec![]));
    site.write("qa/setup.js", "\n").await;
    site.commit(&head).await;
    let weak = site.folders.inspect(&place()).await.expect("a look");
    assert_eq!(weak.len(), 1);
}

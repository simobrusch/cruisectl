//! What works, agents and earlier engines have left, and what of it has to stay.

use jiff::Timestamp;

use super::*;

fn names_in(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<_> = entries
        .map(|entry| entry.file_name().into_string().expect("text"))
        .collect();
    names.sort();
    names
}

impl Site {
    fn trash(&self) -> PathBuf {
        self.world.path("works/trash/shop/pay")
    }

    fn agent_temp(&self) -> PathBuf {
        self.world.path("works").join("agent-temp")
    }

    /// How many folders steps and tests have for their own files.
    pub fn temps(&self) -> usize {
        names_in(&self.agent_temp()).len()
    }

    /// The engine after this one.
    pub fn next(&self) -> GitFolders {
        folders(&self.world, &self.settings)
    }
}

fn agent_place(folder: PathBuf, temp: PathBuf) -> AgentPlace {
    AgentPlace {
        git: folder.join(".git"),
        folder,
        covered: Vec::new(),
        reads: Vec::new(),
        tools: Vec::new(),
        temp,
        network: Network::default(),
    }
}

/// A deletion of an earlier step that is still at work can't hit it.
#[tokio::test]
async fn each_step_has_another_folder_for_its_own_files() {
    let site = Site::new().await;
    let first = site.folders.temps.create().await.expect("a folder");
    fs::write(first.join("left.txt"), "left").expect("write");
    let second = site.folders.temps.create().await.expect("a folder");
    assert_ne!(first, second);
    assert_eq!(names_in(&second), Vec::<String>::new());
    assert_eq!(names_in(&first), ["left.txt"]);
}

/// Programs make sockets in their folder, and the whole path of one can have 107
/// characters.
#[tokio::test]
async fn the_name_of_a_folder_for_a_step_is_short() {
    let site = Site::new().await;
    let folder = site.folders.temps.create().await.expect("a folder");
    let name = folder.file_name().expect("a name");
    assert!(name.len() < 20, "{}", name.display());
}

#[tokio::test]
async fn what_a_step_has_left_is_gone_after_it() {
    let site = Site::new().await;
    let temp = site.folders.temps.create().await.expect("a folder");
    let other = site.folders.temps.create().await.expect("a folder");
    fs::create_dir(temp.join("deep")).expect("folder");
    fs::write(temp.join("deep/left.txt"), "left").expect("write");

    let place = agent_place(site.world.path("repo"), temp.clone());
    site.folders.leave_place(&place).await;

    assert!(!temp.exists());
    assert!(other.exists(), "that step still runs");
}

/// They stay after a crash, or if nobody could delete them.
#[tokio::test]
async fn what_the_steps_of_an_earlier_engine_left_is_gone_after_the_start() {
    let site = Site::new().await;
    let old = site.folders.temps.create().await.expect("a folder");
    fs::write(old.join("left.txt"), "left").expect("write");
    let of_user = site.agent_temp().join("notes");
    fs::create_dir(&of_user).expect("folder");
    let next = site.next();
    let running = next.temps.create().await.expect("a folder");

    next.clean_up().await;

    assert!(!old.exists());
    assert!(running.exists(), "a step of this engine uses it");
    assert!(of_user.exists(), "it isn't ours");
}

#[tokio::test]
async fn a_folder_in_which_a_program_still_runs_stays() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    let temp = site.folders.temps.create().await.expect("a folder");
    let program = in_sandbox(&temp);

    let place = agent_place(site.world.path("repo"), temp.clone());
    site.folders.leave_place(&place).await;
    site.next().clean_up().await;
    assert!(temp.exists());

    drop(program);
    let began = Instant::now();
    while temp.exists() {
        assert!(began.elapsed() < Duration::from_secs(20), "it stays");
        site.next().clean_up().await;
    }
}

/// The user has dropped a work that had just begun, and hands the story over again.
#[tokio::test]
async fn an_untouched_folder_from_earlier_makes_room_for_a_new_one() {
    let site = Site::new().await;
    site.make().await;
    let main = site.main_moves("other.rs", "other\n");

    let start = site.folders.make(&place()).await.expect("make");

    assert_eq!(start.base, main);
    assert_eq!(site.read("other.rs").await, "other\n");
    assert_eq!(names_in(&site.trash()).len(), 1, "the old one isn't lost");
}

/// They could let tests pass, but they can also be all that the user has of them.
#[tokio::test]
async fn an_earlier_folder_with_files_that_git_ignores_is_a_question() {
    let site = Site::new().await;
    site.main_moves(".gitignore", "*.local\n");
    site.make().await;
    site.write("keys.local", "mine\n").await;

    let failure = site.folders.make(&place()).await.expect_err("a question");

    assert!(!failure.again, "{failure:?}");
    let folder = site.folder().await.display().to_string();
    assert!(failure.why.contains(&folder), "{failure:?}");
    assert_eq!(site.read("keys.local").await, "mine\n");
}

#[tokio::test]
async fn an_earlier_folder_in_which_a_program_still_runs_stays() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    site.make().await;
    let _program = in_sandbox(&site.folder().await);
    let failure = site.folders.make(&place()).await.expect_err("not yet");
    assert!(failure.again, "{failure:?}");
    assert_eq!(names_in(&site.trash()), Vec::<String>::new());
}

fn in_two_weeks() -> Timestamp {
    Timestamp::now() + Duration::from_secs(15 * 24 * 60 * 60)
}

#[tokio::test]
async fn the_trash_is_emptied_after_two_weeks() {
    let site = Site::new().await;
    for _ in 0..3 {
        site.make().await;
    }

    site.next().clean_up().await;
    assert_eq!(names_in(&site.trash()).len(), 2);

    site.next().clean_up_at(in_two_weeks()).await;
    assert_eq!(names_in(&site.trash()), Vec::<String>::new());
    let folder = site.folders.find(&place()).await.expect("a look");
    assert!(folder.is_some(), "it isn't in the trash");
}

/// Another program can have the file open, wherever it runs.
#[tokio::test]
async fn what_the_user_writes_in_a_folder_that_was_moved_is_never_deleted() {
    let site = Site::new().await;
    site.make().await;
    site.make().await;
    let moved = site.trash().join(&names_in(&site.trash())[0]);
    fs::write(moved.join("total.rs"), "hours of work\n").expect("write");

    site.next().clean_up_at(in_two_weeks()).await;

    let text = fs::read_to_string(moved.join("total.rs"));
    assert_eq!(text.expect("it is there"), "hours of work\n");
}

/// It would go along to the trash, and the user would work on there.
#[tokio::test]
async fn an_earlier_folder_with_an_open_terminal_stays() {
    let site = Site::new().await;
    site.main_moves("src/new.rs", "new\n");
    let base = site.make().await;
    let deep = site.folder().await.join("src");
    let mut shell = Command::new("sleep");
    let shell = shell.arg("100").current_dir(&deep).spawn();
    let shell = Ended(shell.expect("sleep"));

    let failure = site.folders.make(&place()).await.expect_err("a question");

    assert!(!failure.again, "{failure:?}");
    assert!(failure.why.contains("terminal"), "{failure:?}");
    assert_eq!(names_in(&site.trash()), Vec::<String>::new());
    drop(shell);
    assert_eq!(site.make().await, base);
}

/// Whoever hands no story over never sees anything of it.
#[tokio::test]
async fn without_works_nothing_is_created() {
    let site = Site::new().await;
    site.folders.clean_up().await;
    assert!(!site.world.path("works").exists());
}

/// It can be installed later, or the first try took too long on a busy computer.
#[tokio::test]
async fn a_sandbox_that_works_by_now_is_used() {
    let site = Site::new().await;
    if !has_sandbox(&site.world.git) {
        return;
    }
    let without = || site.world.git.clone().without_sandbox();
    let folders = site.next().with_git(without());
    let path = site.world.path("repo");
    let linked = folders.linked.link(&without(), "shop/pay", path).await;
    assert!(!linked.expect("link").store().has_sandbox());

    let known = folders.linked.folders("shop/pay").await.expect("folders");

    assert!(known.store().has_sandbox());
}

/// The engine has one thread, which also answers the windows.
#[tokio::test]
async fn git_never_works_on_the_thread_of_the_engine() {
    let site = Site::new().await;
    let count = Arc::new(Mutex::new(0));
    let seen = count.clone();
    let each = move || *seen.lock().expect("no panic") += 1;
    let folders = Beside::new(site.next());

    let place = place();
    let made = crate::git::stops::watch(each, Box::pin(folders.make(&place))).await;

    assert!(made.is_ok(), "{made:?}");
    assert_eq!(*count.lock().expect("no panic"), 0);
    let found = folders.find(&place).await.expect("a look");
    assert_eq!(found, Some(made.expect("made")));
}

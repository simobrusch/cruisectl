//! What works, agents and earlier engines have left, and what of it has to stay.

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

    /// The engine after this one.
    fn next(&self) -> GitFolders {
        folders(&self.world, &self.settings)
    }
}

fn agent_place(folder: PathBuf, temp: PathBuf) -> AgentPlace {
    AgentPlace {
        git: folder.join(".git"),
        folder,
        covered: Vec::new(),
        reads: Vec::new(),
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

/// Two weeks are over for one of them.
#[tokio::test]
async fn the_trash_is_emptied_after_the_start() {
    let site = Site::new().await;
    for _ in 0..3 {
        site.make().await;
    }
    let trash = site.trash();
    let names = names_in(&trash);
    let (since, branch) = names[0].split_once('~').expect("a date");
    let since: i64 = since.parse().expect("a number");
    let old = format!("{}~{branch}", since - 15 * 24 * 60 * 60 * 1000);
    fs::rename(trash.join(&names[0]), trash.join(&old)).expect("rename");

    site.next().clean_up().await;

    assert_eq!(names_in(&trash), names[1..]);
    assert_eq!(
        site.folders.find(&place()).await.map(|it| it.is_some()),
        Ok(true)
    );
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

//! Logins of steps that nobody ended, and what can go wrong with their files.

use super::super::copy::StepCopy;
use super::super::home::prepare;
use super::super::keeper::Keeper;
use super::super::verdict::Verdict;
use super::*;
use crate::ai::Program;

impl Stage {
    /// As if the engine had crashed while this step ran.
    fn copy(&self) -> StepCopy {
        let folders = prepare(&self.data, Program::Claude).expect("folders");
        StepCopy::new(&folders, WORK).expect("a copy")
    }

    fn crashed_with(&self, login: &str) {
        write(&self.copy().home().join(".credentials.json"), login);
    }
}

/// As after a crash of the engine.
#[tokio::test]
async fn copies_that_nobody_ended_are_settled_at_the_next_start() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing("");
    stage.people.belongs("renewed", "sam");
    let folders = prepare(&stage.data, Program::Claude).expect("folders");
    let copy = || StepCopy::new(&folders, WORK).expect("a copy");
    let (running, old, renewed) = (copy(), copy(), copy());
    write(
        &renewed.home().join(".credentials.json"),
        &a_login("renewed"),
    );
    let kept = running.home();
    drop((old, renewed));
    write(&folders.steps.join("no folder"), "x");

    assert!(is_done(&stage.run(job()).await));
    assert_eq!(stage.counts(), half_renewed("renewed"));
    // One that still runs keeps its own.
    assert!(kept.exists() && stage.copies() == 1);
}

/// The engine may have no step for a long time, and the copy holds both tokens.
#[tokio::test]
async fn left_logins_can_be_settled_without_a_step() {
    let stage = Stage::new();
    stage.people.belongs("renewed", "sam");
    stage.crashed_with(&a_login("renewed"));
    stage.runner.settle_logins(Program::Claude).await;
    assert_eq!(stage.counts(), half_renewed("renewed"));
    assert_eq!(stage.copies(), 0);
}

#[tokio::test]
async fn nothing_is_made_for_agents_that_nobody_uses() {
    let stage = Stage::new();
    fs::remove_dir_all(stage.data.join("agent-homes")).expect("remove");
    stage.runner.settle_logins(Program::Claude).await;
    assert!(!stage.data.join("agent-homes").exists());
}

#[tokio::test]
async fn the_next_step_tells_what_became_of_a_left_login() {
    if !has_sandbox() {
        return;
    }
    for (name, words) in [
        ("unknown", "was cut off"),
        ("renewed", "log in for agents again"),
    ] {
        let stage = Stage::playing("");
        stage.people.belongs("renewed", "sam");
        stage.crashed_with(&a_login(name));
        let program = stage.fake.root.join("bin/claude");
        let aside = stage.fake.root.join("claude");
        // Also a step that doesn't even start.
        fs::rename(&program, &aside).expect("move");
        let end = stage.run(job()).await;
        failure(&end);
        assert!(
            said(&end).is_some_and(|said| said.contains(words)),
            "{name}"
        );
        // Once is enough.
        fs::rename(&aside, &program).expect("move");
        let end = stage.run(job()).await;
        assert!(is_done(&end) && said(&end).is_none());
    }
}

/// Another engine asks later, and has to know for whose results the token counts.
#[tokio::test]
async fn a_left_token_that_nobody_confirms_counts_for_its_work() {
    let stage = Stage::new();
    stage.people.is_silent(true);
    stage.crashed_with(&a_login("renewed"));
    stage.runner.settle_logins(Program::Claude).await;
    assert_eq!(stage.copies(), 1);
    assert!(stage.holds(WORK, &a_token("renewed")));
    assert!(!stage.holds(OTHER, &a_token("renewed")));
}

/// Too many open files give the same error, and the step may still run.
#[tokio::test]
async fn what_can_not_be_looked_at_is_not_deleted() {
    let stage = Stage::new();
    for name in ["lock", "began", "work"] {
        let copy = stage.copy();
        let folder = copy.home().parent().expect("a folder").to_path_buf();
        fs::remove_file(folder.join(name)).expect("remove");
        fs::create_dir(folder.join(name)).expect("create");
        if name != "lock" {
            drop(copy);
        }
        stage.runner.settle_logins(Program::Claude).await;
        assert!(folder.join("home").exists(), "{name}");
    }
    // It keeps nobody else out.
    if has_sandbox() {
        stage.play("");
        assert!(is_done(&stage.run(job()).await));
    }
}

/// Otherwise a full disk would cost the only copy of it.
#[tokio::test]
async fn a_renewed_login_counts_before_anything_else_is_written() {
    let stage = Stage::new();
    stage.people.belongs("renewed", "sam");
    let copy = stage.copy();
    write(&copy.home().join(".credentials.json"), &a_login("renewed"));
    let began = copy.home().parent().expect("a folder").join("began");
    fs::remove_file(&began).expect("remove");
    fs::create_dir(&began).expect("create");
    let registry = Arc::clone(&stage.people) as _;
    let keeper = Keeper::new(copy, registry, Arc::default(), Duration::ZERO);
    assert_eq!(keeper.finish().await.verdict, Verdict::Renewed);
    assert_eq!(stage.counts(), half_renewed("renewed"));
}

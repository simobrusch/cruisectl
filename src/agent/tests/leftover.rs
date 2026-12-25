//! Logins of steps that nobody ended, and what can go wrong with their files.

use super::super::about::About;
use super::super::copy::StepCopy;
use super::super::home::prepare;
use super::super::keeper::{Keeper, settle};
use super::super::verdict::Verdict;
use super::*;
use crate::ai::Program;

impl Stage {
    /// As if the engine had crashed while this step ran.
    fn copy(&self) -> StepCopy {
        let folders = prepare(&self.data, Program::Claude).expect("folders");
        StepCopy::new(&folders, WORK).expect("a copy")
    }

    /// What the next step says about those of before.
    fn told_later(&self) -> Option<&'static str> {
        let left = self.runner.about_left.lock().expect("no panic");
        left.map(About::text)
    }

    /// A step renewed its login, which counts now, and then the engine ended.
    async fn crashed_after_renewal(&self) {
        self.people.belongs("renewed", "sam");
        let copy = self.copy();
        write(&copy.home().join(".credentials.json"), &a_login("renewed"));
        let registry = Arc::clone(&self.people) as _;
        let mut keeper = Keeper::new(copy, registry, Arc::default(), Duration::ZERO);
        keeper.look(false).await;
        assert_eq!(self.counts(), half_renewed("renewed"));
    }

    fn user_logs_in(&self, name: &str) {
        let folder = self.data.join("agent-homes/claude/sign-in");
        fs::create_dir_all(&folder).expect("create");
        write(&folder.join(".claude.json"), ACCOUNT);
        write(&folder.join(".credentials.json"), &a_login(name));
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

/// What was taken over counts already, and only a part of it could be checked.
#[tokio::test]
async fn a_renewal_is_told_also_if_the_engine_ends_after_it() {
    for (later, what) in [
        (a_login("renewed"), "as it was"),
        (a_login("swapped"), "another account"),
        ("{}".into(), "broken"),
        (a_login("the first login"), "the old one"),
    ] {
        let stage = Stage::new();
        stage.people.belongs("renewed", "sam");
        stage.people.belongs("swapped", "mallory");
        let copy = stage.copy();
        let login = copy.home().join(".credentials.json");
        write(&login, &a_login("renewed"));
        let registry = Arc::clone(&stage.people) as _;
        let mut keeper = Keeper::new(copy, registry, Arc::default(), Duration::ZERO);
        keeper.look(false).await;
        write(&login, &later);
        drop(keeper);

        stage.runner.settle_logins(Program::Claude).await;

        assert_eq!(stage.counts(), half_renewed("renewed"), "{what}");
        assert_eq!(stage.copies(), 0, "{what}");
        let told = stage.told_later().expect(what);
        assert!(told.contains("log in for agents again"), "{what}: {told}");
        assert!(!told.contains("could not be taken over"), "{what}: {told}");
    }
}

/// The renewed login is in its place, or not yet, and nothing after that was written.
#[tokio::test]
async fn a_renewal_is_told_also_if_the_engine_ends_during_it() {
    for is_in_place in [true, false] {
        let stage = Stage::new();
        stage.people.belongs("renewed", "sam");
        let copy = stage.copy();
        write(&copy.home().join(".credentials.json"), &a_login("renewed"));
        copy.will_count(half_renewed("renewed").as_bytes());
        if is_in_place {
            write(&stage.login(), &half_renewed("renewed"));
        }
        drop(copy);

        stage.runner.settle_logins(Program::Claude).await;

        assert_eq!(stage.counts(), half_renewed("renewed"));
        assert_eq!(stage.copies(), 0);
        let told = stage.told_later().expect("something to tell");
        assert!(told.contains("log in for agents again"), "{told}");
    }
}

/// Then the text would cost them a login for nothing.
#[tokio::test]
async fn a_new_login_of_the_user_ends_what_was_to_be_told() {
    if !has_sandbox() {
        return;
    }
    for is_settled_before in [true, false] {
        let stage = Stage::playing("");
        stage.crashed_after_renewal().await;
        if is_settled_before {
            stage.runner.settle_logins(Program::Claude).await;
            assert!(stage.told_later().is_some());
        }
        stage.user_logs_in("new");

        let end = stage.run(job()).await;

        assert!(is_done(&end));
        assert_eq!(stage.counts(), a_login("new"));
        assert_eq!(said(&end), None, "settled before: {is_settled_before}");
    }
}

/// Another step took the new login while this one still asked about the old one.
#[tokio::test]
async fn nothing_is_told_about_a_login_that_no_longer_counts() {
    let stage = Stage::new();
    stage.crashed_after_renewal().await;
    let folders = prepare(&stage.data, Program::Claude).expect("folders");
    let left = StepCopy::left(&folders).expect("copies");
    assert_eq!(left.len(), 1);
    stage.user_logs_in("new");
    drop(stage.copy());

    let registry = Arc::clone(&stage.people) as _;
    let settled = settle(left, &registry, &Arc::default()).await;
    assert_eq!(settled.about, None);
}

/// The other step began with the renewed login, and left something broken.
#[tokio::test]
async fn a_renewal_is_told_also_beside_another_left_step() {
    let folders = |stage: &Stage| prepare(&stage.data, Program::Claude).expect("folders");
    for is_first in [true, false] {
        let stage = Stage::new();
        stage.crashed_after_renewal().await;
        stage.crashed_with("{}");
        let mut left = StepCopy::left(&folders(&stage)).expect("copies");
        assert_eq!(left.len(), 2);
        left.sort_by_key(|copy| copy.is_renewed != is_first);
        let registry = Arc::clone(&stage.people) as _;
        let settled = settle(left, &registry, &Arc::default()).await;
        let told = settled.about.expect("something to tell").text();
        assert!(told.contains("log in for agents again"), "{told}");
    }

    // Also if the other one is settled later.
    let stage = Stage::new();
    stage.crashed_after_renewal().await;
    stage.runner.settle_logins(Program::Claude).await;
    stage.crashed_with("{}");
    stage.runner.settle_logins(Program::Claude).await;
    let told = stage.told_later().expect("something to tell");
    assert!(told.contains("log in for agents again"), "{told}");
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
    for name in ["lock", "began", "work", "renewed"] {
        let copy = stage.copy();
        let folder = copy.home().parent().expect("a folder").to_path_buf();
        if name != "renewed" {
            fs::remove_file(folder.join(name)).expect("remove");
        }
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
async fn a_renewed_login_counts_also_if_nothing_else_can_be_written() {
    let stage = Stage::new();
    stage.people.belongs("renewed", "sam");
    let copy = stage.copy();
    write(&copy.home().join(".credentials.json"), &a_login("renewed"));
    let note = copy.home().parent().expect("a folder").join("renewed");
    fs::create_dir(&note).expect("create");
    let registry = Arc::clone(&stage.people) as _;
    let keeper = Keeper::new(copy, registry, Arc::default(), Duration::ZERO);
    assert_eq!(keeper.finish().await.verdict, Verdict::Renewed);
    assert_eq!(stage.counts(), half_renewed("renewed"));
}

/// The next engine has a new runner, and only what is on the disk.
fn after_a_restart(stage: &Stage) -> Runner {
    let mut runner = Runner::new(&stage.data, stage.fake.env());
    runner.registry = Arc::clone(&stage.people) as _;
    runner
}

/// The copy is gone by then, so nothing else would tell it.
#[tokio::test]
async fn what_became_of_a_left_login_is_known_until_the_user_logs_in() {
    for (name, words) in [
        ("unknown", "was cut off"),
        ("renewed", "log in for agents again"),
    ] {
        let stage = Stage::new();
        stage.people.belongs("renewed", "sam");
        stage.crashed_with(&a_login(name));
        for try_ in ["at once", "after a restart"] {
            let logins = after_a_restart(&stage).settle_logins(Program::Claude).await;
            let about = logins.about.expect(try_);
            assert!(about.contains(words), "{name} {try_}: {about}");
            assert!(!logins.is_open, "{name} {try_}");
            assert_eq!(stage.copies(), 0);
        }

        stage.user_logs_in("new");
        let logins = stage.runner.settle_logins(Program::Claude).await;
        assert_eq!(logins, Logins::default(), "{name}");
        // Also when it has moved to its place.
        stage.copy().delete();
        let logins = stage.runner.settle_logins(Program::Claude).await;
        assert_eq!(logins, Logins::default(), "{name}");
    }
}

#[tokio::test]
async fn a_left_login_that_nobody_could_check_is_tried_again() {
    let stage = Stage::new();
    stage.people.belongs("renewed", "sam");
    stage.people.is_silent(true);
    stage.crashed_with(&a_login("renewed"));

    let logins = stage.runner.settle_logins(Program::Claude).await;
    assert!(logins.is_open);
    let about = logins.about.expect("something to tell");
    assert!(about.contains("could not be checked"), "{about}");

    stage.people.is_silent(false);
    let logins = stage.runner.settle_logins(Program::Claude).await;
    assert!(!logins.is_open);
    let about = logins.about.expect("something to tell");
    assert!(about.contains("log in for agents again"), "{about}");
    assert_eq!(stage.counts(), half_renewed("renewed"));
}

/// The engine can end before it has saved what the step said.
#[tokio::test]
async fn a_renewal_of_a_step_that_ended_is_known_after_a_restart() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing(&renew(&a_login("renewed")));
    stage.people.belongs("renewed", "sam");
    assert!(is_done(&stage.run(job()).await));

    let logins = after_a_restart(&stage).settle_logins(Program::Claude).await;
    let about = logins.about.expect("something to tell");
    assert!(about.contains("log in for agents again"), "{about}");
}

/// The one that was cut off may have used up the second half of the login, and nobody
/// notices before the first half is over.
#[tokio::test]
async fn a_step_that_worked_does_not_end_the_doubt_about_the_login() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing("");
    stage.crashed_with(&a_login("unknown"));
    let doubt = stage.runner.settle_logins(Program::Claude).await;
    assert!(doubt.about.is_some());

    assert!(is_done(&stage.run(job()).await));
    let logins = stage.runner.settle_logins(Program::Claude).await;
    assert_eq!(logins, doubt);

    stage.user_logs_in("new");
    assert!(is_done(&stage.run(job()).await));
    let logins = stage.runner.settle_logins(Program::Claude).await;
    assert_eq!(logins, Logins::default());
}

/// A renewed one surely ends some hours later.
#[tokio::test]
async fn a_step_that_worked_does_not_end_what_is_known_of_a_renewal() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing("");
    stage.crashed_after_renewal().await;
    stage.runner.settle_logins(Program::Claude).await;
    assert!(is_done(&stage.run(job()).await));
    // Nor does a later one that was cut off.
    stage.crashed_with("{}");

    let logins = stage.runner.settle_logins(Program::Claude).await;
    let about = logins.about.expect("something to tell");
    assert!(about.contains("log in for agents again"), "{about}");
}

/// Otherwise nobody would ever hear of it.
#[tokio::test]
async fn a_copy_stays_until_it_is_noted_what_became_of_it() {
    let stage = Stage::new();
    stage.people.belongs("renewed", "sam");
    stage.crashed_with(&a_login("renewed"));
    let note = stage.data.join("agent-homes/claude/about-login");
    fs::create_dir_all(note.join("in the way")).expect("create");

    let logins = stage.runner.settle_logins(Program::Claude).await;
    assert!(logins.is_open && logins.about.is_some());
    assert_eq!(stage.copies(), 1);

    fs::remove_dir_all(&note).expect("remove");
    let logins = stage.runner.settle_logins(Program::Claude).await;
    let about = logins.about.expect("something to tell");
    assert!(about.contains("log in for agents again"), "{about}");
    assert_eq!(stage.copies(), 0);
}

#[tokio::test]
async fn a_note_that_can_not_be_read_is_not_taken_for_a_good_login() {
    let stage = Stage::new();
    drop(stage.copy());
    let note = stage.data.join("agent-homes/claude/about-login");
    write(&note, "something else");
    let logins = stage.runner.settle_logins(Program::Claude).await;
    let about = logins.about.expect("something to tell");
    assert!(about.contains("can't be read"), "{about}");
    // The user can end it.
    stage.user_logs_in("new");
    stage.copy().delete();
    let logins = stage.runner.settle_logins(Program::Claude).await;
    assert_eq!(logins, Logins::default());
}

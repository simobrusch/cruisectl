//! What can't start is an error, not a session that ends.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::super::quiet::ask_with;
use super::super::start::start_with;
use super::super::*;
use super::fake::{Fake, Shell, finish, has_sandbox, script, wait_until, write};

fn why(shell: &Shell, change: impl FnOnce(&mut Launch)) -> StartError {
    let mut launch = shell.launch("echo started");
    change(&mut launch);
    let result = start(launch);
    result.err().expect("should be refused")
}

#[tokio::test]
async fn a_missing_program_is_an_error() {
    let shell = Shell::new();
    let missing = shell.path("missing");
    for name in [missing, "no-such-program".into()] {
        let error = why(&shell, |launch| launch.program = name.clone());
        assert_eq!(error, StartError::NoProgram(name));
    }
    let file = shell.path("text");
    write(&file, "no program");
    for file in [file, shell.folder.path().into()] {
        let error = why(&shell, |launch| launch.program = file.clone());
        assert_eq!(error, StartError::NotRunnable(file));
    }
}

#[tokio::test]
async fn a_missing_folder_is_an_error() {
    let shell = Shell::new();
    let file = shell.path("text");
    write(&file, "");
    for folder in [shell.path("missing"), file] {
        let error = why(&shell, |launch| launch.folder = folder.clone());
        assert_eq!(error, StartError::NoFolder(folder));
    }
}

#[tokio::test]
async fn a_missing_interpreter_is_an_error() {
    let shell = Shell::new();
    let program = shell.path("program");
    for (line, missing) in [
        ("#!/no/such/thing\n", "/no/such/thing"),
        ("#! /no/such/thing -x\n", "/no/such/thing"),
        ("#!/usr/bin/env no-such-thing\n", "no-such-thing"),
        ("#!/usr/bin/env -S A=1 no-such-thing -x\n", "no-such-thing"),
    ] {
        script(&program, line);
        let error = why(&shell, |launch| launch.program = program.clone());
        let expected = StartError::NoInterpreter {
            program: program.clone(),
            interpreter: missing.into(),
            in_sandbox: false,
        };
        assert_eq!(error, expected, "{line}");
    }
}

#[tokio::test]
async fn a_missing_loader_is_an_error() {
    let program = std::fs::read("/usr/bin/env").expect("read");
    let is_64_bit = program.starts_with(b"\x7fELF\x02\x01");
    let place = program.windows(4).position(|part| part == b"/lib");
    let place = place.filter(|_| is_64_bit).expect("the path of a loader");
    let mut program = program;
    program[place..place + 4].copy_from_slice(b"/nix");
    let shell = Shell::new();
    let file = shell.path("program");
    script(&file, "");
    std::fs::write(&file, &program).expect("write");
    let error = why(&shell, |launch| launch.program = file.clone());
    assert!(matches!(error, StartError::NoInterpreter { .. }), "{error}");
}

#[tokio::test]
async fn a_program_is_found_in_the_path_and_through_links() {
    let shell = Shell::new();
    script(&shell.path("real"), "#!/usr/bin/env sh\necho \"it runs\"\n");
    symlink(shell.path("real"), shell.path("link")).expect("link");
    let mut launch = shell.launch("");
    launch.args.clear();
    launch.program = "link".into();
    let folder = shell.folder.path().display();
    launch.env = vec![("PATH".into(), format!("relative:{folder}:/usr/bin"))];
    let running = start(launch).expect("should start");
    assert_eq!(finish(&running).await.0, "it runs\r\n");
}

#[tokio::test]
async fn an_agent_never_starts_without_a_working_sandbox() {
    let fake = Fake::new();
    let broken = fake.root.join("bwrap");
    script(
        &broken,
        "#!/bin/sh\necho 'bwrap: No permissions \x1b[31m' >&2\nexit 1\n",
    );
    let marker = fake.folder.join("started");
    for (bwrap, reason) in [
        (None, "bubblewrap"),
        (Some(broken), "No permissions"),
        (Some(PathBuf::from("/no/such/bwrap")), "bwrap"),
    ] {
        let launch = fake.launch("touch started", fake.agent());
        let error = start_with(launch, bwrap.as_deref()).err();
        let error = error.expect("should be refused");
        assert!(matches!(error, StartError::NoSandbox(_)), "{error:?}");
        assert!(error.to_string().contains(reason), "{error}");
        assert!(!error.to_string().contains('\x1b'));
    }
    assert!(!marker.exists());
}

#[tokio::test]
async fn an_old_bwrap_is_named() {
    let fake = Fake::new();
    let old = fake.root.join("bwrap");
    script(&old, "#!/bin/sh\necho 'bubblewrap 0.6.1'\n");
    let error = start_with(fake.launch("touch started", fake.agent()), Some(&old)).err();
    let text = error.expect("should be refused").to_string();
    assert!(
        text.contains("0.8 or newer") && text.contains("0.6"),
        "{text}"
    );
}

#[tokio::test]
async fn a_bwrap_that_hangs_is_stopped() {
    let fake = Fake::new();
    let slow = fake.root.join("bwrap");
    let pid = fake.root.join("pid");
    let text = format!(
        "#!/bin/sh\nsleep 1000 &\necho $! >'{}'\nwait\n",
        pid.display()
    );
    script(&slow, &text);
    let mut question = fake.question("true", &[]);
    question.most_time = Duration::from_secs(1);
    let begin = Instant::now();
    let error = ask_with(question, Some(slow)).await.err();
    assert_eq!(error, Some(QuestionError::TooSlow));
    assert!(begin.elapsed() < Duration::from_secs(3));
    let pid = fs::read_to_string(pid).expect("it ran");
    let folder = PathBuf::from(format!("/proc/{}/exe", pid.trim()));
    wait_until(|| fs::read_link(&folder).is_err()).await;
}

#[tokio::test]
async fn an_agent_needs_a_program_and_a_folder_that_it_can_see() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let refused = |change: &dyn Fn(&mut Launch)| {
        let mut launch = fake.launch("echo started", fake.agent());
        change(&mut launch);
        start(launch).err().expect("should be refused")
    };
    symlink(&fake.home, fake.folder.join("link")).expect("link");
    for folder in [
        fake.home.clone(),
        fake.other.clone(),
        fake.folder.join("link"),
    ] {
        let error = refused(&|launch| launch.folder = folder.clone());
        assert!(matches!(error, StartError::Unsafe(_)), "{error:?}");
    }
    let program = fake.home.join("bin/agent");
    script(&fake.home.join("bin/hidden"), "#!/bin/sh\n");
    let hidden = format!("#!{}\n", fake.home.join("bin/hidden").display());
    script(&program, &hidden);
    let error = refused(&|launch| launch.program = program.clone());
    let is_right = matches!(
        error,
        StartError::NoInterpreter {
            in_sandbox: true,
            ..
        }
    );
    assert!(is_right, "{error:?}");
}

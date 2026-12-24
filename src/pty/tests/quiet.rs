//! Short questions without a terminal.

use std::fs;
use std::net::TcpListener;
use std::path::Path;
use std::time::{Duration, Instant};

use super::super::quiet::ask_with;
use super::super::*;
use super::fake::{Fake, SECRET, finish, has_sandbox, wait_until, with_variable};

async fn sh(fake: &Fake, script: &str, may_write: bool) -> Reply {
    let mut question = fake.question("sh", &["-c", script]);
    question.may_write = may_write;
    ask(question).await.expect("should run")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn failed(result: Result<Reply, QuestionError>) -> QuestionError {
    result.err().expect("should fail")
}

#[tokio::test]
async fn input_and_both_outputs_are_kept_apart() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let mut question = fake.question("sh", &["-c", "cat; echo bad >&2; exit 4"]);
    // More than fits into a pipe.
    question.input = vec![b'a'; 300_000];
    let reply = ask(question).await.expect("should run");
    assert_eq!(reply.ended, Ended::Code(4));
    assert_eq!(reply.output.len(), 300_000);
    assert_eq!(text(&reply.errors), "bad\n");
}

#[tokio::test]
async fn a_program_that_does_not_read_its_input_is_no_error() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let mut question = fake.question("echo", &["done"]);
    question.input = vec![b'a'; 300_000];
    let reply = ask(question).await.expect("should run");
    assert_eq!(
        (text(&reply.output).as_str(), reply.ended),
        ("done\n", Ended::Code(0))
    );
}

#[tokio::test]
async fn git_can_be_asked() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let question = fake.question("git", &["log", "--format=%s"]);
    let reply = ask(question).await.expect("should run");
    assert_eq!(text(&reply.output), "one\n", "{}", text(&reply.errors));
}

#[tokio::test]
async fn it_sees_only_the_folder() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let script = format!(
        "cat '{home}/.ssh/id_ed25519' '{home}/.agent/login' ../other/unsaved; ls '{home}'; env; \
         [ -e /dev/tty ] && true </dev/tty && echo terminal; echo end",
        home = fake.home.display()
    );
    let reply = sh(&fake, &script, false).await;
    let output = text(&reply.output);
    assert!(output.ends_with("end\n"), "{output}");
    assert!(
        !output.contains(SECRET) && !output.contains("own login"),
        "{output}"
    );
    assert!(!output.contains("terminal"), "{output}");
    let names = output.lines().filter_map(|line| line.split_once('='));
    // The shell adds these itself.
    let names = names
        .map(|(name, _)| name)
        .filter(|name| !["PWD", "SHLVL", "_"].contains(name));
    let mut names: Vec<_> = names.collect();
    names.sort_unstable();
    assert_eq!(names, ["CRUISECTL_SESSION", "LC_ALL", "PATH"]);
}

/// The terminal belongs to the session of whoever started us.
#[tokio::test]
async fn it_has_a_session_of_its_own() {
    if !has_sandbox() {
        return;
    }
    let reply = sh(&Fake::new(), "cut -d' ' -f6 /proc/self/stat", false).await;
    let session = text(&reply.output);
    // 0 stands for one outside.
    assert!(session.trim_end().parse::<u32>().expect("a number") > 0);
}

#[tokio::test]
async fn it_has_no_network() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let server = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = server.local_addr().expect("an address").port();
    let script = format!("exec 3<>/dev/tcp/127.0.0.1/{port} && echo reached");
    let question = fake.question("bash", &["-c", &script]);
    let reply = ask(question).await.expect("should run");
    assert_eq!(text(&reply.output), "");
    // An agent has what is named for it.
    let launch = fake.launch(
        &format!("bash -c '{script}'"),
        fake.agent_with(&[], Some(port)),
    );
    let (text, _) = finish(&start(launch).expect("should start")).await;
    assert_eq!(text, "reached\r\n");
}

#[tokio::test]
async fn it_writes_only_if_it_may_and_never_for_the_user() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let hook = |git: &Path| git.join("hooks/pre-commit");
    let script = "echo x >new; echo x >.git/hooks/pre-commit; cat .git/trusted; echo end";
    let reply = sh(&fake, script, false).await;
    assert_eq!(text(&reply.output), "end\n");
    assert!(!fake.folder.join("new").exists() && !hook(&fake.git).exists());

    let reply = sh(&fake, script, true).await;

    assert_eq!(text(&reply.output), "end\n");
    assert!(fake.folder.join("new").exists() && hook(&fake.git).exists());
    assert!(!hook(&fake.data()).exists());
}

/// Without a Git folder to lie on top of it, the one of the user would be shown.
#[tokio::test]
async fn it_never_shows_the_git_folder_of_the_user() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let mut question = fake.question("true", &[]);
    question.git = None;
    let error = failed(ask(question).await);
    let is_right = matches!(error, QuestionError::Start(StartError::Unsafe(_)));
    assert!(is_right, "{error:?}");
}

/// The agent can leave links, and Git would write through them.
#[tokio::test]
async fn it_does_not_write_through_links_of_the_agent() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let target = fake.home.join(".profile");
    fs::write(&target, "the user's own").expect("write");
    let link = format!(
        "ln -sfn '{}' .git/COMMIT_EDITMSG && echo linked",
        target.display()
    );
    assert_eq!(fake.as_agent(&link).await.0, "linked\r\n");
    let mut question = fake.question("git", &["commit", "--allow-empty", "-m", "engine"]);
    question.may_write = true;
    let _ = ask(question).await.expect("should run");
    let text = fs::read_to_string(&target).expect("read");
    assert_eq!(text, "the user's own");
}

#[tokio::test]
async fn it_can_make_a_clone() {
    if !has_sandbox() {
        return;
    }
    let mut fake = Fake::new();
    fake.folder = fake.root.join("clones/new");
    fs::create_dir(&fake.folder).expect("create");
    let store = fake.store.display().to_string();
    let args = ["clone", "-q", "--shared", "-b", "main", &store, "."];
    let mut question = fake.question("git", &args);
    question.git = None;
    question.reads = vec![fake.store.clone()];
    question.may_write = true;
    // The store belongs to this user, but Git can't tell without a home.
    let reply = ask(question).await.expect("should run");
    assert_eq!(reply.ended, Ended::Code(0), "{}", text(&reply.errors));
    assert!(fake.folder.join("file").exists());
}

#[tokio::test]
async fn it_has_limits_for_time_and_size() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let mark = format!("LC_NAME={}", fake.root.display());
    let env = vec![("LC_NAME".to_string(), fake.root.display().to_string())];
    let slow = "sleep 1000 & setsid sleep 1000 & exec >&- 2>&-; sleep 1000";
    let start = Instant::now();
    for (script, expected) in [
        ("sleep 1000 & sleep 1000", QuestionError::TooSlow),
        (slow, QuestionError::TooSlow),
        ("yes", QuestionError::TooLarge),
        ("yes >&2", QuestionError::TooLarge),
    ] {
        let mut question = fake.question("sh", &["-c", script]);
        question.env.clone_from(&env);
        if expected == QuestionError::TooSlow {
            question.most_time = Duration::from_millis(500);
        }
        assert_eq!(failed(ask(question).await), expected, "{script}");
        assert!(with_variable(&mark).is_empty(), "{script}");
    }
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[tokio::test]
async fn one_that_is_given_up_is_stopped() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let mark = format!("LC_NAME={}", fake.root.display());
    let mut question = fake.question("sh", &["-c", "sleep 1000 & sleep 1000"]);
    let root = fake.root.display().to_string();
    question.env = vec![("LC_NAME".to_string(), root)];
    tokio::select! {
        _ = ask(question) => panic!("should not end"),
        () = wait_until(|| with_variable(&mark).len() >= 3) => {}
    }
    wait_until(|| with_variable(&mark).is_empty()).await;
}

#[tokio::test]
async fn it_never_runs_without_a_sandbox() {
    let fake = Fake::new();
    let mut question = fake.question("touch", &["new"]);
    question.may_write = true;
    let error = failed(ask_with(question, None).await);
    assert!(matches!(
        error,
        QuestionError::Start(StartError::NoSandbox(_))
    ));
    assert!(!fake.folder.join("new").exists());
}

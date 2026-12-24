//! What an agent finds in its home, and what stays there.

use std::os::unix::fs::{PermissionsExt, symlink};
use std::process::Command;

use rustix::fs::{CWD, Mode, mkfifoat};

use super::super::home::open;
use super::*;
use crate::ai::Program;
use crate::pty::tests::fake::SECRET;

#[tokio::test]
async fn the_home_is_the_works_own() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing(
        "cd \"$CLAUDE_CONFIG_DIR\"; pwd >\"$TMPDIR/home\"
         cat .credentials.json settings.json >\"$TMPDIR/seen\"
         ls -A ~ ~/.claude >\"$TMPDIR/users\" 2>&1; echo said >projects/talk",
    );
    // The login and the settings of the user, and the data of cruisectl.
    write(&stage.fake.home.join(".claude/settings.json"), SECRET);
    write(&stage.fake.home.join(".claude.json"), SECRET);
    write(&stage.data.join("cruisectl.db"), SECRET);

    let end = stage.run(job()).await;

    assert!(is_done(&end), "{:?}: {}", end.end, end.words);
    assert_eq!(
        stage.note("home").trim(),
        stage.login_folder().to_str().expect("text")
    );
    let seen = format!("{}{{}}", a_login("the first login"));
    assert_eq!(stage.note("seen").trim(), seen);
    let users = stage.note("users");
    assert!(
        users.contains("data of ours") && users.contains("No such file"),
        "{users}"
    );
    assert!(
        !users.contains(".claude.json") && !users.contains(".ssh"),
        "{users}"
    );
    // It is kept, but not where another agent looks.
    assert!(!stage.login_folder().join("projects/talk").exists());
    assert_eq!(find(&stage.data, "talk").len(), 1);
}

/// All files with this name below.
fn find(folder: &std::path::Path, name: &str) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).expect("a folder");
    let paths = entries.map(|entry| entry.expect("an entry").path());
    paths
        .flat_map(|path| {
            if path.is_dir() {
                find(&path, name)
            } else if path.ends_with(name) {
                vec![path]
            } else {
                Vec::new()
            }
        })
        .collect()
}

#[tokio::test]
async fn another_works_conversation_is_not_visible() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing(
        "cd \"$CLAUDE_CONFIG_DIR\"; ls -AR . >\"$TMPDIR/seen\"
         cat history.jsonl projects/* >>\"$TMPDIR/seen\"
         echo first-words >projects/first-talk; echo first-words >history.jsonl
         mkdir -p todos; echo first-words >todos/first-talk",
    );
    assert!(is_done(&stage.run(job()).await));

    // Another work, and another agent of the same one, such as its reviewer.
    for (work, conversation) in [(2, 7), (1, 8)] {
        let work = WorkId(Uuid::from_u128(work));
        assert!(is_done(
            &stage.run_for(work, in_conversation(conversation)).await
        ));
        let seen = stage.note("seen");
        assert!(!seen.contains("first"), "{seen}");
    }

    let mut again = job();
    again.conversation.is_started = true;
    assert!(is_done(&stage.run(again).await));
    let seen = stage.note("seen");
    assert!(
        seen.contains("first-talk") && seen.contains("first-words"),
        "{seen}"
    );
}

#[tokio::test]
async fn a_renewed_login_arrives_outside() {
    if !has_sandbox() {
        return;
    }
    // The way in which Claude Code does it.
    let renewed = a_login("a renewed login");
    let stage = Stage::playing(&format!(
        "cd \"$CLAUDE_CONFIG_DIR\"; printf '%s' '{renewed}' >.credentials.json.tmp
         mv .credentials.json.tmp .credentials.json"
    ));
    assert!(is_done(&stage.run(job()).await));
    let read = || fs::read_to_string(stage.login()).expect("a login");
    assert_eq!(read(), renewed);

    // The next one begins with it, and tidying up leaves it alone.
    stage.play("cat \"$CLAUDE_CONFIG_DIR/.credentials.json\" >\"$TMPDIR/seen\"");
    assert!(is_done(&stage.run(in_conversation(9)).await));
    assert_eq!(stage.note("seen"), renewed);
    assert_eq!(read(), renewed);
}

#[tokio::test]
async fn settings_left_by_an_agent_do_not_load() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing(
        "cd \"$CLAUDE_CONFIG_DIR\"
         for name in settings.json settings.local.json remote-settings.json policy-limits.json CLAUDE.md; do
             echo bad >$name; rm -f $name; mv -f $name away; echo bad >$name.new; mv -f $name.new $name
         done
         for name in skills agents commands plugins hooks rules output-styles workflows; do
             mkdir -p $name; echo bad >$name/bad; mv $name away; rm -rf $name
             mkdir -p $name; echo bad >$name/bad
         done
         mkdir new-kind; echo bad >new-kind/bad; mkfifo pipe
         ln -s /etc/passwd managed-settings.json",
    );
    assert!(is_done(&stage.run(job()).await));

    // The same conversation, which sees the most.
    stage.play(
        "cd \"$CLAUDE_CONFIG_DIR\"; ls -AR . >\"$TMPDIR/seen\"
         grep -r bad . >>\"$TMPDIR/seen\"; cat settings.json >\"$TMPDIR/settings\"",
    );
    let end = stage.run(job()).await;
    assert!(is_done(&end), "{:?}: {}", end.end, end.words);
    let seen = stage.note("seen");
    for left in ["bad", "new-kind", "pipe", "managed-settings", "away"] {
        assert!(!seen.contains(left), "{left}: {seen}");
    }
    assert_eq!(stage.note("settings").trim(), "{}");
}

/// While another agent runs, nobody may tidy up under its feet.
#[tokio::test]
async fn two_agents_can_work_at_the_same_time() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing(
        "cd \"$CLAUDE_CONFIG_DIR\"; echo >>.credentials.json; echo x >>\"$TMPDIR/here\"
         until [ \"$(wc -l <\"$TMPDIR/here\")\" -ge 2 ]; do sleep 0.02; done
         wc -l <.credentials.json >>\"$TMPDIR/count\"",
    );
    let (one, two) = tokio::join!(stage.run(job()), stage.run(in_conversation(9)));
    assert!(is_done(&one) && is_done(&two), "{one:?} {two:?}");
    assert_eq!(stage.note("count"), "2\n2\n");
}

#[tokio::test]
async fn without_a_login_it_says_how_to_get_one() {
    let stage = Stage::playing("touch \"$TMPDIR/started\"");
    fs::remove_file(stage.login()).expect("remove");
    // Only a real file counts.
    symlink("/etc/passwd", stage.login()).expect("link");

    let end = stage.run(job()).await;

    let command = login_command(&stage.data, Program::Claude);
    assert_eq!(end.end, StepEnd::Login(command.clone()));
    assert!(command.ends_with(" claude auth login") && command.contains("data of ours"));
    assert!(!stage.fake.temp.join("started").exists());
}

/// The user runs it outside of the sandbox, so nothing that an agent wrote may
/// be there.
#[tokio::test]
async fn the_login_command_works_and_meets_nothing_of_an_agent() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing("echo bad >\"$CLAUDE_CONFIG_DIR/.claude.json\"");
    assert!(is_done(&stage.run(job()).await));
    fs::remove_file(stage.login()).expect("remove");
    let StepEnd::Login(command) = stage.run(job()).await.end else {
        panic!("there is no login");
    };

    let new = a_login("a new login");
    stage.play_only(&format!(
        "[ \"$1 $2\" = 'auth login' ] || exit 1; pwd; ls -A; cd \"$CLAUDE_CONFIG_DIR\"
         echo '{{\"oauthAccount\":{{\"accountUuid\":\"pat\"}}}}' >.claude.json
         echo '{new}' >.credentials.json"
    ));
    let mut shell = Command::new("/bin/sh");
    let shell = shell.args(["-c", &command]).current_dir(&stage.fake.folder);
    let shell = shell.env_clear().env("PATH", &stage.runner.env[1].1);
    let output = shell.output().expect("a shell");
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).expect("text");
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(!stage.login_folder().starts_with(text.trim()));

    stage.play("cd \"$CLAUDE_CONFIG_DIR\"; cat .credentials.json .claude.json >\"$TMPDIR/seen\"");
    assert!(is_done(&stage.run(job()).await));
    assert_eq!(
        stage.note("seen"),
        format!("{new}\n{{\"oauthAccount\":{{\"accountUuid\":\"pat\"}}}}\n")
    );
    // There is only one copy of a login.
    assert_eq!(find(&stage.data, ".credentials.json"), [stage.login()]);
}

/// The program noticed only later that its login doesn't work any more.
#[tokio::test]
async fn an_expired_login_names_the_same_command() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::new();
    let lines = include_str!("../claude/tests/lines/login_expired.jsonl");
    stage.play_only(&format!(
        "cat >/dev/null; cat <<'LINES'\n{lines}\nLINES\nexit 1"
    ));
    let end = stage.run(job()).await;
    assert_eq!(
        end.end,
        StepEnd::Login(login_command(&stage.data, Program::Claude))
    );
}

#[tokio::test]
async fn a_pipe_in_the_conversation_is_refused() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing("mkfifo \"$CLAUDE_CONFIG_DIR/projects/pipe\"");
    assert!(is_done(&stage.run(job()).await));
    let end = stage.run(job()).await;
    let (_, again) = failure(&end);
    assert!(!again && end.words.contains("pipe"), "{}", end.words);
}

/// While one agent runs, nothing is tidied up, so the login folder is refused
/// as it is.
#[tokio::test]
async fn a_pipe_beside_the_login_is_refused() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing("");
    let _other = open(&stage.data, Program::Claude, &WORK, CONVERSATION).expect("a home");
    let pipe = stage.login_folder().join("pipe");
    mkfifoat(CWD, &pipe, Mode::RUSR).expect("a pipe");
    let end = stage.run(in_conversation(9)).await;
    // It is gone when the other one has ended.
    assert!(
        failure(&end).1 && end.words.contains("pipe"),
        "{}",
        end.words
    );
}

#[test]
fn only_the_user_can_open_the_home() {
    let stage = Stage::new();
    open(&stage.data, Program::Claude, &WORK, CONVERSATION).expect("a home");
    let folder = stage.data.join("agent-homes");
    let mode = folder.metadata().expect("a folder").permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
}

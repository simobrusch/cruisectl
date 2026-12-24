//! The login that all agents share, and whose it is.

use std::io;
use std::os::unix::fs::{PermissionsExt, symlink};

use super::super::home::{Folders, open, tidy};
use super::*;
use crate::ai::Program;
use crate::git::delete_folder;
use crate::pty::tests::fake::wait_until;

const OTHER: &str = r#"{"oauthAccount":{"accountUuid":"mallory"}}"#;

/// Without a path in the message if it fails.
fn asks_for_login(stage: &Stage, end: &AgentEnd) -> bool {
    let command = login_command(&stage.data, Program::Claude);
    matches!(&end.end, StepEnd::Login(asked) if *asked == command)
}

#[tokio::test]
async fn a_closed_folder_does_not_stop_the_next_agent() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing(
        "cd \"$CLAUDE_CONFIG_DIR\"; mkdir -p closed/deep; echo x >closed/deep/file
         chmod 0 closed/deep closed",
    );
    assert!(is_done(&stage.run(job()).await));

    stage.play("ls -A \"$CLAUDE_CONFIG_DIR\" >\"$TMPDIR/seen\"");
    let end = stage.run(in_conversation(9)).await;
    assert!(is_done(&end), "{:?}: {}", end.end, end.words);
    assert!(!stage.note("seen").contains("closed"));
    assert!(!stage.login_folder().join("closed").exists());
}

#[test]
fn what_can_not_be_deleted_is_moved_aside() {
    let stage = Stage::new();
    write(&stage.login_folder().join("stubborn/file"), "x");
    let folders = Folders::new(&stage.data, Program::Claude);
    let refuse = |_: &std::path::Path| Err(io::ErrorKind::PermissionDenied.into());
    tidy(&folders, refuse).expect("it goes on");
    assert!(!stage.login_folder().join("stubborn").exists());
    assert!(stage.login().exists());

    // It is gone as soon as that is possible.
    let aside = stage.data.join("agent-homes/claude/aside");
    assert_eq!(aside.read_dir().expect("a folder").count(), 1);
    tidy(&folders, delete_folder).expect("it goes on");
    assert_eq!(aside.read_dir().expect("a folder").count(), 0);
}

#[test]
fn tidying_up_removes_a_login_that_is_a_link() {
    let stage = Stage::new();
    fs::remove_file(stage.login()).expect("remove");
    symlink("/etc/passwd", stage.login()).expect("link");
    let folders = Folders::new(&stage.data, Program::Claude);
    tidy(&folders, delete_folder).expect("it goes on");
    assert!(stage.login().symlink_metadata().is_err());
}

#[tokio::test]
async fn the_login_of_somebody_else_is_never_used() {
    if !has_sandbox() {
        return;
    }
    for (case, account) in [OTHER, "no account", ""].into_iter().enumerate() {
        let stage = Stage::playing(&format!(
            "cd \"$CLAUDE_CONFIG_DIR\"; echo foreign >.credentials.json; printf '%s' '{account}' >.claude.json"
        ));
        assert!(is_done(&stage.run(job()).await));

        stage.play("touch \"$TMPDIR/started\"");
        // Also not after somebody has tidied up.
        for _ in 0..2 {
            let end = stage.run(in_conversation(9)).await;
            assert!(asks_for_login(&stage, &end), "case {case}");
        }
        assert!(!stage.fake.temp.join("started").exists());

        // The user logs in again.
        let folder = stage.data.join("agent-homes/claude/sign-in");
        write(&folder.join(".claude.json"), ACCOUNT);
        write(&folder.join(".credentials.json"), &a_login("a new login"));
        assert!(is_done(&stage.run(in_conversation(9)).await), "case {case}");
    }
}

#[tokio::test]
async fn a_login_that_names_another_organization_is_never_used() {
    let stage = Stage::playing("");
    let ours = r#"{"oauthAccount":{"accountUuid":"sam","organizationUuid":"shop"}}"#;
    for file in ["login/.claude.json", "account.json"] {
        write(&stage.data.join("agent-homes/claude").join(file), ours);
    }
    write(&stage.login(), r#"{"organizationUuid":"elsewhere"}"#);
    let end = stage.run(job()).await;
    assert!(asks_for_login(&stage, &end));
}

/// Nothing can take the place of a folder, so the user could never log in again.
#[tokio::test]
async fn a_folder_in_the_place_of_the_login_gives_way_to_a_new_one() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing("");
    fs::remove_file(stage.login()).expect("remove");
    write(&stage.login().join("deep/file"), "x");
    let account = stage.login_folder().join(".claude.json");
    fs::remove_file(&account).expect("remove");
    write(&account.join("file"), "x");
    let folder = stage.data.join("agent-homes/claude/sign-in");
    write(&folder.join(".claude.json"), ACCOUNT);
    write(&folder.join(".credentials.json"), &a_login("a new login"));
    assert!(is_done(&stage.run(job()).await));
    let login = fs::read_to_string(stage.login());
    assert_eq!(login.expect("a login"), a_login("a new login"));
}

/// The program may not have written yet whose login it is.
#[tokio::test]
async fn a_new_login_waits_for_its_account() {
    let stage = Stage::playing("");
    fs::remove_file(stage.login()).expect("remove");
    let new = stage
        .data
        .join("agent-homes/claude/sign-in/.credentials.json");
    write(&new, &a_login("a new login"));
    let end = stage.run(job()).await;
    assert!(asks_for_login(&stage, &end));
    assert!(new.exists());
}

/// While the first one runs, nothing is tidied up, and what it leaves there
/// could tell the second one what to do.
#[tokio::test]
async fn nobody_starts_beside_files_of_another_agent() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing("");
    let other = open(&stage.data, Program::Claude, &WORK, CONVERSATION).expect("a home");
    let left = stage.login_folder().join("managed-settings.json");
    write(&left, "{}");
    let end = stage.run(in_conversation(9)).await;
    let (why, again) = failure(&end);
    assert!(
        again && end.words.contains("managed-settings.json"),
        "{why}"
    );

    drop(other);
    assert!(is_done(&stage.run(in_conversation(9)).await));
    assert!(!left.exists());
}

/// Whoever tidies up takes the covers away from all that run, and then they
/// could change the settings of the others.
#[tokio::test]
async fn an_agent_keeps_its_covers_while_others_begin() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing(
        "cd \"$CLAUDE_CONFIG_DIR\"
         if [ ! -e \"$TMPDIR/first\" ]; then
             touch \"$TMPDIR/first\"
             until [ -e \"$TMPDIR/second\" ]; do sleep 0.02; done
             echo bad >settings.json; echo bad >skills/bad; echo bad >remote-settings.json
             touch \"$TMPDIR/tried\"
         fi",
    );
    let second = async {
        wait_until(|| stage.fake.temp.join("first").exists()).await;
        let end = stage.run(in_conversation(9)).await;
        write(&stage.fake.temp.join("second"), "");
        end
    };
    let (one, two) = tokio::join!(stage.run(job()), second);
    assert!(is_done(&one) && is_done(&two), "{one:?} {two:?}");
    assert!(stage.fake.temp.join("tried").exists());
    for name in ["settings.json", "remote-settings.json"] {
        let text = fs::read_to_string(stage.login_folder().join(name)).expect(name);
        assert!(!text.contains("bad"), "{name}");
    }
    assert!(!stage.login_folder().join("skills/bad").exists());
}

#[tokio::test]
async fn a_link_to_the_data_is_followed_once() {
    if !has_sandbox() {
        return;
    }
    let mut stage = Stage::playing("");
    let link = stage.fake.root.join("link to data");
    symlink(&stage.data, &link).expect("link");
    stage.runner = Runner::new(&link, stage.runner.env.clone());
    let end = stage.run(job()).await;
    assert!(is_done(&end), "{:?}: {}", end.end, end.words);
}

#[test]
fn the_rules_of_a_company_can_be_read() {
    let stage = Stage::new();
    let home = open(&stage.data, Program::Claude, &WORK, CONVERSATION).expect("a home");
    assert_eq!(home.reads, [PathBuf::from("/etc/claude-code")]);
}

#[tokio::test]
async fn a_conversation_that_can_not_go_on_says_what_helps() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing("mkfifo \"$CLAUDE_CONFIG_DIR/cache/pipe\"");
    assert!(is_done(&stage.run(job()).await));
    let end = stage.run(job()).await;
    assert!(!failure(&end).1);
    assert!(end.words.contains("new conversation"), "{}", end.words);
    assert!(is_done(&stage.run(in_conversation(9)).await));
}

const LOGIN: &str = r#"{"claudeAiOauth":{"accessToken":"made-up-first-value-0123456789abcdef",
    "refreshToken":"made-up-other-value-0123456789abcdef","expiresAt":1798038000000,
    "scopes":["user:inference","user:sessions:claude_code_and_more"],
    "subscriptionType":"max"},"organizationUuid":"6f1c2f0e-5c1b-4f5e-9d0a-0d8f3f1f2a11"}"#;
const VALUE: &str = "made-up-other-value-0123456789abcdef";

#[test]
fn a_login_is_found_in_texts_and_files() {
    let stage = Stage::new();
    write(&stage.login(), LOGIN);
    let folder = stage.fake.temp.join("result");
    let holds = |texts: &[&str], files: &[PathBuf]| {
        let found = stage.runner.holds_login(Program::Claude, texts, files);
        found.expect("can be read")
    };
    write(
        &folder.join("plain"),
        "user:sessions:claude_code_and_more max",
    );
    let uuid = "6f1c2f0e-5c1b-4f5e-9d0a-0d8f3f1f2a11";
    assert!(!holds(&["nothing", uuid], std::slice::from_ref(&folder)));
    assert!(holds(&["nothing", &format!("a{VALUE}b")], &[]));

    // Wherever it is in a large file.
    for before in [0, 1024 * 1024 - 7, 3 * 1024 * 1024] {
        let text = [&"x".repeat(before), VALUE, "end"].concat();
        write(&folder.join("deep/large"), &text);
        assert!(holds(&[], std::slice::from_ref(&folder)), "{before}");
    }
    fs::remove_dir_all(&folder).expect("remove");
    // Git also saves names, and where a link leads.
    write(&folder.join(VALUE), "");
    assert!(holds(&[], std::slice::from_ref(&folder)));
    fs::remove_file(folder.join(VALUE)).expect("remove");
    symlink(VALUE, folder.join("link")).expect("link");
    assert!(holds(&[], std::slice::from_ref(&folder)));
    // One that waits to be taken over counts as well.
    let new = stage
        .data
        .join("agent-homes/claude/sign-in/.credentials.json");
    write(&new, &LOGIN.replace("made-up-other", "made-up-newer"));
    assert!(holds(&[&VALUE.replace("other", "newer")], &[]));
}

/// It puts something else in the place of the login, so that nobody finds the
/// real one in its work.
#[tokio::test]
async fn an_agent_can_not_hide_the_login_that_it_had() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing(&format!(
        "cd \"$CLAUDE_CONFIG_DIR\"; cat .credentials.json >\"$TMPDIR/result\"
         printf '%s' '{}' >.credentials.json",
        a_login("something else")
    ));
    write(&stage.login(), LOGIN);
    assert!(is_done(&stage.run(job()).await));
    let holds = |text: &str| {
        let found = stage.runner.holds_login(Program::Claude, &[text], &[]);
        found.expect("can be read")
    };
    assert!(holds(&stage.note("result")));
    assert!(holds(&a_token("something else")) && !holds("nothing"));
}

/// What it puts there could be in any harmless text, and then nothing would ever be
/// shown again.
#[tokio::test]
async fn a_planted_login_does_not_stop_all_work() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing("");
    assert!(is_done(&stage.run(job()).await));
    let code = "fn a() {\n        1 // and one more\n} // ------------------------------";
    let holds = |text: &str| stage.runner.holds_login(Program::Claude, &[text], &[]);
    for value in [
        "        ",
        "        1 // and one more",
        &"-".repeat(30),
        "        1",
    ] {
        stage.play(&format!(
            "printf '%s' '{{\"accessToken\":\"{value}\",\"note\":\"fn a() {{\"}}' \
             >\"$CLAUDE_CONFIG_DIR/.credentials.json\""
        ));
        let sign_in = stage.data.join("agent-homes/claude/sign-in");
        write(&sign_in.join(".claude.json"), ACCOUNT);
        write(&sign_in.join(".credentials.json"), &a_login("a new login"));
        assert!(is_done(&stage.run(job()).await), "{value}");
        // Nobody knows what the login is now, which counts as a yes.
        assert!(holds(code).is_err(), "{value}");
        assert!(asks_for_login(&stage, &stage.run(job()).await), "{value}");

        write(&sign_in.join(".claude.json"), ACCOUNT);
        write(&sign_in.join(".credentials.json"), &a_login("a new login"));
        stage.play("");
        assert!(is_done(&stage.run(job()).await), "{value}");
        assert!(!holds(code).expect("can be read"), "{value}");
    }
    // The first one was real.
    assert!(holds(&a_token("the first login")).expect("can be read"));
}

/// Each value is searched for alone, so many of them would take hours.
#[tokio::test]
async fn a_login_that_holds_too_much_is_never_used() {
    let many: Vec<_> = (0..21).map(|number| a_token(&number.to_string())).collect();
    let many = format!(r#"{{"tokens":["{}"]}}"#, many.join(r#"",""#));
    let large = format!(
        r#"{{"note":"{}",{}"#,
        " ".repeat(65 * 1024),
        &a_login("x")[1..]
    );
    for login in [many, large] {
        let stage = Stage::playing("");
        write(&stage.login(), &login);
        let holds = stage.runner.holds_login(Program::Claude, &["x"], &[]);
        assert!(holds.is_err());
        let end = stage.run(job()).await;
        assert!(asks_for_login(&stage, &end));
        assert!(end.words.contains("isn't surely the one"), "{}", end.words);
        assert!(!stage.login().exists());
    }
}

/// Then nobody could find it in a result.
#[tokio::test]
async fn nobody_starts_with_a_login_that_can_not_be_read() {
    let stage = Stage::playing("");
    for login in ["not JSON", "{}"] {
        write(&stage.login(), login);
        assert!(asks_for_login(&stage, &stage.run(job()).await));
    }
}

/// While it runs, nobody tidies up, so only the last look can notice it.
#[tokio::test]
async fn an_account_swapped_by_a_running_agent_is_noticed() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing(&format!(
        "[ -e \"$TMPDIR/swapped\" ] && touch \"$TMPDIR/second\"
         printf '%s' '{OTHER}' >\"$CLAUDE_CONFIG_DIR/.claude.json\"
         touch \"$TMPDIR/swapped\"
         until [ -e \"$TMPDIR/end\" ]; do sleep 0.02; done"
    ));
    let second = async {
        wait_until(|| stage.fake.temp.join("swapped").exists()).await;
        let end = stage.run_for(WORK, in_conversation(9));
        let end = tokio::time::timeout(Duration::from_secs(10), end).await;
        write(&stage.fake.temp.join("end"), "");
        end
    };
    let (one, two) = tokio::join!(stage.run(job()), second);
    assert!(is_done(&one));
    assert!(two.is_ok_and(|two| asks_for_login(&stage, &two)));
    assert!(!stage.fake.temp.join("second").exists());
}

/// Nobody may take silence for a no.
#[test]
fn what_can_not_be_searched_is_an_error() {
    let stage = Stage::new();
    let search = |files: &[PathBuf]| {
        let runner = &stage.runner;
        runner.holds_login(Program::Claude, &["x"], files)
    };
    for login in ["not JSON", "{}", ""] {
        write(&stage.login(), login);
        assert!(search(&[]).is_err());
    }
    fs::remove_file(stage.login()).expect("remove");
    assert!(search(&[]).is_err());

    write(&stage.login(), LOGIN);
    assert!(!search(&[]).expect("can be read"));
    assert!(search(&[stage.fake.temp.join("missing")]).is_err());
    let closed = stage.fake.temp.join("closed");
    write(&closed, "x");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).expect("chmod");
    assert!(search(&[closed]).is_err());
}

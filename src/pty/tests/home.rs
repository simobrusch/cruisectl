//! The folder with the login of an agent, and what lies on top of it.

use std::fs;
use std::os::unix::fs::symlink;

use rustix::fs::{CWD, Mode, mkfifoat};

use super::super::*;
use super::fake::{Fake, SECRET, finish, has_sandbox, write};

/// With one place of each kind in it.
fn home(fake: &Fake) -> AgentHome {
    let folder = fake.login.clone();
    for name in ["own", "skills"] {
        fs::create_dir(folder.join(name)).expect("create");
    }
    write(&folder.join("settings"), "");
    write(&fake.root.join("mine/kept"), "mine");
    write(&fake.root.join("fixed"), "ours");
    write(&fake.root.join("policy/rules"), "of the company");
    AgentHome {
        own: vec![("own", fake.root.join("mine"))],
        empty: vec!["skills"],
        fixed: vec![("settings", fake.root.join("fixed"))],
        reads: vec![fake.root.join("policy"), fake.root.join("missing")],
        variables: vec![("AGENT_FOLDER".into(), "here".into())],
        ..AgentHome::new(folder)
    }
}

fn limits(fake: &Fake, home: AgentHome) -> Limits {
    let mut limits = fake.agent();
    if let Limits::Agent { home: place, .. } = &mut limits {
        *place = Some(Box::new(home));
    }
    limits
}

#[tokio::test]
async fn it_changes_its_login_and_its_own_part_only() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let home = home(&fake);
    let script = format!(
        "cd ~/.agent; cat login own/kept settings {policy}/rules; echo new >next && \
         mv next login && echo renewed; \
         for name in own skills settings; do mv $name away; rm -rf $name; done; \
         echo more >own/more; echo x >settings; echo x >skills/x; echo x >{policy}/rules; echo \"$AGENT_FOLDER\"; \
         ls -A {root}; echo end",
        policy = fake.root.join("policy").display(),
        root = fake.root.display(),
    );

    let running = start(fake.launch(&script, limits(&fake, home))).expect("should start");
    let (text, _) = finish(&running).await;

    for part in [
        "own login",
        "mine",
        "ours",
        "of the company",
        "renewed",
        "here\r\n",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(
        !text.contains("missing") && !text.contains("fixed\r\n"),
        "{text}"
    );
    let read = |name: &str| fs::read_to_string(fake.root.join(name)).expect("a file");
    assert_eq!(read("home/.agent/login"), "new\n");
    assert_eq!(read("mine/more"), "more\n");
    assert_eq!(
        (read("fixed").as_str(), read("policy/rules").as_str()),
        ("ours", "of the company")
    );
    let left = fs::read_dir(fake.login.join("skills")).expect("a folder");
    assert_eq!(left.count(), 0);
}

#[tokio::test]
async fn a_place_that_leads_elsewhere_is_refused() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let good = home(&fake);
    symlink(fake.home.join(".ssh"), fake.login.join("link")).expect("link");
    let secret = fake.home.join(".ssh/id_ed25519");
    let linked = fake.root.join("linked");
    symlink(&secret, &linked).expect("link");
    let mine = fake.root.join("mine");
    let own = |name, path: &PathBuf| AgentHome {
        own: vec![(name, path.clone())],
        ..good.clone()
    };
    let empty = |name| AgentHome {
        empty: vec![name],
        ..good.clone()
    };
    for (why, home) in [
        ("a link in the folder", own("link", &mine)),
        ("a file for a folder", own("settings", &mine)),
        ("nothing there", own("none", &mine)),
        ("a way up", own("..", &mine)),
        ("deeper", own("own/deep", &mine)),
        ("a link", own("settings", &linked)),
        ("the work folder", own("own", &fake.folder)),
        ("itself", own("own", &fake.login)),
        ("a link to cover", empty("link")),
        ("a file to cover", empty("settings")),
    ] {
        let error = start(fake.launch("echo started", limits(&fake, home))).err();
        assert!(
            matches!(error, Some(StartError::Unsafe(_))),
            "{why}: {error:?}"
        );
    }
}

/// What an agent may read can't show the login a second time.
#[tokio::test]
async fn a_folder_with_the_login_in_it_can_not_be_read_besides() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let mut limits = fake.agent();
    if let Limits::Agent { reads, .. } = &mut limits {
        reads.push(fake.login.clone());
    }
    let error = start(fake.launch("echo started", limits)).err();
    assert!(matches!(error, Some(StartError::Unsafe(_))), "{error:?}");
}

#[tokio::test]
async fn one_that_only_reads_changes_no_file_of_the_work() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let mut limits = fake.agent();
    if let Limits::Agent { may_write, .. } = &mut limits {
        *may_write = false;
    }
    let script = "cat file; echo bad >file; echo bad >new; echo bad >.git/config; \
         echo fine >\"$TMPDIR/note\"; echo fine >~/.agent/note; echo end";
    let running = start(fake.launch(script, limits)).expect("should start");
    let (text, _) = finish(&running).await;

    assert!(
        text.starts_with("one\r\n") && text.ends_with("end\r\n"),
        "{text}"
    );
    let file = fs::read_to_string(fake.folder.join("file"));
    assert_eq!(file.expect("a file"), "one\n");
    assert!(!fake.folder.join("new").exists());
    let config = fs::read_to_string(fake.git.join("config")).expect("a file");
    assert!(!config.contains("bad"));
    assert!(fake.temp.join("note").exists() && fake.login.join("note").exists());
    assert!(!text.contains(SECRET));
}

/// What else it reads could otherwise be changed by the agent itself, or be a
/// way to another program.
#[tokio::test]
async fn only_plain_files_out_of_its_reach_are_read_besides() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let good = home(&fake);
    let with_pipe = fake.root.join("with pipe");
    fs::create_dir(&with_pipe).expect("create");
    mkfifoat(CWD, with_pipe.join("pipe"), Mode::RUSR).expect("a pipe");
    let inside = fake.folder.join("inside");
    write(&inside, "x");
    for (why, path) in [
        ("the work folder", &inside),
        ("the login", &fake.login),
        ("a pipe", &with_pipe),
    ] {
        let home = AgentHome {
            reads: vec![path.clone()],
            ..good.clone()
        };
        let error = start(fake.launch("echo started", limits(&fake, home))).err();
        assert!(
            matches!(error, Some(StartError::Unsafe(_))),
            "{why}: {error:?}"
        );
    }
}

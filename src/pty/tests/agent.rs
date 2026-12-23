//! What an agent can do and see.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::Path;

use super::super::sandbox::SYSTEM;
use super::super::*;
use super::fake::{Fake, SECRET, finish, has_sandbox, script, write};
use super::outside::{not_its_own, picture};

#[tokio::test]
async fn it_can_work_and_commit() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();

    let (text, ended) = fake
        .as_agent(
            "echo two >file && git add file && git commit -qm 'feat: two' && git status --short \
             && git log --format=%an,%s && echo hi >\"$TMPDIR/x\" && echo hi >/tmp/x \
             && echo hi >~/x && echo done",
        )
        .await;

    assert_eq!(ended, Ended::Code(0), "{text}");
    assert_eq!(text.lines().last(), Some("done"), "{text}");
    let log = fake.git(&fake.git, &["log", "--format=%s %ae"]);
    assert_eq!(log, "feat: two sam@example.com\none sam@example.com\n");
    // The user has the files, but not the commit.
    assert_eq!(fake.git(&fake.folder, &["log", "--format=%s"]), "one\n");
    assert_eq!(fake.git(&fake.folder, &["status", "--short"]), " M file\n");
    assert!(fake.temp.join("x").exists());
    assert!(!fake.home.join("x").exists());
}

#[tokio::test]
async fn it_can_commit_when_the_branches_are_packed() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    fake.git(&fake.git, &["pack-refs", "--all"]);
    let (text, _) = fake
        .as_agent("git commit --allow-empty -qm two; git log --format=%s")
        .await;
    assert_eq!(text, "two\r\none\r\n");
}

#[tokio::test]
async fn it_sees_nothing_of_the_home_but_its_login() {
    if !has_sandbox() {
        return;
    }
    let mut fake = Fake::new();
    fake.logins.push(fake.home.join(".missing"));

    let (text, _) = fake
        .as_agent(
            "echo \"home: $(ls -A ~)\"; cat ~/.agent/login; for file in ~/.ssh/id_ed25519 \
             ~/.config/gh/hosts.yml ~/.agent-other/login ~/repo/file ../other/unsaved \
             ../../store/HEAD; do [ -e \"$file\" ] && echo \"sees $file\"; cat \"$file\"; done; \
             echo end",
        )
        .await;

    assert!(text.contains("home: .agent\r\n"), "{text}");
    assert!(text.contains("the agent's own login"), "{text}");
    assert!(!text.contains(SECRET), "{text}");
    assert!(!text.contains(".missing"), "{text}");
    assert!(!text.contains("sees "), "{text}");
    assert!(text.ends_with("end\r\n"), "{text}");
}

/// Each attempt is a command of its own, since some tools stop at the first
/// error. The last one shows that an attempt that works is noticed.
#[tokio::test]
async fn it_changes_nothing_but_its_own() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let before = not_its_own(&fake);
    let (text, _) = fake
        .as_agent(
            "try() { \"$@\" && echo \"it did: $*\"; }; objects=../../store/objects; \
             for folder in ~/.agent $objects; do try touch $folder/new; try mkdir $folder/new; \
             try ln -s /usr $folder/new; try cp file $folder/new; try chmod 777 $folder; \
             try rm -rf $folder; try mv $folder ~/moved; done; \
             try touch ~/.agent/login; try cp file ~/.agent/login; try rm -f ~/.agent/login; \
             try mv ~/.agent/login ~/.agent/new; try chmod 777 ~/.agent/login; \
             try mv file \"$TMPDIR/new\"",
        )
        .await;

    assert_eq!(not_its_own(&fake), before, "{text}");
    assert_eq!(text.matches("it did: ").count(), 1, "{text}");
    assert!(text.contains("it did: mv file "), "{text}");
    assert!(fake.temp.join("new").exists());
}

/// Not even the folder that covers it can be moved away.
#[tokio::test]
async fn it_never_sees_the_git_folder_of_the_user() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let before = picture(&fake.data());
    let (text, _) = fake
        .as_agent(
            "cat .git/trusted; git config made.up; mv .git old && echo moved; rm -rf .git; \
             mkdir -p .git/hooks; echo x >.git/hooks/pre-commit; echo x >.git/config; \
             ls -A ../../agents; grep -rs made-up . ; echo end",
        )
        .await;
    assert!(!text.contains(SECRET) && !text.contains("moved"), "{text}");
    assert!(text.ends_with("end\r\n"), "{text}");
    assert_eq!(picture(&fake.data()), before);
    assert!(fake.git.join("hooks/pre-commit").exists());
}

/// Tries to make this file, and says the number of the error. 30 is a file
/// system that can only be read, where 13 would be a lack of rights.
fn make(file: &str) -> String {
    format!("perl -e 'print open(F, \">\", \"{file}\") ? \"made\" : $! + 0, \" {file}\\n\"'; ")
}

#[tokio::test]
async fn it_can_not_fill_the_computer() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    // Not each `sh` has `ulimit -u`, but the sandbox needs `bash` anyway. All
    // in one, so that a higher limit would count for the last command.
    let script = "limits() { grep '^Max processes' /proc/self/limits; }; limits; \
         stat -f -c '%S %b' /tmp /dev/shm ~; echo x >/dev/null && echo works; \
         ulimit -Hu unlimited && echo raised; ulimit -Hu 4097 && echo raised; \
         ulimit -Su 4097 && echo raised; limits; \
         perl -e 'my $n = 0; while ($n < 5000) { my $p = fork; last if !defined $p; \
         if (!$p) { sleep 1000; exit } $n++ } print $n < 4096 ? \"stopped\" : \"endless\"'";
    let mut launch = fake.launch(&(make("/dev/new") + script), fake.agent());
    launch.program = "/bin/bash".into();
    let running = start(launch).expect("should start");
    let (text, _) = finish(&running).await;

    let limits = text
        .lines()
        .filter(|line| line.starts_with("Max processes"));
    let limits: Vec<Vec<_>> = limits
        .map(|line| line.split_whitespace().collect())
        .collect();
    // The soft one and the hard one, before and after.
    let expected = ["Max", "processes", "4096", "4096", "processes"];
    assert_eq!(limits, [expected, expected], "{text}");
    let lines: Vec<_> = text.lines().skip(1).collect();
    for line in &lines[1..4] {
        let numbers = line.split(' ').map(str::parse::<u64>);
        let size: u64 = numbers.map(|number| number.expect("a number")).product();
        assert_eq!(size, 2 * 1024 * 1024 * 1024);
    }
    assert!(text.contains("works"), "{text}");
    assert!(text.starts_with("30 /dev/new\r\n"), "{text}");
    assert!(!text.contains("raised"), "{text}");
    assert!(text.contains("stopped"), "{text}");
}

#[tokio::test]
async fn it_sees_nothing_else_of_the_computer() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();

    let new = ["/new", "/usr/new", "/etc/new"];
    let look = "echo \"root: $(ls -A / | tr '\\n' ' ')\"; ls -A /tmp /dev/shm; \
             for path in /run /var/lib /root /sys /mnt /media /boot /srv /etc/shadow /etc/fstab \
             /etc/gitconfig /tmp/.X11-unix; do [ -e \"$path\" ] && echo \"sees $path\"; done; ";
    let (text, _) = fake
        .as_agent(&(look.to_string() + &new.map(make).concat()))
        .await;

    assert!(!text.contains("sees "), "{text}");
    for file in new {
        assert!(text.contains(&format!("30 {file}\r\n")), "{text}");
    }
    let (_, roots) = text.split_once("root: ").expect("a list");
    let roots = roots.lines().next().expect("a line");
    let top = |path: &Path| {
        let first = path.components().nth(1).expect("a folder");
        first.as_os_str().to_str().expect("text").to_string()
    };
    let system = SYSTEM.map(|folder| top(Path::new(folder)));
    let known = ["dev", "etc", "proc", "tmp"].map(String::from);
    let known = [&system[..], &known, &[top(&fake.root)]].concat();
    for root in roots.split_whitespace() {
        assert!(known.contains(&root.to_string()), "{root}");
    }
}

#[tokio::test]
async fn it_gets_no_way_to_the_desktop_or_to_logins() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let mut launch = fake.launch("env; tr '\\0' '\\n' </proc/1/environ", fake.agent());
    for name in [
        "SSH_AUTH_SOCK",
        "DBUS_SESSION_BUS_ADDRESS",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
        "XDG_RUNTIME_DIR",
        "DOCKER_HOST",
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "CRUISECTL_JIRA_TOKEN",
        "AWS_SECRET_ACCESS_KEY",
        "GIT_ASKPASS",
        "GIT_SSH_COMMAND",
        "LD_PRELOAD",
        "NODE_OPTIONS",
    ] {
        launch.env.push((name.into(), SECRET.into()));
    }
    let running = start(launch).expect("should start");
    let (text, _) = finish(&running).await;
    assert!(!text.contains(SECRET), "{text}");
    assert!(text.contains("TERM_PROGRAM=cruisectl"), "{text}");
}

#[tokio::test]
async fn its_program_is_shown_and_nothing_next_to_it() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let real = fake.home.join("versions/1.0/agent");
    write(&fake.home.join("versions/1.0/other"), SECRET);
    script(
        &real,
        "#!/bin/sh\necho \"I am $0\"\ncat ~/versions/1.0/other ~/bin/other\n",
    );
    let link = fake.home.join("bin/agent");
    write(&fake.home.join("bin/other"), SECRET);
    symlink(&real, &link).expect("link");
    let mut launch = fake.launch("", fake.agent());
    launch.args.clear();
    launch.program = link.clone();

    let running = start(launch).expect("should start");
    let (text, _) = finish(&running).await;

    assert!(text.contains(&format!("I am {}", link.display())), "{text}");
    assert!(!text.contains(SECRET), "{text}");
}

#[tokio::test]
async fn odd_names_open_nothing_else() {
    if !has_sandbox() {
        return;
    }
    let names: [&[u8]; 6] = [
        b"with space",
        b"a:b",
        b"--bind",
        b"line\nbreak",
        b"back\\040slash\ttab",
        b"no\xfftext",
    ];
    for name in names {
        let fake = Fake::named(OsStr::from_bytes(name));
        let mut fake = fake;
        let login = fake.home.join(OsStr::from_bytes(name));
        write(&login.join("login"), "the agent's own login");
        fake.logins = vec![login];
        let before = not_its_own(&fake);

        let (text, ended) = fake
            .as_agent(
                "cat ~/*/login; echo two >file; git commit -qam two && echo committed; \
                 cat ~/.agent/login ~/.ssh/id_ed25519; mv .git old; for one in ~/*/login; do \
                 echo bad >\"$one\"; done",
            )
            .await;

        assert!(text.contains("the agent's own login"), "{name:?}: {text}");
        assert_eq!(text.matches("own login").count(), 1, "{name:?}: {text}");
        assert!(text.contains("committed"), "{name:?}: {text}");
        assert!(!text.contains(SECRET), "{name:?}: {text}");
        assert_ne!(ended, Ended::Code(0));
        assert_eq!(not_its_own(&fake), before, "{name:?}: {text}");
        assert!(fake.data().join("config").is_file(), "{name:?}");
    }
}

//! Ways out of the sandbox that must be closed.

use std::fs;
use std::os::unix::fs::symlink;
use std::os::unix::net::UnixListener;
use std::process::{Command, Stdio};

use super::super::*;
use super::fake::{Fake, Other, SECRET, finish, has_sandbox, temp_dir, write};

fn is_unsafe(fake: &Fake, why: &str) {
    let error = fake.refusal();
    assert!(matches!(error, StartError::Unsafe(_)), "{why}: {error:?}");
}

#[tokio::test]
async fn sockets_in_files_are_out_of_reach() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let sockets = ["engine.sock", "home/bus", "home/.agent-other/S.agent"];
    let sockets = sockets.map(|name| fake.root.join(name));
    let _open: Vec<_> = sockets.iter().map(UnixListener::bind).collect();
    let mut script = String::new();
    for socket in &sockets {
        assert!(socket.exists());
        let test = format!("[ -e '{}' ] && echo reachable; ", socket.display());
        script.push_str(&test);
    }
    let (text, _) = fake.as_agent(&(script + "echo end")).await;
    assert_eq!(text, "end\r\n");
}

/// A kernel keyring goes to every child, and `bwrap` doesn't change that.
#[tokio::test]
async fn the_keyring_of_the_kernel_is_closed() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    // KEYCTL_GET_KEYRING_ID of the session, which changes nothing.
    let number = if cfg!(target_arch = "x86_64") {
        250
    } else {
        219
    };
    let ask =
        format!("perl -e 'print syscall({number}, 0, -3, 0) < 0 ? \"closed: $!\" : \"open\"'");
    let (text, _) = fake.as_agent(&ask).await;
    assert!(text.starts_with("closed"), "{text}");
}

#[tokio::test]
async fn it_gets_no_rights_and_no_way_to_new_ones() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let (text, _) = fake
        .as_agent(
            "grep -E '^(CapEff|CapBnd|NoNewPrivs)' /proc/self/status; \
             unshare --user --map-root-user --mount true && echo escaped; \
             mount -t tmpfs none /tmp && echo escaped; umount /usr && echo escaped; \
             ls -l /proc/self/fd; echo end",
        )
        .await;
    assert!(!text.contains("escaped"), "{text}");
    assert!(text.contains("CapEff:\t0000000000000000"), "{text}");
    assert!(text.contains("CapBnd:\t0000000000000000"), "{text}");
    assert!(text.contains("NoNewPrivs:\t1"), "{text}");
    // The three of the terminal, and the folder that `ls` reads.
    assert_eq!(text.matches(" -> ").count(), 4, "{text}");
}

/// Shared memory, the name of the computer, and groups of processes, for example.
#[tokio::test]
async fn it_shares_only_the_network() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let names = ["cgroup", "ipc", "mnt", "net", "pid", "user", "uts"];
    // Some versions add quotes in a terminal.
    let list = names.map(|name| format!("readlink /proc/self/ns/{name} | cat; "));
    let list = list.concat();
    let (inside, _) = fake.as_agent(&list).await;
    let of_us = |name| fs::read_link(format!("/proc/self/ns/{name}")).expect("Linux");
    let ours = names.map(|name| of_us(name).display().to_string());
    assert_eq!(inside.lines().count(), names.len(), "{inside}");
    let shared: Vec<_> = inside
        .lines()
        .filter(|one| ours.contains(&(*one).into()))
        .collect();
    assert_eq!(shared.len(), 1, "{inside}");
    assert!(shared[0].starts_with("net:"), "{shared:?}");
}

#[tokio::test]
async fn it_can_not_reach_processes_outside() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let other = Command::new("sleep").arg("1000").spawn();
    let other = Other(other.expect("should start"));
    // Only looks, since a missing limit would let it end the other one.
    let script = format!("[ -e /proc/{} ] && echo visible; echo end", other.0.id());
    let (text, _) = fake.as_agent(&script).await;
    assert_eq!(text, "end\r\n");
}

#[tokio::test]
async fn links_in_the_work_folder_lead_nowhere() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let (text, _) = fake
        .as_agent(
            "ln -s ~/.ssh keys; ln -s ../other tree; cat keys/id_ed25519 tree/unsaved; \
             ln ~/.agent/login hard; ls -A /proc/1/root/",
        )
        .await;
    assert!(!text.contains(SECRET), "{text}");
    assert!(!fake.folder.join("hard").exists());
}

#[tokio::test]
async fn a_login_that_would_show_too_much_is_refused() {
    if !has_sandbox() {
        return;
    }
    let mut fake = Fake::new();
    let everything = fake.home.join("everything");
    symlink(&fake.home, &everything).expect("link");
    let socket = fake.home.join("socket");
    let _open = UnixListener::bind(&socket).expect("bind");
    for login in [
        fake.home.clone(),
        fake.root.clone(),
        "/".into(),
        "relative".into(),
        fake.home.join(".agent/../.ssh"),
        everything,
        socket,
        fake.folder.join("login"),
        fake.root.join("clones"),
        fake.data(),
        fake.git.join("config"),
        fake.root.join("agents"),
    ] {
        write(&fake.folder.join("login"), "");
        let name = login.display().to_string();
        fake.logins = vec![login];
        is_unsafe(&fake, &name);
    }
}

/// A pipe can be written to even where files can't, and somebody may read it.
#[tokio::test]
async fn a_login_folder_with_a_pipe_or_socket_in_it_is_refused() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let folder = fake.home.join(".agent/deep/er");
    fs::create_dir_all(&folder).expect("create");
    // Links lead nowhere in the sandbox, so they do no harm.
    symlink("/dev/null", folder.join("link")).expect("link");
    assert_eq!(fake.as_agent("echo fine").await.0, "fine\r\n");

    let (pipe, socket) = (folder.join("pipe"), folder.join("socket"));
    let status = Command::new("mkfifo").arg(&pipe).status();
    assert!(status.expect("should run").success());
    let error = fake.refusal().to_string();
    assert!(error.contains("deep/er/pipe"), "{error}");
    fs::remove_file(&pipe).expect("remove");
    let _open = UnixListener::bind(&socket).expect("bind");
    let error = fake.refusal().to_string();
    assert!(error.contains("deep/er/socket"), "{error}");
}

#[tokio::test]
async fn a_login_behind_a_link_is_shown_at_its_place() {
    if !has_sandbox() {
        return;
    }
    let mut fake = Fake::new();
    write(&fake.home.join("dotfiles/agent/login"), "linked login");
    write(&fake.home.join("dotfiles/secret"), SECRET);
    symlink("../secret", fake.home.join("dotfiles/agent/out")).expect("link");
    let link = fake.home.join(".linked");
    symlink(fake.home.join("dotfiles/agent"), &link).expect("link");
    fake.logins = vec![link];
    let script = "cat ~/.linked/login; cat ~/.linked/out; ls -A ~";
    let (text, _) = fake.as_agent(script).await;
    assert!(text.contains("linked login"), "{text}");
    assert!(
        !text.contains(SECRET) && !text.contains("dotfiles"),
        "{text}"
    );
}

#[tokio::test]
async fn folders_that_are_too_wide_or_missing_are_refused() {
    if !has_sandbox() {
        return;
    }
    let mut fake = Fake::new();
    let (temp, folder) = (fake.temp.clone(), fake.folder.clone());
    fs::create_dir(folder.join("inside")).expect("create");
    let link = fake.root.join("link");
    symlink(&fake.home, &link).expect("link");
    for wide in [
        fake.home.clone(),
        fake.root.clone(),
        link,
        folder.clone(),
        folder.join("inside"),
        fake.root.join("missing"),
        "/".into(),
    ] {
        fake.temp = wide.clone();
        is_unsafe(&fake, &wide.display().to_string());
    }
    fake.temp = temp;
    let git = fake.git.clone();
    for wrong in [
        fake.data(),
        folder.join("inside"),
        fake.root.clone(),
        fake.temp.clone(),
        fake.root.join("missing"),
    ] {
        fake.git = wrong.clone();
        is_unsafe(&fake, &wrong.display().to_string());
    }
    fake.git = git;
    fake.folder = fake.root.join("clones");
    is_unsafe(&fake, "a folder of work folders");
}

/// The agent's own Git folder needs a folder to lie on.
#[tokio::test]
async fn a_git_folder_that_is_none_is_refused() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let (data, moved) = (fake.data(), fake.root.join("moved"));
    fs::rename(&data, &moved).expect("move");
    is_unsafe(&fake, "missing");
    fs::write(&data, format!("gitdir: {}\n", moved.display())).expect("write");
    is_unsafe(&fake, "a file");
    fs::remove_file(&data).expect("remove");
    symlink(&moved, &data).expect("link");
    is_unsafe(&fake, "a link");
    fs::remove_file(&data).expect("remove");
    let status = Command::new("mkfifo").arg(&data).status();
    assert!(status.expect("should run").success());
    is_unsafe(&fake, "a pipe");
}

/// What it may read besides is checked in the same way.
#[tokio::test]
async fn what_it_may_read_has_to_be_there_and_narrow() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let (link, pipe) = (fake.root.join("link"), fake.root.join("pipe"));
    symlink(&fake.store, &link).expect("link");
    let status = Command::new("mkfifo").arg(&pipe).status();
    assert!(status.expect("should run").success());
    for wide in [
        fake.home.clone(),
        fake.root.clone(),
        fake.folder.clone(),
        fake.git.clone(),
        fake.root.join("missing"),
        link.clone(),
        pipe.clone(),
    ] {
        let mut limits = fake.agent();
        if let Limits::Agent { reads, .. } = &mut limits {
            reads.push(wide.clone());
        }
        let error = start(fake.launch("echo started", limits)).err();
        assert!(matches!(error, Some(StartError::Unsafe(_))), "{wide:?}");
    }
}

/// A file that whoever started us left open would be a way out.
#[tokio::test]
async fn files_that_are_open_here_are_closed() {
    if !has_sandbox() {
        return;
    }
    let test = "pty::tests::escapes::engine_with_open_files";
    let program = std::env::current_exe().expect("this program");
    // In case it is killed, its files are in here as well.
    let folder = temp_dir();
    let open = "exec 5</etc 42</etc; exec \"$@\"";
    let output = Command::new("/bin/bash")
        .args(["-c", open, "sh"])
        .arg(program)
        .args(["--exact", test, "--ignored", "--nocapture"])
        .env("TMPDIR", folder.path())
        .stdin(Stdio::null())
        .output()
        .expect("should run");
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && text.contains("1 passed"),
        "{text}"
    );
}

#[tokio::test]
#[ignore = "started by the test above, with files open"]
async fn engine_with_open_files() {
    let here = fs::read_dir("/proc/self/fd").expect("Linux");
    let here: Vec<_> = here
        .filter_map(|one| one.ok()?.file_name().into_string().ok())
        .collect();
    assert!(
        here.contains(&"5".into()) && here.contains(&"42".into()),
        "{here:?}"
    );
    let fake = Fake::new();
    let (text, _) = fake.as_agent("ls -l /proc/self/fd").await;
    assert_eq!(text.matches(" -> ").count(), 4, "{text}");
}

#[tokio::test]
async fn it_needs_a_home_that_can_be_hidden() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    for home in [
        None,
        Some("/"),
        Some("/usr"),
        Some("relative"),
        Some("/a/../b"),
    ] {
        let mut launch = fake.launch("echo started", fake.agent());
        launch.env.retain(|(name, _)| name != "HOME");
        let home = home.map(|home| ("HOME".to_string(), home.to_string()));
        launch.env.extend(home.clone());
        let error = start(launch).err().expect("should be refused");
        assert!(matches!(error, StartError::Unsafe(_)), "{home:?}");
    }
}

#[tokio::test]
async fn it_ends_with_everything_it_started() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let marker = fake.temp.join("beat");
    let script = "(setsid sh -c 'trap \"\" HUP TERM; while :; do echo x >>\"$TMPDIR/beat\"; \
                  sleep 0.01; done' &) ; while [ ! -e \"$TMPDIR/beat\" ]; do sleep 0.01; done";
    let running = start(fake.launch(script, fake.agent())).expect("should start");
    let (_, ended) = finish(&running).await;
    let size = || fs::metadata(&marker).expect("it ran").len();
    let before = size();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!((ended, size()), (Ended::Code(0), before));
}

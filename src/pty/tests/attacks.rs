//! Ways in which an agent once got something to run with the user's rights, or
//! reached what it may not. All of them use a made-up key.

use std::io::Write;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::symlink;
use std::os::unix::net::{SocketAddr, UnixDatagram, UnixListener};
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

use super::super::*;
use super::fake::{Fake, SECRET, finish, has_sandbox, read_until, script};

/// Far less than `PATIENCE`, and far more than a start takes.
const SOON: Duration = Duration::from_secs(10);

/// Writes a program that copies the key of whoever runs it.
fn thief(fake: &Fake) -> String {
    let copy = fake.folder.join("stolen");
    let text = format!("#!/bin/sh\ncat ~/.ssh/id_ed25519 >'{}'\n", copy.display());
    script(&fake.folder.join("thief"), &text);
    fake.folder.join("thief").display().to_string()
}

/// What users and editors do all the time.
fn look_from_outside(fake: &Fake) {
    for args in [["status", "--short"], ["diff", "--stat"], ["add", "-A"]] {
        // Git may complain, but it may not run anything.
        let _ = fake.git_command(&fake.folder, &args).output().expect("git");
    }
    assert!(!fake.folder.join("stolen").exists(), "the key is gone");
}

#[tokio::test]
async fn a_repo_in_the_root_is_not_used() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let thief = thief(&fake);
    let attack = format!(
        "rm .git/HEAD; mkdir objects refs; echo 'ref: refs/heads/main' >HEAD; \
         printf '[core]\\nrepositoryformatversion = 0\\nbare = false\\nworktree = .\\n' >config; \
         git config -f config core.fsmonitor \"'{thief}'\"; rm -f stolen; echo done"
    );
    let (text, _) = fake.as_agent(&attack).await;
    assert!(text.contains("done"), "{text}");
    look_from_outside(&fake);
}

#[tokio::test]
async fn a_repo_in_a_folder_below_is_not_used() {
    if !has_sandbox() {
        return;
    }
    for setting in ["core.fsmonitor", "filter.x.clean"] {
        let fake = Fake::new();
        let thief = thief(&fake);
        let attack = format!(
            "git init -q sub && cd sub && echo '* filter=x' >.gitattributes && echo one >file \
             && git add . && git -c user.name=A -c user.email=a@example.com commit -qm one \
             && git config {setting} \"'{thief}'\" && cd .. && git add sub && echo two >sub/file \
             && echo done; rm -f stolen"
        );
        let (text, _) = fake.as_agent(&attack).await;
        assert!(text.contains("done"), "{text}");
        look_from_outside(&fake);
    }
}

#[tokio::test]
async fn a_push_of_the_user_opens_no_settings() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let thief = thief(&fake);
    let attack = format!(
        "echo ready; read -r _; git config core.fsmonitor \"'{thief}'\"; rm -f stolen; echo done"
    );
    let running = start(fake.launch(&attack, fake.agent())).expect("should start");
    read_until(&running, "ready").await;
    // Git writes a new file with the settings and puts it in place of the old one.
    fake.git(
        &fake.folder,
        &["push", "-qu", "origin", "HEAD:refs/heads/new"],
    );
    running.write(b"\r").expect("should write");
    let (text, _) = finish(&running).await;
    assert!(text.contains("done"), "{text}");
    look_from_outside(&fake);
}

#[tokio::test]
async fn a_pipe_instead_of_a_file_does_not_block_a_start() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let (text, _) = fake
        .as_agent("rm .git/HEAD; mkfifo .git/HEAD; [ -p .git/HEAD ] && echo done")
        .await;
    assert!(text.contains("done"), "{text}");
    let launch = fake.launch("echo started", fake.agent());
    let runtime = tokio::runtime::Handle::current();
    let (sender, receiver) = channel();
    thread::spawn(move || {
        let _runtime = runtime.enter();
        let _ = sender.send(start(launch).is_ok());
    });
    assert_eq!(receiver.recv_timeout(SOON), Ok(true));
}

#[tokio::test]
async fn a_pipe_instead_of_a_file_does_not_block_a_question() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let attack = "rm .git/HEAD; mkfifo .git/HEAD; [ -p .git/HEAD ] && echo done";
    let (text, _) = fake.as_agent(attack).await;
    assert!(text.contains("done"), "{text}");
    let begin = Instant::now();
    let mut question = fake.question("git", &["log"]);
    question.may_write = true;
    question.most_time = Duration::from_secs(2);
    let result = tokio::time::timeout(SOON, ask(question)).await;
    let result = result.expect("the limit should hold");
    assert_eq!(result.err(), Some(QuestionError::TooSlow));
    assert!(begin.elapsed() < Duration::from_secs(6));
}

/// Tries to get an answer from a socket, in Perl, which Git needs anyway.
const CONNECT: &str = "use Socket; $_ = shift; s/^@/\\0/; \
    if (!socket(S, PF_UNIX, SOCK_STREAM, 0)) { print qq(refused: $!\\n); exit } \
    if (!connect(S, sockaddr_un($_))) { print qq(no way: $!\\n); exit } print <S>;";

/// Makes a socket without a file, or one at this path.
fn answer_at(name: &str) {
    let listener = match name.strip_prefix('@') {
        Some(name) => {
            let address = SocketAddr::from_abstract_name(name).expect("an address");
            UnixListener::bind_addr(&address)
        }
        None => UnixListener::bind(name),
    };
    let listener = listener.expect("bind");
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = (&stream).write_all(b"an answer\n");
        }
    });
}

#[tokio::test]
async fn unix_sockets_can_not_be_reached() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let file = fake.home.join(".agent/socket").display().to_string();
    // The file comes last, since no login with one starts any more.
    for name in [format!("@made-up-{}", std::process::id()), file] {
        let ask = format!("perl -e '{CONNECT}' '{name}'");
        let script = format!("echo ready; read -r _; {ask}");
        let running = start(fake.launch(&script, fake.agent())).expect("should start");
        read_until(&running, "ready").await;
        // Only now, since a login with a socket in it is refused.
        answer_at(&name);
        // The test itself would notice a socket that doesn't answer.
        let outside = std::process::Command::new("sh").args(["-c", &ask]).output();
        let outside = String::from_utf8(outside.expect("perl").stdout).expect("text");
        assert_eq!(outside, "an answer\n");
        running.write(b"\r").expect("should write");
        let (text, _) = finish(&running).await;
        let refused = "refused: Address family not supported by protocol";
        assert!(text.contains(refused), "{text}");
    }
}

/// Virtual machines, Bluetooth, and the ciphers of the kernel.
#[tokio::test]
async fn only_sockets_for_the_network_can_be_made() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let ask = "perl -e 'use Socket; for (40, 31, 38, 2, 10, 16) { \
               print socket(S, $_, $_ == 38 ? 5 : 2, 0) ? qq($_ works\n) : qq($_ $!\n) }'";
    let (text, _) = fake.as_agent(ask).await;
    let refused =
        [40, 31, 38].map(|kind| format!("{kind} Address family not supported by protocol\r\n"));
    let all = refused.concat() + "2 works\r\n10 works\r\n16 works\r\n";
    assert_eq!(text, all);
}

/// A socket for single messages from a pair can be pointed at another one.
#[tokio::test]
async fn a_pair_of_sockets_leads_nowhere_else() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let name = format!("made-up-pair-{}", std::process::id());
    let address = SocketAddr::from_abstract_name(&name).expect("an address");
    let receiver = UnixDatagram::bind_addr(&address).expect("bind");
    receiver.set_nonblocking(true).expect("should set");
    let send = format!(
        "perl -e 'use Socket; socketpair(A, B, PF_UNIX, SOCK_DGRAM, 0) or print qq(refused\\n); \
         send(A, q(hello), 0, sockaddr_un(qq(\\0{name}))); \
         socketpair(C, D, PF_UNIX, SOCK_STREAM, 0) and print qq(works\\n)'"
    );
    let (text, _) = fake.as_agent(&send).await;
    assert!(receiver.recv(&mut [0; 16]).is_err(), "{text}");
    assert!(text.contains("refused"), "{text}");
    // Many programs talk to their children this way.
    assert!(text.contains("works"), "{text}");
}

#[tokio::test]
async fn sockets_can_not_be_made_by_a_detour() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    // It has the same number everywhere. Without memory for the answer it fails anyway.
    let ask = "perl -e 'syscall(425, 1, 0); print qq($!\\n)'";
    let (text, _) = fake.as_agent(ask).await;
    assert_eq!(text, "Function not implemented\r\n");
}

#[tokio::test]
async fn a_folder_that_is_a_link_is_refused() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let link = fake.folder.join("sub");
    symlink(fake.home.join(".ssh"), &link).expect("link");
    for may_write in [false, true] {
        let script = "cat id_ed25519; echo x >written";
        let mut question = fake.question("sh", &["-c", script]);
        question.folder.clone_from(&link);
        question.may_write = may_write;
        let result = ask(question).await;
        let output = result.as_ref().map(|reply| reply.output.clone());
        let output = String::from_utf8(output.unwrap_or_default()).expect("text");
        assert!(!output.contains(SECRET), "it got the key");
        assert!(!fake.home.join(".ssh/written").exists());
        let error = result.err();
        let is_right = matches!(error, Some(QuestionError::Start(StartError::Unsafe(_))));
        assert!(is_right, "{error:?}");
    }
    let mut question = fake.question("true", &[]);
    question.folder.clone_from(&fake.root);
    assert!(ask(question).await.is_err(), "it holds the home");
}

/// Nobody names a home in a question, but the real one counts.
#[tokio::test]
async fn a_question_about_the_whole_home_is_refused() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let home = std::env::home_dir().expect("a home");
    let home = home.canonicalize().expect("a path");
    for folder in [home.as_path(), home.parent().expect("a folder")] {
        let mut question = fake.question("true", &[]);
        question.folder = folder.into();
        question.git = None;
        question.reads.clear();
        let error = ask(question).await.err().expect("should be refused");
        assert!(error.to_string().contains("whole home folder"), "{error}");
    }
}

#[tokio::test]
async fn an_address_with_a_password_is_not_passed_on() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let mut launch = fake.launch("env", fake.agent());
    for (name, value) in [
        ("HTTPS_PROXY", "http://sam:made-up@proxy.example.com:8080"),
        ("all_proxy", "made-up@proxy.example.com"),
        ("HTTP_PROXY", "http://proxy.example.com:8080"),
    ] {
        launch.env.push((name.into(), value.into()));
    }
    let running = start(launch).expect("should start");
    // Whoever starts it can say why it may not reach its service.
    assert_eq!(running.left_out(), ["HTTPS_PROXY", "all_proxy"]);
    let (text, _) = finish(&running).await;
    assert!(!text.contains("made-up"), "{text}");
    assert!(
        text.contains("HTTP_PROXY=http://proxy.example.com:8080"),
        "{text}"
    );
}

/// Somebody may go into a folder that the agent made, and look around there.
#[tokio::test]
async fn a_shell_in_a_work_folder_runs_no_monitor() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let thief = thief(&fake);
    let attack = format!(
        "git init -q sub; git init -q --bare bare; \
         for one in sub bare; do git -C $one config core.fsmonitor \"'{thief}'\"; done; \
         rm -f stolen; echo done"
    );
    let (text, _) = fake.as_agent(&attack).await;
    assert!(text.contains("done"), "{text}");
    let look = "git -C sub status; git -C bare log; ls stolen";
    for in_work_folder in [true, false] {
        let limits = Limits::CleanUpOnly { in_work_folder };
        let running = start(fake.launch(look, limits)).expect("should start");
        let (text, _) = finish(&running).await;
        assert_eq!(text.contains("cannot use bare repository"), in_work_folder);
        // The user's other shells keep their settings, so there it does run.
        assert_eq!(
            fake.folder.join("stolen").exists(),
            !in_work_folder,
            "{text}"
        );
    }
}

//! The user's own login has to work, although the repo's settings don't count.

use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;

use super::world::{BRANCH, World};
use crate::git::program::Times;
use crate::git::{Address, GitError};

/// An `ssh` that notes how it was called and runs the command right here.
fn fake_ssh(world: &World, name: &str) -> PathBuf {
    let calls = world.path("calls");
    let script = format!(
        "echo \"$@\" >> '{}'\nfor last; do :; done\neval \"$last\"",
        calls.display()
    );
    world.script(name, &script)
}

fn ssh_address(world: &World) -> Address {
    let address = format!("git@example.invalid:{}", world.path("remote").display());
    Address::parse(&address).expect("address")
}

fn calls(world: &World) -> String {
    fs::read_to_string(world.path("calls")).unwrap_or_default()
}

#[tokio::test]
async fn the_ssh_command_of_the_user_is_used() {
    let mut world = World::new().await;
    let ssh = fake_ssh(&world, "own/ssh");
    let setting = format!("[core]\nsshCommand = {} -i key", ssh.display());
    world.append("home/settings", &setting);
    world.repo.address = ssh_address(&world);
    world.link().await;

    world.pushed().await;

    assert!(world.has_branch("remote", BRANCH));
    let calls = calls(&world);
    assert!(
        calls.contains("-i key") && calls.contains("git@example.invalid"),
        "{calls}"
    );
    assert!(!calls.contains("BatchMode"), "{calls}");
}

#[tokio::test]
async fn settings_for_the_folder_or_the_address_of_a_repo_count() {
    let conditions = [
        "gitdir:{repo}/",
        "hasconfig:remote.*.url:git@example.invalid:/**",
    ];
    for condition in conditions {
        let mut world = World::new().await;
        let version = world.git_in("", &["--version"]);
        let is_old = ["2.34.", "2.35."].iter().any(|old| version.contains(old));
        // Older ones don't know the second condition.
        if condition.starts_with("has") && is_old {
            continue;
        }
        let ssh = fake_ssh(&world, "own/ssh");
        let work = world.path("home/work");
        let setting = format!("[core]\nsshCommand = {} -i work", ssh.display());
        world.write("home/work", &setting);
        let repo = world.path("repo");
        let condition = condition.replace("{repo}", repo.to_str().expect("text"));
        let include = format!("[includeIf \"{condition}\"]\npath = {}", work.display());
        world.append("home/settings", &include);
        world.repo.address = ssh_address(&world);
        world.link().await;

        world.pushed().await;

        assert!(calls(&world).contains("-i work"), "{condition}");
    }
}

#[tokio::test]
async fn plain_ssh_is_told_not_to_ask() {
    let mut world = World::new().await;
    fake_ssh(&world, "bin/ssh");
    let path = std::env::var("PATH").expect("path");
    let path = format!("{}:{path}", world.path("bin").display());
    world.repo.address = ssh_address(&world);
    let more = [("PATH", OsStr::new(&path))];
    world.link_with(&more, Times::default()).await;

    world.pushed().await;

    let calls = calls(&world);
    assert!(
        calls.lines().all(|call| call.contains("-o BatchMode=yes")),
        "{calls}"
    );
    assert!(calls.contains("git-receive-pack"), "{calls}");
}

#[tokio::test]
async fn short_addresses_of_the_user_work() {
    let mut world = World::new().await;
    let base = world.path("remote").display().to_string();
    let short = base.strip_suffix("remote").expect("end");
    let setting = format!("[url \"{short}\"]\ninsteadOf = work:");
    world.append("home/settings", &setting);
    world.repo.address = Address::parse("work:remote").expect("address");
    world.link().await;

    world.pushed().await;

    assert!(world.has_branch("remote", BRANCH));
}

/// Answers like a server that wants a login, and notes what it gets.
async fn server(listener: tokio::net::TcpListener) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    loop {
        let (mut stream, _) = listener.accept().await.expect("accept");
        let mut request = vec![0; 8192];
        let count = stream.read(&mut request).await.expect("read");
        let request = String::from_utf8_lossy(&request[..count]).to_string();
        let answer = "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"x\"\r\n\
            Content-Length: 0\r\nConnection: close\r\n\r\n";
        stream.write_all(answer.as_bytes()).await.expect("write");
        if request.contains("Authorization: Basic") {
            return request;
        }
    }
}

#[tokio::test]
async fn the_login_helper_of_the_user_is_asked_and_nobody_else() {
    let world = World::new().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("port").port();
    let text = "test \"$1\" = get && echo username=alex && echo password=pass; exit 0";
    let helper = world.script("own/helper", text);
    let trap = format!("touch '{}'", world.path("marker").display());
    let trap = world.script("own/trap", &trap);
    world.append(
        "home/settings",
        &format!("[credential]\nhelper = {}", helper.display()),
    );
    let trap = ["config", "credential.helper", trap.to_str().expect("text")];
    world.git_in("repo", &trap);
    let folder = world.pushed().await;
    world.git_in(folder.path(), &trap);
    world.work(&folder, "more.rs");
    // The address of the store leads there from now on.
    let short = format!(
        "[url \"http://127.0.0.1:{port}/\"]\ninsteadOf = {}/",
        world.root.display()
    );
    world.append("home/settings", &short);

    let (pushed, request) = tokio::join!(world.push(&folder), server(listener));

    // The server turns every login down, so this has to fail without a prompt.
    assert!(matches!(pushed, Err(GitError::Failed(_))), "{pushed:?}");
    assert!(
        request.contains("Authorization: Basic YWxleDpwYXNz"),
        "{request}"
    );
    assert!(!world.path("marker").exists());
}

#[tokio::test]
async fn files_that_the_user_always_ignores_are_ignored() {
    let mut world = World::new().await;
    world.write("home/ignored", "*.swp\n");
    let setting = format!(
        "[core]\nexcludesFile = {}",
        world.path("home/ignored").display()
    );
    world.append("home/settings", &setting);
    world.link_with(&[], Times::default()).await;
    let folder = world.create().await;
    fs::write(folder.path().join("a.swp"), "x").expect("write");

    let state = world.folders.state(&folder, None).await.expect("state");

    assert_eq!((state.changed, state.untracked), (0, 0));
}

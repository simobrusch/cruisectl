//! What agents can do to the engine: nothing. It would believe whoever reaches it, also
//! that a user typed the name of an environment, so the sandbox has to hold.

use std::fs;

use tokio::net::UnixListener;

use super::*;
use crate::domain::{Consent, Deed, Deployments, RunState};
use crate::pty::start;
use crate::pty::tests::fake::{Fake, PATIENCE, finish, has_sandbox, read_until};

/// Sends the messages in each file to a socket, and then reads what became of the deed
/// 1. In Perl, which Git needs anyway.
const CLIENT: &str = "use Socket; my ($at, @files) = @ARGV; local $/; \
    if (!socket(S, PF_UNIX, SOCK_STREAM, 0)) { print qq(refused: $!\\n); exit } \
    if (!connect(S, sockaddr_un($at))) { print qq(no way: $!\\n); exit } \
    for my $file (@files) { \
        open(F, q(<), $file) or die; binmode F; syswrite(S, <F>); \
        my ($all, $said) = q(); \
        until (($said) = $all =~ /Outcome\\W+id\\W+1\\W+outcome\\W+(\\w+)/) { \
            sysread(S, $all, 65536, length $all) or die } \
        print qq($said\\n) }";

async fn waits_for(setup: &Setup, run: u64) -> Deployments {
    let at = Subject::Deployments {
        repo: "shop/billing-api".into(),
        run,
    };
    match setup.jira.demo.github.look(&at).await {
        Ok(Content::Deployments(found)) => found,
        other => panic!("{other:?}"),
    }
}

/// What a user sends who asks for an approval and then types the name.
async fn approval(setup: &Setup, run: u64) -> [Vec<u8>; 2] {
    let waits = waits_for(setup, run).await;
    let environments = waits.waiting.into_iter();
    let deed = Deed::Deploy {
        repo: "shop/billing-api".into(),
        run,
        attempt: waits.attempt,
        head: waits.head,
        environments: environments
            .map(|its| (its.environment, its.name))
            .collect(),
        approve: true,
        comment: String::new(),
    };
    let me = setup.now().github_me.as_ref().map(|me| me.id.clone());
    let with = |consent| ToEngine::Do {
        id: 1,
        me: me.clone(),
        errand: Box::new(deed.clone().into()),
        consent,
    };
    let (mut first, mut second) = (Vec::new(), Vec::new());
    let hello = ToEngine::Hello { protocol: PROTOCOL };
    for message in [hello, with(Consent::None)] {
        write_frame(&mut first, &message).await.expect("write");
    }
    let typed = with(Consent::Typed("production".into()));
    write_frame(&mut second, &typed).await.expect("write");
    [first, second]
}

#[tokio::test]
async fn no_agent_can_approve_a_deployment() {
    if !has_sandbox() {
        return;
    }
    let setup = Setup::synced().await;
    let now = setup.now();
    let mut runs = now.runs.iter();
    let run = runs.find(|run| run.state == RunState::WaitingForApproval);
    let run = run.expect("one in the demo").id;
    let fake = Fake::new();
    let files = ["first", "second"].map(|name| fake.folder.join(name));
    for (file, messages) in files.iter().zip(approval(&setup, run).await) {
        fs::write(file, messages).expect("write");
    }
    // The agent sees this folder, so only the sandbox itself can stop it.
    let at = fake.home.join(".agent/engine.sock");
    let [first, second] = files.each_ref().map(|file| file.display());
    let client = format!("perl -e '{CLIENT}' '{}' '{first}' '{second}'", at.display());
    let script = format!("echo ready; read -r _; {client}");
    let agent = start(fake.launch(&script, fake.agent())).expect("should start");
    read_until(&agent, "ready").await;
    // Only now, since a login with a socket in it is refused.
    let listener = UnixListener::bind(&at).expect("bind");
    let server = setup.server.clone();
    let serving = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            server.welcome(stream);
        }
    });

    agent.write(b"\r").expect("should write");
    let (text, _) = finish(&agent).await;

    let refused = "refused: Address family not supported by protocol";
    assert!(text.contains(refused), "{text}");
    assert_eq!(waits_for(&setup, run).await.waiting.len(), 1);
    // Outside of the sandbox, the same program does it.
    let mut outside = tokio::process::Command::new("sh");
    let outside = outside.args(["-c", &client]).kill_on_drop(true).output();
    let outside = timeout(PATIENCE, outside).await.expect("should end");
    let outside = outside.expect("perl");
    let outside = String::from_utf8_lossy(&outside.stdout).into_owned();
    assert_eq!(outside, "NeedsTyped\nMade\n");
    assert_eq!(waits_for(&setup, run).await.waiting, []);
    serving.abort();
}

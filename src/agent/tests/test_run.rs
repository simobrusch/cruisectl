//! The tests of a repo, in the sandbox.

use std::time::Instant;

use super::*;
use crate::pty::tests::fake::SECRET;

const LONG: Duration = Duration::from_secs(3600);

impl Stage {
    async fn test(&self, command: &str, limit: Duration) -> TestEnd {
        let stop = CancellationToken::new();
        let end = self
            .runner
            .run_test(&self.place(), command, limit, stop)
            .await;
        end.unwrap_or_else(|why| panic!("should run: {why}"))
    }
}

#[tokio::test]
async fn tests_run_in_the_sandbox_without_the_agents_home() {
    if !has_sandbox() {
        return;
    }
    let mut stage = Stage::new();
    write(&stage.fake.home.join(".claude/settings.json"), SECRET);
    stage.runner.env.push(("GH_TOKEN".into(), SECRET.into()));
    let end = stage
        .test(
            "env; ls -AR ~; echo one >made; echo 'test a::b ... ok'
             echo 'test c ... ok' >&2; echo 'test d ... FAILED'; exit 3",
            LONG,
        )
        .await;
    assert_eq!((end.how, end.code), (TestStop::Ended, Some(3)));
    assert_eq!(end.passed, ["a::b", "c"]);
    for hidden in [SECRET, "agent-homes", "CLAUDE_CONFIG_DIR", "credentials"] {
        assert!(!end.output.contains(hidden), "{hidden}: {}", end.output);
    }
    assert!(stage.fake.folder.join("made").exists());
}

#[tokio::test]
async fn a_command_can_have_several_lines_and_a_comment() {
    if !has_sandbox() {
        return;
    }
    let end = Stage::new()
        .test("cd .. && cd -\necho here # and more", LONG)
        .await;
    assert_eq!(end.code, Some(0));
    assert!(end.output.ends_with("here\n"), "{}", end.output);
}

#[tokio::test]
async fn long_tests_are_stopped_with_all_they_started() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::new();
    let begun = Instant::now();
    let script = "(setsid sleep 1000 &); echo begun; exec sleep 1000";
    let end = stage.test(script, Duration::from_secs(1)).await;
    assert_eq!((end.how, end.code), (TestStop::TimeUp, None));
    assert_eq!(end.output, "begun\n");
    assert!(begun.elapsed() < Duration::from_secs(9));
    assert_eq!(stage.running(), 0);

    let stop = CancellationToken::new();
    stop.cancel();
    let place = stage.place();
    let end = stage.runner.run_test(&place, script, LONG, stop).await;
    assert_eq!(end.map(|end| end.how), Ok(TestStop::Stopped));
}

#[tokio::test]
async fn only_the_end_of_much_output_is_kept() {
    if !has_sandbox() {
        return;
    }
    let script = "echo 'test early ... ok'; head -c 5000000 /dev/zero | tr '\\0' x; echo
         yes line | head -n 100000; printf '\\033[31mlast\\033[0m\\n'";
    let end = Stage::new().test(script, LONG).await;
    assert!(end.output.starts_with('['), "{}", &end.output[..80]);
    assert!(end.output.contains("bytes left out") && end.output.ends_with("line\nlast\n"));
    assert!(end.output.len() < 70_000);
    assert_eq!(end.passed, ["early"]);
}

/// A database for tests can listen on this computer, but only over TCP: with
/// local sockets, a program could reach those of the user.
#[tokio::test]
async fn tests_can_talk_to_a_server_of_their_own() {
    if !has_sandbox() || !std::path::Path::new("/usr/bin/python3").exists() {
        return;
    }
    let script = r#"python3 - <<'END'
import socket
server = socket.create_server(("127.0.0.1", 0))
client = socket.create_connection(server.getsockname())
server.accept()[0].sendall(b"hello over tcp")
print(client.recv(99).decode())
try:
    socket.socket(socket.AF_UNIX)
    print("local")
except OSError:
    print("refused")
END"#;
    let end = Stage::new().test(script, LONG).await;
    assert_eq!(end.output, "hello over tcp\nrefused\n");
}

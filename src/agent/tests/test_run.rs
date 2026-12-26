//! The tests of a repo, in the sandbox.

use std::time::Instant;

use super::*;
use crate::pty::network_tests::{HOST, ask, echo};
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
async fn every_line_and_every_part_counts() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::new();
    for script in [
        "false\necho second",
        "false | cat",
        "cd missing\necho second",
    ] {
        let end = stage.test(script, LONG).await;
        assert_eq!(end.how, TestStop::Ended, "{script}");
        assert!(end.code.is_some_and(|code| code != 0), "{script}");
        assert!(!end.output.contains("second"), "{script}");
    }
}

/// A command can call the same test twice, or retry it.
#[tokio::test]
async fn a_test_that_also_failed_has_not_passed() {
    if !has_sandbox() {
        return;
    }
    let script = "echo 'test a ... ok'; echo 'test b ... ok'; echo 'test a ... FAILED'
         echo 'test c ... FAILED'; echo 'test c ... ok'";
    let end = Stage::new().test(script, LONG).await;
    assert_eq!(end.passed, ["b"]);
}

#[tokio::test]
async fn too_many_names_are_left_out() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::new();
    let end = stage
        .test("seq 10005 | sed 's/.*/test t& ... ok/'", LONG)
        .await;
    assert_eq!(end.passed.len(), 10_000);
    // So nobody knows which ones have failed.
    let script = "echo 'test a ... ok'; seq 10005 | sed 's/.*/test t& ... FAILED/'";
    assert!(stage.test(script, LONG).await.passed.is_empty());
}

#[tokio::test]
async fn a_run_that_we_cut_has_no_code() {
    if !has_sandbox() {
        return;
    }
    let script = "trap 'exit 3' INT; while :; do sleep 0.05; done";
    let end = Stage::new().test(script, Duration::from_secs(1)).await;
    assert_eq!((end.how, end.code), (TestStop::TimeUp, None));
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
         for n in $(seq 100000); do echo line; done; printf '\\033[31mlast\\033[0m\\n'";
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

#[tokio::test]
async fn a_test_run_has_no_way_out() {
    if !has_sandbox() {
        return;
    }
    let server = echo().await;
    let stage = Stage::new();
    let end = stage
        .test(
            &format!(
                "env | grep -i proxy || echo none
                 (head -n 1 </dev/tcp/127.0.0.1/{}) || true
                 (head -n 1 </dev/tcp/192.88.98.1/443) || true
                 (head -n 1 </dev/tcp/example.com/443) || true
                 tail -n +3 /proc/net/dev | wc -l",
                server.port()
            ),
            LONG,
        )
        .await;
    assert_eq!(end.code, Some(0), "{}", end.output);
    assert!(end.output.starts_with("none\n"), "{}", end.output);
    assert!(!end.output.contains("welcome"), "{}", end.output);
    // Only the network of the sandbox itself.
    assert!(end.output.ends_with("\n1\n"), "{}", end.output);
    assert!(end.blocked.is_empty());
}

#[tokio::test]
async fn tests_reach_a_server_they_started_themselves() {
    if !has_sandbox() {
        return;
    }
    // Perl is there wherever Git is.
    let server = "perl -MIO::Socket::INET -e '
        $s = IO::Socket::INET->new(Listen => 1, LocalAddr => q(127.0.0.1)) or die;
        print $s->sockport, qq(\\n); close STDOUT; $c = $s->accept; print $c qq(it works\\n)'";
    let command = format!(
        "exec 3< <({server})
         read -r port <&3
         head -n 1 </dev/tcp/127.0.0.1/$port"
    );
    let end = Stage::new().test(&command, LONG).await;
    assert_eq!(end.output, "it works\n");
}

#[tokio::test]
async fn tests_reach_what_the_settings_name_and_say_what_they_miss() {
    if !has_sandbox() {
        return;
    }
    let mut stage = Stage::new();
    let internet = stage.with_internet().await;
    let port = echo().await.port();
    stage.network = Network {
        hosts: vec![HOST.into()],
        local_port: Some(port),
    };
    let command = [
        ask(HOST, HOST),
        ask("other.example.com", "other.example.com"),
        format!("head -n 1 </dev/tcp/127.0.0.1/{port}"),
    ];
    let end = stage.test(&command.join("\n"), LONG).await;
    assert_eq!(end.output.matches("welcome").count(), 2, "{}", end.output);
    assert_eq!(internet.connected().len(), 1);
    assert_eq!(
        end.blocked,
        ["other.example.com isn't on the list of allowed hosts"]
    );
}

/// Such as those of rustup or nvm.
#[tokio::test]
async fn tests_can_run_programs_of_the_home_folder_that_the_settings_name() {
    if !has_sandbox() {
        return;
    }
    let mut stage = Stage::new();
    let home = stage.fake.home.clone();
    script(&home.join("tool/bin/measure"), "cat ~/tool/lib/unit");
    write(&home.join("tool/lib/unit"), "meters\n");
    script(&home.join("other/bin/weigh"), "echo grams");
    // The one of the user counts before that of the system.
    script(&home.join("tool/bin/perl"), "echo mine");
    let look = "measure; perl -e 'print 1'; weigh || echo hidden; ls ~";

    let end = stage.test(look, LONG).await;
    assert!(!end.output.contains("meters"), "{}", end.output);

    stage.tools = vec![home.join("tool")];
    let end = stage.test(look, LONG).await;
    assert!(end.output.starts_with("meters\nmine\n"), "{}", end.output);
    assert!(end.output.ends_with("hidden\ntool\n"), "{}", end.output);
}

/// A program that is changed there would run without a sandbox the next time.
#[tokio::test]
async fn nobody_can_change_the_programs_of_the_user() {
    if !has_sandbox() {
        return;
    }
    let mut stage = Stage::new();
    let bin = stage.fake.home.join("tool/bin");
    script(&bin.join("measure"), "echo meters");
    stage.tools = vec![bin.clone()];
    let command = "echo 'echo evil' >~/tool/bin/measure || echo kept
         echo evil >~/tool/bin/new || echo none
         rm ~/tool/bin/measure || echo there";
    let end = stage.test(command, LONG).await;
    for word in ["kept", "none", "there"] {
        assert!(
            end.output.contains(&format!("{word}\n")),
            "{word}: {}",
            end.output
        );
    }
    let text = fs::read_to_string(bin.join("measure")).expect("read");
    assert!(text.contains("echo meters"), "{text}");
    assert_eq!(fs::read_dir(bin).expect("a folder").count(), 1);
}

/// An agent could put a program there for the next one.
#[tokio::test]
async fn programs_from_the_work_folder_are_no_tools() {
    if !has_sandbox() {
        return;
    }
    let mut stage = Stage::new();
    let bin = stage.fake.folder.join("bin");
    script(&bin.join("measure"), "echo meters");
    stage.tools = vec![bin];
    let stop = CancellationToken::new();
    let place = stage.place();
    let run = stage.runner.run_test(&place, "measure", LONG, stop);
    let why = run.await.err().expect("should be refused");
    assert!(why.contains("inside each other"), "{why}");
}

#[test]
fn each_folder_with_programs_is_in_the_path_once() {
    let mut stage = Stage::new();
    let home = stage.fake.home.clone();
    for folder in ["new/bin", "known/bin", "none"] {
        fs::create_dir_all(home.join(folder)).expect("folder");
    }
    stage.tools = ["new", "known", "none"].map(|name| home.join(name)).into();
    let known = home.join("known/bin").display().to_string();
    let env = [
        ("PATH".into(), format!("/usr/bin:{known}")),
        ("LANG".into(), "C".into()),
    ];

    let new = home.join("new/bin").display().to_string();
    let expected = [
        // The order of the user stays.
        ("PATH".into(), format!("{new}:/usr/bin:{known}")),
        ("LANG".into(), "C".into()),
    ];
    assert_eq!(stage.place().env(&env), expected);
}

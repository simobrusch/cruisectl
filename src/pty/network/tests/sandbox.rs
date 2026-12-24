//! What reaches the outside from a real sandbox.

use std::net::Ipv4Addr;

use super::*;
use crate::pty::tests::fake::{Fake, finish, has_sandbox, wait_until, write};
use crate::pty::{Ended, Launch, Limits, Piped, start, start_piped_with};

/// Runs in the sandbox before the agent, in the place of the real program.
#[test]
#[ignore = "only for the sandbox"]
fn plays_the_helper() {
    let ports = std::env::args().filter_map(|word| word.parse().ok());
    let ports: Vec<u16> = ports.collect();
    if !ports.is_empty() {
        open_network(&ports).expect("should open");
    }
}

/// Asks the proxy for this host in bash, and shows what comes back.
pub(crate) fn ask(host: &str, named: &str) -> String {
    let bytes = hello(named).into_iter();
    let bytes: String = bytes.map(|byte| format!("\\x{byte:02x}")).collect();
    format!(
        "exec 9<>/dev/tcp/127.0.0.1/${{HTTPS_PROXY##*:}}
         printf 'CONNECT {host}:443 HTTP/1.1\\r\\n\\r\\n{bytes}' >&9
         head -n 3 <&9 | tr -d '\\r'; exec 9<&-"
    )
}

fn in_bash(fake: &Fake, script: &str, limits: Limits) -> Launch {
    let mut launch = fake.launch(script, limits);
    launch.program = "/bin/bash".into();
    launch
}

fn piped(launch: Launch, input: &str, outside: Arc<dyn Outside>) -> Piped {
    let bwrap = crate::pty::sandbox::find();
    let started = start_piped_with(launch, input.into(), bwrap.as_deref(), outside);
    started.expect("should start")
}

async fn said(piped: &Piped) -> String {
    let mut all = Vec::new();
    while let Some(piece) = piped.read().await {
        all.extend(piece);
    }
    let ended = piped.wait().await;
    let all = String::from_utf8_lossy(&all).into_owned();
    format!("{all}{}{ended:?}", piped.errors().await)
}

#[tokio::test]
async fn an_agent_reaches_a_listed_host() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let outside = MadeUp::new(&[&[PUBLIC]], echo().await);
    let launch = in_bash(&fake, &ask(HOST, HOST), fake.agent_with(&[HOST], None));
    let running = piped(launch, "", Arc::clone(&outside) as _);
    let text = said(&running).await;
    assert!(text.contains("welcome"), "{text}");
    assert_eq!(outside.connected(), [format!("{PUBLIC}:443")]);
    assert!(running.blocked().is_empty());
}

#[tokio::test]
async fn a_host_that_is_not_listed_is_refused_and_named() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let outside = MadeUp::new(&[&[PUBLIC]], echo().await);
    let script = ask("evil.example", "evil.example");
    let launch = in_bash(&fake, &script, fake.agent_with(&[HOST], None));
    let running = piped(launch, "", Arc::clone(&outside) as _);
    let text = said(&running).await;
    assert!(
        text.contains("403 evil.example isn't on the list"),
        "{text}"
    );
    assert_eq!(
        running.blocked(),
        ["evil.example isn't on the list of allowed hosts"]
    );
    assert!(outside.connected().is_empty());
}

#[tokio::test]
async fn a_local_port_is_out_of_reach() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let port = echo().await.port();
    let outside = MadeUp::new(&[&["127.0.0.1"]], echo().await);
    let mut script = String::new();
    for host in ["127.0.0.1", "localhost", "0.0.0.0", "169.254.169.254"] {
        let try_it = format!("(head -n 1 </dev/tcp/{host}/{port}) 2>&1 | grep -v denied; ");
        script.push_str(&try_it);
    }
    script.push_str(&ask("127.0.0.1", "127.0.0.1"));
    script.push_str("\n(head -n 1 </dev/udp/192.88.98.1/53) 2>&1; tail -n +3 /proc/net/dev");
    for limits in [fake.agent(), fake.agent_with(&[HOST], None)] {
        let launch = in_bash(&fake, &script, limits);
        let running = piped(launch, "", Arc::clone(&outside) as _);
        let text = said(&running).await;
        assert!(!text.contains("welcome"), "{text}");
        assert!(text.contains("Connection refused"), "{text}");
        assert!(text.contains("Network is unreachable"), "{text}");
        // Only the network of the sandbox itself.
        assert_eq!(text.matches("lo:").count(), 1, "{text}");
    }
    assert!(outside.connected().is_empty());
}

#[tokio::test]
async fn only_the_named_port_of_this_computer_is_reached() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let (named, other) = (echo().await.port(), echo().await.port());
    let script = format!(
        "head -n 1 </dev/tcp/127.0.0.1/{named}; head -n 1 </dev/tcp/127.0.0.1/{other}; \
         env | grep -i proxy"
    );
    let launch = in_bash(&fake, &script, fake.agent_with(&[], Some(named)));
    let running = piped(launch, "", Arc::new(Internet));
    let text = said(&running).await;
    assert_eq!(text.matches("welcome").count(), 1, "{text}");
    // It could only use the proxy for hosts, and there are none.
    assert!(!text.to_lowercase().contains("proxy"), "{text}");
    assert!(running.blocked().is_empty());

    let closed = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
    let port = closed.local_addr().expect("an address").port();
    drop(closed);
    let script = format!("head -n 1 </dev/tcp/127.0.0.1/{port}; echo over");
    let launch = in_bash(&fake, &script, fake.agent_with(&[], Some(port)));
    let running = piped(launch, "", Arc::new(Internet));
    let text = said(&running).await;
    assert!(text.contains("over"), "{text}");
    let expected = format!("port {port} of this computer could not be reached");
    assert_eq!(running.blocked(), [expected]);
}

/// Also if a program tries to go on alone.
#[tokio::test]
async fn the_proxy_ends_with_its_step() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let server = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let outside = MadeUp::new(&[&[PUBLIC]], server.local_addr().expect("an address"));
    let script = format!("setsid sleep 1000 & {}", ask(HOST, HOST));
    let launch = in_bash(&fake, &script, fake.agent_with(&[HOST], None));
    let running = piped(launch, "", outside);
    let (mut stream, _) = server.accept().await.expect("it connects");
    assert!(is_a_proxy_there());
    let _ = running.stop().await;
    read_all(&mut stream).await;
    wait_until(|| !is_a_proxy_there()).await;

    // One that ends by itself.
    let launch = in_bash(&fake, "true", fake.agent_with(&[HOST], None));
    let running = piped(launch, "", Arc::new(Internet));
    assert_eq!(running.wait().await, Ended::Code(0));
    wait_until(|| !is_a_proxy_there()).await;
}

/// The input takes another way if there is a socket in its place.
#[tokio::test]
async fn an_agent_with_a_way_out_keeps_its_input_and_nothing_else() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let marker = fake.temp.join("settings of bash");
    let touch = format!("touch '{}'\n", marker.display());
    write(&fake.home.join(".bashrc"), &touch);
    let input = "a line\n".repeat(50_000);
    let script = "wc -l; ls /proc/self/fd | wc -l; ls -l /proc/self/fd";
    let limits = || fake.agent_with(&[HOST], Some(5432));
    let launch = in_bash(&fake, script, limits());
    let text = said(&piped(launch, &input, Arc::new(Internet))).await;
    // Its input, its two outputs, and the folder itself.
    assert!(text.starts_with("50000\n4\n"), "{text}");
    assert!(!text.contains("socket"), "{text}");

    let launch = in_bash(
        &fake,
        "[ -t 0 ] && [ -t 2 ] && ls /proc/self/fd | wc -l",
        limits(),
    );
    let running = start(launch).expect("should start");
    let (text, _) = finish(&running).await;
    assert!(text == "4\r\n", "{text}");
    assert!(!marker.exists(), "bash took it for a login");
}

/// A program that doesn't read its input is no reason to wait for it.
#[tokio::test]
async fn an_agent_that_does_not_read_can_end() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let launch = in_bash(&fake, "exec <&-; echo over", fake.agent_with(&[HOST], None));
    let input = "x".repeat(1024 * 1024);
    let running = piped(launch, &input, Arc::new(Internet));
    let text = tokio::time::timeout(LONG, said(&running)).await;
    assert!(text.expect("should end").contains("over"));
}

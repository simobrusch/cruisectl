//! Programs in terminals over a connection. They are real, so the clock is too.

use super::*;
use crate::domain::StoryKey;
use crate::engine::sessions::running::NewSession;
use crate::protocol::Input;
use crate::pty::{self, Launch, Limits};
use crate::terminal::{Key, KeyName, Row, Size, View};

const SIZE: Size = Size {
    columns: 80,
    rows: 24,
};
/// The one of `PAY-151` in the demo.
const CLAUDE: Uuid = Uuid::from_u128(151);
const PATIENCE: Duration = Duration::from_secs(60);

/// A client that shows one session.
struct Looker {
    pipe: DuplexStream,
    shown: View,
    views: usize,
}

impl Looker {
    async fn connect(setup: &Setup, session: Uuid, size: usize) -> Self {
        let (mut pipe, _served) = setup.open(size);
        send(&mut pipe, ToEngine::Hello { protocol: PROTOCOL }).await;
        let welcome = read(&mut pipe).await;
        assert!(matches!(welcome, Some(ToUi::Welcome { .. })));
        send(
            &mut pipe,
            ToEngine::Open {
                session,
                size: SIZE,
            },
        )
        .await;
        Self {
            pipe,
            shown: View::default(),
            views: 0,
        }
    }

    async fn next(&mut self) -> Option<ToUi> {
        let message = timeout(PATIENCE, read(&mut self.pipe)).await;
        let message = message.unwrap_or_else(|_| panic!("no more views after\n{}", self.text()));
        if let Some(ToUi::View { whole, changes, .. }) = &message {
            if *whole {
                self.shown = View::default();
            }
            (**changes).clone().apply(&mut self.shown);
            self.views += 1;
        }
        message
    }

    async fn next_view(&mut self) {
        let before = self.views;
        while self.views == before {
            self.next().await.expect("should go on");
        }
    }

    fn text(&self) -> String {
        let rows = self.shown.rows.iter().map(Row::text);
        rows.collect::<Vec<_>>().join("\n")
    }

    async fn until(&mut self, text: &str) {
        while !self.text().contains(text) {
            self.next().await.expect("should go on");
        }
    }

    async fn enter(&mut self, session: Uuid, line: &str) {
        let keys = line.chars().map(KeyName::Character).chain([KeyName::Enter]);
        for name in keys {
            let input = Input::Key(Key::new(name));
            send(&mut self.pipe, ToEngine::Input { session, input }).await;
        }
    }
}

async fn start(setup: &Setup, script: &str) -> Uuid {
    let program = Program::Agent {
        agent: "claude".into(),
        story: StoryKey("PAY-155".into()),
        repo: "shop/pay".into(),
    };
    let launch = Launch {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), script.into()],
        folder: setup.folder.path().canonicalize().expect("a path"),
        env: vec![("PATH".into(), "/usr/bin:/bin".into())],
        size: pty::Size {
            rows: 24,
            columns: 80,
        },
        limits: Limits::CleanUpOnly {
            in_work_folder: false,
        },
    };
    let new = NewSession::new(program, launch, SIZE);
    let started = setup.server.engine.start_session(new).await;
    started.expect("should start")
}

#[tokio::test]
async fn an_agent_of_the_demo_can_be_typed_in_and_ends_with_the_engine() {
    let setup = Setup::synced().await;
    setup.server.engine.start_demo(setup.folder.path()).await;
    let mut looker = Looker::connect(&setup, CLAUDE, 1 << 20).await;
    looker.until("cargo test limit").await;

    looker.enter(CLAUDE, "go on").await;
    looker.until("You said: go on").await;
    send(&mut looker.pipe, ToEngine::Shutdown).await;
    let mut server = std::pin::pin!(setup.server.close());

    let mut last = Vec::new();
    let reading = async {
        while let Some(message) = looker.next().await {
            last.push(message);
        }
    };
    tokio::join!(&mut server, reading);
    let mut snapshots = last.iter().filter_map(|message| match message {
        ToUi::Snapshot(snapshot) => Some(snapshot),
        _ => None,
    });
    let snapshot = snapshots.next_back().expect("a last snapshot");
    assert!(snapshot.running_sessions().is_empty(), "all have ended");
    let ended = ToUi::SessionEnded { session: CLAUDE };
    let end = last.iter().position(|message| *message == ended);
    assert!(end.is_some(), "{last:?}");
    assert_eq!(last.last(), Some(&ToUi::Bye));
}

#[tokio::test]
async fn a_shell_goes_on_without_its_ui_and_shows_the_next_one_everything() {
    let setup = Setup::synced().await;
    let (mut first, served) = setup.connect(1 << 20).await;
    let folder = setup.folder.path().into();
    let ask = ToEngine::StartShell {
        ask: 7,
        folder,
        size: SIZE,
    };
    send(&mut first, ask).await;
    let id = loop {
        if let Some(ToUi::Started { ask, session }) = read(&mut first).await {
            assert_eq!(ask, 7);
            break session.expect("should start");
        }
    };
    drop(first);
    served.await.expect("no panic").expect("a clean end");
    let mut second = Looker::connect(&setup, id, 1 << 20).await;
    second.enter(id, "echo $((41 + 1)) is it").await;
    second.until("42 is it").await;
    drop(second);

    let mut third = Looker::connect(&setup, id, 1 << 20).await;
    third.next_view().await;

    assert!(third.text().contains("42 is it"), "{}", third.text());
    send(&mut third.pipe, ToEngine::StopSession { session: id }).await;
    let ended = ToUi::SessionEnded { session: id };
    while third.next().await.expect("should go on") != ended {}
}

/// Its size counted last.
#[tokio::test]
async fn a_client_that_is_gone_no_longer_decides_about_the_size() {
    let setup = Setup::synced().await;
    let session = start(&setup, "stty -echo; echo ready; cat").await;
    let mut stays = Looker::connect(&setup, session, 1 << 20).await;
    stays.until("ready").await;
    let mut leaves = Looker::connect(&setup, session, 1 << 20).await;
    let size = Size {
        columns: 100,
        ..SIZE
    };
    send(&mut leaves.pipe, ToEngine::Resize { session, size }).await;
    leaves.enter(session, "mine").await;
    while stays.shown.size != size {
        stays.next().await.expect("should go on");
    }

    drop(leaves);

    while stays.shown.size != SIZE {
        stays.next().await.expect("should go on");
    }
}

#[tokio::test]
async fn an_unknown_session_gets_an_answer_and_the_connection_stays() {
    let setup = Setup::synced().await;
    let (mut client, _served) = setup.connect(1 << 20).await;
    let session = Uuid::nil();
    let messages = [
        ToEngine::Open {
            session,
            size: SIZE,
        },
        ToEngine::Close { session },
        ToEngine::Resize {
            session,
            size: SIZE,
        },
        ToEngine::StopSession { session },
        ToEngine::ResetTerminal { session },
        ToEngine::History {
            session,
            before: 0,
            count: 1,
        },
        ToEngine::Input {
            session,
            input: Input::Focus(true),
        },
        ToEngine::StartShell {
            ask: 7,
            folder: "/no/such/folder".into(),
            size: SIZE,
        },
    ];

    let mut answers = 0;
    for message in messages {
        send(&mut client, message.clone()).await;
        loop {
            match read(&mut client).await.expect("it stays") {
                ToUi::Refused {
                    session: about,
                    why,
                } => {
                    assert_eq!(about, session);
                    assert!(!why.is_empty());
                    break;
                }
                ToUi::Started { ask, session } => {
                    let why = session.expect_err("no folder");
                    assert!(why.contains("/no/such/folder"), "{why}");
                    assert_eq!(ask, 7);
                    break;
                }
                _ => {}
            }
        }
        answers += 1;
    }
    assert_eq!(answers, 8);
}

#[tokio::test]
async fn a_client_that_stops_for_3_seconds_goes_on_with_the_newest_view() {
    let setup = Setup::synced().await;
    let script = "i=0; while :; do i=$((i+1)); echo \"line $i of many\"; done";
    let session = start(&setup, script).await;
    let quiet = start(&setup, "stty -icanon -echo; echo ready; cat").await;
    let mut slow = Looker::connect(&setup, session, 16 * 1024).await;
    let mut other = Looker::connect(&setup, quiet, 1 << 20).await;
    slow.until("of many").await;
    other.until("ready").await;

    let pause = Instant::now();
    let mut number = 0;
    while pause.elapsed() < Duration::from_secs(3) {
        sleep(Duration::from_millis(100)).await;
        number += 1;
        let line = format!("line {number}!");
        other.enter(quiet, &line).await;
        other.until(&line).await;
    }

    // What was on its way when it stopped, and then the newest.
    let number = |looker: &Looker| {
        let text = looker.text();
        let last = text.lines().rfind(|line| line.ends_with("of many"));
        let number = last.and_then(|line| line.split(' ').nth(1));
        number.and_then(|x| x.parse::<u64>().ok()).unwrap_or(0)
    };
    let mut late = Looker::connect(&setup, session, 1 << 20).await;
    late.until("of many").await;
    let before = slow.views;
    while number(&slow) < number(&late) {
        slow.next().await;
    }
    let views = slow.views - before;
    // Each view has more than 1 KiB, and 16 KiB were on their way.
    assert!(views <= 20, "{views} views until the newest");
}

#[tokio::test]
async fn outcomes_and_snapshots_come_before_views() {
    let setup = Setup::synced().await;
    setup.jira.moves.add_permits(1);
    let script = "i=0; while :; do i=$((i+1)); echo \"line $i of many\"; done";
    let session = start(&setup, script).await;
    // Too small for a view, so the engine waits with one until it is read.
    let mut looker = Looker::connect(&setup, session, 256).await;
    looker.until("of many").await;

    send(&mut looker.pipe, act(1, move_to("In Progress"))).await;
    // By then, another view waits as well.
    sleep(Duration::from_millis(500)).await;
    let mut views = 0;
    loop {
        match looker.next().await.expect("should go on") {
            ToUi::View { .. } => views += 1,
            ToUi::Outcome { .. } => break,
            _ => {}
        }
    }

    assert!(views <= 1, "{views} views came first");
}

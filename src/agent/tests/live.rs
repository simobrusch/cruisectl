//! An agent in a terminal: what it gets, and what becomes of its login.

use super::*;
use crate::agent::live::{Brief, LiveAgents, LiveJob, NotOpened, Opened};
use crate::ai::{Choice, Program};
use crate::domain::samples::details;
use crate::domain::work::Conversation;
use crate::pty::tests::fake::{finish, wait_until};
use crate::pty::{self, Launch, Limits, Running};

fn live_job() -> LiveJob {
    let choice = Choice {
        program: Program::Claude,
        model: Some("opus".into()),
        allowed: vec![Program::Claude],
        services: Vec::new(),
        variables: Vec::new(),
    };
    LiveJob {
        choice,
        conversation: Conversation {
            id: CONVERSATION,
            is_started: false,
        },
        brief: Some(Brief::new("Build it.", &details())),
    }
}

impl Stage {
    async fn open(&self) -> Result<Opened, NotOpened> {
        self.runner.open(&self.place(), live_job()).await
    }

    /// How many works have a home of their own.
    fn works(&self) -> usize {
        let works = self.data.join("agent-homes/claude/works");
        works.read_dir().map_or(0, Iterator::count)
    }

    fn task(&self) -> PathBuf {
        self.fake.temp.join("cruisectl-task.md")
    }
}

async fn start(launch: Launch) -> Running {
    let started = tokio::task::spawn_blocking(move || pty::start(launch)).await;
    started.expect("no panic").expect("should start")
}

#[tokio::test]
async fn an_agent_in_a_terminal_gets_its_task_its_login_and_no_secret() {
    if !has_sandbox() {
        return;
    }
    let mut stage = Stage::new();
    stage.network.hosts = vec!["packages.example".into()];
    stage.play_only(
        "env >\"$TMPDIR/env\"; echo \"$*\" >\"$TMPDIR/options\"; pwd >\"$TMPDIR/pwd\"
         cat \"$TMPDIR/cruisectl-task.md\" >\"$TMPDIR/read\"
         cat \"$CLAUDE_CONFIG_DIR/.credentials.json\" >\"$TMPDIR/login\"
         test -t 0 && echo made >made",
    );
    let token = ("GH_TOKEN".to_string(), "made-up-secret".to_string());
    stage.runner.env.push(token);

    let Opened { launch, login } = stage.open().await.expect("opens");
    let Limits::Agent { network, .. } = &launch.limits else {
        panic!("it has to be in the sandbox");
    };
    assert_eq!(
        network.hosts,
        [
            "api.anthropic.com",
            "platform.claude.com",
            "packages.example"
        ]
    );
    let (said, ended) = finish(&start(launch).await).await;

    assert!(matches!(ended, pty::Ended::Code(0)), "{said}");
    let folder = stage.fake.folder.clone();
    assert!(folder.join("made").exists(), "it has no terminal: {said}");
    assert_eq!(stage.note("pwd").trim(), folder.to_str().expect("text"));
    assert!(
        stage
            .note("read")
            .starts_with("# Instructions\n\nBuild it.\n")
    );
    assert_eq!(stage.note("login"), a_login("the first login"));
    assert!(!stage.note("env").contains("made-up-secret"));
    let options = stage.note("options");
    for part in ["--session-id", "--model=opus", "cruisectl-task.md"] {
        assert!(options.contains(part), "{options}");
    }
    // Everybody on this computer can read those.
    assert!(!options.contains("Pay by card"), "{options}");

    assert_eq!(stage.copies(), 1);
    assert_eq!(login.finish().await, None);
    assert_eq!(stage.copies(), 0);
}

/// The service may not take the old one any more, so the next agent needs the new one.
#[tokio::test]
async fn a_login_that_a_live_agent_renews_is_kept_while_it_still_runs() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::new();
    stage.people.belongs("the second login", "sam");
    stage.play_only(&format!(
        "{}\nwhile test ! -e \"$TMPDIR/go\"; do sleep 0.05; done",
        renew(&a_login("the second login"))
    ));
    let Opened { launch, mut login } = stage.open().await.expect("opens");
    let running = start(launch).await;
    let over = CancellationToken::new();
    let is_kept = async {
        wait_until(|| stage.counts().contains(&a_token("the second login"))).await;
        write(&stage.fake.temp.join("go"), "");
        let _ = finish(&running).await;
        over.cancel();
    };

    let (why, ()) = tokio::join!(login.watch(&over), is_kept);

    assert_eq!(why, None);
    let about = login.finish().await.expect("something to say");
    assert!(about.contains("log in for agents again"), "{about}");
    assert_eq!(stage.copies(), 0);
}

#[tokio::test]
async fn the_login_of_somebody_else_ends_the_watch_with_the_reason() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::new();
    stage.people.belongs("a foreign login", "kim");
    stage.play_only(&renew(&a_login("a foreign login")));
    let Opened { launch, mut login } = stage.open().await.expect("opens");
    let _ = finish(&start(launch).await).await;

    let why = login.watch(&CancellationToken::new()).await;

    let why = why.expect("a reason");
    assert!(why.contains("another account"), "{why}");
    let about = login.finish().await.expect("something to say");
    assert!(about.contains("The old one was kept"), "{about}");
    assert!(stage.counts().contains(&a_token("the first login")));
}

#[tokio::test]
async fn without_a_login_the_user_hears_what_to_run() {
    let stage = Stage::new();
    fs::remove_file(stage.login()).expect("remove");

    let refused = stage.open().await.err().expect("a refusal");

    let NotOpened::NeedsLogin { why, command } = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(why, "There is no login for agents yet.");
    assert!(command.starts_with("cd '"), "{command}");
    assert!(command.ends_with("claude auth login"), "{command}");
    assert!(!stage.task().exists());
    assert_eq!(stage.works(), 0, "nothing was said in it");
}

/// An agent before it could have put something there.
#[tokio::test]
async fn a_task_that_can_not_be_saved_leaves_no_login_behind() {
    let stage = Stage::new();
    write(&stage.task(), "from somebody else");

    let why = stage.open().await.err().expect("a refusal");

    let expected = "The task for the agent can't be saved: entity already exists.";
    assert_eq!(why, NotOpened::Failed(expected.into()));
    assert_eq!((stage.copies(), stage.works()), (0, 0));
    let text = fs::read_to_string(stage.task()).expect("a file");
    assert_eq!(text, "from somebody else");
}

#[tokio::test]
async fn a_company_that_can_allow_more_stops_the_start() {
    let stage = Stage::new();
    let hooks = r#"{"hooks": {"SessionStart": []}}"#;
    let file = stage.of_company(Program::Claude, "managed-settings.json", hooks);

    let why = stage.open().await.err().expect("a refusal");

    let name = format!("\"hooks\" in {}", file.display());
    assert!(
        matches!(&why, NotOpened::Failed(why) if why.contains(&name)),
        "{why:?}"
    );
    assert!(!stage.data.join("agent-homes/claude/steps").exists());
    assert_eq!(stage.works(), 0);
}

/// Nobody has made sure of what it needs yet.
#[tokio::test]
async fn a_program_without_a_home_for_a_terminal_does_not_start() {
    let stage = Stage::new();
    let mut job = live_job();
    job.choice.program = Program::Copilot;
    job.choice.allowed = vec![Program::Copilot];
    let opened = stage.runner.open(&stage.place(), job).await;
    let why = opened.err().expect("a refusal");
    assert!(
        matches!(&why, NotOpened::Failed(why) if why.contains("can't work in a terminal")),
        "{why:?}"
    );
}

#[tokio::test]
async fn an_agent_that_never_ran_leaves_no_home_but_one_that_did_keeps_its_own() {
    let stage = Stage::new();
    let opened = stage.open().await.expect("opens");
    assert_eq!(stage.works(), 1);
    opened.login.finish().await;
    assert_eq!(stage.works(), 0);

    fs::remove_file(stage.task()).expect("a file");
    let opened = stage.open().await.expect("opens");
    let own = stage.data.join("agent-homes/claude/works");
    let own = own.join(CONVERSATION.to_string());
    let said = own.join(CONVERSATION.to_string()).join("history.jsonl");
    write(&said, "{}");
    opened.login.finish().await;
    assert_eq!(fs::read_to_string(said).expect("it stays"), "{}");
}

/// What became of the login of a step that a crash cut off is said to whoever is there.
#[tokio::test]
async fn the_end_of_a_live_agent_also_tells_about_the_logins_of_others() {
    let stage = Stage::new();
    let opened = stage.open().await.expect("opens");
    let left = crate::agent::about::About::Renewed;
    let text = left.text();
    *stage.runner.about_left.lock().expect("no panic") = Some(left);

    let about = opened.login.finish().await;

    assert_eq!(about.as_deref(), Some(text));
}

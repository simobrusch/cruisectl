//! Steps of a made-up `OpenCode` in the sandbox.

mod live;

use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use serde_json::json;

use super::*;
use crate::agent::disks::Space;
use crate::ai::Program;
use crate::domain::work::LimitKind;
use crate::pty::network_tests::ask;
use crate::pty::start_piped;
use crate::pty::tests::fake::{SECRET, wait_until};

const BUILD: &str = include_str!("../opencode/tests/lines/build.jsonl");
const KEY: &str = "made-up-key-0123456789";
/// What it says about its agents. `RULES` are those of our settings for all of them.
const AGENTS: &str = r#"[{"id":"build","permissions":RULES},{"id":"plan","permissions":RULES}]"#;

/// The same stage with another program on it.
struct Open(Stage);

impl Open {
    fn new() -> Self {
        let mut stage = Self(Stage::new());
        // Not the one of this computer.
        stage.0.runner.company = stage.0.fake.root.join("company");
        write(&stage.login(), &logins(KEY));
        stage
    }

    /// Does this, and then says that everything went well.
    fn playing(body: &str) -> Self {
        let stage = Self::new();
        stage.play(body);
        stage
    }

    fn play(&self, body: &str) {
        self.play_only(&format!("{body}\ncat <<'LINES'\n{BUILD}\nLINES"));
    }

    /// Without a login and rights in the conversation, unless the agent has put them
    /// there. It has cost what the lines say, unless the agent says something else.
    fn play_only(&self, body: &str) {
        self.answering("2.6.7", &format!("cat >\"$TMPDIR/task\"\n{body}"));
    }

    fn answering(&self, version: &str, body: &str) {
        let program = format!(
            "#!/bin/sh
             case \"$1\" in
             --version) echo '{version}'; exit;;
             auth) cat \"${{OPENCODE_DB%/*}}/logins\" 2>/dev/null || echo '[]'; exit;;
             api) [ \"$2 $5\" = 'session.get --standalone' ] || exit 2
                 id=${{4#sessionID=}}; more=\"${{OPENCODE_DB%/*}}/session\"
                 [ ! -e \"$more\" ] || . \"$more\"
                 echo \"{{\\\"data\\\": {{\\\"id\\\": \\\"$id\\\", \\\"cost\\\": ${{cost:-0.025}},\"
                 echo \"\\\"tokens\\\": {{\\\"input\\\": 2000}} $rights}}}}\"; exit $code;;
             debug) [ \"$2 $3\" = 'agents --standalone' ] || exit 2
                 {{ env | grep -i proxy; echo bad >asked && echo wrote; }} \
                     >\"$TMPDIR/question\" 2>/dev/null
                 : >>\"$OPENCODE_DB\"
                 rules=$(printf %s \"$OPENCODE_CONFIG_CONTENT\" |
                     sed 's/.*\"permissions\":\\[\\([^]]*\\)\\],\"policies\".*/\\1/')
                 sed \"s|RULES|[$rules]|g;s|MORE|$rules|\" <<'AGENTS'\n{AGENTS}\nAGENTS
                 exit;;
             esac
             {body}\n"
        );
        script(&self.0.fake.root.join("bin/opencode"), &program);
    }

    fn folder(&self) -> PathBuf {
        self.0.data.join("agent-homes/opencode")
    }

    fn login(&self) -> PathBuf {
        self.folder().join("login/.credentials.json")
    }

    fn sign_in(&self) -> PathBuf {
        self.folder().join("sign-in/.credentials.json")
    }

    fn steps(&self) -> usize {
        let steps = self.folder().join("steps");
        steps.read_dir().expect("a folder").count()
    }

    fn holds(&self, text: &str) -> bool {
        let runner = &self.0.runner;
        let found = runner.holds_login(Program::OpenCode, &WORK, &[text], &[]);
        found.expect("can be read")
    }

    async fn run(&self, job: StepJob) -> AgentEnd {
        self.0.run(job).await
    }
}

fn logins(key: &str) -> String {
    let value = json!({"type": "key", "key": key});
    let login = json!({"id": "x", "integrationID": "anthropic", "active": true, "value": value});
    json!([login]).to_string()
}

fn open_job() -> StepJob {
    let mut job = job();
    job.choice.program = Program::OpenCode;
    job.choice.allowed = vec![Program::OpenCode];
    job.choice.model = Some("anthropic/claude-sonnet-5".into());
    job
}

fn going_on() -> StepJob {
    let mut job = open_job();
    job.conversation.is_started = true;
    job
}

/// All that the home shows, as a script.
const LOOK: &str = "cd \"$XDG_CONFIG_HOME\"; ls -A . opencode conversation >\"$TMPDIR/seen\"
     cat conversation/* >>\"$TMPDIR/seen\"";

#[tokio::test]
async fn opencode_does_a_step() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::playing(
        "echo \"$*\" >\"$TMPDIR/options\"; echo done >made; cat \"$XDG_CONFIG_HOME/key\" >\"$TMPDIR/key\"",
    );

    let end = stage.run(open_job()).await;

    assert!(is_done(&end), "{:?}: {}", end.end, end.words);
    assert_eq!(end.words, "The total now has the discount.");
    assert_eq!(end.spent.micro_dollars, Some(25_000));
    assert!(end.spent.is_price_complete);
    assert!(stage.0.note("task").contains("Build this story."));
    assert!(stage.0.note("options").starts_with("run --standalone "));
    assert_eq!(stage.0.note("key"), KEY);
    assert!(stage.0.fake.folder.join("made").exists());
    assert_eq!((stage.steps(), stage.0.running()), (0, 0));
}

#[tokio::test]
async fn its_key_is_nowhere_but_in_one_file() {
    if !has_sandbox() {
        return;
    }
    let mut stage = Open::playing(
        "env >\"$TMPDIR/env\"; echo \"$*\" >>\"$TMPDIR/env\"
         cd \"$XDG_CONFIG_HOME\"; grep -rl made-up-key . >\"$TMPDIR/files\"
         echo bad >key; rm -f key; mv key other; ls >\"$TMPDIR/left\"; cat key >>\"$TMPDIR/left\"",
    );
    let own = [
        "ANTHROPIC_API_KEY",
        "OPENCODE_CONFIG",
        "OPENCODE_SERVER_PASSWORD",
    ];
    let own = own.map(|name| (name.to_string(), SECRET.to_string()));
    stage.0.runner.env.extend(own);

    let end = stage.run(open_job()).await;

    assert!(is_done(&end), "{:?}: {}", end.end, end.words);
    let env = stage.0.note("env");
    assert!(!env.contains(SECRET) && !env.contains(KEY), "{env}");
    assert_eq!(stage.0.note("files"), "./key\n");
    let left = stage.0.note("left");
    assert!(left.contains(KEY) && !left.contains("other"), "{left}");
    assert!(stage.holds(&format!("The key is {KEY}.")) && !stage.holds("The key is made up."));
}

#[tokio::test]
async fn its_settings_can_not_be_changed_while_it_runs() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::playing(
        "cd \"$XDG_CONFIG_HOME\"
         echo bad >opencode/opencode.json; mkdir opencode/plugins; mv opencode away
         rm -rf opencode; mkdir opencode; echo bad >opencode/bad
         ls -A opencode >\"$TMPDIR/settings\"; echo end >>\"$TMPDIR/settings\"
         echo bad >data/bad; mkdir -p state/opencode; echo bad >state/opencode/bad
         echo said >conversation/opencode.db",
    );
    assert!(is_done(&stage.run(open_job()).await));
    assert_eq!(stage.0.note("settings"), "end\n");

    // Nothing but the conversation is there in the next step.
    stage.play("cd \"$XDG_CONFIG_HOME\"; grep -r . . >\"$TMPDIR/seen\"");
    let end = stage.run(going_on()).await;
    assert!(is_done(&end), "{:?}: {}", end.end, end.words);
    let seen = stage.0.note("seen");
    assert!(!seen.contains("bad"), "{seen}");
    assert!(seen.contains("conversation/opencode.db:said"), "{seen}");
}

#[tokio::test]
async fn no_other_conversation_is_visible() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::playing(&format!("{LOOK}; echo first >conversation/opencode.db"));
    assert!(is_done(&stage.run(open_job()).await));

    let mut other = open_job();
    other.conversation.id = Uuid::from_u128(7);
    for (work, job) in [(OTHER, open_job()), (WORK, other)] {
        assert!(is_done(&stage.0.run_for(work, job).await));
        assert!(!stage.0.note("seen").contains("first"));
    }
    assert!(is_done(&stage.run(going_on()).await));
    assert!(stage.0.note("seen").contains("first"));
}

/// `OpenCode` would go on with what is there.
#[tokio::test]
async fn a_conversation_that_has_not_begun_is_empty() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::playing(&format!("{LOOK}; echo first >conversation/opencode.db"));
    assert!(is_done(&stage.run(open_job()).await));

    assert!(is_done(&stage.run(open_job()).await));

    assert!(!stage.0.note("seen").contains("first"));
}

/// `OpenCode` would silently begin a new one, without all that was said.
#[tokio::test]
async fn a_lost_conversation_is_noticed() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::playing("touch \"$TMPDIR/started\"");

    let end = stage.run(going_on()).await;

    assert!(failure(&end).1 && end.is_conversation_lost, "{end:?}");
    assert!(!stage.0.fake.temp.join("started").exists());
    assert_eq!(stage.steps(), 0);
}

#[tokio::test]
async fn a_login_that_an_agent_put_there_is_not_used() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::playing(
        "cd \"$XDG_CONFIG_HOME/conversation\"; echo said >opencode.db; echo '[{\"id\":\"x\"}]' >logins",
    );
    assert!(is_done(&stage.run(open_job()).await));
    stage.play("touch \"$TMPDIR/started\"");

    let end = stage.run(going_on()).await;

    assert!(end.is_conversation_lost, "{end:?}");
    assert!(!stage.0.fake.temp.join("started").exists());

    // It begins anew, without the login.
    let end = stage.run(open_job()).await;
    assert!(is_done(&end), "{:?}: {}", end.end, end.words);
}

#[tokio::test]
async fn an_answer_that_says_nothing_is_no_lost_conversation() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::playing(
        "cd \"$XDG_CONFIG_HOME/conversation\"; echo said >opencode.db; echo oops >logins",
    );
    assert!(is_done(&stage.run(open_job()).await));

    let end = stage.run(going_on()).await;

    assert!(failure(&end).1 && !end.is_conversation_lost, "{end:?}");
}

#[tokio::test]
async fn another_version_does_not_start() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::new();
    for version in ["1.19.6", "3.0.0", "local"] {
        stage.answering(version, "touch \"$TMPDIR/started\"");
        let end = stage.run(open_job()).await;
        assert!(!failure(&end).1);
        assert!(
            end.words.contains("OpenCode 2, from 2.2.6 on"),
            "{}",
            end.words
        );
    }
    assert!(!stage.0.fake.temp.join("started").exists());
}

#[tokio::test]
async fn it_reaches_only_the_service_of_its_model() {
    if !has_sandbox() {
        return;
    }
    let asks = ["api.anthropic.com", "api.openai.com"].map(|host| ask(host, host));
    let mut stage = Open::playing(&format!(
        "bash >\"$TMPDIR/answers\" 2>&1 <<'SCRIPT'\n{}\nSCRIPT",
        asks.join("\n")
    ));
    stage.0.with_internet().await;

    let end = stage.run(open_job()).await;

    assert!(is_done(&end), "{:?}: {}", end.end, end.words);
    assert_eq!(stage.0.note("answers").matches("welcome").count(), 1);
    let missed = "api.openai.com isn't on the list of allowed hosts";
    assert_eq!(end.blocked, [missed]);
}

#[tokio::test]
async fn too_many_turns_end_it_at_once() {
    if !has_sandbox() {
        return;
    }
    let lines = BUILD.lines().take(5).collect::<Vec<_>>().join("\n");
    let stage = Open::new();
    stage.play_only(&format!("cat <<'LINES'\n{lines}\nLINES\nsleep 1000"));
    let mut job = open_job();
    job.limits.turns = 1;

    let end = stage.run(job).await;

    assert_eq!(end.end, StepEnd::Limit(LimitKind::Turns));
    assert!(end.spent.seconds < 100);
    assert_eq!((stage.steps(), stage.0.running()), (0, 0));
}

#[tokio::test]
async fn without_a_key_it_says_how_to_get_one() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::playing("touch \"$TMPDIR/started\"");
    let command = login_command(&stage.0.data, Program::OpenCode);

    let mut job = open_job();
    job.choice.model = Some("openai/gpt-5".into());
    let end = stage.run(job).await;
    assert_eq!(end.end, StepEnd::Login(command.clone()));
    assert!(end.words.contains("no API key for openai"), "{}", end.words);

    // Nobody could find this in a result.
    write(&stage.login(), &logins("short"));
    assert_eq!(
        stage.run(open_job()).await.end,
        StepEnd::Login(command.clone())
    );
    fs::remove_file(stage.login()).expect("remove");
    assert_eq!(stage.run(open_job()).await.end, StepEnd::Login(command));
    assert!(!stage.0.fake.temp.join("started").exists());
    assert_eq!(stage.steps(), 0);
}

/// The user runs it outside of the sandbox.
#[tokio::test]
async fn the_login_command_of_opencode_works() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::playing("true");
    fs::remove_file(stage.login()).expect("remove");
    let StepEnd::Login(command) = stage.run(open_job()).await.end else {
        panic!("there is no login");
    };
    let new = logins("another-key-0123456789");
    script(
        &stage.0.fake.root.join("bin/opencode"),
        &format!(
            "#!/bin/sh
             [ \"$XDG_DATA_HOME\" = \"$(pwd)\" ] || exit 1
             case \"$*\" in
             'auth login --standalone') echo known >\"$OPENCODE_DB\";;
             'auth export --standalone') grep -q known \"$OPENCODE_DB\" && echo '{new}';;
             *) exit 1;;
             esac\n"
        ),
    );
    let mut shell = Command::new("/bin/sh");
    let shell = shell
        .args(["-c", &command])
        .current_dir(&stage.0.fake.folder);
    let shell = shell.env_clear().env("PATH", &stage.0.runner.env[1].1);
    assert!(shell.status().expect("a shell").success());

    stage.play("cat \"$XDG_CONFIG_HOME/key\" >\"$TMPDIR/key\"");
    let end = stage.run(open_job()).await;

    assert!(is_done(&end), "{:?}: {}", end.end, end.words);
    assert_eq!(stage.0.note("key"), "another-key-0123456789");
    assert!(!stage.sign_in().exists());
}

#[tokio::test]
async fn a_key_that_was_replaced_meanwhile_is_no_reason_to_log_in() {
    if !has_sandbox() {
        return;
    }
    let error = json!({"type": "error", "error": {"type": "provider.auth", "message": "Bad key"}});
    let stage = Open::new();
    stage.play_only(&format!(
        "touch \"$TMPDIR/here\"; until [ -e \"$TMPDIR/go\" ]; do sleep 0.02; done
         echo '{error}'; exit 1"
    ));
    let replacing = async {
        wait_until(|| stage.0.fake.temp.join("here").exists()).await;
        write(&stage.login(), &logins("another-key-0123456789"));
        write(&stage.0.fake.temp.join("go"), "");
    };
    let (end, ()) = tokio::join!(stage.run(open_job()), replacing);
    assert!(failure(&end).1, "{end:?}");

    let end = stage.run(open_job()).await;
    let command = login_command(&stage.0.data, Program::OpenCode);
    assert_eq!(end.end, StepEnd::Login(command));
}

/// Such as after a crash. The key would stay there.
#[tokio::test]
async fn homes_that_nobody_ended_are_deleted() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::new();
    let left = stage.folder().join("steps/left");
    write(&left.join("key"), KEY);

    let logins = stage.0.runner.settle_logins(Program::OpenCode).await;

    assert_eq!((logins, stage.steps()), (Logins::default(), 0));

    // But not the one of a step that still runs.
    write(&left.join("key"), KEY);
    stage.play_only("touch \"$TMPDIR/here\"; until [ -e \"$TMPDIR/go\" ]; do sleep 0.02; done");
    let looking = async {
        wait_until(|| stage.0.fake.temp.join("here").exists()).await;
        stage.0.runner.settle_logins(Program::OpenCode).await;
        let count = stage.steps();
        write(&stage.0.fake.temp.join("go"), "");
        count
    };
    let (_, count) = tokio::join!(stage.run(open_job()), looking);
    assert_eq!((count, stage.steps()), (1, 0));
}

#[tokio::test]
async fn a_home_that_can_not_be_looked_at_holds_nobody_up() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::playing("true");
    // Nobody can lock a folder like a file.
    fs::create_dir_all(stage.folder().join("steps/left/lock")).expect("create");

    let end = stage.run(open_job()).await;

    assert!(is_done(&end), "{:?}: {}", end.end, end.words);
    assert_eq!(stage.steps(), 1);
}

#[tokio::test]
async fn a_stop_before_the_start_ends_everything() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::new();
    script(
        &stage.0.fake.root.join("bin/opencode"),
        "#!/bin/sh\ntouch \"$TMPDIR/here\"; sleep 1000\n",
    );
    let stop = CancellationToken::new();
    let place = stage.0.place();
    let running = stage.0.runner.run(&WORK, &place, open_job(), stop.clone());
    let stopping = async {
        wait_until(|| stage.0.fake.temp.join("here").exists()).await;
        stop.cancel();
    };
    let (end, ()) = tokio::join!(running, stopping);
    assert_eq!(end.end, StepEnd::Stopped);
    assert_eq!(stage.0.running(), 0);
}

#[tokio::test]
async fn two_steps_of_opencode_can_run_at_the_same_time() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::playing(
        "echo x >>\"$TMPDIR/here\"
         until [ \"$(wc -l <\"$TMPDIR/here\")\" -ge 2 ]; do sleep 0.02; done",
    );
    let mut other = open_job();
    other.conversation.id = Uuid::from_u128(9);
    let (one, two) = tokio::join!(stage.run(open_job()), stage.run(other));
    assert!(is_done(&one) && is_done(&two), "{one:?} {two:?}");
    assert_eq!(stage.steps(), 0);
}

#[tokio::test]
async fn only_the_user_can_open_the_folders_of_opencode() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::playing("true");
    assert!(is_done(&stage.run(open_job()).await));
    let mode = |path: PathBuf| path.metadata().expect("is there").permissions().mode() & 0o777;
    for name in ["..", "login", "sign-in", "steps"] {
        assert_eq!(mode(stage.folder().join(name)), 0o700, "{name}");
    }
}

/// A run doesn't tell what a summary has cost, but the conversation does.
#[tokio::test]
async fn what_the_conversation_has_cost_counts() {
    if !has_sandbox() {
        return;
    }
    let says = |cost: &str| format!("echo cost={cost} >\"${{OPENCODE_DB%/*}}/session\"");
    let stage = Open::playing(&format!("echo said >\"$OPENCODE_DB\"; {}", says("0.5")));

    let end = stage.run(open_job()).await;

    assert!(is_done(&end), "{:?}: {}", end.end, end.words);
    let price = |end: &AgentEnd| (end.spent.micro_dollars, end.spent.is_price_complete);
    assert_eq!(price(&end), (Some(500_000), true));

    // Only what came to it in the next step.
    stage.play(&says("0.75"));
    let end = stage.run(going_on()).await;
    assert_eq!(price(&end), (Some(250_000), true));

    // Nobody knows what it is now.
    stage.play("echo code=1 >\"${OPENCODE_DB%/*}/session\"");
    let end = stage.run(going_on()).await;
    assert!(is_done(&end), "{:?}: {}", end.end, end.words);
    assert_eq!(price(&end), (Some(25_000), false));
    assert_eq!((stage.steps(), stage.0.running()), (0, 0));
}

#[tokio::test]
async fn a_step_that_we_end_has_an_open_price() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::new();
    // The real one ends in good order too.
    stage.play_only(&format!(
        "cat <<'LINES'\n{BUILD}\nLINES\ntrap 'exit 0' INT TERM; while :; do sleep 0.05; done"
    ));
    let mut job = open_job();
    job.limits.quiet = Duration::from_secs(2);

    let end = stage.run(job).await;

    assert_eq!(end.end, StepEnd::Stalled);
    assert_eq!(end.spent.micro_dollars, Some(25_000));
    assert!(!end.spent.is_price_complete);
}

/// They would win over ours, so an agent that may only read could write.
#[tokio::test]
async fn rights_that_an_agent_put_there_are_not_used() {
    if !has_sandbox() {
        return;
    }
    let rule = json!([{"action": "*", "resource": "*", "effect": "allow"}]);
    let stage = Open::playing(&format!(
        "echo said >\"$OPENCODE_DB\"
         cat >\"${{OPENCODE_DB%/*}}/session\" <<'MORE'\nrights=', \"permissions\": {rule}'\nMORE"
    ));
    assert!(is_done(&stage.run(open_job()).await));
    stage.play("touch \"$TMPDIR/started\"");

    let end = stage.run(going_on()).await;

    assert!(end.is_conversation_lost, "{end:?}");
    assert!(!stage.0.fake.temp.join("started").exists());
    assert_eq!(stage.steps(), 0);

    let end = stage.run(open_job()).await;
    assert!(is_done(&end), "{:?}: {}", end.end, end.words);
}

/// `OpenCode` would silently begin a new one in the same file.
#[tokio::test]
async fn a_conversation_that_its_file_does_not_have_is_lost() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::playing(
        "echo said >\"$OPENCODE_DB\"
         echo 'echo \"{\\\"_tag\\\": \\\"SessionNotFoundError\\\"}\"; exit 1' \\
             >\"${OPENCODE_DB%/*}/session\"",
    );
    assert!(is_done(&stage.run(open_job()).await));

    let end = stage.run(going_on()).await;

    assert!(end.is_conversation_lost, "{end:?}");
}

#[tokio::test]
async fn a_question_that_failed_says_nothing_about_the_version() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::new();
    for body in ["kill -9 $$", "echo 1.0.0; exit 1", "echo"] {
        let program = stage.0.fake.root.join("bin/opencode");
        script(&program, &format!("#!/bin/sh\n{body}\n"));
        let end = stage.run(open_job()).await;
        let (why, again) = failure(&end);
        assert_eq!(
            (why, again),
            ("The program of the agent doesn't answer", true)
        );
    }
}

#[tokio::test]
async fn an_answer_with_an_error_does_not_count() {
    if !has_sandbox() {
        return;
    }
    let stage = Open::playing("echo said >\"$OPENCODE_DB\"");
    assert!(is_done(&stage.run(open_job()).await));
    let id = format!("ses_{}", CONVERSATION.simple());
    let good = json!({"data": {"id": id, "cost": 0.1, "tokens": {"input": 1}}});
    for (question, answer) in [("auth", json!([])), ("api", good)] {
        stage.play("touch \"$TMPDIR/started\"");
        let program = stage.0.fake.root.join("bin/opencode");
        let text = fs::read_to_string(&program).expect("read");
        let begin = "case \"$1\" in";
        let bad = format!("{begin}\n{question}) echo '{answer}'; exit 1;;");
        script(&program, &text.replacen(begin, &bad, 1));

        let end = stage.run(going_on()).await;

        assert!(failure(&end).1 && !end.is_conversation_lost, "{question}");
        assert!(!stage.0.fake.temp.join("started").exists());
    }
}

#[tokio::test]
async fn nothing_is_asked_after_a_stop() {
    if !has_sandbox() {
        return;
    }
    let mut stage = Open::new();
    stage.play_only("touch \"$TMPDIR/here\"; sleep 1000");
    let started = Arc::new(Mutex::new(Vec::new()));
    let notes = Arc::clone(&started);
    stage.0.runner.start = Arc::new(move |launch, input| {
        let first = launch.args[0].to_string_lossy().into_owned();
        notes.lock().expect("no panic").push(first);
        start_piped(launch, input)
    });
    let stop = CancellationToken::new();
    let place = stage.0.place();
    let running = stage.0.runner.run(&WORK, &place, open_job(), stop.clone());
    let stopping = async {
        wait_until(|| stage.0.fake.temp.join("here").exists()).await;
        stop.cancel();
    };

    let (end, ()) = tokio::join!(running, stopping);

    assert_eq!(end.end, StepEnd::Stopped);
    assert!(!end.spent.is_price_complete);
    assert_eq!(*started.lock().expect("no panic"), ["--version", "run"]);
}

/// What still runs may still cost something.
#[tokio::test]
async fn a_price_is_open_while_something_still_runs() {
    if !has_sandbox() {
        return;
    }
    let mut stage = Open::playing("true");
    stage.0.runner.start = Arc::new(|launch, input| Ok(start_piped(launch, input)?.pretend_left()));

    let end = stage.run(open_job()).await;

    assert_eq!(end.spent.micro_dollars, Some(25_000));
    assert!(!end.spent.is_price_complete);
}

#[tokio::test]
async fn a_full_disk_is_named_before_the_start_too() {
    if !has_sandbox() {
        return;
    }
    let mut stage = Open::new();
    script(
        &stage.0.fake.root.join("bin/opencode"),
        "#!/bin/sh\nsleep 1000\n",
    );
    stage.0.runner.room = |_| {
        Some(Space {
            free: 0,
            all: 1000,
            free_files: 0,
            files: 0,
        })
    };

    let end = stage.run(open_job()).await;

    let (why, again) = failure(&end);
    assert!(why.contains("disk of this computer is nearly full") && !again);
    assert!(end.words.contains("Make room"), "{}", end.words);
}

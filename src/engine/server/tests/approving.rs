//! From the key of the user to the request at GitHub, with all that is between them.
//! Only GitHub itself is made up.

use crossterm::event::{KeyCode, KeyEvent};
use jiff::SignedDuration;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use serde_json::{Value, json};

use super::*;
use crate::engine::github_account::tests::{TOKEN, World};
use crate::github::fake::deployments::{APPROVALS, PENDING, answer, run, user, waiting};
use crate::github::fake::{API, Data, Reply, Seen};
use crate::github::tests::node;
use crate::ports::not_connected;
use crate::ui::app::{App, Effect};
use crate::ui::keymap::KeyMap;

const REPO: &str = "/repos/shop/pay";
/// It names a story of the board.
const BRANCH: &str = "feat/PAY-157";
const HEAD: &str = "a1b2c3d4e5";
const PRODUCTION: u64 = 5;

/// The end of the question, which fits into one row.
const QUESTION: &str = "production to go on.";
const QUICK: &str = "quick_environments = [\"production\"]";
/// The field for the word, still empty.
const NO_WORD: &str = "\u{2502} >  ";

/// The run 9 as the list of runs has it.
fn listed(status: &str) -> Value {
    let mut run = run();
    let more = json!({
        "name": "Deploy",
        "path": ".github/workflows/deploy.yml",
        "workflow_id": 3,
        "head_branch": BRANCH,
        "event": "pull_request",
        "status": status,
        "html_url": "https://github.com/shop/pay/actions/runs/9",
        "created_at": "2026-03-10T11:00:00Z",
        "run_started_at": "2026-03-10T11:00:00Z",
        "updated_at": "2026-03-10T11:05:00Z",
        "repository": {"id": 1, "full_name": "shop/pay"},
        "head_repository": {"id": 1, "full_name": "shop/pay"},
    });
    for (name, value) in more.as_object().expect("fields") {
        run[name] = value.clone();
    }
    run
}

/// The pull request that the run is about, whose only check waits as well.
fn pull_request() -> Value {
    let mut pr = node(9);
    pr["headRefName"] = json!(BRANCH);
    pr["headRefOid"] = json!(HEAD);
    let check = json!({
        "__typename": "CheckRun",
        "databaseId": 55,
        "name": "production",
        "status": "WAITING",
        "conclusion": null,
        "startedAt": "2026-03-10T11:00:00Z",
        "detailsUrl": "https://github.com/shop/pay/actions/runs/9/job/55",
        "checkSuite": {"app": {"databaseId": 15368}, "workflowRun": {
            "databaseId": 9,
            "event": "pull_request",
            "workflow": {"databaseId": 3, "name": "Deploy"},
        }},
    });
    let checks = json!({"state": "PENDING", "contexts": {"totalCount": 1, "nodes": [check]}});
    pr["commits"]["nodes"][0]["commit"] = json!({"oid": HEAD, "statusCheckRollup": checks});
    pr
}

/// GitHub with a run that waits for Alex.
fn github() -> World {
    let world = World::new();
    let list = json!({"repository": {
        "viewerPermission": "WRITE",
        "defaultBranchRef": {"name": "main"},
        "pullRequests": {
            "pageInfo": {"hasNextPage": false, "endCursor": null},
            "nodes": [pull_request()],
        },
    }});
    let mut data = Data::default().person(TOKEN, 101, "alex");
    data.actions.open(REPO);
    data.actions.put(REPO, listed("waiting"));
    data.put(
        PENDING,
        json!([
            waiting(6, "staging", false, &[user("lena")]),
            waiting(PRODUCTION, "production", true, &[user("alex")]),
        ]),
    );
    world
        .fake
        .hold(data.query("OpenPrs", Reply::graph(&list, &[])));
    world
}

/// A user in front of the real UI, which talks with a real engine.
struct Person {
    app: Box<App>,
    world: World,
    client: DuplexStream,
    start: Instant,
    setup: Setup,
}

impl Person {
    async fn new() -> Self {
        Self::with(github()).await
    }

    async fn with(world: World) -> Self {
        let account = Arc::new(world.account());
        let setup = Setup::new(0);
        let ports = Ports {
            jira: setup.jira.demo.jira.clone(),
            github: account.clone(),
            hands: account,
            ..not_connected()
        };
        let store = Store::open(&setup.folder.path().join("real.db")).expect("store");
        let server = Server::new(Engine::new(ports, store, false));
        let setup = Setup { server, ..setup };
        // The keyring is asked in a thread of its own, which needs real time.
        setup.server.engine.sync().await;
        tokio::time::pause();
        let (mut client, _) = setup.open(1 << 20);
        send(&mut client, ToEngine::Hello { protocol: PROTOCOL }).await;
        Self {
            app: Box::new(App::new(KeyMap::default())),
            world,
            client,
            start: Instant::now(),
            setup,
        }
    }

    /// The clock of the UI goes on with that of the engine.
    fn now(&self) -> Timestamp {
        let start: Timestamp = "2026-03-10T12:00:00Z".parse().expect("a time");
        start + SignedDuration::try_from(self.start.elapsed()).expect("short")
    }

    fn screen(&self) -> String {
        let mut terminal = Terminal::new(TestBackend::new(110, 40)).expect("terminal");
        let drawn = terminal.draw(|frame| self.app.draw(frame, self.now()));
        let buffer = drawn.expect("should draw").buffer.clone();
        let row = |row: &[ratatui::buffer::Cell]| -> String {
            row.iter().map(ratatui::buffer::Cell::symbol).collect()
        };
        let rows: Vec<_> = buffer.content.chunks(110).map(row).collect();
        rows.join("\n")
    }

    async fn pass_on(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            if let Effect::Send(message) = effect {
                send(&mut self.client, message).await;
            }
        }
    }

    /// Goes on until the screen shows this.
    async fn sees(&mut self, text: &str) {
        for _ in 0..200 {
            let effects = self.app.on_tick(self.now());
            self.pass_on(effects).await;
            if self.screen().contains(text) {
                return;
            }
            let wait = Duration::from_millis(200);
            if let Ok(message) = timeout(wait, read_frame(&mut self.client)).await {
                self.app
                    .on_message(message.expect("a message").expect("an engine"));
            }
        }
        panic!("no {text:?} in\n{}", self.screen());
    }

    /// A question that asks for no word.
    async fn sees_only_a_yes(&mut self) {
        self.sees("Please confirm").await;
        let screen = self.screen();
        assert!(!screen.contains("to go on"), "{screen}");
    }

    /// Looks at the screen for a second first, as a person does.
    async fn press(&mut self, key: KeyCode) {
        self.screen();
        sleep(Duration::from_secs(1)).await;
        let effects = self.app.on_key(KeyEvent::from(key), self.now());
        self.pass_on(effects).await;
    }

    async fn types(&mut self, text: &str) {
        for letter in text.chars() {
            self.press(KeyCode::Char(letter)).await;
        }
    }

    /// GitHub takes the next answer.
    fn github_takes_it(&self) {
        let taken = Reply::json(200, &json!([{"id": 1}]));
        self.world.fake.on("POST", API, PENDING, taken);
    }

    /// GitHub lets the run go on, and the engine reads that.
    async fn it_goes_on(&self) {
        self.world.fake.edit(|data| {
            data.actions.put(REPO, listed("in_progress"));
            data.put(PENDING, json!([]));
        });
        self.setup.server.engine.sync().await;
    }

    /// Everything that was sent to change something. What GitHub is asked in its query
    /// language is a `POST` too.
    fn sent(&self) -> Vec<Seen> {
        let is_question = |seen: &Seen| {
            let asks = |seen: &Seen| {
                let words = seen.json()["query"].as_str().map(str::to_string);
                words.is_some_and(|words| words.starts_with("query "))
            };
            seen.method == "GET" || seen.url.path() == "/graphql" && asks(seen)
        };
        let mut seen = self.world.fake.seen();
        seen.retain(|seen| !is_question(seen));
        seen
    }

    /// One answer, for the environment that was chosen.
    fn has_sent(&self, state: &str, comment: &str) {
        let sent = self.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].url.path(), PENDING);
        assert_eq!(sent[0].bearer(), Some(TOKEN));
        let expected = json!({"environment_ids": [PRODUCTION], "state": state, "comment": comment});
        assert_eq!(sent[0].json(), expected);
    }
}

/// The list of runs, with the form to approve or reject the only one.
async fn at_the_run(key: &str) -> Person {
    at_the_run_of(github(), key).await
}

/// The same, with this line about the repo in the settings.
async fn at_the_run_with(line: &str, key: &str) -> Person {
    let world = github();
    world.add(line);
    at_the_run_of(world, key).await
}

async fn at_the_run_of(world: World, key: &str) -> Person {
    let mut alex = Person::with(world).await;
    alex.sees("deployment waits").await;
    alex.types(":pipelines").await;
    alex.press(KeyCode::Enter).await;
    alex.sees("Waiting for approval  1").await;
    alex.types(key).await;
    alex.sees("Started by lena.").await;
    alex
}

#[tokio::test]
async fn a_deployment_is_approved_on_github_after_its_name() {
    let mut alex = at_the_run("a").await;
    alex.types("Ship it").await;
    alex.press(KeyCode::Enter).await;
    alex.sees(QUESTION).await;
    alex.sees("(run 9,").await;
    alex.sees("attempt 2)").await;
    alex.types("staging").await;
    alex.press(KeyCode::Enter).await;
    alex.sees(NO_WORD).await;
    assert_eq!(alex.sent().len(), 0);

    alex.types("production").await;
    alex.github_takes_it();
    alex.press(KeyCode::Enter).await;
    alex.sees("Approved production for run 9 of shop/pay, attempt 2.")
        .await;
    alex.has_sent("approved", "Ship it");

    alex.it_goes_on().await;
    alex.sees("Running  1").await;
    alex.types("a").await;
    alex.press(KeyCode::Enter).await;
    alex.has_sent("approved", "Ship it");
}

#[tokio::test]
async fn a_pull_request_leads_to_the_deployment_on_github() {
    let mut alex = Person::new().await;
    alex.sees("deployment waits").await;
    alex.types(":board").await;
    alex.press(KeyCode::Enter).await;
    alex.types("j").await;
    alex.press(KeyCode::Enter).await;
    alex.types("1").await;
    alex.sees("Approve Deploy").await;
    alex.types("x").await;
    alex.sees("Started by lena.").await;
    alex.types("Not today").await;
    alex.press(KeyCode::Enter).await;
    alex.sees("Please confirm").await;
    assert_eq!(alex.sent().len(), 0);

    alex.github_takes_it();
    alex.press(KeyCode::Char('y')).await;
    alex.sees("Rejected").await;
    alex.has_sent("rejected", "Not today");
}

#[tokio::test]
async fn a_new_attempt_is_not_approved_on_github() {
    let mut alex = at_the_run("a").await;
    alex.press(KeyCode::Enter).await;
    alex.sees(QUESTION).await;
    alex.types("production").await;
    alex.world.fake.edit(|data| {
        let mut again = listed("waiting");
        again["run_attempt"] = json!(3);
        data.actions.put(REPO, again);
    });
    alex.press(KeyCode::Enter).await;
    alex.sees("Nothing was changed. The run was started again meanwhile.")
        .await;
    assert_eq!(alex.sent().len(), 0);
}

/// Nobody knows then whether it went out, so it must not go out a second time.
#[tokio::test]
async fn a_lost_answer_of_github_sends_nothing_twice() {
    let mut alex = at_the_run("a").await;
    let lost = Reply::json(200, &json!([])).lost();
    alex.world.fake.on("POST", API, PENDING, lost);
    let mine = answer(101, "approved", "", &[PRODUCTION]);
    alex.world
        .fake
        .edit(|data| data.put(APPROVALS, json!([mine])));
    alex.press(KeyCode::Enter).await;
    alex.sees(QUESTION).await;
    alex.types("production").await;
    alex.press(KeyCode::Enter).await;
    alex.sees("obody knows").await;
    alex.has_sent("approved", "");
}

#[tokio::test]
async fn a_quick_environment_is_approved_on_github_after_a_yes() {
    let mut alex = at_the_run_with(QUICK, "a").await;
    alex.press(KeyCode::Enter).await;
    alex.sees_only_a_yes().await;
    assert_eq!(alex.sent().len(), 0);

    alex.github_takes_it();
    alex.press(KeyCode::Char('y')).await;
    alex.sees("Approved production for run 9 of shop/pay, attempt 2.")
        .await;
    alex.has_sent("approved", "");
}

#[tokio::test]
async fn an_environment_with_almost_the_name_of_a_quick_one_needs_its_name() {
    for name in ["staging", "Production", "production ", "prod", "*"] {
        let line = format!("quick_environments = [\"{name}\"]");
        let mut alex = at_the_run_with(&line, "a").await;
        alex.press(KeyCode::Enter).await;
        alex.sees(QUESTION).await;
        alex.press(KeyCode::Char('y')).await;
        alex.press(KeyCode::Enter).await;
        alex.sees(NO_WORD).await;
        assert_eq!(alex.sent().len(), 0, "{name}");
        tokio::time::resume();
    }
}

/// The question is still open meanwhile, and GitHub has told nothing since.
#[tokio::test]
async fn a_yes_is_not_enough_once_the_environment_is_out_of_the_settings() {
    let mut alex = at_the_run_with(QUICK, "a").await;
    alex.press(KeyCode::Enter).await;
    alex.sees_only_a_yes().await;

    alex.world.write("", &["shop/pay"]);
    alex.press(KeyCode::Char('y')).await;
    alex.sees(QUESTION).await;
    assert_eq!(alex.sent().len(), 0);
}

/// Without settings there is no connection, so no answer of GitHub tells the engine.
#[tokio::test]
async fn a_yes_is_not_enough_with_settings_that_nobody_can_read() {
    let mut alex = at_the_run_with(QUICK, "a").await;
    alex.world
        .add("quick_environments = [] # twice isn't valid");
    alex.setup.server.engine.try_login_again();
    alex.setup.server.engine.sync().await;

    alex.press(KeyCode::Enter).await;
    alex.sees(QUESTION).await;
    alex.press(KeyCode::Char('y')).await;
    alex.press(KeyCode::Enter).await;
    alex.sees(NO_WORD).await;
    assert_eq!(alex.sent().len(), 0);
}

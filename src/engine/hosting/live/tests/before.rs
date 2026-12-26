//! What the user sees before an agent starts, and when none starts.

use super::stage::*;
use crate::agent::live::NotOpened;
use crate::ai::Program;
use crate::domain::fixtures::key;
use crate::domain::{
    AgentAnswer, AgentRequest, AgentStart, Alone, ByItself, JiraAccount, Reviewer,
};
use crate::protocol::ActionOutcome;
use crate::terminal::Colors;

fn failed(answer: AgentAnswer) -> String {
    match answer {
        AgentAnswer::Failed(why) => why,
        other => panic!("{other:?}"),
    }
}

fn other_account() -> JiraAccount {
    JiraAccount {
        site: "other.example.com".into(),
        email: "somebody@example.com".into(),
        board: 1,
    }
}

#[tokio::test]
async fn an_offer_has_the_repos_of_the_project_first_and_all_that_the_agent_is_told() {
    let stage = Stage::new().await;
    *stage.settings.lock().expect("no panic") = "
[[repos]]
path = \"~/api\"
github = \"shop/api\"
agents = [\"copilot\", \"claude: opus\", \"opencode\"]

[[repos]]
path = \"~/billing\"
github = \"shop/billing-api\"
jira_projects = [\"PAY\"]
branch = \"{key}\"

[[repos]]
path = \"~/folder\"
github = \"Shop/API\"
agents = [\"claude\", \"opencode\"]
"
    .into();

    let offer = stage.look().await;

    let names: Vec<_> = offer.repos.iter().map(|repo| &*repo.name).collect();
    assert_eq!(names, ["shop/billing-api", "shop/api"]);
    let billing = &offer.repos[0];
    assert_eq!(billing.branch, Ok(STORY.into()));
    let why = billing.why_not().expect("no agent is allowed");
    assert!(why.contains("allow no agent there"), "{why}");

    let api = &offer.repos[1];
    assert_eq!(api.why_not(), None);
    let agents: Vec<_> = api.agents.iter().map(|agent| &*agent.name).collect();
    assert_eq!(agents, ["Claude Code", "GitHub Copilot CLI", "OpenCode"]);
    assert_eq!(api.agents[0].model.as_deref(), Some("opus"));
    let why_not = |at: usize| api.agents[at].why_not.as_deref().expect("a reason");
    assert!(why_not(1).contains("known for what"), "{}", why_not(1));
    assert!(why_not(2).contains("no single model"), "{}", why_not(2));

    assert_eq!(offer.story, key(STORY));
    assert!(offer.task.contains(&offer.title), "{}", offer.task);
    assert!(!offer.instructions.is_empty());
    assert_eq!(stage.fake.did(), [""; 0], "only the settings and Jira");
}

#[tokio::test]
async fn open_code_starts_with_the_model_of_the_settings() {
    let stage = Stage::new().await;
    let with = |model: &str| of_repo("").replace("claude", &format!("opencode: {model}"));
    *stage.settings.lock().expect("no panic") = with("ollama/qwen3:8b");
    let offer = stage.look().await;
    let why = offer.repos[0].why_not().expect("its service is not known");
    assert!(why.contains("can't use ollama for agents"), "{why}");
    assert_eq!(stage.fake.did(), [""; 0]);

    *stage.settings.lock().expect("no panic") = with("anthropic/claude-x");
    stage.start().await;

    let choice = stage.fake.job().choice;
    assert_eq!(choice.program, Program::OpenCode);
    assert_eq!(choice.model.as_deref(), Some("anthropic/claude-x"));
}

#[tokio::test]
async fn an_agent_that_not_every_folder_of_the_repo_allows_can_not_start() {
    let stage = Stage::new().await;
    let more = "\n[[repos]]\npath = \"~/api\"\ngithub = \"shop/billing-api\"\n";
    *stage.settings.lock().expect("no panic") = of_repo(more);

    let offer = stage.look().await;

    let why = offer.repos[0].why_not().expect("one folder says no");
    assert!(why.starts_with("Your settings don't allow claude"), "{why}");
    let start = AgentStart {
        model: None,
        ..yes_to(&offer)
    };
    assert_eq!(failed(stage.begin_with(start).await), why);
    assert_eq!(stage.fake.did(), [""; 0]);
}

#[tokio::test]
async fn without_a_repo_the_user_hears_what_to_add() {
    let stage = Stage::new().await;
    *stage.settings.lock().expect("no panic") = "[[repos]]\npath = \"~/billing\"".into();
    let why = failed(stage.ask(AgentRequest::Look(key(STORY))).await);
    assert!(why.contains("Add one under [[repos]]"), "{why}");
}

/// The title of the story could have changed, and the name of the branch with it.
#[tokio::test]
async fn the_next_agent_goes_on_with_the_branch_of_the_last_one() {
    let stage = Stage::new().await;
    stage.fake.now().script = "true".into();
    let session = stage.start().await;
    stage.until_put_away(session).await;

    let usual = stage.seen().await.branch;
    stage.fake.now().before = Ok(Some("feat/PAY-155-old-title".into()));
    assert_eq!(stage.seen().await.branch, "feat/PAY-155-old-title");
    assert_ne!(usual, "feat/PAY-155-old-title");

    stage.fake.now().before = Err(failure("The disk is away"));
    let offer = stage.look().await;
    let why = offer.repos[0].why_not().expect("it isn't clear");
    assert!(
        why.ends_with("can't be looked at: The disk is away."),
        "{why}"
    );
}

#[tokio::test]
async fn words_that_no_agent_can_get_make_no_folder() {
    let stage = Stage::new().await;
    let start = AgentStart {
        instructions: "x".repeat(300 * 1024),
        ..stage.seen().await
    };
    let why = failed(stage.begin_with(start).await);
    assert!(why.contains("too long for an agent"), "{why}");
    assert_eq!(stage.fake.did(), [""; 0]);
}

#[tokio::test]
async fn an_agent_starts_with_what_the_user_saw_and_wrote() {
    let stage = Stage::new().await;
    stage.fake.now().notes = vec!["Some files are missing.".into()];
    let start = AgentStart {
        instructions: "Only plan it.".into(),
        ..stage.seen().await
    };
    let (branch, task) = (start.branch.clone(), start.task.clone());

    let answer = stage.begin_with(start).await;

    let AgentAnswer::Started(id) = answer else {
        panic!("{answer:?}");
    };
    let is_noted = |x: &crate::domain::Session| !x.notes.is_empty();
    let session = stage.until_session(id, is_noted).await;
    assert_eq!((&session.story, &*session.repo), (&key(STORY), REPO));
    assert_eq!(session.notes, ["Some files are missing."]);
    assert_eq!(session.account, stage.account());
    let job = stage.fake.job();
    assert_eq!(job.choice.program, Program::Claude);
    assert!(!job.conversation.is_started);
    let text = job.brief.expect("a task").text().expect("short enough");
    let (before, after) = text.split_once("Only plan it.").expect("the words");
    assert!(!before.contains(&*task), "{before}");
    assert!(after.contains(&*task), "{after}");
    let opened = format!("open {REPO} {branch}");
    assert_eq!(stage.fake.did(), [opened, "login".into()]);
}

/// The user would have agreed to something else.
#[tokio::test]
async fn nothing_starts_when_something_is_not_as_the_user_saw_it() {
    let stage = Stage::new().await;
    let seen = stage.seen().await;
    let other = [
        AgentStart {
            task: seen.task.replace('a', "b"),
            ..seen.clone()
        },
        AgentStart {
            branch: "main".into(),
            ..seen.clone()
        },
        AgentStart {
            model: Some("opus".into()),
            ..seen.clone()
        },
        AgentStart {
            repo: "shop/secret".into(),
            ..seen.clone()
        },
        AgentStart {
            agent: "sh".into(),
            ..seen.clone()
        },
    ];
    let now = Box::new(stage.look().await);
    for start in other {
        assert_eq!(
            stage.begin_with(start).await,
            AgentAnswer::Changed(now.clone())
        );
    }
    assert_eq!(stage.fake.did(), [""; 0]);
    assert!(matches!(
        stage.begin_with(seen).await,
        AgentAnswer::Started(_)
    ));
}

#[tokio::test]
async fn nothing_is_shown_or_started_for_another_account() {
    let stage = Stage::new().await;
    let start = Box::new(stage.seen().await);
    let other = Some(other_account());
    assert_ne!(stage.account(), other);
    for request in [
        AgentRequest::Look(key(STORY)),
        // A story that isn't on the board says nothing about the account.
        AgentRequest::Look(key("PAY-9999")),
        AgentRequest::Start(start),
    ] {
        let screen = (SIZE, Colors::default());
        let answer = stage.engine.agent(other.clone(), request, screen).await;
        let why = failed(answer);
        assert!(why.starts_with("The account changed"), "{why}");
    }
    assert_eq!(stage.fake.did(), [""; 0]);
}

/// The answer of Jira is about the story of the account before.
#[tokio::test]
async fn an_account_that_changes_while_jira_answers_gets_no_offer() {
    let stage = Stage::new().await;
    let changes = async {
        stage.engine.lock().whose.account = Some(other_account());
    };
    let (answer, ()) = tokio::join!(stage.ask(AgentRequest::Look(key(STORY))), changes);
    let why = failed(answer);
    assert!(why.starts_with("The account changed"), "{why}");
}

/// Opening the folder can take minutes.
#[tokio::test]
async fn an_account_that_changes_meanwhile_starts_nothing_and_leaves_nothing() {
    let stage = Stage::new().await;
    let start = stage.seen().await;
    let engine = stage.engine.clone();
    stage.fake.now().about_login = Some("Its login was renewed.".into());
    stage.fake.now().meanwhile = Some(Box::new(move || {
        engine.lock().whose.account = Some(other_account());
    }));

    let why = failed(stage.begin_with(start).await);

    assert!(why.starts_with("The account changed"), "{why}");
    assert!(why.ends_with("Its login was renewed."), "{why}");
    let did = stage.fake.did();
    assert_eq!(did[1..], ["login", "login back", "leave"]);
}

#[tokio::test]
async fn what_fails_on_the_way_leaves_nothing_behind() {
    let stage = Stage::new().await;
    let start = stage.seen().await;
    let opened = format!("open {REPO} {}", start.branch);

    stage.fake.now().opens = Err(failure("The disk is full"));
    let why = failed(stage.begin_with(start.clone()).await);
    assert_eq!(why, "The disk is full.");
    assert_eq!(stage.fake.did(), [&*opened]);

    stage.fake.now().opens = Ok(());
    stage.fake.now().login_opens = Err(NotOpened::Failed("There is no login.".into()));
    let why = failed(stage.begin_with(start.clone()).await);
    assert_eq!(why, "There is no login.");
    assert_eq!(stage.fake.did()[1..], [&*opened, "login", "leave"]);

    stage.fake.now().login_opens = Ok(());
    stage.fake.now().program = "/missing/claude".into();
    let why = failed(stage.begin_with(start.clone()).await);
    assert!(why.contains("Could not find the program"), "{why}");
    let did = stage.fake.did();
    assert_eq!(did[4..], [&*opened, "login", "login back", "leave"]);

    stage.fake.now().program = "/bin/sh".into();
    let answer = stage.begin_with(start).await;
    assert!(matches!(answer, AgentAnswer::Started(_)), "{answer:?}");
}

/// The next start finds the folder and has nothing to say about it.
#[tokio::test]
async fn what_was_new_about_the_folder_is_also_said_if_no_agent_starts() {
    let stage = Stage::new().await;
    let start = stage.seen().await;
    stage.fake.now().notes = vec!["The branch was on GitHub already.".into()];

    stage.fake.now().login_opens = Err(NotOpened::Failed("The disk is full.".into()));
    let why = failed(stage.begin_with(start.clone()).await);
    assert_eq!(why, "The disk is full. The branch was on GitHub already.");

    stage.fake.now().login_opens = Err(NotOpened::NeedsLogin {
        why: "There is no login.".into(),
        command: "claude auth login".into(),
    });
    let answer = stage.begin_with(start.clone()).await;
    let needs_login = AgentAnswer::NeedsLogin {
        why: "There is no login.".into(),
        command: "claude auth login".into(),
        notes: vec!["The branch was on GitHub already.".into()],
    };
    assert_eq!(answer, needs_login);

    stage.fake.now().login_opens = Ok(());
    stage.fake.now().program = "/missing/claude".into();
    let why = failed(stage.begin_with(start).await);
    assert!(why.contains("Could not find the program"), "{why}");
    assert!(why.ends_with(" The branch was on GitHub already."), "{why}");
}

/// Making the folder can take minutes, and then the user may not want it any more.
#[tokio::test]
async fn an_agent_that_leaves_the_settings_meanwhile_does_not_start() {
    let kept = of_repo("");
    for later in [
        kept.replace("\"claude\"", ""),
        kept.replace("claude", "claude: opus"),
        String::new(),
        "repos = 1".into(),
    ] {
        let stage = Stage::new().await;
        let start = stage.seen().await;
        let before = stage.snapshot().sessions.clone();
        let settings = stage.settings.clone();
        stage.fake.now().meanwhile = Some(Box::new(move || {
            *settings.lock().expect("no panic") = later;
        }));

        failed(stage.begin_with(start).await);

        let did = stage.fake.did();
        assert_eq!(did[1..], ["login", "login back", "leave"]);
        assert_eq!(stage.snapshot().sessions, before);
    }
}

#[tokio::test]
async fn an_offer_says_who_can_work_by_itself_and_how_far() {
    let stage = Stage::new().await;
    *stage.settings.lock().expect("no panic") = "
[loop]
hours = 2
dollars = 5

[[repos]]
path = \"~/billing\"
github = \"shop/billing-api\"
agents = [\"claude\", \"copilot\", \"opencode: anthropic/claude-sonnet-5\"]
test = \"just test\"

[[repos]]
path = \"~/api\"
github = \"shop/api\"
agents = [\"claude: opus\", \"opencode\"]
"
    .into();

    let offer = stage.look().await;

    let limits = ByItself {
        hours: 2,
        dollars: 5,
    };
    assert_eq!(offer.by_itself, Some(limits));
    let has_tests: Vec<_> = offer.repos.iter().map(|repo| repo.has_tests).collect();
    assert_eq!(has_tests, [true, false]);
    let of = |repo: &str, agent: &str| {
        let repo = offer.repo(repo).expect("a repo");
        repo.agent(agent).expect("an agent").by_itself.clone()
    };
    let reviewer = |id: &str, name: &str, model: Option<&str>| Reviewer {
        id: id.into(),
        name: name.into(),
        model: model.map(Into::into),
    };
    let model = Some("anthropic/claude-sonnet-5");
    let claude = Alone {
        model: None,
        reviewer: reviewer("opencode", "OpenCode", model),
    };
    assert_eq!(of("shop/billing-api", "claude"), Ok(claude));
    let opencode = Alone {
        model: model.map(Into::into),
        reviewer: reviewer("claude", "Claude Code", None),
    };
    assert_eq!(of("shop/billing-api", "opencode"), Ok(opencode));
    let why = of("shop/billing-api", "copilot").expect_err("it can't");
    assert!(why.contains("can't work on a story by itself yet"), "{why}");
    // The other one has no model, so the same one looks at it again.
    let same = Alone {
        model: Some("opus".into()),
        reviewer: reviewer("claude", "Claude Code", Some("opus")),
    };
    assert_eq!(of("shop/api", "claude"), Ok(same));
    let why = of("shop/api", "opencode").expect_err("it has no model");
    assert!(why.contains("no single model"), "{why}");
}

/// Otherwise the user would hear of it only after they have handed the story over.
#[tokio::test]
async fn an_offer_says_if_nobody_can_review() {
    let stage = Stage::new().await;
    *stage.settings.lock().expect("no panic") = "
[[repos]]
path = \"~/billing\"
github = \"shop/billing-api\"
agents = [\"claude\", \"gemini\"]
reviewer = \"gemini\"
"
    .into();
    let offer = stage.look().await;
    let agent = offer.repos[0].agent("claude").expect("an agent");
    let why = agent.by_itself.clone().expect_err("nobody can review");
    assert!(why.contains("name it as the \"reviewer\""), "{why}");
    assert_eq!(agent.why_not, None, "in a terminal, the user looks");
}

/// Nobody should see a choice that can't be made.
#[tokio::test]
async fn as_long_as_no_story_can_be_handed_over_nothing_is_offered_by_itself() {
    let stage = Stage::closed().await;
    assert_eq!(stage.look().await.by_itself, None);
    let branch = stage.seen().await.branch;
    let outcome = stage.hand_over(&branch).await;
    assert_eq!(outcome, ActionOutcome::Failed("Not yet.".into()));
}

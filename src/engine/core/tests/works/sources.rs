//! What a step gets to know about its story and the settings, each time anew.

use tokio::time::timeout;

use super::super::fake::{Reply, after, failing};
use super::super::login::{Two, other_site};
use super::*;
use crate::ai::Program;
use crate::domain::fixtures::at;
use crate::domain::work::{Step, Work};
use crate::domain::{JiraAccount, samples};
use crate::engine::hosting::Now;
use crate::engine::works::{Failure, Means, PrMeans, Sources};
use crate::store::{Beside, SavedWork};

fn failure<T>(why: &str, again: bool) -> Result<T, Failure> {
    let why = why.into();
    Err(Failure { why, again })
}

fn saved(account: Option<JiraAccount>) -> SavedWork {
    let work = Work::new(
        WorkId(Uuid::from_u128(1)),
        key(STORY),
        REPO.into(),
        "feat/x".into(),
        at(1),
    );
    let beside = Beside {
        account,
        agent: Some("claude".into()),
        ..Beside::default()
    };
    SavedWork { work, beside }
}

/// With these settings of the repo, whose folder is there or not.
async fn means(settings: &str, has_folder: bool, saved: &SavedWork) -> Result<Means, Failure> {
    means_for(Step::Build, settings, has_folder, saved).await
}

async fn means_for(
    step: Step,
    settings: &str,
    has_folder: bool,
    saved: &SavedWork,
) -> Result<Means, Failure> {
    let ask = async |now: Now| now.means(saved, step).await;
    in_settings(settings, has_folder, ask).await
}

async fn in_settings<T>(
    settings: &str,
    has_folder: bool,
    ask: impl AsyncFnOnce(Now) -> Result<T, Failure>,
) -> Result<T, Failure> {
    let home = tempfile::tempdir().expect("temp dir");
    if has_folder {
        for folder in ["billing", "billing-2"] {
            std::fs::create_dir(home.path().join(folder)).expect("create");
        }
    }
    let (text, folder) = (settings.to_string(), home.path().to_path_buf());
    let read = move |are_there: bool| {
        assert!(are_there, "there is a work, so there were settings");
        let config = Config::parse(&text, Some(&folder));
        config.map_err(|problems| problems[0].to_string())
    };
    let t = new_engine();
    let answer = ask(Now::new(&t.engine, Arc::new(read))).await;
    answer.map_err(|failure| Failure {
        why: failure.why.replace(&*home.path().to_string_lossy(), "~"),
        ..failure
    })
}

fn now(engine: &Engine) -> Now {
    Now::new(engine, Arc::new(|_| Ok(Config::default())))
}

#[tokio::test(start_paused = true)]
async fn each_step_gets_the_story_of_now() {
    let two = Two::new().await;
    let sources = now(&two.t.engine);
    let saved = saved(Some(samples::account()));
    let before = sources.story(&saved).await.expect("a story");
    assert_eq!(before.key, key(STORY));

    two.t.fake.blank_details(true);
    let after = sources.story(&saved).await.expect("a story");
    assert_ne!(before.title, after.title);
}

/// Nobody has to wait for it.
#[tokio::test(start_paused = true)]
async fn a_story_that_is_gone_is_a_question_at_once() {
    let two = Two::new().await;
    let gone = "Jira can't find this. It may be deleted, or you may not see it.";
    two.t
        .fake
        .on_story(failing(PortError::Refused(gone.into())));
    let start = Instant::now();

    let result = now(&two.t.engine)
        .story(&saved(Some(samples::account())))
        .await;

    let text = "The story can't be read from Jira: Jira can't find this. It may be deleted, \
        or you may not see it";
    assert_eq!(result, failure(text, false));
    assert!(start.elapsed() < Duration::from_secs(1));
    // A window asks again: whoever reads it can be about to repair it.
    let unread = two.t.engine.details(key(STORY), None).await;
    assert!(!unread.expect_err("no story").is_final);
}

/// Another site can have a story with the same key.
#[tokio::test(start_paused = true)]
async fn a_story_of_another_site_is_never_taken_for_it() {
    let two = Two::new().await;
    let sources = now(&two.t.engine);
    let ours = saved(Some(samples::account()));
    let text = "PAY-155 is a story on example.atlassian.net, but you are logged in to \
        other.atlassian.net. Log in to example.atlassian.net again, then go on";

    // Nobody has told the engine yet.
    two.edit_settings();
    assert_eq!(sources.story(&ours).await, failure(text, false));
    two.change();
    assert_eq!(sources.story(&ours).await, failure(text, false));

    assert!(sources.story(&saved(Some(other_site()))).await.is_ok());
    let nobodys = "Nobody knows on which Jira site PAY-155 is. Drop this work";
    assert_eq!(sources.story(&saved(None)).await, failure(nobodys, false));
}

#[tokio::test(start_paused = true)]
async fn another_board_or_email_on_the_same_site_changes_nothing() {
    let two = Two::new().await;
    let account = JiraAccount {
        board: 99,
        email: "other@example.com".into(),
        ..samples::account()
    };
    assert!(
        now(&two.t.engine)
            .story(&saved(Some(account)))
            .await
            .is_ok()
    );
}

#[tokio::test(start_paused = true)]
async fn a_step_waits_some_minutes_for_jira() {
    let two = Two::new().await;
    let sources = now(&two.t.engine);
    let saved = saved(Some(samples::account()));
    two.t.fake.on_story(failing(PortError::Offline));

    let away = async {
        sleep(3 * MINUTE).await;
        two.t.fake.on_story(Reply::default());
    };
    let (story, ()) = tokio::join!(sources.story(&saved), away);
    assert!(story.is_ok(), "{story:?}");

    two.t.fake.on_story(failing(PortError::Offline));
    let start = Instant::now();
    let result = sources.story(&saved).await;
    let text = "The story can't be read from Jira: You're offline";
    assert_eq!(result, failure(text, true));
    let took = start.elapsed();
    assert!(took > 4 * MINUTE && took < 10 * MINUTE, "{took:?}");
}

/// Only the user can help there.
#[tokio::test(start_paused = true)]
async fn a_story_that_the_login_may_not_read_is_a_question_at_once() {
    let two = Two::new().await;
    two.t.fake.on_story(failing(PortError::Login {
        problem: crate::ports::LoginProblem::MissingScope,
        text: "Jira refused.".into(),
    }));
    let start = Instant::now();
    let result = now(&two.t.engine)
        .story(&saved(Some(samples::account())))
        .await;
    let Err(Failure { why, again: false }) = result else {
        panic!("{result:?}");
    };
    assert!(why.contains("read:jira-work"), "{why}");
    assert!(start.elapsed() < MINUTE);
}

#[tokio::test(start_paused = true)]
async fn the_sources_keep_no_engine_alive() {
    let two = Two::new().await;
    two.t.fake.on_story(after(1));
    let sources = now(&two.t.engine);
    drop(two);
    // What still runs in the engine holds it for a moment.
    sleep(FOREVER).await;
    let ended = timeout(MINUTE, sources.story(&saved(Some(samples::account())))).await;
    assert_eq!(
        ended.expect("no wait"),
        failure("cruisectl is stopping", true)
    );
}

#[tokio::test(start_paused = true)]
async fn the_settings_of_now_say_what_an_agent_may_use() {
    let limits = "[loop]\nturns = 7\nminutes = 5\ndollars = 3\n";
    let repo = of_repo("test = \"just test\"").replace("claude", "claude: opus");

    let means = means(&format!("{limits}{repo}"), true, &saved(None)).await;

    let means = means.expect("means");
    let choice = &means.choice;
    assert_eq!(
        (choice.program, &*choice.allowed),
        (Program::Claude, &[Program::Claude][..])
    );
    assert_eq!(choice.model.as_deref(), Some("opus"));
    assert!(choice.services.is_empty() && choice.variables.is_empty());
    assert_eq!((means.turns, means.rules.step_seconds), (7, 5 * 60));
    assert_eq!(means.rules.micro_dollars, 3_000_000);
    assert_eq!(means.test.as_deref(), Some("just test"));
}

#[tokio::test(start_paused = true)]
async fn the_settings_of_now_say_what_a_pull_request_looks_like() {
    let work = saved(None);
    let of =
        async |settings: &str| in_settings(settings, true, async |now| now.pr(&work).await).await;
    let lines = "pr_title = \"{key} {title}\"\npr_template = \"docs/pr.md\"\npublic_story = true";
    let repo = of_repo(lines).replace("claude", "claude: opus");
    let expected = PrMeans {
        pattern: Some("{key} {title}".into()),
        template: Some("docs/pr.md".into()),
        public_story: true,
        model: Some("opus".into()),
        kind: String::new(),
    };
    assert_eq!(of(&repo).await, Ok(expected));
    assert_eq!(of(&of_repo("")).await, Ok(PrMeans::default()));

    // Another folder of the repo says no, or could if it weren't missing right now.
    let second = repo.replace("~/billing", "~/billing-2");
    let away = repo.replace("~/billing", "~/away");
    let silent = second.replace("public_story = true", "");
    for (other, tells) in [(second, true), (silent, false), (away, false)] {
        let both = of(&format!("{repo}{other}")).await.expect("means");
        assert_eq!(both.public_story, tells, "{other}");
    }
}

/// The type of the pull request follows it.
#[tokio::test(start_paused = true)]
async fn the_kind_of_a_story_is_known_from_the_board() {
    let office = Office::open(Plan::default()).await;
    let engine = &office.t.engine;
    let text = of_repo("").replace("~/billing", &office.home.path().display().to_string());
    let sources = Now::new(
        engine,
        Arc::new(move |_| Config::parse(&text, None).map_err(|_| "broken".to_string())),
    );
    let story = office
        .t
        .now()
        .stories
        .iter()
        .find(|it| it.key == key(STORY))
        .cloned();
    let ours = saved(office.t.now().account.clone());
    let means = sources.pr(&ours).await.expect("means");
    assert_eq!(means.kind, story.expect("a story").kind);
    let theirs = saved(Some(other_site()));
    assert_eq!(sources.pr(&theirs).await.expect("means").kind, "");
}

#[tokio::test(start_paused = true)]
async fn a_work_of_opencode_runs_in_opencode() {
    let model = "anthropic/claude-sonnet-5";
    let repo = of_repo("").replace("\"claude\"", &format!("\"claude\", \"opencode: {model}\""));
    let mut saved = saved(None);
    saved.beside.agent = Some("opencode".into());

    let choice = means(&repo, true, &saved).await.expect("means").choice;

    assert_eq!(choice.program, Program::OpenCode);
    assert_eq!(choice.allowed, [Program::OpenCode]);
    assert_eq!(choice.model.as_deref(), Some(model));
}

#[tokio::test(start_paused = true)]
async fn another_program_that_the_settings_allow_does_the_review() {
    let model = "anthropic/claude-sonnet-5";
    let repo = of_repo("").replace("\"claude\"", &format!("\"claude\", \"opencode: {model}\""));

    let means = means_for(Step::Review, &repo, true, &saved(None)).await;

    let choice = means.expect("means").choice;
    assert_eq!(choice.program, Program::OpenCode);
    assert_eq!(choice.allowed, [Program::OpenCode]);
    assert_eq!(choice.model.as_deref(), Some(model));

    // Its own program would be allowed.
    let unknown = repo + "reviewer = \"gemini\"\n";
    let unknown = unknown.replace("[\"claude\"", "[\"claude\", \"gemini\"");
    let refused = means_for(Step::Review, &unknown, true, &saved(None)).await;
    let refused = refused.expect_err("nobody else gets the code");
    assert!(refused.why.contains("\"reviewer\"") && !refused.again);
}

/// The user can have changed them hours after they handed the story over.
#[tokio::test(start_paused = true)]
async fn an_agent_that_the_settings_do_not_allow_any_more_gets_nothing() {
    let claude = saved(None);
    let copilot = of_repo("").replace("claude", "copilot");
    let refusal =
        "Your settings don't allow claude in shop/billing-api. Add it to \"agents\" there";
    assert_eq!(
        means(&copilot, true, &claude).await,
        failure(refusal, false)
    );

    let gone = "Your settings have no repo shop/billing-api any more, or its folder is missing. \
        Bring it back, or drop this work";
    assert_eq!(means("", true, &claude).await, failure(gone, false));

    let away = means(&of_repo(""), false, &claude)
        .await
        .expect_err("no folder");
    assert!(away.why.contains("Connect its disk"), "{away:?}");
    assert!(away.again);

    let broken = means("agents = 1", true, &claude)
        .await
        .expect_err("broken");
    assert!(broken.why.contains("line 1") && broken.again, "{broken:?}");

    let mut nobody = saved(None);
    nobody.beside.agent = None;
    let text = "Nobody knows which agent has this work. Drop it, and hand the story over again";
    assert_eq!(
        means(&of_repo(""), true, &nobody).await,
        failure(text, false)
    );
}

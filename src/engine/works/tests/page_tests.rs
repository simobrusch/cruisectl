//! What somebody sees who opens a work.

use super::*;
use crate::engine::works::page::how_ended;

const TESTS_BLOCKED: &str = "It wanted to reach example.com";

async fn office(plan: Plan, turns: impl IntoIterator<Item = Turn>) -> (Stage, WorkId) {
    let stage = Stage::with_team(plan, settings(), Some(Team::new(turns)));
    stage.start().await;
    let id = stage.works.add(new_work(1)).await.expect("add");
    (stage, id)
}

fn plan() -> Plan {
    Plan {
        message: Some("PAY-1 Pay by card".into()),
        ..Plan::default()
    }
}

async fn page(stage: &Stage, id: WorkId) -> WorkPage {
    stage.works.page(id).await.expect("a page")
}

fn red() -> Plan {
    Plan {
        tests_want: Some("+repair".into()),
        ..plan()
    }
}

fn four_turns() -> [Turn; 4] {
    [
        Turn::plans(),
        Turn::builds("+a"),
        Turn::builds("+b"),
        Turn::builds("+c"),
    ]
}

/// The steps with how they ended.
fn steps(page: &WorkPage) -> Vec<(Step, String)> {
    let how = |step: &PastStep| match step.end.as_ref().map(|end| &end.how) {
        None => "open".into(),
        Some(HowEnded::Done) => "done".into(),
        Some(HowEnded::Found(text) | HowEnded::Failed(text)) => text.clone(),
        Some(HowEnded::Unknown) => "unknown".into(),
    };
    page.steps
        .iter()
        .map(|step| (step.step, how(step)))
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_work_shows_its_steps_its_plan_and_its_story() {
    let (stage, id) = office(plan(), [Turn::plans(), Turn::builds("+form")]).await;
    stage.until_held(id).await;

    let page = page(&stage, id).await;

    assert_eq!(page.title.as_deref(), Some("Pay by card"));
    assert_eq!(page.story_changed, None);
    assert_eq!(page.unread, Vec::<String>::new());
    // A push is looked for first, which is no step for the user.
    let seen = steps(&page);
    let done = |step| (step, "done".to_owned());
    assert_eq!(
        seen[..8],
        [
            Step::Folder,
            Step::Readiness,
            Step::Plan,
            Step::Build,
            Step::Test,
            Step::Commit,
            Step::Inspect,
            Step::Push
        ]
        .map(done)
    );
    // It can't be done yet, and the question to the user says so.
    assert_eq!(seen[8..], [(Step::Open, "open".to_owned())]);
    let plan = page.plan.expect("a plan");
    assert!(plan.text.starts_with("Steps\n1. Add a form\n2. Send it"));
    assert!(!plan.is_old);
    let tests = page.tests.expect("tests");
    assert_eq!(tests.command.as_deref(), Some("just test"));
    assert_eq!(tests.how, TestsEnd::Passed);
}

/// The question itself has no room for it, and without it nobody knows what to allow.
#[tokio::test(start_paused = true)]
async fn red_tests_show_what_was_blocked_and_how_they_ended() {
    let (stage, id) = office(red(), four_turns()).await;
    assert_eq!(stage.until_held(id).await, Hold::Needs(Need::TestsRed));

    let page = page(&stage, id).await;

    let tests = page.tests.as_ref().expect("tests");
    assert_eq!(tests.how, TestsEnd::Code(101));
    assert_eq!(tests.blocked, [TESTS_BLOCKED]);
    assert!(!tests.output.is_empty());
    let red = steps(&page)
        .into_iter()
        .filter(|(step, _)| *step == Step::Test);
    let red: Vec<_> = red.map(|(_, how)| how).collect();
    assert_eq!(red, ["the tests failed"; 3]);
}

#[tokio::test(start_paused = true)]
async fn tests_that_took_too_long_say_so() {
    let (stage, id) = office(red(), four_turns()).await;
    stage.until_held(id).await;
    stage.damage(r#"UPDATE proofs SET json = replace(json, '_time_up":false', '_time_up":true')"#);

    let page = page(&stage, id).await;

    assert_eq!(page.tests.expect("tests").how, TestsEnd::TimeUp);
}

#[tokio::test(start_paused = true)]
async fn a_step_that_runs_has_no_end_yet() {
    let (stage, id) = office(plan(), [Turn::plans()]).await;
    stage.until_step(id, Step::Plan).await;

    let page = page(&stage, id).await;

    let seen = steps(&page);
    assert_eq!(seen.last(), Some(&(Step::Plan, "open".into())));
    assert_eq!((page.plan.is_none(), page.tests.is_none()), (true, true));
}

#[tokio::test(start_paused = true)]
async fn a_plan_from_before_the_last_change_of_the_story_is_old() {
    let (stage, id) = office(plan(), [Turn::plans(), Turn::builds("+form")]).await;
    stage.until_step(id, Step::Build).await;
    let team = stage.team.as_ref().expect("a team");
    team.change_story(|story| story.title = "Pay by bill".into());
    stage.until_held(id).await;

    let page = page(&stage, id).await;

    assert!(page.story_changed.is_some());
    assert!(page.plan.expect("a plan").is_old);
}

/// Otherwise it would look as if there had been nothing.
#[tokio::test(start_paused = true)]
async fn what_cannot_be_read_is_named() {
    let (stage, id) = office(red(), four_turns()).await;
    stage.until_held(id).await;
    stage.damage("UPDATE proofs SET json = '{\"id\":\"tests\",\"version\":9,\"json\":{}}'");
    stage.damage(
        "INSERT INTO work_steps (work, step, part, json)
         SELECT work, '00000001-0000-4000-8000-000000000000', part, '?'
         FROM work_steps WHERE seq = 1",
    );

    let page = page(&stage, id).await;

    assert!(page.tests.is_none());
    assert_eq!(
        page.unread,
        [
            "Could not read 1 entry about a step, so it was skipped.",
            "What the last run of the tests said can't be read any more.",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn nobody_opens_a_work_that_is_gone() {
    let (stage, _) = office(plan(), []).await;

    let gone = stage.works.page(WorkId(Uuid::nil())).await;

    assert_eq!(gone, Err("This work isn't there any more.".into()));
}

/// A name from outside could move the cursor or hide what it says.
#[tokio::test(start_paused = true)]
async fn the_texts_of_a_page_are_safe_to_show() {
    let plan = Plan {
        blocked: Some("evil\u{1b}[2J.com".into()),
        ..red()
    };
    let (stage, id) = office(plan, four_turns()).await;
    stage.until_held(id).await;
    stage.damage(
        r"INSERT INTO work_steps (work, step, part, json)
          SELECT work, '00000001-0000-4000-8000-000000000000', part,
              json_set(replace(json, 'Add a form', 'Add\u001b[2J'),
                  '$.step', '00000001-0000-4000-8000-000000000000')
          FROM work_steps WHERE json LIKE '%Add a form%'",
    );

    let page = page(&stage, id).await;

    let plan = &page.plan.as_ref().expect("a plan").text;
    assert!(plan.contains("[2J"), "{plan}");
    let json = serde_json::to_string(&page).expect("json");
    assert!(!json.contains("\\u001b"), "{json}");
}

/// A work that fails again and again must not become too large to show.
#[tokio::test(start_paused = true)]
async fn only_the_newest_steps_of_a_long_work_are_shown() {
    let (stage, id) = office(red(), four_turns()).await;
    stage.until_held(id).await;
    stage.damage(
        "WITH RECURSIVE many(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM many WHERE n < 300)
         INSERT INTO work_steps (work, step, part, json)
         SELECT work, printf('%08d-0000-4000-8000-000000000000', n), part,
             json_set(json, '$.step', printf('%08d-0000-4000-8000-000000000000', n))
         FROM work_steps, many WHERE seq = 1",
    );
    let all = {
        let store = stage.store.lock().expect("the store");
        let lines = store.work_steps(id).expect("load").items;
        let began = |line: &&StepLine| matches!(line.part, StepPart::Began(_));
        lines.iter().filter(began).count()
    };

    let page = page(&stage, id).await;

    assert_eq!(page.steps.len(), 100);
    assert_eq!(page.earlier, all - 100);
}

#[tokio::test(start_paused = true)]
async fn a_page_names_the_work_folder() {
    let (stage, id) = office(red(), four_turns()).await;
    stage.until_held(id).await;
    let seen = page(&stage, id).await;
    assert_eq!(
        (seen.folder.as_deref(), seen.is_folder_unread),
        (Some("work/feat/pay-1"), false)
    );
    assert_eq!(seen.unread, Vec::<String>::new());
}

/// It must neither look as if there was none, nor hold up the rest of the page.
#[tokio::test(start_paused = true)]
async fn a_folder_that_nobody_can_look_for_is_not_called_gone() {
    for (time, why) in [
        (Duration::ZERO, "Nobody could look for its work folder: "),
        (Duration::from_secs(9 * 60), "the disk takes too long."),
    ] {
        let plan = Plan {
            hides_folder_for: Some(time),
            ..red()
        };
        let (stage, id) = office(plan, four_turns()).await;
        stage.until_held(id).await;
        let seen = page(&stage, id).await;
        assert_eq!((seen.folder, seen.is_folder_unread), (None, true));
        assert!(seen.unread[0].contains(why), "{:?}", seen.unread);
        assert!(seen.tests.is_some());
    }
}

/// An agent can write as much as it likes.
#[tokio::test(start_paused = true)]
async fn of_a_long_plan_the_start_is_shown() {
    let (stage, id) = office(plan(), [Turn::plans(), Turn::builds("+form")]).await;
    stage.until_held(id).await;
    stage.damage(
        "INSERT INTO work_steps (work, step, part, json)
         SELECT work, '00000001-0000-4000-8000-000000000000', part,
             json_set(replace(json, 'Add a form', 'Add ' || printf('%.*c', 99000, 'x')),
                 '$.step', '00000001-0000-4000-8000-000000000000')
         FROM work_steps WHERE json LIKE '%Add a form%'",
    );
    let text = page(&stage, id).await.plan.expect("a plan").text;
    assert!(text.starts_with("Steps\n1. Add xxx"), "{}", &text[..40]);
    assert_eq!(text.chars().count(), 64 * 1024 + 1);
    assert!(text.ends_with('…'));
}

/// What went wrong is at the end.
#[tokio::test(start_paused = true)]
async fn of_a_long_output_the_end_is_shown() {
    let (stage, id) = office(red(), four_turns()).await;
    stage.until_held(id).await;
    stage.damage(
        "UPDATE proofs SET json =
         replace(json, 'the form is missing', printf('%.*c', 99000, 'x') || 'the end')",
    );
    let output = page(&stage, id).await.tests.expect("tests").output;
    assert!(output.ends_with("xthe end"), "{} bytes", output.len());
    assert_eq!(output.len(), 64 * 1024);
}

/// "Done" would sound as if the story was fine.
#[test]
fn a_check_of_the_story_says_how_it_ended() {
    let judged = |readiness: Readiness| Yield::Judged(readiness.into());
    let why = || "Nobody says who pays.".into();
    let found = |text: &str| HowEnded::Found(text.into());
    for (what, expected) in [
        (judged(Readiness::Ready), HowEnded::Done),
        (
            judged(Readiness::Unclear(why())),
            found("the story isn't clear enough"),
        ),
        (
            judged(Readiness::TooBig(why())),
            found("the story is too big"),
        ),
        (judged(Readiness::Unknown), HowEnded::Unknown),
        (
            Yield::NotJudged("no \u{1b}answer".into()),
            HowEnded::Failed("no answer".into()),
        ),
        (
            Yield::Outdated,
            found("the story has changed since its check"),
        ),
    ] {
        let how = how_ended(StepResult::Said(StepEnd::Done(what.clone())));
        assert!(how == expected, "{what:?}");
    }
}

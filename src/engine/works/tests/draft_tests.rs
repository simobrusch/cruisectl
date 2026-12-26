//! What a work pushes and writes into its pull request, with the words of real works.

use serde_json::{Value, json};

use super::story_tests::failed_check;
use super::world::weak_change;
use super::*;
use crate::domain::fixtures::pr_id;
use crate::domain::{Fingerprint, JiraAccount, samples};
use crate::ports::NamedTemplate;
use crate::secrets::Secret;
use crate::store::ToldStory;

pub(super) const TITLE: &str = "Pay by card";
const PAGE: &str = "https://shop.atlassian.net/browse/PAY-1";
const NOT_YET: &str = "This version of cruisectl can't do that yet";

/// A plan in which the commits have this message.
pub(super) fn with_message(message: &str) -> Plan {
    Plan {
        message: Some(message.into()),
        ..Plan::default()
    }
}

pub(super) fn says(pull_request: &Value) -> Turn {
    let answer = json!({ "pull_request": pull_request, "cannot": null });
    Turn {
        adds: "+form",
        ..Turn::answers(answer)
    }
}

/// Words of an agent that did as it was told.
pub(super) fn usual() -> Value {
    json!({
        "title": "Add a form for cards",
        "summary": "The form sends the number of the card.",
        "sections": [{ "heading": "Why", "text": "Nobody could pay." }],
    })
}

/// The pull request that a work opens after this turn of its agent.
pub(super) async fn opened(plan: Plan, turn: Turn, change: impl FnOnce(&Team)) -> FakePr {
    let team = Team::new([Turn::plans(), turn]);
    change(&team);
    let stage = Stage::with_team(plan, settings(), Some(team));
    stage.start().await;
    let mut new = new_work(1);
    new.beside.agent = Some("claude".into());
    new.beside.account = Some(JiraAccount {
        site: "shop.atlassian.net".into(),
        email: "alex@example.com".into(),
        board: 1,
    });
    let id = stage.works.add(new).await.expect("add");
    let hold = stage.until_held(id).await;
    // What comes after the pull request is part of a later version.
    let need = Need::StepFailed {
        step: Step::AskCopilot,
        why: NOT_YET.into(),
    };
    assert_eq!(hold, Hold::Needs(need));
    let truth = stage.world.truth();
    assert_eq!(truth.deeds, ["push start+form", "Open"]);
    truth.prs[0].clone()
}

#[tokio::test(start_paused = true)]
async fn a_draft_tells_colleagues_what_happened() {
    let plan = Plan {
        template: Some("## Why\n\n## How to test\n\n- [ ] Tested\n".into()),
        ..with_message("PAY-1 Pay by card")
    };
    let pr = opened(plan, says(&usual()), |team| {
        team.pr.lock().expect("means").model = Some("opus".into());
    })
    .await;

    assert_eq!(pr.title, "PAY-1 Pay by card");
    let expected = format!(
        "\
## Why

Nobody could pay.

## How to test

- [ ] Tested

<!-- cruisectl:start If you change this part, cruisectl stops updating it. -->

---

Story: [PAY-1]({PAGE})

Written by `claude` with `opus`, started by `alex` in cruisectl.

The agent has filled in the template of this repository, except for `How to test`. The boxes are \
for a person to tick.

### Checked at commit `{}`

* The tests passed on the computer of the person who started the agent.
* No other agent has reviewed it yet.

### What the agent says

These are its own words, which cruisectl can't check.

The form sends the number of the card.

<!-- cruisectl:end -->
",
        commit_in(&pr.body)
    );
    assert_eq!(pr.body, expected);
}

/// As the text names it, since the made-up IDs of commits have no fixed form.
fn commit_in(body: &str) -> &str {
    let after = body.split_once("Checked at commit `").expect("a commit").1;
    after.split_once('`').expect("an end").0
}

/// Everybody can read it, and nobody can take it back.
#[tokio::test(start_paused = true)]
async fn a_public_repo_hears_nothing_about_the_story() {
    let leaks = json!({
        "title": "feat: Pay by card (PAY-1)",
        "summary": format!("This does pay by CARD, see {PAGE} for more."),
        "sections": [{ "heading": "Why", "text": format!("Pay  by card: {PAGE}") }],
    });
    let template = Some("## Why\n".to_string());
    let public = Plan {
        is_public: true,
        template: template.clone(),
        ..with_message("Change by an agent")
    };
    let pr = opened(public.clone(), says(&leaks), |_| {}).await;

    assert_eq!(pr.title, "Change by an agent");
    assert!(pr.body.contains("Story: `PAY-1`\n"), "{}", pr.body);
    let small = pr.body.to_lowercase();
    for word in ["atlassian", "pay by card", "pay  by card", "browse"] {
        assert!(!small.contains(word), "{word} is in:\n{}", pr.body);
    }

    // A name of its own is fine.
    let named = Plan {
        message: Some("Add a form for cards".into()),
        ..public.clone()
    };
    let pr = opened(named, says(&usual()), |_| {}).await;
    assert_eq!(pr.title, "Add a form for cards");

    // The user can allow it.
    let allowed = Plan {
        message: Some("PAY-1 Pay by card".into()),
        ..public
    };
    let pr = opened(allowed, says(&leaks), |team| {
        team.pr.lock().expect("means").public_story = true;
    })
    .await;
    assert_eq!(pr.title, format!("PAY-1 {TITLE}"));
    assert!(pr.body.contains(&format!("Story: [PAY-1]({PAGE})")));
}

/// Nobody can take a commit back either, and it comes before the pull request.
#[tokio::test(start_paused = true)]
async fn a_commit_in_a_repo_that_nobody_could_look_at_counts_as_public() {
    let plan = Plan {
        hides_repo: true,
        ..with_message("Add a form for cards")
    };
    let team = Team::new([Turn::plans(), says(&usual())]);
    let stage = Stage::with_team(plan, settings(), Some(team));
    stage.start().await;
    let id = stage.works.add(new_work(1)).await.expect("add");

    // The message is right, or the made-up folder would have panicked. Without a look at
    // the repo, nobody knows either whose login this is.
    let hold = stage.until_held(id).await;

    let Hold::Needs(Need::StepFailed { step, why }) = hold else {
        panic!("{hold:?}");
    };
    assert_eq!((step, &*why), (Step::Push, "Not found"));
    assert_eq!(stage.world.truth().deeds, Vec::<String>::new());
}

/// The whole description, whoever has put it in there.
#[tokio::test(start_paused = true)]
async fn nothing_of_this_computer_gets_into_the_texts() {
    let words = "Look at /home/alex/works/feat/pay-1/src/pay.rs, at /home/alex, at \
        -I/home/alex/include, and at /home/alex/temp/12ab34cd~56ef78ab/src/lib.rs with hunter22.";
    let leaks = json!({
        "title": "Read /home/alex/works/feat/pay-1/src/pay.rs with hunter22",
        "summary": words,
        "sections": [{ "heading": "Why", "text": words }],
    });
    let plan = Plan {
        is_public: true,
        template: Some("## Why\n".into()),
        ..with_message("Read src/pay.rs with ***")
    };
    let pr = opened(plan, says(&leaks), |team| {
        team.hidden.add(vec![Secret::new("hunter22")]);
    })
    .await;

    assert_eq!(pr.title, "Read src/pay.rs with ***");
    for word in ["/home", "hunter22", "12ab34cd", "works/feat"] {
        assert!(!pr.body.contains(word), "{word} is in:\n{}", pr.body);
    }
    assert_eq!(pr.body.matches("src/pay.rs").count(), 2, "{}", pr.body);
}

/// Our part for this work, which has a pull request in a public repo.
async fn part_of(change: impl FnOnce(&mut SavedWork)) -> String {
    let plan = Plan {
        is_public: true,
        ..Plan::default()
    };
    let team = Team::new([]);
    team.hidden.add(vec![Secret::new("hunter22")]);
    let stage = Stage::with_team(plan, settings(), Some(team));
    let (mut saved, mut record) = failed_check();
    record.step = Step::Describe;
    record.before.head = Some(Sha("c1".into()));
    saved.work.pr = Some(pr_id(1));
    saved.beside.told = Some(ToldStory {
        title: TITLE.into(),
        print: Fingerprint::of_details(&samples::details()),
        changed: None,
        other_titles: Vec::new(),
        texts: Vec::new(),
    });
    change(&mut saved);
    match stage.words().deed(&saved, &record).await {
        Ok(LoopDeed::Describe { part, .. }) => part,
        _ => panic!("no text"),
    }
}

/// Our part, for a weakened check that the user has accepted with this reason.
async fn part_with(reason: &str) -> String {
    part_of(|saved| {
        let WeakChange::Check(weak) = weak_change("w1") else {
            panic!("a check");
        };
        let change = WeakChange::Check(Weakened {
            was: "let password = \"hunter22\";".into(),
            ..weak
        });
        let agreed = Some(Agreed {
            reason: reason.into(),
            at: fixtures::at(1),
        });
        saved.beside.weakened = Some(vec![SeenChange { change, agreed }]);
    })
    .await
}

#[tokio::test(start_paused = true)]
async fn the_reason_for_a_weakened_check_tells_nothing_private() {
    let part = part_with("Pay by card needs it, see /home/alex/notes.md.").await;
    assert!(
        part.contains("the story needs it, see ~/notes.md."),
        "{part}"
    );
    assert!(part.contains("let password = \"***\";"), "{part}");

    let part = part_with("Pay by ca<b></b>rd needs it.").await;
    let left_out = "Accepted because: `(left out, since it tells something that isn't public)`";
    assert!(part.contains(left_out), "{part}");
}

/// Colleagues could think that nobody has looked at it, or that all is fine.
#[tokio::test(start_paused = true)]
async fn a_review_that_nobody_could_read_is_not_called_missing() {
    let missing = "No other agent has reviewed it yet.";
    let part = part_of(|_| {}).await;
    assert!(part.contains(missing), "{part}");
    let part = part_of(|saved| saved.work.reviewed = Some(Sha("c1".into()))).await;
    assert!(!part.contains(missing), "{part}");
    let unknown = "cruisectl doesn't know whether another agent has reviewed it.";
    assert!(part.contains(unknown), "{part}");
}

/// A title that a check of the repo would refuse is of no use.
#[tokio::test(start_paused = true)]
async fn title_and_commit_follow_the_habit_of_the_repo() {
    let plan = Plan {
        titles: vec!["fix: round totals".into(); 10],
        ..with_message("fix: pay by card")
    };
    let pr = opened(plan, says(&usual()), |team| {
        team.pr.lock().expect("means").kind = "Bug".into();
    })
    .await;
    assert_eq!(pr.title, "fix: pay by card");
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_says_nothing_leaves_the_template_empty() {
    let plan = Plan {
        template: Some("## Why\n".into()),
        ..with_message("PAY-1 Pay by card")
    };
    let pr = opened(plan, Turn::builds("+form"), |_| {}).await;
    assert!(pr.body.starts_with("## Why\n"), "{}", pr.body);
    let empty = "Nobody has filled in the template of this repository yet.";
    assert!(pr.body.contains(empty), "{}", pr.body);
    assert!(!pr.body.contains("What the agent says"), "{}", pr.body);
}

#[tokio::test(start_paused = true)]
async fn a_repo_without_a_template_gets_the_one_of_its_owner() {
    let one = |name: &str, text: Option<&str>| NamedTemplate {
        name: name.into(),
        text: text.map(Into::into),
    };
    let ours = one("pull_request_template.md", Some("## Why\n"));
    let more = [
        one(".github/PULL_REQUEST_TEMPLATE/a.md", Some("## A\n")),
        one(".github/PULL_REQUEST_TEMPLATE/b.md", Some("## B\n")),
    ];
    let hidden = one("pull_request_template.md", None);
    for (own, owner_templates, start) in [
        (None, vec![ours.clone()], "## Why\n\nNobody could pay."),
        (Some("## Mine\n"), vec![ours], "## Mine\n"),
        (None, more.into(), "<!-- cruisectl:start"),
        (None, vec![hidden], "<!-- cruisectl:start"),
    ] {
        let plan = Plan {
            template: own.map(Into::into),
            owner_templates,
            ..with_message("PAY-1 Pay by card")
        };
        let pr = opened(plan, says(&usual()), |_| {}).await;
        assert!(pr.body.starts_with(start), "{}", pr.body);
    }
}

#[tokio::test(start_paused = true)]
async fn an_agent_hears_which_headings_there_are() {
    let plan = Plan {
        template: Some("## Why\n\n## How to test\n".into()),
        ..with_message("PAY-1 Pay by card")
    };
    let team = Team::new([Turn::plans(), says(&usual())]);
    let stage = Stage::with_team(plan, settings(), Some(team.clone()));
    stage.start().await;
    let id = stage.works.add(new_work(1)).await.expect("add");
    stage.until_held(id).await;

    let jobs = team.jobs();
    assert_eq!(jobs[0].data.get("template_headings"), None);
    let headings = &jobs[1].data["template_headings"];
    assert_eq!(*headings, json!(["Why", "How to test"]));
    for words in ["`pull_request`", "never name the story"] {
        assert!(jobs[1].instructions.contains(words));
    }
    assert!(!jobs[1].instructions.contains("How to test"));
}

/// Git would push with a login of its own, but the work may not go on as somebody else.
#[tokio::test(start_paused = true)]
async fn nothing_is_pushed_under_another_login() {
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::Commit).await;
    stage.world.truth().plan.has_other_login = true;

    let hold = stage.until_held(ids[0]).await;

    let Hold::Needs(Need::StepFailed { step, why }) = hold else {
        panic!("{hold:?}");
    };
    assert_eq!(step, Step::Push);
    let expected = "you are logged in to GitHub as alex now, and somebody else started this. Log \
        in as before";
    assert_eq!(why, expected);
    assert_eq!(stage.world.truth().deeds, Vec::<String>::new());

    stage.world.truth().plan.has_other_login = false;
    stage.wish(ids[0], Wish::Go).await;
    stage.until_phase(ids[0], Phase::Clean).await;
}

/// What the log says about the steps that changed the description.
pub(super) fn told(stage: &Stage, id: WorkId) -> Vec<Yield> {
    told_by(stage, id, Step::Describe)
}

/// The same for all steps of another kind.
pub(super) fn told_by(stage: &Stage, id: WorkId, kind: Step) -> Vec<Yield> {
    let steps = stage.steps(id);
    let is_one = |step: Uuid| {
        steps.iter().any(|line| {
            matches!(&line.part, StepPart::Began(record)
                if record.id == step && record.step == kind)
        })
    };
    let ends = steps.iter().filter(|line| is_one(line.step));
    let ends = ends.filter_map(|line| match &line.part {
        StepPart::Ended { result, .. } => match result {
            StepResult::Said(StepEnd::Done(done)) | StepResult::Seen(done) => Some(done.clone()),
            StepResult::Said(end) => panic!("{end:?}"),
            // The next one did it.
            _ => None,
        },
        StepPart::Began(_) => None,
    });
    ends.collect()
}

pub(super) fn is_noted(done: &Yield, part: &str) -> bool {
    matches!(done, Yield::Noted(words) if words.contains(part))
}

/// GitHub can't refuse it, so the user has to hear that a change can be gone.
#[tokio::test(start_paused = true)]
async fn a_change_at_the_same_moment_reaches_the_user() {
    for loses_answer in [false, true] {
        let plan = Plan {
            has_busy_colleague: true,
            ..Plan::default()
        };
        let (stage, ids) = Stage::with(plan, settings(), 1).await;
        stage.until_step(ids[0], Step::Describe).await;
        stage.world.truth().plan.loses_answer = loses_answer;
        stage.until_phase(ids[0], Phase::Clean).await;

        let told = told(&stage, ids[0]);
        assert_eq!(told.len(), 2);
        assert!(is_noted(&told[0], "that change would be gone"), "{told:?}");
    }
}

/// It isn't asked about, since nobody has to do anything.
#[tokio::test(start_paused = true)]
async fn a_part_that_a_person_has_changed_stays_as_it_is() {
    let plan = Plan {
        has_editors: true,
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(plan, settings(), 1).await;
    stage.until_step(ids[0], Step::Describe).await;
    let ours = {
        let part = &mut stage.world.truth().prs[0].part;
        part.replace("Mine now.".into())
    };

    stage.until_phase(ids[0], Phase::Clean).await;

    let told_first = told(&stage, ids[0]);
    assert_eq!(told_first.len(), 2);
    for told in &told_first {
        assert!(is_noted(told, "Somebody changed it."), "{told:?}");
    }
    let part = stage.world.truth().prs[0].part.clone();
    assert_eq!(part.as_deref(), Some("Mine now."));

    // With the old text, cruisectl goes on to update it.
    stage.world.truth().prs[0].part = ours;
    stage.wish(ids[0], Wish::SendBack("More".into())).await;
    stage.until_step(ids[0], Step::Describe).await;
    stage.until_phase(ids[0], Phase::Clean).await;
    let part = stage.world.truth().prs[0].part.clone();
    assert!(part.expect("a part").starts_with("clean: "));
}

/// A text that nobody has sent yet can't have arrived.
#[tokio::test(start_paused = true)]
async fn a_first_text_is_not_looked_for() {
    let plan = Plan {
        // Any look would get this answer.
        bad_look: Some(PortError::Refused("Nobody should look.".into())),
        ..Plan::default()
    };
    let (stage, ids) = Stage::with(Plan::default(), settings(), 1).await;
    stage.until_step(ids[0], Step::AskCopilot).await;
    stage.world.truth().plan.bad_look = plan.bad_look;

    stage.until_phase(ids[0], Phase::Clean).await;

    assert!(stage.world.truth().plan.bad_look.is_some());
}

/// If the answer to the last text got lost, the next one still replaces the right part.
#[tokio::test(start_paused = true)]
async fn after_an_unclear_text_the_next_one_replaces_it() {
    for arrives in [true, false] {
        let plan = Plan {
            has_editors: true,
            ..Plan::default()
        };
        let (mut stage, ids) = Stage::with(plan, settings(), 1).await;
        stage.until_step(ids[0], Step::Describe).await;
        {
            let mut truth = stage.world.truth();
            truth.plan.loses_answer = arrives;
            truth.plan.is_offline = !arrives;
        }
        sleep(SHORT * 10).await;
        // The work is told to stop while nobody knows what became of it.
        stage.world.truth().plan.is_offline = true;
        let hold = stage.until_held(ids[0]).await;
        assert_eq!(hold, Hold::Needs(Need::WaitedTooLong(Why::StepUnclear)));
        stage.restart().await;

        stage.world.truth().plan.is_offline = false;
        stage.wish(ids[0], Wish::Go).await;
        stage.until_phase(ids[0], Phase::Clean).await;

        let told = told(&stage, ids[0]);
        assert!(told.iter().all(|told| *told == Yield::Nothing), "{told:?}");
    }
}

//! New pull requests.

use crossterm::event::KeyCode;
use cruisectl::domain::*;
use cruisectl::protocol::ToEngine;
use cruisectl::ui::app::Effect;

use super::detail_support::*;
use super::support::*;

/// In the demo, it is on GitHub and has no pull request.
const PUSHED: &str = "PAY-151-rate-limit";
const TEMPLATE: &str = "## Why\n\n## How to test";

/// One run of that branch, so that the form can find it.
fn with_run() -> Snapshot {
    with(|s| {
        let run = Run {
            repo: REPO.into(),
            branch: PUSHED.into(),
            pr: None,
            ..run_of(77, RunState::Passed, "feed", 3)
        };
        s.runs.push(run);
    })
}

fn form(s: Snapshot, item: ItemRef) -> Ui {
    let mut ui = detail(s, item);
    assert_eq!(ui.command(":pr"), []);
    ui
}

fn gives(ui: &mut Ui, change: impl Fn(&mut NewPr)) {
    ui.read_changed(|content| {
        if let Content::NewPr(plan) = content {
            change(plan);
        }
    });
}

/// The form with the texts for [`PUSHED`].
fn texts(change: impl Fn(&mut NewPr)) -> Ui {
    let mut ui = form(with_run(), story(151));
    ui.key(ENTER);
    gives(&mut ui, change);
    ui
}

fn sent(effects: &[Effect]) -> Deed {
    match effects {
        [
            Effect::Send(ToEngine::Do {
                errand,
                consent: Consent::None,
                ..
            }),
        ] => errand.deed.clone(),
        other => panic!("{other:?}"),
    }
}

fn open(title: &str, body: &str, draft: bool) -> Deed {
    Deed::Open {
        repo: REPO.into(),
        branch: PUSHED.into(),
        base: "main".into(),
        title: title.into(),
        body: body.into(),
        draft,
    }
}

#[track_caller]
fn shows(ui: &Ui, texts: &[&str]) {
    for text in texts {
        assert!(ui.shows(text), "{text}\n{}", ui.text());
    }
}

#[test]
fn a_draft_is_opened_with_the_template_of_the_repo() {
    let mut ui = texts(|_| {});
    insta::assert_snapshot!(ui.text());
    let expected = open("PAY-151 rate limit", TEMPLATE, true);
    assert_eq!(sent(&ui.ctrl('s')), expected);
}

#[test]
fn the_branch_of_the_story_is_found() {
    let mut ui = form(with_run(), story(151));
    shows(
        &ui,
        &["In shop/billing-api.", &format!("Branch > {PUSHED}")],
    );
    // One with a pull request needs none.
    ui.key(ESC);
    let ui = form(snapshot(), story(133));
    assert!(!ui.shows("Branch > PAY-133"), "{}", ui.text());
}

#[test]
fn everything_can_be_changed() {
    let mut ui = texts(|_| {});
    ui.keys("er");
    ui.key(KeyCode::Tab);
    ui.key(KeyCode::Tab);
    ui.click("Ready for review");
    ui.key(KeyCode::Tab);
    ui.keys("New");
    let effects = ui.ctrl('s');
    let Deed::Open {
        title, body, draft, ..
    } = sent(&effects)
    else {
        panic!("{effects:?}");
    };
    assert_eq!((title.as_str(), draft), ("PAY-151 rate limiter", false));
    assert!(body.contains("New"), "{body}");
}

/// Also if it has the same text as the field above.
#[test]
fn a_click_goes_into_the_field_below_the_pointer() {
    let mut ui = texts(|plan| {
        plan.title = "main".into();
        plan.base = "main".into();
    });
    let (column, row) = ui.places_of("main").pop().expect("the second field");
    ui.mouse(LEFT, (column + 4, row));
    ui.keys("-2");
    shows(&ui, &["> main-2"]);
    let effects = ui.ctrl('s');
    let Deed::Open { title, base, .. } = sent(&effects) else {
        panic!("{effects:?}");
    };
    assert_eq!((title.as_str(), base.as_str()), ("main", "main-2"));
}

#[test]
fn without_a_commit_the_story_names_it() {
    let ui = texts(|plan| plan.title = String::new());
    shows(&ui, &["Title > PAY-151 "]);
}

#[test]
fn what_can_not_be_opened_says_why() {
    let mut ui = form(with_run(), story(151));
    ui.key(ENTER);
    gives(&mut ui, |plan| plan.head = None);
    shows(&ui, &["isn't on GitHub. Push it first."]);
    assert!(!ui.shows("Title >"), "{}", ui.text());

    let mut ui = form(with_run(), story(151));
    ui.key(ENTER);
    gives(&mut ui, |plan| plan.existing = Some(pr_id(12)));
    shows(
        &ui,
        &["shop/billing-api#12 is open for this branch already."],
    );
    assert_eq!(ui.ctrl('s'), []);

    // Somebody else was faster.
    let mut ui = texts(|_| {});
    let at = now() + jiff::SignedDuration::from_secs(21);
    let (ask, at) = ui.looks_for(at).expect("a question");
    let mut content = wait(cruisectl::demo::ports(now()).github.look(&at)).expect("an answer");
    if let Content::NewPr(plan) = &mut content {
        plan.existing = Some(pr_id(12));
    }
    let answer = Ok(Box::new(content));
    let answer = cruisectl::protocol::ToUi::Look { ask, at, answer };
    ui.app.on_message(answer);
    assert_eq!(ui.ctrl('s'), []);
    shows(&ui, &["Title >", "is open for this branch already."]);
}

#[test]
fn a_repo_and_a_branch_can_be_chosen() {
    let mut ui = form(snapshot(), story(151));
    shows(&ui, &["Choose the repo."]);
    ui.click(REPO);
    assert_eq!(ui.key(ENTER), []);
    shows(&ui, &["Type the name of a branch first."]);
    ui.keys(PUSHED);
    ui.key(ENTER);
    ui.read();
    shows(&ui, &["Title >"]);
}

#[test]
fn nothing_goes_out_without_a_title_or_into_itself() {
    let mut ui = texts(|_| {});
    ui.ctrl('u');
    assert_eq!(ui.ctrl('s'), []);
    shows(&ui, &["Write a title first."]);
    ui.keys("Limit");
    ui.key(KeyCode::Tab);
    ui.ctrl('u');
    ui.keys(PUSHED);
    assert_eq!(ui.ctrl('s'), []);
    shows(&ui, &["A branch can't go into itself."]);
}

#[test]
fn texts_that_were_kept_come_back() {
    let deed = open("Mine", "And this.", false);
    let kept = KeptText {
        notes: Vec::new(),
        id: uuid::Uuid::from_u128(1),
        me: snapshot().github_me.map(|me| me.id),
        deed: deed.clone(),
        at: now(),
    };
    let data = with(|s| s.texts.push(kept));
    let mut ui = form(data, story(151));
    shows(&ui, &[&format!("Branch > {PUSHED}")]);
    ui.key(ENTER);
    ui.read();
    assert_eq!(sent(&ui.ctrl('s')), deed);
}

#[test]
fn leaving_asks_only_about_own_texts() {
    let mut ui = texts(|_| {});
    ui.key(ESC);
    assert!(!ui.shows("Throw your text away?"), "{}", ui.text());
    let mut ui = texts(|_| {});
    ui.keys("!");
    ui.key(ESC);
    shows(&ui, &["Throw your text away?"]);
}

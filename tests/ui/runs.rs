//! Runs are started, started again and cancelled.

use crossterm::event::KeyCode;
use cruisectl::domain::*;
use cruisectl::protocol::{ActionOutcome, ToEngine, ToUi};
use cruisectl::ui::app::Effect;
use jiff::{SignedDuration, Timestamp};

use super::detail_support::*;
use super::lists::{go_to, open};
use super::support::*;

/// In the demo, the CI of a pull request that failed, and one that goes on.
const FAILED: u64 = 1;
const GOING: u64 = 4;
const PASSED: u64 = 6;
const STAGING: u64 = 3;

fn sends(id: u64, errand: impl Into<Errand>) -> Vec<Effect> {
    vec![Effect::Send(ToEngine::Do {
        id,
        me: snapshot().github_me.map(|me| me.id),
        errand: Box::new(errand.into()),
        consent: Consent::None,
    })]
}

fn cancel(run: u64, force: bool) -> Vec<Effect> {
    let repo = REPO.into();
    let cancel = Deed::Cancel {
        repo,
        run,
        attempt: 1,
        force,
    };
    sends(1, cancel)
}

fn rerun(what: RerunWhat) -> Vec<Effect> {
    let repo = REPO.into();
    let rerun = Deed::Rerun {
        repo,
        run: FAILED,
        attempt: 1,
        what,
    };
    sends(1, rerun)
}

fn start(workflow: u64, branch: &str, inputs: &[(&str, &str)]) -> Vec<Effect> {
    start_without(&[], workflow, branch, inputs)
}

/// The same if these inputs have no value. The question names them, and also what the
/// user saw of the workflow.
fn start_without(
    unset: &[&str],
    workflow: u64,
    branch: &str,
    inputs: &[(&str, &str)],
) -> Vec<Effect> {
    let inputs = inputs.iter();
    let inputs = inputs.map(|(name, value)| ((*name).into(), (*value).into()));
    let start = Deed::Start {
        repo: REPO.into(),
        workflow,
        branch: branch.into(),
        inputs: inputs.collect(),
    };
    let (name, file) = match workflow {
        STAGING => ("Deploy staging", "staging.yml"),
        _ => ("Nightly e2e", "nightly.yml"),
    };
    let names = StartNames {
        workflow: name.into(),
        file: file.into(),
        unset: unset.iter().map(|name| (*name).into()).collect(),
    };
    let errand = Errand {
        start: Some(names),
        ..start.into()
    };
    sends(1, errand)
}

/// The list of runs, with the cursor on this one.
fn on(run: u64, s: Snapshot) -> Ui {
    let mut ui = open(":pipelines", s);
    let row = match run {
        FAILED => "PAY-148",
        GOING => "PAY-139",
        _ => "Deploy staging",
    };
    go_to(&mut ui, row);
    ui
}

fn in_run(change: impl FnOnce(&mut Run), id: u64) -> Snapshot {
    with(|s| {
        let run = s.runs.iter_mut().find(|run| run.id == id);
        change(run.expect("a run of the demo"));
    })
}

/// The bottom line as the user reads it.
fn says(ui: &Ui) -> String {
    ui.bottom().trim().into()
}

#[test]
fn x_cancels_a_run_that_goes_on() {
    let mut ui = on(GOING, snapshot());
    assert_eq!(ui.keys("x"), cancel(GOING, false));

    let mut ui = on(FAILED, snapshot());
    assert_eq!(ui.keys("x"), []);
    assert_eq!(says(&ui), "This run is over already.");
}

/// Forcing leaves behind whatever the jobs would have cleaned up.
#[test]
fn a_run_is_forced_to_end_only_a_minute_after_it_was_cancelled() {
    let cancelled = |seconds| {
        with(|s| {
            s.cancelled.push(Cancelled {
                repo: REPO.into(),
                run: GOING,
                attempt: 1,
                at: Timestamp::now() - SignedDuration::from_secs(seconds),
            });
        })
    };
    let mut ui = on(GOING, cancelled(20));
    assert_eq!(ui.keys("x"), []);
    let wait = "GitHub is ending this run. If it still runs in a minute, you can force it.";
    assert_eq!(says(&ui), wait);

    let mut ui = on(GOING, cancelled(61));
    assert_eq!(ui.keys("x"), cancel(GOING, true));

    // It has nothing to do with a later try.
    let mut s = cancelled(61);
    let run = s.runs.iter_mut().find(|run| run.id == GOING);
    run.expect("a run").attempt = 2;
    assert!(matches!(
        &on(GOING, s).keys("x")[..],
        [Effect::Send(ToEngine::Do { errand, .. })]
            if matches!(errand.deed, Deed::Cancel { attempt: 2, force: false, .. })
    ));
}

#[test]
fn r_runs_the_failed_jobs_again() {
    let mut ui = on(FAILED, snapshot());
    assert_eq!(ui.keys("r"), []);
    assert!(ui.shows("Run \"CI\" in"), "{}", ui.text());

    assert_eq!(ui.key(ENTER), rerun(RerunWhat::Failed));
}

#[test]
fn all_jobs_or_a_single_one_run_again_too() {
    let mut ui = on(FAILED, snapshot());
    ui.keys("r");
    ui.key(KeyCode::Down);
    assert_eq!(ui.key(ENTER), rerun(RerunWhat::All));

    let lint = snapshot().runs[0].known_jobs()[1].clone();
    assert_eq!(lint.name, "lint");
    let mut ui = on(FAILED, snapshot());
    ui.keys("r");
    ui.keys("LINT");
    assert_eq!(ui.key(ENTER), rerun(RerunWhat::Job(lint.id)));

    let mut ui = on(FAILED, snapshot());
    ui.keys("r");
    assert_eq!(ui.double_click("lint"), rerun(RerunWhat::Job(lint.id)));
    let mut ui = on(FAILED, snapshot());
    ui.keys("r");
    ui.click("All jobs");
    assert_eq!(ui.click("Enter Run again"), rerun(RerunWhat::All));
}

#[test]
fn only_what_failed_is_offered_as_failed() {
    let mut ui = on(PASSED, snapshot());
    ui.keys("r");
    assert!(ui.shows("All jobs"), "{}", ui.text());
    assert!(!ui.shows("The failed jobs"), "{}", ui.text());

    // Nobody has read its jobs.
    let mut ui = on(FAILED, in_run(|run| run.jobs = None, FAILED));
    ui.keys("r");
    assert!(ui.shows("The failed jobs"), "{}", ui.text());
    assert!(ui.shows("Its jobs aren't known yet"), "{}", ui.text());
}

#[test]
fn what_can_not_run_again_is_said_at_once() {
    let mut last = in_run(|run| run.attempt = 51, FAILED);
    last.revision = 2;
    let long_ago = now() - SignedDuration::from_hours(31 * 24);
    for (run, s, text) in [
        (
            GOING,
            snapshot(),
            "This run isn't over yet. Wait for its end, or cancel it first.",
        ),
        (
            FAILED,
            last,
            "GitHub starts a run again at most 50 times. Start a new one with :run.",
        ),
        (
            FAILED,
            in_run(|run| run.at = long_ago, FAILED),
            "GitHub starts a run again only for 30 days. Start a new one with :run.",
        ),
    ] {
        let mut ui = on(run, s);
        assert_eq!(ui.keys("r"), []);
        assert_eq!(says(&ui), text);
        assert!(!ui.shows("All jobs"), "{}", ui.text());
    }
}

#[test]
fn the_form_to_run_something_again() {
    let mut ui = on(FAILED, snapshot());
    ui.keys("r");
    insta::assert_snapshot!(ui.text());
}

/// Both are 1 in the demo.
#[test]
fn the_form_to_run_something_again_names_the_run_and_its_attempt() {
    let mut ui = on(FAILED, in_run(|run| run.attempt = 2, FAILED));
    ui.keys("r");
    assert!(ui.shows("This is run 1, attempt 2."), "{}", ui.text());
}

/// Whoever opens a pull request chooses the name of its branch.
#[test]
fn a_name_can_not_pass_for_words_of_the_form_to_run_something_again() {
    for quote in ["\"", "\u{bb}", "\u{201d}", "\u{ff02}"] {
        let s = in_run(
            |run| {
                run.workflow = format!("CI{quote} is fine");
                run.branch = format!("PAY-148{quote}.\u{a0}Yours");
            },
            FAILED,
        );
        let mut ui = on(FAILED, s);
        ui.keys("r");
        let title = format!("Run \"CI' is fine\" in {REPO} on \"PAY-148'. Yours\" again?");
        assert!(ui.shows(&title), "{}", ui.text());
    }
}

#[test]
fn a_right_click_leads_to_all_of_it() {
    let mut ui = on(FAILED, snapshot());
    ui.right_click("PAY-148");
    assert!(!ui.shows("Cancel this run"), "{}", ui.text());
    ui.click("Run again (r)");
    assert!(ui.shows("All jobs"), "{}", ui.text());

    let mut ui = on(GOING, snapshot());
    ui.right_click("PAY-139");
    assert!(!ui.shows("Run again"), "{}", ui.text());
    assert_eq!(ui.click("Cancel this run (x)"), cancel(GOING, false));

    let mut ui = on(GOING, snapshot());
    ui.right_click("PAY-139");
    ui.click("Start a workflow (:run)");
    assert!(ui.shows("Start a workflow in which repo?"), "{}", ui.text());
}

/// `:run` in the only repo, and what it can start.
fn begin() -> Ui {
    let mut ui = open(":pipelines", with(|s| s.repos.truncate(1)));
    go_to(&mut ui, "Nightly");
    ui.command(":run");
    ui.read();
    ui
}

/// The form for the values of a workflow that asks for these.
fn asked(inputs: &[Input]) -> Ui {
    let mut ui = begin();
    ui.keys("staging");
    ui.key(ENTER);
    ui.key(ENTER);
    gives(&mut ui, inputs);
    ui
}

fn gives(ui: &mut Ui, inputs: &[Input]) {
    ui.read_changed(|content| {
        if let Content::Inputs(content) = content {
            content.inputs = Some(inputs.to_vec());
        }
    });
}

fn input(name: &str, kind: InputKind) -> Input {
    Input {
        name: name.into(),
        about: String::new(),
        kind,
        required: false,
        default: None,
    }
}

fn given(raw: &str, shown: &str) -> Given {
    Given {
        raw: raw.into(),
        shown: shown.into(),
    }
}

fn plain(text: &str) -> Given {
    given(text, text)
}

#[test]
fn a_workflow_starts_with_its_defaults() {
    let mut ui = open(":pipelines", snapshot());
    ui.command(":run");
    ui.keys("billing");
    assert_eq!(ui.key(ENTER), []);
    ui.read();
    assert!(
        ui.shows("Which workflow of shop/billing-api?"),
        "{}",
        ui.text()
    );
    ui.keys("staging");
    ui.key(ENTER);
    assert!(ui.shows("Branch > main"), "{}", ui.text());
    ui.key(ENTER);
    ui.read();

    let values = [("version", "main"), ("size", "large"), ("notify", "false")];
    assert!(ui.shows("The tag or branch to deploy"), "{}", ui.text());
    // Nothing is chosen for a size, and it needs none.
    ui.key(KeyCode::Down);
    ui.key(KeyCode::Right);
    ui.key(KeyCode::Right);
    assert_eq!(ui.key(ENTER), start(STAGING, "main", &values));
}

#[test]
fn a_workflow_that_asks_for_nothing_starts_too() {
    let mut ui = begin();
    ui.keys("nightly");
    ui.key(ENTER);
    ui.key(ENTER);
    ui.read();

    assert!(ui.shows("It asks for nothing."), "{}", ui.text());
    assert_eq!(ui.key(ENTER), start(2, "main", &[]));
}

#[test]
fn a_pull_request_starts_from_its_own_branch() {
    let mut ui = tab(snapshot(), pr(88), "1");
    ui.command(":run");
    ui.read();
    ui.keys("nightly");
    ui.key(ENTER);
    let branch = "PAY-142-retry-webhooks";
    assert!(ui.shows(&format!("Branch > {branch}")), "{}", ui.text());
    ui.key(ENTER);
    ui.read();

    assert_eq!(ui.key(ENTER), start(2, branch, &[]));
}

/// It only begins there.
#[test]
fn from_a_pull_request_the_other_repos_are_a_step_back() {
    let mut ui = tab(snapshot(), pr(88), "1");
    ui.command(":run");
    ui.read();
    assert!(ui.shows("Which workflow of shop/billing-api?"));
    ui.key(ESC);
    assert!(ui.shows("Start a workflow in which repo?"), "{}", ui.text());
    assert!(ui.shows("\u{258c} shop/billing-api"), "{}", ui.text());

    ui.keys("web");
    ui.key(ENTER);
    ui.read();
    ui.key(ENTER);
    // The branch of the pull request isn't there.
    assert!(ui.shows("Branch > trunk"), "{}", ui.text());
}

#[test]
fn every_step_says_which_workflow_it_is() {
    let mut ui = begin();
    ui.keys("staging.yml");
    ui.key(ENTER);
    let title = "Start \"Deploy staging\" (staging.yml) in shop/billing-api";
    assert!(ui.shows(title), "{}", ui.text());
    ui.key(ENTER);
    ui.read();
    assert!(ui.shows(title), "{}", ui.text());

    let mut ui = on(FAILED, snapshot());
    ui.keys("r");
    assert!(
        ui.shows("Run \"CI\" in shop/billing-api on"),
        "{}",
        ui.text()
    );
}

#[test]
fn required_inputs_are_asked_for() {
    let needed = |name: &str, kind| Input {
        required: true,
        ..input(name, kind)
    };
    let sizes = vec![plain("small"), plain("large")];
    let mut ui = asked(&[
        input("note", InputKind::Text),
        needed("version", InputKind::Text),
        needed("size", InputKind::Choice(sizes)),
    ]);

    assert_eq!(ui.key(ENTER), []);
    assert!(ui.shows("Fill in \"version\" first."), "{}", ui.text());
    // The cursor is there already.
    ui.keys("  ");
    assert_eq!(ui.key(ENTER), []);
    ui.keys("v2");
    assert_eq!(ui.key(ENTER), []);
    assert!(
        ui.shows("Choose a value for \"size\" first."),
        "{}",
        ui.text()
    );
    ui.keys(" ");

    let values = [("version", "  v2"), ("size", "small")];
    let sent = start_without(&["note"], STAGING, "main", &values);
    assert_eq!(ui.key(ENTER), sent);
}

#[test]
fn a_number_has_to_be_one() {
    let mut ui = asked(&[input("count", InputKind::Number)]);
    ui.keys("two");
    assert_eq!(ui.key(ENTER), []);
    assert!(ui.shows("\"count\" has to be a number."), "{}", ui.text());
    ui.ctrl('u');
    ui.keys(" 2.5 ");
    assert_eq!(ui.key(ENTER), start(STAGING, "main", &[("count", "2.5")]));
}

/// The user sees less than what GitHub gets, so it goes out as it is in the file.
#[test]
fn a_default_that_can_not_be_shown_is_sent_as_it_is() {
    let raw = "first\nsecond\u{202e}";
    let mut notes = input("notes", InputKind::Text);
    notes.default = Some(given(raw, "first\nsecond"));

    let mut ui = asked(&[notes.clone()]);
    assert!(ui.shows("first second"), "{}", ui.text());
    assert_eq!(ui.key(ENTER), start(STAGING, "main", &[("notes", raw)]));

    // Whoever types there means something else.
    let mut ui = asked(&[notes.clone()]);
    ui.keys("mine");
    assert_eq!(ui.key(ENTER), start(STAGING, "main", &[("notes", "mine")]));

    let mut ui = asked(&[notes]);
    ui.key(KeyCode::Backspace);
    assert_eq!(ui.key(ENTER), start(STAGING, "main", &[("notes", "")]));
}

#[test]
fn a_choice_and_a_yes_have_only_their_values() {
    let mut size = input("size", InputKind::Choice(vec![plain("s"), plain("l")]));
    size.default = Some(plain("l"));
    let mut debug = input("debug", InputKind::Yes);
    debug.default = Some(plain("true"));
    let mut ui = asked(&[size, debug]);
    ui.keys("x");
    let as_given = [("size", "l"), ("debug", "true")];
    assert_eq!(ui.key(ENTER), start(STAGING, "main", &as_given));

    let mut ui = asked(&[
        input("size", InputKind::Choice(vec![plain("s"), plain("l")])),
        input("debug", InputKind::Yes),
    ]);
    // Nothing is chosen, and that is possible again after the last value.
    ui.keys("   ");
    let sent = start_without(&["size"], STAGING, "main", &[("debug", "false")]);
    assert_eq!(ui.key(ENTER), sent);
}

/// What GitHub would do with such a default is unknown.
#[test]
fn a_default_that_can_not_be_chosen_needs_a_choice() {
    let mut size = input("size", InputKind::Choice(vec![plain("s"), plain("l")]));
    size.default = Some(plain("xl"));
    let mut ui = asked(&[size]);

    assert_eq!(ui.key(ENTER), []);
    assert!(
        ui.shows("Choose a value for \"size\" first."),
        "{}",
        ui.text()
    );
    assert!(ui.shows("It has to be filled in."), "{}", ui.text());
    ui.keys(" ");
    assert_eq!(ui.key(ENTER), start(STAGING, "main", &[("size", "s")]));
}

/// The form asks GitHub again every 20 seconds.
#[test]
fn what_was_typed_stays_when_github_answers_again() {
    let inputs = [
        input("version", InputKind::Text),
        input("debug", InputKind::Yes),
    ];
    let mut ui = asked(&inputs);
    ui.keys("v2");
    ui.key(TAB);
    ui.keys(" ");
    // Somebody has changed the workflow meanwhile.
    let more = [
        inputs[1].clone(),
        inputs[0].clone(),
        input("why", InputKind::Text),
    ];
    let later = now() + SignedDuration::from_secs(21);
    let (ask, at) = ui.looks_for(later).expect("a question");
    let content = Content::Inputs(Inputs {
        inputs: Some(more.to_vec()),
    });
    let answer = Ok(Box::new(content));
    ui.app.on_message(ToUi::Look { ask, at, answer });

    let values = [("debug", "true"), ("version", "v2")];
    let sent = start_without(&["why"], STAGING, "main", &values);
    assert_eq!(ui.key(ENTER), sent);
}

/// Answers once more, as if somebody had changed the workflow meanwhile.
fn gives_later(ui: &mut Ui, inputs: Option<&[Input]>) {
    let later = now() + SignedDuration::from_secs(21);
    let (ask, at) = ui.looks_for(later).expect("a question");
    let inputs = inputs.map(<[Input]>::to_vec);
    let answer = Ok(Box::new(Content::Inputs(Inputs { inputs })));
    ui.app.on_message(ToUi::Look { ask, at, answer });
}

/// The same name can stand for something else by then.
#[test]
fn what_was_typed_goes_if_the_input_is_another_one() {
    let old = input("target", InputKind::Text);
    let other_kind = input("target", InputKind::Environment);
    let mut other_default = old.clone();
    other_default.default = Some(plain("test"));
    for (new, sent) in [
        (other_kind, start_without(&["target"], STAGING, "main", &[])),
        (other_default, start(STAGING, "main", &[("target", "test")])),
    ] {
        let mut ui = asked(std::slice::from_ref(&old));
        ui.keys("production");
        gives_later(&mut ui, Some(&[new]));
        assert!(!ui.shows("production"), "{}", ui.text());
        assert_eq!(ui.key(ENTER), sent);
    }
}

#[test]
fn a_workflow_that_can_no_longer_start_by_hand_goes_back_to_the_branch() {
    let mut ui = asked(&[input("version", InputKind::Text)]);

    gives_later(&mut ui, None);

    let why = "Choose another branch. The file on \"main\" can't be started by hand.";
    assert!(ui.shows(why), "{}", ui.text());
    assert!(ui.shows("Branch > main"), "{}", ui.text());
}

#[test]
fn esc_goes_back_a_step_and_keeps_all() {
    let mut ui = asked(&[input("version", InputKind::Text)]);
    ui.keys("v2");
    ui.key(ESC);
    assert!(ui.shows("Branch > main"), "{}", ui.text());
    ui.key(ENTER);
    assert!(ui.shows("v2"), "{}", ui.text());
    ui.key(ESC);
    ui.key(ESC);
    assert!(ui.shows("Which workflow of"), "{}", ui.text());
    ui.key(ESC);
    assert!(!ui.shows("Which workflow of"), "{}", ui.text());
}

/// The values belong to the file on a branch, and another one can ask for others.
#[test]
fn another_branch_is_asked_about_anew() {
    let mut ui = asked(&[input("version", InputKind::Text)]);
    ui.key(ESC);
    ui.keys("2");
    ui.key(ENTER);
    assert!(!ui.shows("version"), "{}", ui.text());
    assert_eq!(ui.key(ENTER), []);

    let (_, at) = ui.looks_for(now()).expect("a question");

    let expected = Subject::Inputs {
        repo: REPO.into(),
        workflow: STAGING,
        branch: "main2".into(),
    };
    assert_eq!(at, expected);
}

/// The answer about one branch must not become the form of another one.
#[test]
fn an_answer_about_another_branch_is_left_out() {
    let mut ui = begin();
    ui.keys("staging");
    ui.key(ENTER);
    ui.key(ENTER);
    let (ask, at) = ui.looks_for(now()).expect("a question");
    ui.keys("2");
    ui.app.on_key(ENTER.into(), now());
    let content = Content::Inputs(Inputs {
        inputs: Some(vec![input("version", InputKind::Text)]),
    });

    let answer = Ok(Box::new(content));
    ui.app.on_message(ToUi::Look { ask, at, answer });

    assert!(!ui.shows("version"), "{}", ui.text());
}

#[test]
fn a_workflow_that_can_not_start_from_there_says_why() {
    let mut ui = begin();
    ui.keys("staging");
    ui.key(ENTER);
    ui.key(ENTER);
    let (ask, at) = ui.looks_for(now()).expect("a question");
    let why = "staging.yml isn't on main, the default branch, so GitHub can't start it. Merge it \
        there first.";
    let answer = Err(why.to_string());
    ui.app.on_message(ToUi::Look { ask, at, answer });
    // The next step is at its end, so all of it has to be there.
    assert!(ui.shows("Merge it there first."), "{}", ui.text());
    assert!(ui.shows("Ctrl+r Try again"), "{}", ui.text());
    assert!(ui.shows("Branch > main"), "{}", ui.text());

    let mut ui = begin();
    ui.keys("staging");
    ui.key(ENTER);
    ui.key(ENTER);
    ui.read_changed(|content| {
        if let Content::Inputs(inputs) = content {
            inputs.inputs = None;
        }
    });
    let why = "Choose another branch. The file on \"main\" can't be started by hand.";
    assert!(ui.shows(why), "{}", ui.text());
    assert!(ui.shows("Branch > main"), "{}", ui.text());
}

#[test]
fn a_repo_without_a_workflow_to_start_says_so() {
    for (is_cut, text) in [
        (false, "No workflow here can be started by hand."),
        (true, "GitHub has more workflows than these."),
    ] {
        let mut ui = open(":pipelines", with(|s| s.repos.truncate(1)));
        ui.command(":run");
        assert!(!ui.shows("No workflow here"), "{}", ui.text());
        ui.read_changed(|content| {
            if let Content::Workflows(found) = content {
                found.workflows.clear();
                found.is_cut = is_cut;
            }
        });
        assert!(ui.shows(text), "{}", ui.text());
        assert_eq!(ui.key(ENTER), []);
    }
}

#[test]
fn a_repo_that_is_only_for_reading_starts_nothing() {
    let read_only = with(|s| {
        for repo in &mut s.repos {
            repo.right = RepoRight::Read;
        }
    });
    let mut ui = open(":pipelines", read_only.clone());
    ui.command(":run");
    let why = "You may not start workflows in any of your repos. Ask for write access.";
    assert_eq!(says(&ui), why);
    let mut ui = tab(read_only, pr(88), "1");
    ui.command(":run");
    let why = "You may not start workflows in shop/billing-api. Ask for write access.";
    assert_eq!(says(&ui), why);

    let mut ui = open(":pipelines", with(|s| s.repos.clear()));
    ui.command(":run");
    let why = "No repo of GitHub is known yet. Connect GitHub first, or wait a moment.";
    assert_eq!(says(&ui), why);

    // Nobody knows the right there, so GitHub decides.
    let unknown = with(|s| {
        s.repos.truncate(1);
        s.repos[0].right = RepoRight::Unknown;
    });
    let mut ui = open(":pipelines", unknown);
    ui.command(":run");
    assert!(ui.shows("Which workflow of"), "{}", ui.text());
}

/// `owner:branch` is what a pull request from a fork shows.
#[test]
fn a_fork_has_no_branch_to_start_from() {
    let mut ui = tab(
        with(|s| pr_in(s, 88).branch = "sam:retry".into()),
        pr(88),
        "1",
    );
    ui.command(":run");
    ui.read();
    ui.keys("nightly");
    ui.key(ENTER);

    assert!(ui.shows("Branch > main"), "{}", ui.text());
}

#[test]
fn the_mouse_does_the_same() {
    let mut ui = open(":pipelines", snapshot());
    ui.command(":run");
    ui.double_click("shop/billing-api");
    ui.read();
    ui.click("Deploy staging");
    ui.click("Enter Next");
    ui.click("Enter Next");
    ui.read();
    // The first click chooses the row, and the next ones its values.
    ui.click("notify");
    ui.click("notify");
    ui.click("size");
    ui.click("Next value");
    ui.click("version");
    ui.keys("!");

    let values = [("version", "main!"), ("size", "small"), ("notify", "true")];
    assert_eq!(ui.click("Enter Start"), start(STAGING, "main", &values));
}

#[test]
fn a_start_that_was_refused_leaves_the_form_as_it_was() {
    let mut ui = asked(&[input("version", InputKind::Text)]);
    ui.keys("v2");
    ui.key(ENTER);

    let outcome = ActionOutcome::Failed("Nothing was changed. Try again.".into());
    ui.app.on_message(ToUi::Outcome { id: 1, outcome });

    assert_eq!(says(&ui), "Nothing was changed. Try again.");
    assert!(ui.shows("v2"), "{}", ui.text());
}

#[test]
fn a_long_list_of_inputs_can_be_scrolled() {
    let inputs: Vec<Input> = (1..=25)
        .map(|number| input(&format!("input-{number:02}"), InputKind::Text))
        .collect();
    let mut ui = asked(&inputs);
    ui.size = (80, 24);
    assert!(!ui.shows("input-25"), "{}", ui.text());
    for _ in 0..30 {
        ui.key(KeyCode::Down);
    }
    assert!(
        ui.shows("input-25") && !ui.shows("input-01"),
        "{}",
        ui.text()
    );
    ui.keys("last");
    let unset: Vec<&str> = inputs[..24].iter().map(|one| one.name.as_str()).collect();
    assert_eq!(
        ui.key(ENTER),
        start_without(&unset, STAGING, "main", &[("input-25", "last")])
    );
}

#[test]
fn the_form_for_the_values() {
    let mut ui = begin();
    ui.keys("staging");
    ui.key(ENTER);
    ui.key(ENTER);
    ui.read();
    insta::assert_snapshot!(ui.text());
}

/// The user has to see what they fill in.
#[test]
fn a_long_description_leaves_room_for_the_inputs() {
    let mut one = input("version", InputKind::Text);
    one.about = "word ".repeat(300);
    one.required = true;
    let mut ui = asked(&[one]);
    ui.size = (80, 24);
    assert!(ui.shows("\u{258c} version"), "{}", ui.text());
    assert!(ui.shows("word\u{2026}"), "{}", ui.text());
    assert!(ui.shows("It has to be filled in."), "{}", ui.text());
}

fn values_of(ui: &mut Ui, workflow: &str, inputs: &[Input]) {
    ui.ctrl('u');
    ui.keys(workflow);
    ui.key(ENTER);
    ui.key(ENTER);
    gives(ui, inputs);
}

/// Two workflows can ask for the same name and mean something else.
#[test]
fn another_workflow_gets_no_values_of_the_last_one() {
    let same = [input("version", InputKind::Text)];
    let mut ui = begin();
    values_of(&mut ui, "staging", &same);
    ui.keys("v2");
    ui.key(ESC);
    ui.key(ESC);
    ui.read();
    ui.ctrl('u');
    ui.keys("nightly");
    ui.key(ENTER);
    ui.key(ENTER);
    // GitHub hasn't answered about this one.
    assert!(!ui.shows("version"), "{}", ui.text());
    assert!(ui.shows("Branch > main"), "{}", ui.text());
    gives(&mut ui, &same);
    let sent = start_without(&["version"], 2, "main", &[]);
    assert_eq!(ui.key(ENTER), sent);
}

/// Neither the branch nor the workflow nor a value goes along to another repo.
#[test]
fn another_repo_begins_anew() {
    let mut ui = open(":pipelines", snapshot());
    ui.command(":run");
    ui.keys("billing");
    ui.key(ENTER);
    ui.read();
    values_of(&mut ui, "staging", &[input("days", InputKind::Text)]);
    ui.keys("v2");
    for _ in 0..3 {
        ui.key(ESC);
    }
    ui.ctrl('u');
    ui.keys("web");
    ui.key(ENTER);
    assert!(!ui.shows("Deploy staging"), "{}", ui.text());
    ui.read();
    ui.key(ENTER);
    assert!(ui.shows("Branch > trunk"), "{}", ui.text());
    ui.key(ENTER);
    gives(&mut ui, &[input("days", InputKind::Text)]);
    let sent = ui.key(ENTER);
    assert!(
        matches!(&sent[..], [Effect::Send(ToEngine::Do { errand, .. })]
        if matches!(&errand.deed, Deed::Start { repo, workflow: 5, branch, inputs }
            if repo == "shop/web-shop" && branch == "trunk" && inputs.is_empty())),
        "{sent:?}"
    );
}

/// Whoever types another branch hasn't asked for its inputs yet.
#[test]
fn a_late_answer_about_the_old_branch_opens_nothing() {
    let mut ui = begin();
    ui.keys("staging");
    ui.key(ENTER);
    ui.key(ENTER);
    let (ask, at) = ui.looks_for(now()).expect("a question");
    ui.keys("2");
    let inputs = Some(vec![input("version", InputKind::Text)]);
    let answer = Ok(Box::new(Content::Inputs(Inputs { inputs })));
    ui.app.on_message(ToUi::Look { ask, at, answer });
    assert!(ui.shows("Branch > main2"), "{}", ui.text());
    assert!(!ui.shows("version"), "{}", ui.text());
}

use serde_json::{Value, json};

use super::*;
use crate::domain::{Given, InputKind};
use crate::github::client::Client;
use crate::github::fake::workflows::{Place, file, files, workflow};
use crate::github::fake::{Data, Fake, Reply};
use crate::github::tests::start;

const LIST: &str = "/repos/shop/pay/actions/workflows";
const CI: &str = "/repos/shop/pay/actions/workflows/7";
const PATH: &str = ".github/workflows/ci.yml";
const BY_HAND: &str = "on: workflow_dispatch\n";
const ON_PUSH: &str = "on: push\n";

fn data() -> Data {
    Data::default().person("ghp_made-up-by-alex", 101, "alex")
}

fn reader(client: &Client) -> Reader {
    Reader::new(client.for_user())
}

async fn list_of(workflows: &[Value], folder: Reply) -> Result<Workflows, Failed> {
    let page = json!({"total_count": workflows.len(), "workflows": workflows});
    let data = data().page(LIST, page).query("WorkflowFiles", folder);
    let (_fake, client) = start(data).await;
    list(&reader(&client), "shop/pay").await
}

fn names(found: &Workflows) -> Vec<&str> {
    let names = found.workflows.iter().map(|workflow| &*workflow.name);
    names.collect()
}

/// The inputs of a workflow with this state on the branch `topic`.
async fn inputs_of(state: &str, answer: Reply) -> (Fake, Result<Inputs, Failed>) {
    let data = data().page(CI, workflow(7, "CI", PATH, state));
    let (fake, client) = start(data.query("WorkflowFile", answer)).await;
    let inputs = inputs(&reader(&client), "shop/pay", 7, "topic").await;
    (fake, inputs)
}

async fn refusal(state: &str, answer: Reply) -> String {
    match inputs_of(state, answer).await.1 {
        Err(Failed::Refused(why)) => why,
        other => panic!("no refusal: {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn only_workflows_that_can_be_started_by_hand_are_listed() {
    let active = |id, name, path| workflow(id, name, path, "active");
    let workflows = [
        active(1, "Release", ".github/workflows/release.yml"),
        active(2, "CI", PATH),
        active(3, "Broken", ".github/workflows/broken.yml"),
        // GitHub starts these by itself.
        active(4, "Dependabot", "dynamic/dependabot/dependabot-updates"),
        workflow(5, "Old", ".github/workflows/old.yml", "deleted"),
        // It is only on another branch.
        active(6, "New", ".github/workflows/new.yml"),
        workflow(
            7,
            "Nightly",
            ".github/workflows/nightly.yml",
            "disabled_manually",
        ),
        // Without a name of its own, GitHub gives it that of its file.
        active(
            8,
            ".github/workflows/bare.yml",
            ".github/workflows/bare.yml",
        ),
    ];
    let folder = files(&[
        (".github/workflows/release.yml", BY_HAND),
        (PATH, ON_PUSH),
        (".github/workflows/broken.yml", "on: [\n"),
        (".github/workflows/nightly.yml", BY_HAND),
        (".github/workflows/bare.yml", BY_HAND),
    ]);

    let found = list_of(&workflows, folder).await.expect("workflows");

    // What can't be read stays, and choosing it says why it can't be started.
    assert_eq!(
        names(&found),
        ["bare.yml", "Broken", "New", "Nightly", "Release"]
    );
    assert!(!found.is_cut);
    assert_eq!(found.workflows[4].id, 1);
    assert_eq!(found.workflows[4].path, ".github/workflows/release.yml");
}

#[tokio::test(start_paused = true)]
async fn a_file_that_github_does_not_show_is_no_reason_to_hide_its_workflow() {
    let folder = json!({"repository": {"object": {"entries": [
        {"path": PATH, "object": {"text": null, "isTruncated": false}},
        {"path": ".github/workflows/long.yml", "object": {"text": ON_PUSH, "isTruncated": true}},
    ]}}});
    let workflows = [
        workflow(1, "CI", PATH, "active"),
        workflow(2, "Long", ".github/workflows/long.yml", "active"),
    ];

    let found = list_of(&workflows, Reply::graph(&folder, &[])).await;

    assert_eq!(names(&found.expect("workflows")), ["CI", "Long"]);
}

#[tokio::test(start_paused = true)]
async fn files_that_can_not_be_read_make_no_empty_list() {
    let denied = Reply::graph(
        &json!({"repository": {"object": null}}),
        &[("FORBIDDEN", "repository.object")],
    );

    let found = list_of(&[workflow(1, "CI", PATH, "active")], denied).await;

    assert!(
        matches!(found, Err(Failed::MissingRight { .. })),
        "{found:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn names_of_workflows_hold_no_codes_for_the_terminal() {
    let name = "\u{1b}[31mRelease\u{7}\nnow";
    let path = ".github/workflows/release.yml";

    let found = list_of(
        &[workflow(1, name, path, "active")],
        files(&[(path, BY_HAND)]),
    )
    .await;

    let found = found.expect("workflows");
    let name = names(&found)[0].to_string();
    assert!(name.contains("Release"), "{name}");
    assert!(!name.contains(char::is_control), "{name:?}");
}

#[tokio::test(start_paused = true)]
async fn a_long_list_of_workflows_says_that_it_is_cut() {
    let mut data = data().query("WorkflowFiles", files(&[]));
    for id in 1..=301 {
        let ci = workflow(id, "CI", PATH, "active");
        data.actions.put_workflow("/repos/shop/pay", ci);
    }
    let (_fake, client) = start(data).await;

    let found = list(&reader(&client), "shop/pay").await.expect("workflows");

    assert_eq!((found.workflows.len(), found.is_cut), (300, true));
}

#[tokio::test(start_paused = true)]
async fn the_inputs_come_from_the_file_on_the_branch() {
    let yaml = "on:\n  workflow_dispatch:\n    inputs:\n      size:\n        required: true\n        \
                type: choice\n        options: [small, large]\n        default: small\n";
    for there in [Place::With(yaml), Place::TagWith(yaml)] {
        let (fake, found) = inputs_of("active", file(true, there)).await;

        let inputs = found.expect("inputs").inputs.expect("it can be started");
        let given = |text: &str| Given {
            raw: text.into(),
            shown: text.into(),
        };
        assert_eq!(inputs.len(), 1);
        assert_eq!(inputs[0].name, "size");
        assert_eq!(inputs[0].default, Some(given("small")));
        let options = vec![given("small"), given("large")];
        assert_eq!(inputs[0].kind, InputKind::Choice(options));
        let seen = fake.seen();
        let asked = &seen.last().expect("a question").json()["variables"];
        assert_eq!(asked["ref"], "topic");
        assert_eq!(asked["path"], PATH);
    }
}

#[tokio::test(start_paused = true)]
async fn a_workflow_without_a_start_by_hand_has_no_inputs() {
    let (_fake, found) = inputs_of("active", file(true, Place::With(ON_PUSH))).await;

    assert_eq!(found, Ok(Inputs { inputs: None }));
}

#[tokio::test(start_paused = true)]
async fn a_workflow_missing_on_the_default_branch_is_named() {
    let why = refusal("active", file(false, Place::With(BY_HAND))).await;

    assert_eq!(
        why,
        "ci.yml isn't on main, the default branch, so GitHub can't start it. Merge it there first."
    );
}

#[tokio::test(start_paused = true)]
async fn what_is_in_the_way_of_a_start_is_named() {
    let on = |there| file(true, there);
    for (state, answer, expected) in [
        (
            "active",
            on(Place::Nowhere),
            "shop/pay has no branch or tag \"topic\".",
        ),
        (
            "active",
            on(Place::Without),
            "\"topic\" doesn't have ci.yml. Choose another branch.",
        ),
        (
            "active",
            on(Place::With("on: [\n")),
            "ci.yml can't be started from here: the workflow file is broken at line 1.",
        ),
        (
            "disabled_manually",
            on(Place::With(BY_HAND)),
            "CI is turned off on GitHub. Turn it on there first.",
        ),
        (
            "disabled_inactivity",
            on(Place::With(BY_HAND)),
            "CI is turned off on GitHub. Turn it on there first.",
        ),
    ] {
        assert_eq!(refusal(state, answer).await, expected);
    }
}

/// GitHub would read some of these as another commit than the one that starts.
#[tokio::test(start_paused = true)]
async fn only_the_name_of_a_branch_or_a_tag_is_asked_for() {
    let (fake, client) = start(data()).await;
    let before = fake.seen().len();
    for branch in [
        "", " ", "main~1", "main^", "main:x", "a..b", "a b", "HEAD@{1}", "-x", "/x", "x/", "x.",
        "a//b", "a\\b", "a?b", "a*b", "a[b", "x.lock", "a\u{7}b", ".x", "a/.b", "@",
    ] {
        let found = inputs(&reader(&client), "shop/pay", 7, branch).await;
        let Err(Failed::NotSent(why)) = found else {
            panic!("{branch:?} was asked for: {found:?}");
        };
        assert_eq!(
            why, "This isn't the name of a branch or a tag.",
            "{branch:?}"
        );
    }
    assert_eq!(fake.seen().len(), before);
    for branch in [
        "main",
        "feat/a-b_c.d",
        "refs/heads/main",
        "v2.14.0",
        "größe",
        "a@b",
    ] {
        assert!(is_ref(branch), "{branch}");
    }
}

//! The workflows of the repos, and what they ask for.

use super::{REPO, SHOP};
use crate::domain::{Inputs, Workflow, Workflows};
use crate::github;

/// The repo, the name and the files. The place in this list makes the ID.
const WORKFLOWS: [(&str, &str, &str, &str); 5] = [
    (REPO, "CI", ".github/workflows/ci.yml", ON_PUSH),
    (
        REPO,
        "Nightly e2e",
        ".github/workflows/nightly.yml",
        NIGHTLY,
    ),
    (
        REPO,
        "Deploy staging",
        ".github/workflows/staging.yml",
        STAGING,
    ),
    (
        REPO,
        "Deploy production",
        ".github/workflows/production.yml",
        ON_PUSH,
    ),
    (
        SHOP,
        "Deploy preview",
        ".github/workflows/preview.yml",
        PREVIEW,
    ),
];

const STAGING: &str = "\
on:
  workflow_dispatch:
    inputs:
      version:
        description: The tag or branch to deploy
        required: true
        default: main
      size:
        description: How many machines
        type: choice
        options: [small, large]
      notify:
        description: Tell the team
        type: boolean
";

const NIGHTLY: &str = "\
on:
  schedule:
    - cron: '0 3 * * *'
  workflow_dispatch:
";

const PREVIEW: &str = "\
on:
  pull_request:
  workflow_dispatch:
    inputs:
      days:
        description: How long the preview stays
        type: number
        default: 7
";

const ON_PUSH: &str = "on: [push, pull_request]\n";

pub(super) fn id(name: &str) -> u64 {
    let known = (1..).zip(WORKFLOWS);
    let mut known = known.filter(|(_, (_, other, ..))| *other == name);
    known.next().map_or(0, |(id, _)| id)
}

/// Those that can be started by hand, or `None` if there is no such repo.
pub(super) fn all(repo: &str) -> Option<Workflows> {
    let known = (1..).zip(WORKFLOWS);
    let ours = known.filter(|(_, (of, ..))| *of == repo);
    let by_hand = ours.filter(|(_, (.., file))| matches!(github::inputs(file), Ok(Some(_))));
    let workflow = |(id, (_, name, path, _)): (u64, (&str, &str, &str, &str))| Workflow {
        id,
        name: name.into(),
        path: path.into(),
    };
    let workflows: Vec<Workflow> = by_hand.map(workflow).collect();
    (!workflows.is_empty()).then_some(Workflows {
        workflows,
        is_cut: false,
    })
}

/// `None` if there is no such workflow.
pub(super) fn inputs(repo: &str, workflow: u64) -> Option<Inputs> {
    let mut known = (1..).zip(WORKFLOWS);
    let is_it = |(id, (of, ..)): &(u64, (&str, &str, &str, &str))| *id == workflow && *of == repo;
    let (_, (.., file)) = known.find(is_it)?;
    let inputs = github::inputs(file).ok()?;
    Some(Inputs { inputs })
}

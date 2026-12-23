//! The workflows of the repo, and what they ask for.

use crate::domain::{Inputs, Workflow, Workflows};
use crate::github;

/// With their files. The place in this list makes the ID.
const WORKFLOWS: [(&str, &str); 4] = [
    ("CI", ".github/workflows/ci.yml"),
    ("Nightly e2e", ".github/workflows/nightly.yml"),
    ("Deploy staging", ".github/workflows/staging.yml"),
    ("Deploy production", ".github/workflows/production.yml"),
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

const ON_PUSH: &str = "on: [push, pull_request]\n";

pub(super) fn id(name: &str) -> u64 {
    let known = (1..).zip(WORKFLOWS);
    let mut known = known.filter(|(_, (other, _))| *other == name);
    known.next().map_or(0, |(id, _)| id)
}

pub(super) fn all() -> Workflows {
    let workflow = |(id, (name, path)): (u64, (&str, &str))| Workflow {
        id,
        name: name.into(),
        path: path.into(),
    };
    Workflows {
        workflows: (1..).zip(WORKFLOWS).map(workflow).collect(),
        is_cut: false,
    }
}

/// `None` if there is no such workflow.
pub(super) fn inputs(workflow: u64) -> Option<Inputs> {
    let file = match workflow {
        1 | 4 => ON_PUSH,
        2 => NIGHTLY,
        3 => STAGING,
        _ => return None,
    };
    let inputs = github::inputs(file).ok()?;
    Some(Inputs { inputs })
}

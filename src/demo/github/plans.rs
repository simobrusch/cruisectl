//! What GitHub proposes for a merge and for a new pull request.

use super::{MAIN, runs};
use crate::domain::{MergeMethod, MergePlan, MergeWay, NewPr, Pr};

const TEMPLATE: &str = "## Why\n\n## How to test\n";
/// The branch of an agent that has no pull request yet.
const PUSHED: &str = "PAY-151-rate-limit";

pub(super) fn merge(pr: &Pr) -> MergePlan {
    let number = pr.id.number;
    let way = |method, title: String, body: &str| MergeWay {
        method,
        title,
        body: body.into(),
    };
    MergePlan {
        head: pr.head.clone(),
        base: pr.base.clone(),
        merge: pr.merge.clone(),
        clean: pr.clean.clone(),
        remarks: pr.remarks.clone(),
        ways: vec![
            way(MergeMethod::Squash, format!("{} (#{number})", pr.title), ""),
            way(
                MergeMethod::Merge,
                format!("Merge pull request #{number} from shop/{}", pr.branch),
                &pr.title,
            ),
            way(MergeMethod::Rebase, String::new(), ""),
        ],
        has_queue: false,
        is_stacked: false,
        deletes_branch: false,
    }
}

pub(super) fn new_pr(branch: &str, prs: &[Pr]) -> NewPr {
    let existing = prs.iter().find(|pr| pr.branch == branch && pr.is_open());
    let is_pushed = branch == PUSHED || prs.iter().any(|pr| pr.branch == branch);
    let title = branch.replace('-', " ").replacen("PAY ", "PAY-", 1);
    NewPr {
        head: is_pushed.then(|| runs::head(branch)),
        base: MAIN.into(),
        title,
        body: TEMPLATE.into(),
        existing: existing.map(|pr| pr.id.clone()),
    }
}

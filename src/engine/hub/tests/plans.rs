//! What a question before a merge knows, from the list and from what was read for it.

use super::*;
use crate::domain::{Gap, MergeBlock, Sha};

fn failed(name: &str) -> Cleanliness {
    Cleanliness::NotClean {
        flaws: vec![Flaw::CheckFailed(name.into())],
        gaps: Vec::new(),
    }
}

fn clean() -> Cleanliness {
    Cleanliness::Clean(pr(1).head)
}

fn blocked() -> MergeState {
    MergeState::Blocked {
        by: vec![MergeBlock::ReviewMissing],
        gaps: Vec::new(),
    }
}

/// The list with this pull request, read as a whole.
fn list(clean: Cleanliness) -> GitHubFetched {
    let mut data = data(&[&repo_id()], 1);
    data.prs[0].clean = clean;
    data.prs[0].remarks = Some(Vec::new());
    data.prs[0].merge = MergeState::Ready;
    fetched(data, Vec::new())
}

fn fetch(hub: &mut Hub, fetched: GitHubFetched) {
    let ask = hub.next_ask(at(0));
    hub.take(&ask, fetched, at(0)).expect("taken");
}

fn look(hub: &mut Hub, clean: Cleanliness) {
    let since = hub.begins_look();
    hub.keep_plan(&pr_id(1), &plan_with(Vec::new(), clean), since);
}

fn flaws(hub: &Hub) -> Vec<String> {
    let known = hub.with_plan(hub.shown_prs().remove(0));
    match known.clean {
        Cleanliness::Clean(head) => {
            assert_eq!(head, known.head);
            Vec::new()
        }
        Cleanliness::NotClean { flaws, .. } => flaws.iter().map(ToString::to_string).collect(),
        Cleanliness::Unknown(gaps) => gaps.iter().map(ToString::to_string).collect(),
    }
}

fn names(all: &[&str]) -> Vec<String> {
    let flaw = |name: &&str| Flaw::CheckFailed((*name).into()).to_string();
    all.iter().map(flaw).collect()
}

#[test]
fn what_was_read_for_the_merge_later_counts() {
    let mut hub = Hub::default();
    fetch(&mut hub, list(clean()));
    look(&mut hub, failed("test"));
    assert_eq!(flaws(&hub), names(&["test"]));

    look(&mut hub, clean());
    assert_eq!(flaws(&hub), names(&[]));
}

#[test]
fn a_list_that_changed_later_counts() {
    let mut hub = Hub::default();
    fetch(&mut hub, list(failed("lint")));
    look(&mut hub, failed("test"));

    fetch(&mut hub, list(clean()));
    assert_eq!(flaws(&hub), names(&[]));
    fetch(&mut hub, list(failed("build")));
    assert_eq!(flaws(&hub), names(&["build"]));
}

/// The list may be as old as before, or both were read at the same time.
#[test]
fn if_nobody_knows_which_is_newer_both_count() {
    let mut hub = Hub::default();
    fetch(&mut hub, list(failed("lint")));
    look(&mut hub, failed("test"));
    fetch(&mut hub, list(failed("lint")));
    assert_eq!(flaws(&hub), names(&["lint", "test"]));

    // The fetch began before, and ends after.
    let mut hub = Hub::default();
    fetch(&mut hub, list(clean()));
    let ask = hub.next_ask(at(0));
    look(&mut hub, clean());
    let news = list(failed("lint"));
    hub.take(&ask, news, at(0)).expect("taken");
    assert_eq!(flaws(&hub), names(&["lint"]));

    // It ends while the plan is read.
    let mut hub = Hub::default();
    fetch(&mut hub, list(clean()));
    let since = hub.begins_look();
    fetch(&mut hub, list(failed("lint")));
    let plan = plan_with(Vec::new(), clean());
    hub.keep_plan(&pr_id(1), &plan, since);
    assert_eq!(flaws(&hub), names(&["lint"]));
}

/// GitHub's list often tells less than what is read for a merge.
#[test]
fn a_list_that_was_not_read_whole_hides_nothing() {
    let mut hub = Hub::default();
    fetch(&mut hub, list(clean()));
    look(&mut hub, failed("test"));

    fetch(&mut hub, list(Cleanliness::Unknown(vec![Gap::NotReadYet])));

    assert_eq!(flaws(&hub), names(&["test"]));
}

#[test]
fn what_stops_a_merge_counts_in_the_same_way() {
    let mut hub = Hub::default();
    fetch(&mut hub, list(clean()));
    let since = hub.begins_look();
    let plan = MergePlan {
        merge: blocked(),
        ..plan_with(Vec::new(), clean())
    };
    hub.keep_plan(&pr_id(1), &plan, since);
    let merge = |hub: &Hub| hub.with_plan(hub.shown_prs().remove(0)).merge;
    assert_eq!(merge(&hub), blocked());
    fetch(&mut hub, list(clean()));
    assert_eq!(merge(&hub), blocked());
    fetch(&mut hub, list(failed("lint")));
    assert_eq!(merge(&hub), MergeState::Ready);
}

#[test]
fn a_plan_for_another_commit_or_login_says_nothing() {
    let mut hub = Hub::default();
    fetch(&mut hub, list(clean()));
    let since = hub.begins_look();
    let plan = MergePlan {
        head: Sha("0ld".into()),
        ..plan_with(Vec::new(), failed("test"))
    };
    hub.keep_plan(&pr_id(1), &plan, since);
    assert_eq!(flaws(&hub), names(&[]));

    look(&mut hub, failed("test"));
    hub.login_changed();
    assert_eq!(flaws(&hub), names(&[]));
}

/// A slow answer can come after that to a later question.
#[test]
fn an_older_plan_never_replaces_a_newer_one() {
    let mut hub = Hub::default();
    fetch(&mut hub, list(clean()));
    let since = hub.begins_look();
    look(&mut hub, failed("test"));

    let plan = plan_with(Vec::new(), clean());
    hub.keep_plan(&pr_id(1), &plan, since);

    assert_eq!(flaws(&hub), names(&["test"]));
}

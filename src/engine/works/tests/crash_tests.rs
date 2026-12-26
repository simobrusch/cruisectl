//! An engine that dies at any point leaves nothing undone and nothing done twice.

use super::*;

/// What is there at the end, in the folder and on GitHub.
#[derive(Debug, PartialEq, Eq)]
struct Rest {
    commits: Vec<Commit>,
    files: String,
    remote: BTreeMap<String, Commit>,
    prs: Vec<FakePr>,
    attempts: BTreeMap<u64, u32>,
    deeds: Vec<String>,
}

fn rest(stage: &Stage) -> Rest {
    let truth = stage.world.truth();
    let folder = &truth.folders["feat/pay-1"];
    Rest {
        commits: folder.commits.clone(),
        files: folder.files.clone(),
        remote: truth.remote.clone(),
        prs: truth.prs.clone(),
        attempts: truth.attempts.clone(),
        deeds: truth.deeds.clone(),
    }
}

/// A whole run in which the engine dies after so many points each time, and then
/// what is left and how many points there were.
async fn run(plan: Plan, deaths: &[usize]) -> (Rest, usize) {
    let mut stage = Stage::new(plan, settings());
    let mut deaths = deaths.iter();
    let next = |world: &World, after: Option<&usize>| {
        world.die_at(after.map(|after| world.points() + after));
    };
    next(&stage.world, deaths.next());
    stage.start().await;
    loop {
        let life = async {
            if stage.works.states().is_empty() {
                stage.works.add(new_work(1)).await.expect("add");
            }
            let id = stage.works.states()[0].saved.work.id;
            stage.until_phase(id, Phase::Clean).await;
            id
        };
        let end = tokio::select! {
            id = life => Some(id),
            () = stage.world.died.notified() => None,
        };
        if let Some(id) = end {
            assert_whole(&stage, id);
            return (rest(&stage), stage.world.points());
        }
        next(&stage.world, deaths.next());
        stage.restart().await;
    }
}

/// Every step has a beginning, and all but an open one have an end.
fn assert_whole(stage: &Stage, id: WorkId) {
    let work = stage.work(id);
    assert_eq!((work.hold, work.step), (None, None));
    assert_eq!(stage.saved(id), stage.state(id).saved);
    let steps = stage.steps(id);
    let (began, ended): (Vec<_>, Vec<_>) = steps
        .into_iter()
        .partition(|line| matches!(line.part, StepPart::Began(_)));
    let ids = |lines: Vec<crate::store::StepLine>| -> Vec<Uuid> {
        lines.into_iter().map(|line| line.step).collect()
    };
    assert_eq!(ids(began), ids(ended));
}

async fn assert_same_after_each_crash(plan: Plan) -> Rest {
    let (expected, points) = run(plan.clone(), &[]).await;
    assert!(points > 60, "only {points} points");
    for point in 1..=points {
        let (rest, _) = run(plan.clone(), &[point]).await;
        assert_eq!(rest, expected, "after a crash at point {point}");
    }
    expected
}

#[tokio::test(start_paused = true)]
async fn a_crash_after_each_step_ends_the_same() {
    let plan = Plan {
        needs_fix: true,
        is_cancelled: true,
        ..Plan::default()
    };
    let rest = assert_same_after_each_crash(plan).await;

    assert_eq!(rest.prs.len(), 1);
    assert_eq!(rest.files, "start+form+fix");
    assert_eq!(
        rest.deeds,
        [
            "push start+form",
            "Open",
            "AskCopilot",
            "Describe",
            "Rerun",
            "push start+form+fix",
            "AskCopilot",
            "Describe",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_crash_in_a_merge_with_a_conflict_ends_the_same() {
    let plan = Plan {
        has_moved_main: true,
        ..Plan::default()
    };
    let rest = assert_same_after_each_crash(plan).await;

    let merge = rest.commits.last().expect("a merge");
    assert_eq!(merge.parents.len(), 2);
    assert_eq!(rest.remote["feat/pay-1"], *merge);
}

#[tokio::test(start_paused = true)]
async fn a_crash_in_a_clean_merge_ends_the_same() {
    let plan = Plan {
        has_moved_main: true,
        merges_cleanly: true,
        ..Plan::default()
    };
    let rest = assert_same_after_each_crash(plan).await;

    assert_eq!(rest.commits.len(), 3);
    assert_eq!(rest.commits[2].parents.len(), 2);
}

/// Not only once, and also right after a start.
#[tokio::test(start_paused = true)]
async fn many_crashes_end_the_same() {
    let plan = Plan {
        needs_fix: true,
        is_cancelled: true,
        has_moved_main: true,
        ..Plan::default()
    };
    let (expected, points) = run(plan.clone(), &[]).await;
    for seed in 0..30 {
        let mut random = fastrand::Rng::with_seed(seed);
        // Three failed tries of one step would be a question.
        let deaths: Vec<usize> = (0..4).map(|_| random.usize(1..points / 3)).collect();
        let (rest, _) = run(plan.clone(), &deaths).await;
        assert_eq!(rest, expected, "seed {seed} with crashes after {deaths:?}");
    }
}

/// Neither the title nor the check gets a second try.
#[tokio::test(start_paused = true)]
async fn a_crash_while_a_title_is_repaired_ends_the_same() {
    for is_for_edits in [true, false] {
        let plan = Plan {
            title_check: Some(TitleCheck {
                name: "PR title",
                wants: "feat: ",
                is_for_edits,
            }),
            ..Plan::default()
        };
        let rest = assert_same_after_each_crash(plan).await;

        assert_eq!(rest.prs[0].title, "feat: pay by card");
        let count = |name: &str| rest.deeds.iter().filter(|deed| *deed == name).count();
        assert_eq!(
            (count("Retitle"), count("Rerun")),
            (1, usize::from(!is_for_edits))
        );
    }
}

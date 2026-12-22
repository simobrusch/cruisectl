//! `Quality gate` only knows the jobs it lists, so one that is missing there
//! could fail without blocking a merge.

use std::collections::BTreeSet;

const WORKFLOW: &str = include_str!("../.github/workflows/ci.yml");
const GATE: &str = "quality-gate";

/// The names of all jobs, and of those that the gate waits for.
fn jobs(workflow: &str) -> (BTreeSet<&str>, BTreeSet<&str>) {
    let (_, jobs) = workflow.split_once("\njobs:\n").expect("a list of jobs");
    let names = jobs.lines().filter_map(|line| {
        let name = line.strip_prefix("  ")?.strip_suffix(':')?;
        (!name.starts_with([' ', '#'])).then_some(name)
    });
    let (_, gate) = jobs
        .split_once(&format!("  {GATE}:\n"))
        .expect("the combined job");
    let (_, needs) = gate.split_once("    needs:\n").expect("its needs");
    let needs = needs
        .lines()
        .map_while(|line| line.strip_prefix("      - "));
    (names.collect(), needs.collect())
}

#[test]
fn the_quality_gate_waits_for_every_job() {
    let (mut names, needs) = jobs(WORKFLOW);

    assert!(names.remove(GATE));
    assert!(names.contains("test"), "{names:?}");
    assert_eq!(needs, names);
}

#[test]
fn a_forgotten_job_is_noticed() {
    let workflow = WORKFLOW.replace("\n      - secrets\n", "\n");

    let (names, needs) = jobs(&workflow);

    assert!(names.contains("secrets"));
    assert!(!needs.contains("secrets"));
}

//! What GitHub may say about a work.

use fastrand::Rng;

use super::support::{facts, failing, remark};
use super::world::World;
use crate::domain::checks::tests::check;
use crate::domain::work::*;
use crate::domain::{AiRemark, Answered, Check, CheckState, Gap, Sha};

pub fn random_facts(random: Rng, world: &World, work: &Work) -> Facts {
    let mut random = random;
    let mut facts = facts(work);
    if world.reviewed != work.pushed {
        facts.findings = None;
    }
    if random.bool() {
        return facts;
    }
    let mut pick = |one_in: u8| random.u8(..one_in) == 0;
    if pick(3) {
        let failed = failing(work, "lint", "no");
        facts.evidence.checks = failed.evidence.checks;
        facts.errors = if pick(2) { failed.errors } else { Vec::new() };
    }
    if pick(4) {
        let attempt = Some(world.attempt(7));
        let state = CheckState::Cancelled;
        facts.evidence.checks.push(Check {
            run: Some(7),
            workflow_id: Some(7),
            attempt,
            ..check("e2e", state)
        });
    }
    let odd = [
        CheckState::Running,
        CheckState::StartupFailure,
        CheckState::ActionRequired,
        CheckState::Other,
    ];
    for state in odd {
        if pick(12) {
            facts.evidence.checks.push(check("odd", state));
        }
    }
    if pick(8) {
        facts.evidence.conflict = Some(true);
    }
    if pick(8) {
        let r = remark("r");
        let mut rejected = work.rejected.iter();
        let answer = rejected.find(|old| old.point == Open::Remark(r.id.clone()));
        let answer = answer.map(|old| Answered::Rejected(old.reason.clone()));
        facts.evidence.ai_remarks = vec![AiRemark { answer, ..r }];
    }
    if pick(8) && facts.findings.is_some() {
        facts.findings = Some(vec![FindingId("f".into())]);
    }
    if pick(8) {
        let rejected = work.rejected.iter().map(|old| old.point.clone());
        facts.disputes = rejected.take(2).collect();
    }
    if pick(12) {
        facts.wants_review = true;
        let rejected = work.rejected.iter().map(|old| old.point.clone());
        facts.unjudged = rejected.skip(1).take(1).collect();
    }
    if pick(12) {
        facts.findings = None;
    }
    if pick(12) {
        facts.weakened = vec![WeakId("late".into())];
    }
    if pick(12) {
        facts.evidence.gaps = vec![Gap::SourceFailed("checks".into())];
    }
    if pick(20) {
        facts.evidence.head = Sha("another".into());
    }
    if pick(40) {
        facts.pr = PrState::Closed;
    }
    if pick(15) || work.is_ready && pick(2) {
        facts.pr = PrState::Ready;
    }
    facts
}

//! Stands in for the words of the works, which cruisectl doesn't have yet. No work can
//! begin before they are there, see [`super::Host::closed`].

use async_trait::async_trait;
use jiff::SignedDuration;

use crate::agent::{AgentEnd, StepJob};
use crate::domain::work::{Facts, PrState, Step, StepRecord, Work};
use crate::domain::{Evidence, Gap, Sha};
use crate::engine::works::{Failure, Reading, Script};
use crate::ports::{GitHub, LoopDeed};
use crate::store::SavedWork;

const WHY: &str = "This version of cruisectl can't do that yet";

/// An error without another try.
fn no<T>() -> Result<T, Failure> {
    Err(Failure {
        why: WHY.into(),
        again: false,
    })
}

pub(super) struct Unbuilt;

#[async_trait]
impl Script for Unbuilt {
    fn program(&self, _: &Work, _: Step) -> String {
        String::new()
    }

    async fn job(&self, _: &SavedWork, _: &StepRecord) -> Result<StepJob, Failure> {
        no()
    }

    async fn read(&self, _: &SavedWork, _: &StepRecord, _: &AgentEnd) -> Reading {
        Reading::GaveUp(WHY.into())
    }

    async fn message(&self, _: &SavedWork) -> Result<String, Failure> {
        no()
    }

    async fn deed(&self, _: &SavedWork, _: &StepRecord) -> Result<LoopDeed, Failure> {
        no()
    }

    async fn facts(&self, _: &dyn GitHub, _: &SavedWork) -> Facts {
        let evidence = Evidence {
            head: Sha(String::new()),
            checks: Vec::new(),
            runs: None,
            required: Vec::new(),
            ai_remarks: Vec::new(),
            conflict: None,
            changed_checks: Vec::new(),
            gaps: vec![Gap::NotReadYet],
        };
        Facts {
            evidence,
            findings: None,
            weakened: Vec::new(),
            errors: Vec::new(),
            since_push: SignedDuration::ZERO,
            pr: PrState::Draft,
        }
    }
}

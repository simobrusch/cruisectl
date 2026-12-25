//! Stands in for the parts of the works that cruisectl doesn't have yet. No work can
//! begin before they are there, see [`super::Host::closed`].

use async_trait::async_trait;
use jiff::SignedDuration;
use tokio_util::sync::CancellationToken;

use crate::agent::{AgentEnd, AgentPlace, StepJob};
use crate::domain::work::{
    Facts, Merged, PrState, Step, StepRecord, Tree, WeakId, Work, WorkPlace,
};
use crate::domain::{Evidence, Gap, Sha};
use crate::engine::works::{Cut, Failure, Folders, Newest, Reading, Script, Start};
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
impl Folders for Unbuilt {
    async fn make(&self, _: &WorkPlace) -> Result<Start, Failure> {
        no()
    }

    async fn find(&self, _: &WorkPlace) -> Result<Option<Start>, Failure> {
        no()
    }

    async fn is_quiet(&self, _: &WorkPlace) -> Result<bool, Failure> {
        no()
    }

    async fn tree(&self, _: &WorkPlace) -> Result<Tree, Failure> {
        no()
    }

    async fn agent_place(&self, _: &WorkPlace) -> Result<AgentPlace, Failure> {
        no()
    }

    async fn test(&self, _: &WorkPlace, _: CancellationToken) -> Result<Cut<bool>, Failure> {
        no()
    }

    async fn newest(&self, _: &WorkPlace) -> Result<Newest, Failure> {
        no()
    }

    async fn commit(&self, _: &WorkPlace, _: &Tree, _: &str) -> Result<Option<Sha>, Failure> {
        no()
    }

    async fn inspect(&self, _: &WorkPlace) -> Result<Vec<WeakId>, Failure> {
        no()
    }

    async fn push(&self, _: &WorkPlace, _: &Sha) -> Result<(), Failure> {
        no()
    }

    async fn remote(&self, _: &WorkPlace) -> Result<Option<Sha>, Failure> {
        no()
    }

    async fn merge_main(&self, _: &WorkPlace) -> Result<Merged, Failure> {
        no()
    }

    async fn leave_merge(&self, _: &WorkPlace, _: Option<&Sha>) -> Result<(), Failure> {
        no()
    }
}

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

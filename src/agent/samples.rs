//! A job for tests.

use std::time::Duration;

use serde_json::json;
use uuid::Uuid;

use super::{Rights, StepJob, StepLimits};
use crate::ai::{Choice, Program};
use crate::domain::work::Conversation;

pub(crate) const CONVERSATION: Uuid = Uuid::from_u128(0x4a11);

pub(crate) fn job() -> StepJob {
    StepJob {
        choice: Choice {
            program: Program::Claude,
            model: None,
            allowed: vec![Program::Claude],
            services: Vec::new(),
            variables: Vec::new(),
        },
        conversation: Conversation {
            id: CONVERSATION,
            is_started: false,
        },
        rights: Rights::Write,
        instructions: "Build this story.".into(),
        data: json!({"story": "PAY-1"}),
        shape: None,
        limits: StepLimits {
            time: Duration::from_secs(3600),
            quiet: Duration::from_secs(600),
            turns: 200,
            dollars: None,
        },
    }
}

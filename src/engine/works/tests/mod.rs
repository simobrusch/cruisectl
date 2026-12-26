//! Whole works in a made-up world, with a clock that only moves when all wait.

mod agents;
mod closing_tests;
mod crash_tests;
mod decision_tests;
mod draft_tests;
mod facts_tests;
mod folders;
mod form_tests;
mod github;
mod login_tests;
mod look_tests;
mod old_tests;
mod private_tests;
mod review_tests;
mod reviewed_tests;
mod saving_tests;
pub(in crate::engine) mod stage;
mod start_tests;
mod story_tests;
pub(in crate::engine) mod team;
mod text_tests;
mod title_tests;
mod together_tests;
mod user_tests;
pub(in crate::engine) mod world;

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use jiff::{SignedDuration, Timestamp};
use tokio::sync::Notify;
use tokio::time::{Instant, sleep};
use tokio_util::sync::CancellationToken;

use self::stage::*;
use self::team::*;
use self::world::*;
use super::*;
use crate::agent::{
    Act, AgentEnd, AgentPlace, Rights, StepJob, StepLimits, StepRunner, TestEnd, TestStop,
};
use crate::ai;
use crate::domain::fixtures;
use crate::domain::pr_text::{Places, accepted, add_part, own_part, part_hash};
use crate::domain::weakened::{Agreed, FilePair, SeenChange, Text, WeakChange, WeakKind, Weakened};
use crate::domain::work::*;
use crate::domain::{
    Check, CheckState, Content, Deed, Effort, Evidence, FailedJob, Failure as WhyFailed, Finding,
    Log, Made, Need as CheckNeed, PartHash, Person, Pr, PrId, PrState as State, RerunWhat, Review,
    Sha, Source, Subject, Verdict as Said,
};
use crate::ports::{
    AboutRepo, Found as Sought, GitHub, GitHubAsk, GitHubFetched, LoginProblem, LoopDeed,
    LoopHands, PortError, PrTexts, Sent, other_login,
};
use crate::pty::Network;
use crate::store::{Loaded, LostWork, Note, NoteKind, StepLine, StepPart, StepResult, Store};

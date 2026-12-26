//! Types shared by the database, the engine, the socket and the UI.
//!
//! Nothing here does I/O or reads a clock.
//!
//! The database keeps most of these types as JSON. If a change makes old rows
//! unreadable, a migration has to empty the cache, which is only a copy. The
//! action log is never emptied, so [`LogEntry`] must always read old entries.

mod account;
mod action;
mod ai_story;
mod attention;
mod checks;
mod clean;
mod closing;
mod copilot_review;
mod criteria;
mod deed;
mod details;
mod draft;
mod edit;
mod entries;
mod likeness;
mod live;
mod merging;
mod new_story;
mod plain;
mod post;
mod pr;
pub mod pr_text;
pub mod proof;
mod quote;
mod ready;
mod repo;
pub mod review;
pub mod review_column;
mod rich;
mod run;
mod run_index;
mod running;
mod session;
mod snapshot;
mod spot;
pub mod sprint_name;
mod sprints;
mod story;
mod subject;
mod unsaved;
mod waiting;
pub mod weakened;
pub mod work;
mod work_time;

#[cfg(test)]
pub(crate) mod fixtures;
#[cfg(test)]
pub(crate) mod samples;

pub use account::JiraAccount;
pub(crate) use account::{cloud_site, github_host, is_github_repo};
pub use action::{Action, Choice, FieldAnswer, FieldAsk, confirmation, sprint_question};
pub use ai_story::{
    AiIdea, AiIdeas, AiNote, AiRequest, AiResult, AiStory, AiTarget, LONGEST_NOTE, MOST_AI_STORIES,
};
pub use attention::{
    ItemRef, WorkItem, WorkList, is_done, is_mergeable, is_unstarted, newest_sessions, work_list,
};
pub use checks::{Check, CheckState, Need, Required, Sha, newest};
pub use clean::{
    AiRemark, Answered, Cleanliness, Evidence, Flaw, Gap, NextStep, OwnAnswer, RemarkId,
    RemarkKind, Repeat, ResolvedThread, cleanliness, settles,
};
pub use closing::closes_nothing;
pub use copilot_review::{CopilotReview, UNREAD_PR, UNREAD_REVIEWERS, UNREAD_REVIEWS};
pub use criteria::{CriteriaReading, criteria, has_definition_of_done, pieces, read_criteria};
pub use deed::{
    Ask, Cancelled, Consent, Deed, DeedId, Doubt, Effort, Ended, Errand, KeptText, Made, MadeItem,
    PartHash, RerunWhat, StartNames, TextRef, is_copilot, question, question_about,
};
pub use details::{Attachment, Linked, RichComment, StoryDetails, Unread};
pub use draft::{LineRemark, Near, ReviewDraft, ReviewKind, SentNote, Side};
pub use edit::{
    Base, Changed, Conflict, ESTIMATE, EditPart, EditStage, HistoryMark, Landed, OpenStory,
    Replaced, SavedChange, StoryChange, StoryValues, TEXT, TITLE, UnsavedEdit, estimate_value,
};
pub use entries::{Entries, valid_line, valid_row};
pub use likeness::Likeness;
pub use live::{
    AgentAnswer, AgentKind, AgentOffer, AgentRepo, AgentRequest, AgentStart, Alone, ByItself,
    Reviewer,
};
pub use merging::{
    MergeBlock, MergeFacts, MergeQueue, MergeState, MergeStatus, ReviewDecision, Rule, merge_state,
};
pub use new_story::{Created, FormField, FormKind, NewStory, StoryForm, cannot_fill_in, is_empty};
pub use plain::{line as plain_line, plain, row as plain_row};
pub use post::{
    Audience, AudienceKind, Closed, PostAnswer, PostForm, PostInput, PostKind, PostNotice,
    PostPage, PostRequest, PostStage, TypedPost, UnsentPost, WorkDay, readers,
};
pub use pr::{AiReview, Link, Pr, PrId, PrState, RemarkHead, Review, ThreadHead, Verdict};
pub use quote::{BAR, in_line, in_quotes, named, quoted};
pub use ready::{Fingerprint, LeftOut, ReadyAnswer, ReadyBy, ReadyRecord};
pub use repo::{Repo, RepoRight};
pub use rich::{
    Block, CUT_NOTE, FILE, IMAGE, LINK, Missing, Span, SpanKind, address_beside, is_cut, missing,
    short_address,
};
pub use run::{Job, Run, RunState, StepState};
pub use run_index::RunIndex;
pub use session::{How, Session, SessionState, Shell, Wants, Why};
pub use snapshot::{
    Actor, Ages, BoardKind, Column, Denied, Limits, LogEntry, ON_BOARD, Pause, Right, Snapshot,
    Sprint, Stage, list_name,
};
pub use spot::{Spot, ranked};
pub use sprints::{
    SprintAnswer, SprintContents, SprintFacts, SprintItem, SprintReport, SprintRequest,
    SprintState, is_same_name,
};
pub use story::{Comment, IssueId, Person, Readiness, Status, StatusId, Story, StoryKey};
pub use subject::{
    ChangeBody, ChangeKind, Changes, Content, Deployment, Deployments, FailedJob, FailedStep,
    Failure, FileChange, Inputs, Log, MergeMethod, MergePlan, MergeWay, NewPr, NoJobs, NoLog,
    Remark, SeenRemark, Subject, Talk, Thread, ThreadId, ThreadKind, ThreadRights, Workflow,
    Workflows,
};
pub use unsaved::{
    DraftDoubt, FoundText, KnownDraft, KnownText, Notice, StoryAnswer, StoryInput, StoryPage,
    StoryRequest, Typing, Unsaved, UnsavedStage, start_of,
};
pub use waiting::{LONGEST_WAIT, too_long_ago};
pub use work_time::{work_minutes, work_time};

// What the readers of GitHub's texts give.
mod finding;
mod hunk;
mod input;

pub use finding::{FilePlace, Finding, LineKind, LogLine, Source};
pub use hunk::{Hunk, Row, RowKind};
pub use input::{Given, Input, InputKind};

//! The open pull requests of a repo, in one question.

use jiff::Timestamp;
use serde::Deserialize;

use super::found::{Denied, Missing};
use super::mentions::mentions;
use crate::clean::clean;
use crate::domain::{
    AiReview, Check, CheckState, Evidence, Gap, Link, MergeFacts, MergeQueue, MergeStatus, Need,
    Person, Pr, PrId, PrState, RepoRight, Review, ReviewDecision, Sha, Verdict, cleanliness,
    merge_state,
};

/// No text names more stories than this, unless it is made to be a burden.
const MOST_KEYS: usize = 100;

/// The fields of a pull request. Comments aren't among them: they would make the
/// question cost eleven times as much.
macro_rules! with_fields {
    ($question:literal, $team:literal) => {
        concat!(
            $question,
            "fragment Shown on PullRequest {
  number url title body isDraft state updatedAt mergedAt closedAt
  headRefName headRefOid baseRefName isCrossRepository headRepositoryOwner { login }
  author { __typename login ...on User { databaseId } ...on Bot { databaseId } }
  mergeable mergeStateStatus reviewDecision isInMergeQueue isMergeQueueEnabled
  reviewRequests(first: 10) {
    totalCount
    nodes { requestedReviewer {
      __typename
      ...on User { databaseId login }
      ...on Bot { databaseId login }
      ...on Mannequin { databaseId login }
",
            $team,
            "
    } }
  }
  latestOpinionatedReviews(first: 10) {
    totalCount
    nodes {
      state submittedAt body commit { oid }
      author { __typename login ...on User { databaseId } ...on Bot { databaseId } }
    }
  }
  reviewThreads(first: 100) { totalCount nodes { isResolved } }
  commits(last: 1) { nodes { commit { oid statusCheckRollup { contexts(first: 100) {
    totalCount
    nodes {
      __typename
      ...on CheckRun {
        databaseId name status conclusion startedAt detailsUrl
        checkSuite {
          app { databaseId }
          workflowRun { databaseId event workflow { databaseId name } }
        }
      }
      ...on StatusContext { context state targetUrl createdAt }
    }
  } } } } }
}"
        )
    };
}

/// The question without the names of teams, and the one with them.
macro_rules! question {
    ($question:literal) => {
        [
            with_fields!($question, ""),
            with_fields!($question, "      ...on Team { databaseId slug }"),
        ]
    };
}

pub(super) fn open_prs(may_read_teams: bool) -> &'static str {
    OPEN_PRS[usize::from(may_read_teams)]
}

pub(super) fn one_pr(may_read_teams: bool) -> &'static str {
    ONE_PR[usize::from(may_read_teams)]
}

/// Those that changed last come first, so that a cut list has the busy ones.
const OPEN_PRS: [&str; 2] = question!(
    "query OpenPrs($owner: String!, $name: String!, $first: Int!, $after: String) {
  repository(owner: $owner, name: $name) {
    viewerPermission
    defaultBranchRef { name }
    pullRequests(
      states: OPEN, first: $first, after: $after,
      orderBy: {field: UPDATED_AT, direction: DESC}
    ) {
      pageInfo { hasNextPage endCursor }
      nodes { ...Shown }
    }
  }
}
"
);

const ONE_PR: [&str; 2] = question!(
    "query OnePr($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    viewerPermission
    defaultBranchRef { name }
    pullRequest(number: $number) { ...Shown }
  }
}
"
);

/// The answer to either question. A repo that is missing makes no sense for
/// neither of them, and then GitHub's reason counts.
#[derive(Debug, Deserialize)]
pub(super) struct Answer<R> {
    pub repository: R,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WithList {
    #[serde(flatten)]
    pub about: About,
    pub pull_requests: List,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WithOne {
    #[serde(flatten)]
    pub about: About,
    pub pull_request: Option<Node>,
}

/// What a repo says about itself.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct About {
    viewer_permission: Option<String>,
    default_branch_ref: Option<Named>,
}

impl About {
    pub fn right(&self) -> RepoRight {
        match self.viewer_permission.as_deref() {
            Some("READ") => RepoRight::Read,
            Some("TRIAGE") => RepoRight::Triage,
            Some("WRITE") => RepoRight::Write,
            Some("MAINTAIN") => RepoRight::Maintain,
            Some("ADMIN") => RepoRight::Admin,
            _ => RepoRight::Unknown,
        }
    }

    pub fn default_branch(&self) -> Option<String> {
        let branch = self.default_branch_ref.as_ref()?;
        Some(branch.name.clone())
    }
}

#[derive(Clone, Debug, Deserialize)]
struct Named {
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct List {
    pub page_info: PageInfo,
    pub nodes: Vec<Option<Node>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PageInfo {
    pub has_next_page: bool,
    pub end_cursor: Option<String>,
}

/// A part of a longer list. What GitHub doesn't give is `null`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Part<T> {
    total_count: usize,
    nodes: Vec<Option<T>>,
}

impl<T> Part<T> {
    fn is_whole(&self) -> bool {
        self.nodes.iter().flatten().count() == self.total_count
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Node {
    number: u32,
    url: String,
    title: String,
    body: String,
    is_draft: bool,
    state: String,
    updated_at: Timestamp,
    merged_at: Option<Timestamp>,
    closed_at: Option<Timestamp>,
    head_ref_name: String,
    head_ref_oid: String,
    base_ref_name: String,
    is_cross_repository: bool,
    head_repository_owner: Option<Owner>,
    author: Option<Account>,
    mergeable: String,
    merge_state_status: String,
    review_decision: Option<String>,
    is_in_merge_queue: Option<bool>,
    is_merge_queue_enabled: Option<bool>,
    review_requests: Option<Part<Request>>,
    latest_opinionated_reviews: Option<Part<Given>>,
    review_threads: Option<Part<Thread>>,
    commits: Option<Commits>,
}

#[derive(Debug, Deserialize)]
struct Owner {
    login: String,
}

/// A person, a bot or a team.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Account {
    #[serde(rename = "__typename")]
    kind: String,
    database_id: Option<u64>,
    #[serde(alias = "slug")]
    login: Option<String>,
}

impl Account {
    /// GitHub doesn't say which scope the name of an `EnterpriseTeam` needs, and a
    /// wrong guess would cost the whole question. So it's never asked for.
    fn is_team(&self) -> bool {
        matches!(&*self.kind, "Team" | "EnterpriseTeam")
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    requested_reviewer: Option<Account>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Given {
    state: String,
    submitted_at: Option<Timestamp>,
    body: String,
    commit: Option<Oid>,
    author: Option<Account>,
}

#[derive(Debug, Deserialize)]
struct Oid {
    oid: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Thread {
    is_resolved: bool,
}

#[derive(Debug, Deserialize)]
struct Commits {
    nodes: Vec<Option<OfPr>>,
}

#[derive(Debug, Deserialize)]
struct OfPr {
    commit: Commit,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Commit {
    oid: String,
    status_check_rollup: Option<Rollup>,
}

#[derive(Debug, Deserialize)]
struct Rollup {
    contexts: Part<Context>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "__typename")]
enum Context {
    #[serde(rename_all = "camelCase")]
    CheckRun {
        database_id: Option<u64>,
        name: String,
        status: String,
        conclusion: Option<String>,
        started_at: Option<Timestamp>,
        details_url: Option<String>,
        check_suite: Option<Suite>,
    },
    #[serde(rename_all = "camelCase")]
    StatusContext {
        context: String,
        state: String,
        target_url: Option<String>,
        created_at: Option<Timestamp>,
    },
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Suite {
    app: Option<Id>,
    workflow_run: Option<WorkflowRun>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Id {
    database_id: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkflowRun {
    database_id: Option<u64>,
    event: Option<String>,
    workflow: Option<Workflow>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Workflow {
    database_id: Option<u64>,
    name: Option<String>,
}

/// What the answer says about one pull request beside its fields.
pub(super) struct Around<'a> {
    pub repo: &'a str,
    pub right: RepoRight,
    /// Names from the settings that count as an AI.
    pub ai_reviewers: &'a [String],
    /// Whether GitHub refused to give its checks.
    pub lacks_checks: bool,
    /// Whether GitHub refused to give something else of it.
    pub lacks_more: bool,
}

/// What GitHub didn't give at this path of an answer or below it.
pub(super) fn denied<'a>(missing: Option<&'a Missing>, path: &str) -> Vec<&'a Denied> {
    let Some(Missing::Denied(denied)) = missing else {
        return Vec::new();
    };
    let is_below = |denied: &&Denied| {
        let rest = denied.path.strip_prefix(path);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    denied.iter().filter(is_below).collect()
}

/// Whether GitHub didn't give the checks, and whether it didn't give anything else,
/// below this path of an answer.
pub(super) fn lacks(missing: Option<&Missing>, path: &str) -> (bool, bool) {
    let below = denied(missing, path);
    let is_check = |denied: &&&Denied| denied.path.contains(".statusCheckRollup");
    let checks = below.iter().filter(is_check).count();
    (checks > 0, checks < below.len())
}

pub(super) fn pr(node: Node, around: &Around) -> Pr {
    let head = Sha(node.head_ref_oid);
    let mut gaps = Vec::new();
    let checks = checks(node.commits, &head, around, &mut gaps);
    let requests = part(node.review_requests, "all reviewers", &mut gaps);
    let given = part(node.latest_opinionated_reviews, "all reviews", &mut gaps);
    let reviewers = reviewers(requests, given, around, &mut gaps);
    if around.lacks_more {
        gaps.push(Gap::SourceFailed("all of the pull request".into()));
    }
    let conflict = match node.mergeable.as_str() {
        "MERGEABLE" => Some(false),
        "CONFLICTING" => Some(true),
        _ => None,
    };
    let threads = node.review_threads.filter(Part::is_whole);
    let open_threads = threads.map(|threads| {
        let open = threads.nodes.iter().flatten();
        let open = open.filter(|thread| !thread.is_resolved).count();
        u32::try_from(open).unwrap_or(u32::MAX)
    });
    let merge = merge_state(&MergeFacts {
        status: status(&node.merge_state_status),
        may_merge: around.right.may_write(),
        draft: node.is_draft,
        conflict,
        review: decision(node.review_decision.as_deref()),
        // They are read once somebody wants to merge. Until then, GitHub's own
        // summary says whether they stop it, but not why.
        rules: Vec::new(),
        code_owner_missing: false,
        last_push_unapproved: false,
        unsigned_commits: false,
        open_threads: open_threads.unwrap_or_default(),
        checks: checks.clone(),
        required: Vec::new(),
        queue: queue(node.is_in_merge_queue, node.is_merge_queue_enabled),
        gaps: gaps_of_merge(&gaps),
    });
    // What proves that it is clean takes more than this question.
    gaps.push(Gap::NotReadYet);
    let proof = cleanliness(&Evidence {
        head: head.clone(),
        checks: checks.clone(),
        runs: None,
        required: Vec::new(),
        ai_remarks: Vec::new(),
        conflict,
        changed_checks: Vec::new(),
        gaps,
    });
    let mut also = Vec::new();
    for mention in mentions(&node.head_ref_name, &node.title, &node.body) {
        if also.len() < MOST_KEYS && !also.contains(&mention.key) {
            also.push(mention.key);
        }
    }
    let branch = if node.is_cross_repository {
        let owner = node.head_repository_owner.map(|owner| owner.login);
        let owner = owner.unwrap_or_else(|| "unknown".into());
        format!("{owner}:{}", node.head_ref_name)
    } else {
        node.head_ref_name
    };
    let state = match node.state.as_str() {
        "OPEN" => PrState::Open,
        "MERGED" => PrState::Merged(node.merged_at.unwrap_or(node.updated_at)),
        _ => PrState::Closed(node.closed_at.unwrap_or(node.updated_at)),
    };
    Pr {
        id: PrId {
            repo: around.repo.into(),
            number: node.number,
        },
        url: node.url,
        story: None,
        link: Link::None,
        also,
        title: clean(&node.title),
        branch,
        head,
        base: node.base_ref_name,
        author: person(node.author.as_ref()),
        draft: node.is_draft,
        state,
        reviewers,
        checks,
        clean: proof,
        merge,
        remarks: None,
        open_threads,
        updated: node.updated_at,
    }
}

/// What is there, with a gap if that isn't all.
fn part<T>(part: Option<Part<T>>, what: &str, gaps: &mut Vec<Gap>) -> Vec<T> {
    if !part.as_ref().is_some_and(Part::is_whole) {
        gaps.push(Gap::SourceFailed(what.into()));
    }
    let nodes = part.into_iter().flat_map(|part| part.nodes);
    nodes.flatten().collect()
}

/// GitHub's own summary knows all reviews.
fn gaps_of_merge(gaps: &[Gap]) -> Vec<Gap> {
    let is_about_checks =
        |gap: &&Gap| matches!(gap, Gap::ChecksNotReadable | Gap::MoreThanWeRead(_));
    gaps.iter().filter(is_about_checks).cloned().collect()
}

fn checks(
    commits: Option<Commits>,
    head: &Sha,
    around: &Around,
    gaps: &mut Vec<Gap>,
) -> Vec<Check> {
    if around.lacks_checks {
        gaps.push(Gap::ChecksNotReadable);
        return Vec::new();
    }
    let commits = commits.into_iter().flat_map(|commits| commits.nodes);
    let newest = commits.flatten().next().map(|of_pr| of_pr.commit);
    let Some(newest) = newest.filter(|commit| commit.oid == head.0) else {
        gaps.push(Gap::SourceFailed("the checks".into()));
        return Vec::new();
    };
    // Without a check, there is no summary of them either.
    let Some(rollup) = newest.status_check_rollup else {
        gaps.push(Gap::NoCheckRan);
        return Vec::new();
    };
    let is_whole = rollup.contexts.is_whole();
    if !is_whole {
        gaps.push(Gap::MoreThanWeRead("checks".into()));
    }
    let contexts = rollup.contexts.nodes.into_iter().flatten();
    let checks: Vec<Check> = contexts.map(check).collect();
    if is_whole && checks.is_empty() {
        gaps.push(Gap::NoCheckRan);
    }
    checks
}

fn check(context: Context) -> Check {
    let none = Check {
        name: String::new(),
        workflow: None,
        workflow_id: None,
        event: None,
        pr: None,
        app: None,
        run: None,
        attempt: None,
        state: CheckState::Other,
        need: Need::Unknown,
        job: None,
        url: None,
        at: None,
    };
    match context {
        Context::CheckRun {
            database_id,
            name,
            status,
            conclusion,
            started_at,
            details_url,
            check_suite,
        } => {
            let (app, run) = check_suite.map_or((None, None), |x| (x.app, x.workflow_run));
            let (run, event, workflow) = run.map_or((None, None, None), |run| {
                (run.database_id, run.event, run.workflow)
            });
            let (workflow_id, workflow) =
                workflow.map_or((None, None), |file| (file.database_id, file.name));
            Check {
                name,
                workflow,
                workflow_id,
                event,
                app: app.and_then(|app| app.database_id),
                run,
                state: state_of_run(&status, conclusion.as_deref()),
                // Only a check of a workflow is one of its jobs.
                job: database_id.filter(|_| run.is_some()),
                url: details_url,
                at: started_at,
                ..none
            }
        }
        Context::StatusContext {
            context,
            state,
            target_url,
            created_at,
        } => Check {
            name: context,
            state: match state.as_str() {
                "EXPECTED" => CheckState::Waiting,
                "PENDING" => CheckState::Running,
                "SUCCESS" => CheckState::Passed,
                "FAILURE" | "ERROR" => CheckState::Failed,
                _ => CheckState::Other,
            },
            url: target_url,
            at: created_at,
            ..none
        },
    }
}

fn state_of_run(status: &str, conclusion: Option<&str>) -> CheckState {
    match (status, conclusion) {
        ("QUEUED" | "PENDING" | "REQUESTED", _) => CheckState::Waiting,
        ("WAITING", _) => CheckState::AwaitingApproval,
        ("IN_PROGRESS", _) => CheckState::Running,
        ("COMPLETED", Some(conclusion)) => match conclusion {
            "SUCCESS" => CheckState::Passed,
            "FAILURE" => CheckState::Failed,
            "NEUTRAL" => CheckState::Neutral,
            "SKIPPED" => CheckState::Skipped,
            "CANCELLED" => CheckState::Cancelled,
            "TIMED_OUT" => CheckState::TimedOut,
            "ACTION_REQUIRED" => CheckState::ActionRequired,
            "STARTUP_FAILURE" => CheckState::StartupFailure,
            "STALE" => CheckState::Stale,
            _ => CheckState::Other,
        },
        _ => CheckState::Other,
    }
}

/// Who was asked and hasn't answered yet, and then who gave a review. Somebody who
/// is asked again has to look again, so an older review doesn't count any more.
fn reviewers(
    requests: Vec<Request>,
    given: Vec<Given>,
    around: &Around,
    gaps: &mut Vec<Gap>,
) -> Vec<Review> {
    let mut reviewers = Vec::new();
    for request in requests {
        // Such as a team that the login may not see.
        let Some(account) = request.requested_reviewer else {
            gaps.push(Gap::SourceFailed("all reviewers".into()));
            continue;
        };
        if account.login.is_none() {
            gaps.push(Gap::SourceFailed("all reviewers".into()));
            // Of any other kind, nobody knows who has to answer.
            if !account.is_team() {
                continue;
            }
        }
        let person = person(Some(&account));
        if is_ai(&account, around.ai_reviewers) {
            gaps.push(Gap::AiReviewPending(person.name.clone()));
        }
        reviewers.push(Review {
            person,
            is_team: account.is_team(),
            verdict: Verdict::Waiting,
            asked: None,
            commit: None,
            ai: None,
        });
    }
    for given in given {
        let author = person(given.author.as_ref());
        let is_asked = |known: &Review| !known.is_team && known.person.id == author.id;
        if reviewers.iter().any(is_asked) {
            continue;
        }
        let is_ai = given.author.is_some_and(|x| is_ai(&x, around.ai_reviewers));
        let mut lines = given
            .body
            .lines()
            .map(|line| clean(line).trim().to_string());
        let first_line = lines.find(|line| !line.is_empty()).unwrap_or_default();
        let effort = None;
        reviewers.push(Review {
            person: author,
            is_team: false,
            verdict: match given.state.as_str() {
                "APPROVED" => Verdict::Approved,
                "CHANGES_REQUESTED" => Verdict::ChangesRequested,
                "DISMISSED" => Verdict::Dismissed,
                _ => Verdict::Commented,
            },
            asked: given.submitted_at,
            commit: given.commit.map(|commit| Sha(commit.oid)),
            ai: is_ai.then_some(AiReview { effort, first_line }),
        });
    }
    reviewers
}

/// GitHub ends the names of bots with `[bot]` in some answers and not in others.
fn is_ai(account: &Account, named: &[String]) -> bool {
    let plain = |name: &str| name.trim_end_matches("[bot]").to_lowercase();
    let login = account.login.as_deref().map(plain);
    let is_named = |login: String| named.iter().any(|name| plain(name) == login);
    account.kind == "Bot" || (!account.is_team() && login.is_some_and(is_named))
}

/// GitHub shows a deleted account as "ghost".
fn person(account: Option<&Account>) -> Person {
    let name = account.and_then(|account| account.login.as_deref());
    let is_team = account.is_some_and(Account::is_team);
    let name = clean(name.unwrap_or(if is_team { "unnamed" } else { "ghost" }));
    let id = account.and_then(|account| account.database_id);
    Person {
        id: id.map_or_else(|| name.clone(), |id| id.to_string()),
        name,
    }
}

fn status(text: &str) -> MergeStatus {
    match text {
        "CLEAN" => MergeStatus::Clean,
        "HAS_HOOKS" => MergeStatus::HasHooks,
        "UNSTABLE" => MergeStatus::Unstable,
        "BEHIND" => MergeStatus::Behind,
        "BLOCKED" => MergeStatus::Blocked,
        "DIRTY" => MergeStatus::Dirty,
        "DRAFT" => MergeStatus::Draft,
        "UNKNOWN" => MergeStatus::Calculating,
        _ => MergeStatus::Other,
    }
}

fn decision(text: Option<&str>) -> ReviewDecision {
    match text {
        None => ReviewDecision::NotNeeded,
        Some("APPROVED") => ReviewDecision::Approved,
        Some("REVIEW_REQUIRED") => ReviewDecision::Missing,
        Some("CHANGES_REQUESTED") => ReviewDecision::ChangesRequested,
        Some(_) => ReviewDecision::Other,
    }
}

fn queue(is_in: Option<bool>, is_enabled: Option<bool>) -> Option<MergeQueue> {
    match (is_in?, is_enabled?) {
        (true, _) => Some(MergeQueue::In),
        (false, true) => Some(MergeQueue::NotIn),
        (false, false) => Some(MergeQueue::Absent),
    }
}

#[cfg(test)]
mod tests;

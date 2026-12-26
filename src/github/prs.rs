//! The open pull requests of a repo, in one question, and what becomes of them
//! together with what was read about one of them in full.

pub(super) mod checks;

use jiff::Timestamp;
use serde::Deserialize;

use super::error::Failed;
use super::found::{Denied, Missing};
use super::mentions::mentions;
use super::one::Full;
use super::rules::Rules;
use crate::clean::clean;
use crate::domain::{
    AiReview, Check, Cleanliness, Evidence, Gap, Link, MergeBlock, MergeFacts, MergeQueue,
    MergeState, MergeStatus, Need, Person, Pr, PrId, PrState, RepoRight, Review, ReviewDecision,
    Sha, StoryKey, UNREAD_PR, UNREAD_REVIEWERS, Verdict, cleanliness, is_copilot, merge_state,
};
use checks::{Checks, Commits};

/// No text names more stories than this, unless it is made to be a burden.
const MOST_KEYS: usize = 100;

/// Who was asked for a review. Only a login that may read teams may ask for their
/// names.
macro_rules! reviewer {
    ($team:literal) => {
        concat!(
            "requestedReviewer {
      __typename
      ...on User { databaseId login }
      ...on Bot { databaseId login }
      ...on Mannequin { databaseId login }
",
            $team,
            "
    }"
        )
    };
}
pub(super) use reviewer;

/// The fields of a check of either kind.
macro_rules! context {
    () => {
        "__typename
      ...on CheckRun {
        databaseId name status conclusion startedAt completedAt detailsUrl
        checkSuite {
          app { databaseId }
          workflowRun { databaseId runAttempt event workflow { databaseId name } }
        }
      }
      ...on StatusContext { context state targetUrl createdAt }"
    };
}
pub(super) use context;

/// The fields of a pull request without its checks. Comments aren't among them: they
/// would make the question about a list cost eleven times as much.
macro_rules! shown {
    ($team:literal) => {
        concat!(
            "fragment Shown on PullRequest {
  number url title body isDraft state updatedAt mergedAt closedAt
  headRefName headRefOid baseRefName isCrossRepository headRepositoryOwner { login }
  author { __typename login ...on User { databaseId } ...on Bot { databaseId } }
  mergeable mergeStateStatus reviewDecision isInMergeQueue isMergeQueueEnabled
  reviewRequests(first: 10) {
    totalCount
    nodes { asCodeOwner ",
            super::prs::reviewer!($team),
            " }
  }
  latestOpinionatedReviews(first: 10) {
    totalCount
    nodes {
      state submittedAt body commit { oid }
      author { __typename login ...on User { databaseId } ...on Bot { databaseId } }
    }
  }
  reviewThreads(first: 100) { totalCount nodes { isResolved } }
}
"
        )
    };
}
pub(super) use shown;

/// A question without the names of teams, and the same with them.
macro_rules! without_and_with_teams {
    ($question:ident) => {
        [
            $question!(""),
            $question!("      ...on Team { databaseId slug }"),
        ]
    };
}
pub(super) use without_and_with_teams;

macro_rules! with_checks {
    ($question:literal, $team:literal) => {
        concat!(
            $question,
            shown!($team),
            "fragment Checked on PullRequest {
  commits(last: 1) { nodes { commit { oid statusCheckRollup { state contexts(first: 100) {
    totalCount
    nodes { ",
            context!(),
            " }
  } } } } }
}"
        )
    };
}

pub(super) fn open_prs(may_read_teams: bool) -> &'static str {
    OPEN_PRS[usize::from(may_read_teams)]
}

pub(super) fn one_pr(may_read_teams: bool) -> &'static str {
    ONE_PR[usize::from(may_read_teams)]
}

/// Those that changed last come first, so that a cut list has the busy ones.
macro_rules! open_prs {
    ($team:literal) => {
        with_checks!(
            "query OpenPrs($owner: String!, $name: String!, $first: Int!, $after: String) {
  repository(owner: $owner, name: $name) {
    viewerPermission
    defaultBranchRef { name }
    pullRequests(
      states: OPEN, first: $first, after: $after,
      orderBy: {field: UPDATED_AT, direction: DESC}
    ) {
      pageInfo { hasNextPage endCursor }
      nodes { ...Shown ...Checked }
    }
  }
}
",
            $team
        )
    };
}

macro_rules! one_pr {
    ($team:literal) => {
        with_checks!(
            "query OnePr($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    viewerPermission
    defaultBranchRef { name }
    pullRequest(number: $number) { ...Shown ...Checked }
  }
}
",
            $team
        )
    };
}

const OPEN_PRS: [&str; 2] = without_and_with_teams!(open_prs);
const ONE_PR: [&str; 2] = without_and_with_teams!(one_pr);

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
pub(super) struct Part<T> {
    pub total_count: usize,
    pub nodes: Vec<Option<T>>,
}

impl<T> Part<T> {
    pub fn is_whole(&self) -> bool {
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
pub(super) struct Account {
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
    #[serde(default)]
    as_code_owner: bool,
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

impl Given {
    fn approves(&self, head: &Sha) -> bool {
        let is_of_head = self.commit.as_ref().is_some_and(|x| x.oid == head.0);
        self.state == "APPROVED" && is_of_head
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct Oid {
    pub oid: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Thread {
    is_resolved: bool,
}

/// A pull request as it was read, before anything is made of it.
#[derive(Debug)]
pub(super) struct Listed {
    pub id: PrId,
    /// What the user may do in its repo.
    pub right: RepoRight,
    node: Node,
    /// What the list says about its checks. `None` if it was read in full.
    pub checks: Option<Checks>,
    /// Whether GitHub refused to give something of it, beside its checks.
    lacks_more: bool,
}

/// What it looked like. Whatever was read in full about it only fits as long as this
/// stays the same. Its checks are not in here: they change more often, and GitHub
/// doesn't call that an update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Mark {
    pub head: Sha,
    pub base: String,
    pub is_draft: bool,
    pub updated: Timestamp,
    /// All threads, and those that nobody has resolved.
    threads: (usize, usize),
}

impl Listed {
    /// From a list. `path` is where it was in the answer, which lacked `missing`.
    pub fn new(
        repo: &str,
        right: RepoRight,
        mut node: Node,
        missing: Option<&Missing>,
        path: &str,
    ) -> Self {
        let (lacks_checks, lacks_more) = lacks(missing, path);
        let checks = checks::of_list(node.commits.take(), &node.head_ref_oid, lacks_checks);
        Self {
            checks: Some(checks),
            lacks_more,
            ..Self::in_full(repo, right, node)
        }
    }

    /// From an answer that says more about its checks than a list, and that keeps by
    /// itself what it lacks.
    pub fn in_full(repo: &str, right: RepoRight, node: Node) -> Self {
        let id = PrId {
            repo: repo.into(),
            number: node.number,
        };
        Self {
            id,
            right,
            node,
            checks: None,
            lacks_more: false,
        }
    }

    pub fn is_open(&self) -> bool {
        self.node.state == "OPEN"
    }

    pub fn mark(&self) -> Mark {
        let threads = self.node.review_threads.as_ref();
        let count = |threads: &Part<Thread>| {
            let open = threads.nodes.iter().flatten();
            let open = open.filter(|thread| !thread.is_resolved);
            (threads.total_count, open.count())
        };
        Mark {
            head: Sha(self.node.head_ref_oid.clone()),
            base: self.node.base_ref_name.clone(),
            is_draft: self.node.is_draft,
            updated: self.node.updated_at,
            threads: threads.map(count).unwrap_or_default(),
        }
    }

    /// Whether it is by this person or waits for their review.
    pub fn concerns(&self, me: &Person) -> bool {
        let requests = self.node.review_requests.iter();
        let asked = requests.flat_map(|part| part.nodes.iter().flatten());
        let asked = asked.filter_map(|request| request.requested_reviewer.as_ref());
        let mut all = asked.chain(self.node.author.as_ref());
        all.any(|account| person(Some(account)).id == me.id)
    }

    /// Whether GitHub still works out if it can be merged. It only begins once
    /// somebody asks.
    pub fn is_unsettled(&self) -> bool {
        self.node.mergeable == "UNKNOWN" || self.node.merge_state_status == "UNKNOWN"
    }

    pub fn author(&self) -> Person {
        person(self.node.author.as_ref())
    }

    /// Those who were asked and haven't answered yet.
    pub fn asked(&self) -> Vec<Person> {
        let requests = self.node.review_requests.iter();
        let requests = requests.flat_map(|part| part.nodes.iter().flatten());
        let accounts = requests.filter_map(|request| request.requested_reviewer.as_ref());
        accounts.map(|account| person(Some(account))).collect()
    }
}

/// What is known about a pull request beside the list.
pub(super) struct Around<'a> {
    /// Names from the settings that count as an AI.
    pub ai_reviewers: &'a [String],
    /// What was read in full, if it still fits.
    pub full: Option<&'a Full>,
    /// Whether that was tried and failed.
    pub has_failed: bool,
    /// Whether checks may still appear that nobody has seen, as after a push.
    pub is_early: bool,
    /// What its base asks for. `None` if that is unknown.
    pub rules: Option<&'a Rules>,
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

/// Whether GitHub says that there is nothing at exactly this path. Something that is
/// missing below it says nothing about the rest.
pub(super) fn is_not_found(missing: Option<&Missing>, path: &str) -> bool {
    let is_it = |denied: &&Denied| denied.path == path && denied.why == Failed::NotFound;
    denied(missing, path).iter().any(is_it)
}

/// Whether GitHub didn't give the checks, and whether it didn't give anything else,
/// at this path of an answer. An error without a place, or with one above this, can
/// be about all that is in there.
fn lacks(missing: Option<&Missing>, path: &str) -> (bool, bool) {
    let below = denied(missing, path);
    let is_check = |denied: &&&Denied| denied.path.contains(".statusCheckRollup");
    let checks = below.iter().filter(is_check).count();
    let is_above = |denied: &Denied| {
        let rest = path.strip_prefix(&denied.path);
        rest.is_some_and(|rest| denied.path.is_empty() || rest.starts_with('.'))
    };
    let above = match missing {
        Some(Missing::Denied(all)) => all.iter().any(is_above),
        _ => false,
    };
    (checks > 0, above || checks < below.len())
}

pub(super) fn pr(listed: Listed, around: &Around) -> Pr {
    with_evidence(listed, around).0
}

/// The same with all that its cleanliness was judged by.
pub(super) fn with_evidence(listed: Listed, around: &Around) -> (Pr, Evidence) {
    let Listed {
        id,
        right,
        mut node,
        checks: own,
        lacks_more,
    } = listed;
    let head = Sha(node.head_ref_oid.clone());
    let full = around.full;
    let mut gaps = Vec::new();
    // What the list says about the checks is newer, but it can be cut.
    let agrees = |own: &Checks| full.is_some_and(|full| own.agree_with(&full.checks));
    let is_proven = full.is_some() && own.as_ref().is_none_or(agrees);
    let own = own.unwrap_or_default();
    let known = full.filter(|_| is_proven).map(|full| &full.checks);
    let known = known.unwrap_or(&own);
    gaps.extend(known.gaps.iter().cloned());
    let checks = checks_with_needs(known, node.number, around);
    let requests = part(node.review_requests.take(), UNREAD_REVIEWERS, &mut gaps);
    let given = part(
        node.latest_opinionated_reviews.take(),
        "all reviews",
        &mut gaps,
    );
    let is_owner_missing = requests.iter().any(|request| request.as_code_owner);
    let is_push_approved = given.iter().any(|given| given.approves(&head));
    let reviewers = reviewers(requests, given, around, &mut gaps);
    if lacks_more || around.has_failed {
        gaps.push(Gap::SourceFailed(UNREAD_PR.into()));
    }
    let facts = MergeFacts {
        code_owner_missing: is_owner_missing,
        last_push_unapproved: !is_push_approved,
        gaps: gaps_of_merge(&gaps),
        ..merge_facts(&node, right, &checks, around)
    };
    let merge = merge_state(&facts);
    let evidence = evidence(&head, &facts, &merge, gaps, is_proven, around);
    let pr = Pr {
        id,
        story: None,
        link: Link::None,
        also: keys(&node),
        title: clean(&node.title),
        branch: branch(&node),
        author: person(node.author.as_ref()),
        draft: node.is_draft,
        state: match node.state.as_str() {
            "OPEN" => PrState::Open,
            "MERGED" => PrState::Merged(node.merged_at.unwrap_or(node.updated_at)),
            _ => PrState::Closed(node.closed_at.unwrap_or(node.updated_at)),
        },
        reviewers,
        clean: cleanliness(&evidence),
        merge,
        checks,
        remarks: full.map(|full| full.heads.clone()),
        open_threads: open_threads(&node),
        // Only the engine remembers what was there before.
        resolved: Vec::new(),
        repeats: full.map(|full| full.repeats.clone()).unwrap_or_default(),
        head,
        url: node.url,
        base: node.base_ref_name,
        updated: node.updated_at,
    };
    (pr, evidence)
}

/// Without what the reviews and the gaps say.
fn merge_facts(node: &Node, right: RepoRight, checks: &[Check], around: &Around) -> MergeFacts {
    let rules = around.rules.cloned().unwrap_or_default();
    MergeFacts {
        status: status(&node.merge_state_status),
        may_merge: right.may_write(),
        draft: node.is_draft,
        conflict: match node.mergeable.as_str() {
            "MERGEABLE" => Some(false),
            "CONFLICTING" => Some(true),
            _ => None,
        },
        review: decision(node.review_decision.as_deref()),
        rules: rules.demands,
        code_owner_missing: false,
        last_push_unapproved: false,
        unsigned_commits: around.full.is_some_and(|full| full.is_unsigned),
        open_threads: open_threads(node).unwrap_or_default(),
        checks: checks.to_vec(),
        required: rules.required,
        queue: queue(node.is_in_merge_queue, node.is_merge_queue_enabled),
        gaps: Vec::new(),
    }
}

/// `is_proven` says whether somebody has looked at these very checks in full.
fn evidence(
    head: &Sha,
    facts: &MergeFacts,
    merge: &MergeState,
    mut gaps: Vec<Gap>,
    is_proven: bool,
    around: &Around,
) -> Evidence {
    // GitHub weighs all that a branch asks for, but doesn't say what is missing.
    let is_fine = matches!(
        facts.status,
        MergeStatus::Clean | MergeStatus::HasHooks | MergeStatus::Unstable
    );
    if !is_fine && around.rules.is_some_and(|rules| rules.has_others) {
        gaps.push(Gap::RequiredUnknown);
    }
    // What nobody can explain may as well be about a check.
    let (blocks, doubts) = match merge {
        MergeState::Ready => (&[][..], &[][..]),
        MergeState::Blocked { by, gaps } => (&by[..], &gaps[..]),
        MergeState::Unknown(gaps) => (&[][..], &gaps[..]),
    };
    if blocks.contains(&MergeBlock::UnknownReason) {
        gaps.push(Gap::RequiredUnknown);
    }
    if doubts.contains(&Gap::MergeStateUnclear) {
        gaps.push(Gap::MergeStateUnclear);
    }
    let (mut ai_remarks, mut changed_checks) = Default::default();
    // That they are unknown is said already, or below.
    let mut runs = Some(Vec::new());
    if let Some(full) = around.full {
        gaps.extend(full.gaps.iter().cloned());
        (ai_remarks, changed_checks) = (full.ai_remarks.clone(), full.changed_checks.clone());
        if is_proven {
            runs.clone_from(&full.runs);
        }
    } else {
        gaps.push(Gap::NotReadYet);
    }
    let mut evidence = Evidence {
        head: head.clone(),
        checks: facts.checks.clone(),
        runs,
        required: facts.required.clone(),
        ai_remarks,
        conflict: facts.conflict,
        changed_checks,
        gaps,
    };
    // Every reason against it can be told at once. That there is none takes a look at
    // everything.
    let is_doubtful = !is_proven || around.is_early;
    if is_doubtful && matches!(cleanliness(&evidence), Cleanliness::Clean(_)) {
        evidence.gaps.push(Gap::NotReadYet);
    }
    evidence
}

/// `None` if GitHub didn't give all of them.
fn open_threads(node: &Node) -> Option<u32> {
    let threads = node
        .review_threads
        .as_ref()
        .filter(|part| part.is_whole())?;
    let open = threads.nodes.iter().flatten();
    let open = open.filter(|thread| !thread.is_resolved).count();
    Some(u32::try_from(open).unwrap_or(u32::MAX))
}

fn branch(node: &Node) -> String {
    let name = &node.head_ref_name;
    if !node.is_cross_repository {
        return name.clone();
    }
    let owner = node.head_repository_owner.as_ref();
    let owner = owner.map_or("unknown", |owner| &owner.login);
    format!("{owner}:{name}")
}

/// The stories that it names.
fn keys(node: &Node) -> Vec<StoryKey> {
    let mut keys = Vec::new();
    for mention in mentions(&node.head_ref_name, &node.title, &node.body) {
        if keys.len() < MOST_KEYS && !keys.contains(&mention.key) {
            keys.push(mention.key);
        }
    }
    keys
}

/// Whether a merge needs each of them, and for which pull request it ran.
fn checks_with_needs(checks: &Checks, number: u32, around: &Around) -> Vec<Check> {
    let is_alone = around.full.is_some_and(|full| full.is_alone);
    let with_need = |check: &Check| {
        let need = |rules: &Rules| {
            let mut required = rules.required.iter();
            if required.any(|required| required.is_met_by(check) == Some(true)) {
                Need::Required
            } else {
                Need::Optional
            }
        };
        let event = check.event.as_deref();
        let is_for_pr = event.is_some_and(|event| event.starts_with("pull_request"));
        Check {
            need: around.rules.map_or(Need::Unknown, need),
            pr: (is_alone && is_for_pr).then_some(number),
            ..check.clone()
        }
    };
    checks.all.iter().map(with_need).collect()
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

/// Who was asked and hasn't answered yet, and then who gave a review. Somebody who
/// is asked again has to look again, so an older review doesn't count any more.
fn reviewers(
    requests: Vec<Request>,
    given: Vec<Given>,
    around: &Around,
    gaps: &mut Vec<Gap>,
) -> Vec<Review> {
    let others = around.full.map_or(&[][..], |full| &full.reviews);
    // What Copilot wrote after an approval isn't in the short list of opinions.
    let is_of_copilot = |review: &Review| is_copilot(&review.person.name);
    let mut reviewers = Vec::new();
    for request in requests {
        // Such as a team that the login may not see.
        let Some(account) = request.requested_reviewer else {
            gaps.push(Gap::SourceFailed(UNREAD_REVIEWERS.into()));
            continue;
        };
        if account.login.is_none() {
            if !account.is_team() {
                // Nobody knows who has to answer.
                gaps.push(Gap::SourceFailed(UNREAD_REVIEWERS.into()));
                continue;
            }
            gaps.push(Gap::SourceFailed("the name of a team".into()));
        }
        let person = person(Some(&account));
        if is_ai(&account, around.ai_reviewers) {
            gaps.push(Gap::AiReviewPending(person.name.clone()));
        }
        let when = around.full.and_then(|full| full.asked_at(&person));
        reviewers.push(Review {
            person,
            is_team: account.is_team(),
            verdict: Verdict::Waiting,
            asked: when,
            commit: None,
            ai: None,
        });
    }
    for given in given {
        let author = person(given.author.as_ref());
        let is_asked = |known: &Review| !known.is_team && is_same(&known.person, &author);
        let has_newer = |other: &Review| is_same(&other.person, &author) && is_of_copilot(other);
        if reviewers.iter().any(is_asked) || others.iter().any(has_newer) {
            continue;
        }
        let is_ai = given.author.is_some_and(|x| is_ai(&x, around.ai_reviewers));
        let first_line = first_line(&given.body);
        let effort = None;
        reviewers.push(Review {
            person: author,
            is_team: false,
            verdict: verdict(&given.state),
            asked: given.submitted_at,
            commit: given.commit.map(|commit| Sha(commit.oid)),
            ai: is_ai.then_some(AiReview { effort, first_line }),
        });
    }
    for other in others {
        let is_known = |known: &Review| !known.is_team && is_same(&known.person, &other.person);
        if !reviewers.iter().any(is_known) {
            reviewers.push(other.clone());
        }
    }
    reviewers
}

/// What a review with this state says.
pub(super) fn verdict(state: &str) -> Verdict {
    match state {
        "APPROVED" => Verdict::Approved,
        "CHANGES_REQUESTED" => Verdict::ChangesRequested,
        "DISMISSED" => Verdict::Dismissed,
        _ => Verdict::Commented,
    }
}

/// The first line that a person would see, as GitHub hides comments in HTML.
pub(super) fn first_line(text: &str) -> String {
    let shown = without_comments(text);
    let mut lines = shown.lines().map(|line| clean(line).trim().to_string());
    lines.find(|line| !line.is_empty()).unwrap_or_default()
}

/// The text without comments in HTML.
fn without_comments(text: &str) -> String {
    let mut shown = String::new();
    let mut rest = text;
    while let Some((before, comment)) = rest.split_once("<!--") {
        shown.push_str(before);
        rest = comment.split_once("-->").map_or("", |(_, after)| after);
    }
    shown + rest
}

/// GitHub ends the names of bots with `[bot]` in some answers and not in others.
fn plain(name: &str) -> String {
    name.trim_end_matches("[bot]").to_lowercase()
}

/// Whether both are one account. Without an ID, only the name can tell.
pub(super) fn is_same(one: &Person, other: &Person) -> bool {
    let lacks_id = |person: &Person| person.id == person.name;
    let is_named_alike = || plain(&one.name) == plain(&other.name);
    one.id == other.id || (lacks_id(one) || lacks_id(other)) && is_named_alike()
}

pub(super) fn is_ai(account: &Account, named: &[String]) -> bool {
    let login = account.login.as_deref().map(plain);
    let is_named = |login: String| named.iter().any(|name| plain(name) == login);
    account.kind == "Bot" || (!account.is_team() && login.is_some_and(is_named))
}

/// GitHub shows a deleted account as "ghost".
pub(super) fn person(account: Option<&Account>) -> Person {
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
pub(super) mod tests;

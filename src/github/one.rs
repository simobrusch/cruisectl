//! A pull request read by itself, with all that a list lacks.

mod said;

use std::sync::Arc;

use jiff::Timestamp;
use serde::Deserialize;
use serde_json::json;

use super::error::Failed;
use super::found::{Found, Missing};
use super::prs::checks::{Checks, Context, Suite, may_go_on, of_contexts, of_suite};
use super::prs::{
    About, Account, Answer, Listed, Mark, Node, Oid, PageInfo, context, denied, is_same, person,
    reviewer, shown, without_and_with_teams,
};
use super::reader::Reader;
use crate::domain::{AiRemark, Check, Gap, Person, PrId, RemarkHead, Review, Talk};
use said::{Comment, Said, Thread, Written};

/// GitHub gives no more at once.
const PER_PAGE: usize = 100;
/// Of each list. Whoever has more has to look at them on GitHub.
const MOST_PAGES: usize = 10;
/// What GitHub lists of the changed files over REST.
const MOST_FILES: usize = 3000;
/// The lists of the question, which each have a cursor and a flag.
const LISTS: [&str; 6] = [
    "threads", "comments", "reviews", "files", "checks", "suites",
];
/// Where the talk about a pull request is kept, after its own path.
pub(super) const TALK: &str = "talk";

macro_rules! whole_pr {
    ($team:literal) => {
        concat!(
            "query WholePr(
  $owner: String!, $name: String!, $number: Int!, $first: Int!
  $isFirst: Boolean!, $signatures: Boolean!
  $threads: String, $with_threads: Boolean!
  $comments: String, $with_comments: Boolean!
  $reviews: String, $with_reviews: Boolean!
  $files: String, $with_files: Boolean!
  $checks: String, $with_checks: Boolean!
  $suites: String, $with_suites: Boolean!
) {
  repository(owner: $owner, name: $name) {
    viewerPermission
    defaultBranchRef { name }
    pullRequest(number: $number) {
      ...Shown @include(if: $isFirst)
      at: headRefOid
      headRef @include(if: $isFirst) {
        associatedPullRequests(states: OPEN, first: 1) { totalCount }
      }
      asked: timelineItems(last: 50, itemTypes: [REVIEW_REQUESTED_EVENT]) @include(if: $isFirst) {
        nodes { ...on ReviewRequestedEvent { createdAt ",
            reviewer!($team),
            " } }
      }
      signatures: commits(last: 100) @include(if: $signatures) {
        totalCount
        nodes { commit { signature { isValid } } }
      }
      threads: reviewThreads(first: $first, after: $threads) @include(if: $with_threads) {
        totalCount
        pageInfo { hasNextPage endCursor }
        nodes {
          id isResolved isOutdated path line originalLine viewerCanReply viewerCanResolve
          comments(first: 50) {
            totalCount
            nodes { id body createdAt state isCopilotCodeReview diffHunk author { ...Who } }
          }
        }
      }
      comments(first: $first, after: $comments) @include(if: $with_comments) {
        totalCount
        pageInfo { hasNextPage endCursor }
        nodes { id body createdAt author { ...Who } }
      }
      reviews(first: $first, after: $reviews) @include(if: $with_reviews) {
        totalCount
        pageInfo { hasNextPage endCursor }
        nodes {
          id body state createdAt submittedAt isCopilotCodeReview copilotCodeReviewEffort
          commit { oid }
          author { ...Who }
        }
      }
      files(first: $first, after: $files) @include(if: $with_files) {
        totalCount
        pageInfo { hasNextPage endCursor }
        nodes { path changeType }
      }
      newest: commits(last: 1) {
        nodes { commit {
          oid
          statusCheckRollup @include(if: $with_checks) {
            state
            contexts(first: $first, after: $checks) {
              totalCount
              pageInfo { hasNextPage endCursor }
              nodes { ",
            context!(),
            " }
            }
          }
          checkSuites(first: $first, after: $suites) @include(if: $with_suites) {
            totalCount
            pageInfo { hasNextPage endCursor }
            nodes {
              status conclusion
              app { databaseId }
              workflowRun {
                databaseId runAttempt createdAt event workflow { databaseId name }
              }
            }
          }
        } }
      }
    }
  }
}
fragment Who on Actor {
  __typename login ...on User { databaseId } ...on Bot { databaseId }
}
",
            shown!($team)
        )
    };
}

const WHOLE_PR: [&str; 2] = without_and_with_teams!(whole_pr);

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WithPage {
    #[serde(flatten)]
    about: About,
    pull_request: Option<Page>,
}

/// One page of each list that isn't at its end yet. The first one has the rest.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    /// The newest commit at that time.
    at: String,
    head_ref: Option<Branch>,
    asked: Option<Nodes<Asked>>,
    signatures: Option<Listing<Signed>>,
    threads: Option<Listing<Thread>>,
    comments: Option<Listing<Comment>>,
    reviews: Option<Listing<Written>>,
    files: Option<Listing<File>>,
    newest: Option<Nodes<OfCommit>>,
    /// Only on the first page.
    #[serde(flatten)]
    node: Option<Node>,
}

#[derive(Debug, Deserialize)]
struct Nodes<T> {
    nodes: Vec<Option<T>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listing<T> {
    total_count: usize,
    page_info: Option<PageInfo>,
    nodes: Vec<Option<T>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Branch {
    associated_pull_requests: Count,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Count {
    total_count: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asked {
    created_at: Option<Timestamp>,
    requested_reviewer: Option<Account>,
}

#[derive(Debug, Deserialize)]
struct Signed {
    commit: WithSignature,
}

#[derive(Debug, Deserialize)]
struct WithSignature {
    signature: Option<Signature>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Signature {
    is_valid: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    path: String,
    change_type: String,
}

#[derive(Debug, Deserialize)]
struct OfCommit {
    commit: Commit,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Commit {
    #[serde(flatten)]
    id: Oid,
    status_check_rollup: Option<Rollup>,
    check_suites: Option<Listing<Suite>>,
}

#[derive(Debug, Deserialize)]
struct Rollup {
    state: String,
    contexts: Listing<Context>,
}

/// What a list doesn't say about a pull request.
#[derive(Debug)]
pub(super) struct Full {
    /// What it looked like then.
    pub mark: Mark,
    pub checks: Checks,
    /// The workflow runs of its newest commit. `None` if they couldn't be read.
    pub runs: Option<Vec<Check>>,
    /// Whether no other open pull request has its branch.
    pub is_alone: bool,
    /// Whether one of its commits lacks a valid signature.
    pub is_unsigned: bool,
    /// Who was asked for a review when, the newest last.
    asked: Vec<(Person, Timestamp)>,
    /// Of those who neither approved nor asked for changes.
    pub reviews: Vec<Review>,
    pub heads: Vec<RemarkHead>,
    pub ai_remarks: Vec<AiRemark>,
    pub changed_checks: Vec<String>,
    /// What couldn't be read, beside the checks.
    pub gaps: Vec<Gap>,
}

impl Full {
    /// Whether another look may tell more although no list shows a change: a run can
    /// end a moment after its last job, and what failed once can work later.
    pub fn is_unfinished(&self) -> bool {
        let has_failed = |gap: &Gap| matches!(gap, Gap::SourceFailed(_));
        let mut gaps = self.gaps.iter().chain(&self.checks.gaps);
        gaps.any(has_failed) || self.runs.as_deref().is_some_and(may_go_on)
    }

    pub fn asked_at(&self, who: &Person) -> Option<Timestamp> {
        let mut asked = self.asked.iter().rev();
        let found = asked.find(|(person, _)| is_same(person, who));
        found.map(|(_, at)| *at)
    }
}

/// What to ask for, and how to understand it.
pub(super) struct Wish<'a> {
    pub teams: bool,
    /// Whether it matters if its commits are signed.
    pub signatures: bool,
    /// Names from the settings that count as an AI.
    pub ai_reviewers: &'a [String],
}

pub(super) enum Read {
    Done(Box<(About, Listed, Full)>),
    /// There is no such pull request.
    Gone,
    /// Somebody pushed meanwhile, so the pages don't belong together.
    Moved,
}

pub(super) async fn read(on: &Reader, id: &PrId, wish: &Wish<'_>) -> Result<Read, Failed> {
    let Some((owner, name)) = id.repo.split_once('/') else {
        return Ok(Read::Gone);
    };
    let mut all = Gathered::default();
    let mut first = None;
    for page in 0..MOST_PAGES {
        let mut variables = json!({
            "owner": owner,
            "name": name,
            "number": id.number,
            "first": PER_PAGE,
            "isFirst": page == 0,
            "signatures": page == 0 && wish.signatures,
        });
        for (list, next) in LISTS.iter().zip(all.next()) {
            variables[format!("with_{list}")] = json!(next != Next::End);
            variables[*list] = match next {
                Next::Page(after) => json!(after),
                Next::End => json!(null),
            };
        }
        let question = WHOLE_PR[usize::from(wish.teams)];
        let found = on.ask::<Answer<WithPage>>(question, variables).await?;
        let (answer, missing) = found.split();
        let path = "repository.pullRequest";
        let Some(mut pr) = answer.repository.pull_request else {
            let mut why = denied(missing.as_ref(), path).into_iter();
            return match why.next().map(|denied| denied.why.clone()) {
                Some(Failed::NotFound) => Ok(Read::Gone),
                Some(why) => Err(why),
                None => Err(Failed::Unreadable("GitHub didn't give it.".into())),
            };
        };
        if page == 0 {
            let node = pr.node.take().ok_or_else(super::error::unreadable)?;
            all.take_first(&mut pr);
            first = Some((answer.repository.about, node, pr.at.clone()));
        }
        let head = first.as_ref().map(|(_, _, head)| head);
        if head != Some(&pr.at) {
            return Ok(Read::Moved);
        }
        all.add(pr, missing.as_ref());
        if all.next().iter().all(|next| *next == Next::End) {
            break;
        }
    }
    let Some((about, node, _)) = first else {
        return Err(super::error::unreadable());
    };
    let pr = Listed::in_full(&id.repo, about.right(), node);
    let moved = files_that_moved(on, id, &all).await?;
    let full = all.finish(on, &pr, moved, wish);
    Ok(Read::Done(Box::new((about, pr, full))))
}

/// How a list goes on.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    /// The page after this cursor. The first one has none.
    Page(Option<String>),
    End,
}

/// The items of a list from all of its pages.
#[derive(Debug)]
struct Gather<T> {
    items: Vec<T>,
    total: usize,
    after: Option<String>,
    has_more: bool,
    /// Whether GitHub didn't give it.
    is_missing: bool,
}

impl<T> Default for Gather<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            total: 0,
            after: None,
            has_more: true,
            is_missing: false,
        }
    }
}

impl<T> Gather<T> {
    fn next(&self) -> Next {
        if self.has_more {
            Next::Page(self.after.clone())
        } else {
            Next::End
        }
    }

    fn add(&mut self, page: Option<Listing<T>>) {
        if !self.has_more {
            return;
        }
        let Some(page) = page else {
            self.has_more = false;
            self.is_missing = true;
            return;
        };
        self.total = page.total_count;
        self.items.extend(page.nodes.into_iter().flatten());
        let next = page.page_info.filter(|page| page.has_next_page);
        let next = next.and_then(|page| page.end_cursor);
        // One that stays the same would never end.
        self.has_more = next.is_some() && next != self.after;
        self.after = next;
    }

    fn is_whole(&self) -> bool {
        !self.is_missing && self.items.len() == self.total
    }

    /// What it lacks, under this name.
    fn gap(&self, what: &str) -> Option<Gap> {
        if self.is_missing {
            Some(Gap::SourceFailed(what.into()))
        } else {
            (!self.is_whole()).then(|| Gap::MoreThanWeRead(what.into()))
        }
    }
}

/// All lists of a pull request.
#[derive(Debug, Default)]
struct Gathered {
    threads: Gather<Thread>,
    comments: Gather<Comment>,
    reviews: Gather<Written>,
    files: Gather<File>,
    checks: Gather<Context>,
    summary: Option<String>,
    suites: Gather<Suite>,
    /// Why there are no checks, if GitHub said so.
    without_checks: Option<Gap>,
    lacks_suites: bool,
    lacks_more: bool,
    others_on_branch: Option<usize>,
    asked: Vec<(Person, Timestamp)>,
    is_unsigned: bool,
}

impl Gathered {
    /// In the order of [`LISTS`].
    fn next(&self) -> [Next; 6] {
        [
            self.threads.next(),
            self.comments.next(),
            self.reviews.next(),
            self.files.next(),
            self.checks.next(),
            self.suites.next(),
        ]
    }

    /// What isn't in lists.
    fn take_first(&mut self, page: &mut Page) {
        let branch = page.head_ref.take();
        self.others_on_branch = branch.map(|branch| branch.associated_pull_requests.total_count);
        let asked = page.asked.take().into_iter().flat_map(|asked| asked.nodes);
        let asked = asked.flatten().filter_map(|asked| {
            let who = asked.requested_reviewer.as_ref()?;
            Some((person(Some(who)), asked.created_at?))
        });
        self.asked = asked.collect();
        self.asked.sort_by_key(|(_, at)| *at);
        if let Some(signed) = page.signatures.take() {
            let mut signed = signed.nodes.iter().flatten();
            let is_valid = |signed: &Signed| {
                let signature = signed.commit.signature.as_ref();
                signature.is_some_and(|signature| signature.is_valid)
            };
            self.is_unsigned = !signed.all(is_valid);
        }
    }

    fn add(&mut self, page: Page, missing: Option<&Missing>) {
        // Nothing else was asked for, so an error without a place counts too.
        let refused = match missing {
            Some(Missing::Denied(denied)) => &denied[..],
            _ => &[],
        };
        let is_about = |part: &str| refused.iter().filter(|x| x.path.contains(part)).count();
        let of_checks = is_about(".statusCheckRollup");
        let of_suites = is_about(".checkSuites");
        self.lacks_suites |= of_suites > 0;
        self.lacks_more |=
            refused.len() > of_checks + of_suites || matches!(missing, Some(Missing::Items));
        self.threads.add(page.threads);
        self.comments.add(page.comments);
        self.reviews.add(page.reviews);
        self.files.add(page.files);
        let commits = page.newest.into_iter().flat_map(|newest| newest.nodes);
        let commit = commits.flatten().next().map(|of| of.commit);
        let commit = commit.filter(|commit| commit.id.oid == page.at);
        let is_known = commit.is_some();
        let (rollup, suites) =
            commit.map_or((None, None), |x| (x.status_check_rollup, x.check_suites));
        if self.checks.has_more && (rollup.is_none() || of_checks > 0) {
            self.without_checks = Some(match () {
                () if of_checks > 0 => Gap::ChecksNotReadable,
                () if is_known => Gap::NoCheckRan,
                () => Gap::SourceFailed("the checks".into()),
            });
        }
        let (summary, contexts) = rollup.map(|x| (x.state, x.contexts)).unzip();
        self.summary = self.summary.take().or(summary);
        self.checks.add(contexts);
        self.suites.add(suites);
    }

    fn finish(self, on: &Reader, pr: &Listed, moved: Moved, wish: &Wish) -> Full {
        let named = [
            self.threads.gap("comments"),
            self.comments.gap("comments"),
            self.reviews.gap("reviews"),
            self.files.gap("changed files"),
            // Runs that GitHub refused are a gap of their own.
            self.suites
                .gap("workflow runs")
                .filter(|_| !self.lacks_suites),
        ];
        let is_cut = named[..3].iter().any(Option::is_some);
        let all = "all of the pull request";
        let refused = self.lacks_more.then(|| Gap::SourceFailed(all.into()));
        let gaps = named.into_iter().flatten().chain(moved.gap);
        let mut gaps: Vec<Gap> = gaps.chain(refused).collect();
        let checks = match self.without_checks {
            Some(gap) => Checks {
                gaps: vec![gap],
                ..Checks::default()
            },
            None => {
                let is_whole = self.checks.is_whole();
                of_contexts(self.checks.items, self.summary, is_whole)
            }
        };
        let runs = self.suites.items.into_iter().filter_map(of_suite);
        let runs = (!self.lacks_suites && !self.suites.is_missing).then(|| runs.collect());
        let said = Said::of(
            self.threads.items,
            self.comments.items,
            self.reviews.items,
            pr,
            wish.ai_reviewers,
            is_cut,
        );
        gaps.extend(said.gaps);
        keep(on, &pr.id, said.talk);
        let is_of_checks = |path: &String| path.starts_with(".github/");
        let files = self.files.items.into_iter().map(|file| file.path);
        let files = files.chain(moved.from).filter(is_of_checks);
        Full {
            mark: pr.mark(),
            checks,
            runs,
            is_alone: self.others_on_branch == Some(1),
            is_unsigned: self.is_unsigned,
            asked: self.asked,
            reviews: said.reviews,
            heads: said.heads,
            ai_remarks: said.ai_remarks,
            changed_checks: files.map(|path| crate::clean::clean(&path)).collect(),
            gaps,
        }
    }
}

/// Whoever opens the comments needs their texts, and the lists only the rest.
fn keep(on: &Reader, id: &PrId, talk: Talk) {
    let Some((owner, name)) = id.repo.split_once('/') else {
        return;
    };
    let remarks = talk.threads.iter().flat_map(|thread| &thread.remarks);
    let size = remarks.map(|remark| remark.text.len() + PER_PAGE).sum();
    let number = id.number.to_string();
    let at = ["repos", owner, name, "pulls", &number, TALK];
    on.keep(&at, TALK, Arc::new(talk), size);
}

/// Where files were before they were moved.
#[derive(Default)]
struct Moved {
    from: Vec<String>,
    gap: Option<Gap>,
}

/// GraphQL doesn't say where a file was before, and one that was taken out of
/// `.github/` weakens the checks like one that was deleted.
async fn files_that_moved(on: &Reader, id: &PrId, all: &Gathered) -> Result<Moved, Failed> {
    #[derive(Deserialize)]
    struct Listed {
        previous_filename: Option<String>,
    }
    let has_moved = |file: &File| file.change_type == "RENAMED";
    let Some((owner, name)) = id.repo.split_once('/') else {
        return Ok(Moved::default());
    };
    if !all.files.items.iter().any(has_moved) {
        return Ok(Moved::default());
    }
    let number = id.number.to_string();
    let parts = ["repos", owner, name, "pulls", &number, "files"];
    let gap = |gap: Gap| Moved {
        from: Vec::new(),
        gap: Some(gap),
    };
    let what = || "changed files".to_string();
    Ok(match on.pages::<Listed>(&parts, &[], MOST_FILES).await {
        Ok(found) => {
            let is_cut = matches!(found, Found::Part(..));
            let (files, _) = found.split();
            Moved {
                from: files
                    .into_iter()
                    .filter_map(|x| x.previous_filename)
                    .collect(),
                gap: is_cut.then(|| Gap::MoreThanWeRead(what())),
            }
        }
        Err(error @ (Failed::Offline | Failed::Login(_) | Failed::Limit { .. })) => {
            return Err(error);
        }
        Err(_) => gap(Gap::SourceFailed(what())),
    })
}

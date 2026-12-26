//! What people and AIs said about a pull request, and what each of them still
//! waits for.

use jiff::Timestamp;
use serde::Deserialize;

use crate::clean::clean;
use crate::domain::{
    AiRemark, AiReview, Answered, FilePlace, Gap, Person, Remark, RemarkHead, RemarkId, RemarkKind,
    Repeat, Review, Row, RowKind, Sha, Talk, ThreadId, ThreadKind, ThreadRights,
};
use crate::github::log_text::first_lines;
use crate::github::patch::patch;
use crate::github::prs::{Account, Oid, Part, first_line, is_ai, is_same, person, verdict};

/// Copilot begins the text of a real review like this. One that it couldn't do has
/// no mark, and only the words tell.
const COPILOT_MARK: &str = "<!-- ccr-overview-v2 -->";
/// So many lines before a remark are enough to see what it is about, if it is about
/// fewer.
const FEW_LINES: usize = 20;
/// More of them would only hide what was said.
const MOST_LINES: usize = 30;

/// Of a thread. [`lists_of_said`] asks for so many.
pub(in crate::github) const MOST_COMMENTS: usize = 50;

/// All that was said, a page of each list. It needs the fragment `Who`.
macro_rules! lists_of_said {
    () => {
        "threads: reviewThreads(first: $first, after: $threads) @include(if: $with_threads) {
        totalCount
        pageInfo { hasNextPage endCursor }
        nodes {
          id isResolved isOutdated path line originalLine originalStartLine
          diffSide startDiffSide subjectType
          viewerCanReply viewerCanResolve viewerCanUnresolve
          comments(first: 50) {
            totalCount
            nodes {
              id body createdAt lastEditedAt state isCopilotCodeReview diffHunk
              author { ...Who }
            }
          }
        }
      }
      comments(first: $first, after: $comments) @include(if: $with_comments) {
        totalCount
        pageInfo { hasNextPage endCursor }
        nodes { id body createdAt lastEditedAt author { ...Who } }
      }
      reviews(first: $first, after: $reviews) @include(if: $with_reviews) {
        totalCount
        pageInfo { hasNextPage endCursor }
        nodes {
          id body state createdAt submittedAt lastEditedAt
          isCopilotCodeReview copilotCodeReviewEffort
          commit { oid }
          author { ...Who }
        }
      }"
    };
}
pub(in crate::github) use lists_of_said;

macro_rules! who {
    () => {
        "fragment Who on Actor {
  __typename login ...on User { databaseId } ...on Bot { databaseId }
}
"
    };
}
pub(in crate::github) use who;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(
    clippy::struct_excessive_bools,
    reason = "separate facts, as GitHub gives them"
)]
pub(in crate::github) struct Thread {
    id: String,
    is_resolved: bool,
    is_outdated: bool,
    path: String,
    line: Option<u32>,
    original_line: Option<u32>,
    /// Only if it is about several lines.
    original_start_line: Option<u32>,
    diff_side: Side,
    start_diff_side: Option<Side>,
    subject_type: String,
    viewer_can_reply: bool,
    viewer_can_resolve: bool,
    viewer_can_unresolve: bool,
    comments: Part<Comment>,
}

impl Thread {
    /// The numbers of its lines in the hunk that GitHub gives with its first comment.
    fn about(&self) -> Option<(u32, u32)> {
        let is_after = |side: Side| side == Side::Right;
        let is_known = self.subject_type == "LINE"
            && is_after(self.diff_side)
            && self.start_diff_side.is_none_or(is_after);
        let last = self.original_line.filter(|_| is_known)?;
        Some((self.original_start_line.unwrap_or(last), last))
    }
}

/// Of a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
enum Side {
    /// Before it.
    Left,
    /// After it.
    Right,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::github) struct Comment {
    id: String,
    body: String,
    created_at: Timestamp,
    last_edited_at: Option<Timestamp>,
    author: Option<Account>,
    /// Only about lines, as is all that follows.
    state: Option<String>,
    #[serde(default)]
    is_copilot_code_review: bool,
    diff_hunk: Option<String>,
}

/// A review with its text.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::github) struct Written {
    id: String,
    body: String,
    state: String,
    created_at: Timestamp,
    submitted_at: Option<Timestamp>,
    last_edited_at: Option<Timestamp>,
    is_copilot_code_review: bool,
    copilot_code_review_effort: Option<String>,
    commit: Option<Oid>,
    author: Option<Account>,
}

impl Written {
    fn at(&self) -> Timestamp {
        self.submitted_at.unwrap_or(self.created_at)
    }

    fn is_draft(&self) -> bool {
        self.state == "PENDING"
    }

    /// Whether it says yes or no, or did so before somebody dismissed it.
    fn is_opinion(&self) -> bool {
        matches!(
            self.state.as_str(),
            "APPROVED" | "CHANGES_REQUESTED" | "DISMISSED"
        )
    }

    fn author(&self) -> Person {
        person(self.author.as_ref())
    }
}

pub(in crate::github) struct Said {
    pub talk: Talk,
    pub heads: Vec<RemarkHead>,
    pub repeats: Vec<Repeat>,
    pub ai_remarks: Vec<AiRemark>,
    /// Of those who neither approved nor asked for changes.
    pub reviews: Vec<Review>,
    pub gaps: Vec<Gap>,
}

/// Who is who in a pull request.
pub(in crate::github) struct Around<'a> {
    pub author: Person,
    /// Those who were asked for a review and haven't answered yet.
    pub asked: Vec<Person>,
    /// The newest commit.
    pub head: &'a str,
    /// Names from the settings that count as an AI.
    pub ai_reviewers: &'a [String],
}

impl Around<'_> {
    /// Whether somebody has to deal with what this account says as with an AI. One
    /// that made the pull request itself doesn't review it.
    fn is_ai(&self, account: Option<&Account>, is_copilot: bool) -> bool {
        let is_own = is_same(&person(account), &self.author);
        is_copilot || !is_own && account.is_some_and(|x| is_ai(x, self.ai_reviewers))
    }
}

impl Said {
    /// `is_cut` says whether there is more than this.
    pub fn of(
        threads: Vec<Thread>,
        comments: Vec<Comment>,
        reviews: Vec<Written>,
        around: &Around,
        is_cut: bool,
    ) -> Self {
        let has_pending_review = reviews.iter().any(Written::is_draft);
        let mut reviews: Vec<_> = reviews.into_iter().filter(|x| !x.is_draft()).collect();
        reviews.sort_by_key(Written::at);
        let mut gaps = Vec::new();
        let is_too_long = |thread: &Thread| !thread.is_resolved && !thread.comments.is_whole();
        let has_long_thread = threads.iter().any(is_too_long);
        if has_long_thread {
            gaps.push(Gap::MoreThanWeRead("comments".into()));
        }
        let doubts = doubts_about_copilot(&reviews, around);
        gaps.extend(doubts.iter().cloned());

        let approvals = reviews.iter().filter(|review| review.state == "APPROVED");
        let approvals: Vec<_> = approvals.map(|x| (x.author(), x.at())).collect();
        let given = who_only_commented(&reviews, around);
        let texts = texts_of(&reviews, doubts.is_empty(), around);
        let threads = threads.into_iter().filter_map(|x| of_lines(x, around));
        let comments = comments.into_iter().map(|x| below(x, around));
        let mut threads: Vec<_> = threads.chain(comments).chain(texts).collect();
        threads.sort_by_key(|thread| thread.remarks[0].at);
        let talk = Talk {
            threads,
            has_pending_review,
            is_cut: is_cut || has_long_thread,
            is_refused: false,
        };
        let talk = talk.with_open(&around.author, &approvals);
        Self {
            heads: talk.heads(),
            repeats: talk.repeats(),
            ai_remarks: talk.ai_remarks(),
            talk,
            reviews: given,
            gaps,
        }
    }
}

/// Why the newest review of Copilot proves nothing. One that it was asked for again
/// is waited for anyway.
fn doubts_about_copilot(reviews: &[Written], around: &Around) -> Vec<Gap> {
    let mut of_copilot = reviews.iter().filter(|x| x.is_copilot_code_review);
    let Some(newest) = of_copilot.next_back() else {
        return Vec::new();
    };
    let who = newest.author();
    if around.asked.iter().any(|asked| is_same(asked, &who)) {
        return Vec::new();
    }
    let commit = newest.commit.as_ref();
    let is_of_head = commit.is_some_and(|commit| commit.oid == around.head);
    let has_effort = newest.copilot_code_review_effort.is_some();
    let who = who.name;
    if !is_of_head {
        vec![Gap::AiReviewOutdated(who)]
    } else if has_effort && newest.body.trim_start().starts_with(COPILOT_MARK) {
        Vec::new()
    } else {
        let says = first_line(&newest.body);
        vec![Gap::AiReviewUnclear { who, says }]
    }
}

/// The newest review of everybody who never said yes or no, and of Copilot in any case:
/// it can look again after an approval, and only its newest review counts.
fn who_only_commented(reviews: &[Written], around: &Around) -> Vec<Review> {
    let mut given: Vec<Review> = Vec::new();
    for review in reviews.iter().rev() {
        let author = review.author();
        let is_known = given.iter().any(|known| is_same(&known.person, &author));
        if is_known || is_same(&author, &around.author) {
            continue;
        }
        let own = || reviews.iter().filter(|x| is_same(&x.author(), &author));
        let is_left_out = if own().any(|x| x.is_copilot_code_review) {
            !review.is_copilot_code_review
        } else {
            own().any(Written::is_opinion)
        };
        if is_left_out {
            continue;
        }
        let is_ai = around.is_ai(review.author.as_ref(), review.is_copilot_code_review);
        let effort = review.copilot_code_review_effort.as_deref();
        given.push(Review {
            person: author,
            is_team: false,
            verdict: verdict(&review.state),
            asked: Some(review.at()),
            commit: review.commit.as_ref().map(|commit| Sha(commit.oid.clone())),
            ai: is_ai.then(|| AiReview {
                effort: effort.map(|effort| clean(effort).to_lowercase()),
                first_line: first_line(&review.body),
            }),
        });
    }
    given.reverse();
    given
}

/// The reviews that have a text, each as a thread of its own. An AI that wants
/// changes has to be dealt with whether it says why or not.
fn texts_of(
    reviews: &[Written],
    is_copilot_proven: bool,
    around: &Around,
) -> Vec<crate::domain::Thread> {
    let newest_of_copilot = reviews.iter().rposition(|x| x.is_copilot_code_review);
    let is_from_ai =
        |review: &Written| around.is_ai(review.author.as_ref(), review.is_copilot_code_review);
    let counts = |review: &Written| {
        let wants_changes = review.state == "CHANGES_REQUESTED" && is_from_ai(review);
        wants_changes || !first_line(&review.body).is_empty()
    };
    let thread = |(index, review): (usize, &Written)| {
        let author = review.author();
        let from_ai = is_from_ai(review);
        let mut later = reviews[index + 1..].iter();
        let is_replaced = from_ai && later.any(|x| x.is_opinion() && is_same(&x.author(), &author));
        let is_copilot = review.is_copilot_code_review;
        // What is wrong with its newest review is told as a doubt, and the older
        // ones are about other commits.
        let is_void = is_copilot && !(is_copilot_proven && newest_of_copilot == Some(index));
        let kind = match review.state.as_str() {
            "CHANGES_REQUESTED" => RemarkKind::ChangesRequested,
            "APPROVED" if from_ai => RemarkKind::Summary,
            _ if is_copilot => RemarkKind::Summary,
            _ => RemarkKind::Thread,
        };
        let is_overtaken = is_replaced && kind != RemarkKind::Thread;
        let is_settled = review.state == "DISMISSED" || is_overtaken || is_void;
        let (text, is_cut) = first_lines(&review.body);
        alone(
            Remark {
                id: RemarkId(review.id.clone()),
                author,
                from_ai,
                kind,
                at: review.at(),
                edited: review.last_edited_at,
                text,
                is_cut,
                answer: is_settled.then_some(Answered::Resolved),
                open: true,
            },
            ThreadKind::Review,
        )
    };
    let reviews = reviews.iter().enumerate();
    let reviews = reviews.filter(|(_, review)| counts(review));
    reviews.map(thread).collect()
}

/// A comment below the pull request.
fn below(comment: Comment, around: &Around) -> crate::domain::Thread {
    alone(remark(comment, false, around), ThreadKind::Conversation)
}

fn remark(comment: Comment, is_resolved: bool, around: &Around) -> Remark {
    let author = comment.author.as_ref();
    let (text, is_cut) = first_lines(&comment.body);
    Remark {
        id: RemarkId(comment.id),
        author: person(author),
        from_ai: around.is_ai(author, comment.is_copilot_code_review),
        kind: RemarkKind::Thread,
        at: comment.created_at,
        edited: comment.last_edited_at,
        text,
        is_cut,
        answer: is_resolved.then_some(Answered::Resolved),
        open: true,
    }
}

/// A remark that can't be answered in a thread.
fn alone(remark: Remark, kind: ThreadKind) -> crate::domain::Thread {
    crate::domain::Thread {
        id: ThreadId(remark.id.0.clone()),
        kind,
        place: None,
        lines: Vec::new(),
        about: None,
        is_resolved: false,
        is_outdated: false,
        can: ThreadRights {
            reply: false,
            resolve: false,
            reopen: false,
        },
        remarks: vec![remark],
    }
}

/// `None` if there is nothing but a draft in it.
fn of_lines(thread: Thread, around: &Around) -> Option<crate::domain::Thread> {
    let about = thread.about();
    let comments = thread.comments.nodes.into_iter().flatten();
    // Nobody but its author sees a draft.
    let is_sent = |comment: &Comment| comment.state.as_deref() != Some("PENDING");
    let comments: Vec<_> = comments.filter(is_sent).collect();
    let hunk = comments.first()?.diff_hunk.clone().unwrap_or_default();
    let remarks = comments.into_iter();
    let remarks = remarks.map(|x| remark(x, thread.is_resolved, around));
    Some(crate::domain::Thread {
        id: ThreadId(thread.id),
        kind: ThreadKind::Lines,
        place: Some(FilePlace {
            path: clean(&thread.path),
            line: thread.line.or(thread.original_line),
        }),
        lines: last_lines(&hunk, about),
        about,
        is_resolved: thread.is_resolved,
        is_outdated: thread.is_outdated,
        can: ThreadRights {
            reply: thread.viewer_can_reply,
            resolve: thread.viewer_can_resolve,
            reopen: thread.viewer_can_unresolve,
        },
        remarks: remarks.collect(),
    })
}

/// GitHub cuts the changes after the line that a remark is about, so they never have
/// all the lines that they promise. `about` has the first and the last line that the
/// remark is about.
fn last_lines(hunk: &str, about: Option<(u32, u32)>) -> Vec<Row> {
    let hunks = patch(hunk).unwrap_or_default().into_iter();
    let is_code = |row: &Row| !matches!(row.kind, RowKind::Cut | RowKind::NoNewline);
    let mut rows: Vec<_> = hunks.flat_map(|hunk| hunk.lines).filter(is_code).collect();
    let is_first = |row: &Row| about.is_some_and(|(first, _)| row.new == Some(first));
    let wanted = rows.iter().position(is_first).map(|at| rows.len() - at);
    let kept = wanted.unwrap_or(0).clamp(FEW_LINES, MOST_LINES);
    rows.split_off(rows.len().saturating_sub(kept))
}

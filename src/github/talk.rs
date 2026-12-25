//! What people and AIs said about a pull request.

use serde::Deserialize;
use serde_json::json;

use super::error::Failed;
use super::one::said::{Around, Comment, Said, Thread, Written, lists_of_said, who};
use super::one::{Gather, Listing, MOST_PAGES, Next, PER_PAGE};
use super::prs::{Account, Answer, Part, denied, person, reviewer};
use super::reader::Reader;
use super::workflows::owner_and_name;
use crate::domain::{PrId, Talk};

/// Of teams, nobody needs the names here.
const TALK: &str = concat!(
    "query Talk(
  $owner: String!, $name: String!, $number: Int!, $first: Int!
  $threads: String, $with_threads: Boolean!
  $comments: String, $with_comments: Boolean!
  $reviews: String, $with_reviews: Boolean!
) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      headRefOid
      author { ...Who }
      reviewRequests(first: 100) { totalCount nodes { ",
    reviewer!(""),
    " } }
      ",
    lists_of_said!(),
    "
    }
  }
}
",
    who!()
);
/// The lists of the question, which each have a cursor and a flag.
const LISTS: [&str; 3] = ["threads", "comments", "reviews"];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WithPage {
    pull_request: Option<Page>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    head_ref_oid: String,
    author: Option<Account>,
    review_requests: Option<Part<Asked>>,
    threads: Option<Listing<Thread>>,
    comments: Option<Listing<Comment>>,
    reviews: Option<Listing<Written>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asked {
    requested_reviewer: Option<Account>,
}

/// `ai_reviewers` has the names from the settings that count as an AI.
pub(super) async fn read(on: &Reader, id: &PrId, ai_reviewers: &[String]) -> Result<Talk, Failed> {
    let (owner, name) = owner_and_name(&id.repo)?;
    let mut threads = Gather::default();
    let mut comments = Gather::default();
    let mut reviews = Gather::default();
    let mut about = None;
    let mut lacks_more = false;
    for _ in 0..MOST_PAGES {
        let mut variables = json!({
            "owner": owner,
            "name": name,
            "number": id.number,
            "first": PER_PAGE,
        });
        let next = [threads.next(), comments.next(), reviews.next()];
        for (list, next) in LISTS.iter().zip(next) {
            variables[format!("with_{list}")] = json!(next != Next::End);
            variables[*list] = match next {
                Next::Page(after) => json!(after),
                Next::End => json!(null),
            };
        }
        let found = on.ask::<Answer<WithPage>>(TALK, variables).await?;
        let (answer, missing) = found.split();
        let Some(page) = answer.repository.pull_request else {
            let why = denied(missing.as_ref(), "repository.pullRequest");
            let why = why.first().map(|denied| denied.why.clone());
            return Err(why.unwrap_or_else(super::error::unreadable));
        };
        lacks_more |= missing.is_some();
        threads.add(page.threads);
        comments.add(page.comments);
        reviews.add(page.reviews);
        about.get_or_insert((page.head_ref_oid, page.author, page.review_requests));
        let next = [threads.next(), comments.next(), reviews.next()];
        if next.iter().all(|next| *next == Next::End) {
            break;
        }
    }
    let (head, author, asked) = about.ok_or_else(super::error::unreadable)?;
    let asked = asked.into_iter().flat_map(|asked| asked.nodes).flatten();
    let asked = asked.filter_map(|asked| asked.requested_reviewer);
    let around = Around {
        author: person(author.as_ref()),
        asked: asked.map(|account| person(Some(&account))).collect(),
        head: &head,
        ai_reviewers,
    };
    let is_whole = threads.is_whole() && comments.is_whole() && reviews.is_whole();
    let said = Said::of(
        threads.items,
        comments.items,
        reviews.items,
        &around,
        !is_whole,
    );
    Ok(Talk {
        is_refused: lacks_more && said.talk.is_cut,
        ..said.talk
    })
}

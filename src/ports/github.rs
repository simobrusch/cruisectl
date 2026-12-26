//! What cruisectl needs from GitHub. Reading and acting are two ports, so that
//! code that only reads can't change anything.

use std::fmt;

use async_trait::async_trait;
use jiff::Timestamp;

use super::{AboutRepo, LoginProblem, NotConnected, PortError};
use crate::domain::{Content, Deed, Evidence, ItemRef, Made, Person, Pr, PrId, Repo, Run, Subject};

/// A run by its name, so that it can be asked for without a list.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RunId {
    /// With its owner, such as `shop/pay`.
    pub repo: String,
    pub id: u64,
}

/// Something that can be asked for by its name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum GitHubItem {
    Pr(PrId),
    Run(RunId),
}

/// A PR's `story` is only what GitHub's texts suggest. The engine decides.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GitHubData {
    pub me: Option<Person>,
    /// Every repo that is watched, also one of which a part is missing. What it
    /// doesn't say about itself then stays as it was.
    pub repos: Vec<Repo>,
    /// The open ones, and those that the caller named.
    pub prs: Vec<Pr>,
    /// The newest ones, and those that the caller named.
    pub runs: Vec<Run>,
}

/// What a fetch has to look at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitHubAsk {
    /// Whether anybody has cruisectl open. If not, less is enough.
    pub watched: bool,
    /// What the user has in front of them, so it has to be new.
    pub on_screen: Option<ItemRef>,
    /// Pull requests to read each by itself, whatever state they are in: they
    /// are not in the open list, or we changed them. With `runs`, they are never
    /// many.
    pub changed: Vec<PrId>,
    /// Runs to read each by itself: the list doesn't reach down to them, and their
    /// state can still change.
    pub runs: Vec<RunId>,
    /// The caller does not have the last answer, so it needs all data.
    pub whole: bool,
}

/// The answer to a fetch.
#[derive(Clone, Debug, PartialEq)]
pub struct GitHubFetched {
    /// `None` if nothing changed since the last answer. Only allowed without
    /// [`GitHubAsk::whole`]. What was asked for by name is as it was then too,
    /// unless it is in `gone`.
    pub data: Option<GitHubData>,
    /// What couldn't be read. `data` has only what was really read now, and the
    /// caller keeps the rest as it was.
    pub missing: Vec<GitHubPart>,
    /// What there is more of than we read. Something that `data` lacks may be there
    /// or not, so the caller asks for it by name.
    pub cut: Vec<GitHubPart>,
    /// What was asked for by name and GitHub doesn't have. It counts without `data`
    /// too. Something that is neither here nor in `data` stays as it was, and is
    /// asked for again.
    pub gone: Vec<GitHubItem>,
    /// What went wrong, for the user.
    pub problems: Vec<String>,
}

/// A part of [`GitHubData`] that can fail alone, with the ID of its repo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitHubPart {
    Prs(String),
    Runs(String),
}

/// What a pull request says about itself.
#[derive(Clone, PartialEq, Eq)]
pub struct PrTexts {
    pub title: String,
    pub body: String,
}

/// Without the texts, which are confidential.
impl fmt::Debug for PrTexts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PrTexts(***)")
    }
}

/// What became of a deed whose answer got lost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Made(Made),
    /// With the reason for the user, if GitHub gave one. This is also for a deed
    /// that GitHub took first, see [`Made::Pending`].
    NotMade(Option<String>),
    /// Only the user can tell, so nobody may send it again without asking.
    Unclear,
}

/// How a deed was sent, for whoever looks for it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sent {
    /// When, by the clock of GitHub: see [`GitHubHands::now`]. Our own clock can be
    /// wrong, and then a comment that is there would count as missing. `None` if
    /// nobody knew GitHub's time.
    pub since: Option<Timestamp>,
    /// What GitHub named when it took the deed, see [`Made::Pending`].
    pub id: Option<String>,
    /// The other logins of the user that may have sent it, as IDs of persons.
    pub earlier: Vec<String>,
}

#[async_trait]
pub trait GitHub: Send + Sync {
    async fn fetch(&self, ask: &GitHubAsk) -> Result<GitHubFetched, PortError>;

    /// Reads this pull request in full as it is now, open or not, and no list. What the
    /// next fetch reads stays the same.
    ///
    /// `None` if its repo doesn't have it. An error says nothing about the pull request,
    /// also if this login may not see the repo. GitHub can need a moment to work out
    /// whether it can be merged, and until then that is unknown.
    async fn pr(&self, id: &PrId) -> Result<Option<Pr>, PortError>;

    /// The same with all that says whether it is clean, for whoever has to act on it.
    async fn pr_with_evidence(&self, _: &PrId) -> Result<Option<(Pr, Evidence)>, PortError> {
        Err(PortError::Refused("This is not available here.".into()))
    }

    /// Reads something that is too long for a fetch, because somebody looks at it.
    async fn look(&self, at: &Subject) -> Result<Content, PortError>;

    /// What a new pull request in this repo has to know about it.
    async fn about_repo(&self, _repo: &str) -> Result<AboutRepo, PortError> {
        Err(PortError::Refused("This is not available here.".into()))
    }

    /// Reads the title and the whole description of a pull request as they are now.
    async fn pr_texts(&self, pr: &PrId) -> Result<PrTexts, PortError>;

    /// The user logged in or out, or changed the settings, so the next call needs
    /// the login that is there now.
    fn login_changed(&self) {}

    /// The user asked for a sync, so a login that failed deserves another try.
    fn try_login_again(&self) {}

    /// The environments of this repo for which a yes is enough, as the settings say
    /// at this moment. None if they can't be read. This can block for as long as the
    /// disk does.
    fn quick_environments(&self, _repo: &str) -> Vec<String> {
        Vec::new()
    }
}

/// Acts in the user's name. Never give this to code that runs for an agent.
///
/// `me` is the ID of the person whom the user saw as logged in. The login can be
/// another one by now without anybody telling us. So whoever implements this has
/// to find out whose the very token is that the request goes out with, and answers
/// [`PortError::NotSent`] if it isn't that of `me`, or if nobody knows.
#[async_trait]
pub trait GitHubHands: Send + Sync {
    /// Sends the deed once and never again. If the pull request has another head
    /// than the deed names, nothing happens. [`PortError::NoAnswer`] means that
    /// nobody knows what became of it.
    ///
    /// GitHub itself compares only some of what a deed names. The rest has to be
    /// read right before the change, and if it is another one by now, the answer is
    /// [`PortError::NotSent`]: the attempt for [`Deed::Rerun`], [`Deed::Cancel`]
    /// and [`Deed::Deploy`], the head for [`Deed::Deploy`] and [`Deed::Review`],
    /// and for [`Deed::DeleteBranch`] that the pull request is merged, that the
    /// branch is its own, still at that commit, not protected and not the default
    /// one.
    async fn make(&self, me: &str, deed: &Deed) -> Result<Made, PortError>;

    /// Looks for a deed that was sent and got no answer. An error only means that
    /// nobody could look, and says nothing about the deed. If somebody else is
    /// logged in than `me`, it is [`PortError::Login`], since only the user can
    /// change that.
    ///
    /// If only the time tells the deed from others, see [`Deed::is_sought_by_time`],
    /// and `since` is missing, neither one that is found nor a missing one proves
    /// anything: the answer is then [`Found::Unclear`]. A deed that GitHub has only taken so
    /// far can come without its texts.
    async fn find_out(&self, me: &str, deed: &Deed, sent: &Sent) -> Result<Found, PortError>;

    /// What time it is for GitHub. It may be a moment too early, but never too late.
    /// It comes from an answer of the last minute, or GitHub is asked now. `None` if
    /// that doesn't work.
    async fn now(&self) -> Option<Timestamp>;
}

/// The answer of [`GitHubHands::find_out`] if somebody else is logged in than the one
/// who sent the deed.
pub fn other_login() -> PortError {
    PortError::Login {
        // The login of now is a good one, it only may not look for this.
        problem: LoginProblem::MissingScope,
        text: "You are logged in to GitHub as somebody else now.".into(),
    }
}

#[async_trait]
impl GitHub for NotConnected {
    async fn fetch(&self, _: &GitHubAsk) -> Result<GitHubFetched, PortError> {
        Self::refuse("GitHub")
    }

    async fn pr(&self, _: &PrId) -> Result<Option<Pr>, PortError> {
        Self::refuse("GitHub")
    }

    async fn look(&self, _: &Subject) -> Result<Content, PortError> {
        Self::refuse("GitHub")
    }

    async fn pr_texts(&self, _: &PrId) -> Result<PrTexts, PortError> {
        Self::refuse("GitHub")
    }
}

#[async_trait]
impl GitHubHands for NotConnected {
    async fn make(&self, _: &str, _: &Deed) -> Result<Made, PortError> {
        Self::refuse("GitHub")
    }

    async fn find_out(&self, _: &str, _: &Deed, _: &Sent) -> Result<Found, PortError> {
        Self::refuse("GitHub")
    }

    async fn now(&self) -> Option<Timestamp> {
        None
    }
}

//! Finds out whose login it is and what it can do, and renews it.

use std::pin::Pin;

use reqwest::Url;
use serde::Deserialize;
use tokio::time::Instant;

use super::budget::Api;
use super::client::Client;
use super::error::{Failed, SCOPES, explain, read_failed, unreadable, words_of_github};
use super::gh::{Gh, NoLogin};
use super::keys::{ByGh, Keys};
use super::line::{Line, Pass, Webs, Whose, get};
use crate::clean::clean;
use crate::clock::since_start;
use crate::config::TokenFrom;
use crate::domain::{Person, github_host};
use crate::engine::log::Hidden;
use crate::http::login::Login;
use crate::http::web::{Reply, Web};
use crate::ports::PortError;
use crate::secrets::{Secret, encoded_forms};

/// What GitHub says with a 403 after too many wrong logins.
const TOO_MANY: &str = "login attempts";

/// Each of them lets a login read teams. GitHub names a scope only if no larger one
/// has it already.
const FOR_TEAMS: [&str; 5] = [
    "read:org",
    "write:org",
    "admin:org",
    "read:discussion",
    "write:discussion",
];

/// Where the login comes from.
#[derive(Clone, Debug)]
pub enum Token {
    /// `gh` is asked for it. `user` is who has to be logged in there.
    Gh { host: String, user: Option<String> },
    /// The user made it for cruisectl.
    Own(Secret),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Gh,
    Classic,
    FineGrained,
    /// Of an app that acts for the user.
    App,
    Other,
}

impl TokenKind {
    fn of(token: &Secret) -> Self {
        let is = |start| token.expose().starts_with(start);
        if is("gho_") {
            Self::Gh
        } else if is("ghp_") {
            Self::Classic
        } else if is("github_pat_") {
            Self::FineGrained
        } else if is("ghu_") {
            Self::App
        } else {
            Self::Other
        }
    }
}

/// What a login can read at best. A single repo can still refuse it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Abilities {
    pub checks: bool,
    /// Whether it may ask for the names of teams. GitHub refuses a whole question
    /// with a field that the login has no scope for.
    pub teams: bool,
    pub notifications: bool,
    pub kind: TokenKind,
}

impl Abilities {
    fn of(token: &Secret, reply: &Reply) -> Self {
        let kind = TokenKind::of(token);
        let scopes = reply.headers.get(SCOPES).and_then(|x| x.to_str().ok());
        let scopes = scopes.unwrap_or_default().split(',').map(str::trim);
        let scopes: Vec<_> = scopes.collect();
        let has = |any: &[&str]| scopes.iter().any(|scope| any.contains(scope));
        // The others have rights instead of scopes. GitHub then only leaves out what
        // they may not see.
        let has_scopes = !matches!(kind, TokenKind::FineGrained | TokenKind::App);
        Self {
            checks: kind != TokenKind::FineGrained,
            teams: !has_scopes || has(&FOR_TEAMS),
            notifications: has_scopes && has(&["repo", "notifications"]),
            kind,
        }
    }

    /// What the user should know before relying on this login.
    pub fn warning(self) -> Option<&'static str> {
        if !self.checks {
            return Some(
                "GitHub doesn't let a fine-grained token read checks, so cruisectl can't tell \
                 whether a pull request is clean. To start, rerun or cancel workflows, it needs \
                 the permission \"Actions: write\". Log in with gh, or use a classic token with \
                 the scopes repo and read:org.",
            );
        }
        (!self.teams).then_some(
            "This login may not read teams, so cruisectl can't name a team that has to \
             review. Log in with gh, or add the scope read:org to your token. \
             If cruisectl is running, sync once with :sync after that.",
        )
    }
}

/// A token and the person it belongs to.
pub(super) struct Held {
    pub token: Secret,
    pub pass: Pass,
    pub owner: Person,
}

pub(super) enum Unknown {
    /// GitHub doesn't accept the token.
    Rejected,
    Other(Failed),
}

#[derive(Deserialize)]
struct User {
    id: u64,
    login: String,
}

/// A client that is logged in.
#[derive(Clone, Debug)]
pub struct Connected {
    pub client: Client,
    /// The ID is GitHub's number, since a name can change its owner.
    pub me: Person,
    pub abilities: Abilities,
    /// Our own token can belong to somebody else than the login of `gh`, so the
    /// user should see which one it is.
    pub source: Source,
}

/// Where the login of a client comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Gh,
    Own,
}

/// The login that somebody wants.
#[derive(Clone, Debug)]
pub struct Wanted {
    /// `github.com`, or one like `example.ghe.com`.
    pub host: String,
    /// Whoever it has to belong to. Any other login is refused.
    pub user: Option<String>,
    pub from: TokenFrom,
    /// The token that the user made for cruisectl.
    pub own: Option<Secret>,
    /// What the log blacks out. Every token gets in there before it is sent, also
    /// one that `gh` renews later.
    pub hidden: Hidden,
    /// The login so far. It goes on if nobody can say whether it is another one now.
    pub old: Option<Connected>,
}

/// What is the same for both ways to log in.
#[derive(Clone, Copy)]
struct Terms<'a> {
    user: Option<&'a str>,
    old: Option<&'a Connected>,
    ends: Instant,
}

impl<'a> Terms<'a> {
    fn new(user: Option<&'a str>, old: Option<&'a Connected>) -> Self {
        let ends = Whose::Nobody.end();
        Self { user, old, ends }
    }

    /// For a token that nobody can ask GitHub about just now. Only the one that we
    /// have already is surely the same person's.
    fn unless_same(&self, token: &Secret, error: Failed) -> Result<Connected, Failed> {
        let old = self.old.filter(|old| old.client.has_token(token));
        old.cloned().ok_or(error)
    }
}

/// A login on its way.
pub type Connecting = Pin<Box<dyn Future<Output = Result<Connected, Failed>> + Send>>;

/// Logs in. If both ways are fine, `gh` comes first and the own token counts only
/// if `gh` has no login: one that GitHub refuses is an error.
pub async fn connect(wanted: Wanted) -> Result<Connected, Failed> {
    connect_as(webs()?, Gh::of_system(), wanted).await
}

pub(crate) async fn connect_as(webs: Webs, gh: &Gh, wanted: Wanted) -> Result<Connected, Failed> {
    let Wanted {
        host,
        user,
        from,
        own,
        hidden,
        old,
    } = wanted;
    let line = line(Webs { hidden, ..webs }, &host)?;
    // The user has deleted or replaced any other token.
    let is_still_there = |old: &&Connected| {
        let is_own = |own| old.client.has_token(own);
        old.source == Source::Gh || own.as_ref().is_some_and(is_own)
    };
    let old = old.as_ref().filter(is_still_there);
    match (from, own) {
        (TokenFrom::Any, own) => first_of(line, gh, own, Terms::new(user.as_deref(), old)).await,
        (TokenFrom::Gh, _) => with_token(line, gh, Token::Gh { host, user }, old).await,
        (TokenFrom::Own, Some(token)) => {
            with_own(line, token, Terms::new(user.as_deref(), old)).await
        }
        (TokenFrom::Own, None) => {
            let text = "There is no token for GitHub yet. Run: cruisectl login github";
            Err(Failed::Login(text.into()))
        }
    }
}

fn webs() -> Result<Webs, Failed> {
    let refused = |error: PortError| Failed::Refused(error.to_string());
    Ok(Webs {
        api: Web::unpacking().map_err(refused)?,
        outside: Web::to_strangers().map_err(refused)?,
        clock: since_start,
        hidden: Hidden::default(),
    })
}

#[cfg(test)]
pub(super) async fn first_that_works(
    webs: Webs,
    gh: &Gh,
    host: &str,
    user: Option<&str>,
    own: Option<Secret>,
) -> Result<Connected, Failed> {
    first_of(line(webs, host)?, gh, own, Terms::new(user, None)).await
}

async fn first_of(
    line: Line,
    gh: &Gh,
    own: Option<Secret>,
    terms: Terms<'_>,
) -> Result<Connected, Failed> {
    match (gh.login(&line.host, terms.user, terms.ends).await, own) {
        (Err(NoLogin::NotInstalled | NoLogin::Nobody), Some(own)) => {
            with_own(line, own, terms).await
        }
        (first, _) => with_gh(line, gh, first, terms).await,
    }
}

#[cfg(test)]
pub(super) async fn connect_over(
    webs: Webs,
    gh: &Gh,
    host: &str,
    token: Token,
) -> Result<Connected, Failed> {
    with_token(line(webs, host)?, gh, token, None).await
}

async fn with_token(
    line: Line,
    gh: &Gh,
    token: Token,
    old: Option<&Connected>,
) -> Result<Connected, Failed> {
    match token {
        Token::Own(token) => with_own(line, token, Terms::new(None, old)).await,
        Token::Gh { host, user } if host.eq_ignore_ascii_case(&line.host) => {
            let terms = Terms::new(user.as_deref(), old);
            let first = gh.login(&line.host, terms.user, terms.ends).await;
            with_gh(line, gh, first, terms).await
        }
        // The token of one host must not go to another one.
        Token::Gh { .. } => Err(wrong_host()),
    }
}

async fn with_own(line: Line, token: Secret, terms: Terms<'_>) -> Result<Connected, Failed> {
    match whose(&line, token.clone(), Whose::Nobody, terms.ends).await {
        Ok(found) => ready(line, None, terms.user, found),
        Err(Unknown::Rejected) => Err(Failed::Login(own_is_refused(&line.host))),
        Err(Unknown::Other(error)) => terms.unless_same(&token, error),
    }
}

/// `gh` renews its token when it is asked, so one that GitHub refuses can be
/// followed by a good one.
async fn with_gh(
    line: Line,
    gh: &Gh,
    first: Result<Secret, NoLogin>,
    terms: Terms<'_>,
) -> Result<Connected, Failed> {
    let Terms { user, old, ends } = terms;
    let mut token = match (first, old) {
        (Ok(token), _) => token,
        // Nobody is logged in there any more, or the keyring is locked: gh says the same.
        (Err(why @ (NoLogin::NotInstalled | NoLogin::Nobody)), _) | (Err(why), None) => {
            return Err(no_login(why, &line.host));
        }
        // It only couldn't say.
        (Err(_), Some(old)) => return Ok(old.clone()),
    };
    let mut found = whose(&line, token.clone(), Whose::Nobody, ends).await;
    if matches!(found, Err(Unknown::Rejected)) {
        let second = gh.login(&line.host, user, ends).await;
        let second = second.map_err(|why| no_login(why, &line.host))?;
        if second.expose() != token.expose() {
            found = whose(&line, second.clone(), Whose::Nobody, ends).await;
            token = second;
        }
    }
    match found {
        Ok(found) => {
            let by_gh = ByGh {
                gh: gh.clone(),
                user: user.map(String::from),
            };
            ready(line, Some(by_gh), user, found)
        }
        Err(Unknown::Rejected) => Err(Failed::Login(gh_is_refused(&line.host))),
        Err(Unknown::Other(error)) => terms.unless_same(&token, error),
    }
}

fn ready(
    line: Line,
    by_gh: Option<ByGh>,
    user: Option<&str>,
    (held, abilities): (Held, Abilities),
) -> Result<Connected, Failed> {
    let me = held.owner.clone();
    if let Some(user) = user.filter(|user| !user.eq_ignore_ascii_case(&me.name)) {
        let user = clean(user);
        return Err(Failed::Login(format!(
            "This GitHub login belongs to {}, but your settings name {user}. \
             Change the settings, or log in as {user}.",
            me.name
        )));
    }
    let source = if by_gh.is_some() {
        Source::Gh
    } else {
        Source::Own
    };
    let client = Client::new(line, Keys::new(held, by_gh));
    Ok(Connected {
        client,
        me,
        abilities,
        source,
    })
}

/// Asks GitHub whose token this is. The answer has to be here before `ends`.
pub(super) async fn whose(
    line: &Line,
    token: Secret,
    who_waits: Whose,
    ends: Instant,
) -> Result<(Held, Abilities), Unknown> {
    let header = zeroize::Zeroizing::new(format!("Bearer {}", token.expose()));
    let login = Login::new(&line.base, &header).ok_or(Unknown::Rejected)?;
    let secrets = encoded_forms(&token);
    line.hidden.add(secrets.clone());
    let pass = Pass { login, secrets };
    let url = line.address(&["user"], &[]).map_err(Unknown::Other)?;
    let reply = line.patiently(Api::Rest, ends, || async {
        let turn = line.turn(Api::Rest, who_waits, ends).await?;
        let sent = line.send(turn, &pass, Api::Rest, get(&url), ends).await;
        sent.map_err(read_failed)
    });
    let reply: Reply = reply.await.map_err(Unknown::Other)?;

    if reply.status == 401 {
        return Err(Unknown::Rejected);
    }
    if !reply.is_success() {
        let error = blocked(&reply);
        let error = error.unwrap_or_else(|| explain(&reply, &line.host, &pass.secrets));
        return Err(Unknown::Other(error));
    }
    let user = serde_json::from_slice::<User>(&reply.body);
    let user = user.map_err(|_| Unknown::Other(unreadable()))?;
    let owner = Person {
        id: user.id.to_string(),
        name: clean(&user.login),
    };
    let abilities = Abilities::of(&token, &reply);
    Ok((Held { token, pass, owner }, abilities))
}

/// Whether GitHub blocks every login for a while, also the right one.
pub(super) fn blocked(reply: &Reply) -> Option<Failed> {
    let words = words_of_github(&reply.body, &[]).filter(|_| reply.status == 403)?;
    words.contains(TOO_MANY).then(|| {
        let text =
            "GitHub blocks this login for a while after too many wrong ones. Try again later.";
        Failed::Login(text.into())
    })
}

fn line(webs: Webs, host: &str) -> Result<Line, Failed> {
    let host = github_host(host).ok_or_else(wrong_host)?;
    let base = Url::parse(&format!("{}://api.{host}", webs.api.scheme()));
    let base = base.map_err(|_| wrong_host())?;
    Ok(Line::new(webs, base, host))
}

fn wrong_host() -> Failed {
    let text = "The GitHub host in your settings isn't valid. \
                Write github.com, or an address like example.ghe.com.";
    Failed::Refused(text.into())
}

pub(super) fn own_is_refused(host: &str) -> String {
    format!(
        "GitHub didn't accept this login. The token may be wrong or expired. \
         Create a new one at https://{host}/settings/tokens, \
         then run: cruisectl login github"
    )
}

pub(super) fn gh_is_refused(host: &str) -> String {
    format!(
        "GitHub didn't accept the login of gh. \
         Log in again with: gh auth login --hostname {host}"
    )
}

pub(super) fn no_login(why: NoLogin, host: &str) -> Failed {
    let text = match why {
        // It isn't over, so this isn't about the login.
        NoLogin::Waits => {
            let text = "gh hasn't answered yet. Your keyring may be waiting to be unlocked. \
                        Unlock it, then try again.";
            return Failed::NoAnswer(text.into());
        }
        NoLogin::NotInstalled => format!(
            "gh isn't installed. Install it from https://cli.github.com and run \
             gh auth login --hostname {host}, or use a token with: cruisectl login github"
        ),
        NoLogin::Nobody => format!(
            "gh has no login for {host}. If your keyring is locked, unlock it and try again. \
             Otherwise log in with: gh auth login --hostname {host}"
        ),
        NoLogin::Expired => format!(
            "The login of gh has expired. \
             Log in again with: gh auth login --hostname {host}"
        ),
        NoLogin::Odd => {
            format!("gh gave no usable login. Check it with: gh auth status --hostname {host}")
        }
    };
    Failed::Login(text)
}

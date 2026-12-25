//! Checks how many files the commits of an agent add or change.

use std::collections::{HashMap, HashSet};

use tokio::time::timeout;

use super::changes::{Changes, Known, changes, few};
use super::error::{GitError, TooBig};
use super::folders::{Folders, FromGit, Id, padded};
use super::sizes::Limits;
use super::stand_in::StandIn;

/// A commit that was counted, or one of the remote.
#[derive(Clone, Default)]
struct Counted {
    root: Id,
    /// At most this, compared with `bases`.
    most: Changes,
    /// The files of the remote's commits that it is built on, the newest first.
    bases: Vec<Id>,
}

/// Fails if one of the commits that `wanted` names adds or changes too many
/// files. They are compared with what the remote has, also if `wanted` leaves out
/// more than that: otherwise each import could add as many again.
pub(super) async fn check_entries(
    stand_in: &StandIn<'_>,
    wanted: &str,
    limits: Limits,
) -> Result<(), GitError> {
    let checked = timeout(stand_in.patience(), check(stand_in, wanted, limits)).await;
    checked.unwrap_or(Err(GitError::TimedOut))
}

async fn check(stand_in: &StandIn<'_>, wanted: &str, limits: Limits) -> Result<(), GitError> {
    let tips = wanted.lines().filter(|line| !line.starts_with('^'));
    let tips: String = tips.map(|line| format!("{line}\n")).collect();
    let known = stand_in.without_known().await?;
    let order = ["--topo-order", "--reverse"];
    let commits = roots(stand_in, &order, &(tips + &known)).await?;
    // The remote can have all of them by now.
    let Some(first) = commits.first() else {
        return Ok(());
    };
    let mut folders = FromGit::new(stand_in, first.id.len() / 2);
    let mut known = Known::new();
    let mut counted = bases(stand_in, &commits).await?;
    for commit in commits {
        let parents = commit.parents.iter().filter_map(|id| counted.get(id));
        let parents: Vec<&Counted> = parents.collect();
        let done = count(&mut folders, &mut known, commit.root, &parents, limits).await?;
        counted.insert(commit.id, done);
    }
    Ok(())
}

struct Listed {
    id: String,
    root: Id,
    parents: Vec<String>,
}

/// The commits that a list for Git names, with their files.
async fn roots(stand_in: &StandIn<'_>, how: &[&str], list: &str) -> Result<Vec<Listed>, GitError> {
    let words = [
        "rev-list",
        "--stdin",
        "--ignore-missing",
        "--no-commit-header",
        "--format=%H %T %P",
    ];
    let call = stand_in.words(&[&words[..], how].concat()).long();
    let call = call.input(stand_in.list(list.as_bytes())?);
    let answer = stand_in.ask(&call).await?;
    let answer = String::from_utf8_lossy(&answer);
    let listed = answer.lines().filter_map(|line| {
        let mut ids = line.split_whitespace().map(str::to_string);
        Some(Listed {
            id: ids.next()?,
            root: id_of(&ids.next()?)?,
            parents: ids.collect(),
        })
    });
    Ok(listed.collect())
}

/// The commits of the remote that these are built on.
async fn bases(
    stand_in: &StandIn<'_>,
    commits: &[Listed],
) -> Result<HashMap<String, Counted>, GitError> {
    let new: HashSet<&str> = commits.iter().map(|x| x.id.as_str()).collect();
    let parents = commits.iter().flat_map(|commit| &commit.parents);
    let known = parents.filter(|id| !new.contains(id.as_str()));
    let list: String = known.map(|id| format!("{id}\n")).collect();
    if list.is_empty() {
        return Ok(HashMap::new());
    }
    let listed = roots(stand_in, &["--no-walk"], &list).await?;
    let bases = listed.into_iter().map(|commit| {
        let base = Counted {
            root: commit.root,
            bases: vec![commit.root],
            ..Counted::default()
        };
        (commit.id, base)
    });
    Ok(bases.collect())
}

/// First only what is new since its parents, since most commits are small. Only
/// if that is too much together with those, all is counted.
async fn count(
    source: &mut (impl Folders + Send),
    known: &mut Known,
    root: Id,
    parents: &[&Counted],
    limits: Limits,
) -> Result<Counted, GitError> {
    let near = few(parents.iter().map(|parent| parent.root));
    // Those that are at the remote themselves come first.
    let (old, new): (Vec<&Counted>, _) = parents.iter().partition(|x| x.bases == [x.root]);
    let bases = old.iter().chain(&new).flat_map(|parent| &parent.bases);
    let bases = few(bases.copied());
    let before = parents
        .iter()
        .fold(Changes::default(), |all, x| all.and(x.most));
    let more = changes(source, known, root, &near, limits).await?;
    let most = more.map(|more| more.and(before));
    let most = match most.filter(|most| most.fit(limits)) {
        Some(most) => most,
        None if near == bases => return Err(TooBig::Files.into()),
        None => {
            let all = changes(source, known, root, &bases, limits).await?;
            all.ok_or(TooBig::Files)?
        }
    };
    Ok(Counted { root, most, bases })
}

fn id_of(text: &str) -> Option<Id> {
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let byte = |[high, low]: &[u8; 2]| u8::try_from(digit(*high)? * 16 + digit(*low)?).ok();
    let bytes: Option<Vec<u8>> = pairs.iter().map(byte).collect();
    let bytes = bytes.filter(|bytes| rest.is_empty() && bytes.len() <= 32)?;
    Some(padded(&bytes))
}

//! Which story a pull request belongs to.

use std::collections::{HashMap, HashSet};

use super::board::find;
use super::deeds::unchanged;
use super::disk::Disk;
use super::state::State;
use super::trouble::Source;
use crate::domain::{Deed, Link, Pr, PrId, StoryKey};
use crate::github::{Mention, Place, mentions};
use crate::store::{PrLink, Store};

/// Keeps what the user said about the story of a pull request, for
/// [`Deed::Link`] and [`Deed::ForgetLink`]. Returns the disk that saves it now.
pub fn keep_link(state: &mut State, deed: &Deed) -> Result<Disk, String> {
    let (pr, said) = match deed {
        Deed::Link { pr, story } => {
            may_link(state, pr, story.as_ref()).map_err(|why| unchanged(&why))?;
            (pr, Some(story.clone()))
        }
        Deed::ForgetLink { pr } => (pr, None),
        _ => return Err(unchanged("This is about no story.")),
    };
    let all = state.links.say(pr, said);
    let save = move |store: &mut Store| {
        all.iter().try_for_each(|(pr, link)| match link {
            Some(link) => store.save_link(link),
            None => store.forget_link(pr),
        })
    };
    state.store.save(Source::SavedLinks, "your link", save);
    Ok(state.store.clone())
}

fn may_link(state: &State, pr: &PrId, story: Option<&StoryKey>) -> Result<(), String> {
    if !state.github.data.prs.iter().any(|known| known.id == *pr) {
        return Err(format!("{pr} isn't among the pull requests any more."));
    }
    let unknown = story.filter(|key| find(&state.shown_stories(), key).is_none());
    unknown.map_or(Ok(()), |key| {
        Err(format!(
            "{key} isn't on your board. Check the key, or sync and try again."
        ))
    })
}

/// Why it belongs to a story, which one that is, and what else it names.
///
/// `stories` are those that Jira has: `UTF-8` looks like a story too. `manual` is
/// what the user said, `Some(None)` if it belongs to no story.
pub fn link(
    mentions: &[Mention],
    stories: &HashSet<StoryKey>,
    manual: Option<&Option<StoryKey>>,
) -> (Link, Option<StoryKey>, Vec<StoryKey>) {
    // They come in the order of what they are worth.
    let known = || mentions.iter().filter(|x| stories.contains(&x.key));
    let (link, story) = match (manual, known().next()) {
        (Some(story), _) => (Link::Manual, story.clone()),
        (None, Some(first)) => (reason(first.place), Some(first.key.clone())),
        (None, None) => (Link::None, None),
    };
    let mut also: Vec<StoryKey> = Vec::new();
    for Mention { key, .. } in known() {
        if story.as_ref() != Some(key) && !also.contains(key) {
            also.push(key.clone());
        }
    }
    (link, story, also)
}

fn reason(place: Place) -> Link {
    match place {
        Place::Branch => Link::Branch,
        Place::Title => Link::Title,
        Place::Body => Link::Guess,
    }
}

/// What the user said about pull requests.
#[derive(Default)]
pub struct Links {
    said: HashMap<PrId, Option<StoryKey>>,
    /// What the disk may lack, `None` for those that have to go.
    unsaved: Vec<(PrId, Option<PrLink>)>,
}

impl Links {
    pub fn load(&mut self, links: impl IntoIterator<Item = PrLink>) {
        let links = links.into_iter().map(|link| (link.pr, link.story));
        self.said.extend(links);
    }

    /// `None` if the branch and the title decide again. Returns all that has to be
    /// saved now, since a new save replaces one that still waits.
    fn say(&mut self, pr: &PrId, said: Option<Option<StoryKey>>) -> Vec<(PrId, Option<PrLink>)> {
        self.unsaved.retain(|(known, _)| known != pr);
        let link = said.map(|story| PrLink {
            pr: pr.clone(),
            story,
        });
        match &link {
            Some(link) => self.load([link.clone()]),
            None => {
                self.said.remove(pr);
            }
        }
        self.unsaved.push((pr.clone(), link));
        self.unsaved.clone()
    }

    pub fn are_saved(&mut self) {
        self.unsaved.clear();
    }

    /// The pull request with its story. As it comes from GitHub, `also` has the
    /// keys of all its texts.
    pub fn linked(&self, pr: Pr, stories: &HashSet<StoryKey>) -> Pr {
        // The branch of a fork comes with its owner, whose name can look like a key.
        let branch = pr.branch.rsplit(':').next().unwrap_or_default();
        let mut named = mentions(branch, &pr.title, "");
        for key in &pr.also {
            if !named.iter().any(|known| known.key == *key) {
                let (key, place) = (key.clone(), Place::Body);
                named.push(Mention { key, place });
            }
        }
        let (link, story, also) = link(&named, stories, self.said.get(&pr.id));
        Pr {
            link,
            story,
            also,
            ..pr
        }
    }
}

#[cfg(test)]
#[path = "linking_tests.rs"]
mod tests;

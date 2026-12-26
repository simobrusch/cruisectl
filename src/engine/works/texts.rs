//! The texts of a work that others get to read: the messages of its commits and its pull
//! request.
//!
//! In a public repository, they tell nothing about the story unless the settings allow it.
//! One that nobody could look at counts as public.

use tokio::time::timeout;

use super::deeds::github_failed;
use super::findings::Findings;
use super::outside::{Failure, RepoTemplate};
use super::saying::Saying;
use super::sent::Kept;
use super::test_run;
use super::words::{LOOK, Words, unread};
use crate::domain::pr_text::{
    Filled, Filling, Naming, PartFacts, Places, Private, SecondReview, Shown, StoryNames,
    SummaryFacts, Template, TemplateAt, TitleStory, accepted, add_part, choose_template, fill,
    headings, name, our_part, reviewed, stricter, summary,
};
use crate::domain::proof::CriterionId;
use crate::domain::review::ReviewAnswer;
use crate::domain::weakened::SeenChange;
use crate::domain::work::StepRecord;
use crate::domain::{PartHash, Sha};
use crate::ports::{AboutRepo, LoopDeed};
use crate::store::{Loaded, Note, NoteKind, SavedWork};

/// Stands for a reason of the user in which something private could still be read.
const NO_REASON: &str = "(left out, since it tells something that isn't public)";

const NO_PR: &str = "nobody knows which pull request it is about";
const NO_TITLE: &str = "there is no other title to try";

/// Another title of the pull request, and the one before it.
pub(super) struct Retitled {
    pub title: String,
    pub was: String,
}

/// What the settings and Jira say for the pull request of a work.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrMeans {
    /// The pattern of its title.
    pub pattern: Option<String>,
    /// The path of its template in the repo.
    pub template: Option<String>,
    /// Whether everybody may read about the story in a public repo.
    pub public_story: bool,
    /// The model that writes the change, if the settings name one.
    pub model: Option<String>,
    /// The work type of the story, such as "Bug", or nothing if nobody knows it.
    pub kind: String,
}

/// All that the texts of one step need.
struct Facts<'a> {
    words: &'a Words,
    saved: &'a SavedWork,
    /// `None` if GitHub didn't tell.
    about: Option<AboutRepo>,
    means: PrMeans,
    places: Places,
    proof: Loaded<Note>,
    review: Option<Review>,
}

/// What a second agent says about the commit.
struct Review {
    answer: ReviewAnswer,
    /// The criteria of the story in its order, if people may read them.
    criteria: Option<Vec<String>>,
}

impl Words {
    async fn facts_for<'a>(
        &'a self,
        saved: &'a SavedWork,
        about: Option<AboutRepo>,
    ) -> Result<Facts<'a>, Failure> {
        let proof = self.book.notes(NoteKind::Proof, saved.work.id).await;
        Ok(Facts {
            words: self,
            saved,
            about,
            means: self.sources.pr(saved).await?,
            places: self.folders.places(&saved.work.place()).await?,
            proof: proof.map_err(|error| unread(&error))?,
            review: None,
        })
    }

    /// `None` if nobody has reviewed the commit, or if the review can't be read whole.
    async fn review_for(&self, facts: &Facts<'_>, head: &Sha) -> Result<Option<Review>, Failure> {
        let (saved, work) = (facts.saved, &facts.saved.work);
        let notes = self.book.notes(NoteKind::Finding, work.id).await;
        let known = Findings::of(&notes.map_err(|error| unread(&error))?, work);
        let Some(answer) = known.whole_review(head).cloned() else {
            return Ok(None);
        };
        let story = async {
            let story = timeout(LOOK, self.sources.story(saved)).await;
            story.ok()?.ok()
        };
        let story = if facts.tells_story() {
            story.await
        } else {
            None
        };
        // It can have others by now, and the review says nothing about those.
        let ids = story.iter().flat_map(|story| &story.criteria);
        let ids = ids.map(|text| CriterionId::of(text));
        let is_same = ids.eq(answer
            .criteria
            .iter()
            .map(|it| it.proposal.criterion.clone()));
        Ok(Some(Review {
            answer,
            criteria: story.filter(|_| is_same).map(|story| story.criteria),
        }))
    }

    /// Nothing waits long for this, since the step can do without it.
    async fn about_soon(&self, saved: &SavedWork) -> Option<AboutRepo> {
        let about = timeout(LOOK, self.github.about_repo(&saved.work.repo)).await;
        about.ok()?.ok()
    }

    /// The headings that the agent can write something for. Without them, the template
    /// stays empty.
    pub(super) async fn headings(&self, saved: &SavedWork) -> Vec<String> {
        let Ok(means) = self.sources.pr(saved).await else {
            return Vec::new();
        };
        let about = self.about_soon(saved).await;
        match self.template(saved, &means, about.as_ref()).await {
            Ok(RepoTemplate::Text(text)) => headings(&text),
            _ => Vec::new(),
        }
    }

    /// The template of the repo, or else the one of its owner for all repos.
    async fn template(
        &self,
        saved: &SavedWork,
        means: &PrMeans,
        about: Option<&AboutRepo>,
    ) -> Result<RepoTemplate, Failure> {
        let place = saved.work.place();
        let wanted = means.template.as_deref();
        let own = self.folders.template(&place, wanted).await?;
        Ok(match (own, about) {
            (RepoTemplate::None, Some(about)) => of_owner(about),
            (own, _) => own,
        })
    }

    pub(super) async fn commit_message(&self, saved: &SavedWork) -> Result<String, Failure> {
        let about = self.about_soon(saved).await;
        Ok(self.facts_for(saved, about).await?.name())
    }

    /// The pull request to open, always as a draft.
    pub(super) async fn opened(
        &self,
        saved: &SavedWork,
        record: &StepRecord,
    ) -> Result<LoopDeed, Failure> {
        let about = self.about(saved).await?;
        let base = about.base.clone();
        let facts = self.facts_for(saved, Some(about)).await?;
        let template = self
            .template(saved, &facts.means, facts.about.as_ref())
            .await?;
        let template = match &template {
            RepoTemplate::None => Template::None,
            RepoTemplate::Text(text) => Template::Text(text),
            RepoTemplate::Several => Template::Several,
            RepoTemplate::Unread => Template::Unread,
        };
        let body = facts.harmless(|saying| {
            let sections = saying.map(Saying::sections).unwrap_or_default();
            let Filled { text, state } = facts.with_private(|x| fill(template, &sections, x));
            let part = facts.part(record, Some(&state), saying)?;
            let body = add_part(&facts.words.hidden.redact(&text), &part);
            body.map_err(|why| last(why.to_string().trim_end_matches('.')))
        })?;
        Ok(LoopDeed::Open {
            repo: saved.work.repo.clone(),
            branch: saved.work.branch.clone(),
            base,
            title: facts.name(),
            body,
        })
    }

    /// Our part of the description. Whoever sends it knows which one it replaces.
    pub(super) async fn described(
        &self,
        saved: &SavedWork,
        record: &StepRecord,
    ) -> Result<LoopDeed, Failure> {
        let pr = saved.work.pr.clone();
        let pr = pr.ok_or_else(|| last(NO_PR))?;
        let about = self.about(saved).await?;
        let mut facts = self.facts_for(saved, Some(about)).await?;
        if let Some(head) = &record.before.head {
            facts.review = self.review_for(&facts, head).await?;
        }
        Ok(LoopDeed::Describe {
            pr,
            part: facts.harmless(|saying| facts.part(record, None, saying))?,
            was: PartHash(None),
        })
    }

    /// Another title for the pull request, after a check has refused ours. `None` if we don't
    /// know ours, or if there is no other one to try.
    pub(super) async fn retitled(&self, saved: &SavedWork) -> Result<Option<Retitled>, Failure> {
        let about = self.about(saved).await?;
        let facts = self.facts_for(saved, Some(about)).await?;
        // Whoever sets a pattern wants exactly that.
        let was = Kept::of(&facts.proof).title();
        let Some(was) = was.filter(|_| facts.means.pattern.is_none()) else {
            return Ok(None);
        };
        let key = facts.tells_story().then_some(saved.work.story.0.as_str());
        let title = stricter(&was, key, &facts.means.kind);
        // The repo can have been a private one when the first title was written.
        let title = title.filter(|title| {
            facts.with_private(|private| {
                private.count_in(title) == 0 && !private.is_title_of_story(title)
            })
        });
        Ok(title.map(|title| Retitled { title, was }))
    }

    pub(super) async fn retitle(&self, saved: &SavedWork) -> Result<LoopDeed, Failure> {
        let pr = saved.work.pr.clone().ok_or_else(|| last(NO_PR))?;
        let new = self.retitled(saved).await?;
        let Retitled { title, was } = new.ok_or_else(|| last(NO_TITLE))?;
        Ok(LoopDeed::Retitle { pr, title, was })
    }

    async fn about(&self, saved: &SavedWork) -> Result<AboutRepo, Failure> {
        let about = self.github.about_repo(&saved.work.repo).await;
        about.map_err(|error| github_failed(&error))
    }
}

/// Another try would bring the same.
fn last(why: &str) -> Failure {
    Failure {
        why: why.into(),
        again: false,
    }
}

fn of_owner(about: &AboutRepo) -> RepoTemplate {
    let names: Vec<&str> = about.templates.iter().map(|one| &*one.name).collect();
    match choose_template(&names) {
        TemplateAt::None => RepoTemplate::None,
        TemplateAt::Several => RepoTemplate::Several,
        TemplateAt::Lost => RepoTemplate::Unread,
        TemplateAt::Path(chosen) => {
            let mut all = about.templates.iter();
            let text = all.find(|one| one.name == chosen);
            let text = text.and_then(|one| one.text.clone());
            text.map_or(RepoTemplate::Unread, RepoTemplate::Text)
        }
    }
}

impl Facts<'_> {
    fn tells_story(&self) -> bool {
        let is_public = self.about.as_ref().and_then(|about| about.is_public);
        is_public == Some(false) || self.means.public_story
    }

    fn site(&self) -> Option<&str> {
        let account = self.saved.beside.account.as_ref();
        account.map(|account| account.site.as_str())
    }

    /// The title that the story had for the agent.
    fn story_title(&self) -> &str {
        let told = self.saved.beside.told.as_ref();
        told.map_or("", |told| &told.title)
    }

    /// What the texts must not tell.
    fn with_private<T>(&self, write: impl FnOnce(&Private<'_>) -> T) -> T {
        let told = self.saved.beside.told.iter();
        let titles = told.flat_map(|told| told.other_titles.iter().chain([&told.title]));
        let titles: Vec<String> = titles.cloned().collect();
        let told = self.saved.beside.told.as_ref();
        let told_texts = told.map_or(&[][..], |told| &told.texts);
        let story = StoryNames {
            titles: &titles,
            texts: told_texts,
            site: self.site(),
        };
        write(&Private {
            places: &self.places,
            story: (!self.tells_story()).then_some(story),
            without_logins: &|text| self.words.hidden.redact(text),
        })
    }

    /// The text with the words of the agents. If they bring something private along, the text
    /// comes without them: what is on GitHub can't be taken back. What a repo has in its own
    /// template is there anyway.
    fn harmless(
        &self,
        write: impl Fn(Option<&Saying>) -> Result<String, Failure>,
    ) -> Result<String, Failure> {
        let with_words = write(Some(&Saying::of(&self.proof)))?;
        let without = write(None)?;
        let is_harmless = self
            .with_private(|private| private.count_in(&with_words) <= private.count_in(&without));
        Ok(if is_harmless { with_words } else { without })
    }

    /// The same for the pull request and the commits.
    fn name(&self) -> String {
        let said = Saying::of(&self.proof).title;
        let habit = self.about.as_ref().map(|about| about.titles.as_slice());
        let story = TitleStory {
            key: &self.saved.work.story.0,
            title: self.story_title(),
            kind: &self.means.kind,
        };
        let name = self.with_private(|private| {
            name(&Naming {
                story,
                private,
                said: said.as_deref(),
                pattern: self.means.pattern.as_deref(),
                habit: habit.unwrap_or_default(),
            })
        });
        self.words.hidden.redact(&name)
    }

    /// Our own part. `template` only comes with the first text, and `saying` is missing if
    /// nobody may get the words of the agents.
    fn part(
        &self,
        record: &StepRecord,
        template: Option<&Filling>,
        saying: Option<&Saying>,
    ) -> Result<String, Failure> {
        let (work, beside) = (&self.saved.work, &self.saved.beside);
        let head = record.before.head.as_ref();
        let head = head.ok_or_else(|| last("nobody knows which commit it is about"))?;
        let files = work.files.committed.as_ref();
        let summary = self.with_private(|private| {
            let review = self.review.as_ref();
            let review = review.map(|Review { answer, criteria }| {
                let shown = if self.tells_story() {
                    Shown::Words(criteria.as_deref())
                } else {
                    Shown::Places
                };
                reviewed(answer, shown, &|text| private.taken_out(text))
            });
            let state = match &review {
                Some(review) => review.review(),
                None if work.reviewed.as_ref() == Some(head) => SecondReview::Unknown,
                None => SecondReview::NotYet,
            };
            let words = review.as_ref().map(|review| review.text.as_str());
            let facts = SummaryFacts {
                commit: head,
                tests: test_run::state(&self.proof, files),
                review: state,
                // In public, it has no words of anybody.
                reviewed: words.filter(|_| saying.is_some() || !self.tells_story()),
                is_clean: work.described.as_ref() == Some(head),
                said: saying.and_then(|saying| saying.summary.as_deref()),
                is_withheld: saying.is_none(),
            };
            summary(&facts, private)
        });
        let seen = beside.weakened.as_ref();
        let seen: Option<Vec<SeenChange>> =
            seen.map(|seen| seen.iter().map(|one| self.agreed(one)).collect());
        let key = &work.story.0;
        let address = self.site().filter(|_| self.tells_story());
        let address = address.map(|site| format!("https://{site}/browse/{key}"));
        let user = self.about.as_ref().map(|about| about.me.name.as_str());
        let part = our_part(&PartFacts {
            key,
            address: address.as_deref(),
            agent: beside.agent.as_deref().unwrap_or_default(),
            model: self.means.model.as_deref(),
            user: user.unwrap_or_default(),
            template,
            summary: &summary,
            accepted: accepted(seen.as_deref()).as_deref(),
        });
        Ok(self.words.hidden.redact(&part))
    }

    /// With a reason of the user that others may read.
    fn agreed(&self, seen: &SeenChange) -> SeenChange {
        let mut seen = seen.clone();
        if let Some(agreed) = &mut seen.agreed {
            agreed.reason = self.with_private(|private| {
                let reason = private.taken_out(&agreed.reason);
                match private.count_in(&reason) {
                    0 => reason,
                    _ => NO_REASON.into(),
                }
            });
        }
        seen
    }
}

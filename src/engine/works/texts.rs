//! The texts of a work that others get to read: the messages of its commits and its pull
//! request.
//!
//! In a public repository, they tell nothing about the story unless the settings allow it.
//! One that nobody could look at counts as public.

use tokio::time::timeout;

use super::deeds::github_failed;
use super::outside::{Failure, RepoTemplate};
use super::saying::Saying;
use super::test_run;
use super::words::{LOOK, Words, unread};
use crate::domain::PartHash;
use crate::domain::pr_text::{
    Filling, Naming, PartFacts, Places, SecondReview, StoryNames, SummaryFacts, Template,
    TemplateAt, TitleStory, accepted, add_part, choose_template, fill, headings, name, our_part,
    summary, without_places, without_story,
};
use crate::domain::weakened::SeenChange;
use crate::domain::work::StepRecord;
use crate::ports::{AboutRepo, LoopDeed};
use crate::store::{Loaded, Note, NoteKind, SavedWork};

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
        })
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
        let filled = fill(template, &facts.saying().sections());
        let part = facts.part(record, Some(&filled.state))?;
        let body = add_part(&self.hidden.redact(&filled.text), &part);
        Ok(LoopDeed::Open {
            repo: saved.work.repo.clone(),
            branch: saved.work.branch.clone(),
            base,
            title: facts.name(),
            body: body.map_err(|why| last(why.to_string().trim_end_matches('.')))?,
        })
    }

    /// Our part of the description. Whoever sends it knows which one it replaces.
    pub(super) async fn described(
        &self,
        saved: &SavedWork,
        record: &StepRecord,
    ) -> Result<LoopDeed, Failure> {
        let pr = saved.work.pr.clone();
        let pr = pr.ok_or_else(|| last("nobody knows which pull request it is about"))?;
        let about = self.about(saved).await?;
        let facts = self.facts_for(saved, Some(about)).await?;
        Ok(LoopDeed::Describe {
            pr,
            part: facts.part(record, None)?,
            was: PartHash(None),
        })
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

    /// Something that a person or an agent wrote on this computer, for others.
    fn for_others(&self, text: &str) -> String {
        let text = without_places(text, &self.places);
        let text = if self.tells_story() {
            text
        } else {
            let story = StoryNames {
                key: &self.saved.work.story.0,
                title: self.story_title(),
                site: self.site(),
            };
            without_story(&text, &story)
        };
        self.words.hidden.redact(&text)
    }

    fn saying(&self) -> Saying {
        Saying::of(&self.proof).map(|text| self.for_others(text))
    }

    /// The same for the pull request and the commits.
    fn name(&self) -> String {
        // The name decides by itself what a title may say about the story, and has to see
        // whether this one repeats it.
        let said = Saying::of(&self.proof).title;
        let said = said.map(|said| without_places(&said, &self.places));
        let habit = self.about.as_ref().map(|about| about.titles.as_slice());
        let name = name(&Naming {
            story: TitleStory {
                key: &self.saved.work.story.0,
                title: self.story_title(),
                kind: &self.means.kind,
            },
            site: self.site(),
            tells_story: self.tells_story(),
            said: said.as_deref(),
            pattern: self.means.pattern.as_deref(),
            habit: habit.unwrap_or_default(),
        });
        self.words.hidden.redact(&name)
    }

    /// Our own part. `template` only comes with the first text.
    fn part(&self, record: &StepRecord, template: Option<&Filling>) -> Result<String, Failure> {
        let (work, beside) = (&self.saved.work, &self.saved.beside);
        let head = record.before.head.as_ref();
        let head = head.ok_or_else(|| last("nobody knows which commit it is about"))?;
        // Only the newest commit has the files that the work knows.
        let files = work.files.committed.as_ref();
        let files = files.filter(|_| work.head.as_ref() == Some(head));
        let saying = self.saying();
        let summary = summary(&SummaryFacts {
            commit: head,
            tests: test_run::state(&self.proof, files),
            review: self.review(),
            reviewed: None,
            is_clean: work.described.as_ref() == Some(head),
            said: saying.summary.as_deref(),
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
            agreed.reason = self.for_others(&agreed.reason);
        }
        seen
    }

    /// Its points aren't read yet, so nobody can say how it ended.
    fn review(&self) -> SecondReview {
        match &self.saved.work.reviewed {
            None => SecondReview::NotYet,
            Some(_) => SecondReview::Unknown,
        }
    }
}

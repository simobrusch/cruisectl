//! The way of a draft to Jira: search, save, create.

use jiff::{SignedDuration, Timestamp};
use uuid::Uuid;

use super::super::text::{Label, OFFLINE, one_line};
use super::claim::{Claimed, Typed};
use super::desk::{at_stage, remarks};
use super::{Account, Engine, GONE, IS_SENT, State};
use crate::domain::sprint_name::{id_if_needed, in_text};
use crate::domain::{Created, NewStory, StoryAnswer, in_line, quoted};
use crate::ports::PortError;
use crate::story_draft::{Draft, DraftStage};

/// The most characters that Jira takes for a title.
const LONGEST_TITLE: usize = 255;
/// If a draft was saved longer ago than this, the computer slept or the disk was
/// very slow. A search may have looked for the story by now.
const FRESH: SignedDuration = SignedDuration::from_secs(30);
/// The other one may be a story already.
pub(super) const COPIED: &str = "Another cruisectl changed or sent this story meanwhile, so nothing was \
                      sent. What you typed is a draft of its own now. Look for the other one \
                      before you create this one.";

const UNPLACED: &str = "Jira hasn't said yet what this story needs. Close it and open it again.";
const TOO_EARLY: &str = "Nothing was sent, because an earlier try may still show up in Jira. That can \
                         take two minutes, so try again then.";
const TRIED: &str = "An earlier try may have created this story, though Jira didn't show it so far. \
                     Create it again?";

/// What the user said yes to.
#[derive(Clone, Copy)]
pub(super) struct Asked {
    pub agreed: bool,
    pub confirmed: bool,
}

/// How a try to create the story ended.
enum Try {
    Made(Created),
    /// Surely nothing was created, and why.
    Not(String),
    Unknown,
}

impl Engine {
    /// Creates the story and returns once Jira has answered. Goes on even if the
    /// caller stops waiting.
    pub(super) async fn send_story(
        &self,
        account: &Account,
        id: Uuid,
        typed: Typed<'_>,
        asked: Asked,
    ) -> StoryAnswer {
        let claim = match self.claim(account, id, typed).await {
            Claimed::Draft(claim) => claim,
            Claimed::Created(text) => {
                self.remove_texts(&typed.typing.edited).await;
                return StoryAnswer::Done(text);
            }
        };
        // Whatever happens next, the text is safe.
        let kept = self
            .save_draft(account, claim.id, |draft| typed.in_draft(draft))
            .await;
        let (draft, saved) = match kept {
            Ok(kept) => kept,
            Err((id, why)) => return StoryAnswer::NotSent { id, why },
        };
        self.remove_texts(&typed.typing.edited).await;
        let id = draft.id;
        if let Some(why) = claim.moved {
            self.lock().forget_doubt(id, account);
            return StoryAnswer::NotSent { id, why };
        }
        if saved.copied.is_some() {
            let why = COPIED.into();
            return StoryAnswer::NotSent { id, why };
        }
        if let Some(why) = self.lock().objection(&draft, account) {
            return StoryAnswer::NotSent { id, why };
        }
        let problems = draft.problems();
        if let Some(problem) = problems.iter().find(|problem| problem.must_change) {
            let why = format!("Line {}: {}", problem.line, problem.message);
            return StoryAnswer::NotSent { id, why };
        }
        if self.is_too_early(&draft) {
            let why = TOO_EARLY.into();
            return StoryAnswer::NotSent { id, why };
        }
        let doubt = self.lock().doubt(id, account);
        let made = self
            .same_note(&draft)
            .filter(|why| doubt.as_ref() != Some(why));
        let doubts = doubt.into_iter().chain(made).chain(remarks(&draft));
        let doubts: Vec<String> = doubts.collect();
        if !asked.agreed && !doubts.is_empty() {
            return StoryAnswer::NeedsAgreement(doubts);
        }
        if !asked.confirmed {
            let public = self.lock().public_question(&draft);
            let tried = draft.may_be_a_story().then(|| TRIED.to_string());
            let questions: Vec<String> = tried.into_iter().chain(public).collect();
            if !questions.is_empty() {
                return StoryAnswer::NeedsConfirmation(questions.join(" "));
            }
        }
        self.create_story(account, draft.confirmed()).await
    }

    /// What to say if there is another story or draft from the same note.
    pub(super) fn same_note(&self, draft: &Draft) -> Option<String> {
        let now = self.desk().map(|desk| desk.store.now());
        self.lock().same_note(draft, now, &[])
    }

    /// Whether Jira may still be about to show the story of an earlier try.
    fn is_too_early(&self, draft: &Draft) -> bool {
        let now = self.desk().map(|desk| desk.store.now());
        draft.may_be_a_story() && now.is_none_or(|now| !draft.may_be_missing(now))
    }

    /// The caller has the turn of the draft, which is as on disk.
    pub(super) async fn create_story(&self, account: &Account, draft: Draft) -> StoryAnswer {
        let id = draft.id;
        self.show_sending(account, id, true);
        let answer = self.search_and_create(account, draft).await;
        self.show_sending(account, id, false);
        answer
    }

    async fn search_and_create(&self, account: &Account, draft: Draft) -> StoryAnswer {
        let id = draft.id;
        match self.find_story(account, &draft).await {
            Ok(None) => {}
            Ok(Some((mark, created))) => {
                return self
                    .finish_story(account, &draft, mark, created, true)
                    .await;
            }
            Err(error) => {
                let why = format!(
                    "Nothing was sent, because Jira couldn't be searched for an earlier try. \
                     {error}"
                );
                return StoryAnswer::NotSent { id, why };
            }
        }
        let confirmed = draft.clone();
        let sending = |now: &Draft| at_stage(&confirmed.with_typed(now), DraftStage::Sent);
        let (draft, saved) = match self.save_draft(account, id, sending).await {
            Ok(saved) => saved,
            Err((id, why)) => return StoryAnswer::NotSent { id, why },
        };
        if !saved.may_be_sent() {
            let why = IS_SENT.into();
            return StoryAnswer::NotSent { id, why };
        }
        match self.try_once(account, &draft).await {
            Try::Made(created) => {
                let mark = draft.mark;
                self.finish_story(account, &draft, mark, created, false)
                    .await
            }
            Try::Not(why) => self.refused(account, &draft, why).await,
            Try::Unknown => {
                self.log_story(&draft, "Jira's answer got lost");
                self.seek(id, account.clone());
                StoryAnswer::Failed(
                    "Jira's answer got lost, so it's unclear whether the story was created. \
                     cruisectl looks for it."
                        .into(),
                )
            }
        }
    }

    async fn try_once(&self, account: &Account, draft: &Draft) -> Try {
        let text = match draft.text_to_send() {
            Ok(text) => text,
            Err(problem) => return Try::Not(problem.message),
        };
        let story = NewStory {
            project: draft.project.clone(),
            kind: draft.kind.clone(),
            title: draft.title.trim().into(),
            text,
            fields: draft.fields.clone(),
            estimate: draft.estimate,
            mark: draft.mark,
        };
        let now = self.desk().map(|desk| desk.store.now());
        if !is_fresh(draft.sent_at(), now) {
            return Try::Not("This took too long, so the story was not sent. Try again.".into());
        }
        let call = self.ask_jira(account, async move |jira| jira.create(&story).await);
        match call.await {
            Ok(created) => Try::Made(created),
            Err(PortError::NoAnswer(_) | PortError::Other(_)) => Try::Unknown,
            Err(error) => Try::Not(one_line(&error.to_string())),
        }
    }

    async fn refused(&self, account: &Account, draft: &Draft, why: String) -> StoryAnswer {
        self.log_story(draft, "not created");
        let refused = |draft: &Draft| at_stage(draft, DraftStage::Refused(why.clone()));
        match self.save_draft(account, draft.id, refused).await {
            Ok((draft, _)) => StoryAnswer::NotSent { id: draft.id, why },
            // It stays sent, so a search settles it.
            Err((id, problem)) => {
                self.seek(id, account.clone());
                StoryAnswer::Failed(format!("{why} {problem}"))
            }
        }
    }

    /// Whether the card says that it is on its way.
    pub(super) fn show_sending(&self, account: &Account, id: Uuid, is_sending: bool) {
        self.change(|state| {
            if let Some(entry) = state.new_stories.find(id, account.as_ref()) {
                entry.is_sending = is_sending;
            }
        });
    }

    fn log_story(&self, draft: &Draft, result: &'static str) {
        self.log_story_as(draft, &nameless(draft), result);
    }

    /// The log is kept, so it never has a word that somebody wrote: Jira's reason
    /// could repeat one, too.
    pub(super) fn log_story_as(&self, draft: &Draft, name: &str, result: &'static str) {
        let what = match &draft.ai {
            Some(ai) => format!("create a story, written by {}", ai.program),
            None => "create a story".into(),
        };
        let label = Label {
            what,
            target: Some(one_line(name)),
            done: String::new(),
        };
        self.change(|state| state.log_action(&label, result));
    }
}

/// What to call a story in the log as long as it has no key.
pub(super) fn nameless(draft: &Draft) -> String {
    one_line(&format!("{} {}", draft.project, draft.kind))
}

/// Whether a request that leaves now is sure to be over before a search may say
/// that there is no story.
fn is_fresh(sent_at: Option<Timestamp>, now: Option<Timestamp>) -> bool {
    let age = now
        .zip(sent_at)
        .map(|(now, sent_at)| now.duration_since(sent_at));
    age.is_some_and(|age| (SignedDuration::ZERO..=FRESH).contains(&age))
}

impl State {
    fn doubt(&mut self, id: Uuid, account: &Account) -> Option<String> {
        let entry = self.new_stories.find(id, account.as_ref())?;
        entry.draft.doubt.clone()
    }

    /// The user is told now.
    fn forget_doubt(&mut self, id: Uuid, account: &Account) {
        if let Some(entry) = self.new_stories.find(id, account.as_ref()) {
            entry.draft.doubt = None;
        }
    }

    /// Why this draft can't go to Jira now.
    pub(super) fn objection(&mut self, draft: &Draft, account: &Account) -> Option<String> {
        let title = draft.title.trim();
        let text = match () {
            () if self.whose.account != *account => super::ACCOUNT_CHANGED,
            () if self.stop.is_on => super::STOPPING,
            () if self.offline => OFFLINE,
            () if draft.is_unplaced() => UNPLACED,
            () if title.is_empty() => "The story needs a title.",
            () if title.contains(char::is_control) => "The title has to be a single line.",
            () if title.chars().count() > LONGEST_TITLE => {
                return Some(format!(
                    "The title is too long: Jira takes {LONGEST_TITLE} characters."
                ));
            }
            () if draft.stage == DraftStage::Sent => IS_SENT,
            () => {
                let has = |id| self.board.sprints.iter().any(|sprint| sprint.id == id);
                let is_gone = draft.sprint.is_some_and(|id| !has(id));
                return is_gone.then(|| "This sprint is over. Choose another one.".into());
            }
        };
        Some(text.into())
    }

    /// The question before a story that the whole team sees at once.
    pub(super) fn public_question(&self, draft: &Draft) -> Option<String> {
        let mut sprints = self.board.sprints.iter();
        let sprint = sprints.find(|sprint| Some(sprint.id) == draft.sprint)?;
        let place = quoted(&one_line(&sprint.name));
        let id = id_if_needed(&self.board.sprints, sprint.id, &sprint.name);
        let which = in_text("the active sprint", id.as_deref());
        let place = in_line(&format!("This story goes into {which}.\n{place}"));
        sprint
            .active
            .then(|| format!("{place} The whole team sees it at once. Create it?"))
    }
}

/// For answers about a draft that isn't there any more.
pub(super) fn gone() -> StoryAnswer {
    StoryAnswer::Failed(GONE.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_leaves_only_soon_after_its_draft_was_saved() {
        let at = |seconds: i64| Some(Timestamp::from_second(1_000 + seconds).expect("a time"));
        assert!(is_fresh(at(0), at(0)));
        assert!(is_fresh(at(0), at(30)));
        assert!(!is_fresh(at(0), at(31)));
        // A clock that was set back proves nothing.
        assert!(!is_fresh(at(5), at(0)));
        assert!(!is_fresh(None, at(0)));
        assert!(!is_fresh(at(0), None));
    }
}

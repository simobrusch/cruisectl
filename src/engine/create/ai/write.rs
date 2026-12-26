//! From a note to a story: the note is saved, the AI writes, and Jira gets the
//! story if nothing speaks against it.

use uuid::Uuid;

use super::compare::Compared;
use super::consent::{Chosen, Purpose};
use super::notes::{Writing, check, title_of, until_stopped};
use super::outcome::{Outcome, answer};
use super::rules::Rules;
use super::verdict::{Reason, Verdict};
use super::{Account, AiDesk, Engine, GONE, NO_AI, STOPPED, in_background};
use crate::ai::{Answer, Choice, StoryAsk, read_raw, read_story, story_job};
use crate::domain::{AiNote, AiTarget, StoryAnswer, StoryForm};
use crate::engine::create::send::{COPIED, nameless};
use crate::engine::text::Label;
use crate::story_draft::{AiAnswer, Draft, DraftStage, Template};

/// The most characters of an answer without a form.
const LONGEST_RAW: usize = 20_000;
/// On the draft between the AI and Jira, for the case that nobody is left to say
/// it.
const NOT_SENT_YET: &str = "cruisectl ended before Jira got this story.";

/// What is the same for all stories of a request. None of it is from an AI.
pub(super) struct Plan {
    pub account: Account,
    pub form: StoryForm,
    /// Whether a finished story goes to Jira without a question.
    pub creates: bool,
    template: Template,
    choice: Choice,
}

/// What Jira and the user's settings say about a new story here.
struct Ground {
    form: StoryForm,
    rules: Rules,
    template: Template,
    remarks: Vec<String>,
}

/// What an AI made of the note.
struct Written {
    title: String,
    text: String,
    /// Why the user has to look at it, whatever else is true.
    problem: Option<Reason>,
}

/// What becomes of a draft once the AI is done with it.
struct Decision {
    draft: Draft,
    /// Why it waits for the user, in the fixed words of the log.
    kind: Option<&'static str>,
    /// Whether the text is new, and not only the note.
    is_answered: bool,
    goes_to_jira: bool,
    close: Option<String>,
}

impl Engine {
    pub(super) async fn write_stories(
        &self,
        account: &Account,
        notes: Vec<AiNote>,
        is_other_way: bool,
        agreed: Option<&AiTarget>,
    ) -> Result<StoryAnswer, String> {
        check(&notes)?;
        let desk = self.desk().ok_or(NO_AI)?;
        let ai = desk.ai.as_ref().ok_or(NO_AI)?;
        // All notes are safe before anybody is asked anything.
        let (mut writings, mut outcomes, mut unsaved) = (Vec::new(), Vec::new(), Vec::new());
        for note in &notes {
            match self.take_note(account, note, agreed.is_some()).await {
                Ok(writing) => writings.push(writing),
                Err(untaken) => {
                    outcomes.push(untaken.outcome);
                    unsaved.extend(untaken.is_lost.then_some(note.id));
                }
            }
        }
        if writings.is_empty() {
            return Ok(answer("", outcomes, &[], unsaved));
        }
        let ground = until_stopped(&writings, self.ground(account)).await;
        let ground = match ground {
            Ok(ground) => self.place_all(account, &writings, ground).await,
            failed => failed,
        };
        let chosen = match &ground {
            Ok(ground) => {
                let project = &ground.form.project;
                let choosing = ai.choose(account, (project, Purpose::Write), &ground.rules, agreed);
                until_stopped(&writings, choosing).await
            }
            Err(why) => Err(why.clone()),
        };
        let (ground, choice) = match (ground, chosen) {
            (Ok(ground), Ok(Chosen::Go(choice))) => (ground, choice),
            (_, Ok(Chosen::Ask(question, target))) => {
                self.ask_first(account, writings).await;
                return Ok(StoryAnswer::NeedsAiConsent {
                    question,
                    target: Box::new(target),
                    unsaved,
                });
            }
            (Err(why), _) | (_, Err(why)) => {
                outcomes.extend(self.leave_notes(account, writings, &why).await);
                return Ok(answer("", outcomes, &[], unsaved));
            }
        };
        let program = choice.program.name();
        let plan = Plan {
            account: account.clone(),
            creates: ground.rules.creates != is_other_way,
            form: ground.form,
            template: ground.template,
            choice,
        };
        self.show_program(&plan, &writings);
        for writing in writings {
            outcomes.push(self.write_one(&plan, ai, writing).await);
        }
        Ok(answer(program, outcomes, &ground.remarks, unsaved))
    }

    async fn ground(&self, account: &Account) -> Result<Ground, String> {
        let desk = self.desk().ok_or(NO_AI)?;
        let form = self.form(account, None, None).await;
        let form = form.map_err(|error| error.to_string())?;
        let rules = desk.rules(&form.project).await?;
        let (template, remarks) = self.template(&form).await?;
        Ok(Ground {
            form,
            rules,
            template,
            remarks,
        })
    }

    async fn place_all(
        &self,
        account: &Account,
        writings: &[Writing],
        ground: Ground,
    ) -> Result<Ground, String> {
        for writing in writings {
            let (form, template) = (&ground.form, &ground.template);
            self.place_note(account, writing.id, form, template).await?;
        }
        Ok(ground)
    }

    /// The cards name it from now on. The next save has it, too.
    fn show_program(&self, plan: &Plan, writings: &[Writing]) {
        let program = plan.choice.program.name();
        self.change(|state| {
            for writing in writings {
                let entry = state.new_stories.find(writing.id, plan.account.as_ref());
                if let Some(entry) = entry.filter(|entry| entry.ai.is_some()) {
                    entry.draft = entry.draft.written_by(Some(program));
                }
            }
        });
    }

    async fn write_one(&self, plan: &Plan, ai: &AiDesk, writing: Writing) -> Outcome {
        let written = ask_for_story(plan, ai, &writing).await;
        let title = written.as_ref().map(|written| written.title.clone());
        let compared = match title {
            Ok(title) => {
                let others = self.lock().others(writing.id, &plan.account);
                Compared::with(&title, others).await
            }
            Err(_) => Compared::default(),
        };
        let older = self.older_tries(&plan.account, writing.id, written.is_ok());
        let older = older.await;
        let replaced: Vec<Uuid> = older.iter().map(|one| one.draft.id).collect();
        let decision = self.decide(plan, &writing, written, compared, &replaced);
        let Some(decision) = decision else {
            return Outcome::Nothing(GONE.into());
        };
        let Decision {
            draft,
            kind,
            is_answered,
            goes_to_jira,
            close,
        } = decision;
        let saved = self.save_draft(&plan.account, draft.id, Draft::clone).await;
        let failure = match &saved {
            Ok((_, saved)) => saved.copied.is_some().then(|| COPIED.to_string()),
            Err((_, why)) => Some(why.clone()),
        };
        if is_answered && failure.is_none() {
            self.drop_tries(older).await;
        }
        match (saved, failure) {
            (Ok((draft, _)), None) if goes_to_jira => self.create_written(plan, draft, close).await,
            (_, None) => {
                self.log_written(&draft, kind);
                let why = draft.ai_reason().map(String::from);
                why.map_or(Outcome::Draft, Outcome::Waits)
            }
            (_, Some(why)) => {
                self.show_sending(&plan.account, draft.id, false);
                self.log_written(&draft, Some("it couldn't be saved"));
                Outcome::Waits(why)
            }
        }
    }

    /// Decides once and for all, under one lock: from here on, nobody can stop
    /// this story any more, and a story that was stopped goes nowhere.
    fn decide(
        &self,
        plan: &Plan,
        writing: &Writing,
        written: Result<Written, Reason>,
        compared: Compared,
        replaced: &[Uuid],
    ) -> Option<Decision> {
        let now = self.desk().map(|desk| desk.store.now());
        let mut decision = None;
        self.change(|state| {
            let Some(entry) = state.new_stories.find(writing.id, plan.account.as_ref()) else {
                return;
            };
            let stopped = entry.ai.take().and_then(|run| run.stopped);
            let before = entry.draft.clone();
            let stopped = stopped.map(|why| Reason::new("the AI was stopped", why));
            let result = stopped.map_or(written, Err);
            let is_answered = result.is_ok();
            let (draft, verdict) = match result {
                Err(reason) => {
                    let reason = Some(reason);
                    let close = None;
                    (before, Verdict { reason, close })
                }
                Ok(written) => {
                    let answer = match written.problem {
                        Some(_) => AiAnswer::Raw,
                        None => AiAnswer::Story,
                    };
                    let draft = before.answered(written.title, written.text, answer);
                    let verdict = state.verdict(plan, writing, &draft, compared, now, replaced);
                    let reason = written.problem.or(verdict.reason);
                    (draft, Verdict { reason, ..verdict })
                }
            };
            let decided = Decision {
                is_answered,
                ..decided(plan, &draft, verdict)
            };
            if let Some(entry) = state.new_stories.find(writing.id, plan.account.as_ref()) {
                entry.draft = decided.draft.clone();
                entry.is_sending = decided.goes_to_jira;
            }
            decision = Some(decided);
        });
        decision
    }

    /// The same way to Jira that a story of the user takes.
    async fn create_written(&self, plan: &Plan, draft: Draft, close: Option<String>) -> Outcome {
        let id = draft.id;
        let draft = draft.left_by_ai(None).confirmed();
        let answer = self.create_story(&plan.account, draft).await;
        let key = {
            let state = self.lock();
            let mut finished = state.new_stories.finished.iter();
            finished.find(|one| one.id == id).map(|one| one.key.clone())
        };
        match (answer, key) {
            (StoryAnswer::Failed(why), Some(key)) => Outcome::Made {
                id,
                key,
                lacks: Some(why),
                close,
            },
            (_, Some(key)) => Outcome::Made {
                id,
                key,
                lacks: None,
                close,
            },
            (StoryAnswer::NotSent { id, why }, None) => {
                self.keep_reason(&plan.account, id, &why).await;
                Outcome::Waits(why)
            }
            (StoryAnswer::Failed(why), None) => Outcome::Unclear(why),
            (_, None) => Outcome::Unclear(GONE.into()),
        }
    }

    /// The card tells it, unless Jira's own reason is there. The disk may be what
    /// doesn't work, so the window comes first.
    async fn keep_reason(&self, account: &Account, id: Uuid, why: &str) {
        let mut open = None;
        self.change(|state| {
            let entry = state.new_stories.find(id, account.as_ref());
            if let Some(entry) = entry.filter(|x| x.draft.stage == DraftStage::Writing) {
                entry.draft = entry.draft.left_by_ai(Some(why.into()));
                open = Some(entry.draft.clone());
            }
        });
        if let Some(draft) = open {
            self.log_written(&draft, Some("it couldn't be sent"));
            if self.save_draft(account, id, Draft::clone).await.is_err() {
                tracing::warn!("could not save why a story wasn't sent");
            }
        }
    }

    pub(super) fn log_left(&self, account: &Account, id: Uuid, reason: &Reason) {
        let draft = {
            let mut state = self.lock();
            let entry = state.new_stories.find(id, account.as_ref());
            entry.map(|entry| entry.draft.clone())
        };
        if let Some(draft) = draft {
            self.log_written(&draft, Some(reason.kind));
        }
    }

    /// Without any text of the note, the story or Jira, as the log is kept.
    fn log_written(&self, draft: &Draft, kind: Option<&'static str>) {
        let program = draft.ai.as_ref().map(|ai| ai.program.as_str());
        let label = Label {
            what: format!("write a story with {}", program.unwrap_or("an AI")),
            target: Some(nameless(draft)),
            done: String::new(),
        };
        let result = kind.map_or("ok, a draft".into(), |kind| format!("a draft: {kind}"));
        self.change(|state| state.log_action(&label, &result));
    }
}

fn decided(plan: &Plan, draft: &Draft, verdict: Verdict) -> Decision {
    let goes_to_jira = plan.creates && verdict.reason.is_none();
    let (kind, why, is_doubt) = match verdict.reason {
        Some(reason) => (Some(reason.kind), Some(reason.why), reason.is_doubt),
        None => (None, None, false),
    };
    let doubt = why.clone().filter(|_| is_doubt);
    let why = why.or_else(|| goes_to_jira.then(|| NOT_SENT_YET.into()));
    let mut draft = draft.left_by_ai(why);
    draft.doubt = doubt.or(draft.doubt);
    Decision {
        draft,
        kind,
        is_answered: false,
        goes_to_jira,
        close: verdict.close,
    }
}

/// Only this gives a text to a program. The program sees the note, the template
/// and the work type.
async fn ask_for_story(plan: &Plan, ai: &AiDesk, writing: &Writing) -> Result<Written, Reason> {
    let stopped = || Reason::new("the AI was stopped", STOPPED);
    let nothing = |why: String| Reason::new("the AI wrote nothing", why);
    let _turn = tokio::select! {
        biased;
        () = writing.cancel.cancelled() => return Err(stopped()),
        turn = ai.turn.lock() => turn,
    };
    if writing.cancel.is_cancelled() {
        return Err(stopped());
    }
    let job = story_job(&StoryAsk {
        note: &writing.note,
        kind: &plan.form.kind,
        template: &plan.template,
    });
    let reply = ai.programs.run(&plan.choice, &job, &writing.cancel).await;
    let reply = reply.map_err(|error| nothing(error.to_string()))?;
    let name = plan.choice.program.name();
    match reply.answer {
        Answer::Checked(value) => {
            let story = in_background(move || read_story(&value)).await;
            let story = story.map_err(nothing)?;
            let story = story.map_err(|error| nothing(error.to_string()))?;
            Ok(Written {
                title: plan.template.with_prefix(&story.title),
                text: story.with_open_points(),
                problem: None,
            })
        }
        Answer::Raw(text) => {
            let raw = in_background(move || read_raw(&text)).await;
            let raw: String = raw.map_err(nothing)?.chars().take(LONGEST_RAW).collect();
            let why = format!("{name} didn't answer as asked. What it said is below your note.");
            Ok(Written {
                title: plan.template.with_prefix(&title_of(&writing.note)),
                text: format!("{}\n\n{raw}\n", writing.note),
                problem: Some(Reason::new("the answer had no form", why)),
            })
        }
    }
}

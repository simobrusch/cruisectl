//! Agents in the made-up world, what they are told and what they answer.

use super::world::*;
use super::*;
use crate::engine::works::outside::NoJob;

#[async_trait]
impl StepRunner for World {
    async fn run(
        &self,
        work: &WorkId,
        place: &AgentPlace,
        job: StepJob,
        stop: CancellationToken,
    ) -> AgentEnd {
        self.point().await;
        let step = job.instructions.clone();
        let is_writer = ["Build", "Fix"].contains(&step.as_str());
        assert_eq!(job.rights == Rights::Write, is_writer, "{step}");
        self.truth().runs.push((*work, step.clone()));
        let branch = place.folder.to_str().expect("a branch").to_string();
        let _agent = self.count_agent();
        let _user = self.enter(&branch);
        if job.conversation.is_started && self.takes(|plan| &mut plan.loses_conversation) {
            let why = "it knows no such conversation".into();
            return AgentEnd {
                is_conversation_lost: true,
                ..Act::ending(StepEnd::Failed { why, again: false }).end
            };
        }
        let is_endless = self.truth().plan.is_endless;
        tokio::select! {
            () = sleep(LONG), if !is_endless => {}
            () = stop.cancelled() => {
                // It takes a moment to end.
                sleep(SHORT).await;
                return Act::ending(StepEnd::Stopped).end;
            }
        }
        if self.takes(|plan| &mut plan.has_usage_limit) {
            let until = Some(self.time() + SignedDuration::from_mins(30));
            return Act::ending(StepEnd::UsageLimit { until }).end;
        }
        let end = self.truth().work_as_agent(&branch, &job);
        self.point().await;
        end
    }
}

impl World {
    /// Whether this goes wrong now, which it does once.
    fn takes(&self, which: impl FnOnce(&mut Plan) -> &mut bool) -> bool {
        std::mem::take(which(&mut self.truth().plan))
    }
}

impl Truth {
    /// Does what it is told, and nothing more if that is done already.
    fn work_as_agent(&mut self, branch: &str, job: &StepJob) -> AgentEnd {
        let folder = self.folders.get_mut(branch).expect("a folder");
        let add = match job.instructions.as_str() {
            "Build" => "+form",
            // Of a conflict, only the marks have to go.
            "Fix" if job.data != serde_json::json!(["conflict"]) => "+fix",
            _ => "",
        };
        folder.files = folder.files.replace("conflict", "main");
        if !folder.files.contains(add) {
            folder.files.push_str(add);
        }
        let price = self.prices.entry(job.conversation.id).or_default();
        *price += 100;
        let is_new = !job.conversation.is_started;
        AgentEnd {
            words: format!("{} is done.", job.instructions),
            spent: Spent {
                seconds: LONG.as_secs(),
                turns: Some(3),
                micro_dollars: is_new.then_some(100),
                is_price_complete: is_new,
                ..Spent::default()
            },
            conversation_micro_dollars: Some(*price),
            is_total_saved: true,
            ..Act::done().end
        }
    }
}

#[async_trait]
impl Script for World {
    async fn look_again(&self, _: &SavedWork) -> Option<crate::store::ToldStory> {
        None
    }

    fn program(&self, _: &SavedWork, _: Step, _: &Settings) -> String {
        assert!(!self.truth().plan.has_no_program, "a mistake");
        "claude".into()
    }

    async fn job(&self, _: &SavedWork, record: &StepRecord) -> Result<Assignment, NoJob> {
        let left = self.truth().plan.failed_jobs;
        if record.step == Step::Build && left > 0 {
            self.truth().plan.failed_jobs = left - 1;
            return Err(Failure {
                why: "the story could not be read".into(),
                again: true,
            }
            .into());
        }
        let job = StepJob {
            choice: ai::Choice {
                program: ai::Program::Claude,
                model: None,
                allowed: Vec::new(),
                services: Vec::new(),
                variables: Vec::new(),
            },
            conversation: Conversation {
                id: Uuid::nil(),
                is_started: true,
            },
            rights: Rights::Write,
            instructions: format!("{:?}", record.step),
            data: record.before.told.iter().map(kind).collect(),
            shape: None,
            limits: StepLimits {
                time: LONG,
                quiet: LONG,
                turns: 1,
                dollars: None,
            },
        };
        Ok(Assignment {
            job,
            story: None,
            given: None,
        })
    }

    async fn read(
        &self,
        saved: &SavedWork,
        record: &StepRecord,
        _: Option<&review::Given>,
        _: &AgentEnd,
    ) -> Reading {
        let misreads = self.truth().plan.misreads;
        assert_ne!(misreads, Some(saved.work.id), "a mistake");
        match record.step {
            Step::Plan => Reading::Plan("First the form".into()),
            Step::Review => Reading::Reviewed(vec![Note {
                id: "f1".into(),
                version: 1,
                json: "The name is odd".into(),
            }]),
            _ => Reading::Built(Vec::new()),
        }
    }

    /// A mistake of ours could be in any of these.
    async fn message(&self, saved: &SavedWork) -> Result<String, Failure> {
        let mistake = self.truth().plan.mistake;
        assert_ne!(mistake, Some(saved.work.id), "a mistake");
        Ok("Pay by card".into())
    }

    async fn deed(&self, saved: &SavedWork, record: &StepRecord) -> Result<LoopDeed, Failure> {
        let work = &saved.work;
        let pr = || work.pr.clone().expect("a pull request");
        Ok(match record.step {
            Step::Open => LoopDeed::Open {
                repo: work.repo.clone(),
                branch: work.branch.clone(),
                base: "main".into(),
                title: "Pay by card".into(),
                body: add_part("A form", "It is new.").expect("a part"),
            },
            Step::AskCopilot => LoopDeed::AskCopilot {
                pr: pr(),
                head: record.before.head.clone().expect("a commit"),
                effort: Effort::Lite,
            },
            Step::Describe => LoopDeed::Describe {
                pr: pr(),
                part: [
                    format!("clean: {:?}", work.described),
                    accepted(saved.beside.weakened.as_deref()).unwrap_or_default(),
                ]
                .join("\n"),
                was: PartHash(None),
            },
            Step::Rerun { run, attempt } => LoopDeed::Rerun {
                repo: work.repo.clone(),
                run,
                attempt,
                what: RerunWhat::Failed,
            },
            Step::Retitle => LoopDeed::Retitle {
                pr: pr(),
                title: "feat: pay by card".into(),
                was: "Pay by card".into(),
            },
            step => panic!("{step:?} is nothing for GitHub"),
        })
    }

    async fn facts(&self, _: &dyn GitHub, saved: &SavedWork) -> Facts {
        self.point().await;
        let time = self.truth().plan.facts_take.unwrap_or(SHORT);
        sleep(time).await;
        let mistake = self.truth().plan.mistake;
        assert_ne!(mistake, Some(saved.work.id), "a mistake");
        self.truth().facts(&saved.work)
    }
}

fn kind(point: &Open) -> &'static str {
    match point {
        Open::Conflict(_) => "conflict",
        _ => "another point",
    }
}

fn check(name: &str, run: u64, attempt: u32, state: CheckState) -> Check {
    Check {
        name: name.into(),
        workflow: Some(name.into()),
        workflow_id: Some(run),
        event: Some("pull_request".into()),
        pr: Some(1),
        app: Some(1),
        run: Some(run),
        attempt: Some(attempt),
        state,
        need: CheckNeed::Optional,
        job: Some(run),
        url: None,
        at: Some(fixtures::at(1)),
    }
}

impl Truth {
    fn is_red(&self, branch: &str) -> bool {
        self.plan.needs_fix && !self.remote[branch].files.contains("fix")
    }

    pub fn checks(&self, branch: &str) -> Vec<Check> {
        let attempt = self.attempts[&7];
        let is_cancelled = self.plan.is_cancelled && attempt == 1;
        let state = |is_bad, bad| if is_bad { bad } else { CheckState::Passed };
        let build = state(self.is_red(branch), CheckState::Failed);
        let build = if self.plan.still_runs {
            CheckState::Running
        } else {
            build
        };
        let e2e = state(is_cancelled, CheckState::Cancelled);
        let mut checks = vec![check("build", 1, 1, build), check("e2e", 7, attempt, e2e)];
        let others = (100..).take(self.plan.others_fail);
        checks.extend(others.map(|run| check("other", run, 1, CheckState::Failed)));
        // Of several runs of one workflow, only the newest counts.
        let newest = self.seen_titles.iter().next_back();
        if let (Some(title), Some((run, seen))) = (self.plan.title_check, newest) {
            let state = state(!seen.starts_with(title.wants), CheckState::Failed);
            checks.push(Check {
                workflow: Some("CI".into()),
                workflow_id: Some(20),
                ..check(title.name, *run, self.attempts[run], state)
            });
        }
        checks
    }

    /// What GitHub shows for the newest commit.
    pub fn evidence(&self, branch: &str) -> Evidence {
        let remote = &self.remote[branch];
        let has_conflict = self.plan.has_moved_main && !remote.files.contains("main");
        Evidence {
            head: remote.sha.clone(),
            checks: self.checks(branch),
            runs: Some(Vec::new()),
            required: Vec::new(),
            ai_remarks: Vec::new(),
            conflict: Some(has_conflict),
            changed_checks: Vec::new(),
            gaps: Vec::new(),
        }
    }

    fn facts(&self, work: &Work) -> Facts {
        let evidence = self.evidence(&work.branch);
        let error = FirstError {
            check: "build".into(),
            text: "no fix".into(),
        };
        let is_red = self.is_red(&work.branch);
        let pr = self.prs.iter().rfind(|pr| pr.branch == work.branch);
        let title = pr.map(|pr| pr.title.clone()).unwrap_or_default();
        Facts {
            findings: (work.reviewed.as_ref() == Some(&evidence.head)).then(Vec::new),
            evidence,
            disputes: Vec::new(),
            unjudged: Vec::new(),
            wants_review: false,
            weakened: Vec::new(),
            errors: is_red.then_some(error).into_iter().collect(),
            can_retitle: title == "Pay by card",
            title,
            since_push: SignedDuration::from_mins(15),
            pr: match pr.map(|pr| pr.state) {
                Some(State::Merged(_)) => PrState::Merged,
                Some(State::Closed(_)) => PrState::Closed,
                _ => PrState::Draft,
            },
        }
    }
}

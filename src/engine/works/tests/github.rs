//! GitHub in the made-up world.

use super::world::*;
use super::*;

#[async_trait]
impl GitHub for World {
    async fn fetch(&self, _: &GitHubAsk) -> Result<GitHubFetched, PortError> {
        panic!("a work reads the lists of all repos");
    }

    async fn pr(&self, id: &PrId) -> Result<Option<Pr>, PortError> {
        self.connected().await?;
        let mut truth = self.truth();
        if let Some(error) = truth.plan.bad_read.take() {
            return Err(error);
        }
        let known = truth.prs.iter().find(|pr| pr.id == *id).cloned();
        let known = known.filter(|_| !truth.plan.hides_prs);
        Ok(known.map(|known| {
            let mut pr = as_pr(&known);
            // Of a branch that is gone, GitHub still shows the last commit.
            if let Some(remote) = truth.remote.get(&known.branch) {
                pr.head = remote.sha.clone();
                let checks = truth.plan.checks.clone();
                pr.checks = checks.unwrap_or_else(|| truth.checks(&known.branch));
            }
            if truth.plan.hides_reviewers {
                pr.reviewers.clear();
            }
            pr
        }))
    }

    async fn look(&self, at: &Subject) -> Result<Content, PortError> {
        self.connected().await?;
        let mut truth = self.truth();
        truth.looked.push(at.clone());
        if let Some(error) = truth.plan.bad_looks.pop() {
            return Err(error);
        }
        if matches!(at, Subject::Log { .. })
            && let Some(error) = truth.plan.bad_logs.pop()
        {
            return Err(error);
        }
        let plan = &truth.plan;
        let known = match at {
            Subject::Talk(_) => {
                let nothing = Talk {
                    threads: Vec::new(),
                    has_pending_review: false,
                    is_cut: false,
                    is_refused: false,
                };
                Some(Content::Talk(plan.talk.clone().unwrap_or(nothing)))
            }
            Subject::Failure { run, .. } => plan.failures.get(run).cloned().map(Content::Failure),
            Subject::Log { job, .. } => plan.logs.get(job).cloned().map(Content::Log),
            other => panic!("{other:?} is nothing for a work"),
        };
        known.ok_or_else(|| PortError::Refused("GitHub doesn't show it.".into()))
    }

    async fn pr_texts(&self, pr: &PrId) -> Result<PrTexts, PortError> {
        self.connected().await?;
        let mut truth = self.truth();
        if let Some(error) = truth.plan.bad_texts.pop() {
            return Err(error);
        }
        if truth.plan.hides_texts {
            return Err(PortError::Refused("GitHub doesn't show it.".into()));
        }
        let pr = truth.pr(pr);
        Ok(PrTexts {
            title: pr.title.clone(),
            body: pr.body.clone(),
        })
    }
}

fn as_pr(pr: &FakePr) -> Pr {
    let copilot = Person {
        id: "77".into(),
        name: "Copilot".into(),
    };
    let review = |head: &Sha| Review {
        verdict: Said::Commented,
        commit: Some(head.clone()),
        ..fixtures::review(copilot.clone(), 1)
    };
    Pr {
        id: pr.id.clone(),
        branch: pr.branch.clone(),
        state: pr.state,
        reviewers: pr.asked.iter().map(review).collect(),
        ..fixtures::pr(pr.id.number)
    }
}

impl World {
    /// Takes a moment to get through to GitHub.
    async fn connected(&self) -> Result<(), PortError> {
        self.point().await;
        sleep(SHORT).await;
        if self.truth().plan.is_offline {
            return Err(PortError::Offline);
        }
        Ok(())
    }

    /// Every deed is for one person.
    fn is_logged_in(&self, me: &str) -> bool {
        let truth = self.truth();
        assert_eq!(me, truth.plan.me.as_deref().unwrap_or(ME));
        !truth.plan.has_other_login
    }

    /// Whether the answer to a deed that was just made gets lost.
    fn loses_answer(&self) -> bool {
        std::mem::take(&mut self.truth().plan.loses_answer)
    }
}

#[async_trait]
impl LoopHands for World {
    async fn make(&self, me: &str, deed: &LoopDeed) -> Result<Made, PortError> {
        self.connected().await?;
        if !self.is_logged_in(me) {
            return Err(PortError::NotSent(other_login().to_string()));
        }
        let made = self.truth().make(me, deed);
        self.point().await;
        if self.loses_answer() {
            return Err(PortError::NoAnswer("The connection broke off.".into()));
        }
        Ok(made)
    }

    async fn find_out(&self, me: &str, deed: &LoopDeed, sent: &Sent) -> Result<Sought, PortError> {
        self.connected().await?;
        if !self.is_logged_in(me) {
            return Err(other_login());
        }
        if let Some(error) = self.truth().plan.bad_look.take() {
            return Err(error);
        }
        Ok(self.truth().find(me, deed, sent))
    }

    async fn now(&self) -> Option<Timestamp> {
        self.point().await;
        Some(self.time())
    }
}

impl Truth {
    pub fn pr(&mut self, id: &PrId) -> &mut FakePr {
        let mut prs = self.prs.iter_mut();
        prs.find(|pr| pr.id == *id).expect("a pull request")
    }

    fn make(&mut self, me: &str, deed: &LoopDeed) -> Made {
        let is_new = match deed {
            LoopDeed::Describe { pr, part, .. } => self.pr(pr).part.as_ref() != Some(part),
            _ => true,
        };
        // The same text once more changes nothing.
        self.deeds.extend(is_new.then(|| format!("{deed:?}")));
        match deed {
            LoopDeed::Open {
                repo,
                branch,
                title,
                body,
                ..
            } => {
                let is_same = |pr: &FakePr| pr.branch == *branch;
                assert!(!self.prs.iter().any(is_same), "a second pull request");
                let id = PrId {
                    repo: repo.clone(),
                    number: u32::try_from(self.prs.len() + 1).expect("few"),
                };
                let head = self.remote[branch].sha.clone();
                let is_asked = self.plan.has_review_rule;
                self.prs.push(FakePr {
                    id: id.clone(),
                    by: me.into(),
                    branch: branch.clone(),
                    title: title.clone(),
                    body: body.clone(),
                    state: State::Open,
                    part: None,
                    asked: is_asked.then_some(head).into_iter().collect(),
                });
                return Made::Opened(id);
            }
            LoopDeed::Describe { pr, part, was } => {
                let pr = self.pr(pr);
                assert_eq!(pr.part, was.0, "somebody else changed it");
                pr.part = Some(part.clone());
            }
            LoopDeed::AskCopilot { pr, head, .. } => {
                let pr = self.pr(pr);
                assert!(!pr.asked.contains(head), "Copilot is asked twice");
                pr.asked.push(head.clone());
            }
            LoopDeed::Rerun { run, attempt, .. } => {
                let now = self.attempts.get_mut(run).expect("a run");
                assert_eq!(now, attempt, "it is started twice");
                *now += 1;
            }
            LoopDeed::Answer { .. } => panic!("GitHub gets an answer"),
        }
        Made::Done
    }

    fn find(&mut self, me: &str, deed: &LoopDeed, sent: &Sent) -> Sought {
        if Deed::from(deed.clone()).is_sought_by_time() && sent.since.is_none() {
            return Sought::Unclear;
        }
        let is_done = match deed {
            LoopDeed::Open { branch, .. } => {
                // GitHub shows those of other people too, and they are none of ours.
                let is_ours = |by: &String| by == me || sent.earlier.contains(by);
                let mut prs = self.prs.iter();
                let pr = prs.find(|pr| pr.branch == *branch && is_ours(&pr.by));
                return pr.map_or(Sought::NotMade(None), |pr| {
                    Sought::Made(Made::Opened(pr.id.clone()))
                });
            }
            LoopDeed::Describe { pr, part, .. } => self.pr(pr).part.as_ref() == Some(part),
            LoopDeed::AskCopilot { pr, head, .. } => self.pr(pr).asked.contains(head),
            LoopDeed::Rerun { run, attempt, .. } => self.attempts[run] > *attempt,
            LoopDeed::Answer { .. } => panic!("GitHub is asked for an answer"),
        };
        if is_done {
            Sought::Made(Made::Done)
        } else {
            Sought::NotMade(None)
        }
    }
}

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
        let known = truth.prs.iter().find(|pr| pr.id == *id);
        let known = known.filter(|_| !truth.plan.hides_prs);
        Ok(known.map(|known| {
            let mut pr = as_pr(known);
            if truth.plan.hides_reviewers {
                pr.reviewers.clear();
            }
            pr
        }))
    }

    async fn about_repo(&self, _: &str) -> Result<AboutRepo, PortError> {
        self.connected().await?;
        if self.truth().plan.is_silent_about_repo {
            std::future::pending::<()>().await;
        }
        let truth = self.truth();
        let plan = &truth.plan;
        if plan.hides_repo {
            return Err(PortError::Refused("Not found.".into()));
        }
        if plan.loses_repo {
            return Err(PortError::Offline);
        }
        let me = plan.me.as_deref().unwrap_or(ME);
        Ok(AboutRepo {
            me: Person {
                id: if plan.has_other_login { "other" } else { me }.into(),
                name: "alex".into(),
            },
            is_public: Some(plan.is_public),
            base: "main".into(),
            titles: plan.titles.clone(),
            templates: plan.owner_templates.clone(),
        })
    }

    async fn pr_with_evidence(&self, id: &PrId) -> Result<Option<(Pr, Evidence)>, PortError> {
        let pr = self.pr(id).await?;
        let mut truth = self.truth();
        Ok(pr.map(|pr| {
            let evidence = truth.evidence(&pr.branch);
            let pr = Pr {
                title: truth.pr(id).title.clone(),
                draft: !truth.plan.is_sent,
                head: evidence.head.clone(),
                checks: evidence.checks.clone(),
                ..pr
            };
            (pr, evidence)
        }))
    }

    async fn look(&self, at: &Subject) -> Result<Content, PortError> {
        self.connected().await?;
        let mut truth = self.truth();
        truth.looked.push(at.clone());
        if let Some(error) = truth.plan.bad_looks.pop() {
            return Err(error);
        }
        let known = match at {
            Subject::Failure { run, .. } => truth.plan.failures.get(run).cloned(),
            other => panic!("{other:?} is nothing for a work"),
        };
        let known = known.map(Content::Failure);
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
        if let Some(why) = self.truth().is_of_somebody(deed) {
            return Err(PortError::Theirs(why.into()));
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
        (!self.truth().plan.has_no_time).then(|| self.time())
    }
}

impl Truth {
    pub fn pr(&mut self, id: &PrId) -> &mut FakePr {
        let mut prs = self.prs.iter_mut();
        prs.find(|pr| pr.id == *id).expect("a pull request")
    }

    /// GitHub starts the check for titles.
    fn check_title(&mut self, title: &str) {
        if self.plan.title_check.is_some() {
            let last = self.seen_titles.keys().next_back();
            let run = last.map_or(20, |last| last + 1);
            self.attempts.insert(run, 1);
            self.seen_titles.insert(run, title.into());
        }
    }

    /// Somebody gives the only pull request this title.
    pub fn rename(&mut self, title: &str) {
        self.prs[0].title = title.into();
        if self
            .plan
            .title_check
            .is_some_and(|check| check.is_for_edits)
        {
            self.check_title(title);
        }
    }

    fn make(&mut self, me: &str, deed: &LoopDeed) -> Made {
        let is_new = match deed {
            LoopDeed::Describe { pr, part, .. } => self.pr(pr).part.as_ref() != Some(part),
            _ => true,
        };
        let done = match deed {
            LoopDeed::Describe { .. } if self.plan.has_busy_colleague => Made::DoneOver,
            _ => Made::Done,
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
                let is_same = |pr: &FakePr| pr.branch == *branch && pr.state == State::Open;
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
                    state: State::Open,
                    body: body.clone(),
                    part: own_part(body).ok().map(String::from),
                    asked: is_asked.then_some(head).into_iter().collect(),
                    is_edited: false,
                });
                self.check_title(title);
                return Made::Opened(id);
            }
            LoopDeed::Describe { pr, part, was } => {
                let pr = self.pr(pr);
                let now = pr.part.as_deref().map_or(PartHash(None), part_hash);
                assert_eq!(now, *was, "somebody else changed it");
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
                let title = self.prs[0].title.clone();
                self.seen_titles
                    .entry(*run)
                    .and_modify(|seen| *seen = title);
            }
            LoopDeed::Retitle { pr, title, was } => {
                assert_eq!(self.pr(pr).title, *was, "somebody else changed it");
                self.rename(title);
            }
            LoopDeed::Answer { .. } => panic!("GitHub gets an answer"),
        }
        done
    }

    /// As the real one says it if our part isn't the one that we know.
    fn is_of_somebody(&mut self, deed: &LoopDeed) -> Option<&'static str> {
        if let LoopDeed::Retitle { pr, was, title } = deed {
            let now = &self.pr(pr).title;
            return (now != was && now != title).then_some("Somebody changed the title.");
        }
        let LoopDeed::Describe { pr, was, part } = deed else {
            return None;
        };
        if !self.plan.has_editors {
            return None;
        }
        let now = self.pr(pr).part.clone();
        let is_ours = now.as_deref().map_or(PartHash(None), part_hash) == *was;
        (!is_ours && now.as_ref() != Some(part)).then_some("Somebody changed it.")
    }

    fn find(&mut self, me: &str, deed: &LoopDeed, sent: &Sent) -> Sought {
        if Deed::from(deed.clone()).is_sought_by_time() && sent.since.is_none() {
            return Sought::Unclear;
        }
        // As the real one, it doesn't say that something wasn't made if a person can have
        // changed it since.
        if let LoopDeed::Describe { pr, part, was } = deed {
            let is_edited = self.pr(pr).is_edited && sent.since.is_some();
            let now = self.pr(pr).part.clone();
            let hash = now.as_deref().map_or(PartHash(None), part_hash);
            if now.as_ref() != Some(part) && (hash != *was || is_edited) {
                return Sought::Unclear;
            }
        }
        if let LoopDeed::Retitle { pr, title, was } = deed {
            let now = &self.pr(pr).title;
            if now != title && now != was {
                return Sought::Unclear;
            }
        }
        let is_done = match deed {
            LoopDeed::Open { branch, .. } => {
                // GitHub shows those of other people too, and they are none of ours.
                let is_ours = |by: &String| by == me || sent.earlier.contains(by);
                // Without a time, a closed one can belong to something else.
                let counts = |pr: &&FakePr| match pr.state {
                    State::Open => true,
                    State::Merged(at) | State::Closed(at) => {
                        sent.since.is_some_and(|since| at >= since)
                    }
                };
                let mut prs = self.prs.iter().filter(|pr| pr.branch == *branch);
                let pr = prs.find(|pr| is_ours(&pr.by) && counts(pr));
                return pr.map_or(Sought::NotMade(None), |pr| {
                    Sought::Made(Made::Opened(pr.id.clone()))
                });
            }
            LoopDeed::Describe { pr, part, .. } => self.pr(pr).part.as_ref() == Some(part),
            LoopDeed::AskCopilot { pr, head, .. } => self.pr(pr).asked.contains(head),
            LoopDeed::Rerun { run, attempt, .. } => self.attempts[run] > *attempt,
            LoopDeed::Retitle { pr, title, .. } => self.pr(pr).title == *title,
            LoopDeed::Answer { .. } => panic!("GitHub is asked for an answer"),
        };
        if is_done {
            let is_over = matches!(deed, LoopDeed::Describe { .. }) && self.plan.has_busy_colleague;
            Sought::Made(if is_over { Made::DoneOver } else { Made::Done })
        } else {
            Sought::NotMade(None)
        }
    }
}

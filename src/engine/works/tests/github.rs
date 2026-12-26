//! GitHub in the made-up world.

use super::world::*;
use super::*;

const OTHER_LOGIN: &str = "You are logged in to GitHub as somebody else now.";

#[async_trait]
impl GitHub for World {
    async fn fetch(&self, ask: &GitHubAsk) -> Result<GitHubFetched, PortError> {
        self.connected().await?;
        let truth = self.truth();
        let prs = truth.prs.iter().filter(|pr| ask.changed.contains(&pr.id));
        let mut prs: Vec<Pr> = prs.map(as_pr).collect();
        if truth.plan.hides_prs {
            prs.clear();
        }
        if truth.plan.hides_reviewers {
            for pr in &mut prs {
                pr.reviewers.clear();
            }
        }
        let data = GitHubData {
            prs,
            ..GitHubData::default()
        };
        Ok(GitHubFetched {
            data: Some(data),
            missing: Vec::new(),
            cut: Vec::new(),
            gone: Vec::new(),
            problems: Vec::new(),
        })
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

    async fn look(&self, _: &Subject) -> Result<Content, PortError> {
        Err(PortError::Offline)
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
            return Err(PortError::NotSent(OTHER_LOGIN.into()));
        }
        if let Some(why) = self.truth().is_of_somebody(deed) {
            return Err(PortError::Theirs(why.into()));
        }
        let made = self.truth().make(deed);
        self.point().await;
        if self.loses_answer() {
            return Err(PortError::NoAnswer("The connection broke off.".into()));
        }
        Ok(made)
    }

    async fn find_out(&self, me: &str, deed: &LoopDeed, sent: &Sent) -> Result<Sought, PortError> {
        self.connected().await?;
        if !self.is_logged_in(me) {
            return Err(PortError::Login {
                problem: LoginProblem::MissingScope,
                text: OTHER_LOGIN.into(),
            });
        }
        if let Some(error) = self.truth().plan.bad_look.take() {
            return Err(error);
        }
        Ok(self.truth().find(deed, sent))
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

    fn make(&mut self, deed: &LoopDeed) -> Made {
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
                    branch: branch.clone(),
                    title: title.clone(),
                    state: State::Open,
                    body: body.clone(),
                    part: own_part(body).ok().map(String::from),
                    asked: is_asked.then_some(head).into_iter().collect(),
                    is_edited: false,
                });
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
            }
            LoopDeed::Answer { .. } => panic!("GitHub gets an answer"),
        }
        done
    }

    /// As the real one says it if our part isn't the one that we know.
    fn is_of_somebody(&mut self, deed: &LoopDeed) -> Option<&'static str> {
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

    fn find(&mut self, deed: &LoopDeed, sent: &Sent) -> Sought {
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
        let is_done = match deed {
            LoopDeed::Open { branch, .. } => {
                // Without a time, a closed one can belong to something else.
                let counts = |pr: &&FakePr| match pr.state {
                    State::Open => true,
                    State::Merged(at) | State::Closed(at) => {
                        sent.since.is_some_and(|since| at >= since)
                    }
                };
                let mut of_branch = self.prs.iter().filter(|pr| pr.branch == *branch);
                let pr = of_branch.find(counts);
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
            let is_over = matches!(deed, LoopDeed::Describe { .. }) && self.plan.has_busy_colleague;
            Sought::Made(if is_over { Made::DoneOver } else { Made::Done })
        } else {
            Sought::NotMade(None)
        }
    }
}

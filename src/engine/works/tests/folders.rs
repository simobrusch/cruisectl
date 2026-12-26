//! Git and our tests in the made-up world.

use super::world::*;
use super::*;

/// Before the branch in the name of a copy.
const COPY: &str = "copy of ";

fn missing() -> Failure {
    Failure {
        why: "there is no folder".into(),
        again: false,
    }
}

fn newest(folder: &Folder) -> &Commit {
    folder.commits.last().expect("a commit")
}

fn commit(parents: Vec<Sha>, files: &str) -> Commit {
    let sha = Sha(format!("commit of {files}"));
    let files = files.into();
    Commit {
        sha,
        parents,
        files,
    }
}

/// What the main branch adds.
fn main_branch() -> Sha {
    Sha("main".into())
}

fn test_run(is_fine: bool, blocked: &str) -> TestRun {
    let (code, output, passed) = if is_fine {
        (0, "2 passed", vec!["pays".into(), "refunds".into()])
    } else {
        (101, "the form is missing", vec!["refunds".into()])
    };
    let end = TestEnd {
        how: TestStop::Ended,
        code: Some(code),
        output: output.into(),
        passed,
        is_memory_open: false,
        blocked: vec![format!("It wanted to reach {blocked}")],
    };
    TestRun {
        command: "just test".into(),
        end,
    }
}

impl Truth {
    fn folder(&mut self, work: &WorkPlace) -> &mut Folder {
        self.folders.get_mut(&work.branch).expect("a folder")
    }
}

#[async_trait]
impl Folders for World {
    async fn make(&self, work: &WorkPlace) -> Result<Start, Failure> {
        self.in_folder(work, |truth| {
            let folder = truth.folder(work);
            assert!(folder.commits.is_empty(), "the folder is made twice");
            let base = commit(Vec::new(), "start");
            folder.files.clone_from(&base.files);
            folder.commits.push(base);
        })
        .await;
        self.find(work).await?.ok_or_else(missing)
    }

    async fn find(&self, work: &WorkPlace) -> Result<Option<Start>, Failure> {
        let find = |truth: &mut Truth| {
            let base = truth.folder(work).commits.first().cloned();
            base.map(|base| Start {
                base: base.sha,
                tree: Tree(base.files),
            })
        };
        Ok(self.in_folder(work, find).await)
    }

    async fn is_quiet(&self, _: &WorkPlace) -> Result<bool, Failure> {
        let _look = self.count_look();
        sleep(SHORT).await;
        self.point().await;
        Ok(!self.truth().plan.is_loud)
    }

    async fn tree(&self, work: &WorkPlace) -> Result<Tree, Failure> {
        let files = |truth: &mut Truth| Tree(truth.folder(work).files.clone());
        Ok(self.in_folder(work, files).await)
    }

    async fn agent_place(&self, work: &WorkPlace) -> Result<AgentPlace, Failure> {
        self.truth().places += 1;
        Ok(AgentPlace {
            folder: work.branch.clone().into(),
            git: "git".into(),
            covered: Vec::new(),
            reads: Vec::new(),
            temp: "temp".into(),
            network: Network::default(),
        })
    }

    async fn review_place(&self, work: &WorkPlace, commit: &Sha) -> Result<AgentPlace, Failure> {
        let copy = |truth: &mut Truth| {
            let commits = truth.folder(work).commits.iter();
            let its = commits.rev().find(|one| one.sha == *commit).cloned();
            let its = its.ok_or_else(missing)?;
            // Agents know a folder by the name of its branch.
            let name = format!("{COPY}{}", work.branch);
            let mut copy = Folder::default();
            copy.files = its.files;
            truth.folders.insert(name.clone(), copy);
            truth.places += 1;
            Ok(name)
        };
        let name = self.in_folder(work, copy).await?;
        Ok(AgentPlace {
            folder: name.into(),
            git: "git".into(),
            covered: Vec::new(),
            reads: Vec::new(),
            temp: "temp".into(),
            network: Network::default(),
        })
    }

    async fn changed(&self, work: &WorkPlace, commit: &Sha) -> Result<Changed, Failure> {
        let look = |truth: &mut Truth| {
            let folder = truth.folder(work);
            let text = |files: &str| Some(Text::Whole(format!("{}\n", files.replace('+', "\n"))));
            let was = text(&folder.commits[0].files);
            let its = folder.commits.iter().rev().find(|one| one.sha == *commit);
            let its = its.ok_or_else(missing)?;
            Ok(Changed {
                tree: Tree(its.files.clone()),
                files: vec![FilePair {
                    path: "src/pay.rs".into(),
                    old_path: None,
                    was,
                    now: text(&its.files),
                }],
            })
        };
        self.in_folder(work, look).await
    }

    async fn leave_place(&self, place: &AgentPlace) {
        self.point().await;
        let mut truth = self.truth();
        truth.places -= 1;
        let name = place.folder.to_str().expect("a name");
        if name.starts_with(COPY) {
            truth.folders.remove(name).expect("a copy");
        }
    }

    async fn clean_up(&self) {
        self.truth().cleaned += 1;
    }

    async fn test(
        &self,
        work: &WorkPlace,
        stop: CancellationToken,
    ) -> Result<Cut<Tested>, Failure> {
        let tested = self.in_folder(work, |truth| {
            let files = truth.folder(work).files.clone();
            let wants = truth.plan.tests_want.as_ref();
            let is_fine = !files.contains("conflict") && wants.is_none_or(|x| files.contains(x));
            let blocked = truth.plan.blocked.as_deref().unwrap_or("example.com");
            Tested {
                run: (!truth.plan.has_no_tests).then(|| test_run(is_fine, blocked)),
                tree: Tree(files),
            }
        });
        tokio::select! {
            tested = tested => Ok(Cut::Done(tested)),
            () = stop.cancelled() => Ok(Cut::Stopped),
        }
    }

    async fn guide(&self, _: &WorkPlace) -> Result<Guide, Failure> {
        Ok(self.truth().plan.guide.clone())
    }

    async fn template(&self, _: &WorkPlace, _: Option<&str>) -> Result<RepoTemplate, Failure> {
        let text = self.truth().plan.template.clone();
        Ok(text.map_or(RepoTemplate::None, RepoTemplate::Text))
    }

    async fn places(&self, work: &WorkPlace) -> Result<Places, Failure> {
        Ok(Places {
            work: vec![format!("/home/alex/works/{}", work.branch)],
            copies: vec!["/home/alex/temp".into()],
            home: vec!["/home/alex".into()],
        })
    }

    async fn newest(&self, work: &WorkPlace) -> Result<Newest, Failure> {
        if self.truth().plan.has_no_commits {
            return Err(missing());
        }
        let look = |truth: &mut Truth| {
            let folder = truth.folder(work);
            let Commit {
                sha,
                parents,
                files,
            } = newest(folder).clone();
            Newest {
                commit: sha,
                parents,
                tree: Tree(files),
                open_merge: folder
                    .half_merge
                    .as_ref()
                    .map(|files| Tree(format!("{files}+conflict"))),
            }
        };
        Ok(self.in_folder(work, look).await)
    }

    async fn commit(
        &self,
        work: &WorkPlace,
        since: &Sha,
        files: &Tree,
        message: &str,
    ) -> Result<Option<Sha>, Failure> {
        let expected = self.truth().plan.message.clone();
        assert_eq!(message, expected.as_deref().unwrap_or("Pay by card"));
        let commit_all = |truth: &mut Truth| {
            let folder = truth.folder(work);
            assert_eq!(folder.files, files.0, "other files than were tested");
            let is_merge = folder.half_merge.is_some();
            if is_merge && newest(folder).parents == [since.clone(), main_branch()] {
                return Some(newest(folder).sha.clone());
            }
            assert_eq!(newest(folder).sha, *since);
            if newest(folder).files == folder.files {
                return None;
            }
            let merged = is_merge.then(main_branch);
            let parents = [newest(folder).sha.clone()].into_iter().chain(merged);
            let commit = commit(parents.collect(), &folder.files);
            folder.commits.push(commit.clone());
            Some(commit.sha)
        };
        let commit = self.in_folder(work, commit_all).await;
        // As in Git, the merge is only over some steps after its commit.
        self.in_folder(work, |truth| truth.folder(work).half_merge = None)
            .await;
        Ok(commit)
    }

    async fn inspect(&self, work: &WorkPlace) -> Result<Vec<WeakChange>, Failure> {
        let weak = |truth: &mut Truth| truth.plan.weakened.as_deref().map(weak_change);
        let weak = self.in_folder(work, weak).await;
        Ok(weak.into_iter().collect())
    }

    async fn push(&self, work: &WorkPlace, commit: &Sha) -> Result<(), Failure> {
        if self.truth().plan.is_offline {
            return Err(Failure {
                why: "You're offline".into(),
                again: true,
            });
        }
        let left = self.truth().plan.refused_pushes;
        if left > 0 {
            self.in_folder(work, |truth| truth.plan.refused_pushes = left - 1)
                .await;
            return Err(Failure {
                why: "a hook of the repo said no".into(),
                again: true,
            });
        }
        if self.truth().folder(work).half_merge.is_some() {
            return Err(Failure {
                why: "a merge is still open".into(),
                again: false,
            });
        }
        let push = |truth: &mut Truth| {
            let commits = truth.folder(work).commits.clone();
            let is_known = |remote: &Commit| commits.contains(remote);
            let remote = truth.remote.get(&work.branch);
            assert!(remote.is_none_or(is_known), "a push over a foreign commit");
            let new = commits.into_iter().find(|one| one.sha == *commit);
            let new = new.expect("the commit is there");
            assert_ne!(remote, Some(&new), "it is pushed twice");
            truth.deeds.push(format!("push {}", new.files));
            truth.remote.insert(work.branch.clone(), new);
        };
        self.in_folder(work, push).await;
        Ok(())
    }

    async fn remote(&self, work: &WorkPlace) -> Result<Option<Sha>, Failure> {
        if self.truth().plan.is_offline {
            return Err(Failure {
                why: "You're offline".into(),
                again: true,
            });
        }
        let look = |truth: &mut Truth| {
            let remote = truth.remote.get(&work.branch);
            remote.map(|commit| commit.sha.clone())
        };
        Ok(self.in_folder(work, look).await)
    }

    async fn merge_main(&self, work: &WorkPlace, since: &Sha) -> Result<Merged, Failure> {
        // It can be cut short in the middle.
        self.in_folder(work, |truth| {
            let folder = truth.folder(work);
            assert_eq!(folder.half_merge, None, "a merge into a half one");
            assert_eq!(newest(folder).sha, *since);
            folder.half_merge = Some(folder.files.clone());
            folder.files = format!("{}+conflict", folder.files);
        })
        .await;
        let end = |truth: &mut Truth| {
            let is_clean = truth.plan.merges_cleanly;
            let folder = truth.folder(work);
            if !is_clean {
                let tree = Tree(folder.files.clone());
                let files = vec!["a.rs".into()];
                return Merged::Conflict { files, tree };
            }
            folder.files = folder.files.replace("conflict", "main");
            folder.half_merge = None;
            let parents = vec![newest(folder).sha.clone(), main_branch()];
            let merge = commit(parents, &folder.files);
            folder.commits.push(merge.clone());
            Merged::Done {
                commit: merge.sha,
                tree: Tree(merge.files),
            }
        };
        Ok(self.in_folder(work, end).await)
    }

    async fn leave_merge(&self, work: &WorkPlace, head: Option<&Sha>) -> Result<(), Failure> {
        let leave = |truth: &mut Truth| {
            let folder = truth.folder(work);
            assert_eq!(Some(&newest(folder).sha), head);
            if let Some(files) = folder.half_merge.take() {
                folder.files = files;
            }
        };
        self.in_folder(work, leave).await;
        Ok(())
    }
}

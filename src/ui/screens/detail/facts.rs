//! The data that the texts about an item are made of.

use super::subject::Subject;
use super::talk::unsent_of;
use crate::domain::work::WorkView;
use crate::domain::{
    BoardKind, Column, Person, Pr, ReviewDraft, Run, Session, Sprint, Story, UnsentPost,
};

/// A copy of that data. As long as it stays the same, so do the texts, whatever
/// else is new in a snapshot.
#[derive(PartialEq)]
pub struct Facts {
    story: Option<Story>,
    prs: Vec<Pr>,
    sessions: Vec<Session>,
    works: Vec<WorkView>,
    knows_works: bool,
    run: Option<Run>,
    /// Of each pull request: those that count, and those that were replaced.
    runs: Vec<(Vec<Run>, Vec<Run>)>,
    /// Of each pull request: whether its runs were read.
    known_runs: Vec<bool>,
    me: Person,
    github_me: Option<Person>,
    board: BoardKind,
    columns: Vec<Column>,
    sprints: Vec<Sprint>,
    posts: Vec<UnsentPost>,
    reviews: Vec<ReviewDraft>,
}

impl Facts {
    pub fn of(subject: &Subject) -> Self {
        let runs = subject.prs.iter().map(|pr| {
            let (current, replaced) = subject.runs_of(pr);
            (copies(&current), copies(&replaced))
        });
        let known_runs = subject.prs.iter().map(|pr| subject.knows_runs_of(pr));
        let snapshot = subject.snapshot;
        let is_here = |draft: &&ReviewDraft| subject.prs.iter().any(|pr| pr.id == draft.pr);
        Self {
            story: subject.story.cloned(),
            prs: copies(&subject.prs),
            sessions: copies(&subject.sessions),
            works: copies(&subject.works),
            knows_works: subject.knows_works(),
            run: subject.run.cloned(),
            runs: runs.collect(),
            known_runs: known_runs.collect(),
            me: snapshot.me.clone(),
            github_me: snapshot.github_me.clone(),
            board: snapshot.board,
            columns: snapshot.columns.clone(),
            sprints: snapshot.sprints.clone(),
            posts: unsent_of(subject).cloned().collect(),
            reviews: snapshot.reviews.iter().filter(is_here).cloned().collect(),
        }
    }

    pub fn works(&self) -> &[WorkView] {
        &self.works
    }
}

fn copies<T: Clone>(items: &[&T]) -> Vec<T> {
    items.iter().map(|item| (*item).clone()).collect()
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use crate::domain::fixtures::*;
    use crate::domain::samples::{repo, sprint};
    use crate::domain::work::Phase;
    use crate::domain::{ItemRef, Repo, Run, RunState, SessionState, Snapshot, Story};
    use crate::ui::screens::detail::{Detail, Subject, Tab};

    fn data() -> Snapshot {
        let mut pr = pr(1);
        pr.story = Some(key("PAY-1"));
        let mut mine = run(1, RunState::Failed);
        mine.pr = Some(pr.id.clone());
        mine.branch = pr.branch.clone();
        let id = pr.id.repo.clone();
        Snapshot {
            stories: vec![story("PAY-1"), story("PAY-2")],
            prs: vec![pr],
            repos: vec![Repo { id, ..repo() }],
            sprints: vec![sprint()],
            runs: vec![mine],
            sessions: vec![session("PAY-1", SessionState::Working, 1)],
            works: Some(
                ["PAY-1", "PAY-2"]
                    .map(|x| work(x, Phase::Checking, 1))
                    .into(),
            ),
            ..snapshot()
        }
    }

    /// Whether the rows of any tab are made anew after this change.
    fn is_made_anew(change: impl Fn(&mut Snapshot)) -> bool {
        let before = data();
        let mut after = before.clone();
        change(&mut after);
        let item = ItemRef::Story(key("PAY-1"));
        let made = Tab::ALL.map(|tab| {
            let mut detail = Detail::open(&item, &before).expect("it is there");
            detail.tab = tab;
            let rows = |detail: &Detail, s: &Snapshot| {
                detail.doc(&Subject::find(&item, s).expect("it is there"))
            };
            let first = rows(&detail, &before);
            detail.follow(&after).expect("it is there");
            !Rc::ptr_eq(&first, &rows(&detail, &after))
        });
        assert!(made.iter().all(|x| *x == made[0]), "{made:?}");
        made[0]
    }

    #[test]
    fn news_about_others_keep_the_rows() {
        assert!(!is_made_anew(|_| {}));
        assert!(!is_made_anew(|s| s.stories[1].title = "Other".into()));
        assert!(!is_made_anew(|s| s.synced_at = Some(at(99))));
        assert!(!is_made_anew(|s| s.repos[0].synced_at = Some(at(99))));
        assert!(!is_made_anew(|s| s.problems.push("Offline.".into())));
        assert!(!is_made_anew(|s| s.prs.push(pr(2))));
        assert!(!is_made_anew(|s| {
            let mut of_other = newer_run(s);
            of_other.pr = Some(pr_id(2));
            s.runs.push(of_other);
        }));
        assert!(!is_made_anew(|s| {
            s.works.as_mut().expect("works")[1].round = 2;
        }));
        assert!(!is_made_anew(|s| {
            s.sessions.push(session("PAY-2", SessionState::Working, 5));
        }));
    }

    #[test]
    fn news_about_the_item_change_the_rows() {
        let changes: [fn(&mut Snapshot); 13] = [
            |s| s.works.as_mut().expect("works")[0].round = 2,
            |s| s.works = None,
            |s| {
                s.stories[0] = Story {
                    title: "New".into(),
                    ..story("PAY-1")
                }
            },
            |s| s.prs[0].title = "New".into(),
            |s| s.prs.clear(),
            |s| s.sessions[0].since = at(7),
            |s| s.runs[0].state = RunState::Passed,
            |s| s.me = lena(),
            |s| s.github_me = Some(lena()),
            |s| s.columns.clear(),
            |s| s.sprints.clear(),
            |s| s.repos[0].synced_at = None,
            |s| s.repos.clear(),
        ];
        for (index, change) in changes.into_iter().enumerate() {
            assert!(is_made_anew(change), "{index}");
        }
    }

    /// It belongs to the pull request by its branch.
    #[test]
    fn a_newer_run_of_the_same_workflow_changes_the_rows() {
        assert!(is_made_anew(|s| s.runs.push(newer_run(s))));
    }

    fn newer_run(s: &Snapshot) -> Run {
        let mut newer = s.runs[0].clone();
        newer.id = 2;
        newer.at = at(500);
        newer.pr = None;
        newer.state = RunState::Passed;
        newer
    }
}

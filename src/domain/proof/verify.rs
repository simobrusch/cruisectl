//! Compares one proposal with the facts.

use std::collections::BTreeSet;

use super::{
    Answer, CiJob, HeadTests, ProofFacts, ProofState, Proposal, RunBy, Seen, Target, TestEnd,
    TestResult, TestRun, Why, is_blank,
};
use crate::domain::checks::Outcome;
use crate::domain::{ChangeBody, Changes, Check, RowKind, newest};

pub fn verify(proposal: &Proposal, facts: &ProofFacts) -> ProofState {
    if is_blank(&facts.head.0) {
        return ProofState::Missing(Why::NotRead);
    }
    if proposal.commit != facts.head || !facts.criteria.contains(&proposal.criterion) {
        return ProofState::Old;
    }
    match proposal.answer {
        Answer::Met => {}
        Answer::NotMet => return ProofState::Missing(Why::NotMet),
        Answer::Unsure => return ProofState::Missing(Why::Unsure),
    }
    let seen = match &proposal.target {
        None => Err(Why::NoTarget),
        Some(Target::Test { path, name }) => test(path, name, facts),
        Some(Target::Change { path, line }) => change(path, *line, facts),
        Some(Target::Check { name }) => check(name, facts),
    };
    match seen {
        Ok(where_seen) => ProofState::Holds { where_seen },
        Err(why) => ProofState::Missing(why),
    }
}

fn test(path: &str, name: &str, facts: &ProofFacts) -> Result<Seen, Why> {
    let tests = facts.tests.as_ref().ok_or(Why::NotRead)?;
    if is_unread(path, name, tests) || tests.commit != facts.head {
        return Err(Why::NotRead);
    }
    let of_file = tests.found.iter().filter(|test| test.path == path);
    let mut here = of_file.filter(|test| test.name == name);
    let test = here.next().ok_or(Why::NotThere)?;
    if here.next().is_some() {
        return Err(Why::SeveralTests);
    }
    if test.is_skipped {
        return Err(Why::Skipped);
    }
    let by = who_saw(path, name, tests, facts)?;
    let line = test.line;
    Ok(Seen::Test { line, by })
}

/// Whether nobody can tell if the file has such a test, or one more.
fn is_unread(path: &str, name: &str, tests: &HeadTests) -> bool {
    let mut unread = tests.unread.iter();
    unread.any(|it| it.path == path && it.name == name)
}

/// A run, and what it says about one test.
struct Part<'a> {
    run: &'a TestRun,
    sure: Vec<&'a TestResult>,
    /// These may be of another test with the same name.
    doubtful: Vec<&'a TestResult>,
}

impl<'a> Part<'a> {
    fn of(run: &'a TestRun, path: &str, name: &str, tests: &HeadTests) -> Self {
        let of = |wanted| {
            let named = run.results.iter().filter(|result| result.name == name);
            let owner = |it: &TestResult| owner(it.path.as_deref(), path, name, tests);
            named.filter(|result| owner(result) == wanted).collect()
        };
        Self {
            run,
            sure: of(Owner::This),
            doubtful: of(Owner::Unknown),
        }
    }

    fn all(&self) -> impl Iterator<Item = &'a TestResult> {
        self.sure.iter().chain(&self.doubtful).copied()
    }

    /// Only a sure pass is one, and only if nothing in the run speaks against it.
    fn passes(&self, case: Option<&str>) -> bool {
        let is_case = |result: &TestResult| result.case.as_deref() == case;
        let mut of_case = self.all().filter(|result| is_case(result));
        self.run.is_whole
            && self.sure.iter().any(|result| is_case(result))
            && of_case.all(|result| result.end == TestEnd::Passed)
    }
}

/// Who saw the test pass on this commit, in each of its cases.
fn who_saw(path: &str, name: &str, tests: &HeadTests, facts: &ProofFacts) -> Result<RunBy, Why> {
    let of_head = facts.runs.iter().filter(|run| run.commit == facts.head);
    let parts: Vec<Part> = of_head
        .map(|run| Part::of(run, path, name, tests))
        .collect();
    let is_sure = |end| parts.iter().flat_map(|it| &it.sure).any(|it| it.end == end);
    let mut doubtful = parts.iter().flat_map(|part| &part.doubtful).peekable();
    let has_doubtful = doubtful.peek().is_some();
    if is_sure(TestEnd::Failed) {
        return Err(Why::Failed);
    }
    if doubtful.any(|result| result.end == TestEnd::Failed) {
        return Err(Why::SeveralTests);
    }
    let results = parts.iter().flat_map(Part::all);
    let cases: BTreeSet<Option<&str>> = results.map(|result| result.case.as_deref()).collect();
    let passes = |case| parts.iter().any(|part| part.passes(case));
    if !cases.is_empty() && cases.iter().copied().all(passes) {
        // The one that says most about the test. Others can look at CI too.
        let rank = |part: &&Part| {
            let passed = cases.iter().filter(|case| part.passes(**case)).count();
            let is_ci = matches!(part.run.by, RunBy::Ci(_));
            (cases.len() - passed, !is_ci)
        };
        let shown = parts.iter().min_by_key(rank).ok_or(Why::NotSeen)?;
        return Ok(shown.run.by.clone());
    }
    let is_cut = !facts.has_all_runs || parts.iter().any(|part| !part.run.is_whole);
    Err(if has_doubtful {
        Why::SeveralTests
    } else if is_cut {
        Why::NotRead
    } else if is_sure(TestEnd::Skipped) {
        Why::Skipped
    } else {
        Why::NotSeen
    })
}

/// Which test a result with the right name is about.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    This,
    Other,
    Unknown,
}

fn owner(of_result: Option<&str>, path: &str, name: &str, tests: &HeadTests) -> Owner {
    let named = || tests.found.iter().filter(|test| test.name == name);
    let is_sure = !tests.unread.iter().any(|unread| unread.name == name);
    let is_only_one = is_sure && named().count() == 1;
    let is_known =
        |file: &str| named().any(|test| test.path == file) || is_unread(file, name, tests);
    match of_result {
        Some(file) if file == path => Owner::This,
        Some(file) if is_known(file) => Owner::Other,
        None if is_only_one => Owner::This,
        // The run may name the file in another way.
        _ => Owner::Unknown,
    }
}

fn change(path: &str, line: u32, facts: &ProofFacts) -> Result<Seen, Why> {
    let changes = facts.changes.as_ref().ok_or(Why::NotRead)?;
    if changes.head != facts.head {
        return Err(Why::NotRead);
    }
    if is_changed(changes, path, line) {
        Ok(Seen::Change)
    } else if is_cut(changes, path) {
        Err(Why::NotRead)
    } else {
        Err(Why::NotThere)
    }
}

fn is_changed(changes: &Changes, path: &str, line: u32) -> bool {
    let bodies = bodies(changes, path);
    let mut rows = bodies.flat_map(|body| match body {
        ChangeBody::Rows(hunks) => hunks.iter().flat_map(|hunk| &hunk.lines).collect(),
        _ => Vec::new(),
    });
    rows.any(|row| row.kind == RowKind::Added && row.new == Some(line) && !is_blank(&row.text))
}

/// Whether the file may have more changes than we know.
fn is_cut(changes: &Changes, path: &str) -> bool {
    let is_unread = |body: &ChangeBody| match body {
        ChangeBody::Rows(hunks) => {
            let mut rows = hunks.iter().flat_map(|hunk| &hunk.lines);
            rows.any(|row| row.kind == RowKind::Cut)
        }
        ChangeBody::TooLarge | ChangeBody::NoPatch | ChangeBody::Unreadable => true,
        ChangeBody::OnlyRenamed | ChangeBody::Binary => false,
    };
    let mut bodies = bodies(changes, path).peekable();
    let is_unknown = bodies.peek().is_none() && changes.is_cut;
    is_unknown || bodies.any(is_unread)
}

fn bodies<'a>(changes: &'a Changes, path: &str) -> impl Iterator<Item = &'a ChangeBody> {
    let files = changes.files.iter().filter(move |file| file.path == path);
    files.map(|file| &file.body)
}

/// Every check of this name has to pass, because nobody can tell which one is
/// meant.
fn check(name: &str, facts: &ProofFacts) -> Result<Seen, Why> {
    let checks = facts.checks.as_ref().ok_or(Why::NotRead)?;
    if checks.commit != facts.head {
        return Err(Why::NotRead);
    }
    let named = newest(checks.all.clone())
        .into_iter()
        .filter(|check| check.name == name);
    let named: Vec<Check> = named.collect();
    let is_any = |outcome| named.iter().any(|check| check.state.outcome() == outcome);
    let Some(first) = named.first() else {
        return Err(Why::NotThere);
    };
    if is_any(Outcome::Failed) {
        return Err(Why::Failed);
    }
    if named
        .iter()
        .all(|check| check.state.outcome() == Outcome::Passed)
    {
        return Ok(Seen::Check(CiJob {
            check: first.name.clone(),
            job: first.job,
            url: first.url.clone(),
        }));
    }
    Err(if is_any(Outcome::NothingToDo) {
        Why::Skipped
    } else {
        Why::NotSeen
    })
}

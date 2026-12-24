//! Compares one proposal with the facts.

use super::{
    CiJob, HeadTests, ProofFacts, ProofState, Proposal, RunBy, Seen, Target, TestEnd, TestResult,
    TestRun, Why,
};
use crate::domain::checks::Outcome;
use crate::domain::{ChangeBody, Changes, Check, RowKind, newest};

pub fn verify(proposal: &Proposal, facts: &ProofFacts) -> ProofState {
    if facts.head.0.trim().is_empty() {
        return ProofState::Missing(Why::NotRead);
    }
    if proposal.commit != facts.head || !facts.criteria.contains(&proposal.criterion) {
        return ProofState::Old;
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
    let mut here = tests
        .found
        .iter()
        .filter(|test| test.path == path && test.name == name);
    let Some(test) = here.next() else {
        let is_unread = tests.unread.iter().any(|unread| unread == path);
        return Err(if is_unread {
            Why::NotRead
        } else {
            Why::NotThere
        });
    };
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

/// Who saw the test pass on this commit.
fn who_saw(path: &str, name: &str, tests: &HeadTests, facts: &ProofFacts) -> Result<RunBy, Why> {
    let named = tests.found.iter().filter(|test| test.name == name);
    let is_only_one = named.count() == 1 && tests.unread.is_empty();
    let of_head = facts.runs.iter().filter(|run| run.commit == facts.head);
    let ends: Vec<_> = of_head
        .map(|run| (run, end_in(run, path, name, is_only_one)))
        .collect();
    let has = |why| ends.iter().any(|(_, end)| *end == Err(why));
    if has(Why::Failed) {
        return Err(Why::Failed);
    }
    let passed = || {
        let passed = ends.iter().filter(|(_, end)| end.is_ok());
        passed.map(|(run, _)| &run.by)
    };
    // Others can look at CI too.
    let in_ci = passed().find(|by| matches!(by, RunBy::Ci(_)));
    if let Some(by) = in_ci.or_else(|| passed().next()) {
        return Ok(by.clone());
    }
    let reasons = [Why::SeveralTests, Why::Skipped];
    Err(reasons
        .into_iter()
        .find(|why| has(*why))
        .unwrap_or(Why::NotSeen))
}

/// How a run ended for this test, which has to pass in all its cases.
fn end_in(run: &TestRun, path: &str, name: &str, is_only_one: bool) -> Result<(), Why> {
    let is_here = |of_run: &Option<String>| of_run.as_deref().is_none_or(|it| it == path);
    let all = run.results.iter();
    let results: Vec<_> = all
        .filter(|result| result.name == name && is_here(&result.path))
        .collect();
    let is_certain = |result: &TestResult| is_only_one || result.path.is_some();
    let has = |end| results.iter().any(|it| it.end == end && is_certain(it));
    if results.is_empty() {
        Err(Why::NotSeen)
    } else if has(TestEnd::Failed) {
        Err(Why::Failed)
    } else if !results.iter().all(|result| is_certain(result)) {
        Err(Why::SeveralTests)
    } else if has(TestEnd::Skipped) {
        Err(Why::Skipped)
    } else {
        Ok(())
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
    rows.any(|row| row.kind == RowKind::Added && row.new == Some(line))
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
    let checks = &facts.checks.as_ref().ok_or(Why::NotRead)?.all;
    let named = newest(checks.clone())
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

//! The words for what a work waits for and what it asks.

use std::fmt;

use super::{
    Change, Hold, LeftOver, LimitKind, MERGES, Need, Open, RED_TESTS, RERUNS, REVIEWS, ROUNDS,
    Standstill, Step, Why,
};
use crate::domain::checks::quoted;
use crate::domain::{Readiness, ReadyAnswer};

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Folder => "making the work folder",
            Self::Readiness => "checking whether the story is ready",
            Self::Plan => "planning",
            Self::Build => "building the story",
            Self::Test => "testing",
            Self::Commit => "committing",
            Self::Inspect => "looking for weakened checks",
            Self::Push => "pushing the branch",
            Self::Open => "opening the draft",
            Self::AskCopilot => "asking Copilot for a review",
            Self::Review => "reviewing the change",
            Self::Describe => "describing the pull request",
            Self::Rerun { run, .. } => return write!(f, "starting run {run} again"),
            Self::Fix => "fixing what is open",
            Self::MergeMain => "merging the main branch",
            Self::ReadFolder => "looking at the files in the work folder",
        };
        f.write_str(text)
    }
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Slot => "Waits for a free agent",
            Self::UsageLimit => "Waits for the end of a usage limit",
            Self::ChecksRunning => "The checks are running",
            Self::ChecksStarting => "Waits for the checks to start",
            Self::ChecksDown => "The checks don't start",
            Self::AiReview => "Waits for the review of an AI",
            Self::OwnReview => "Our own review of this commit is missing",
            Self::Answers => "The agent's reasons aren't with their comments yet",
            Self::Unreachable => "GitHub doesn't answer",
            Self::OtherHead => "GitHub shows another commit than the one we pushed",
            Self::StepUnclear => "It's unclear how the last step ended",
        })
    }
}

impl fmt::Display for Hold {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Paused => f.write_str("Paused. Go on when you like."),
            Self::TakenOver => f.write_str("You have taken over. Hand it back when you are done."),
            Self::AskPush => f.write_str("Ready to push. Look at the commits, then go on."),
            Self::Weakened(ids) => {
                let checks = count(ids.len(), "check was", "checks were");
                write!(
                    f,
                    "{checks} weakened. Accept that with a reason, or have it undone."
                )
            }
            Self::Needs(need) => need.fmt(f),
        }
    }
}

impl fmt::Display for Need {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&question(self))
    }
}

fn failed(step: Step, why: &str) -> String {
    if step == Step::Review {
        format!(
            "The review by a second agent failed: {why}. Fix the cause and go on. {OTHER_REVIEWER}"
        )
    } else {
        format!("{} failed: {why}. Fix the cause and go on.", capital(step))
    }
}

/// Every question has its own arm here, so that none can lack its words.
fn question(need: &Need) -> String {
    match need {
        Need::NotReady(answer) => not_ready(answer),
        Need::NotChecked(why) => not_checked(why),
        Need::StepFailed { step, why } => failed(*step, &quoted(why)),
        Need::Stalled(step) => {
            let step = capital(*step);
            format!("{step} keeps stalling. Go on to try again, or take over.")
        }
        Need::StepLimit { step, kind } => {
            let (step, kind) = (capital(*step), limit(*kind));
            format!("{step} reached its {kind} limit. Go on for as much again, or take over.")
        }
        Need::WorkLimit(kind) => {
            let kind = limit(*kind);
            format!("The work reached its {kind} limit. Go on for as much again, or take over.")
        }
        Need::StepUnclear(step) => {
            format!("It's unclear whether {step} worked. Go on to look again.")
        }
        Need::Login(command) => {
            format!(
                "The agent needs a login. Run {} and go on.",
                quoted(command)
            )
        }
        Need::ReviewerLogin(command) => {
            let command = quoted(command);
            format!(
                "The second agent, which reviews the change, needs a login. Run {command} and \
                 go on. {OTHER_REVIEWER}"
            )
        }
        Need::GaveUp(words) => {
            let words = quoted(words);
            format!(
                "The agent gave up and says: {words}. Answer it, or go on once it is settled. \
                 You can also take over or drop the work."
            )
        }
        Need::RoundsUsed(open) => {
            let open = points(open);
            format!(
                "{ROUNDS} rounds are used up and {open}. Go on for {ROUNDS} more, or take over."
            )
        }
        Need::NoProgress { sign, open } => standstill(*sign, open),
        Need::RerunsUsed { run } => format!(
            "Run {run} was cancelled again after {RERUNS} new starts. Find out why, then go on."
        ),
        Need::MergesUsed => format!(
            "The main branch was merged {MERGES} times and conflicts again. \
             Go on to merge it once more, or take over."
        ),
        Need::ReviewsUsed => format!(
            "The change was reviewed {REVIEWS} times without an end. \
             Go on for more reviews, or take over."
        ),
        Need::Disputed(open) => {
            let points = count(open.len(), "point", "points");
            format!(
                "The agents can't settle {points} by themselves. Decide each one: have it \
                 fixed, or leave it for a reason. You can also take over."
            )
        }
        Need::NotFinished { left, points } => {
            let rest = rest(left, points);
            format!(
                "People can read the pull request now, but {rest}. \
                 Go on to finish and push it, or leave the pull request as it is."
            )
        }
        Need::TestsRed => format!(
            "The tests failed {RED_TESTS} times in a row. Go on to run them again, and for more \
             tries if they still fail, or take over."
        ),
        Need::PrClosed(pr) => {
            let pr = quoted(&pr.to_string());
            format!("{pr} is closed or merged. Open it again and go on, or drop the work.")
        }
        Need::CheckNeedsYou(name) => {
            let name = quoted(name);
            format!("The check {name} needs you. Look at it on GitHub, then go on.")
        }
        Need::Unproven(gaps) => {
            let first = gaps.first().map(ToString::to_string).unwrap_or_default();
            format!("It isn't proven to be clean. {first}")
        }
        Need::NotCleanWithTeam(open) => with_team(open),
        Need::WaitedTooLong(why) => format!("{why}, for too long now. Look into it, then go on."),
        Need::NotReadable(parts) => not_readable(parts),
        Need::UsageLimit => USAGE_LIMIT.into(),
        Need::NoChange => NO_CHANGE.into(),
        Need::ConflictUnclear => CONFLICT_UNCLEAR.into(),
        Need::ForeignCommit => FOREIGN_COMMIT.into(),
    }
}

fn not_checked(why: &str) -> String {
    let why = quoted(why.trim_end_matches('.'));
    format!(
        "Nobody could check whether the story is ready: {why}. \
         Check again, which costs something, go on without the check, or drop the work."
    )
}

/// The whole reason and the questions stand beside it.
fn not_ready(answer: &ReadyAnswer) -> String {
    let (what, why) = match &answer.readiness {
        Readiness::TooBig(why) => ("is too big for one pull request", why.as_str()),
        Readiness::Unclear(why) => ("isn't clear enough", why.as_str()),
        Readiness::Ready | Readiness::Unknown => ("may not be ready", ""),
    };
    let why = if why.is_empty() {
        String::new()
    } else {
        format!(": {}", quoted(why.trim_end_matches('.')))
    };
    let (asks, advice) = match answer.questions.len() {
        0 => (String::new(), "Tell the agent what to do"),
        many => {
            let questions = count(many, "question is", "questions are");
            (format!(" {questions} open."), "Answer the agent")
        }
    };
    format!(
        "The story {what}{why}.{asks} {advice}, change the story and check again, \
         or go on anyway."
    )
}

const OTHER_REVIEWER: &str =
    "You can also name another \"reviewer\" for this repo in your settings.";
const USAGE_LIMIT: &str =
    "The usage limit of the agent is reached. Go on when you can use it again.";
const NO_CHANGE: &str = "The agent changed nothing. Tell it what is missing, or drop the work.";
const CONFLICT_UNCLEAR: &str = "GitHub sees a conflict, but there is nothing to merge. \
    Look at the pull request, then go on.";
const FOREIGN_COMMIT: &str = "The branch on GitHub has a commit that isn't from here. \
    Take over to bring it in, or go on when it's gone.";

/// What was left behind when the work ended.
impl fmt::Display for LeftOver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Left behind: {}.", rest(self, &[]))
    }
}

/// What is left to do, by name.
fn rest(left: &LeftOver, points: &[Open]) -> String {
    let todo: Vec<String> = left.orders.iter().chain(points).map(name).collect();
    let commit = left.commit.as_ref();
    let commit = commit.map(|commit| format!("the commit {}", quoted(&commit.0)));
    let has_change = left.change == Change::Yes;
    let change = has_change.then(|| "uncommitted changes".to_owned());
    let done = left.done.iter().map(name);
    let local: Vec<String> = done.chain(commit).chain(change).collect();
    let verb = |is_one| if is_one { "isn't" } else { "aren't" };

    let todo = (!todo.is_empty()).then(|| {
        let verb = verb(todo.len() == 1);
        format!("{} {verb} done", names(&todo))
    });
    let local = (!local.is_empty()).then(|| {
        let verb = verb(local.len() == 1 && !has_change);
        format!("{} {verb} pushed", names(&local))
    });
    let unseen = match left.change {
        Change::Unread => Some("nobody has looked at the folder since a step was cut short"),
        Change::Theirs => Some("you still had the folder"),
        Change::Yes | Change::No => None,
    };
    let unseen = unseen.map(str::to_owned);
    let more = "perhaps more than cruisectl knows, since a part of what it saved can't be read";
    let more = left.is_incomplete.then(|| more.to_owned());
    let all: Vec<String> = [todo, local, unseen, more].into_iter().flatten().collect();
    if all.is_empty() {
        "a change isn't pushed".into()
    } else {
        all.join(", and ")
    }
}

fn name(point: &Open) -> String {
    match point {
        Open::Wish { text, .. } => quoted(text),
        Open::Check { name, .. } => format!("the check {}", quoted(name)),
        Open::Undo { .. } => "undoing a weakened check".into(),
        Open::Weakened(_) => "a weakened check".into(),
        Open::Remark(_) => "a comment of an AI".into(),
        Open::Finding(_) => "a finding of our review".into(),
        Open::Conflict(_) => "a conflict".into(),
    }
}

/// The first three, and how many more there are.
fn names(all: &[String]) -> String {
    let more = all.len().saturating_sub(3);
    let more = (more > 0).then(|| format!("{more} more"));
    let shown: Vec<String> = all.iter().take(3).cloned().chain(more).collect();
    joined(&shown)
}

fn joined(all: &[String]) -> String {
    match all.split_last() {
        Some((last, first)) if !first.is_empty() => format!("{} and {last}", first.join(", ")),
        _ => all.concat(),
    }
}

pub(super) fn limit(kind: LimitKind) -> &'static str {
    match kind {
        LimitKind::Time => "time",
        LimitKind::Turns => "turn",
        LimitKind::Price => "price",
    }
}

fn with_team(open: &[Open]) -> String {
    let points = count(open.len(), "new point is", "new points are");
    format!(
        "The team has it, and {points} open. \
         Send it back to the agent, or go on to leave it so."
    )
}

fn not_readable(parts: &[String]) -> String {
    let parts = quoted(&parts.join(", "));
    format!(
        "This version can't read a part of the saved work: {parts}. \
         Update cruisectl, or go on from a safe step."
    )
}

fn standstill(sign: Standstill, open: &[Open]) -> String {
    // The files show that this was done.
    let is_undone = |open: &Open| sign == Standstill::Undone && matches!(open, Open::Undo { .. });
    let open: Vec<Open> = open
        .iter()
        .filter(|open| !is_undone(open))
        .cloned()
        .collect();
    let is_order = |open: &&Open| open.order().is_some();
    let orders: Vec<Open> = open.iter().filter(is_order).cloned().collect();
    if !orders.is_empty() && sign != Standstill::SameFailure {
        return without_orders(sign, &open, &orders);
    }
    let what = what_happened(sign);
    let is_about_files = !matches!(sign, Standstill::NothingChanged | Standstill::SameFailure);
    let and = if is_about_files && open.is_empty() {
        String::new()
    } else {
        format!(", and {}", points(&open))
    };
    let then = match sign {
        Standstill::NothingChanged => "Go on to check again, or take over.".into(),
        Standstill::Undone => "Go on to check them again, or tell the agent what to try.".into(),
        Standstill::OldTree | Standstill::MaybeOldTree => {
            "Go on to use them anyway, or take over.".into()
        }
        Standstill::SameFailure => format!("Go on for {ROUNDS} more rounds, or take over."),
    };
    format!("{what}{and}. {then}")
}

/// Whoever goes on gives up these orders or says that they are done, so all of
/// them are named.
fn without_orders(sign: Standstill, open: &[Open], orders: &[Open]) -> String {
    let what = what_happened(sign);
    let named: Vec<String> = orders.iter().map(name).collect();
    let (named, is_one) = (joined(&named), orders.len() == 1);
    let counts = if is_one {
        "still counts"
    } else {
        "still count"
    };
    let others = open.len() - orders.len();
    let others = match others {
        0 => String::new(),
        others => format!(" {} open, and", count(others, "point is", "points are")),
    };
    let (it, they_are) = if is_one {
        ("it", "that is")
    } else {
        ("them", "they are")
    };
    format!(
        "{what}:{others} {named} {counts} as open. \
         Go on without {it} if {they_are} done or not needed, or take over."
    )
}

fn what_happened(sign: Standstill) -> &'static str {
    match sign {
        Standstill::NothingChanged => "The last fix changed no file",
        Standstill::Undone => "The weakening is undone, so the files are as they were before",
        Standstill::OldTree => "The folder has older files again",
        Standstill::MaybeOldTree => {
            "These may be older files, as nobody has seen all that were there"
        }
        Standstill::SameFailure => "A check fails as before",
    }
}

fn points(open: &[Open]) -> String {
    // Only our own tests can use up a round without a point.
    if open.is_empty() {
        return "the tests fail".into();
    }
    count(open.len(), "point is", "points are") + " open"
}

fn count(number: usize, one: &str, many: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { many })
}

fn capital(step: Step) -> String {
    let text = step.to_string();
    let (first, rest) = text.split_at(1);
    first.to_uppercase() + rest
}

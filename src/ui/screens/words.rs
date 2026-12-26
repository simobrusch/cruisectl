//! Short texts and marks that several screens share.

use jiff::Timestamp;
use ratatui::style::Style;
use ratatui::text::Span;

use crate::domain::work::{Hold, Phase, Spent, WorkView};
use crate::domain::{
    Link, Pr, PrState, Right, RunState, SessionState, Snapshot, Story, StoryKey, Verdict, Wants,
};
use crate::ports::no_connection;
use crate::ui::Cmd;
use crate::ui::forms::NOT_YET;
use crate::ui::text::clean;
use crate::ui::theme::Theme;
use crate::ui::unsaved::{edit_mark, is_saving, is_unsaved, key_text, off_the_board};

pub const LOADING: &str = "Loading...";
pub const LOADING_STORY: &str = "Loading the whole story...";
pub const NOTHING_MATCHES: &str = "Nothing matches.";

/// How long ago something was, in the largest unit: `8m`, `2h` or `3d`.
pub fn age(now: Timestamp, since: Timestamp) -> String {
    // The clocks of the services may be ahead.
    let minutes = now.duration_since(since).as_mins().max(0);
    match minutes {
        0 => "now".into(),
        1..60 => format!("{minutes}m"),
        60..1440 => format!("{}h", minutes / 60),
        _ => format!("{}d", minutes / 1440),
    }
}

/// How long something took: `31s`, `3m 2s` or `1h 5m`.
pub fn duration(seconds: u32) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m {}s", seconds / 60, seconds % 60),
        _ => format!("{}h {}m", seconds / 3600, seconds / 60 % 60),
    }
}

/// Without the owner, who is mostly the same for all of them.
pub fn repo_name(id: &str) -> &str {
    id.rsplit('/').next().unwrap_or_default()
}

/// The key, with `…` while a change of the story is on its way.
pub fn story_key(key: &StoryKey, s: &Snapshot) -> String {
    let mark = if is_saving(key, s) || s.pending.contains(key) {
        " …"
    } else {
        ""
    };
    clean(key_text(key, s)) + mark
}

/// For what may be wrong.
const UNSURE: &str = " ?";

/// Which story a pull request belongs to, and how sure that is.
pub fn link_text(pr: &Pr) -> String {
    let story = pr.story.as_ref().map(|key| clean(&key.0));
    match (pr.link, story) {
        (Link::Manual, None) => "None, as you said".into(),
        (_, None) => "None that it names".into(),
        (Link::Manual, Some(key)) => format!("{key}, linked by you"),
        (Link::Branch, Some(key)) => format!("{key}, named in the branch"),
        (Link::Title, Some(key)) => format!("{key}, named in the title"),
        (Link::Guess | Link::None, Some(key)) => {
            format!("{key}{UNSURE}   only its text names it")
        }
    }
}

/// Behind the story of a pull request, if nothing but its text names it.
pub fn link_mark(pr: &Pr) -> &'static str {
    match pr.link {
        Link::Guess => UNSURE,
        _ => "",
    }
}

/// The title, with a mark if it is only a part of another story.
pub fn story_title(story: &Story) -> String {
    let mark = if story.sub_task_of.is_some() {
        "↳ "
    } else {
        ""
    };
    format!("{mark}{}", clean(&story.title))
}

/// The title of a row, after a word on a change that Jira doesn't have.
pub fn marked_title(story: &Story, s: &Snapshot) -> String {
    let title = story_title(story);
    match edit_mark(story, s) {
        Some(mark) => format!("[{mark}] {title}"),
        None => title,
    }
}

/// `1 story` or `3 stories`.
pub fn count(number: usize, one: &str, many: &str) -> String {
    let word = if number == 1 { one } else { many };
    format!("{number} {word}")
}

pub fn open_threads(number: u32) -> String {
    let word = if number == 1 { "thread" } else { "threads" };
    format!("{number} open {word}")
}

/// A symbol, a word and a color, so that no state depends on color alone.
#[derive(Clone, Copy)]
pub struct Mark {
    pub symbol: &'static str,
    pub word: &'static str,
    pub style: Style,
}

impl Mark {
    pub fn span(self) -> Span<'static> {
        Span::styled(format!("{} {}", self.symbol, self.word), self.style)
    }
}

/// How the state of a run or a job looks.
pub fn run_mark(state: RunState, theme: Theme) -> Mark {
    let (symbol, style) = match state {
        RunState::Queued => ("○", theme.dim()),
        RunState::Running => ("●", theme.active()),
        RunState::Passed => ("✓", theme.good()),
        RunState::Failed | RunState::TimedOut | RunState::StartupFailure => ("✗", theme.danger()),
        RunState::WaitingForApproval | RunState::ActionRequired => ("!", theme.warning()),
        RunState::Cancelled | RunState::Skipped | RunState::Neutral | RunState::Stale => {
            ("–", theme.dim())
        }
        RunState::Other => ("?", theme.warning()),
    };
    Mark {
        symbol,
        word: run_word(state),
        style,
    }
}

/// What started a run, such as `push`. Empty if GitHub didn't tell.
pub fn run_event(event: &str) -> String {
    match event {
        "workflow_dispatch" => "by hand".into(),
        "schedule" => "by schedule".into(),
        "merge_group" => "merge queue".into(),
        other => clean(other).replace('_', " "),
    }
}

pub fn run_word(state: RunState) -> &'static str {
    match state {
        RunState::Queued => "queued",
        RunState::Running => "running",
        RunState::Passed => "passed",
        RunState::Failed => "failed",
        RunState::WaitingForApproval => "waiting for approval",
        RunState::Cancelled => "cancelled",
        RunState::Skipped => "skipped",
        RunState::TimedOut => "timed out",
        RunState::ActionRequired => "needs you on GitHub",
        RunState::StartupFailure => "could not start",
        RunState::Neutral => "neutral",
        RunState::Stale => "never ended",
        RunState::Other => "unknown",
    }
}

/// Whether it goes on only with the user.
pub fn needs_user(state: &SessionState) -> bool {
    matches!(state, SessionState::Waiting(_) | SessionState::Stalled)
}

pub fn session_mark(state: &SessionState, theme: Theme) -> Mark {
    let (symbol, word, style) = match state {
        SessionState::Working => ("●", "working", theme.active()),
        SessionState::Running { quiet_since: None } => ("●", "running", theme.active()),
        SessionState::Running { .. } => ("○", "quiet", theme.dim()),
        SessionState::Waiting(why) if why.wants == Wants::Turn => {
            ("?", "your turn", theme.warning())
        }
        SessionState::Waiting(_) => ("?", "asks you", theme.warning()),
        SessionState::Finished => ("✓", "finished", theme.good()),
        SessionState::Failed(_) => ("✗", "failed", theme.danger()),
        SessionState::Stalled => ("!", "stalled", theme.warning()),
        SessionState::Ended(_) => ("-", "ended", theme.dim()),
    };
    Mark {
        symbol,
        word,
        style,
    }
}

/// How a work of an agent stands. What needs the user counts before anything else.
pub fn work_mark(work: &WorkView, theme: Theme) -> Mark {
    let held = |hold: &Hold| match hold {
        Hold::Paused => ("–", "paused", theme.dim()),
        Hold::TakenOver => ("–", "with you", theme.warning()),
        Hold::AskPush | Hold::Weakened(_) | Hold::Needs(_) => ("?", "asks you", theme.warning()),
    };
    let (symbol, word, style) = match (work.phase, &work.hold) {
        (Phase::Merged, _) => ("✓", "merged", theme.good()),
        (Phase::Dropped, _) => ("–", "dropped", theme.dim()),
        (_, Some(hold)) => held(hold),
        _ if work.trouble.is_some() => ("!", "stuck", theme.warning()),
        (Phase::Queued, _) => ("○", "waits to begin", theme.dim()),
        (Phase::Clean, _) => ("✓", "ready for the team", theme.good()),
        (Phase::WithTeam, _) => ("○", "with the team", theme.dim()),
        (Phase::Doing(_) | Phase::Checking, _) if work.wait.is_some() => {
            ("○", "waits", theme.dim())
        }
        (Phase::Doing(_), _) => ("●", "working", theme.active()),
        (Phase::Checking, _) => ("○", "waits for GitHub", theme.dim()),
    };
    Mark {
        symbol,
        word,
        style,
    }
}

/// What an agent has cost, as far as somebody knows. `None` if there is nothing to say.
pub fn price(spent: &Spent) -> Option<String> {
    let price = spent.micro_dollars.map(|price| price / 10_000);
    let is_nothing = spent.micro_dollars == Some(0);
    match (price, spent.is_price_complete) {
        (None, true) => None,
        (None | Some(0), false) => Some("price unknown".into()),
        (Some(0), true) if !is_nothing => Some("less than $0.01".into()),
        (Some(cents), true) => Some(dollars(cents)),
        (Some(cents), false) => Some(format!("at least {}", dollars(cents))),
    }
}

fn dollars(cents: u64) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

pub fn verdict_mark(verdict: Verdict, theme: Theme) -> Mark {
    let (symbol, word, style) = match verdict {
        Verdict::Waiting => ("●", "waiting", theme.warning()),
        Verdict::Approved => ("✓", "approved", theme.good()),
        Verdict::ChangesRequested => ("✗", "wants changes", theme.danger()),
        Verdict::Commented => ("○", "commented", theme.dim()),
        Verdict::Dismissed => ("–", "dismissed", theme.dim()),
    };
    Mark {
        symbol,
        word,
        style,
    }
}

pub fn pr_state(pr: &Pr) -> &'static str {
    match (pr.state, pr.draft) {
        (PrState::Merged(_), _) => "merged",
        (PrState::Closed(_), _) => "closed",
        (PrState::Open, true) => "draft",
        (PrState::Open, false) => "open",
    }
}

/// What to say instead of claiming that there is nothing, as long as Jira has
/// never answered.
pub fn before_jira(s: &Snapshot) -> Option<&'static str> {
    if s.synced_at.is_some() {
        return None;
    }
    // Something went wrong, so the wait may be long.
    Some(if s.has_trouble() {
        "No data from Jira yet."
    } else {
        LOADING
    })
}

pub const NO_SPRINTS: &str = "This board has no sprints.";

/// Where `h` and `l` do nothing, but another key goes to the side. The app puts
/// in the key.
pub const TO_THE_LEFT: &str = "Use {pane_left} for the pane to the left.";
/// Before each of several points.
pub const POINT: &str = "- ";
pub const TO_THE_RIGHT: &str = "Use {pane_right} for the pane to the right.";
pub const TO_THE_NEXT_TAB: &str = "Use {next_tab} for the next tab.";

/// The answer to a key that did nothing on the open screen, but has a use
/// elsewhere, later, or in another state. A key without any reaction looks
/// broken. Screens ask only for keys that they have no use for themselves.
pub fn notice(cmd: Cmd, is_filtered: bool) -> Option<String> {
    let text = match cmd {
        Cmd::MoveLeft | Cmd::MoveRight | Cmd::CardLeft | Cmd::CardRight => "Use this in :board.",
        Cmd::RankDown | Cmd::RankUp | Cmd::ToggleSprint | Cmd::ToSprint | Cmd::Select => {
            "Use this in :backlog."
        }
        Cmd::Tab(_) | Cmd::NextTab | Cmd::PreviousTab | Cmd::NextChange | Cmd::PreviousChange => {
            "Use this in the details of an item."
        }
        Cmd::Type | Cmd::Copy | Cmd::SelectLines => "Use this in an open terminal.",
        Cmd::Stop => "Use this on an agent, a run or a pull request.",
        Cmd::Story => "Use this in :agents.",
        Cmd::Rerun => "Use this on a run.",
        Cmd::Approve => "Use this on a pull request or a run that waits for an approval.",
        Cmd::Browser | Cmd::Reload => "Use this in the details of a story.",
        // With a filter, they have no use only if there is no match.
        Cmd::NextMatch | Cmd::PreviousMatch if is_filtered => NOTHING_MATCHES,
        Cmd::NextMatch | Cmd::PreviousMatch => "No filter is on.",
        Cmd::PaneLeft | Cmd::PaneDown | Cmd::PaneUp | Cmd::PaneRight => "There is no pane there.",
        Cmd::Open => "There is nothing to open here.",
        cmd if cmd.is_later() => NOT_YET,
        Cmd::Link | Cmd::Merge | Cmd::SendToTeam => "Use this on a pull request.",
        _ => return None,
    };
    Some(text.into())
}

/// Whether a problem of the engine is a service that is not set up.
pub fn is_about_connection(problem: &str) -> bool {
    let services = ["Jira", GITHUB, AGENTS];
    services.iter().any(|service| misses(problem, service))
}

pub const GITHUB: &str = "GitHub";
pub const AGENTS: &str = "any agent";

/// Whether the problem is that this service is not set up.
pub fn misses(problem: &str, service: &str) -> bool {
    problem.contains(&no_connection(service))
}

/// Why Jira would refuse a change of these stories, if that's for sure.
pub fn denied(s: &Snapshot, right: Right, stories: &[StoryKey]) -> Option<String> {
    if stories.iter().any(|key| off_the_board(key).is_some()) {
        return Some("This story isn't on the board any more. You can only edit it.".into());
    }
    if stories.iter().any(is_unsaved) {
        return Some("This story isn't in Jira yet. Open it to go on.".into());
    }
    let project = stories.iter().find_map(|story| s.denies(right, story))?;
    Some(may_not(right, project))
}

/// What Jira doesn't let the user do in a project.
pub fn may_not(right: Right, project: &str) -> String {
    let what = match right {
        Right::Move => "move stories",
        Right::Rank => "rank stories",
        Right::Plan => "plan stories",
        Right::Sprints => "change sprints",
    };
    format!(
        "Your Jira account may not {what} of {}. Ask a Jira administrator.",
        clean(project)
    )
}

/// What an empty screen says if its service, such as `Jira`, is not set up.
pub fn not_connected(s: &Snapshot, service: &'static str) -> Option<String> {
    let text = no_connection(service);
    let problem = s.problems.iter().find(|problem| problem.contains(&text))?;
    let has_advice = !problem.ends_with(&text);
    Some(if has_advice {
        clean(problem)
    } else {
        format!("{text} Try: cruisectl --demo")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_use_the_largest_unit() {
        let now = Timestamp::from_second(1_000_000).expect("valid timestamp");
        let cases = [
            (-90, "now"),
            (59, "now"),
            (60, "1m"),
            (3599, "59m"),
            (3600, "1h"),
            (86_399, "23h"),
            (86_400, "1d"),
        ];
        for (seconds, text) in cases {
            let since = Timestamp::from_second(1_000_000 - seconds).expect("valid timestamp");
            assert_eq!(age(now, since), text, "{seconds}");
        }
    }

    #[test]
    fn durations_use_two_units_at_most() {
        for (seconds, text) in [(0, "0s"), (59, "59s"), (182, "3m 2s"), (3900, "1h 5m")] {
            assert_eq!(duration(seconds), text);
        }
    }
}

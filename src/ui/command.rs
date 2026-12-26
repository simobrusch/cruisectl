//! Commands: what a key or a `:` command asks the UI to do.

use super::layout::{Arrangement, Direction, Flow};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenId {
    Work,
    Board,
    Backlog,
    Pipelines,
    Agents,
    /// The works of agents that build stories by themselves.
    Queue,
    Log,
}

/// What can be done with panes and with the tabs that hold them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneCmd {
    /// The new pane lies in this direction beside the old one.
    Split(Flow),
    Move(Direction),
    Swap,
    Grow(Flow),
    Shrink(Flow),
    Equal,
    Arrange(Arrangement),
    /// Lets the pane cover the others, and shows them again.
    Zoom,
    Close,
    NewTab,
    ToNewTab,
    NextTab,
    PreviousTab,
    /// Chooses the session for typing into several at once.
    Choose,
    TypeTogether,
}

/// What a typed command does with a sprint of the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SprintCmd {
    Create,
    Start,
    Close,
}

/// What a typed command does about whether a story can be started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadyCmd {
    Check,
    /// Puts the open questions into a comment.
    Ask,
    /// The user's own word that it can.
    Yes,
    /// Takes that back.
    No,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    MoveLeft,
    MoveDown,
    MoveUp,
    MoveRight,
    Top,
    Bottom,
    HalfDown,
    HalfUp,
    Open,
    Back,
    CommandPrompt,
    Filter,
    NextMatch,
    PreviousMatch,
    /// Detail tab, from 1 to 6.
    Tab(u8),
    NextTab,
    PreviousTab,
    Select,
    SelectLines,
    CardLeft,
    CardRight,
    RankDown,
    RankUp,
    PaneLeft,
    PaneDown,
    PaneUp,
    PaneRight,
    Pane(PaneCmd),
    NextChange,
    PreviousChange,
    Help,
    ToggleSprint,
    /// Lists the sprints and the backlog to move the story to one of them.
    ToSprint,
    StartAgent,
    Approve,
    Stop,
    /// Write a comment on a story.
    Comment,
    /// Answer the comment under the cursor.
    Answer,
    /// Edit the user's own comment under the cursor.
    EditComment,
    LogTime,
    /// The comments and the time that Jira doesn't have yet.
    Unsent,
    Edit,
    Status,
    Rerun,
    Reload,
    TakeOver,
    SendToTeam,
    Browser,
    Undo,
    NewStory,
    /// Let an AI write a story. The note comes with [`ai`].
    AskAi,
    Redraw,
    Show(ScreenId),
    Sync,
    Quit,
    Shutdown,
    /// Opens a shell of the user.
    Shell,
    /// From now on, keys go to the program in the open terminal.
    Type,
    /// And from now on, they are for us again. It has no key here: while typing,
    /// the terminal itself looks out for the way out.
    LeaveTyping,
    Copy,
    /// Opens the story of an agent.
    Story,
    /// Lists what can be done with the sprints.
    Sprints,
    Sprint(SprintCmd),
    Ready(ReadyCmd),
    /// Says which story a pull request belongs to.
    Link,
    Merge,
    /// Opens a pull request on GitHub.
    OpenPr,
    /// Starts a workflow.
    StartRun,
    /// A known command that comes later.
    NotReady(&'static str),
}

impl Cmd {
    /// Whether its key does nothing yet on any screen.
    pub fn is_later(self) -> bool {
        matches!(self, Cmd::Status | Cmd::TakeOver)
    }

    /// Whether it changes nothing but what the user sees. Everything else must
    /// not be run for data that the user hasn't seen, so new commands are not in
    /// this list by themselves.
    pub fn only_looks(self) -> bool {
        if let Cmd::Pane(cmd) = self {
            return !matches!(cmd, PaneCmd::Choose | PaneCmd::TypeTogether);
        }
        matches!(
            self,
            Cmd::MoveLeft
                | Cmd::MoveDown
                | Cmd::MoveUp
                | Cmd::MoveRight
                | Cmd::Top
                | Cmd::Bottom
                | Cmd::HalfDown
                | Cmd::HalfUp
                | Cmd::Open
                | Cmd::Back
                | Cmd::CommandPrompt
                | Cmd::Filter
                | Cmd::NextMatch
                | Cmd::PreviousMatch
                | Cmd::Tab(_)
                | Cmd::NextTab
                | Cmd::PreviousTab
                | Cmd::Select
                | Cmd::SelectLines
                | Cmd::Type
                | Cmd::LeaveTyping
                | Cmd::Copy
                | Cmd::Story
                | Cmd::PaneLeft
                | Cmd::PaneDown
                | Cmd::PaneUp
                | Cmd::PaneRight
                | Cmd::NextChange
                | Cmd::PreviousChange
                | Cmd::Help
                | Cmd::Reload
                | Cmd::Browser
                | Cmd::NewStory
                | Cmd::Edit
                | Cmd::Unsent
                | Cmd::Redraw
                | Cmd::Show(_)
                | Cmd::Sprints
                | Cmd::Sprint(_)
                | Cmd::Sync
                | Cmd::Quit
        )
    }

    /// What to tell the user instead of running a command that comes later.
    pub fn notice(self) -> Option<String> {
        match self {
            Cmd::NotReady(name) => Some(not_yet(name)),
            _ => None,
        }
    }
}

fn not_yet(name: &str) -> String {
    format!("\":{name}\" isn't available yet.")
}

/// Every command, sorted by name for completion.
const COMMANDS: &[(&str, Cmd)] = &[
    ("agents", Cmd::Show(ScreenId::Agents)),
    ("ai", Cmd::AskAi),
    ("backlog", Cmd::Show(ScreenId::Backlog)),
    ("board", Cmd::Show(ScreenId::Board)),
    ("demo", Cmd::NotReady("demo")),
    ("help", Cmd::Help),
    ("link", Cmd::Link),
    ("log", Cmd::Show(ScreenId::Log)),
    ("log-time", Cmd::LogTime),
    ("merge", Cmd::Merge),
    ("new", Cmd::NewStory),
    ("pipelines", Cmd::Show(ScreenId::Pipelines)),
    ("pr", Cmd::OpenPr),
    ("q", Cmd::Quit),
    ("queue", Cmd::Show(ScreenId::Queue)),
    ("quit", Cmd::Quit),
    ("ready", Cmd::Ready(ReadyCmd::Check)),
    ("ready ask", Cmd::Ready(ReadyCmd::Ask)),
    ("ready no", Cmd::Ready(ReadyCmd::No)),
    ("ready yes", Cmd::Ready(ReadyCmd::Yes)),
    ("report", Cmd::NotReady("report")),
    ("run", Cmd::StartRun),
    ("shell", Cmd::Shell),
    ("shutdown", Cmd::Shutdown),
    ("sprint", Cmd::Sprints),
    ("sprint close", Cmd::Sprint(SprintCmd::Close)),
    ("sprint create", Cmd::Sprint(SprintCmd::Create)),
    ("sprint start", Cmd::Sprint(SprintCmd::Start)),
    ("sync", Cmd::Sync),
    ("unsent", Cmd::Unsent),
    ("work", Cmd::Show(ScreenId::Work)),
];

/// How other programs are left. They work but are not offered.
const OTHER_WAYS_TO_QUIT: [&str; 5] = ["q!", "qa", "wq", "x", "exit"];

/// The command name in what was typed, without the colon and extra spaces.
fn name_in(input: &str) -> String {
    let input = input.trim();
    let input = input.strip_prefix(':').unwrap_or(input);
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `:ai` with what a story should be about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiCommand {
    /// As typed. Empty without one.
    pub note: String,
    /// `:ai!` does the other one of "create" and "draft".
    pub is_other_way: bool,
}

/// Reads `:ai`. `None` if this is another command.
pub fn ai(input: &str) -> Option<AiCommand> {
    let input = input.trim();
    let input = input.strip_prefix(':').unwrap_or(input).trim_start();
    let rest = input.strip_prefix("ai")?;
    let (rest, is_other_way) = match rest.strip_prefix('!') {
        Some(rest) => (rest, true),
        None => (rest, false),
    };
    let is_it = rest.is_empty() || rest.starts_with(char::is_whitespace);
    is_it.then(|| AiCommand {
        note: rest.trim().into(),
        is_other_way,
    })
}

/// Reads a typed command. The error is the message to show.
pub fn parse(input: &str) -> Result<Cmd, String> {
    let name = name_in(input);
    if OTHER_WAYS_TO_QUIT.contains(&name.as_str()) {
        return Ok(Cmd::Quit);
    }
    COMMANDS
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, cmd)| *cmd)
        .ok_or_else(|| format!("Unknown command \"{name}\". Press ? for help."))
}

/// The usable commands that start with what was typed, sorted by name. Those of
/// two words come after the first one is there.
pub fn complete(input: &str) -> Vec<&'static str> {
    let start = name_in(input);
    COMMANDS
        .iter()
        .filter(|(name, cmd)| name.starts_with(&start) && cmd.notice().is_none())
        .filter(|(name, _)| {
            let first = name.split(' ').next().unwrap_or(name);
            !name.contains(' ') || start.starts_with(first)
        })
        .map(|(name, _)| *name)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_parses() {
        for (typed, cmd) in [
            (":work", Cmd::Show(ScreenId::Work)),
            (":board", Cmd::Show(ScreenId::Board)),
            (":backlog", Cmd::Show(ScreenId::Backlog)),
            (":pipelines", Cmd::Show(ScreenId::Pipelines)),
            (":agents", Cmd::Show(ScreenId::Agents)),
            (":queue", Cmd::Show(ScreenId::Queue)),
            (":log", Cmd::Show(ScreenId::Log)),
            (":link", Cmd::Link),
            (":run", Cmd::StartRun),
            (":help", Cmd::Help),
            (":sync", Cmd::Sync),
            (":new", Cmd::NewStory),
            (":log-time", Cmd::LogTime),
            (":unsent", Cmd::Unsent),
            (":sprint", Cmd::Sprints),
            (":sprint create", Cmd::Sprint(SprintCmd::Create)),
            (":sprint start", Cmd::Sprint(SprintCmd::Start)),
            (":sprint close", Cmd::Sprint(SprintCmd::Close)),
            (":ai", Cmd::AskAi),
            (":ready", Cmd::Ready(ReadyCmd::Check)),
            (":ready ask", Cmd::Ready(ReadyCmd::Ask)),
            (":ready no", Cmd::Ready(ReadyCmd::No)),
            (":ready yes", Cmd::Ready(ReadyCmd::Yes)),
            (":q", Cmd::Quit),
            (":quit", Cmd::Quit),
            (":shell", Cmd::Shell),
            (":shutdown", Cmd::Shutdown),
        ] {
            assert_eq!(parse(typed), Ok(cmd), "{typed}");
        }
    }

    #[test]
    fn the_colon_and_extra_spaces_do_not_matter() {
        assert_eq!(parse("board"), Ok(Cmd::Show(ScreenId::Board)));
        assert_eq!(parse("  :board  "), Ok(Cmd::Show(ScreenId::Board)));
        assert_eq!(
            parse(": sprint   start "),
            Ok(Cmd::Sprint(SprintCmd::Start))
        );
    }

    #[test]
    fn a_note_belongs_to_ai() {
        let command = |note: &str, is_other_way| {
            Some(AiCommand {
                note: note.into(),
                is_other_way,
            })
        };
        assert_eq!(ai(":ai pay  by card "), command("pay  by card", false));
        assert_eq!(ai("ai! pay"), command("pay", true));
        assert_eq!(ai(" : ai"), command("", false));
        assert_eq!(ai(":ai!"), command("", true));
        for other in [":aid", ":a", ":air pay", ":new ai", ":"] {
            assert_eq!(ai(other), None, "{other}");
        }
    }

    #[test]
    fn an_unknown_command_is_named() {
        assert_eq!(
            parse(":foo"),
            Err(r#"Unknown command "foo". Press ? for help."#.to_string())
        );
        assert!(parse(":board now").is_err());
        assert!(parse(":Board").is_err());
    }

    #[test]
    fn later_commands_say_they_are_not_available() {
        for name in ["report", "demo"] {
            let cmd = Cmd::NotReady(name);
            assert_eq!(parse(&format!(":{name}")), Ok(cmd));
            let notice = format!("\":{name}\" isn't available yet.");
            assert_eq!(cmd.notice(), Some(notice));
        }
        assert_eq!(Cmd::Quit.notice(), None);
    }

    #[test]
    fn completion_offers_matching_commands_by_name() {
        assert_eq!(complete(":bo"), ["board"]);
        assert_eq!(complete(":b"), ["backlog", "board"]);
        assert_eq!(complete("  :  b "), ["backlog", "board"]);
        assert_eq!(complete(":s"), ["shell", "shutdown", "sprint", "sync"]);
        assert_eq!(
            complete(":sprint"),
            ["sprint", "sprint close", "sprint create", "sprint start"]
        );
        assert_eq!(complete(": sprint  c"), ["sprint close", "sprint create"]);
        assert!(complete(":foo").is_empty());
    }

    #[test]
    fn completion_of_nothing_lists_every_usable_command() {
        assert_eq!(
            complete(":"),
            [
                "agents",
                "ai",
                "backlog",
                "board",
                "help",
                "link",
                "log",
                "log-time",
                "merge",
                "new",
                "pipelines",
                "pr",
                "q",
                "queue",
                "quit",
                "ready",
                "run",
                "shell",
                "shutdown",
                "sprint",
                "sync",
                "unsent",
                "work"
            ]
        );
    }
}

//! Every key action with its setting name, help text and default keys.

use super::Cmd;

#[derive(Debug)]
pub struct Action {
    pub cmd: Cmd,
    /// Name in the settings file.
    pub name: &'static str,
    pub description: &'static str,
    /// Heading on the help screen.
    pub group: &'static str,
    pub(super) defaults: &'static [&'static str],
}

const fn action(
    cmd: Cmd,
    name: &'static str,
    description: &'static str,
    group: &'static str,
    defaults: &'static [&'static str],
) -> Action {
    Action {
        cmd,
        name,
        description,
        group,
        defaults,
    }
}

#[rustfmt::skip]
pub(super) const ACTIONS: &[Action] = &[
    action(Cmd::MoveLeft, "move_left", "Move left", "Move", &["h", "left"]),
    action(Cmd::MoveDown, "move_down", "Move down", "Move", &["j", "down"]),
    action(Cmd::MoveUp, "move_up", "Move up", "Move", &["k", "up"]),
    action(Cmd::MoveRight, "move_right", "Move right", "Move", &["l", "right"]),
    action(Cmd::Top, "top", "Go to the top", "Move", &["g g", "home"]),
    action(Cmd::Bottom, "bottom", "Go to the bottom", "Move", &["G", "end"]),
    action(Cmd::HalfDown, "half_down", "Half a page down", "Move", &["ctrl+d", "pgdn"]),
    action(Cmd::HalfUp, "half_up", "Half a page up", "Move", &["ctrl+u", "pgup"]),
    action(Cmd::Open, "open", "Open", "General", &["enter"]),
    action(Cmd::Back, "back", "Back", "General", &["esc"]),
    action(Cmd::CommandPrompt, "command", "Type a command", "General", &[":"]),
    action(Cmd::Filter, "filter", "Filter or search", "Search", &["/"]),
    action(Cmd::NextMatch, "next_match", "Next match", "Search", &["n"]),
    action(Cmd::PreviousMatch, "previous_match", "Previous match", "Search", &["N"]),
    action(Cmd::Tab(1), "tab_1", "Detail tab 1", "Tabs and panes", &["1"]),
    action(Cmd::Tab(2), "tab_2", "Detail tab 2", "Tabs and panes", &["2"]),
    action(Cmd::Tab(3), "tab_3", "Detail tab 3", "Tabs and panes", &["3"]),
    action(Cmd::Tab(4), "tab_4", "Detail tab 4", "Tabs and panes", &["4"]),
    action(Cmd::Tab(5), "tab_5", "Detail tab 5", "Tabs and panes", &["5"]),
    action(Cmd::Tab(6), "tab_6", "Detail tab 6", "Tabs and panes", &["6"]),
    action(Cmd::NextTab, "next_tab", "Next tab", "Tabs and panes", &["tab"]),
    action(Cmd::PreviousTab, "previous_tab", "Previous tab", "Tabs and panes", &["shift+tab"]),
    action(Cmd::Select, "select", "Select several items", "Select", &["v"]),
    action(Cmd::SelectLines, "select_lines", "Select lines", "Select", &["V"]),
    action(Cmd::CardLeft, "card_left", "Card left", "Cards", &["H"]),
    action(Cmd::CardRight, "card_right", "Card right", "Cards", &["L"]),
    action(Cmd::RankDown, "rank_down", "Rank down", "Cards", &["J"]),
    action(Cmd::RankUp, "rank_up", "Rank up", "Cards", &["K"]),
    action(Cmd::PaneLeft, "pane_left", "Left pane", "Tabs and panes", &["ctrl+w h"]),
    action(Cmd::PaneDown, "pane_down", "Pane below", "Tabs and panes", &["ctrl+w j"]),
    action(Cmd::PaneUp, "pane_up", "Pane above", "Tabs and panes", &["ctrl+w k"]),
    action(Cmd::PaneRight, "pane_right", "Right pane", "Tabs and panes", &["ctrl+w l"]),
    action(Cmd::NextChange, "next_change", "Next change", "Search", &["] c"]),
    action(Cmd::PreviousChange, "previous_change", "Previous change", "Search", &["[ c"]),
    action(Cmd::Help, "help", "All keys", "General", &["?"]),
    action(Cmd::Redraw, "redraw", "Draw the screen anew", "General", &["ctrl+l"]),
    action(Cmd::ToggleSprint, "toggle_sprint", "Toggle sprint", "Cards", &["b"]),
    action(Cmd::StartAgent, "start_agent", "Start an agent", "Actions", &["s"]),
    action(Cmd::Approve, "approve", "Approve or accept", "Actions", &["a"]),
    action(Cmd::Stop, "stop", "Stop or reject", "Actions", &["x"]),
    action(Cmd::Comment, "comment", "Comment", "Actions", &["c"]),
    action(Cmd::Edit, "edit", "Edit", "Actions", &["e"]),
    action(Cmd::Status, "status", "Change status", "Actions", &["m"]),
    action(Cmd::Rerun, "rerun", "Run again", "Actions", &["r"]),
    action(Cmd::TakeOver, "take_over", "Take over", "Actions", &["t"]),
    action(Cmd::SendToTeam, "send_to_team", "Send to the team", "Actions", &["p"]),
    action(Cmd::Browser, "browser", "Open in the browser", "Actions", &["o"]),
    action(Cmd::Reload, "reload", "Read the story again", "Actions", &["R"]),
    action(Cmd::NewStory, "new_story", "New story", "Actions", &["w"]),
    action(Cmd::Shell, "shell", "Open a shell", "Actions", &["S"]),
    action(Cmd::Undo, "undo", "Undo", "Actions", &["u"]),
    action(Cmd::Type, "type", "Type in the terminal", "Terminals", &["i"]),
    action(Cmd::Copy, "copy", "Copy", "Terminals", &["y"]),
    action(Cmd::Story, "story", "Open its story", "Terminals", &["g s"]),
];

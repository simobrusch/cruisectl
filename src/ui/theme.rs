//! Styles from the terminal's own 16 colors, so that they fit light and dark
//! themes. A color never says anything that the text does not say too.

use ratatui::style::{Color, Modifier, Style};

use crate::terminal::{self, Marks, Rgb, Underline};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    colors: bool,
}

impl Default for Theme {
    fn default() -> Self {
        Self::new(true)
    }
}

impl Theme {
    /// Without `colors` only bold, dim and reversed text is left.
    pub fn new(colors: bool) -> Self {
        Self { colors }
    }

    /// Headings and names.
    pub fn title(self) -> Style {
        Style::new().bold()
    }

    /// A key to press.
    pub fn key(self) -> Style {
        self.color(Color::Cyan).bold()
    }

    /// Lines, hints and whatever matters less.
    pub fn dim(self) -> Style {
        Style::new().dim()
    }

    /// The open tab or the row under the cursor.
    pub fn selected(self) -> Style {
        Style::new().bold().reversed()
    }

    pub fn good(self) -> Style {
        self.color(Color::Green)
    }

    /// Work in progress. Bold, because blue is too dark on many dark themes.
    pub fn active(self) -> Style {
        Style::new().bold()
    }

    /// What needs you. Not yellow, which is too bright on light themes.
    pub fn warning(self) -> Style {
        self.color(Color::Magenta)
    }

    pub fn danger(self) -> Style {
        self.color(Color::Red).bold()
    }

    /// The sign that keys go to a program and not to us.
    pub fn typing(self) -> Style {
        self.color(Color::Green).bold().reversed()
    }

    /// The cursor of the user in the text of a program, which can have any color.
    pub fn pointer(self) -> Style {
        let style = Style::new().remove_modifier(Modifier::REVERSED);
        if self.colors {
            style.fg(Color::Black).bg(Color::Yellow)
        } else {
            style.bold().underlined()
        }
    }

    /// Text that a search has found.
    pub fn found(self) -> Style {
        self.color(Color::Magenta).bold().underlined()
    }

    /// How a program wants its text to look.
    pub fn of_program(self, look: terminal::Style) -> Style {
        let marks = [
            (Marks::BOLD, Modifier::BOLD),
            (Marks::DIM, Modifier::DIM),
            (Marks::ITALIC, Modifier::ITALIC),
            (Marks::REVERSE, Modifier::REVERSED),
            (Marks::HIDDEN, Modifier::HIDDEN),
            (Marks::STRUCK, Modifier::CROSSED_OUT),
        ];
        let marks = marks.into_iter().filter(|(mark, _)| look.marks.has(*mark));
        let marks = marks.map(|(_, modifier)| modifier).collect::<Modifier>();
        let is_underlined = look.underline != Underline::None;
        let underline = if is_underlined {
            Modifier::UNDERLINED
        } else {
            Modifier::empty()
        };
        let style = Style::new().add_modifier(marks | underline);
        if !self.colors {
            return style;
        }
        let color = |color| match color {
            terminal::Color::Default => Color::Reset,
            terminal::Color::Indexed(index) => Color::Indexed(index),
            terminal::Color::Rgb(Rgb(r, g, b)) => Color::Rgb(r, g, b),
        };
        style.fg(color(look.foreground)).bg(color(look.background))
    }

    fn color(self, color: Color) -> Style {
        if self.colors {
            Style::new().fg(color)
        } else {
            Style::new()
        }
    }
}

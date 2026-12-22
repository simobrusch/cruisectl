//! Styles from the terminal's own 16 colours, so that they fit light and dark
//! themes. A colour never says anything that the text does not say too.

use ratatui::style::{Color, Style};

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

    fn color(self, color: Color) -> Style {
        if self.colors {
            Style::new().fg(color)
        } else {
            Style::new()
        }
    }
}

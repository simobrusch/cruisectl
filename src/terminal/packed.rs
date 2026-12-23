//! The short form of rows for the way to the UI: lists of numbers instead of
//! names. A program can give each cell a look of its own, and then the names
//! would be most of the message.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::answers::Rgb;
use super::rows::{Color, Marks, Run, Style, Underline};

/// 0 is the default, then come the 256 numbers, and these are the others.
const FIRST_RGB: u32 = 1 << 24;
const UNDERLINES: [Underline; 6] = [
    Underline::None,
    Underline::Single,
    Underline::Double,
    Underline::Curly,
    Underline::Dotted,
    Underline::Dashed,
];

type Looks = (u32, u32, u32, u8, u8);

impl From<Color> for u32 {
    fn from(color: Color) -> Self {
        match color {
            Color::Default => 0,
            Color::Indexed(index) => 1 + Self::from(index),
            Color::Rgb(Rgb(red, green, blue)) => {
                FIRST_RGB | Self::from_be_bytes([0, red, green, blue])
            }
        }
    }
}

fn color(number: u32) -> Color {
    let [_, red, green, blue] = number.to_be_bytes();
    match number.checked_sub(1).map(u8::try_from) {
        None => Color::Default,
        Some(Ok(index)) => Color::Indexed(index),
        Some(Err(_)) => Color::Rgb(Rgb(red, green, blue)),
    }
}

fn looks(style: Style) -> Looks {
    let underline = UNDERLINES.iter().position(|one| *one == style.underline);
    (
        style.foreground.into(),
        style.background.into(),
        style.underline_color.into(),
        underline
            .and_then(|index| index.try_into().ok())
            .unwrap_or(0),
        style.marks.0,
    )
}

fn style((foreground, background, underline_color, underline, marks): Looks) -> Style {
    let underline = UNDERLINES.get(usize::from(underline)).copied();
    Style {
        foreground: color(foreground),
        background: color(background),
        underline: underline.unwrap_or_default(),
        underline_color: color(underline_color),
        marks: Marks(marks),
    }
}

impl Serialize for Run {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let has_style = self.style != Style::default();
        let looks = has_style.then(|| looks(self.style));
        (&self.text, self.width, looks, self.link).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Run {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (text, width, looks, link) =
            <(String, u16, Option<Looks>, Option<u32>)>::deserialize(deserializer)?;
        Ok(Self {
            text,
            width,
            style: looks.map(style).unwrap_or_default(),
            link,
        })
    }
}

#[cfg(test)]
mod tests;

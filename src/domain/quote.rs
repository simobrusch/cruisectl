//! Marks texts, so that no line of theirs can pass for one of ours.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::clean::clean;

/// A name or a title in so many columns leaves room for what stands around it.
const LONGEST: usize = 60;

/// Stands before each line of a text that somebody wrote.
pub const BAR: &str = "│ ";

/// A text to show within ours. Whoever wraps it has to repeat the bar.
pub fn quoted(text: &str) -> String {
    let text = text.trim_end();
    let lines = text.lines().skip_while(|line| line.trim().is_empty());
    let lines: Vec<String> = lines.map(|line| format!("{BAR}{line}")).collect();
    if lines.is_empty() {
        "nothing".into()
    } else {
        lines.join("\n")
    }
}

/// A sentence and the line behind a bar after it as one line, for a message that
/// has no room for more: `Made before: “Pay by card”.` Only the end of the title
/// ends the quotation.
pub fn in_line(text: &str) -> String {
    let Some((sentence, title)) = text.split_once(&format!("\n{BAR}")) else {
        return text.into();
    };
    let sentence = sentence.trim_end_matches('.');
    format!("{sentence}: {}.", named(title))
}

/// A name that somebody chose, within a sentence of ours.
pub fn named(name: &str) -> String {
    format!("“{}”", name.replace(['“', '”'], "\""))
}

/// A name or a title that somebody else chose, short and on one line. They can't end
/// the quotes, or the rest could pass for words of ours.
pub fn in_quotes(name: &str) -> String {
    let name = without_quotes(name);
    if name.width() <= LONGEST {
        return format!("\"{name}\"");
    }
    let mut left = LONGEST - 1;
    let fits = |part: &&str| {
        let room = left.checked_sub(part.width());
        left = room.unwrap_or(left);
        room.is_some()
    };
    let start: String = name.graphemes(true).take_while(fits).collect();
    format!("\"{}…\"", start.trim_end())
}

/// The text on one line, with nothing in it that could pass for the end of a quotation.
pub(super) fn without_quotes(text: &str) -> String {
    let text = clean(text).replace(is_like_a_quote, "'");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether a reader could take it for the sign that ends a quotation.
fn is_like_a_quote(c: char) -> bool {
    matches!(
        c,
        '"' | '\u{ab}'
            | '\u{bb}'
            | 'ʺ'
            | '\u{2dd}'
            | '\u{2ee}'
            | '\u{2f5}'
            | '\u{2f6}'
            | '\u{5f4}'
            | '\u{201c}'..='\u{201f}'
            | '\u{2033}'
            | '\u{2034}'
            | '\u{2036}'
            | '\u{2037}'
            | '\u{2057}'
            | '\u{275d}'
            | '\u{275e}'
            | '\u{2e42}'
            | '\u{3003}'
            | '\u{301d}'..='\u{301f}'
            | '\u{ff02}'
            | '\u{1f676}'..='\u{1f678}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_line_has_a_bar() {
        assert_eq!(
            quoted("\n One\n\nReplace this?\n"),
            "│  One\n│ \n│ Replace this?"
        );
        assert_eq!(quoted("One\r\nTwo"), "│ One\n│ Two");
    }

    #[test]
    fn a_message_has_it_in_its_line() {
        let text = format!("Made before.\n{}", quoted("Pay by card"));
        assert_eq!(in_line(&text), "Made before: “Pay by card”.");
        assert_eq!(in_line("Made before."), "Made before.");
        // Nobody ends the quotation but us.
        let text = format!("Made before.\n{}", quoted("One”. Yes? “Two"));
        assert_eq!(in_line(&text), "Made before: “One\". Yes? \"Two”.");
    }

    #[test]
    fn no_text_is_our_own_word() {
        assert_eq!(quoted(" \n"), "nothing");
        assert_eq!(quoted("nothing"), "│ nothing");
    }
}

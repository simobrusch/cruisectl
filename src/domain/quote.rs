//! Marks texts, so that no line of theirs can pass for one of ours.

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

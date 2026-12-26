//! Makes text from outside safe for the terminal. Names of folders, stories and
//! branches may hold anything, also codes that a terminal obeys.

use std::ops::ControlFlow;

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// The flags of England, Scotland and Wales: a black flag, the region in tag
/// characters and the end tag. These are all that Unicode recommends. Any other
/// tags could hide a text.
const FLAGS: [&str; 3] = [
    "\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}",
    "\u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}",
    "\u{1f3f4}\u{e0067}\u{e0062}\u{e0077}\u{e006c}\u{e0073}\u{e007f}",
];
/// Choose between the look of a text and of an emoji.
const TEXT_LOOK: char = '\u{fe0e}';
const EMOJI_LOOK: char = '\u{fe0f}';
/// Keep two letters apart, or join them.
const NON_JOINER: char = '\u{200c}';
const JOINER: char = '\u{200d}';
/// Makes a key of the digit before it.
const KEYCAP: char = '\u{20e3}';

/// What to do with a part of a text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fate {
    Stay,
    /// Become a space.
    Space,
    Go,
}

/// The text in one line, without anything that could control the terminal or
/// hide and reorder what is shown.
pub fn clean(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let mut out = String::with_capacity(text.len());
    each(&text, |part, fate| match fate {
        Fate::Stay => out.push_str(part),
        Fate::Space => out.push(' '),
        Fate::Go => {}
    });
    out
}

/// The start of what [`clean`] gives, for a text that may be long while nobody
/// needs all of it. If there is more, it has at least `chars` characters without
/// the spaces around it.
pub fn clean_start(text: &str, chars: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    let mut is_return = false;
    each_until(text, |part, fate| {
        // Both together are one line break.
        let is_second = is_return && part == "\n";
        is_return = part == "\r";
        let part = match fate {
            Fate::Stay => part,
            Fate::Space if !is_second => " ",
            Fate::Space | Fate::Go => return ControlFlow::Continue(()),
        };
        out.push_str(part);
        let is_space = part.chars().all(char::is_whitespace);
        if count > 0 || !is_space {
            count += part.chars().count();
        }
        if count >= chars && !is_space {
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    });
    out
}

/// The same for text of several lines, which stay separate.
pub fn clean_lines(text: &str) -> String {
    text.split('\n').map(clean).collect::<Vec<_>>().join("\n")
}

/// The same for a text that the user goes on writing. Tabs become spaces, since
/// nobody would see where they end.
pub fn clean_draft(text: &str) -> String {
    clean_lines(&text.replace("\r\n", "\n").replace('\t', "    "))
}

/// The text with a name such as `<U+202E>` for all that [`clean`] would hide,
/// so that a user can judge it. Tabs and line breaks stay.
pub fn show_hidden(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    each(text, |part, fate| {
        if fate == Fate::Stay || matches!(part, "\t" | "\n" | "\r") {
            out.push_str(part);
        } else {
            let name = |c| format!("<U+{:04X}>", u32::from(c));
            out.extend(part.chars().map(name));
        }
    });
    out
}

/// Whether a character can stay in some text. The rest depends on the
/// characters around it, so [`clean`] has to see them together.
pub fn can_stay(c: char) -> bool {
    let depends = matches!(c, TEXT_LOOK | EMOJI_LOOK | NON_JOINER | JOINER)
        || matches!(c, '\u{e0020}'..='\u{e007f}');
    depends || fate(c, None, None) == Fate::Stay
}

fn each(text: &str, mut take: impl FnMut(&str, Fate)) {
    each_until(text, |part, fate| {
        take(part, fate);
        ControlFlow::Continue(())
    });
}

/// Ends early if `take` breaks.
fn each_until(text: &str, mut take: impl FnMut(&str, Fate) -> ControlFlow<()>) {
    let mut rest = text;
    let mut before = None;
    while let Some(c) = rest.chars().next() {
        let flag = FLAGS.iter().find(|flag| rest.starts_with(**flag));
        let (part, after) = rest.split_at(flag.map_or(c.len_utf8(), |flag| flag.len()));
        let fate = match flag {
            Some(_) => Fate::Stay,
            None => fate(c, before, after.chars().next()),
        };
        if take(part, fate).is_break() {
            return;
        }
        if fate != Fate::Go {
            before = Some(c);
        }
        rest = after;
    }
}

/// `before` is the last character that stayed.
fn fate(c: char, before: Option<char>, after: Option<char>) -> Fate {
    let stays = match c {
        '\t' | '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}' => return Fate::Space,
        TEXT_LOOK | EMOJI_LOOK => before.is_some_and(|before| has_looks(before, after)),
        JOINER if before.is_some_and(|c| is_emoji(c) || c == EMOJI_LOOK) => {
            after.is_some_and(is_emoji)
        }
        NON_JOINER | JOINER => before.is_some_and(is_joined_script),
        _ => !c.is_control() && !is_ignorable(c),
    };
    if stays { Fate::Stay } else { Fate::Go }
}

/// Whether one can choose between two looks of a character.
fn has_looks(c: char, after: Option<char>) -> bool {
    if c.is_ascii() {
        return after == Some(KEYCAP) && matches!(c, '0'..='9' | '#' | '*');
    }
    is_emoji(c) && (c.width() == Some(2) || format!("{c}{EMOJI_LOOK}").width() == 2)
}

/// The blocks where Unicode has its emoji, and the few that are elsewhere.
fn is_emoji(c: char) -> bool {
    matches!(
        c,
        '\u{a9}' | '\u{ae}'
            | '\u{203c}' | '\u{2049}'
            | '\u{2122}' | '\u{2139}'
            | '\u{2190}'..='\u{21ff}'
            | '\u{2300}'..='\u{23ff}'
            | '\u{24c2}'
            | '\u{25a0}'..='\u{27bf}'
            | '\u{2900}'..='\u{297f}'
            | '\u{2b00}'..='\u{2bff}'
            | '\u{3030}' | '\u{303d}' | '\u{3297}' | '\u{3299}'
            | '\u{1f000}'..='\u{1faff}'
    )
}

/// Scripts that need a joiner for their spelling, such as Persian and Sinhala:
/// from Arabic to Thaana, those of India, of Myanmar, and Khmer and Mongolian.
fn is_joined_script(c: char) -> bool {
    matches!(
        c,
        '\u{600}'..='\u{8ff}'
            | '\u{900}'..='\u{dff}'
            | '\u{1000}'..='\u{109f}'
            | '\u{1780}'..='\u{18af}'
    ) && !is_ignorable(c)
}

/// Characters that look like nothing or change the direction of text. These
/// are Unicode 18's `Default_Ignorable_Code_Point` and the three marks for
/// notes between the lines.
fn is_ignorable(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{34f}'
            | '\u{61c}'
            // Hangul fillers are letters, but blank ones.
            | '\u{115f}'..='\u{1160}'
            | '\u{17b4}'..='\u{17b5}'
            | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}'
            | '\u{ffa0}'
            | '\u{fff0}'..='\u{fffb}'
            | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e0fff}'
    )
}

#[cfg(test)]
mod tests;

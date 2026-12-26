//! Formatted text, such as the description of a story, as the UI draws it.

use std::collections::BTreeSet;

use super::cloud_site;
use crate::clean::clean_start;
use serde::{Deserialize, Serialize};

/// The last [`Block::Label`] of a text that was too long to read as a whole.
pub const CUT_NOTE: &str = "Too long to show here: the rest is left out.";

/// What stands for something that can't be drawn.
pub const IMAGE: &str = "[image]";
pub const FILE: &str = "[file]";
pub const LINK: &str = "[link]";
/// In characters. Nobody reads a longer address.
const LONGEST_ADDRESS: usize = 200;

/// The address in one line and not too long, to show it. It can't be opened.
pub fn short_address(address: &str) -> String {
    let address = clean_start(address, LONGEST_ADDRESS + 1);
    let address = address.trim();
    if address.chars().count() <= LONGEST_ADDRESS {
        return address.into();
    }
    let start = address.chars().take(LONGEST_ADDRESS - 1);
    start.chain(['…']).collect()
}

/// The address of a link as it stands behind its text, unless the text says the
/// same or it leads into Jira.
pub fn address_beside(text: &str, link: &str) -> Option<String> {
    let (text, address) = (text.trim(), short_address(link));
    (text != address && text != link && !is_in_jira(link)).then_some(address)
}

/// Whether the host is a site in Jira Cloud. With a name or a port around it, it
/// is none.
fn is_in_jira(link: &str) -> bool {
    let Some((scheme, rest)) = link.split_once("://") else {
        return false;
    };
    let is_web = ["http", "https"]
        .iter()
        .any(|web| scheme.eq_ignore_ascii_case(web));
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    is_web && cloud_site(host).is_some()
}

/// Whether the end of the text is missing.
pub fn is_cut(blocks: &[Block]) -> bool {
    matches!(blocks.last(), Some(Block::Label(text)) if text == CUT_NOTE)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Block {
    Paragraph(Vec<Span>),
    /// The level, from 1 to 6, and the text.
    Heading(u8, Vec<Span>),
    /// One entry of a list. `marker` is empty for a further paragraph of the
    /// entry before.
    Item {
        depth: u8,
        marker: String,
        spans: Vec<Span>,
    },
    Code {
        language: Option<String>,
        text: String,
    },
    Quote(Vec<Block>),
    /// Rows of cells.
    Table(Vec<Vec<Vec<Span>>>),
    /// A part that Jira folds away under its title.
    Expand {
        title: String,
        blocks: Vec<Block>,
    },
    Panel {
        kind: String,
        blocks: Vec<Block>,
    },
    Rule,
    /// Something we can't draw, by the text inside it.
    Unknown(String),
    /// Our own words where the document holds nothing to show, such as
    /// `[extension]`.
    Label(String),
}

/// What can't be read in this text. It is only complete for what a reader of the
/// source gave: pieces of a line don't tell it after they were sent.
pub fn missing(blocks: &[Block]) -> BTreeSet<Missing> {
    blocks.iter().flat_map(missing_in).collect()
}

fn missing_in(block: &Block) -> BTreeSet<Missing> {
    match block {
        Block::Paragraph(spans) | Block::Heading(_, spans) | Block::Item { spans, .. } => {
            missing_of(spans)
        }
        Block::Table(rows) => rows
            .iter()
            .flatten()
            .flat_map(|cell| missing_of(cell))
            .collect(),
        Block::Quote(blocks) | Block::Expand { blocks, .. } | Block::Panel { blocks, .. } => {
            missing(blocks)
        }
        Block::Unknown(_) => BTreeSet::from([Missing::Unknown]),
        // Labels are our own words.
        Block::Label(text) => {
            let all = Missing::ALL.into_iter();
            all.filter(|missing| missing.label() == text).collect()
        }
        Block::Code { .. } | Block::Rule => BTreeSet::new(),
    }
}

fn missing_of(spans: &[Span]) -> BTreeSet<Missing> {
    let kinds = spans.iter().filter_map(|span| match span.kind {
        SpanKind::Missing(missing) => Some(missing),
        _ => None,
    });
    kinds.collect()
}

/// What a piece of text is in its source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpanKind {
    #[default]
    Text,
    /// The name of a mentioned person, who can change it.
    Mention,
    /// A hint of the source about what to write here.
    Placeholder,
    /// The address of the link before it, which can't be opened.
    Address,
    /// The text inside something that can't be read, or its label.
    Missing(Missing),
}

/// Something in a text that can't be read here, or not as a whole. Pictures,
/// files and links don't belong to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Missing {
    SyncedBlock,
    Extension,
    Unknown,
}

impl Missing {
    pub const ALL: [Self; 3] = [Self::SyncedBlock, Self::Extension, Self::Unknown];

    /// What stands in the text if there is nothing else to show.
    pub fn label(self) -> &'static str {
        match self {
            Self::SyncedBlock => "[synced block]",
            Self::Extension => "[extension]",
            Self::Unknown => "[unknown content]",
        }
    }

    /// For the middle of a sentence.
    pub fn words(self) -> &'static str {
        match self {
            Self::SyncedBlock => "a synced block",
            Self::Extension => "an extension",
            Self::Unknown => "a part of an unknown kind",
        }
    }
}

/// A piece of text with one style.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "marks that can be combined freely"
)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub link: Option<String>,
    /// Only who reads the source knows this: it is never sent.
    #[serde(skip)]
    pub kind: SpanKind,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_too_long_ends_early() {
        let long = |count| "é".repeat(count);
        let cut = format!("{}…", long(199));
        for (address, expected) in [
            (long(200), long(200)),
            (format!("\n {}\r\n \u{202e}", long(200)), long(200)),
            (long(201), cut.clone()),
            (format!(" {} é", long(199)), cut.clone()),
            (long(100_000), cut),
        ] {
            assert_eq!(short_address(&address), expected);
        }
    }

    #[test]
    fn an_address_in_jira_is_not_shown_behind_its_title() {
        for own in [
            "https://pay.atlassian.net/browse/PAY-1",
            "https://pay-2.atlassian.net",
            "HTTPS://Pay.Atlassian.NET/wiki/x?a=b#c",
            "http://pay.atlassian.net?a",
        ] {
            assert_eq!(address_beside("PAY-1", own), None, "{own}");
        }
        for foreign in [
            "https://atlassian.net.example.com",
            "https://x.atlassian.net@example.com",
            "https://x.atlassian.net:1@example.com",
            "https://x.atlassian.net.example.com/browse/PAY-1",
            "https://example.com/x.atlassian.net",
            "https://example.com#.atlassian.net",
            "https://example.com?.atlassian.net",
            r"https://example.com\.atlassian.net",
            r"https://x.atlassian.net\@example.com",
            "https://xatlassian.net",
            "https://.atlassian.net",
            "https://atlassian.net/browse/PAY-1",
            "https://a.b.atlassian.net",
            "ftp://pay.atlassian.net",
        ] {
            let shown = address_beside("PAY-1", foreign);
            assert_eq!(shown.as_deref(), Some(foreign));
        }
    }
}

//! What Markdown can say, as a tree. A document of Jira and the text in the
//! editor are both turned into it, so that they can be compared.

/// How deep quotes and lists may be nested. What is deeper joins the level
/// above.
pub(super) const MAX_NESTING: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Block {
    /// Empty only at the top, as a blank line.
    Paragraph(Vec<Inline>),
    Heading(u8, Vec<Inline>),
    Code {
        language: String,
        text: String,
    },
    Quote(Vec<Block>),
    List {
        /// The first number, or nothing for bullets and tasks.
        start: Option<u64>,
        items: Vec<Item>,
    },
    /// Rows of cells, the first row being the head.
    Table(Vec<Vec<Vec<Inline>>>),
    Rule,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Item {
    /// Whether the task is done, if it is one.
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Inline {
    Text(String, Style),
    Break,
    /// A placeholder, by its place on the shelf. One for a whole block stands
    /// in a line too.
    Held(usize),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "four marks that can be combined freely"
)]
pub(super) struct Style {
    pub strong: bool,
    pub em: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<Link>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Link {
    pub href: String,
    pub title: String,
}

impl Link {
    pub fn to(href: &str) -> Self {
        Self {
            href: href.into(),
            title: String::new(),
        }
    }
}

impl Style {
    /// The marks that both have. Code never reaches beyond its own text.
    pub fn shared(&self, other: &Self) -> Self {
        Self {
            strong: self.strong && other.strong,
            em: self.em && other.em,
            strike: self.strike && other.strike,
            code: false,
            link: self.link.clone().filter(|_| self.link == other.link),
        }
    }
}

impl Item {
    /// The text of a task, which names it.
    pub fn words(&self) -> &[Inline] {
        match self.blocks.first() {
            Some(Block::Paragraph(words)) => words,
            _ => &[],
        }
    }
}

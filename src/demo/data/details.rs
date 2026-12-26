//! What there is to read about the stories. One shows everything that a text
//! can hold, and one has a long talk.

use jiff::Timestamp;

use super::{ago, alex, jonas, lena, person, priya};
use crate::domain::{
    Attachment, Audience, AudienceKind, Block, Closed, Linked, Person, RichComment, Span, Story,
    StoryDetails, StoryKey,
};

/// The story with every kind of text.
const COLORFUL: &str = "PAY-142";
/// The story that everybody has something to say about.
const DISCUSSED: &str = "PAY-139";

/// Builds on the short texts of the story, so that both always agree.
pub(in crate::demo) fn details(
    key: &StoryKey,
    stories: &[Story],
    now: Timestamp,
) -> Option<StoryDetails> {
    let story = stories.iter().find(|story| story.key == *key)?;
    let comments = story.comments.iter().enumerate();
    let comments = comments.map(|(number, comment)| RichComment {
        id: number.to_string(),
        author: comment.author.clone(),
        at: comment.at,
        text: vec![paragraph(&comment.text)],
        audience: None,
    });
    let plain = StoryDetails {
        key: key.clone(),
        title: story.title.clone(),
        description: vec![paragraph(&story.description)],
        criteria: story.criteria.clone(),
        comments: comments.collect(),
        older_comments: 0,
        comment_total: 0,
        comments_problem: None,
        subtasks: Vec::new(),
        links: Vec::new(),
        attachments: Vec::new(),
        url: String::new(),
        closed: Closed::default(),
        updated: None,
    };
    let details = match key.0.as_str() {
        COLORFUL => webhooks(plain, stories),
        DISCUSSED => columns(plain, stories, now),
        _ => plain,
    };
    Some(StoryDetails {
        comment_total: u64::try_from(details.comments.len()).unwrap_or(u64::MAX),
        ..details
    })
}

fn webhooks(plain: StoryDetails, stories: &[Story]) -> StoryDetails {
    StoryDetails {
        description: [plain.description, rules(), background()].concat(),
        subtasks: vec![
            linked("", "PAY-143", "Store failed webhooks", "Done"),
            linked("", "PAY-144", "Retry with a growing delay", "In Progress"),
        ],
        links: [("blocks", "PAY-160"), ("relates to", "PAY-157")]
            .into_iter()
            .filter_map(|(relation, key)| link(relation, key, stories))
            .collect(),
        attachments: vec![
            attachment("retry-flow.png", 148_213),
            attachment("failed-webhooks.csv", 2_411_724),
        ],
        ..plain
    }
}

/// How often and how long, as a list, a table and code.
fn rules() -> Vec<Block> {
    vec![
        heading(2, "How it should work"),
        item(0, "1.", vec![plain("Store the webhook "), bold("before"), plain(" the first try")]),
        item(0, "2.", vec![plain("Retry on "), code("5xx"), plain(" and on a timeout")]),
        item(1, "•", vec![plain("never on "), code("4xx"), plain(", the customer has to fix those")]),
        item(1, "•", vec![struck("ask the customer first")]),
        item(0, "3.", vec![plain("Raise an alert after the last try")]),
        item(0, "", vec![plain("Use the channel that Priya set up.")]),
        heading(3, "Delays"),
        table(&[
            &["Try", "Wait before it", "What the customer sees"],
            &["1", "none", "nothing"],
            &["2 to 4", "1, 5 and 30 minutes", "\"Delivery is late\" on the status page"],
            &["5", "2 hours", "an email with the last answer of their server"],
        ]),
        Block::Code {
            language: Some("rust".into()),
            text: "let delay = BASE * 5_u32.pow(attempt);\nif attempt == LAST {\n    alert(&webhook);\n}".into(),
        },
    ]
}

fn background() -> Vec<Block> {
    let guide = Span {
        link: Some("https://docs.example/webhooks".into()),
        ..plain("the guide for customers")
    };
    vec![
        Block::Panel {
            kind: "warning".into(),
            blocks: vec![paragraph(
                "Two retries of the same webhook must never run at once.",
            )],
        },
        Block::Quote(vec![paragraph(
            "We lost 40 payments last week because our server was down for a minute.",
        )]),
        Block::Paragraph(vec![
            plain("Please also update "),
            guide,
            plain(". "),
            italic("Lena knows who writes it."),
        ]),
        Block::Expand {
            title: "Why not a queue?".into(),
            blocks: vec![paragraph(
                "We looked at it. One table is enough for the 2,000 webhooks a day that we send.",
            )],
        },
        Block::Rule,
        Block::Unknown("Failed webhooks per day: 12, 9, 31, 14".into()),
        Block::Label("[extension]".into()),
    ]
}

fn columns(plain: StoryDetails, stories: &[Story], now: Timestamp) -> StoryDetails {
    let people = [jonas(), alex(), lena(), priya()];
    let talk = TALK.iter().enumerate().map(|(number, text)| {
        let author = people[number % people.len()].clone();
        let left = i64::try_from(TALK.len() - number).unwrap_or(1);
        said(number, author, ago(now, left * 170), text)
    });
    let robot = said(
        TALK.len(),
        person("robot", "Build robot"),
        ago(now, 90),
        "The preview of the export is ready.",
    );
    let talk = talk.map(|comment| RichComment {
        audience: (comment.id == LIMITED.to_string()).then(developers),
        ..comment
    });
    StoryDetails {
        comments: talk.chain([robot]).collect(),
        links: link("relates to", "PAY-163", stories).into_iter().collect(),
        ..plain
    }
}

/// Every text is by the next one of four people.
const TALK: [&str; 24] = [
    "Do we rename the columns in old exports too?",
    "No, only in new ones.",
    "Then customers have both names for a while.",
    "I can write that into the release notes.",
    "What about the import? It reads our own exports.",
    "Good point. It has to accept both names.",
    "For how long?",
    "Until the next big version.",
    "Is there a list of the new names?",
    "They are the names of the API fields, nothing else.",
    "The API says customer_id where the export says client.",
    "Right, that one changes as well.",
    "And the order of the columns?",
    "It stays as it is. Some people read them by number.",
    "Can we add the currency while we are at it?",
    "Not here, please. That is a story of its own.",
    "The tests compare whole files. They all need new ones.",
    "I'm on it. There are fewer than it looks.",
    "Two customers asked for this again today.",
    "Tell them it comes with the next release.",
    "The names are in, and the import reads both.",
    "Looks good to me. The totals still have the old name.",
    "Fixed. Can somebody look at the last row?",
    "The last row is fine.",
];

/// Which of them only the developers see.
const LIMITED: usize = 23;

fn developers() -> Audience {
    Audience {
        kind: AudienceKind::Role,
        id: Some("10001".into()),
        name: "Developers".into(),
    }
}

fn said(number: usize, author: Person, at: Timestamp, text: &str) -> RichComment {
    RichComment {
        id: number.to_string(),
        author,
        at,
        text: vec![paragraph(text)],
        audience: None,
    }
}

fn link(relation: &str, key: &str, stories: &[Story]) -> Option<Linked> {
    let story = stories.iter().find(|story| story.key.0 == key)?;
    Some(linked(relation, key, &story.title, &story.status.name))
}

fn linked(relation: &str, key: &str, title: &str, status: &str) -> Linked {
    Linked {
        relation: relation.into(),
        key: StoryKey(key.into()),
        title: title.into(),
        status: status.into(),
    }
}

fn attachment(name: &str, size: u64) -> Attachment {
    Attachment {
        name: name.into(),
        size,
    }
}

fn plain(text: &str) -> Span {
    Span {
        text: text.into(),
        ..Span::default()
    }
}

fn bold(text: &str) -> Span {
    Span {
        bold: true,
        ..plain(text)
    }
}

fn italic(text: &str) -> Span {
    Span {
        italic: true,
        ..plain(text)
    }
}

fn code(text: &str) -> Span {
    Span {
        code: true,
        ..plain(text)
    }
}

fn struck(text: &str) -> Span {
    Span {
        strike: true,
        ..plain(text)
    }
}

fn paragraph(text: &str) -> Block {
    Block::Paragraph(vec![plain(text)])
}

fn heading(level: u8, text: &str) -> Block {
    Block::Heading(level, vec![plain(text)])
}

fn item(depth: u8, marker: &str, spans: Vec<Span>) -> Block {
    Block::Item {
        depth,
        marker: marker.into(),
        spans,
    }
}

fn table(rows: &[&[&str]]) -> Block {
    let row = |row: &&[&str]| row.iter().map(|cell| vec![plain(cell)]).collect();
    Block::Table(rows.iter().map(row).collect())
}

//! The titles of sections, as people write them.

use crate::domain::{Span, SpanKind};

/// What a title announces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Acceptance,
    /// Of this story.
    DoneWhen,
    /// How it should be, in a bug.
    Expected,
    /// Usually the same in every story.
    DefinitionOfDone,
    /// Something else, but a single criterion can start with it too.
    Topic,
    /// A usual part of a story. Below a heading for criteria it can be a group.
    Usual,
    /// How a bug shows itself, and how to get there.
    Observed,
    /// What nobody should build.
    Unwanted,
    /// A question or a note.
    Aside,
    /// One of these two with its text in one line, which it says nothing beyond.
    Remark,
    /// Bold, and nothing that we know.
    Unknown,
}

impl Kind {
    /// Whether it is the name of a section that we know.
    pub(super) fn is_known(self) -> bool {
        !matches!(self, Self::Remark | Self::Unknown)
    }
}

const ACCEPTANCE: [&str; 6] = [
    "acceptance criteria",
    "acceptance criterion",
    "ac",
    "akzeptanzkriterien",
    "akzeptanzkriterium",
    "abnahmekriterien",
];
/// As [`name`] gives them: in lowercase, with spaces for hyphens and "ss" for
/// the German sharp s.
const KNOWN: [(Kind, &[&str]); 9] = [
    (Kind::Acceptance, &ACCEPTANCE),
    (Kind::DoneWhen, &["done when", "erledigt wenn"]),
    (
        Kind::Expected,
        &[
            "what should happen",
            "expected behavior",
            "expected behaviour",
            "expected result",
            "expected results",
            "erwartetes verhalten",
        ],
    ),
    (Kind::DefinitionOfDone, &["definition of done", "dod"]),
    (
        Kind::Topic,
        &[
            "design",
            "link",
            "links",
            "attachment",
            "attachments",
            "anhang",
            "anhänge",
        ],
    ),
    (
        Kind::Usual,
        &[
            "description",
            "user story",
            "goal",
            "environment",
            "test data",
            "beschreibung",
            "ziel",
            "umgebung",
            "testdaten",
        ],
    ),
    (
        Kind::Observed,
        &[
            "actual",
            "actual result",
            "actual results",
            "actual behavior",
            "actual behaviour",
            "observed result",
            "observed results",
            "observed behavior",
            "observed behaviour",
            "current result",
            "current behavior",
            "current behaviour",
            "what happens",
            "steps to reproduce",
            "how to reproduce",
            "reproduction steps",
            "tatsächliches verhalten",
            "tatsächliches ergebnis",
            "aktuelles verhalten",
            "aktuelles ergebnis",
            "ist verhalten",
            "schritte",
            "schritte zur reproduktion",
            "schritte zum reproduzieren",
            "reproduktionsschritte",
        ],
    ),
    (
        Kind::Unwanted,
        &[
            "out of scope",
            "not in scope",
            "non goals",
            "excluded",
            "exclusions",
            "not included",
            "not part of this story",
            "not part of the story",
            "won't do",
            "will not do",
            "future work",
            "follow up",
            "follow ups",
            "later",
            "nicht im umfang",
            "nicht im scope",
            "nicht enthalten",
            "nicht teil dieser story",
            "nicht teil der story",
            "nicht ziele",
            "nichtziele",
            "abgrenzung",
            "abgrenzungen",
            "ausgeschlossen",
            "ausserhalb des umfangs",
            "ausserhalb des scopes",
            "später",
            "folgearbeiten",
        ],
    ),
    (
        Kind::Aside,
        &[
            "open question",
            "open questions",
            "question",
            "questions",
            "note",
            "notes",
            "technical notes",
            "technical details",
            "background",
            "context",
            "implementation",
            "hint",
            "hints",
            "dependency",
            "dependencies",
            "offene frage",
            "offene fragen",
            "frage",
            "fragen",
            "notiz",
            "notizen",
            "hinweis",
            "hinweise",
            "technische hinweise",
            "technische details",
            "hintergrund",
            "kontext",
            "ausgangslage",
            "umsetzung",
            "abhängigkeit",
            "abhängigkeiten",
            "anmerkung",
            "anmerkungen",
        ],
    ),
];
const HYPHENS: [char; 3] = ['-', '\u{2010}', '\u{2011}'];
/// In characters, with its brackets.
const LONGEST_ADDITION: usize = 30;
/// In characters. Nobody gets to see more of an address, and each line has it.
const LONGEST_LINK: usize = 400;

/// A title, or the text before or after one.
pub struct Piece {
    pub(super) title: Option<Kind>,
    pub spans: Vec<Span>,
}

/// Parts a paragraph at the titles that start its lines. One is bold, or is
/// known and has a colon behind it.
pub fn pieces(spans: &[Span]) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut open: Vec<Span> = Vec::new();
    for line in lines(spans) {
        if let Some((kind, rest)) = title_of_line(&line) {
            let before = std::mem::replace(&mut open, rest);
            pieces.extend(text(before));
            pieces.push(Piece {
                title: Some(kind),
                spans: line,
            });
            continue;
        }
        if !open.is_empty() {
            open.push(Span {
                text: "\n".into(),
                ..Span::default()
            });
        }
        open.extend(line);
    }
    pieces.extend(text(open));
    pieces
}

fn text(spans: Vec<Span>) -> Option<Piece> {
    let title = None;
    (!is_blank(&spans)).then_some(Piece { title, spans })
}

fn lines(spans: &[Span]) -> Vec<Vec<Span>> {
    let mut lines = vec![Vec::new()];
    for span in spans {
        let link = span.link.as_ref();
        let style = Span {
            text: String::new(),
            link: link.map(|link| link.chars().take(LONGEST_LINK).collect()),
            ..*span
        };
        for (number, text) in span.text.split('\n').enumerate() {
            if number > 0 {
                lines.push(Vec::new());
            }
            if let Some(line) = lines.last_mut().filter(|_| !text.is_empty()) {
                let text = text.into();
                line.push(Span {
                    text,
                    ..style.clone()
                });
            }
        }
    }
    lines
}

/// The title at the start of the line, and the text after it.
fn title_of_line(line: &[Span]) -> Option<(Kind, Vec<Span>)> {
    if !is_bold(line) {
        return title_with_colon(line);
    }
    let words = text_of(line);
    if let Some(kind) = kind_of(&words) {
        return Some((kind, Vec::new()));
    }
    let is_sentence = words.trim_end().ends_with(['.', '!', '?']);
    let kind = if is_similar(&words) && !is_sentence {
        Some(Kind::Acceptance)
    } else {
        words.contains(char::is_alphabetic).then_some(Kind::Unknown)
    };
    title_with_colon(line).or(kind.map(|kind| (kind, Vec::new())))
}

fn title_with_colon(line: &[Span]) -> Option<(Kind, Vec<Span>)> {
    let has_colon = |span: &Span| span.kind != SpanKind::Address && span.text.contains(':');
    let at = line.iter().position(has_colon)?;
    let (before, after) = line[at].text.split_once(':')?;
    let kind = kind_of(&(text_of(&line[..at]) + before))?;
    let first = Span {
        text: after.into(),
        ..line[at].clone()
    };
    // It isn't a title because the title before it is bold.
    let rest = [first].into_iter().chain(line[at + 1..].iter().cloned());
    let rest: Vec<_> = rest
        .map(|span| Span {
            bold: false,
            ..span
        })
        .collect();
    match kind {
        // Without bold letters, it only leads to what comes next.
        Kind::Usual => None,
        _ if is_blank(&rest) => Some((kind, rest)),
        Kind::Topic => None,
        // With another colon it only leads to what comes next.
        Kind::Unwanted | Kind::Aside if !text_of(&rest).trim_end().ends_with(':') => {
            Some((Kind::Remark, Vec::new()))
        }
        _ => Some((kind, rest)),
    }
}

/// The same for a heading, which can go on after the title.
pub(super) fn kind_of_heading(title: &str) -> Option<Kind> {
    if is_similar(title) {
        return Some(Kind::Acceptance);
    }
    let says_other = |kind: &Kind| {
        let others = [Kind::Observed, Kind::Unwanted, Kind::Aside];
        *kind == Kind::DefinitionOfDone || others.contains(kind)
    };
    let start = title.split_once(':').map(|(start, _)| start);
    kind_of(title).or_else(|| kind_of(start?).filter(says_other))
}

/// Whether it goes on after a title for acceptance criteria, as in `Acceptance
/// criteria for admins` or `AC (API)`.
pub(super) fn is_similar(title: &str) -> bool {
    let words = spelled(title.trim_start_matches(|c: char| !c.is_alphabetic()));
    let mut rests = ACCEPTANCE
        .iter()
        .filter_map(|name| words.strip_prefix(name));
    rests.any(|rest| {
        let is_other =
            rest.starts_with(char::is_alphanumeric) || rest.trim_start().starts_with('/');
        !is_other && rest.contains(char::is_alphanumeric)
    })
}

/// What a text announces, if it is a title that we know. All parts of one such
/// as `Acceptance criteria / DoD` have to be known.
pub(super) fn kind_of(title: &str) -> Option<Kind> {
    let name = name(title);
    let kinds: Option<Vec<_>> = name
        .split('/')
        .map(|part| kind_of_part(part.trim()))
        .collect();
    let kinds = kinds?;
    let is_other = |kind: &Kind| *kind >= Kind::Topic;
    let is_mixed = kinds.iter().any(is_other) && !kinds.iter().all(is_other);
    kinds.into_iter().min().filter(|_| !is_mixed)
}

fn kind_of_part(name: &str) -> Option<Kind> {
    let mut known = KNOWN.iter();
    let (kind, _) = known.find(|(_, names)| names.contains(&name))?;
    Some(*kind)
}

/// Whether it is bold as a whole, as a title is.
pub(super) fn is_bold(spans: &[Span]) -> bool {
    let is_blank = |span: &Span| span.text.trim().is_empty();
    !spans.iter().all(is_blank) && spans.iter().all(|span| span.bold || is_blank(span))
}

fn is_blank(spans: &[Span]) -> bool {
    spans.iter().all(|span| span.text.trim().is_empty())
}

/// Without numbers and signs before it, a colon, or a short addition in
/// brackets, and in one spelling.
fn name(title: &str) -> String {
    let bare = |text: &str| text.trim().trim_end_matches(':').trim_end().to_string();
    let title = bare(title.trim_start_matches(|c: char| !c.is_alphabetic()));
    spelled(&without_addition(&title).map(bare).unwrap_or(title))
}

/// In lowercase, with one spelling of every sign.
fn spelled(words: &str) -> String {
    let words = words.to_lowercase().replace('\u{df}', "ss");
    let words = words.replace('’', "'").replace(HYPHENS, " ");
    let words: Vec<_> = words.split_whitespace().collect();
    words.join(" ")
}

fn without_addition(title: &str) -> Option<&str> {
    let open = match title.chars().last()? {
        ')' => '(',
        ']' => '[',
        _ => return None,
    };
    let (words, addition) = title.split_at(title.rfind(open)?);
    (addition.chars().count() <= LONGEST_ADDITION).then_some(words)
}

/// Without the addresses of links, which nobody wrote as text.
pub(super) fn text_of(spans: &[Span]) -> String {
    let written = spans.iter().filter(|span| span.kind != SpanKind::Address);
    written.map(|span| span.text.as_str()).collect()
}

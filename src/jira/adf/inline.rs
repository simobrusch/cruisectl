//! The text inside a line: spans with their style, and plain text out of
//! whatever can't be drawn. All text from the document is cleaned here.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::Value;

use super::Reader;
use super::node::{attr, attr_text, children, holds_missing, is_inline, kind, missing};
use crate::clean::clean_lines;
use crate::domain::{Block, FILE, IMAGE, LINK, Missing, Span, SpanKind, short_address};

impl Reader {
    /// A span without style, unless there is no text or no room for it.
    pub(super) fn span(&mut self, text: &str) -> Option<Span> {
        let text = clean_lines(&text.replace("\r\n", "\n"));
        (!text.is_empty() && self.take()).then(|| Span {
            text,
            ..Span::default()
        })
    }

    pub(super) fn spans(&mut self, nodes: &[Value]) -> Vec<Span> {
        let mut spans = Vec::new();
        for (at, node) in nodes.iter().enumerate() {
            if self.cut {
                break;
            }
            // A node that doesn't belong in a line gives the text inside it.
            let alone = children(node).is_empty();
            let text = leaf(node).filter(|_| alone);
            let mut text = text.unwrap_or_else(|| gather(node));
            // What stands below a piece of text doesn't say what is missing in it.
            let is_lost = !alone && holds_missing(node);
            let missing = missing(node).or(is_lost.then_some(Missing::Unknown));
            if let Some(missing) = missing.filter(|_| text.trim().is_empty()) {
                text = missing.label().into();
            }
            if card_url(node).is_some_and(|url| url == text) {
                text = short_address(&text);
            }
            let Some(span) = self.span(&text) else {
                continue;
            };
            let kind = missing.map_or_else(|| kind_of(node), SpanKind::Missing);
            spans.push(styled(Span { kind, ..span }, node));
            let address = closed_address(&nodes[..=at], nodes.get(at + 1));
            let address = address.and_then(|address| self.span(&format!(" ({address})")));
            if let Some(Span { text, .. }) = address {
                let style = styled(Span::default(), node);
                let kind = SpanKind::Address;
                spans.push(Span {
                    text,
                    kind,
                    ..style
                });
            }
        }
        spans
    }

    /// The blocks of a table cell as lines of one text. The markers and line
    /// breaks that this adds count like other spans.
    pub(super) fn one_text(&mut self, blocks: Vec<Block>) -> Vec<Span> {
        let mut added = 0;
        let mut spans = flatten(blocks, &mut added);
        match self.left.checked_sub(added) {
            Some(left) => self.left = left,
            None => {
                spans.truncate(spans.len() - added + self.left);
                self.left = 0;
                self.cut = true;
            }
        }
        spans
    }
}

fn styled(mut span: Span, node: &Value) -> Span {
    let marks = node.get("marks").and_then(Value::as_array);
    for mark in marks.into_iter().flatten() {
        match kind(mark) {
            "strong" => span.bold = true,
            "em" => span.italic = true,
            "code" => span.code = true,
            "strike" => span.strike = true,
            // Without a sign, 10² would become 102.
            "subsup" if attr_text(mark, "type") == Some("sup") => span.text.insert(0, '^'),
            "subsup" => span.text.insert(0, '_'),
            "link" => span.link = href(mark).and_then(web_address),
            _ => {}
        }
    }
    if matches!(kind(node), "inlineCard" | "blockCard" | "embedCard") {
        span.link = card_url(node).and_then(web_address);
    }
    span
}

fn kind_of(node: &Value) -> SpanKind {
    match kind(node) {
        "mention" => SpanKind::Mention,
        "placeholder" => SpanKind::Placeholder,
        _ => SpanKind::Text,
    }
}

fn href(mark: &Value) -> Option<&str> {
    (kind(mark) == "link").then(|| attr_text(mark, "href"))?
}

/// The address of a link that nobody can open here, to show it behind the last
/// piece of the link. `nodes` ends with that piece. There is none if it tells
/// nothing new.
fn closed_address(nodes: &[Value], next: Option<&Value>) -> Option<String> {
    fn of(node: &Value) -> Option<&str> {
        let marks = node.get("marks")?.as_array()?;
        marks.iter().find_map(href)
    }
    let address = nodes.last().and_then(of)?;
    if web_address(address).is_some() || next.and_then(of) == Some(address) {
        return None;
    }
    let pieces = nodes.iter().rev();
    let pieces = pieces.take_while(|node| of(node) == Some(address));
    let mut pieces: Vec<_> = pieces.filter_map(leaf).collect();
    pieces.reverse();
    let shown = short_address(address);
    let is_new = !shown.is_empty() && !is_known(address, &pieces.concat());
    is_new.then_some(shown)
}

/// Whether the address tells nothing new: it is for a mail, leads into the
/// user's own Jira site, or is what the text says.
fn is_known(address: &str, text: &str) -> bool {
    let start = |scheme: &str| address.get(..scheme.len());
    let has = |scheme: &str| start(scheme).is_some_and(|start| start.eq_ignore_ascii_case(scheme));
    let compact = |text: &str| text.split_whitespace().collect::<String>().to_lowercase();
    // With two of them, it is another site.
    let is_own = address.starts_with(['/', '#'])
        && !(address.starts_with("//") || address.starts_with("/\\"));
    let number = if has("tel:") { &address[4..] } else { address };
    let text = compact(text);
    has("mailto:") || is_own || text == compact(address) || text == compact(number)
}

/// Only `http` and `https` addresses may be opened. One that cleaning would
/// change is not the address it pretends to be.
fn web_address(href: &str) -> Option<String> {
    let (scheme, rest) = href.split_once("://")?;
    let web = scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
    let intact = !href.contains(char::is_whitespace) && crate::clean::clean(href) == href;
    (web && !rest.is_empty() && intact).then(|| href.to_string())
}

fn card_url(node: &Value) -> Option<&str> {
    let data = || attr(node, "data")?.get("url")?.as_str();
    attr_text(node, "url").or_else(|| data().filter(|url| !url.is_empty()))
}

/// What a node without children shows, or `None` for a type we don't know.
pub(super) fn leaf(node: &Value) -> Option<String> {
    let text = |name: &str| attr_text(node, name);
    let shown = match kind(node) {
        "text" | "" => {
            let text = node.as_str().or_else(|| node.get("text")?.as_str());
            return text.map(Into::into);
        }
        "hardBreak" => "\n".into(),
        "mention" => {
            let name = text("text").unwrap_or("someone");
            format!("@{}", name.strip_prefix('@').unwrap_or(name))
        }
        "emoji" => text("text").or(text("shortName")).unwrap_or("").into(),
        "date" => attr(node, "timestamp")
            .and_then(date)
            .unwrap_or_else(|| "[date]".into()),
        "status" => format!("[{}]", text("text").unwrap_or("status").to_uppercase()),
        "inlineCard" | "blockCard" | "embedCard" => card_url(node).unwrap_or(LINK).into(),
        "placeholder" => text("text").unwrap_or("").into(),
        "inlineExtension" => text("text").unwrap_or(Missing::Extension.label()).into(),
        "mediaInline" if text("type") == Some("image") => IMAGE.into(),
        "media" if text("type") == Some("external") => IMAGE.into(),
        "media" | "mediaInline" => FILE.into(),
        _ => return None,
    };
    Some(shown)
}

/// Jira gives a date as milliseconds since 1970, at midnight UTC.
fn date(millis: &Value) -> Option<String> {
    let millis = millis.as_i64().or_else(|| millis.as_str()?.parse().ok())?;
    let day = Timestamp::from_millisecond(millis).ok()?;
    Some(TimeZone::UTC.to_datetime(day).date().to_string())
}

/// All text in a node and below it, with a new line between blocks. It doesn't
/// recurse, so any depth is fine.
pub(super) fn gather(node: &Value) -> String {
    let mut text = String::new();
    let mut waiting = vec![node];
    while let Some(node) = waiting.pop() {
        let inner = children(node);
        if !is_inline(node) && !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        let known = if inner.is_empty() { leaf(node) } else { None };
        if let Some(own) = known.or_else(|| own_text(node).map(String::from)) {
            text.push_str(&own);
            if !inner.is_empty() && !own.is_empty() {
                text.push('\n');
            }
        }
        waiting.extend(inner.iter().rev());
    }
    // A block without text leaves its new line behind.
    text.truncate(text.trim_end_matches('\n').len());
    text
}

/// Text that a node holds itself, not in its content.
fn own_text(node: &Value) -> Option<&str> {
    let title = match kind(node) {
        "expand" | "nestedExpand" => attr_text(node, "title"),
        _ => None,
    };
    let field = node.get("text").and_then(Value::as_str);
    title.or(field).or_else(|| attr_text(node, "text"))
}

/// The text of a code block. Tabs become spaces before cleaning, which would
/// make one space of each.
pub(super) fn code_text(node: &Value) -> String {
    let text = gather(node).replace("\r\n", "\n").replace('\t', "    ");
    clean_lines(&text)
}

/// `added` counts the spans that weren't in the blocks.
fn flatten(blocks: Vec<Block>, added: &mut usize) -> Vec<Span> {
    let plain = |text: String| Span {
        text,
        ..Span::default()
    };
    let mut spans: Vec<Span> = Vec::new();
    for block in blocks {
        let line = match block {
            Block::Paragraph(line) | Block::Heading(_, line) => line,
            Block::Item {
                marker, mut spans, ..
            } => {
                if !marker.is_empty() {
                    spans.insert(0, plain(format!("{marker} ")));
                    *added += 1;
                }
                spans
            }
            Block::Code { text, .. } => vec![Span {
                code: true,
                ..plain(text)
            }],
            Block::Quote(blocks) | Block::Panel { blocks, .. } => flatten(blocks, added),
            Block::Expand { title, blocks } => {
                let mut lines = flatten(blocks, added);
                if !title.is_empty() {
                    if !lines.is_empty() {
                        lines.insert(0, plain("\n".into()));
                        *added += 1;
                    }
                    lines.insert(
                        0,
                        Span {
                            bold: true,
                            ..plain(title)
                        },
                    );
                }
                lines
            }
            Block::Table(rows) => rows.into_iter().flatten().flatten().collect(),
            Block::Unknown(text) => vec![Span {
                kind: SpanKind::Missing(Missing::Unknown),
                ..plain(text)
            }],
            Block::Label(text) => {
                let missing = Missing::ALL.into_iter().find(|one| one.label() == text);
                vec![Span {
                    kind: missing.map_or(SpanKind::Text, SpanKind::Missing),
                    ..plain(text)
                }]
            }
            Block::Rule => Vec::new(),
        };
        if !spans.is_empty() && !line.is_empty() {
            spans.push(plain("\n".into()));
            *added += 1;
        }
        spans.extend(line);
    }
    spans
}

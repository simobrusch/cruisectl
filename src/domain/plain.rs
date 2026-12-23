//! Formatted text without its formats, for readers that aren't people.

use super::{Block, Span, SpanKind, address_beside};

/// The text with simple marks where the structure matters: headings, lists,
/// quotes, code, struck out text and the targets of links. It is made for a
/// [`Fingerprint`](super::Fingerprint) too, so another result here makes every
/// saved answer about a story count as old.
pub fn plain(blocks: &[Block]) -> String {
    text(blocks, &address_beside)
}

/// Tells what stands behind the text of a link, from the text and the address.
type Beside = dyn Fn(&str, &str) -> Option<String>;

fn text(blocks: &[Block], beside: &Beside) -> String {
    let texts: Vec<_> = blocks.iter().map(|part| block(part, beside)).collect();
    texts.join("\n")
}

/// The same without what can change although nobody wrote anything new: the
/// names of mentioned people, and which tasks have a tick. Addresses are whole,
/// so that every change counts.
pub(super) fn comparable(blocks: &[Block]) -> String {
    let beside = |text: &str, link: &str| (text != link).then(|| link.into());
    text(&steady(blocks), &beside)
}

fn steady(blocks: &[Block]) -> Vec<Block> {
    blocks.iter().map(steady_block).collect()
}

fn steady_block(block: &Block) -> Block {
    match block.clone() {
        Block::Paragraph(spans) => Block::Paragraph(unnamed(spans)),
        Block::Heading(level, spans) => Block::Heading(level, unnamed(spans)),
        Block::Item {
            depth,
            marker,
            spans,
        } => Block::Item {
            depth,
            marker: if marker == "[x]" {
                "[ ]".into()
            } else {
                marker
            },
            spans: unnamed(spans),
        },
        Block::Table(rows) => {
            let row = |row: Vec<Vec<Span>>| row.into_iter().map(unnamed).collect();
            Block::Table(rows.into_iter().map(row).collect())
        }
        Block::Quote(blocks) => Block::Quote(steady(&blocks)),
        Block::Expand { title, blocks } => Block::Expand {
            title,
            blocks: steady(&blocks),
        },
        Block::Panel { kind, blocks } => Block::Panel {
            kind,
            blocks: steady(&blocks),
        },
        other => other,
    }
}

fn unnamed(spans: Vec<Span>) -> Vec<Span> {
    let spans = spans.into_iter().map(|span| Span {
        text: if span.kind == SpanKind::Mention {
            "@".into()
        } else {
            span.text
        },
        ..span
    });
    spans.collect()
}

fn block(block: &Block, beside: &Beside) -> String {
    let line = |spans: &[Span]| line_with(spans, beside);
    match block {
        Block::Paragraph(spans) => line(spans),
        Block::Heading(level, spans) => {
            format!("{} {}", "#".repeat(usize::from(*level)), line(spans))
        }
        Block::Item {
            depth,
            marker,
            spans,
        } => {
            let indent = "  ".repeat(usize::from(*depth));
            format!("{indent}{marker} {}", line(spans))
        }
        Block::Code { text, .. } => format!("```\n{text}\n```"),
        Block::Quote(blocks) => quoted(&text(blocks, beside)),
        Block::Table(rows) => rows.iter().map(|row| cells(row, beside)).collect(),
        Block::Expand { title, blocks } => format!("{title}\n{}", text(blocks, beside)),
        Block::Panel { kind, blocks } => format!("{kind}:\n{}", text(blocks, beside)),
        Block::Rule => "---".into(),
        Block::Unknown(words) | Block::Label(words) => words.clone(),
    }
}

fn quoted(text: &str) -> String {
    let lines: Vec<_> = text.split('\n').map(|line| format!("> {line}")).collect();
    lines.join("\n")
}

fn cells(row: &[Vec<Span>], beside: &Beside) -> String {
    let cells: Vec<_> = row.iter().map(|cell| line_with(cell, beside)).collect();
    format!("| {} |\n", cells.join(" | "))
}

/// The spans as [`plain`] has them.
pub fn line(spans: &[Span]) -> String {
    line_with(spans, &address_beside)
}

fn line_with(spans: &[Span], beside: &Beside) -> String {
    let is_same = |a: &Span, b: &Span| a.strike == b.strike && a.link == b.link;
    let pieces = spans.chunk_by(is_same);
    pieces.map(|spans| piece(spans, beside)).collect()
}

/// Spans with the same mark, which can still differ in their look.
fn piece(spans: &[Span], beside: &Beside) -> String {
    let text: String = spans.iter().map(|span| span.text.as_str()).collect();
    let link = spans[0].link.as_ref();
    let link = link.and_then(|link| beside(&text, link));
    let text = if spans[0].strike {
        format!("~~{text}~~")
    } else {
        text
    };
    match link {
        Some(link) => format!("{text} ({link})"),
        None => text,
    }
}

/// A row of a table as one text, without its blank cells.
pub fn row(cells: &[Vec<Span>]) -> String {
    let cells = cells.iter().map(|cell| line(cell).trim().to_string());
    let cells: Vec<_> = cells.filter(|cell| !cell.is_empty()).collect();
    cells.join(" | ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::samples::blocks;

    #[test]
    fn every_block_keeps_its_text() {
        let expected = "## Goal\n\
            See ~~the docs~~ (https://docs.example/cards)\n  \
            • Visa\n\
            ```\nlet a = 1;\n```\n\
            > Hurry\n\
            | Card |  |\n\n\
            More\n---\n\
            warning:\n---\n\
            ---\n\
            A chart\n\
            [picture]";

        assert_eq!(plain(&blocks()), expected);
    }

    #[test]
    fn a_mentioned_name_counts_in_no_block() {
        assert_eq!(comparable(&blocks()), plain(&blocks()));

        let line = |name: &str| {
            vec![Span {
                text: name.into(),
                kind: SpanKind::Mention,
                ..Span::default()
            }]
        };
        let everywhere = |name: &str| {
            let inner = vec![Block::Heading(1, line(name))];
            let text = comparable(&[
                Block::Table(vec![vec![line(name)]]),
                Block::Panel {
                    kind: "info".into(),
                    blocks: inner.clone(),
                },
                Block::Expand {
                    title: "More".into(),
                    blocks: inner,
                },
            ]);
            assert!(!text.contains(name), "{text}");
            text
        };
        assert_eq!(everywhere("@Lena"), everywhere("@Priya"));
    }

    #[test]
    fn a_link_that_shows_its_target_is_there_once() {
        let address = "https://docs.example";
        let link = Span {
            text: address.into(),
            link: Some(address.into()),
            ..Span::default()
        };

        assert_eq!(plain(&[Block::Paragraph(vec![link])]), address);
    }

    /// An answer about the story still has to notice every change.
    #[test]
    fn a_long_address_is_cut_but_counts_as_a_whole() {
        let to = |end: &str| {
            let link = format!("https://docs.example/{}{end}", "a".repeat(5_000));
            [Block::Paragraph(vec![Span {
                text: "docs".into(),
                link: Some(link),
                ..Span::default()
            }])]
        };

        let text = plain(&to("1"));
        assert_eq!(text.chars().count(), "docs ()".len() + 200);
        assert!(text.ends_with("aa…)"), "{text}");
        assert_eq!(text, plain(&to("2")));
        assert_ne!(comparable(&to("1")), comparable(&to("2")));
    }

    #[test]
    fn a_text_in_several_looks_is_marked_once() {
        let piece = |text: &str, bold| Span {
            text: text.into(),
            bold,
            strike: true,
            link: Some("https://docs.example".into()),
            ..Span::default()
        };
        let spans = [piece("not ", false), piece("Amex", true)];

        assert_eq!(line(&spans), "~~not Amex~~ (https://docs.example)");
    }
}

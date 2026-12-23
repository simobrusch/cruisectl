//! Draws formatted text from Jira. It can hold anything, so every kind of block
//! has to work with nothing in it, with too much, and deep inside others.

use ratatui::style::Style;
use ratatui::text::Span;

use super::doc::{Doc, Join, Link, MAX_PROSE, code, pieces};
use super::flow::{Lead, Piece, flow};
use super::table;
use crate::domain::{Block, Span as Text, address_beside};
use crate::ui::text::{clean, fit};
use crate::ui::theme::Theme;

/// The columns that each level of a list moves in.
const STEP: usize = 3;
/// Further in there would be no room for the text.
const MAX_LEVEL: usize = 6;
/// The longest marker of a list, such as `100.`.
const MAX_MARKER: usize = 6;

/// Draws the blocks `indent` columns further in.
pub fn draw(doc: &mut Doc, indent: usize, blocks: &[Block]) {
    let space = || Span::raw(" ".repeat(indent));
    draw_in(doc, &Lead::default().and(space(), space()), blocks);
}

fn draw_in(doc: &mut Doc, lead: &Lead, blocks: &[Block]) {
    // Where the text of the last entry of a list began.
    let mut behind_marker = STEP;
    for (number, block) in blocks.iter().enumerate() {
        let follows_item = number > 0 && matches!(blocks[number - 1], Block::Item { .. });
        if let Block::Item {
            depth,
            marker,
            spans,
        } = block
        {
            if !follows_item {
                gap(doc, lead, number);
            }
            behind_marker = draw_item(doc, lead, (*depth, marker, spans), behind_marker);
            continue;
        }
        gap(doc, lead, number);
        draw_block(doc, lead, block);
    }
}

/// An empty row between two blocks, with the frame around both.
fn gap(doc: &mut Doc, lead: &Lead, number: usize) {
    let frame: String = lead.others.iter().map(|span| &*span.content).collect();
    if number == 0 {
        // Whatever stands above belongs to it.
    } else if frame.trim().is_empty() {
        doc.gap();
    } else {
        flow(doc, &again(lead), &[], doc.width);
    }
}

fn draw_block(doc: &mut Doc, lead: &Lead, block: &Block) {
    let theme = doc.theme;
    match block {
        // The caller knows where entries of a list go.
        Block::Item { .. } => {}
        Block::Paragraph(spans) => prose(doc, lead, &styled(spans, Style::new(), theme)),
        Block::Heading(level, spans) => {
            let style = match level {
                0..=2 => theme.title().underlined(),
                _ => theme.title(),
            };
            prose(doc, lead, &styled(spans, style, theme));
        }
        Block::Code { language, text } => draw_code(doc, lead, language.as_deref(), text),
        Block::Quote(blocks) => inside(doc, lead, doc.dim("> "), blocks),
        Block::Table(rows) => {
            let cell = |spans: &Vec<Text>| styled(spans, Style::new(), theme);
            let rows: Vec<Vec<_>> = rows
                .iter()
                .map(|row| row.iter().map(cell).collect())
                .collect();
            table::draw(doc, &again(lead), &rows);
        }
        Block::Expand { title, blocks } => {
            let title = or(title, "More");
            prose(
                doc,
                lead,
                &[Piece::new(format!("▾ {title}"), theme.title())],
            );
            inside(doc, lead, Span::raw("  "), blocks);
        }
        Block::Panel { kind, blocks } => {
            let (name, style) = panel(kind, theme);
            let edge = Span::styled("┃ ", style.not_bold());
            let framed = lead.and(edge.clone(), edge.clone());
            prose(doc, &framed, &[Piece::new(name, style)]);
            inside(doc, lead, edge, blocks);
        }
        Block::Rule => {
            let limit = doc.width.min(MAX_PROSE).saturating_sub(lead.width());
            prose(doc, lead, &[Piece::new("─".repeat(limit), theme.dim())]);
        }
        Block::Unknown(text) => prose(doc, lead, &[Piece::new(text, Style::new())]),
        Block::Label(text) => prose(doc, lead, &[Piece::new(text, theme.dim())]),
    }
}

/// Leaves out what would be an empty row.
fn prose(doc: &mut Doc, lead: &Lead, text: &[Piece]) {
    if text
        .iter()
        .any(|piece| !clean(&piece.text).trim().is_empty())
    {
        flow(doc, lead, text, doc.width.min(MAX_PROSE));
    }
}

/// Blocks with something on their left. Once half of the width is used up,
/// nothing more is added there.
fn inside(doc: &mut Doc, lead: &Lead, edge: Span<'static>, blocks: &[Block]) {
    let lead = again(lead);
    if lead.width() > doc.width / 2 {
        draw_in(doc, &lead, blocks);
    } else {
        draw_in(doc, &lead.and(edge.clone(), edge), blocks);
    }
}

/// For what follows the first row.
fn again(lead: &Lead) -> Lead {
    Lead {
        first: lead.others.clone(),
        others: lead.others.clone(),
    }
}

/// Returns the columns of the marker, for further paragraphs of the entry.
fn draw_item(
    doc: &mut Doc,
    lead: &Lead,
    (depth, marker, spans): (u8, &str, &[Text]),
    behind_marker: usize,
) -> usize {
    let level = usize::from(depth).min(MAX_LEVEL) * STEP;
    let marker = fit(&clean(marker), MAX_MARKER);
    let columns = if marker.is_empty() {
        behind_marker
    } else {
        crate::ui::text::width(&marker) + 1
    };
    let filled = format!("{}{marker}", " ".repeat(level));
    let all = level + columns;
    let lead = lead.and(
        Span::raw(crate::ui::text::pad(&filled, all)),
        Span::raw(" ".repeat(all)),
    );
    let text = styled(spans, Style::new(), doc.theme);
    if !marker.is_empty() && spans.iter().all(|span| span.text.trim().is_empty()) {
        flow(doc, &lead, &[], doc.width.min(MAX_PROSE));
    } else {
        prose(doc, &lead, &text);
    }
    columns
}

/// Every line as it is, with its spaces.
fn draw_code(doc: &mut Doc, lead: &Lead, language: Option<&str>, text: &str) {
    let edge = doc.dim("│ ");
    let framed = again(lead).and(edge.clone(), edge);
    if let Some(language) = language {
        prose(doc, &framed, &[Piece::new(language, doc.theme.dim())]);
    }
    let limit = doc.width.saturating_sub(framed.width()).max(1);
    let bytes = framed.others.iter().map(|span| span.content.len()).sum();
    for line in text.trim_end().lines() {
        for (number, piece) in pieces(&code(line), limit).into_iter().enumerate() {
            let join = if number == 0 {
                Join::None
            } else {
                Join::Direct
            };
            let row = framed.others.iter().cloned().chain([Span::raw(piece)]);
            doc.push(row.collect(), bytes, join);
        }
    }
}

/// The name of a panel says what its color means in Jira.
fn panel(kind: &str, theme: Theme) -> (String, Style) {
    let (name, style) = match kind {
        "warning" => ("! Warning", theme.warning().bold()),
        "error" => ("✗ Error", theme.danger()),
        "success" => ("✓ Success", theme.good().bold()),
        "info" => ("Info", theme.title()),
        _ => ("Note", theme.title()),
    };
    (name.into(), style)
}

fn or<'a>(text: &'a str, other: &'a str) -> &'a str {
    if text.trim().is_empty() { other } else { text }
}

/// The text with its styles. Marks around code and struck text and the address
/// of a link are for terminals that show no such styles.
fn styled(spans: &[Text], base: Style, theme: Theme) -> Vec<Piece> {
    let mut all = Vec::new();
    for span in spans {
        let mut style = base;
        for (is_on, change) in [
            (span.bold, Style::new().bold()),
            (span.italic, Style::new().italic()),
            (span.strike, Style::new().crossed_out()),
            (span.link.is_some(), Style::new().underlined()),
        ] {
            style = if is_on { style.patch(change) } else { style };
        }
        let text = match (span.code, span.strike) {
            (true, false) => format!("`{}`", span.text),
            (false, true) => format!("~{}~", span.text),
            (true, true) => format!("~`{}`~", span.text),
            (false, false) => span.text.clone(),
        };
        let link = span.link.clone().map(Link::Web);
        let piece = |text, style| Piece {
            link: link.clone(),
            ..Piece::new(text, style)
        };
        all.push(piece(text, style));
        let address = span.link.as_deref();
        if let Some(address) = address.and_then(|link| address_beside(&span.text, link)) {
            all.push(piece(format!(" ({address})"), theme.dim()));
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_address_is_shown_short_and_opened_whole() {
        let address = format!("https://docs.example/{}", "a".repeat(5_000));
        let span = Text {
            text: "docs".into(),
            link: Some(address.clone()),
            ..Text::default()
        };

        let pieces = styled(&[span], Style::new(), Theme::default());

        let texts: Vec<_> = pieces.iter().map(|piece| piece.text.as_str()).collect();
        assert_eq!(texts[0], "docs");
        assert_eq!(texts[1].chars().count(), " ()".len() + 200);
        let link = Some(Link::Web(address));
        assert!(pieces.iter().all(|piece| piece.link == link));
    }
}

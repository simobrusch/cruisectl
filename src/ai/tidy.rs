//! Takes out of Markdown what an AI may not put into a story: pictures, names
//! that could call somebody, our own placeholders, hints that nobody would see,
//! and links that hide their address.

use std::ops::Range;

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};

/// Without a picture, something else can turn into a link.
const PASSES: usize = 5;

struct Change {
    range: Range<usize>,
    text: String,
}

pub(super) fn tidy(markdown: &str) -> String {
    let mut text = markdown.to_string();
    for _ in 0..PASSES {
        let before = text.clone();
        text = without_placeholders(&without_hints(&text));
        text = changed(&text, changes(&text));
        if text == before {
            return text;
        }
    }
    // It was made to be read in several ways, so nothing in it is a link.
    text.replace("](", "] (").replace("][", "] [")
}

/// The words stay, as nothing is hidden without the marks.
fn without_hints(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for sign in text.chars() {
        out.push(sign);
        // What is left can be the start of another mark.
        for mark in ["<!--", "-->"] {
            if out.ends_with(mark) {
                out.truncate(out.len() - mark.len());
            }
        }
    }
    out
}

/// Those that cruisectl writes for parts of a story, such as
/// `{{mention 1: @Anna}}`. An AI gets none, so it can't have one to give back.
/// Others, such as `{{name}}`, are part of the text.
fn without_placeholders(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let (before, from) = rest.split_at(start);
        out.push_str(before);
        let inside = from.trim_start_matches('{');
        if is_placeholder(inside) {
            let end = inside.find(['}', '\n']).unwrap_or(inside.len());
            let end = &inside[end..];
            rest = end.strip_prefix("}}").unwrap_or(end);
        } else {
            // All of them at once, or a long row would be read again and again.
            out.push_str(&from[..from.len() - inside.len()]);
            rest = inside;
        }
    }
    out + rest
}

/// Reads no further than the first word.
fn is_placeholder(inside: &str) -> bool {
    let rest = inside.trim_start_matches(|c: char| c.is_ascii_lowercase());
    let number = rest.strip_prefix(' ').filter(|_| rest.len() < inside.len());
    number.is_some_and(|number| number.starts_with(|c: char| c.is_ascii_digit()))
}

fn changes(text: &str) -> Vec<Change> {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut changes = Vec::new();
    let mut words = String::new();
    let (mut links, mut images, mut code) = (0_usize, 0_usize, 0_usize);
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        match event {
            Event::Start(Tag::Image { .. }) => {
                images += 1;
                if images == 1 && links == 0 {
                    changes.push(Change {
                        range,
                        text: String::new(),
                    });
                }
            }
            Event::End(TagEnd::Image) => images -= 1,
            Event::Start(Tag::Link {
                link_type: LinkType::Autolink | LinkType::Email,
                ..
            }) => links += 1,
            Event::Start(Tag::Link { dest_url, .. }) => {
                links += 1;
                words.clear();
                if images == 0 {
                    changes.push(Change {
                        range,
                        text: dest_url.to_string(),
                    });
                }
            }
            Event::End(TagEnd::Link) => {
                links -= 1;
                let last = changes.last_mut().filter(|last| last.range == range);
                if let Some(last) = last {
                    last.text = with_address(&words, &last.text);
                }
            }
            Event::Start(Tag::CodeBlock(_)) => code += 1,
            Event::End(TagEnd::CodeBlock) => code -= 1,
            Event::Text(part) | Event::Code(part) if links > 0 && images == 0 => {
                words.push_str(&part);
            }
            Event::Text(_) if code == 0 && images == 0 => {
                changes.extend(mentions(text, range));
            }
            _ => {}
        }
    }
    changes
}

/// Such as `the guide (https://example.com)`.
fn with_address(words: &str, address: &str) -> String {
    let words: String = words.chars().filter(|c| !"[]<>".contains(*c)).collect();
    let words = words.trim();
    if words.is_empty() || words == address {
        return address.to_string();
    }
    format!("{words} ({address})")
}

/// The signs before a name, and what an old editor of Jira takes for a person.
fn mentions(text: &str, range: Range<usize>) -> Vec<Change> {
    let mut changes = Vec::new();
    let found = text[range.clone()].match_indices(['@', '~']);
    for (at, found) in found.map(|(at, found)| (range.start + at, found)) {
        let before = text[..at].chars().next_back();
        let mut after = text[at + 1..].chars();
        let is_name = after.next().is_some_and(char::is_alphanumeric);
        let is_free = before.is_none_or(|c| !c.is_alphanumeric());
        let is_ours = found == "@" || before == Some('[');
        if is_name && is_free && is_ours {
            changes.push(Change {
                range: at..at + 1,
                text: String::new(),
            });
        }
    }
    changes
}

fn changed(text: &str, mut changes: Vec<Change>) -> String {
    changes.sort_by_key(|change| change.range.start);
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for change in changes {
        if change.range.start < done {
            continue;
        }
        out.push_str(&text[done..change.range.start]);
        out.push_str(&change.text);
        done = change.range.end;
    }
    out + &text[done..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_story_stays_as_it_is() {
        let text = "## Why\n\nShops *want* it, see https://example.com/a_b.\n\n- [ ] `@Test` \
                    works\n- [ ] Greets with {{name}}\n\n```\n@media <a>\n```\n\n| a | b |\n|---|---|\n\
                    | 1 | alex@example.com |\n";
        assert_eq!(tidy(text), text);
    }

    #[test]
    fn addresses_are_shown_in_full() {
        for (text, tidied) in [
            (
                "See [the guide](https://a.example/x \"t\").",
                "See the guide (https://a.example/x).",
            ),
            (
                "[https://a.example](https://b.example)",
                "https://a.example (https://b.example)",
            ),
            ("[](https://a.example)", "https://a.example"),
            (
                "[one][1]\n\n[1]: https://a.example\n",
                "one (https://a.example)\n\n[1]: https://a.example\n",
            ),
            ("<https://a.example>", "<https://a.example>"),
            ("[a **b** `c`](javascript:x)", "a b c (javascript:x)"),
        ] {
            assert_eq!(tidy(text), tidied, "{text}");
        }
    }

    #[test]
    fn pictures_mentions_placeholders_and_hints_go() {
        for (text, tidied) in [
            ("a ![x](https://a.example/p.png) b", "a  b"),
            (
                "[![x](https://a.example/p.png)](https://b.example)",
                "https://b.example",
            ),
            ("Ask @anna and (@Bob).", "Ask anna and (Bob)."),
            ("Ask [~accountid:5b10].", "Ask [accountid:5b10]."),
            ("Hi {{mention 1: @Anna}}!", "Hi !"),
            ("{{{{image 2}}image 1}}", "image 1}}"),
            ("a <!-- hidden --> b", "a  hidden  b"),
            ("<!<!---- x", " x"),
            ("[a![i](p)](https://a.example)", "a (https://a.example)"),
        ] {
            assert_eq!(tidy(text), tidied, "{text}");
        }
    }

    /// With one look at the whole rest for each sign, this would take minutes.
    #[test]
    fn a_long_row_of_signs_is_read_once() {
        let many = 400_000;
        for sign in ["{", "<!--", "<!", "{{a", "{{image 1"] {
            let tidied = tidy(&sign.repeat(many / sign.len()));
            assert!(!tidied.contains("<!--") && !tidied.contains("{{image 1"));
        }
        let nested = "<!".repeat(many / 4) + &"--".repeat(many / 4);
        assert!(!tidy(&nested).contains("<!--"));
    }

    #[test]
    fn a_text_that_never_settles_has_no_links() {
        let nested = (0..40).fold("x".to_string(), |text, _| {
            format!("[{text}](https://a.example)")
        });
        let tidied = tidy(&nested);
        assert!(!tidied.contains("]("), "{tidied}");
    }
}

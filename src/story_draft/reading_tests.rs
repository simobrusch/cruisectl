//! Hints, headings and code are looked for in the same Markdown that is then
//! turned into a document of Jira, so both have to read it in the same way.

use pulldown_cmark::{Event, Tag, TagEnd};
use serde_json::Value;

use super::hints::{parser, plain};
use super::sections::sections;
use crate::jira::adf::from_markdown;

const TEXT: &str = "\
# One `code` *and* more
Text
---
```rust
# no heading
<!-- a -->
```

    <!-- indented -->
    # none

~~~
```
~~~

| a | b |
|---|---|
| `x` | y |

## Two ##
- item

  ```
  in a list
  ```
> ```
> in a quote

### Three
<div>
# html
</div>

#### Four
```
not closed
# none
";

/// The headings with their levels, and the text of every code block.
type Found = (Vec<(u64, String)>, Vec<String>);

fn by_us(text: &str) -> Found {
    let titles = sections(text);
    let titles = titles.into_iter().map(|s| (s.level.into(), s.title));
    let mut code: Vec<String> = Vec::new();
    let mut in_code = false;
    for event in parser(text) {
        match event {
            Event::Start(Tag::CodeBlock(_)) => {
                in_code = true;
                code.push(String::new());
            }
            Event::End(TagEnd::CodeBlock) => in_code = false,
            Event::Text(part) if in_code => code.last_mut().expect("a block").push_str(&part),
            _ => {}
        }
    }
    let code = code.iter().map(|text| text.trim_end().to_string());
    (titles.collect(), code.collect())
}

fn by_jira(node: &Value, found: &mut Found) {
    let nodes = node["content"].as_array().into_iter().flatten();
    let text = || -> String {
        let nodes = node["content"].as_array().into_iter().flatten();
        nodes.filter_map(|node| node["text"].as_str()).collect()
    };
    match node["type"].as_str() {
        Some("heading") => {
            let level = node["attrs"]["level"].as_u64().expect("a level");
            found.0.push((level, text()));
        }
        Some("codeBlock") => found.1.push(text().trim_end().to_string()),
        _ => nodes.for_each(|node| by_jira(node, found)),
    }
}

#[test]
fn a_text_reads_as_it_does_for_jira() {
    let mut there = Found::default();
    by_jira(&from_markdown(TEXT), &mut there);

    let here = by_us(TEXT);

    assert_eq!(here, there);
    assert_eq!((here.0.len(), here.1.len()), (5, 6), "{here:?}");
}

/// What is left of the hints is code for Jira too.
#[test]
fn only_hints_in_code_reach_jira() {
    let text = format!(
        "<!-- b -->\n{}",
        TEXT.replace("Text\n", "Text <!-- c -->\n")
    );

    let sent = plain(&text).text;

    assert_eq!(sent, TEXT);
    let mut there = Found::default();
    by_jira(&from_markdown(&sent), &mut there);
    let in_code = there.1.concat().matches("<!--").count();
    assert_eq!(in_code, sent.matches("<!--").count());
}

//! The lines of a program or a build file, without those that do nothing.

use super::reading::extension;
use super::tree::{Node, has};

/// Words that some tools obey in a comment.
const ORDERS: &str = "allow allowlist disable disabled ignore ignored nocheck noinspection \
    nolint nolintbegin nolintnextline noqa nosec nosemgrep nosonar pragma skip suppress \
    suppresswarnings";

pub(super) struct Code<'t> {
    /// The lines that say something.
    pub lines: Vec<&'t str>,
    /// The dependencies with their versions.
    pub packages: Node,
}

/// `None` if no line may be left out in this sort of file.
pub(super) fn code<'t>(name: &str, text: &'t str) -> Option<Code<'t>> {
    let (start, may_be_indented) = match extension(name) {
        "bash" | "py" | "sh" => ("#", true),
        "just" | "justfile" | "makefile" | "mk" | "properties" => ("#", false),
        "cjs" | "cts" | "gradle" | "js" | "kts" | "mjs" | "mts" | "ts" => ("//", true),
        "xml" => ("<!--", true),
        _ if has("gnumakefile justfile makefile", name) => ("#", false),
        _ => return None,
    };
    let lines: Vec<&str> = text.split('\n').collect();
    let is_comment = |line: &str| {
        let content = if may_be_indented {
            line.trim_start()
        } else {
            line
        };
        let words = content.strip_prefix(start);
        let words = match start {
            "<!--" => words.and_then(|words| words.trim_end().strip_suffix("-->")),
            _ => words,
        };
        words.is_some_and(is_prose)
    };
    // A text over several lines could contain what looks like a comment.
    let is_open = |line: &&str| {
        let is_odd = |quote| line.matches(quote).count() % 2 == 1;
        !is_comment(line) && (is_odd('"') || is_odd('\''))
    };
    let has_long_text = ["\"\"\"", "\'\'\'", "`", "<<", "define "]
        .iter()
        .any(|part| text.contains(part));
    if has_long_text || start != "<!--" && lines.iter().any(is_open) {
        return Some(Code {
            lines,
            packages: Node::Map(Vec::new()),
        });
    }
    let mut goes_on = false;
    // The first line can name the program, but only as the first one.
    let mut code = vec![if text.starts_with("#!") { "#!" } else { "" }];
    for line in lines {
        let is_nothing = line.trim().is_empty() || is_comment(line);
        if goes_on || !is_nothing {
            code.push(line);
        }
        goes_on = line.ends_with('\\');
    }
    let (lines, packages) = match name {
        "pom.xml" => of_maven(&code),
        "build.gradle" | "build.gradle.kts" => of_gradle(&code),
        _ => (code, Vec::new()),
    };
    Some(Code {
        lines,
        packages: Node::Map(packages),
    })
}

/// Plain words, so nothing that a tool could take for an order.
fn is_prose(comment: &str) -> bool {
    let is_plain = |c: char| c.is_alphanumeric() || " .,'()-/".contains(c);
    comment.starts_with(' ') && comment.chars().all(is_plain)
}

fn is_order(word: &str) -> bool {
    ORDERS
        .split(' ')
        .any(|order| order.eq_ignore_ascii_case(word))
}

/// The ends of lines with a comment that a tool may obey, such as `# noqa`.
pub(super) fn orders(text: &str) -> Vec<&str> {
    let order = |line: &'_ str| {
        let starts = ["#", "//", "/*", "<!--", ";"].iter();
        let start = starts.filter_map(|start| line.find(start)).min()?;
        let mut words = line[start..].split(|c: char| !c.is_alphanumeric());
        words.any(is_order).then_some(start)
    };
    text.lines()
        .filter_map(|line| Some(&line[order(line)?..]))
        .collect()
}

type Packages = Vec<(String, Node)>;

/// Lines such as `implementation("group:name:1.0")`, apart from all others.
///
/// Each keeps the number of other lines before it. In another block, or in a
/// comment, a dependency would no longer do the same.
fn of_gradle<'t>(lines: &[&'t str]) -> (Vec<&'t str>, Packages) {
    let (mut code, mut packages) = (Vec::new(), Vec::new());
    for line in lines {
        let mut parts = line.trim().splitn(3, ['"', '\'']);
        let [kind, package, end] = [(); 3].map(|()| parts.next().unwrap_or_default());
        let kind = kind.trim_end_matches([' ', '(']).to_ascii_lowercase();
        let is_name = |c: char| c.is_ascii_alphanumeric() || ".:-_".contains(c);
        let is_kind = ["api", "compileonly", "implementation", "runtimeonly"]
            .iter()
            .any(|end| kind.ends_with(end));
        let is_package = is_kind
            && kind.chars().all(|c| c.is_ascii_alphabetic())
            && package.contains(':')
            && package.chars().all(is_name)
            && matches!(end, "" | ")");
        if is_package {
            let (name, version) = match package.match_indices(':').nth(1) {
                Some((at, _)) => (&package[..at], &package[at + 1..]),
                None => (package, ""),
            };
            let name = format!("{name} {} {kind}", code.len());
            packages.push((name, Node::Text(version.into())));
        } else {
            code.push(*line);
        }
    }
    (code, packages)
}

/// Each `<dependency>` with nothing else than names and a version. One of a
/// plugin stays: it could be what runs the tests. The place counts as for Gradle.
fn of_maven<'t>(lines: &[&'t str]) -> (Vec<&'t str>, Packages) {
    let (mut code, mut packages, mut rest) = (Vec::new(), Vec::new(), lines);
    let mut is_in_plugin = false;
    while let Some((line, after)) = rest.split_first() {
        rest = after;
        is_in_plugin = is_in_plugin && !line.contains("</plugin>") || line.contains("<plugin>");
        if line.trim() == "<dependency>" && !is_in_plugin {
            let parts: Vec<_> = after.iter().map_while(|line| part(line)).collect();
            let end = after.get(parts.len()).map(|line| line.trim());
            if end == Some("</dependency>") {
                rest = &after[parts.len() + 1..];
                let (version, names): (Vec<_>, Vec<_>) =
                    parts.iter().partition(|(tag, _)| *tag == "version");
                let version = version.first().map_or("", |(_, version)| *version);
                let name = names.iter().find(|(tag, _)| *tag == "artifactId");
                let name = name.map_or("", |(_, name)| *name);
                let name = format!("{name} {} {names:?}", code.len());
                packages.push((name, Node::Text(version.into())));
                continue;
            }
        }
        code.push(*line);
    }
    (code, packages)
}

/// `<groupId>a</groupId>`, as its name and its text.
fn part(line: &str) -> Option<(&str, &str)> {
    let (tag, rest) = line.trim().strip_prefix('<')?.split_once('>')?;
    let text = rest
        .strip_suffix('>')?
        .strip_suffix(tag)?
        .strip_suffix("</")?;
    let is_known = has("groupId artifactId version scope optional", tag);
    (is_known && !text.contains(['<', '>'])).then_some((tag, text))
}

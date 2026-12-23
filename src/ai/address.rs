//! Reads an address in the way the programs do, so that the user sees where a
//! text really goes.

use reqwest::Url;

use crate::clean::clean;

/// How programs name a value that is somewhere else.
pub(super) const TEMPLATES: [&str; 3] = ["{env:", "{file:", "${"];

/// The address without a login and without what follows the path, since both
/// may hold a key. `None` if it isn't clear where it leads.
pub(super) fn shown(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || text.contains(is_odd) || has_template(text) || lacks_slash(text) {
        return None;
    }
    // On this computer.
    if text.starts_with('/') || text.starts_with("file:///") {
        return Some(text.into());
    }
    let has_scheme = text.contains("://");
    let mut url = if has_scheme {
        Url::parse(text).ok()?
    } else {
        Url::parse(&format!("https://{text}")).ok()?
    };
    let host = url.host_str()?;
    if host.is_empty() || host.contains('$') {
        return None;
    }
    url.set_username("").ok()?;
    url.set_password(None).ok()?;
    url.set_query(None);
    url.set_fragment(None);
    let text = url.as_str().trim_end_matches('/');
    let start = if has_scheme { "" } else { "https://" };
    text.strip_prefix(start).map(String::from)
}

/// Anything that the user would not see as it is. Letters of all languages are
/// fine.
fn is_odd(c: char) -> bool {
    let is_strange = !c.is_ascii() && !c.is_alphanumeric();
    c.is_whitespace() || c.is_control() || is_strange || clean(&c.to_string()).is_empty()
}

/// Whether this is `https:/host`, `//host` or the same with a backslash. Some
/// programs find a host in there, and others don't.
fn lacks_slash(text: &str) -> bool {
    let is_slash = |c| ['/', '\\'].contains(&c);
    let has_two = |text: &str| text.starts_with(is_slash) && text[1..].starts_with(is_slash);
    let after = text.split_once(':').map_or("", |(_, after)| after);
    let is_short = after.starts_with(is_slash) && !after.starts_with("//");
    text.starts_with('\\') || has_two(text) || is_short
}

pub(super) fn has_template(text: &str) -> bool {
    TEMPLATES.iter().any(|start| text.contains(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_has_no_login_in_it() {
        let cases = [
            (
                "https://me:secret@gw.example.com:8/v1/?key=x#y",
                "https://gw.example.com:8/v1",
            ),
            ("me:secret@gw.example.com/a", "gw.example.com/a"),
            ("http://localhost:11434", "http://localhost:11434"),
            ("localhost:11434", "localhost:11434"),
            ("https://a.example/@b", "https://a.example/@b"),
            (
                r"https://a.example\@b.example",
                "https://a.example/@b.example",
            ),
            ("HTTPS://A.Example", "https://a.example"),
            ("/models/small.gguf", "/models/small.gguf"),
            ("file:///plugin", "file:///plugin"),
            ("/home/zoë/socket", "/home/zoë/socket"),
        ];
        for (text, expected) in cases {
            assert_eq!(shown(text).as_deref(), Some(expected));
        }
    }

    #[test]
    fn an_address_that_is_not_clear_is_none() {
        for text in [
            "",
            "https://",
            "https:gw.example.com",
            "https:/gw.example.com",
            r"https:\\gw.example.com",
            r"https:\\gw.example.com/?a=https://b.example",
            "me:/pass@gw.example.com",
            "//gw.example.com/v1",
            r"/\gw.example.com",
            r"\\gw.example.com",
            "https://a.example/\u{202e}moc",
            "/run/\u{200b}socket",
            "https://a.example/a\u{200d}b",
            "https://a.example/a\u{fe0f}b",
            "https://a.example/\u{3164}",
            "https://${HOST}/v1",
            "https://gw.example.com/{env:PATH_OF_IT}",
            "{file:gateway.txt}",
            "$HOST",
            "https://a.example https://b.example",
            "https://a.exa\tmple",
            "see https://a.example",
            "mailto://",
        ] {
            assert_eq!(shown(text), None, "{text}");
        }
    }
}

//! The addresses of links. A program can write anything into them.

use reqwest::Url;

/// The address in the form of a browser, only with ASCII: names of hosts in
/// other letters start with `xn--`. `None` if it isn't clear or not on the web.
pub(super) fn web(text: &str) -> Option<String> {
    let (scheme, _) = text.split_once("://")?;
    let to_web = scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
    // Some programs take a backslash for a slash and find another host.
    let is_odd = |c: char| c.is_whitespace() || c.is_control() || c == '\\';
    if !to_web || text.contains(is_odd) || crate::clean::clean(text) != text {
        return None;
    }
    let url = Url::parse(text).ok()?;
    url.has_host().then(|| url.into())
}

/// Where an address of a link really leads, with the port if it is an unusual
/// one. Show this before you open it: a program can write
/// `https://your-bank.example@other.example`.
pub fn link_host(address: &str) -> Option<String> {
    let url = Url::parse(address).ok()?;
    let host = url.host_str()?;
    Some(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    })
}

#[cfg(test)]
mod tests;

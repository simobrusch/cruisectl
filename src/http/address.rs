//! Builds addresses that stay where they belong.

use reqwest::Url;

/// The address below `base` with these parts. Each becomes exactly one part of
/// the path, so `feat/x` turns into `feat%2Fx`. They can come from outside, so
/// there is no address if one of them could lead out of `base`.
pub(crate) fn address(base: &Url, parts: &[&str], query: &[(&str, &str)]) -> Option<Url> {
    if !parts.iter().all(|part| is_plain(part)) {
        return None;
    }
    let mut url = base.clone();
    url.path_segments_mut().ok()?.pop_if_empty().extend(parts);
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    Some(url)
}

/// Whether this part of a path stays where it is. Parsers of addresses treat
/// `\` like `/`, and leave out tabs and line ends, so `.\t.` is `..` for them.
fn is_plain(segment: &str) -> bool {
    let dots = segment.to_lowercase().replace("%2e", ".");
    let is_harmless = |c: char| c != '\\' && !c.is_control();
    !["", ".", ".."].contains(&dots.as_str()) && segment.chars().all(is_harmless)
}

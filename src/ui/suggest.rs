//! "Did you mean" for misspelled settings.

/// The candidate that needs the fewest changes to become `word`; the first one
/// wins a tie. Empty without candidates.
pub(super) fn closest<'a>(word: &str, candidates: impl IntoIterator<Item = &'a str>) -> &'a str {
    candidates
        .into_iter()
        .min_by_key(|candidate| distance(word, candidate))
        .unwrap_or_default()
}

/// Levenshtein distance, computed one row at a time.
pub(super) fn distance(a: &str, b: &str) -> usize {
    let first: Vec<usize> = (0..=b.chars().count()).collect();
    let last = a.chars().enumerate().fold(first, |above, (i, from)| {
        b.chars().enumerate().fold(vec![i + 1], |mut row, (j, to)| {
            let replace = above[j] + usize::from(from != to);
            row.push(replace.min(above[j + 1] + 1).min(row[j] + 1));
            row
        })
    });
    last[last.len() - 1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_counts_changes() {
        assert_eq!(distance("", "abc"), 3);
        assert_eq!(distance("abc", ""), 3);
        assert_eq!(distance("kitten", "sitting"), 3);
        assert_eq!(distance("esc", "esc"), 0);
    }

    #[test]
    fn the_closest_candidate_wins() {
        assert_eq!(closest("boar", ["log", "board"]), "board");
        assert_eq!(closest("x", []), "");
    }
}

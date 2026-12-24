//! Numbers that are the only difference between two texts.

/// Options of commands with a share of the code that has to be covered.
const LIMITS: [&str; 5] = [
    "--cov-fail-under",
    "--fail-under",
    "--fail-under-functions",
    "--fail-under-lines",
    "--fail-under-regions",
];

/// Two texts in which only one number differs.
pub(super) struct Numbers<'t> {
    pub before: &'t str,
    pub old: &'t str,
    pub new: &'t str,
    pub after: &'t str,
}

impl<'t> Numbers<'t> {
    pub fn between(was: &'t str, now: &'t str) -> Option<Self> {
        let is_part = |c: char| c.is_ascii_digit() || c == '.';
        let same = was
            .char_indices()
            .zip(now.chars())
            .find(|((_, old), new)| old != new);
        let same = same.map_or(was.len().min(now.len()), |((at, _), _)| at);
        let start = was[..same].trim_end_matches(is_part).len();
        let split = |text: &'t str| {
            let text = &text[start..];
            text.split_at(text.find(|c| !is_part(c)).unwrap_or(text.len()))
        };
        let ((old, after), (new, end)) = (split(was), split(now));
        let is_number = !old.is_empty() && !new.is_empty() && after == end;
        // `Final` in `7.4.14.Final` is a part of its own.
        let is_whole = !after.starts_with(char::is_alphanumeric) || old.ends_with('.');
        (is_number && is_whole).then_some(Self {
            before: &was[..start],
            old,
            new,
            after,
        })
    }

    /// Whether the number belongs to a share that has to be covered.
    pub fn is_limit(&self) -> bool {
        let option = self.before.strip_suffix(['=', ' ']);
        let option = option.map(|option| {
            option
                .rsplit(|c: char| c.is_whitespace() || "\"'".contains(c))
                .next()
                .unwrap_or_default()
        });
        option.is_some_and(|option| LIMITS.contains(&option)) || self.before.ends_with("<minimum>")
    }

    pub fn is_newer(&self) -> bool {
        let parts = |text: &str| {
            text.trim_end_matches('.')
                .split('.')
                .map(|part| part.parse().ok())
                .collect::<Option<Vec<u64>>>()
        };
        match (parts(self.old), parts(self.new)) {
            (Some(old), Some(new)) => old < new,
            _ => false,
        }
    }
}

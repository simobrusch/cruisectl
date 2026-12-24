//! Stories that may say the same as the new one.

use crate::domain::{Likeness, Snapshot, Story};
use crate::ui::text::clean;
use crate::ui::unsaved::is_unsaved;

const MOST: usize = 3;

/// Such as `PAY-12 Pay by invoice (To Do)`, the most similar one first.
pub(super) fn similar(title: &str, s: &Snapshot) -> Vec<String> {
    let stories = s.stories.iter().filter(|story| !is_unsaved(&story.key));
    let found = stories.map(|story| (Likeness::of(title, &story.title), story));
    let mut found: Vec<(Likeness, &Story)> = found.filter(|(like, _)| like.is_similar()).collect();
    found.sort_by(|(a, _), (b, _)| b.score().total_cmp(&a.score()));
    let found = found.into_iter().take(MOST).map(|(_, story)| {
        let (key, status) = (&story.key.0, &story.status.name);
        clean(&format!("{key} {} ({status})", story.title))
    });
    found.collect()
}

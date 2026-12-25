//! What a sprint is called where the user chooses one, or decides about one.

use crate::domain::Sprint;
use crate::ui::text::{clean, fit};

/// Columns for a name, so that what tells it apart from another one still fits
/// behind it.
const NAME: usize = 30;
pub const BACKLOG: &str = "Backlog";
/// The same where the open stories of a sprint go.
pub const THE_BACKLOG: &str = "The backlog";
/// Behind the name of an active one, in the form for a new story.
pub const ACTIVE: &str = "(active)";

/// The name as it is shown. Nobody sees which spaces are in it, or at its ends.
pub fn short(name: &str) -> String {
    let name = clean(name);
    let words: Vec<&str> = name.split_whitespace().collect();
    fit(&words.join(" "), NAME)
}

/// The ID in Jira, if something else on the board looks the same by its name.
/// Sprints of two teams on one board often do, and they can agree in all numbers
/// as well.
pub fn id_if_needed(sprints: &[Sprint], id: u64, name: &str) -> Option<String> {
    let name = short(name);
    let others = sprints.iter().filter(|other| other.id != id);
    let is_needed = is_like_ours(&name) || others.map(|x| short(&x.name)).any(|x| x == name);
    is_needed.then(|| format!("ID {id}"))
}

/// Whether the name reads like an entry of another sprint or of the backlog.
fn is_like_ours(name: &str) -> bool {
    let mut words = name.rsplit(' ');
    let last = words.next().unwrap_or_default();
    let is_number = last.chars().all(|c| c.is_ascii_digit());
    let has_id = is_number && words.next() == Some("ID");
    has_id || last == ACTIVE || [BACKLOG, THE_BACKLOG].contains(&name)
}

/// An entry of a list or the title of a box, about the sprint with this ID.
pub fn with_id(text: String, id: Option<&str>) -> String {
    match id {
        Some(id) => format!("{text}  {id}"),
        None => text,
    }
}

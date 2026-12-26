//! What a sprint is called where the user chooses one, decides about one, or reads
//! what became of a story.

use super::Sprint;
use crate::clean::clean;
use crate::columns::fit;

/// Columns for a name, so that what tells it apart from another one still fits
/// behind it.
const NAME: usize = 30;
/// The list of the stories without a sprint.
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
    id_among(sprints.iter().map(|x| (x.id, &*x.name)), id, name)
}

/// The same with the IDs and names of all sprints.
fn id_among<'a>(
    all: impl IntoIterator<Item = (u64, &'a str)>,
    id: u64,
    name: &str,
) -> Option<String> {
    let name = short(name);
    let mut others = all.into_iter().filter(|(other, _)| *other != id);
    let is_needed = is_like_ours(&name) || others.any(|(_, other)| short(other) == name);
    is_needed.then(|| format!("ID {id}"))
}

/// The sprint within a sentence, with its ID in brackets if that is needed.
pub fn called(sprints: &[Sprint], id: u64, name: &str) -> String {
    in_text(name, id_if_needed(sprints, id, name).as_deref())
}

/// The same where there is only one row for it, so that the ID isn't cut off.
pub fn called_in_a_row(sprints: &[Sprint], id: u64, name: &str) -> String {
    match id_if_needed(sprints, id, name) {
        Some(id) => in_text(&short(name), Some(&id)),
        None => clean(name),
    }
}

/// The same with the IDs and names of all sprints.
pub fn called_among<'a>(
    all: impl IntoIterator<Item = (u64, &'a str)>,
    id: u64,
    name: &str,
) -> String {
    in_text(name, id_among(all, id, name).as_deref())
}

/// A name within a sentence. `id` is from [`id_if_needed`].
pub fn in_text(name: &str, id: Option<&str>) -> String {
    match id {
        Some(id) => format!("{name} ({id})"),
        None => name.into(),
    }
}

/// Whether the name reads like another sprint with its ID, or like the backlog. A
/// sentence calls that "the backlog".
fn is_like_ours(name: &str) -> bool {
    let mut words = name.rsplit(' ');
    let last = words.next().unwrap_or_default();
    let number = last.trim_end_matches(')');
    let is_number = number.chars().all(|c| c.is_ascii_digit());
    let has_id = is_number && matches!(words.next(), Some("ID" | "(ID"));
    let is_backlog = [BACKLOG, THE_BACKLOG]
        .iter()
        .any(|x| x.eq_ignore_ascii_case(name));
    has_id || last == ACTIVE || is_backlog
}

/// An entry of a list or the title of a box, about the sprint with this ID.
pub fn with_id(text: String, id: Option<&str>) -> String {
    match id {
        Some(id) => format!("{text}  {id}"),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::samples;

    fn names(names: &[&str]) -> Vec<String> {
        let sprint = |(id, name): (u64, &&str)| Sprint {
            id,
            name: (*name).into(),
            ..samples::sprint()
        };
        let sprints: Vec<Sprint> = (1..).zip(names).map(sprint).collect();
        let named = sprints.iter().map(|x| called(&sprints, x.id, &x.name));
        named.collect()
    }

    #[test]
    fn a_sentence_has_the_id_only_if_the_name_is_not_enough() {
        assert_eq!(names(&["One", "Same", "one"]), ["One", "Same", "one"]);
        assert_eq!(
            names(&["Same", "One", " Same\u{200b}"]),
            ["Same (ID 1)", "One", " Same\u{200b} (ID 3)"]
        );
    }

    #[test]
    fn in_a_single_row_a_long_name_is_cut_and_never_the_id() {
        let name = "A name that is longer than any list is wide";
        let sprint = |id| Sprint {
            id,
            name: name.into(),
            ..samples::sprint()
        };
        let two = [sprint(1), sprint(2)];
        let short = "A name that is longer than an… (ID 2)";
        assert_eq!(called_in_a_row(&two, 2, name), short);
        assert_eq!(called_in_a_row(&two[1..], 2, name), name);
        assert_eq!(called_in_a_row(&[], 2, "O\u{202e}ne"), "One");
    }

    #[test]
    fn no_sprint_can_pass_for_another_one_or_for_the_backlog() {
        for name in [
            "Same (ID 2)",
            "Same ID 2",
            "Backlog",
            "backlog",
            "the backlog",
            "The backlog",
            "One (active)",
        ] {
            assert_eq!(names(&[name]), [format!("{name} (ID 1)")]);
        }
        for name in ["Sprint 2", "Sprint (2)", "The backlog 2", "New ID card"] {
            assert_eq!(names(&[name]), [name]);
        }
    }
}

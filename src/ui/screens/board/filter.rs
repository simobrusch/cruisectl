//! Which cards the text after `/` leaves on the board.

use crate::domain::{Person, Story};
use crate::ui::text::clean;
use crate::ui::unsaved::filter_text;

/// Before the name of a person, or before `me`.
const PERSON: char = '@';
const ME: &str = "me";

pub(super) struct Filter<'a> {
    me: &'a Person,
    /// One of them has to own the story, if there are any.
    people: Vec<String>,
    /// The other words, in lowercase.
    text: String,
}

impl<'a> Filter<'a> {
    pub fn new(filter: &str, me: &'a Person) -> Self {
        let filter = filter.to_lowercase();
        if !filter.contains(PERSON) {
            let people = Vec::new();
            return Self {
                me,
                people,
                text: filter,
            };
        }
        let words = filter.split_whitespace();
        let (people, text): (Vec<&str>, Vec<&str>) = words.partition(|x| x.starts_with(PERSON));
        let people = people.into_iter().map(|word| word.replacen(PERSON, "", 1));
        Self {
            me,
            // Behind a lone sign, the name is not typed yet.
            people: people.filter(|name| !name.is_empty()).collect(),
            text: text.join(" "),
        }
    }

    pub fn matches(&self, story: &Story) -> bool {
        let owner = story.assignee.as_ref();
        let is_theirs = self.people.is_empty()
            || owner.is_some_and(|owner| self.people.iter().any(|name| self.is_named(owner, name)));
        is_theirs && self.has_text(story)
    }

    fn is_named(&self, owner: &Person, name: &str) -> bool {
        if name == ME {
            return owner.id == self.me.id;
        }
        clean(&owner.name).to_lowercase().contains(name)
    }

    /// Whether the key, title or person contains the text.
    fn has_text(&self, story: &Story) -> bool {
        let person = story.assignee.as_ref().map(|person| &*person.name);
        [Some(filter_text(&story.key)), Some(&story.title), person]
            .into_iter()
            .flatten()
            .any(|text| clean(text).to_lowercase().contains(&self.text))
    }
}

//! What a change is called, in the title of its pull request and in its commits.

use super::private::{StoryNames, repeats_story, without_story};
use super::title::{TitleStory, title};

/// If the agent gives no name of its own.
const NAMELESS: &str = "Change by an agent";

#[derive(Clone, Copy)]
pub struct Naming<'a> {
    pub story: TitleStory<'a>,
    /// The host of Jira.
    pub site: Option<&'a str>,
    /// Whether the story may be told. A public repository tells it to everybody.
    pub tells_story: bool,
    /// The title that the agent gives its change.
    pub said: Option<&'a str>,
    /// The setting and the last titles, as for [`title`].
    pub pattern: Option<&'a str>,
    pub habit: &'a [String],
}

/// The name has the title of the story, or else nothing of the story at all.
pub fn name(naming: &Naming<'_>) -> String {
    let story = naming.story;
    if naming.tells_story {
        return title(story, naming.pattern, naming.habit);
    }
    let names = StoryNames {
        key: story.key,
        title: story.title,
        site: naming.site,
    };
    let own = naming.said.filter(|said| !repeats_story(said, &names));
    let own = own.map(|said| without_key(&without_story(said, &names), story.key));
    let own = own.filter(|said| said.contains(char::is_alphanumeric));
    let own = TitleStory {
        key: "",
        title: own.as_deref().unwrap_or(NAMELESS),
        kind: story.kind,
    };
    let pattern = naming.pattern.map(keyless);
    title(own, pattern.as_deref(), naming.habit)
}

/// The setting without the key and the signs around it.
fn keyless(pattern: &str) -> String {
    let rest = without_key(pattern, "{key}");
    if rest.contains("{title}") {
        rest
    } else {
        format!("{rest} {{title}}")
    }
}

fn without_key(text: &str, key: &str) -> String {
    let forms = [
        format!("({key})"),
        format!("[{key}]"),
        format!("{key}:"),
        key.to_string(),
    ];
    let mut text = text.to_string();
    for form in forms {
        while let Some(at) = find(&text, &form) {
            text.replace_range(at..at + form.len(), "");
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Not a part of a longer key, such as `PAY-1` in `PAY-12`.
fn find(text: &str, form: &str) -> Option<usize> {
    if form.is_empty() {
        return None;
    }
    let small = text.to_ascii_lowercase();
    let form = form.to_ascii_lowercase();
    let mut found = small.match_indices(&form);
    let found = found.find(|(at, form)| {
        let is_part = |c: char| c.is_ascii_alphanumeric();
        let ends_open = form.ends_with(is_part);
        let starts_open = form.starts_with(is_part);
        let goes_on = ends_open && small[at + form.len()..].starts_with(is_part);
        let has_begun = starts_open && small[..*at].ends_with(is_part);
        !(goes_on || has_begun)
    });
    found.map(|(at, _)| at)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMING: Naming<'_> = Naming {
        story: TitleStory {
            key: "PAY-1",
            title: "Pay by card for Contoso",
            kind: "Story",
        },
        site: Some("shop.atlassian.net"),
        tells_story: false,
        said: Some("Add a form for cards"),
        pattern: None,
        habit: &[],
    };

    fn conventional() -> Vec<String> {
        vec!["feat: a card".to_string(); 10]
    }

    #[test]
    fn where_the_story_may_be_told_it_names_the_change() {
        let naming = Naming {
            tells_story: true,
            ..NAMING
        };
        assert_eq!(name(&naming), "PAY-1 Pay by card for Contoso");
    }

    #[test]
    fn a_public_name_has_nothing_of_the_story() {
        assert_eq!(name(&NAMING), "Add a form for cards");
        for said in [
            None,
            Some(" \u{200b}"),
            Some("Pay by card for contoso"),
            Some("feat: Pay by card, for Contoso (PAY-1)"),
            Some("PAY-1"),
        ] {
            let naming = Naming { said, ..NAMING };
            assert_eq!(name(&naming), "Change by an agent", "{said:?}");
        }
        for (said, expected) in [
            ("[PAY-1] Add a form", "Add a form"),
            ("pay-1: Add a form", "Add a form"),
            ("Add PAY-12 (PAY-1)", "Add PAY-12"),
            (
                "See https://shop.atlassian.net/browse/PAY-1",
                "See (hidden)",
            ),
        ] {
            let naming = Naming {
                said: Some(said),
                ..NAMING
            };
            assert_eq!(name(&naming), expected);
        }
    }

    #[test]
    fn a_public_name_still_follows_the_rules_of_the_repo() {
        let habit = conventional();
        let naming = Naming {
            habit: &habit,
            ..NAMING
        };
        assert_eq!(name(&naming), "feat: add a form for cards");
        let naming = Naming {
            said: Some("fix(form): Round totals"),
            ..naming
        };
        assert_eq!(name(&naming), "fix(form): round totals");
        for (pattern, expected) in [
            ("{type}: {title} ({key})", "feat: add a form for cards"),
            ("[{key}] {title}", "Add a form for cards"),
            ("{key}: {title}", "Add a form for cards"),
            ("{key}", "Add a form for cards"),
        ] {
            let naming = Naming {
                pattern: Some(pattern),
                ..NAMING
            };
            assert_eq!(name(&naming), expected, "{pattern}");
        }
    }

    /// It becomes the message of a commit too.
    #[test]
    fn a_name_of_an_agent_does_nothing() {
        let naming = Naming {
            said: Some("Fixes #12 for @anna [skip ci]\nin /home/alex/a"),
            ..NAMING
        };
        assert_eq!(name(&naming), "Fixes # 12 for @ anna (skip ci) in ~/a");
    }
}

//! What a change is called, in the title of its pull request and in its commits.

use super::keyless::{pattern_without_key, title_without_key};
use super::private::Private;
use super::title::{TitleStory, title};

/// If the agent gives no name of its own.
const NAMELESS: &str = "Change by an agent";

#[derive(Clone, Copy)]
pub struct Naming<'a> {
    pub story: TitleStory<'a>,
    /// Where the story may be told, the change has its title. A public repository tells it to
    /// everybody.
    pub private: &'a Private<'a>,
    /// The title that the agent gives its change.
    pub said: Option<&'a str>,
    /// The setting and the last titles, as for [`title`].
    pub pattern: Option<&'a str>,
    pub habit: &'a [String],
}

/// The name has the title of the story, or else nothing of the story at all.
///
/// What is private is taken out first, since [`title`] changes and cuts words, and nobody
/// would find it afterwards.
pub fn name(naming: &Naming<'_>) -> String {
    let (story, private) = (naming.story, naming.private);
    if private.story.is_none() {
        let own = private.taken_out(story.title);
        let story = TitleStory {
            title: &own,
            ..story
        };
        return title(story, naming.pattern, naming.habit);
    }
    let pattern = naming.pattern.and_then(pattern_without_key);
    let called = |title_of_change: &str| {
        let own = TitleStory {
            key: "",
            title: title_of_change,
            kind: story.kind,
        };
        title(own, pattern.as_deref(), naming.habit)
    };
    let nameless = called(NAMELESS);
    let own = naming.said.filter(|said| !private.is_title_of_story(said));
    let own = own.map(|said| title_without_key(&private.taken_out(said), story.key));
    let own = own.filter(|said| said.contains(char::is_alphanumeric) && !said.ends_with(':'));
    let own = own.map(|said| called(&said));
    // The setting can have such words too, and the user wants those.
    let own = own.filter(|own| private.count_in(own) <= private.count_in(&nameless));
    own.unwrap_or(nameless)
}

#[cfg(test)]
mod tests {
    use super::super::private::{StoryNames, nothing_private};
    use super::*;

    const SAID: Option<&str> = Some("Add a form for cards");

    /// The name of a change for a story in a public repo.
    fn named(said: Option<&str>, pattern: Option<&str>, habit: &[String]) -> String {
        let titles = ["Pay by card for Contoso".to_string()];
        let story = StoryNames {
            titles: &titles,
            texts: &[],
            site: Some("shop.atlassian.net"),
        };
        let private = Private {
            story: Some(story),
            ..nothing_private()
        };
        name(&Naming {
            story: story_with(&titles[0]),
            private: &private,
            said,
            pattern,
            habit,
        })
    }

    fn story_with(title: &str) -> TitleStory<'_> {
        TitleStory {
            key: "PAY-1",
            title,
            kind: "Story",
        }
    }

    fn conventional() -> Vec<String> {
        vec!["feat: a card".to_string(); 10]
    }

    #[test]
    fn where_the_story_may_be_told_it_names_the_change() {
        let name = name(&Naming {
            story: story_with("Pay by card for Contoso"),
            private: &nothing_private(),
            said: SAID,
            pattern: None,
            habit: &[],
        });
        assert_eq!(name, "PAY-1 Pay by card for Contoso");
    }

    #[test]
    fn a_public_name_has_nothing_of_the_story() {
        assert_eq!(named(SAID, None, &[]), "Add a form for cards");
        for said in [
            None,
            Some(" \u{200b}"),
            Some("Pay by card for contoso"),
            Some("feat: Pay by card, for Contoso (PAY-1)"),
            Some("PAY-1"),
            Some("feat: PAY-1"),
            Some("See shop%2Eatlassian%2Enet"),
        ] {
            let name = named(said, None, &[]);
            assert_eq!(name, "Change by an agent", "{said:?}");
        }
        for (said, expected) in [
            ("[PAY-1] Add a form", "Add a form"),
            ("pay-1: Add a form", "Add a form"),
            ("Add PAY-12 (PAY-1)", "Add PAY-12"),
            ("Add a form (PAY-1), again", "Add a form, again"),
            ("Add a form - PAY-1", "Add a form"),
            ("feat: PAY-1 add a form", "feat: add a form"),
            ("feat(PAY-1): add a form", "feat: add a form"),
            ("Fix PAY-1's form", "Fix the story's form"),
            ("Add a form for PAY-1", "Add a form for the story"),
            (
                "See https://shop.atlassian.net/browse/PAY-1",
                "See (hidden)",
            ),
        ] {
            let name = named(Some(said), None, &[]);
            assert_eq!(name, expected);
        }
    }

    #[test]
    fn a_public_name_still_follows_the_rules_of_the_repo() {
        let habit = conventional();
        for (said, expected) in [
            ("Add a form for cards", "feat: add a form for cards"),
            ("fix(form): Round totals", "fix(form): round totals"),
        ] {
            assert_eq!(named(Some(said), None, &habit), expected);
        }
        for (pattern, expected) in [
            ("{type}: {title} ({key})", "feat: add a form for cards"),
            ("[{key}] {title}", "Add a form for cards"),
            ("{key}: {title}", "Add a form for cards"),
            ("{key}", "Add a form for cards"),
            ("{type}({key}): {title}", "feat: add a form for cards"),
            // What stood between the key and the rest goes with it.
            ("{key} - {title}", "Add a form for cards"),
            ("{key} | {title}", "Add a form for cards"),
            ("{key}/{title}", "Add a form for cards"),
            ("<{key}> {title}", "Add a form for cards"),
            ("{title} #{key}", "Add a form for cards"),
            ("{title} - {key}", "Add a form for cards"),
            ("{title}, {key}.", "Add a form for cards"),
            ("{type}/{key}: {title}", "feat: add a form for cards"),
            ("{type}: {key} - {title}", "feat: add a form for cards"),
            ("{type} [{key}] {title}", "feat Add a form for cards"),
            // Nobody can tell what this should be without its key.
            ("{title} (see {key})", "Add a form for cards"),
            ("{type} - {key} / {title}", "Add a form for cards"),
        ] {
            let name = named(SAID, Some(pattern), &[]);
            assert_eq!(name, expected, "{pattern}");
        }
    }

    /// It becomes the message of a commit too.
    #[test]
    fn a_name_of_an_agent_does_nothing() {
        let said = "Fixes #12 for @anna [skip ci]\nin /home/alex/a";
        let name = named(Some(said), None, &[]);
        assert_eq!(name, "Fixes # 12 for @ anna (skip ci) in ~/a");
    }
}

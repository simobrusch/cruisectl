use super::*;
use crate::domain::fixtures::{key, pr, pr_id};

fn stories(keys: &[&str]) -> HashSet<StoryKey> {
    keys.iter().map(|name| key(name)).collect()
}

/// With PAY-1, PAY-2 and PAY-3 in Jira.
fn linked(branch: &str, title: &str, body: &str) -> (Link, Option<StoryKey>, Vec<StoryKey>) {
    let known = stories(&["PAY-1", "PAY-2", "PAY-3"]);
    link(&mentions(branch, title, body), &known, None)
}

fn to(link: Link, story: &str, also: &[&str]) -> (Link, Option<StoryKey>, Vec<StoryKey>) {
    (
        link,
        Some(key(story)),
        also.iter().map(|x| key(x)).collect(),
    )
}

const NOTHING: (Link, Option<StoryKey>, Vec<StoryKey>) = (Link::None, None, Vec::new());

#[test]
fn utf_8_is_no_story() {
    let title = "Read UTF-8 and SHA-256, see CVE-2024";
    assert_eq!(linked("fix/utf-8", title, "ISO-8601"), NOTHING);
    let link = linked("fix/utf-8", "UTF-8 for PAY-2", "");
    assert_eq!(link, to(Link::Title, "PAY-2", &[]));
}

/// The project alone proves nothing.
#[test]
fn a_story_that_jira_does_not_have_is_none() {
    assert_eq!(linked("pay-99-card", "", ""), NOTHING);
    assert_eq!(
        linked("pay-99-card", "PAY-1", ""),
        to(Link::Title, "PAY-1", &[])
    );
}

#[test]
fn the_branch_wins_over_the_title() {
    let link = linked("feat/pay-2-card", "PAY-1: pay by card", "Needs PAY-3");
    assert_eq!(link, to(Link::Branch, "PAY-2", &["PAY-1", "PAY-3"]));
}

#[test]
fn a_key_in_the_text_alone_is_a_guess() {
    let link = linked("feat/card", "Pay by card", "Like PAY-3 and PAY-1.");
    assert_eq!(link, to(Link::Guess, "PAY-3", &["PAY-1"]));
}

#[test]
fn of_several_keys_in_one_place_the_first_one_counts() {
    let link = linked("feat/pay-3-pay-1", "PAY-3", "PAY-3 PAY-1");
    assert_eq!(link, to(Link::Branch, "PAY-3", &["PAY-1"]));
}

#[test]
fn what_the_user_said_wins_over_all_others() {
    let known = stories(&["PAY-1", "PAY-2"]);
    let texts = mentions("pay-1", "PAY-2", "");
    let manual = Some(key("PAY-2"));
    let link_to = link(&texts, &known, Some(&manual));
    assert_eq!(link_to, to(Link::Manual, "PAY-2", &["PAY-1"]));

    let none = link(&texts, &known, Some(&None));
    assert_eq!(none, (Link::Manual, None, vec![key("PAY-1"), key("PAY-2")]));
}

/// The story may have left the board, or Jira wasn't read yet.
#[test]
fn a_link_of_the_user_needs_no_story_on_the_board() {
    let manual = Some(key("PAY-9"));
    let link = link(&[], &HashSet::new(), Some(&manual));
    assert_eq!(link, to(Link::Manual, "PAY-9", &[]));
}

/// As it comes from GitHub: `also` has the keys of all its texts.
fn from_github(number: u32, branch: &str, all: &[&str]) -> Pr {
    Pr {
        branch: branch.into(),
        also: all.iter().map(|name| key(name)).collect(),
        ..pr(number)
    }
}

#[test]
fn the_keys_of_the_text_are_those_that_no_other_place_has() {
    let known = stories(&["PAY-1", "PAY-2"]);
    let links = Links::default();

    let guess = from_github(1, "feat/card", &["UTF-8", "PAY-1"]);
    let linked = links.linked(guess, &known);
    assert_eq!(
        (linked.link, linked.story),
        (Link::Guess, Some(key("PAY-1")))
    );
    assert_eq!(linked.also, []);

    let sure = from_github(1, "pay-2-card", &["PAY-2", "PAY-1"]);
    let linked = links.linked(sure, &known);
    assert_eq!(
        (linked.link, linked.story),
        (Link::Branch, Some(key("PAY-2")))
    );
    assert_eq!(linked.also, [key("PAY-1")]);
}

/// Names of accounts can look like a key.
#[test]
fn the_owner_of_a_fork_names_no_story() {
    let pr = from_github(7, "pay-7:PAY-142-retry", &["PAY-142"]);
    let pr = Links::default().linked(pr, &stories(&["PAY-7", "PAY-142"]));
    let expected = to(Link::Branch, "PAY-142", &[]);
    assert_eq!((pr.link, pr.story, pr.also), expected);
}

#[test]
fn a_fork_with_the_same_branch_is_another_pr() {
    let known = stories(&["PAY-1", "PAY-2"]);
    let mut links = Links::default();
    links.load([PrLink {
        pr: pr_id(1),
        story: Some(key("PAY-2")),
    }]);
    let story = |number| {
        let pr = from_github(number, "pay-1-card", &["PAY-1"]);
        links.linked(pr, &known).story
    };

    assert_eq!(story(1), Some(key("PAY-2")));
    assert_eq!(story(2), Some(key("PAY-1")));
}

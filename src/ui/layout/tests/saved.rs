use super::*;
use crate::domain::{PrId, StoryKey};

fn everything() -> Tabs {
    let session = Shows::Session(Uuid::from_u128(1));
    let story = Shows::Item(ItemRef::Story(StoryKey("PAY-1".into())));
    let tabs = Tabs::new("work", Shows::Page(ScreenId::Board));
    let tabs = tabs.split(Flow::Row, session).expect("room");
    let tabs = tabs.split(Flow::Column, story).expect("room");
    let tabs = tabs.change(|tab| tab.resize(space(90, 20), Flow::Row, 7).zoom());
    let shell = Shows::Shell(Uuid::from_u128(2));
    tabs.open("", shell).expect("room").go_to(0)
}

const EVERYTHING: &str = concat!(
    r#"{"version":1,"next_pane":4,"current":0,"tabs":["#,
    r#"{"name":"work","focused":2,"used":[1,0],"zoomed":true,"root":{"row":["#,
    r#"{"weight":51,"node":{"column":["#,
    r#"{"weight":1,"node":{"pane":{"id":2,"shows":{"item":{"Story":"PAY-1"}}}}},"#,
    r#"{"weight":1,"node":{"pane":{"id":1,"shows":"#,
    r#"{"session":"00000000-0000-0000-0000-000000000001"}}}}]}},"#,
    r#"{"weight":38,"node":{"pane":{"id":0,"shows":{"page":"board"}}}}]}},"#,
    r#"{"name":"","focused":3,"used":[],"zoomed":false,"root":"#,
    r#"{"pane":{"id":3,"shows":{"shell":"00000000-0000-0000-0000-000000000002"}}}}]}"#,
);

fn loaded(text: &str) -> Tabs {
    let (tabs, error) = Tabs::from_json(text);
    assert_eq!(error, None);
    tabs
}

fn refused(text: &str) -> Option<LoadError> {
    let (tabs, error) = Tabs::from_json(text);
    assert_eq!(tabs, Tabs::default());
    assert_eq!(tabs.current().root().count(), 1);
    error
}

/// Arrangements that people have saved must stay readable: a change here needs
/// a new version.
#[test]
fn the_saved_text_is_known() {
    assert_eq!(everything().to_json(), EVERYTHING);
}

#[test]
fn an_arrangement_comes_back_as_it_was() {
    assert_eq!(loaded(EVERYTHING), everything());
}

#[test]
fn every_page_and_item_comes_back() {
    use ScreenId::{Agents, Backlog, Board, Log, Pipelines, Work};
    let pages = [Work, Board, Backlog, Pipelines, Agents, Log];
    let pr = PrId {
        repo: "payments".into(),
        number: 7,
    };
    let items = [ItemRef::Pr(pr), ItemRef::Run(9)];
    let pages = pages.into_iter().map(Shows::Page);
    for shows in pages.chain(items.into_iter().map(Shows::Item)) {
        let tabs = Tabs::new("", shows);
        assert_eq!(loaded(&tabs.to_json()), tabs);
    }
}

#[test]
fn a_newer_version_is_named_even_if_nothing_else_is_known() {
    let newer = r#"{"version":2,"windows":[]}"#;
    assert_eq!(refused(newer), Some(LoadError::Newer));
    let text = LoadError::Newer.to_string();
    assert!(text.contains("newer cruisectl"), "{text}");
}

#[test]
fn damaged_text_gives_a_single_pane() {
    for end in 0..EVERYTHING.len() {
        assert_eq!(refused(&EVERYTHING[..end]), Some(LoadError::Damaged));
    }
    for (good, bad) in [
        (r#""version":1"#, r#""version":0"#),
        (r#""current":0"#, r#""current":2"#),
        (r#""next_pane":4"#, r#""next_pane":3"#),
        (r#""next_pane":4"#, r#""next_pane":18446744073709551615"#),
        (r#""weight":51"#, r#""weight":0"#),
        (r#""weight":51"#, r#""weight":-1"#),
        (r#""weight":51"#, r#""weight":4294967296"#),
        // Two rows inside each other, a pane twice, and also in two tabs.
        ("column", "row"),
        (r#""id":1"#, r#""id":2"#),
        (r#""id":1"#, r#""id":3"#),
        (r#""focused":2"#, r#""focused":3"#),
        (r#""used":[1,0]"#, r#""used":[2,0]"#),
        (r#""used":[1,0]"#, r#""used":[3,0]"#),
        (r#""used":[1,0]"#, r#""used":[1,1]"#),
        (r#""page":"board""#, r#""page":"garden""#),
    ] {
        let text = EVERYTHING.replacen(good, bad, 1);
        assert_ne!(text, EVERYTHING, "{good}");
        assert_eq!(refused(&text), Some(LoadError::Damaged), "{bad}");
    }
    let one = Tabs::default().to_json();
    let zoomed = one.replace(r#""zoomed":false"#, r#""zoomed":true"#);
    assert_eq!(refused(&zoomed), Some(LoadError::Damaged));
}

#[test]
fn what_was_saved_at_the_limit_of_the_numbers_can_be_read_again() {
    let limit = crate::ui::layout::tabs::MAX_NEXT_PANE;
    let at = |next: u64| EVERYTHING.replace(r#""next_pane":4"#, &format!(r#""next_pane":{next}"#));
    let tabs = loaded(&at(limit - 1));
    let tabs = tabs.open("", Shows::Page(ScreenId::Log)).expect("room");
    assert_eq!(loaded(&tabs.to_json()), tabs);
    assert_eq!(tabs.open("", Shows::Page(ScreenId::Log)), None);
    assert_eq!(refused(&at(limit + 1)), Some(LoadError::Damaged));
}

#[test]
fn a_split_needs_two_children_and_the_tabs_a_tab() {
    let pane = r#"{"weight":1,"node":{"pane":{"id":0,"shows":{"page":"work"}}}}"#;
    let tab = |root: &str| {
        format!(
            r#"{{"version":1,"next_pane":1,"current":0,"tabs":[{{"name":"","focused":0,"used":[],"zoomed":false,"root":{root}}}]}}"#
        )
    };
    for root in [
        r#"{"row":[]}"#.to_string(),
        format!(r#"{{"row":[{pane}]}}"#),
    ] {
        assert_eq!(refused(&tab(&root)), Some(LoadError::Damaged));
    }
    let none = r#"{"version":1,"next_pane":1,"current":0,"tabs":[]}"#;
    assert_eq!(refused(none), Some(LoadError::Damaged));
}

fn nested_splits(depth: usize) -> String {
    let start = r#"{"pane":{"id":0,"shows":{"page":"work"}}}"#.to_string();
    let root = (1..=depth).fold(start, |inner, id| {
        let flow = ["row", "column"][id % 2];
        let pane = format!(r#"{{"pane":{{"id":{id},"shows":{{"page":"work"}}}}}}"#);
        format!(r#"{{"{flow}":[{{"weight":1,"node":{inner}}},{{"weight":1,"node":{pane}}}]}}"#)
    });
    let next = depth + 1;
    format!(
        r#"{{"version":1,"next_pane":{next},"current":0,"tabs":[{{"name":"","focused":0,"used":[],"zoomed":false,"root":{root}}}]}}"#
    )
}

#[test]
fn too_deep_is_refused_without_a_crash() {
    let deepest = loaded(&nested_splits(MAX_DEPTH));
    assert_eq!(deepest.current().root().depth(), MAX_DEPTH);
    assert_eq!(loaded(&deepest.to_json()), deepest);
    for depth in [MAX_DEPTH + 1, 200] {
        assert_eq!(refused(&nested_splits(depth)), Some(LoadError::Damaged));
    }
    let start = r#"{"version":1,"next_pane":1,"current":0,"tabs":[{"root":"#;
    let endless = start.to_string() + &r#"{"row":[{"weight":1,"node":"#.repeat(1_000_000);
    assert_eq!(refused(&endless), Some(LoadError::Damaged));
}

#[test]
fn too_many_panes_are_refused() {
    let pane =
        |id| format!(r#"{{"weight":1,"node":{{"pane":{{"id":{id},"shows":{{"page":"work"}}}}}}}}"#);
    let text = |count: usize| {
        let children = (0..count).map(pane).collect::<Vec<_>>().join(",");
        format!(
            r#"{{"version":1,"next_pane":{count},"current":0,"tabs":[{{"name":"","focused":0,"used":[],"zoomed":false,"root":{{"row":[{children}]}}}}]}}"#
        )
    };
    assert_eq!(loaded(&text(MAX_PANES)).current().root().count(), MAX_PANES);
    assert_eq!(refused(&text(MAX_PANES + 1)), Some(LoadError::Damaged));
}

//! `o` opens the page of a story.

use cruisectl::domain::StoryDetails;
use cruisectl::ui::app::Effect;

use super::detail_support::*;
use super::reading::*;
use super::support::*;

const SITE: &str = "shop.example";
const PAGE: &str = "https://shop.example/browse/PAY-142";

fn on_site(mut ui: Ui) -> Ui {
    ui.app = ui.app.with_site(Some(SITE.into()));
    ui
}

fn at(url: &str) -> Ui {
    on_site(reading(StoryDetails {
        url: url.into(),
        ..whole(142)
    }))
}

#[test]
fn only_addresses_of_the_site_are_opened() {
    for good in [
        PAGE,
        "https://SHOP.example/browse/PAY-142",
        "https://shop.example:443/browse/PAY-142",
    ] {
        let mut ui = at(good);
        assert_eq!(ui.keys("o"), [Effect::Browse(PAGE.into())], "{good}");
        assert_eq!(ui.bottom(), " Opening PAY-142 in the browser.");
    }
    for bad in [
        "http://shop.example/browse/PAY-142",
        "https://evil.example/browse/PAY-142",
        "https://shop.example.evil.example/",
        "https://evil.example/https://shop.example/",
        "https://shop.example@evil.example/",
        "https://me:secret@shop.example/",
        "https://shop.example:8443/",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "https://shop.example/a\nb",
        "https://shop.example/\u{1b}[31m",
        " https://shop.example/",
        "--version",
        "shop.example/browse/PAY-142",
        "",
    ] {
        let mut ui = at(bad);
        assert_eq!(ui.keys("o"), [], "{bad:?}");
        let text = " The page of PAY-142 isn't on shop.example, so it wasn't opened.";
        assert_eq!(ui.bottom(), text, "{bad:?}");
    }
}

#[test]
fn a_story_that_did_not_load_can_still_be_opened() {
    let mut ui = on_site(loading(142));
    assert_eq!(ui.keys("1o"), [Effect::Browse(PAGE.into())]);
    answer(&mut ui, 1, 142, Err("You're offline."));
    assert_eq!(ui.keys("o"), [Effect::Browse(PAGE.into())]);
}

#[test]
fn without_a_page_it_says_why() {
    let mut demo = reading(whole(142));
    demo.app = demo.app.for_demo(true);
    assert_eq!(demo.keys("o"), []);
    assert_eq!(demo.bottom(), " The stories of the demo have no page.");

    let mut ui = reading(whole(142));
    assert_eq!(ui.keys("o"), []);
    assert_eq!(ui.bottom(), " No connection to Jira yet.");

    let mut run = on_site(detail(snapshot(), cruisectl::domain::ItemRef::Run(2)));
    assert_eq!(run.keys("o"), []);
    assert_eq!(
        run.bottom(),
        " Only stories and pull requests can be opened so far."
    );
}

/// The longest name that is likely, so that 80 columns are only just enough.
fn long_page() -> String {
    let site = "a-company-with-a-name-of-forty-letters-x";
    format!("https://{site}.atlassian.net/browse/PAY-142")
}

/// The rows of the box, without its first and its last one.
fn in_the_box(ui: &Ui) -> Vec<String> {
    let text = ui.text();
    let mut rows = text.lines().map(str::trim);
    rows.find(|row| row.contains("No browser could be started"));
    let rows = rows.take_while(|row| !row.starts_with('─'));
    rows.map(Into::into).collect()
}

#[test]
fn without_a_browser_the_whole_address_is_there_to_copy() {
    let page = long_page();
    let mut ui = at(PAGE);
    ui.size = (80, 24);
    ui.keys("o");

    ui.app.on_no_browser(&page);

    // Alone on its row, so that a mouse can select it.
    assert!(in_the_box(&ui).contains(&page), "{}", ui.text());
    assert_eq!(ui.bottom().trim(), "", "it isn't opening any more");
    for key in ["o", "q", "j", "y", "1"] {
        assert_eq!(ui.keys(key), [], "{key}");
        assert!(ui.shows("No browser could be started"), "{key}");
    }
    assert_eq!(ui.key_after(0, ESC), []);
    assert!(!ui.shows("No browser"), "{}", ui.text());
    assert!(ui.shows("PAY-142"), "the story is still open");
    assert_eq!(ui.bottom().trim(), "");
}

#[test]
fn a_longer_address_goes_on_in_the_next_row() {
    let page = long_page() + &"?x=1".repeat(40);
    let mut ui = at(PAGE);
    ui.size = (80, 24);

    ui.app.on_no_browser(&page);

    assert!(in_the_box(&ui).concat().contains(&page), "{}", ui.text());
}

#[test]
fn the_address_looks_right() {
    let mut ui = at(PAGE);
    ui.size = (80, 24);
    ui.app.on_no_browser(&long_page());
    insta::assert_snapshot!("no_browser_80x24", ui.text());
}

#[test]
fn the_key_is_listed_where_it_works() {
    let mut story = reading(whole(142));
    story.size = (160, 45);
    assert!(hints(&story).contains("o Browser"));
    let run = detail(snapshot(), cruisectl::domain::ItemRef::Run(2));
    assert!(!hints(&run).contains("Browser"));
}

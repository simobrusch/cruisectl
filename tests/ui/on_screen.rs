//! What the engine hears about the thing in front of the user, so that it keeps it
//! new.

use cruisectl::domain::*;
use cruisectl::protocol::{ToEngine, ToUi};
use cruisectl::ui::app::Effect;

use super::detail_support::*;
use super::lists::open;
use super::support::*;

/// What the UI tells after everything until now, which is nothing if it isn't new.
fn told(ui: &mut Ui) -> Vec<Option<ItemRef>> {
    let told = ui.app.on_tick(now()).into_iter();
    let told = told.filter_map(|effect| match effect {
        Effect::Send(ToEngine::OnScreen(item)) => Some(item),
        _ => None,
    });
    told.collect()
}

#[test]
fn the_engine_hears_which_run_the_cursor_is_on() {
    let mut ui = open(":pipelines", snapshot());

    assert_eq!(told(&mut ui), [Some(ItemRef::Run(1))]);
    assert_eq!(told(&mut ui), [], "it knows that");
    ui.keys("j");
    assert_eq!(told(&mut ui), [Some(ItemRef::Run(2))]);
    ui.command(":log");
    assert_eq!(told(&mut ui), [None]);
}

#[test]
fn the_engine_hears_which_pull_request_is_open() {
    let mut ui = detail(snapshot(), story(142));
    ui.keys("5");
    assert_eq!(told(&mut ui), [Some(pr(88))]);

    let mut ui = detail(snapshot(), story(148));
    ui.keys("6");
    let told = told(&mut ui);
    assert!(matches!(told[..], [Some(ItemRef::Run(_))]), "{told:?}");
}

#[test]
fn a_story_alone_needs_nothing_from_github() {
    let mut ui = open(":board", snapshot());
    assert_eq!(told(&mut ui), []);
    let mut ui = detail(snapshot(), story(155));
    assert_eq!(told(&mut ui), []);
}

/// A new engine knows nothing of what the old one heard.
#[test]
fn a_new_engine_hears_it_again() {
    let mut ui = open(":pipelines", snapshot());
    told(&mut ui);

    ui.app.on_disconnect();
    ui.keys("j");
    assert_eq!(told(&mut ui), [], "nobody is there");
    ui.keys("k");
    ui.app.on_message(same_version());
    ui.app.on_message(ToUi::Snapshot(Box::new(snapshot())));

    assert_eq!(told(&mut ui), [Some(ItemRef::Run(1))]);
}

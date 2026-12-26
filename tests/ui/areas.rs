//! What every screen has to make clickable, whatever it shows.

use std::collections::BTreeMap;

use cruisectl::domain::{Snapshot, work_list};
use cruisectl::ui::hits::{Hits, Pane, Spot, Target};
use cruisectl::ui::screens::looks::Looks;
use cruisectl::ui::screens::{self, Page, View};
use cruisectl::ui::theme::Theme;
use jiff::tz::TimeZone;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Position;

use super::lists::with_log;
use super::support::*;
use super::works_support::queue;

/// What the screen shows, and what each cell of it stands for.
fn draw(page: &Page, data: &Snapshot, (width, height): (u16, u16)) -> (Buffer, Hits) {
    let hits = Hits::default();
    let work = work_list(data);
    let looks = Looks::default();
    let view = View {
        snapshot: data,
        work: &work,
        looks: &looks,
        numbers: &BTreeMap::new(),
        now: now(),
        time_zone: &TimeZone::UTC,
        theme: Theme::default(),
        hits: &hits,
    };
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("a terminal");
    let drawn = terminal.draw(|frame| page.screen.draw(frame, frame.area(), &view));
    (drawn.expect("a frame").buffer.clone(), hits)
}

fn with_works(s: Snapshot) -> Snapshot {
    Snapshot {
        works: queue().works,
        ..s
    }
}

fn places((width, height): (u16, u16)) -> impl Iterator<Item = Position> {
    (0..height).flat_map(move |y| (0..width).map(move |x| Position::new(x, y)))
}

/// Everything that a click can select there.
fn spots(hits: &Hits, size: (u16, u16)) -> Vec<Spot> {
    let mut spots = Vec::new();
    for hit in places(size).filter_map(|place| hits.at(place)) {
        match hit.target {
            Target::Spot(Spot::Near(_)) => {}
            Target::Spot(spot) if !spots.contains(&spot) => spots.push(spot),
            _ => {}
        }
    }
    spots
}

fn panes(hits: &Hits, size: (u16, u16)) -> Vec<Pane> {
    let mut panes: Vec<Pane> = Vec::new();
    for pane in places(size).filter_map(|place| hits.pane_at(place)) {
        if !panes.contains(&pane) {
            panes.push(pane);
        }
    }
    panes
}

#[test]
fn every_screen_can_be_clicked() {
    let data = with_works(with_log(snapshot()));
    for size in [(78, 18), (158, 39)] {
        for mut page in screens::all() {
            let name = page.name;
            let (_, hits) = draw(&page, &data, size);
            let spots = spots(&hits, size);
            assert!(spots.len() > 1, "{name} at {size:?}: {spots:?}");
            let mut seen = Vec::new();
            for spot in spots {
                assert!(page.screen.select(&spot, &data), "{name}: {spot:?}");
                if let Spot::Item(item) = &spot {
                    let current = page.screen.current(&data);
                    assert_eq!(current.as_ref(), Some(item), "{name}");
                }
                seen.push(draw(&page, &data, size).0);
            }
            seen.dedup();
            assert!(seen.len() > 1, "{name}: a click shows no cursor");
        }
    }
}

#[test]
fn every_screen_can_be_scrolled() {
    let data = with_works(with_log(snapshot()));
    // Too small for anything.
    let size = (78, 7);
    for name in screens::all().iter().map(|page| page.name) {
        let new = || screens::all().into_iter().find(|page| page.name == name);
        let new = || new().expect("the screen");
        let (before, hits) = draw(&new(), &data, size);
        let panes = panes(&hits, size);
        assert!(!panes.is_empty(), "{name}");
        for pane in panes {
            let scrolls = |lines| {
                let mut page = new();
                draw(&page, &data, size);
                page.screen.wheel(&pane, lines, &data);
                draw(&page, &data, size).0 != before
            };
            assert!(scrolls(3) || scrolls(-3), "{name}: {pane:?}");
        }
    }
}

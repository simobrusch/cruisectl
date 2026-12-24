//! Reading the changes of a pull request: folding files, selecting lines and
//! what new commits do to that.

use cruisectl::domain::*;
use cruisectl::protocol::ToUi;
use cruisectl::ui::app::Effect;
use jiff::SignedDuration;
use ratatui::style::Modifier;

use super::detail_support::*;
use super::support::*;

const FIRST: &str = "src/webhook/retry.rs";
const SECOND: &str = "tests/webhook_retry.rs";
/// Only in the first file.
const INSIDE: &str = "for attempt in";
const PAGE: &str = "https://github.com/shop/billing-api/pull/88";

/// The changes of #88, with a window high enough for all of them.
fn changes() -> Ui {
    tab(snapshot(), story(142), "4")
}

/// The same with the cursor on the first line that has this text.
fn on_line(text: &str) -> Ui {
    let mut ui = changes();
    ui.click(text);
    ui
}

/// Answers the next question of the view as the demo does, after a change.
fn read_later(ui: &mut Ui, seconds: i64, change: impl Fn(&mut Changes)) {
    let at = now() + SignedDuration::from_secs(seconds);
    let (ask, at) = ui.looks_for(at).expect("a question");
    let answer = wait(cruisectl::demo::ports(now()).github.look(&at));
    let mut content = answer.expect("the demo has it");
    if let Content::Changes(changes) = &mut content {
        change(changes);
    }
    let answer = Ok(Box::new(content));
    ui.app.on_message(ToUi::Look { ask, at, answer });
    ui.app.on_tick(now() + SignedDuration::from_secs(seconds));
}

/// The rows that are drawn as selected, without the names of the tabs.
fn selected(ui: &Ui) -> Vec<String> {
    let buffer = ui.buffer();
    let is_marked = |y: &u16| {
        let modifier = buffer[(6, *y)].modifier;
        modifier.contains(Modifier::REVERSED)
    };
    let rows = (6..buffer.area.height).filter(is_marked);
    let lines = ui.lines();
    rows.map(|y| lines[usize::from(y)].clone()).collect()
}

#[test]
fn enter_folds_the_file_and_opens_it_again() {
    let mut ui = on_line(INSIDE);

    ui.key(ENTER);

    assert!(!ui.shows(INSIDE), "{}", ui.text());
    assert_eq!(cursor(&ui), format!("▌▸ {FIRST}   +8 -1"));
    assert!(ui.shows("async fn a_failed_webhook"), "the others stay");
    ui.key(ENTER);
    assert!(ui.shows(INSIDE));
    assert_eq!(cursor(&ui), format!("▌▾ {FIRST}"));
}

#[test]
fn the_mouse_folds_a_file_too() {
    let mut ui = changes();
    ui.double_click(&format!("▾ {FIRST}"));
    assert!(!ui.shows(INSIDE), "{}", ui.text());
    ui.double_click(&format!("▸ {FIRST}"));
    assert!(ui.shows(INSIDE), "{}", ui.text());

    // And the list of a right click says what it does.
    ui.right_click(INSIDE);
    assert!(ui.shows("Fold (Enter)"), "{}", ui.text());
    ui.key(ESC);
    ui.size.0 = 160;
    ui.click("Enter Fold");
    assert!(!ui.shows(INSIDE), "{}", ui.text());
    assert!(ui.shows("Enter Unfold"), "{}", ui.text());
}

#[test]
fn enter_in_the_list_goes_to_the_file() {
    let mut ui = changes();
    ui.click(&format!("  {SECOND}"));

    ui.key(ENTER);

    assert_eq!(cursor(&ui), format!("▌▾ {SECOND}"));
    // Nothing is folded by that.
    assert!(ui.shows("async fn a_failed_webhook"));
}

#[test]
fn enter_beside_the_files_says_that_nothing_opens() {
    let mut ui = changes();
    ui.keys("gg");
    ui.key(ENTER);

    assert_eq!(ui.bottom(), " There is nothing to open here.");
}

#[test]
fn a_folded_file_stays_folded_with_new_data_and_only_there() {
    let mut ui = detail(two_prs(), story(142));
    ui.size = (80, 90);
    ui.keys("4");
    ui.read();
    ui.click(INSIDE);
    ui.key(ENTER);
    read_later(&mut ui, 20, |changes| changes.files[1].added = 99);
    assert!(ui.shows("+99") && !ui.shows(INSIDE), "{}", ui.text());

    // The other pull request changes the same file.
    ui.keys("l");
    let at = now() + SignedDuration::from_secs(21);
    let (ask, at) = ui.looks_for(at).expect("a question");
    let file = FileChange {
        path: FIRST.into(),
        old_path: None,
        kind: ChangeKind::Modified,
        added: 1,
        removed: 0,
        body: rows(&[(RowKind::Added, Some(2), "for attempt in 1..2")]),
    };
    let older = Changes {
        head: Sha("0123abc".into()),
        files: vec![file],
        is_cut: false,
    };
    let answer = Ok(Box::new(Content::Changes(older)));
    ui.app.on_message(ToUi::Look { ask, at, answer });
    assert!(ui.shows(INSIDE), "{}", ui.text());
    ui.keys("h");
    assert!(!ui.shows(INSIDE), "{}", ui.text());
}

#[test]
fn a_search_looks_into_folded_files() {
    let mut ui = on_line(INSIDE);
    ui.key(ENTER);

    ui.keys("/for attempt");
    ui.key(ENTER);

    assert!(cursor(&ui).contains(INSIDE), "{}", ui.text());
    assert!(ui.shows("1 of 1"), "{}", ui.text());
}

#[test]
fn a_search_says_that_it_missed_a_folded_file() {
    // Folded before the search, or after it.
    for is_before in [true, false] {
        let mut ui = on_line(INSIDE);
        if is_before {
            ui.key(ENTER);
            ui.keys("1/for attempt");
            ui.key(ENTER);
            ui.keys("4");
        } else {
            ui.keys("/for attempt");
            ui.key(ENTER);
            assert!(ui.shows("1 of 1"), "{}", ui.text());
            ui.key(ENTER);
        }
        let text = "Search: for attempt   no match, 1 file is folded";
        assert!(ui.shows(text), "{is_before}\n{}", ui.text());

        ui.keys("n");
        assert!(cursor(&ui).contains(INSIDE), "{}", ui.text());
        assert!(ui.shows("1 of 1") && !ui.shows("folded"), "{}", ui.text());
    }
}

#[test]
fn the_next_change_skips_a_folded_file() {
    let mut ui = on_line(INSIDE);
    ui.key(ENTER);

    ui.keys("]c");

    assert!(cursor(&ui).ends_with("39 +"), "{}", cursor(&ui));
    ui.keys("[c");
    assert!(cursor(&ui).ends_with("39 +"), "there is none before");
}

#[test]
fn lines_are_selected_and_copied_as_code() {
    let mut ui = on_line("self.send(&hook).await");
    ui.keys("Vj");

    assert_eq!(selected(&ui).len(), 2, "{:?}", selected(&ui));
    assert!(ui.shows("2 lines selected"), "{}", ui.text());
    let text = "        self.send(&hook).await\n        for attempt in 0..self.max_retries {";
    assert_eq!(ui.keys("y"), [Effect::Copy(text.into())]);
    assert_eq!(ui.bottom(), " Copied 2 lines.");
    assert_eq!(selected(&ui).len(), 0);
}

#[test]
fn a_selection_can_go_up_and_over_other_rows() {
    let mut ui = on_line("async fn a_failed_webhook");
    ui.keys("V");
    // The mouse moves its other end.
    ui.click("Err(Error::RetriesExhausted)");

    // Neither the name of the file nor the place is code.
    let copied = ui.keys("y");
    let [Effect::Copy(text)] = &copied[..] else {
        panic!("{copied:?}");
    };
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(
        lines,
        [
            "        Err(Error::RetriesExhausted)",
            "    }",
            "use support::{hook, sender, FlakyServer};",
            "",
            "#[tokio::test]",
            "async fn a_failed_webhook_is_sent_again() {",
        ]
    );
}

#[test]
fn a_line_that_is_cut_on_the_screen_is_copied_whole() {
    let long = "x".repeat(300);
    let change = files(|files| files[0].body = rows(&[(RowKind::Added, Some(1), &long)]));
    let mut ui = tab_with(snapshot(), story(142), "4", change);
    ui.click("1 + xxx");

    assert_eq!(ui.keys("y"), [Effect::Copy(long.clone())]);
    assert_eq!(ui.bottom(), " Copied 300 characters.");
}

#[test]
fn copied_code_has_its_tabs() {
    let change = files(|files| files[0].body = rows(&[(RowKind::Added, Some(1), "\tgo run")]));
    let mut ui = tab_with(snapshot(), story(142), "4", change);
    ui.click("1 +     go run");

    assert_eq!(ui.keys("y"), [Effect::Copy("\tgo run".into())]);
}

/// The mark at its end is no code, and the user has to know what is missing.
#[test]
fn copying_says_if_a_line_was_cut() {
    let whole = "x".repeat(4_000);
    let cut = format!("{whole} [cut]");
    let line = |number, text| (RowKind::Added, Some(number), text);
    let lines = [line(1, &cut[..]), line(2, "fits"), line(3, &cut[..])];
    let change = files(|files| files[0].body = rows(&lines));
    let mut ui = tab_with(snapshot(), story(142), "4", change);

    ui.click("1 + xxx");
    assert_eq!(ui.keys("y"), [Effect::Copy(whole.clone())]);
    let text = " Copied 4000 characters. The line was too long and is cut.";
    assert_eq!(ui.bottom(), text);
    let both = format!("{whole}\nfits");
    assert_eq!(ui.keys("Vjy"), [Effect::Copy(both)]);
    let text = " Copied 2 lines. One was too long and is cut.";
    assert_eq!(ui.bottom(), text);
    ui.click("1 + xxx");
    ui.keys("Vjjy");
    let text = " Copied 3 lines. 2 were too long and are cut.";
    assert_eq!(ui.bottom(), text);
}

#[test]
fn escape_ends_the_selection_before_the_view() {
    let mut ui = on_line(INSIDE);
    ui.keys("Vjj");
    ui.key(ESC);
    assert_eq!(selected(&ui).len(), 0);
    assert!(ui.shows(INSIDE), "the view stays open");

    ui.keys("VV");
    assert_eq!(selected(&ui).len(), 0, "the key itself ends it as well");
    ui.key(ESC);
    assert!(ui.shows("> list Story"), "{}", ui.text());
}

#[test]
fn only_lines_of_code_can_be_selected() {
    for key in ["V", "y"] {
        let mut ui = on_line(&format!("▾ {FIRST}"));
        assert_eq!(ui.keys(key), []);
        assert_eq!(ui.bottom(), " Go to a line of code first.");
    }
}

#[test]
fn a_selection_ends_where_it_could_mean_something_else() {
    // Another tab, a folded file and new lines.
    for number in 0..3 {
        let mut ui = on_line(INSIDE);
        ui.keys("V");
        assert_eq!(selected(&ui).len(), 1);
        match number {
            0 => drop(ui.keys("54")),
            1 => {
                ui.key(ENTER);
                ui.key(ENTER);
            }
            _ => read_later(&mut ui, 20, |changes| {
                if let ChangeBody::Rows(hunks) = &mut changes.files[0].body {
                    hunks[0].lines.remove(0);
                }
            }),
        }
        assert_eq!(selected(&ui), [""; 0], "{number}");
    }
}

#[test]
fn a_selection_does_not_go_on_in_another_pull_request() {
    let mut ui = detail(two_prs(), story(142));
    ui.size = (80, 90);
    ui.keys("4l");
    read_older(&mut ui);
    ui.keys("h");
    ui.read();
    ui.click(INSIDE);
    ui.keys("V");
    assert_eq!(selected(&ui).len(), 1);

    // Somebody merged it, so the other one is shown.
    let mut data = two_prs();
    data.prs.retain(|pr| pr.id != pr_id(88));
    ui.app.on_message(ToUi::Snapshot(Box::new(data)));

    assert!(ui.shows("use crate::hook;"), "{}", ui.text());
    assert_eq!(selected(&ui), [""; 0]);
    assert!(!ui.shows("selected"), "{}", ui.text());
}

#[test]
fn a_new_head_is_announced_where_its_changes_are() {
    let text = " #88 has new commits. These are its changes now.";
    // The answer comes while another pull request or another tab is in front.
    for (away, back) in [("l", "h"), ("1", "4")] {
        let mut ui = detail(two_prs(), story(142));
        ui.size = (80, 90);
        ui.keys("4");
        ui.read();
        let at = now() + SignedDuration::from_secs(20);
        let (ask, about) = ui.looks_for(at).expect("a question");
        let answer = wait(cruisectl::demo::ports(now()).github.look(&about));
        let Ok(Content::Changes(mut changes)) = answer else {
            panic!("no changes");
        };
        changes.head = Sha("f00d".into());
        ui.keys(away);
        let answer = Ok(Box::new(Content::Changes(changes)));
        ui.app.on_message(ToUi::Look {
            ask,
            at: about,
            answer,
        });
        ui.app.on_tick(at);
        assert_ne!(ui.bottom(), text, "{away}");

        ui.keys(back);
        ui.app.on_tick(at);
        assert_eq!(ui.bottom(), text, "{back}");
        ui.keys("j");
        ui.app.on_tick(at);
        assert_ne!(ui.bottom(), text, "only once");
    }
}

#[test]
fn a_new_head_while_reading_is_announced() {
    let text = " #88 has new commits. These are its changes now.";
    let mut ui = changes();
    assert_ne!(ui.bottom(), text, "nobody has seen others");

    read_later(&mut ui, 20, |_| {});
    assert_ne!(ui.bottom(), text);
    read_later(&mut ui, 40, |changes| changes.head = Sha("f00d".into()));
    assert_eq!(ui.bottom(), text);
    // Until the user has seen it.
    ui.keys("j");
    assert_ne!(ui.bottom(), text);
}

#[test]
fn a_file_says_what_happened_to_it() {
    for (kind, word) in [
        (ChangeKind::Added, "new"),
        (ChangeKind::Removed, "deleted"),
        (ChangeKind::Renamed, "renamed"),
        (ChangeKind::Copied, "copied"),
    ] {
        let change = files(|files| files[0].kind = kind);
        let ui = tab_with(snapshot(), story(142), "4", change);
        let heading = format!("▾ {FIRST}   {word}");
        assert!(ui.shows(&heading), "{heading}\n{}", ui.text());
    }
    let empty = files(|files| files[0].body = ChangeBody::Rows(Vec::new()));
    let ui = tab_with(snapshot(), story(142), "4", empty);
    assert!(ui.shows("The file is empty."), "{}", ui.text());
}

/// GitHub describes a script that became executable like a binary file.
#[test]
fn a_change_of_the_rights_is_not_ruled_out() {
    let shown = |kind| {
        let change = files(|files| {
            files[0].kind = kind;
            files[0].body = ChangeBody::NoPatch;
        });
        let mut ui = tab_with(snapshot(), story(142), "4", change);
        ui.size = (160, 90);
        ui.text()
    };
    let text = "No preview. The file is binary or too large, or only its rights changed.";
    for kind in [ChangeKind::Modified, ChangeKind::Other] {
        assert!(shown(kind).contains(text), "{}", shown(kind));
    }
    // It has none from before.
    assert!(shown(ChangeKind::Added).contains("No preview. The file is binary or too large. "));
}

#[test]
fn files_that_did_not_come_are_not_called_missing_changes() {
    let none = |content: &mut Content| {
        if let Content::Changes(changes) = content {
            changes.files.clear();
            changes.is_cut = true;
        }
    };
    let ui = tab_with(snapshot(), story(142), "4", none);

    assert!(!ui.shows("No changed files."), "{}", ui.text());
    assert!(!ui.shows("0 files"), "{}", ui.text());
    let text = "GitHub listed no files, but there are some.";
    assert!(ui.shows(text), "{}", ui.text());
}

#[test]
fn a_file_without_lines_offers_the_browser() {
    let s = with(|s| s.demo = false);
    let change = files(|files| files[0].body = ChangeBody::TooLarge);
    let mut ui = tab_with(s, story(142), "4", change);
    ui.size = (160, 90);

    let text = "The change is too large. Open the pull request in the browser to see it.";
    assert!(ui.shows(text), "{}", ui.text());
    let page = format!("{PAGE}/files");
    assert_eq!(ui.click("o Browser"), [Effect::Browse(page)]);
    assert_eq!(ui.bottom(), " Opening #88 in the browser.");
}

#[test]
fn the_browser_opens_the_pull_request_where_one_is_shown() {
    let alone = with(|s| pr_in(s, 88).story = None);
    for (data, item, tab, page) in [
        (snapshot(), story(142), "5", PAGE.to_string()),
        (snapshot(), story(142), "6", PAGE.to_string()),
        (alone, pr(88), "1", PAGE.to_string()),
    ] {
        let mut ui = detail(data, item);
        ui.keys(tab);
        assert_eq!(ui.keys("o"), [Effect::Browse(page)], "{tab}");
    }
}

#[test]
fn only_pages_of_github_are_opened() {
    let opened = |url: &str| {
        let mut ui = detail(with(|s| pr_in(s, 88).url = url.into()), story(142));
        ui.keys("5");
        (ui.keys("o"), ui.bottom())
    };
    let company = "https://shop.ghe.com/shop/billing-api/pull/88";
    let otherwise = "https://github.com/Shop/Billing-API/pull/88";
    for good in [PAGE, company, otherwise] {
        assert_eq!(opened(good).0, [Effect::Browse(good.into())]);
    }
    for bad in [
        "http://github.com/shop/billing-api/pull/88",
        "https://github.com.evil.example/shop/billing-api/pull/88",
        "https://evil.example/shop/billing-api/pull/88",
        "https://evilghe.com/shop/billing-api/pull/88",
        "https://ghe.com/shop/billing-api/pull/88",
        "https://github.com/shop/billing-api/pull/89",
        "https://github.com/shop/billing-api/pull/88/../../../evil",
        "https://me:secret@github.com/shop/billing-api/pull/88",
        "https://github.com:8443/shop/billing-api/pull/88",
        "https://github.com/shop/billing-api/pull/88?x=1",
        "javascript:alert(1)",
        "",
    ] {
        let text = " The page of #88 isn't on GitHub, so it wasn't opened.";
        assert_eq!(opened(bad), (Vec::new(), text.into()), "{bad:?}");
    }
}

#[test]
fn the_pull_requests_of_the_demo_have_no_page() {
    let mut ui = changes();
    ui.app = ui.app.for_demo(true);

    assert_eq!(ui.keys("o"), []);
    assert_eq!(ui.bottom(), " The pull requests of the demo have no page.");
}

#[test]
fn ten_thousand_lines_scroll() {
    let line = |number: u32| Row {
        kind: RowKind::Added,
        old: None,
        new: Some(number),
        text: format!("let x{number} = {number};"),
    };
    let long = files(|files| {
        let lines = (1..=10_000).map(line).collect();
        let header = "@@ -0,0 +1,10000 @@".into();
        files[0].body = ChangeBody::Rows(vec![Hunk { header, lines }]);
    });
    let mut ui = tab_with(snapshot(), story(142), "4", long);
    ui.size = (80, 24);
    ui.click("▾ src/webhook/retry.rs");

    // Wide numbers move no line.
    ui.keys("jj");
    assert_eq!(cursor(&ui), "▌          1 + let x1 = 1;");
    for _ in 0..3 {
        ui.ctrl('d');
    }
    let before = cursor(&ui);
    ui.keys("9000j");
    assert_ne!(cursor(&ui), before);
    ui.keys("/x10000 ");
    ui.key(ENTER);
    assert_eq!(cursor(&ui), "▌      10000 + let x10000 = 10000;");
    ui.keys("G");
    assert!(
        cursor(&ui).ends_with("5 + max_retries = 5"),
        "{}",
        ui.text()
    );
    ui.keys("gg");
    assert!(cursor(&ui).contains("3 files"), "{}", ui.text());
}

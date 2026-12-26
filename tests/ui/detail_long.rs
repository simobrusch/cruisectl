//! The detail view at 80 columns with names and lines that do not fit.

use cruisectl::domain::*;
use cruisectl::ui::keymap::KeyMap;

use super::detail_support::*;
use super::support::*;

const DEEP: &str =
    "services/billing/backend/src/main/kotlin/com/example/billing/delivery/webhook/retry.rs";
const LONG: &str =
    "Retry failed webhooks with a growing delay and raise an alert once all retries are used up";

fn place(path: &str) -> FilePlace {
    FilePlace {
        path: path.into(),
        line: Some(52),
    }
}

/// The line with this text.
fn line(ui: &Ui, text: &str) -> String {
    let found = body(ui).into_iter().find(|line| line.contains(text));
    found.unwrap_or_else(|| panic!("no {text} in\n{}", ui.text()))
}

#[test]
fn a_long_title_leaves_room_for_the_state_of_the_pull_request() {
    let ui = tab(with(|s| pr_in(s, 88).title = LONG.into()), story(142), "1");

    let line = line(&ui, "Pull request  #88 Retry failed");
    assert!(line.ends_with("…   draft"), "{line}");
}

#[test]
fn the_keys_for_switching_stand_next_to_the_pull_request() {
    let mut s = two_prs();
    pr_in(&mut s, 88).title = "A title that is far too long ".repeat(5);
    let mut ui = detail(s.clone(), story(142));
    ui.keys("4");
    assert!(
        ui.shows("…   draft   1 of 2, h/l to switch"),
        "{}",
        ui.text()
    );
    ui.keys("1");
    assert!(!ui.shows("to switch"));

    let own = [("move_left", "z"), ("move_right", "Z")];
    let own = own.map(|(name, key)| (name.to_string(), vec![key.to_string()]));
    let keymap = KeyMap::with(&own.into()).expect("valid keys");
    let mut ui = list_with(keymap, s, &[story(142)]);
    ui.key(ENTER);
    ui.keys("4");
    assert!(ui.shows("1 of 2, z/Z to switch"), "{}", ui.text());

    let mut ui = detail(snapshot(), story(142));
    ui.keys("4");
    assert!(!ui.shows("to switch"));
}

#[test]
fn long_paths_lose_their_start_in_the_changes() {
    let deep = files(|files| files[0].path = DEEP.into());
    let ui = tab_with(snapshot(), story(142), "4", deep);

    let listed = line(&ui, "+8 -1");
    assert!(listed.contains("…/"), "{listed}");
    assert!(listed.contains("/webhook/retry.rs   +8 -1"), "{listed}");
    // The other files stay aligned with it.
    let other = line(&ui, "+7 -0");
    assert_eq!(column(&other, "+7"), column(&listed, "+8"));
    let headings = body(&ui).into_iter();
    let headings = headings.filter(|line| line.ends_with("/webhook/retry.rs"));
    assert_eq!(headings.count(), 1, "{}", ui.text());
}

fn column(line: &str, text: &str) -> usize {
    let at = line.find(text).expect("the text");
    line[..at].chars().count()
}

#[test]
fn long_places_and_names_keep_line_author_and_age() {
    let long = threads(|threads| {
        // One that is folded, and one with its code.
        for index in [0, 2] {
            let thread = &mut threads[index];
            thread.place = Some(place(DEEP));
            let remark = &mut thread.remarks[0];
            remark.author.name = "Maximiliana Alexandra von Hohenstein-Winterfeld".into();
            remark.from_ai = true;
        }
    });
    let ui = tab_with(snapshot(), story(139), "5", long);

    let folded = line(&ui, "▸ …/");
    assert!(folded.contains("retry.rs:52   Maximiliana"), "{folded}");
    assert!(folded.contains("… (AI)   40m"), "{folded}");
    let open = line(&ui, "▾ …/");
    assert!(open.ends_with("retry.rs:52"), "{open}");
    let author = line(&ui, "  Maximiliana");
    assert!(author.ends_with("… (AI)   8m"), "{author}");
}

#[test]
fn a_file_name_that_does_not_fit_shows_its_end() {
    let name = format!("{}_end.rs", "x".repeat(200));
    let long = threads(|threads| threads[2].place = Some(place(&name)));
    let ui = tab_with(snapshot(), story(139), "5", long);

    assert!(ui.shows("xx_end.rs:52"), "{}", ui.text());
}

#[test]
fn what_is_cut_from_a_path_can_be_found() {
    let mut ui = detail(snapshot(), story(142));
    ui.keys("4");
    ui.read_changed(files(|files| files[0].path = DEEP.into()));
    ui.keys("/services/bill");
    ui.key(ENTER);

    assert!(ui.shows("1 of 2"), "{}", ui.text());
    assert!(cursor(&ui).contains("webhook/retry.rs"), "{}", ui.text());
    ui.keys("/webhook/ret");
    ui.key(ENTER);
    assert!(cursor(&ui).contains("webhook/retry.rs"), "{}", ui.text());
}

#[test]
fn long_names_of_runs_and_agents_keep_their_states() {
    let s = with(|s| {
        s.runs[0].workflow = LONG.into();
        session_in(s, 148).agent = LONG.into();
    });
    let ui = tab(s.clone(), story(148), "6");
    let run = line(&ui, "✗ Retry");
    assert!(run.ends_with("…   failed   pull request   4m"), "{run}");

    let ui = tab(s.clone(), story(148), "3");
    let agent = line(&ui, "● working");
    assert!(agent.ends_with("● working   4m   billing-api"), "{agent}");

    let ui = tab(s, story(148), "1");
    assert!(line(&ui, "Agent         ").ends_with("● working   4m"));
}

#[test]
fn one_long_name_does_not_cut_the_ages_of_others() {
    let s = with(|s| {
        let mut reviewers = pr_in(s, 85).reviewers.iter_mut();
        let first = reviewers.next().expect("a reviewer");
        first.person.name = format!("{LONG} {LONG}");
        session_in(s, 151).agent = format!("{LONG} {LONG}");
    });
    let ui = tab(s.clone(), story(139), "1");
    assert!(line(&ui, "Answer 2 comments").ends_with("8m"));
    assert!(line(&ui, "Review #85").ends_with("50m"), "{}", ui.text());

    let finished = with(|s2| {
        *s2 = s;
        session_in(s2, 151).state = SessionState::Finished;
    });
    let ui = tab(finished, story(151), "1");
    assert!(line(&ui, "Check what").ends_with("12m"), "{}", ui.text());
}

#[test]
fn long_names_do_not_push_away_the_number_of_the_pull_request() {
    let long = "Maximiliana Hohenstein-W";
    assert_eq!(long.len(), 24);
    let s = with(|s| {
        let mut wants = pr_in(s, 85).reviewers[0].clone();
        wants.person = person(long);
        wants.verdict = Verdict::ChangesRequested;
        pr_in(s, 85).reviewers.push(wants);
        pr_in(s, 85).reviewers[0].person.name = long.into();
        let mut run = s.runs[0].clone();
        run.id = 100;
        run.workflow = "Integration tests on ARM".into();
        run.branch = "PAY-139-rename-export-columns".into();
        run.pr = Some(pr_id(85));
        run.state = RunState::Cancelled;
        s.runs.push(run);
    });
    let ui = tab(s, story(139), "1");

    let changes = line(&ui, &format!("Change #85 as {long} wants"));
    assert!(changes.ends_with('m'), "{changes}");
    let again = line(&ui, "Run again for #85: Integration tests on ARM");
    assert!(again.ends_with('m'), "{again}");
}

#[test]
fn the_title_of_a_run_keeps_its_branch() {
    let titled = |workflow: &str, repo: &str| {
        let s = with(|s| {
            let mut runs = s.runs.iter_mut();
            let run = runs.find(|run| run.id == 3).expect("a deployment");
            run.workflow = workflow.into();
            run.repo = repo.into();
        });
        body(&detail(s, ItemRef::Run(3)))[0].clone()
    };
    let repo = "billing-api-for-partners-and-resellers";

    let title = titled("Deploy production", repo);
    assert!(title.contains("Deploy production  billing-api-"), "{title}");
    assert!(title.contains("…  v2.14.0  "), "{title}");
    let title = titled(LONG, repo);
    assert!(title.contains("Retry failed webhooks"), "{title}");
    assert!(title.contains("…  billing…  v2.14.0  "), "{title}");
    assert!(title.ends_with("! waiting for approval"), "{title}");
    let title = titled(LONG, "api");
    assert!(title.contains("…  api  v2.14.0  "), "{title}");
}

#[test]
fn many_reviewers_take_several_rows() {
    let names = ["Lena", "Jonas", "Priya", "Marta", "Tomasz", "Yuki"];
    let s = with(|s| {
        let review = |name: &&str| Review {
            person: person(name),
            verdict: Verdict::ChangesRequested,
            asked: Some(ago(9)),
            is_team: false,
            commit: None,
            ai: None,
        };
        pr_in(s, 85).reviewers = names.iter().map(review).collect();
    });
    let ui = tab(s, story(139), "1");

    for name in names {
        let verdict = format!("✗ {name} wants changes");
        assert!(ui.shows(&verdict), "{verdict}\n{}", ui.text());
    }
    // The further rows start below the first value.
    let second = line(&ui, "✗ Marta");
    let start = second.trim_start_matches(['▌', ' ']);
    let first = line(&ui, "Reviews");
    assert_eq!(column(&second, start), column(&first, "✗ Lena"));
}

/// A search that looks at every row for every match takes minutes here.
#[test]
fn a_huge_line_can_be_searched() {
    let huge = "ab".repeat(500_000);
    let s = with(|s| session_in(s, 142).output = huge.clone());
    let mut ui = detail(s, story(142));
    for number in ["3", "4"] {
        ui.keys(number);
        ui.read_changed(files(|files| {
            files[0].body = rows(&[(RowKind::Added, Some(1), &huge)]);
        }));
        ui.keys("/a");
        ui.key(ENTER);
        assert!(ui.shows("Search: a "), "{}", ui.text());
    }
}

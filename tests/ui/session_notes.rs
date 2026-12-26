//! What there is to know about a session can be read to its end, wherever it is shown.

use cruisectl::domain::{How, Session, SessionState, Snapshot, StoryKey};
use cruisectl::protocol::{ToEngine, ToUi};
use cruisectl::terminal::{Screen, Size, View};
use cruisectl::ui::app::Effect;
use insta::assert_snapshot;
use uuid::Uuid;

use super::split_support::*;
use super::support::*;

const SESSION: Uuid = Uuid::from_u128(77);
const FOLDER: &str = "/home/alexandra/.local/share/cruisectl/default/work/shop/billing-api/\
                      feat-PAY-155-cache-customer-lookup";
const WHY: &str = "Another branch or commit was checked out in its folder, so cruisectl stopped \
                   it: its files would have got mixed up. Start it again for the story.";
const MERGE: &str = "git merge refs/agent/head";

/// The longest that can come together.
fn with_agent(state: SessionState) -> Snapshot {
    let mut data = snapshot();
    let session = Session {
        id: SESSION,
        story: StoryKey("PAY-155".into()),
        state,
        notes: vec![
            "The branch feat/PAY-155-cache-customer-lookup was on GitHub already, so the agent \
             goes on with it."
                .into(),
            format!(
                "You and the agent both made commits, so its own are not on the branch \
                 feat/PAY-155-cache-customer-lookup yet. Its files lie in the folder already, and \
                 all that is there gets committed. So look there with \"git status\" first, and \
                 move away what doesn't belong in the repo, such as a file with a password. Then \
                 run: \"git add --all\", \"git commit -m agent\", \"{MERGE}\"."
            ),
            format!("Its files are in {FOLDER}."),
        ],
        ..data.sessions[0].clone()
    };
    data.sessions.push(session);
    data
}

/// With notes that alone would fill a small window.
fn with_too_much(state: SessionState) -> Snapshot {
    let mut data = with_agent(state);
    let session = data.sessions.last_mut().expect("just added");
    session.notes = (1..=30).map(|x| format!("Note {x}.")).collect();
    data
}

/// Without the breaks between rows.
fn says(ui: &Ui, text: &str) -> bool {
    let joined = |text: &str| text.split_whitespace().collect::<String>();
    joined(&ui.text()).contains(&joined(text))
}

fn view_of(text: &str) -> ToUi {
    let size = Size {
        columns: 80,
        rows: 10,
    };
    let mut screen = Screen::new(size, 100);
    screen.feed(text.as_bytes());
    ToUi::View {
        session: SESSION,
        whole: true,
        changes: Box::new(screen.view().changes_since(&View::default())),
    }
}

/// The size that the engine is asked to give the program.
fn size_told(effects: &[Effect]) -> Size {
    let told = effects.iter().find_map(|effect| match effect {
        Effect::Send(ToEngine::Open { size, .. } | ToEngine::Resize { size, .. }) => Some(*size),
        _ => None,
    });
    told.expect("a size")
}

#[track_caller]
fn says_all(ui: &Ui, texts: &[&str]) {
    for text in texts {
        assert!(says(ui, text), "{text}\n{}", ui.text());
    }
}

#[test]
fn how_a_work_ended_can_be_read_in_the_list_and_in_the_session() {
    for (columns, rows) in [(80, 24), (160, 45)] {
        let mut ui = Ui::showing(with_agent(SessionState::Failed(WHY.into())));
        ui.size = (columns, rows);
        ui.command(":agents");
        assert!(ui.shows("failed · note"), "{}", ui.text());
        ui.click("PAY-155");
        says_all(&ui, &[WHY, MERGE, FOLDER]);
        assert_snapshot!(format!("notes_list_{columns}x{rows}"), ui.text());

        ui.key(ENTER);
        ui.app.on_message(view_of("the last words"));
        says_all(&ui, &[WHY, MERGE, FOLDER, "the last words"]);
        assert_snapshot!(format!("notes_session_{columns}x{rows}"), ui.text());
    }
}

/// The program has to know how much room it has.
#[test]
fn a_note_takes_its_rows_from_the_program_and_gives_them_back() {
    let mut data = with_too_much(SessionState::Working);
    let mut ui = Ui::showing(data.clone());
    ui.size = (80, 24);
    ui.command(":agents");
    ui.click("PAY-155");
    ui.key(ENTER);
    ui.text();
    let with_notes = size_told(&ui.app.on_tick(now()));
    let session = data.sessions.last_mut().expect("just added");
    session.notes.clear();
    ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    let without = size_told(&ui.app.on_tick(now()));
    assert_eq!((with_notes.columns, without.columns), (80, 80));
    assert_eq!(with_notes.rows, without.rows - 1);
}

/// They stay as long as it runs, so they only say that there is something, and where.
#[test]
fn beside_an_agent_at_work_the_notes_have_one_row_and_the_list_has_them_all() {
    let mut ui = Ui::showing(with_agent(SessionState::Working));
    ui.size = (80, 24);
    ui.command(":agents");
    ui.click("PAY-155");
    ui.key(ENTER);
    ui.app.on_message(view_of("at work"));
    assert_snapshot!(ui.text());
    ui.command(":agents");
    says_all(&ui, &[MERGE, FOLDER]);

    let mut data = with_agent(SessionState::Working);
    let session = data.sessions.last_mut().expect("just added");
    session.notes = vec!["It is short.".into()];
    let mut ui = Ui::showing(data);
    ui.command(":agents");
    ui.click("PAY-155");
    ui.key(ENTER);
    assert!(ui.shows("It is short."), "{}", ui.text());
    assert!(!ui.shows("More in"), "{}", ui.text());
}

#[test]
fn the_longest_notes_leave_room_for_the_list_and_the_last_words() {
    let mut ui = Ui::showing(with_too_much(SessionState::Failed(WHY.into())));
    ui.size = (80, 24);
    ui.command(":agents");
    ui.click("PAY-155");
    assert!(ui.shows("failed · note"), "{}", ui.text());
    assert!(
        ui.shows("Another branch") && ui.shows(" …"),
        "{}",
        ui.text()
    );

    ui.key(ENTER);
    ui.app.on_message(view_of("the last words"));
    assert!(ui.shows("the last words"), "{}", ui.text());
    assert!(
        ui.shows("Another branch") && ui.shows(" …"),
        "{}",
        ui.text()
    );
}

/// They belong to it, as its title does.
#[test]
fn a_click_on_the_notes_chooses_their_pane() {
    let mut data = with_shells(3);
    let bravo = data.shells.iter_mut().find(|shell| shell.id == id("bravo"));
    bravo.expect("a shell").notes = vec!["Its files are somewhere.".into()];
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    split.tick();
    split.window("h");
    let place = split.ui.place_of("Its files are somewhere.");
    split.mouse(LEFT, place);
    split.mouse(UP, place);
    split.keys("i");
    split.keys("y");
    assert_eq!(split.typed(), text_of(&[("bravo", "y")]));
}

#[test]
fn an_agent_that_was_stopped_by_the_user_has_its_notes_too() {
    let mut ui = Ui::showing(with_agent(SessionState::Ended(How::Stopped)));
    ui.command(":agents");
    ui.click("PAY-155");
    says_all(&ui, &[MERGE, FOLDER]);
}

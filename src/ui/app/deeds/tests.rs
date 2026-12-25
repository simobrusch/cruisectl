use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use jiff::SignedDuration;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use uuid::Uuid;

mod account;
mod doubts;
mod drafts;
mod ended;
mod made;
mod quit;
mod texts;

use super::*;
use crate::domain::fixtures::{alex, lena, snapshot};
use crate::domain::{Errand, Person, Snapshot, Subject, Talk, TextRef};
use crate::protocol::ToUi;
use crate::ui::forms::probe::{Probe, comment, pr};
use crate::ui::keymap::KeyMap;

/// An app with an open form, whose clock goes on by a second with every key.
struct Ui {
    app: App,
    now: Timestamp,
}

fn data(me: Person) -> Snapshot {
    Snapshot {
        github_me: Some(me),
        ..snapshot()
    }
}

/// The ID of the text, which nobody can foresee, is not in it.
fn sends(id: u64, text: &str, consent: Consent) -> Vec<Effect> {
    vec![Effect::Send(ToEngine::Do {
        id,
        me: Some(alex().id),
        errand: Box::new(comment(text).into()),
        consent,
    })]
}

fn text_of(effects: &[Effect]) -> Option<TextRef> {
    effects.iter().find_map(|effect| match effect {
        Effect::Send(ToEngine::Do { errand, .. }) => errand.text.clone(),
        _ => None,
    })
}

impl Ui {
    fn empty() -> Self {
        Self {
            app: App::new(KeyMap::default()),
            now: Timestamp::from_second(1_000_000).expect("valid timestamp"),
        }
    }

    fn new() -> Self {
        let mut ui = Self::empty();
        ui.gets(ToUi::Snapshot(Box::new(data(alex()))));
        ui.app
            .show_form(Box::new(Probe::default()), Some(alex().id));
        ui.text();
        ui
    }

    /// A form whose text is on its way.
    fn sent(text: &str) -> Self {
        let mut ui = Self::new();
        ui.types(text);
        assert_eq!(ui.key(KeyCode::Enter), sends(1, text, Consent::None));
        ui
    }

    fn gets(&mut self, message: ToUi) {
        self.app.on_message(message);
    }

    fn answer(&mut self, outcome: ActionOutcome) {
        self.gets(ToUi::Outcome { id: 1, outcome });
        self.text();
    }

    fn text(&mut self) -> String {
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test terminal");
        let frame = terminal.draw(|frame| self.app.draw(frame, self.now));
        let buffer = frame.expect("draw").buffer;
        let row = |y| (0..80).map(move |x| buffer[(x, y)].symbol()).collect();
        let rows: Vec<String> = (0..24).map(row).collect();
        rows.join("\n")
    }

    fn press(&mut self, event: KeyEvent) -> Vec<Effect> {
        self.press_with_text(event).into_iter().map(plain).collect()
    }

    /// The same with the ID of the text.
    fn press_with_text(&mut self, event: KeyEvent) -> Vec<Effect> {
        self.now += SignedDuration::from_secs(1);
        let effects = self.app.on_key(event, self.now);
        self.text();
        effects
    }

    fn key(&mut self, code: KeyCode) -> Vec<Effect> {
        self.press(code.into())
    }

    fn types(&mut self, text: &str) {
        for c in text.chars() {
            assert_eq!(self.key(KeyCode::Char(c)), []);
        }
    }

    fn click(&mut self, text: &str) -> Vec<Effect> {
        let screen = self.text();
        let row = screen.lines().position(|line| line.contains(text));
        let row = row.unwrap_or_else(|| panic!("no {text} in\n{screen}"));
        let line = screen.lines().nth(row).expect("a row");
        let column = line.split(text).next().expect("a start").chars().count();
        self.now += SignedDuration::from_secs(1);
        let event = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: u16::try_from(column).expect("small"),
            row: u16::try_from(row).expect("small"),
            modifiers: KeyModifiers::NONE,
        };
        let effects = self.app.on_mouse(event, self.now);
        self.text();
        effects.into_iter().map(plain).collect()
    }

    #[track_caller]
    fn shows(&mut self, text: &str) {
        let screen = self.text();
        assert!(screen.contains(text), "no {text} in\n{screen}");
    }

    fn asks_to_read(&mut self, seconds: i64) -> Option<(u64, Subject)> {
        self.now += SignedDuration::from_secs(seconds);
        let mut effects = self.app.on_tick(self.now).into_iter();
        effects.find_map(|effect| match effect {
            Effect::Send(ToEngine::Look { ask, at }) => Some((ask, at)),
            _ => None,
        })
    }

    fn look(&mut self, ask: u64, answer: Result<Box<Content>, String>) {
        let at = Subject::Talk(pr());
        self.gets(ToUi::Look { ask, at, answer });
    }
}

fn plain(effect: Effect) -> Effect {
    match effect {
        Effect::Send(ToEngine::Do {
            id,
            me,
            errand,
            consent,
        }) => {
            assert_eq!(errand.text.is_some(), errand.deed.has_text());
            let errand = Box::new(Errand {
                text: None,
                ..*errand
            });
            Effect::Send(ToEngine::Do {
                id,
                me,
                errand,
                consent,
            })
        }
        effect => effect,
    }
}

fn question() -> ActionOutcome {
    ActionOutcome::NeedsConfirmation("Comment on shop/pay#87?".into())
}

#[test]
fn a_yes_answers_the_question_with_its_number() {
    let mut ui = Ui::sent("Thanks");
    ui.shows("Waiting for GitHub.");
    ui.answer(question());
    ui.shows("Comment on shop/pay#87?");

    assert_eq!(ui.key(KeyCode::Char('y')), sends(1, "Thanks", Consent::Yes));
    assert_eq!(ui.key(KeyCode::Enter), [], "it is sent once");
    ui.answer(ActionOutcome::Done("Commented on shop/pay#87.".into()));

    ui.shows("Commented on shop/pay#87.");
    assert!(!ui.text().contains("text=<"));
}

#[test]
fn the_text_stays_after_a_failure() {
    let no = ActionOutcome::Failed("Nothing was changed. No connection.".into());
    let busy = ActionOutcome::Busy("Try again in a moment.".into());
    for outcome in [no, busy, ActionOutcome::NeedsFields(Vec::new())] {
        let mut ui = Ui::sent("Thanks");
        ui.answer(question());
        ui.key(KeyCode::Char('y'));
        ui.answer(outcome);

        ui.shows("text=<Thanks>");
        ui.types("!");
        // Another try is another question.
        assert_eq!(ui.key(KeyCode::Enter), sends(2, "Thanks!", Consent::None));
    }
}

#[test]
fn a_no_sends_nothing_and_leaves_the_text() {
    let mut ui = Ui::sent("Thanks");
    ui.answer(question());

    assert_eq!(ui.key(KeyCode::Char('n')), []);

    ui.shows("Nothing was changed.");
    ui.shows("text=<Thanks>");
    ui.types("!");
    ui.shows("text=<Thanks!>");
}

#[test]
fn the_typed_word_goes_to_the_engine() {
    let typed = || ActionOutcome::NeedsTyped {
        question: "Deploy to production? Type production to go on.".into(),
        word: "production".into(),
    };
    let mut ui = Ui::sent("Go");
    ui.answer(typed());
    ui.shows("Type production to go on.");

    assert_eq!(ui.key(KeyCode::Enter), []);
    ui.shows("Please type something.");
    ui.types("prod");
    let wrong = sends(1, "Go", Consent::Typed("prod".into()));
    assert_eq!(ui.key(KeyCode::Enter), wrong);

    // Only the engine knows whether it's the right one, and asks again.
    ui.answer(typed());
    ui.app.on_paste("production");
    let right = sends(1, "Go", Consent::Typed("production".into()));
    assert_eq!(ui.click("Go on"), right);

    ui.answer(typed());
    assert_eq!(ui.click("Cancel"), []);
    ui.shows("text=<Go>");
}

#[test]
fn a_form_that_was_closed_too_early_comes_back_after_a_failure() {
    let mut ui = Ui::sent("Thanks");
    ui.click("Close");
    assert!(!ui.text().contains("text=<"));
    // Its question comes all the same.
    ui.answer(question());
    ui.key(KeyCode::Char('y'));
    ui.answer(ActionOutcome::Failed("Nothing was changed.".into()));
    ui.shows("text=<Thanks>");

    let mut ui = Ui::sent("Thanks");
    ui.key(KeyCode::Esc);
    ui.answer(ActionOutcome::Done("Commented.".into()));
    assert!(!ui.text().contains("text=<"));
}

#[test]
fn the_text_outlives_the_engine() {
    let mut ui = Ui::sent("Thanks");
    ui.answer(question());
    ui.app.on_disconnect();

    ui.shows("text=<Thanks>");
    assert!(!ui.text().contains("Comment on"));
    // Nobody had said yes, so nothing is unclear.
    assert!(!ui.text().contains("Nobody knows"));
    // Nothing goes out without an engine.
    assert_eq!(ui.key(KeyCode::Enter), []);
    ui.types("!");
    ui.shows("text=<Thanks!>");
}

#[test]
fn a_form_works_with_the_mouse_too() {
    let mut ui = Ui::new();
    ui.click("Fill in");
    ui.shows("text=<thanks>");
    ui.click("text=<");
    ui.types("> ");
    ui.shows("text=<> thanks>");
    ui.app.on_paste("Many ");
    ui.shows("text=<> Many thanks>");

    let sent = sends(1, "> Many thanks", Consent::None);
    assert_eq!(ui.click("Send"), sent);
    assert_eq!(ui.click("Send"), [], "it is on its way");
}

#[test]
fn an_answer_for_another_look_is_ignored() {
    let mut ui = Ui::new();
    let ctrl_l = KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL);
    ui.press(ctrl_l);
    let (first, at) = ui.asks_to_read(0).expect("a question");
    assert_eq!(at, Subject::Talk(pr()));
    ui.shows("seen=0");
    ui.shows("Loading");
    let talk = || {
        Ok(Box::new(Content::Talk(Talk {
            threads: Vec::new(),
            has_pending_review: false,
            is_cut: false,
            is_refused: false,
        })))
    };

    ui.look(first + 1, talk());
    ui.look(first + 1, Err("GitHub can't be reached.".into()));
    ui.shows("seen=0");
    ui.shows("Loading");

    ui.look(first, talk());
    ui.shows("seen=1");
    ui.look(first, talk());
    ui.shows("seen=1");

    assert_eq!(ui.asks_to_read(5), None);
    let (second, _) = ui.asks_to_read(20).expect("a newer one");
    ui.look(first, talk());
    ui.shows("seen=1");
    ui.look(second, talk());
    ui.shows("seen=2");
}

#[test]
fn the_text_from_the_editor_is_in_the_form() {
    let mut ui = Ui::new();
    ui.types("Hi");
    assert_eq!(ui.key(KeyCode::Tab), [Effect::EditText("Hi".into())]);

    ui.app.on_edited_text(Edited {
        text: Some("Hello".into()),
        ..Edited::default()
    });
    ui.shows("text=<Hello>");

    ui.app
        .on_edited_text(Edited::failed("No editor was found.".into()));
    ui.shows("text=<Hello>");
    ui.shows("No editor was found.");
}

#[test]
fn a_deed_without_a_form_asks_as_well() {
    let mut ui = Ui::new();
    ui.key(KeyCode::Esc);
    let effects = ui.app.send_new(Some(alex().id), comment("Hi").into());
    let effects: Vec<Effect> = effects.into_iter().map(plain).collect();
    assert_eq!(effects, sends(1, "Hi", Consent::None));

    ui.answer(question());
    assert_eq!(ui.click("Yes"), sends(1, "Hi", Consent::Yes));
    ui.answer(ActionOutcome::Failed("Nothing was changed.".into()));
    ui.shows("Nothing was changed.");
    assert!(ui.app.dialogs.is_empty());
}

/// Such as while `gh` has a problem: the engine tries the login anew with a sync.
#[test]
fn a_look_that_failed_can_be_tried_again_at_once() {
    let mut ui = Ui::new();
    let ctrl = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
    ui.press(ctrl('l'));
    let (first, _) = ui.asks_to_read(0).expect("a question");
    ui.look(first, Err("The gh program doesn't answer.".into()));
    ui.shows("! The gh program doesn't answer.   Ctrl+r Try again");

    let sync = [Effect::Send(ToEngine::Sync)];
    assert_eq!(ui.press(ctrl('r')), sync);
    let (second, _) = ui.asks_to_read(0).expect("the same question");
    ui.look(second, Err("The gh program doesn't answer.".into()));
    assert_eq!(ui.click("Try again"), sync);
    assert!(ui.asks_to_read(0).is_some());
}

#[test]
fn after_a_no_to_the_word_the_form_works_again() {
    let mut ui = Ui::sent("Go");
    ui.answer(ActionOutcome::NeedsTyped {
        question: "Type production to go on.".into(),
        word: "production".into(),
    });

    assert_eq!(ui.key(KeyCode::Esc), []);

    ui.types("!");
    ui.shows("text=<Go!>");
    assert_eq!(ui.key(KeyCode::Enter), sends(2, "Go!", Consent::None));
}

/// The names in it can be long, and the end says what to type.
#[test]
fn a_long_question_leaves_room_for_the_word() {
    let mut ui = Ui::sent("Go");
    let names = (1..=60).map(|n| format!("place-number-{n}"));
    let names = names.collect::<Vec<_>>().join(", ");
    ui.answer(ActionOutcome::NeedsTyped {
        question: format!("Go to {names}? Type them all."),
        word: names,
    });
    ui.shows("> ");
    ui.shows("Cancel");
    ui.shows("Go to place-number-1,");
    assert!(!ui.text().contains("them all."));

    for _ in 0..60 {
        ui.key(KeyCode::Down);
    }
    ui.shows("them all.");
    ui.shows("Cancel");
    ui.key(KeyCode::Up);
    assert!(!ui.text().contains("them all."));
    ui.click("Read on");
    ui.shows("them all.");

    ui.types("x");
    assert_eq!(
        ui.key(KeyCode::Enter),
        sends(1, "Go", Consent::Typed("x".into()))
    );
}

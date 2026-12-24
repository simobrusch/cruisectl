//! Many random things that a user, the programs and the window can do, one after
//! the other. What the screen says about the next key must always be true.

use crossterm::event::{KeyCode, MouseEventKind};
use cruisectl::domain::{How, SessionState, Snapshot};
use cruisectl::protocol::{Input, ToEngine, ToUi};
use cruisectl::ui::app::{App, Effect};
use cruisectl::ui::keymap::KeyMap;
use cruisectl::ui::layout::Tabs;
use fastrand::Rng;
use uuid::Uuid;

use super::split_support::*;
use super::support::*;

/// The first round finds a pane that types on after the user has selected text in
/// another one.
const SEED: u64 = 0x5eed_0fba_5e5a_118f;
/// For a long run, set `RANDOM_ROUNDS`, for example to 2000.
const ROUNDS: u64 = 6;
const STEPS: usize = 30;
/// Small, since most of the time goes into drawing.
const SIZES: [(u16, u16); 4] = [(120, 24), (100, 20), (80, 20), (40, 12)];
/// What can follow `Ctrl+w`.
const PANE_KEYS: &str = "vshjklHJKLxz=<>+-1234tTnpqaabb";
/// Those that run from the beginning, and those that can start later.
const FIRST: [&str; 4] = ["alpha", "bravo", "coral", "delta"];
const LATER: [&str; 2] = ["eagle", "flint"];

#[derive(Debug, Clone, Copy)]
enum Step {
    Window(char),
    Key(KeyCode),
    WayOut,
    Command(&'static str),
    Mouse(MouseEventKind, (u16, u16)),
    /// Selects text, or moves a border or a title.
    Drag((u16, u16), (u16, u16)),
    Click((u16, u16)),
    Size((u16, u16)),
    /// The engine answers whoever waits for a new shell.
    Started(bool),
    Ended(&'static str),
    Refused(&'static str),
    Gone(&'static str),
    Paste(&'static str, bool),
    LatePaste(bool),
}

impl Step {
    /// Everything else leaves the user in navigation.
    fn may_begin_typing(self, before: &str) -> bool {
        // Above the panes and below them are things to click, and in a menu.
        let last = before.lines().count() - 1;
        let is_outside = |place: (u16, u16)| !(4..last).contains(&usize::from(place.1));
        let has_menu = before.contains("(i)");
        match self {
            Self::Click(place) | Self::Mouse(_, place) => has_menu || is_outside(place),
            Self::Drag(from, to) => has_menu || is_outside(from) || is_outside(to),
            Self::Key(_) | Self::Command(_) | Self::Started(_) => true,
            _ => has_menu,
        }
    }
}

struct Walk {
    split: Split,
    data: Snapshot,
    /// The numbers of shells that were asked for.
    asks: Vec<u64>,
    later: Vec<&'static str>,
    done: Vec<Step>,
}

fn rounds() -> u64 {
    match std::env::var("RANDOM_ROUNDS") {
        Ok(number) => number.parse().expect("RANDOM_ROUNDS is a number"),
        Err(_) => ROUNDS,
    }
}

#[test]
fn whatever_happens_keys_go_where_the_screen_says() {
    for round in 0..rounds() {
        let rng = &mut Rng::with_seed(SEED ^ round);
        let mut walk = Walk::new(rng.bool());
        for _ in 0..STEPS {
            let step = any_step(rng, walk.split.ui.size);
            let is_probed = rng.bool();
            walk.go(step, round, is_probed);
            // Selecting text ends typing, also for the pane that is clicked next.
            if matches!(step, Step::Drag(..)) && rng.bool() {
                let place = any_place(rng, walk.split.ui.size);
                walk.go(Step::Click(place), round, true);
            }
        }
    }
}

fn any_place(rng: &mut Rng, (width, height): (u16, u16)) -> (u16, u16) {
    (rng.u16(0..width), rng.u16(0..height))
}

fn any_step(rng: &mut Rng, size: (u16, u16)) -> Step {
    let shell = *rng.choice(&FIRST).expect("a shell");
    let key = rng.usize(0..PANE_KEYS.len());
    let key = PANE_KEYS.as_bytes()[key].into();
    let place = any_place(rng, size);
    let near = (
        place.0.saturating_add(rng.u16(0..9)),
        place.1 + rng.u16(0..3),
    );
    match rng.u8(0..100) {
        0..20 => Step::Window(key),
        20..34 => Step::Key(KeyCode::Char('i')),
        34..38 => Step::Key(ENTER),
        38..41 => Step::Key(KeyCode::Char('j')),
        41..44 => Step::Key(ESC),
        44..47 => Step::WayOut,
        47..49 => Step::Command(":agents"),
        49..51 => Step::Command(":shell"),
        51..52 => Step::Command(":board"),
        52..61 => Step::Click(place),
        61..76 => Step::Drag(place, near),
        76..80 => Step::Drag(place, any_place(rng, size)),
        80..81 => Step::Mouse(LEFT, place),
        81..82 => Step::Mouse(DRAG, place),
        82..83 => Step::Mouse(UP, place),
        83..84 => Step::Mouse(RIGHT, place),
        84..85 => Step::Mouse(MouseEventKind::Moved, place),
        85..86 => Step::Mouse(MouseEventKind::ScrollUp, place),
        86..89 => Step::Size(*rng.choice(&SIZES).expect("a size")),
        89..92 => Step::Started(rng.u8(0..4) > 0),
        92..93 => Step::Ended(shell),
        93..94 => Step::Refused(shell),
        94..95 => Step::Gone(shell),
        95..98 => Step::Paste(["word", "one\ntwo\n"][rng.usize(0..2)], rng.bool()),
        _ => Step::LatePaste(rng.bool()),
    }
}

impl Walk {
    /// Beginning with several panes makes the rare things less rare.
    fn new(is_together: bool) -> Self {
        let mut data = with_shells(FIRST.len());
        // Those of the demo would only make the lists longer.
        data.sessions.clear();
        data.stories.clear();
        data.prs.clear();
        data.runs.clear();
        let mut ui = Ui::with(App::new(KeyMap::default()).with_kept_panes(None));
        ui.size = SIZES[0];
        ui.app.on_message(same_version());
        ui.app.on_message(ToUi::Snapshot(Box::new(data.clone())));
        let mut split = Split::of(ui);
        if is_together {
            split.open("alpha");
            split.window("vL");
            split.open("bravo");
            split.window("vL");
            split.open("coral");
            split.window("ahab");
        }
        Self {
            split,
            data,
            asks: Vec::new(),
            later: LATER.to_vec(),
            done: Vec::new(),
        }
    }

    /// What the app does by itself. The usual [`Split::tick`] draws too often for
    /// so many steps.
    fn tick(&mut self) {
        let effects = self.split.ui.app.on_tick(now());
        self.split.take(effects);
    }

    fn key(&mut self, code: KeyCode) {
        let effects = self.split.ui.key(code);
        self.split.take(effects);
        self.tick();
    }

    fn ctrl(&mut self, key: char) {
        let effects = self.split.ui.ctrl(key);
        self.split.take(effects);
        self.tick();
    }

    fn mouse(&mut self, kind: MouseEventKind, place: (u16, u16)) {
        let effects = self.split.ui.mouse(kind, place);
        self.split.take(effects);
        self.tick();
    }

    /// A key puts some things right by itself, so there isn't one after each step.
    fn go(&mut self, step: Step, round: u64, is_probed: bool) {
        self.done.push(step);
        let before = self.split.ui.text();
        self.take(step);
        // A window that is too small says nothing.
        if before.contains(" NAV") && !step.may_begin_typing(&before) {
            let after = self.split.ui.text();
            let why = || format!("round {round}: {:?}\n{after}", self.done);
            assert!(!after.contains(" TYPING"), "{}", why());
        }
        self.check(round);
        if is_probed {
            self.check_key(round);
        }
    }

    fn drag(&mut self, from: (u16, u16), to: (u16, u16)) {
        self.mouse(LEFT, from);
        self.mouse(DRAG, to);
        self.mouse(UP, to);
    }

    fn click(&mut self, place: (u16, u16)) {
        self.mouse(LEFT, place);
        self.mouse(UP, place);
    }

    fn take(&mut self, step: Step) {
        match step {
            Step::Window(key) => {
                self.ctrl('w');
                let effects = self.split.ui.blind_key(KeyCode::Char(key));
                self.split.take(effects);
                self.tick();
            }
            Step::Key(code) => self.key(code),
            Step::WayOut => self.ctrl('q'),
            Step::Command(text) => {
                for key in text.chars().map(KeyCode::Char).chain([ENTER]) {
                    let effects = self.split.ui.blind_key(key);
                    self.split.take(effects);
                }
            }
            Step::Mouse(kind, place) => self.mouse(kind, place),
            Step::Drag(from, to) => self.drag(from, to),
            Step::Click(place) => self.click(place),
            Step::Size(size) => {
                self.split.ui.size = size;
                self.split.ui.app.on_resize();
            }
            Step::Started(works) => self.start(works),
            Step::Ended(name) => {
                self.change(name, |shell| {
                    shell.state = SessionState::Ended(How::Stopped);
                });
                self.tell(ToUi::SessionEnded { session: id(name) });
            }
            Step::Refused(name) => self.tell(ToUi::Refused {
                session: id(name),
                why: "It can not be opened.".into(),
            }),
            Step::Gone(name) => {
                self.data.shells.retain(|shell| shell.id != id(name));
                self.show_data();
            }
            Step::Paste(text, is_yes) => self.paste(text, is_yes),
            Step::LatePaste(is_yes) => self.paste_late(is_yes),
        }
        self.split.ui.buffer();
        self.tick();
        self.tick();
    }

    fn tell(&mut self, message: ToUi) {
        self.split.ui.app.on_message(message);
        self.tick();
    }

    fn show_data(&mut self) {
        self.tell(ToUi::Snapshot(Box::new(self.data.clone())));
    }

    fn change(&mut self, name: &str, change: impl Fn(&mut cruisectl::domain::Shell)) {
        let mut shells = self.data.shells.iter_mut();
        if let Some(shell) = shells.find(|shell| shell.id == id(name)) {
            change(shell);
            self.show_data();
        }
    }

    fn start(&mut self, works: bool) {
        let (Some(ask), name) = (self.asks.pop(), self.later.last().copied()) else {
            return;
        };
        let session = match name.filter(|_| works) {
            Some(name) => {
                self.later.pop();
                self.data.shells.push(shell(name));
                Ok(id(name))
            }
            None => Err("The shell can not start.".to_string()),
        };
        self.tell(ToUi::Started { ask, session });
        self.show_data();
    }

    /// The question is answered at once. It has to be about just those that the
    /// screen has named.
    fn paste(&mut self, text: &str, is_yes: bool) {
        let before = self.split.ui.text();
        let said = said(&before);
        self.split.told();
        let effects = self.split.ui.app.on_paste(text);
        self.split.take(effects);
        if self.split.ui.shows("Paste 2 lines") {
            self.answer(said, is_starting(&before), is_yes);
        } else if said > 0 {
            assert_eq!(pasted(&self.split.told()).len(), said, "{:?}", self.done);
        }
    }

    fn answer(&mut self, said: usize, is_starting: bool, is_yes: bool) {
        assert_eq!(pasted(&self.split.told()), [], "{:?}", self.done);
        if said > 0 {
            assert_eq!(self.named(), said, "{:?}", self.done);
        }
        let named = self.named();
        self.key(KeyCode::Char(if is_yes { 'y' } else { 'n' }));
        let targets = pasted(&self.split.told()).len();
        if !is_starting {
            assert_eq!(targets, if is_yes { named } else { 0 }, "{:?}", self.done);
        }
    }

    /// How many the question names.
    fn named(&self) -> usize {
        let text = self.split.ui.text();
        let into = text.split_once("Paste 2 lines into ");
        let number = into.and_then(|(_, rest)| rest.split(' ').next()?.parse().ok());
        number.unwrap_or(1)
    }

    /// The programs change what they want while the text is on its way.
    fn paste_late(&mut self, is_yes: bool) {
        let said = said(&self.split.ui.text());
        if said == 0 {
            return;
        }
        self.split.told();
        let effects = self.split.ui.app.on_paste("one\ntwo\n");
        self.split.take(effects);
        if self.split.ui.shows("Paste 2 lines") {
            return self.answer(said, false, is_yes);
        }
        for (session, number) in pasted(&self.split.told()) {
            self.tell(ToUi::AskPaste { session, number });
        }
        self.split.told();
        self.answer(said, false, is_yes);
    }

    fn check(&mut self, round: u64) {
        let told = self.split.told();
        for message in &told {
            if let ToEngine::StartShell { ask, .. } = message {
                self.asks.push(*ask);
            }
            let stops = matches!(message, ToEngine::StopSession { .. });
            assert!(!stops, "round {round}: {:?}", self.done);
        }
        self.check_kept(round);
    }

    /// Types a letter that is no command.
    fn check_key(&mut self, round: u64) {
        let before = self.split.ui.text();
        let said = said(&before);
        let effects = self.split.ui.blind_key(KeyCode::Char('z'));
        self.split.take(effects);
        let typed = self.split.typed();
        let why = || format!("round {round}: {:?}\n{before}", self.done);
        assert_eq!(typed.len(), said, "{}", why());
        for name in typed.keys() {
            assert!(self.split.is_open(name), "{name} is hidden, {}", why());
        }
    }

    fn check_kept(&mut self, round: u64) {
        for effect in std::mem::take(&mut self.split.others) {
            let Effect::KeepPanes(text) = effect else {
                continue;
            };
            let (tabs, error) = Tabs::from_json(&text);
            assert_eq!(error, None, "round {round}: {:?}", self.done);
            let again = Tabs::from_json(&tabs.to_json());
            assert_eq!(again, (tabs, None), "round {round}: {:?}", self.done);
        }
    }
}

/// Who got a text, and its number.
fn pasted(told: &[ToEngine]) -> Vec<(Uuid, u64)> {
    let told = told.iter();
    told.filter_map(|message| match message {
        ToEngine::Input {
            session,
            input: Input::Paste { number, .. },
        } => Some((*session, *number)),
        _ => None,
    })
    .collect()
}

/// How many sessions get the next key, as the screen says it.
fn said(text: &str) -> usize {
    if let Some((_, rest)) = text.split_once("TYPING IN ") {
        let number = rest.split(' ').next().expect("a number");
        return number.parse().expect("a number");
    }
    usize::from(text.contains(" TYPING ") && !is_starting(text))
}

/// What is typed for a shell that is starting has to wait.
fn is_starting(text: &str) -> bool {
    let title = text.split_once(" TYPING ").map(|(_, rest)| rest);
    let title = title.and_then(|rest| rest.split(['│', '\n']).next());
    title.is_some_and(|title| title.contains("new shell"))
}

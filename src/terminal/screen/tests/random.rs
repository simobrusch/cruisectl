//! Random output, sizes and splits. Whatever a program sends, the emulator
//! must not crash, and what the UI puts together must be what is on the screen.

use fastrand::Rng;

use super::*;
use crate::clean::clean;

const SEED: u64 = 0x5eed;
/// Takes a few seconds. For a long run, set `TERMINAL_ROUNDS`, for example to
/// 100000, and use `--release`.
const ROUNDS: u64 = 300;
const STEPS: usize = 12;

/// `#` stands for a random number.
const SEQUENCES: &[&str] = &[
    "\x1b[#A",
    "\x1b[#B",
    "\x1b[#C",
    "\x1b[#D",
    "\x1b[#E",
    "\x1b[#F",
    "\x1b[#G",
    "\x1b[#;#H",
    "\x1b[#I",
    "\x1b[#J",
    "\x1b[#K",
    "\x1b[#L",
    "\x1b[#M",
    "\x1b[#P",
    "\x1b[#S",
    "\x1b[#T",
    "\x1b[#X",
    "\x1b[#Z",
    "\x1b[#@",
    "\x1b[#a",
    "\x1b[#b",
    "\x1b[#d",
    "\x1b[#e",
    "\x1b[#g",
    "\x1b[#;#r",
    "\x1b[r",
    "\x1b[s",
    "\x1b[u",
    "\x1b[#t",
    "\x1b[#n",
    "\x1b[c",
    "\x1b[# q",
    "\x1b[#m",
    "\x1b[38;5;#m",
    "\x1b[48;2;#;#;#m",
    "\x1b[4:#m",
    "\x1b[58:5:#m",
    "\x1b[m",
    "\x1b[4h",
    "\x1b[4l",
    "\x1b[20h",
    "\x1b[?1049h",
    "\x1b[?1049l",
    "\x1b[?6h",
    "\x1b[?6l",
    "\x1b[?7h",
    "\x1b[?7l",
    "\x1b[?3h",
    "\x1b[?2026$p",
    "\x1b]133;D\x07",
    "\x1b[?#h",
    "\x1b[?#l",
    "\x1b[?25;2026h",
    "\x1b[?2026l",
    "\x1b[>#u",
    "\x1b[<#u",
    "\x1b[=#;#u",
    "\x1b[?u",
    "\x1b7",
    "\x1b8",
    "\x1bD",
    "\x1bE",
    "\x1bH",
    "\x1bM",
    "\x1bc",
    "\x1b#8",
    "\x1b(0",
    "\x1b(B",
    "\x0e",
    "\x0f",
    "\r",
    "\n",
    "\r\n",
    "\t",
    "\x08",
    "\x1b]2;title #\x07",
    "\x1b]8;;https://example.com/#\x07",
    "\x1b]8;;https://example.com/LONG#\x07",
    "\x1b]8;;\x1b\\",
    "\x1b]4;#;#\x07",
    "\x1b]10;#ff00ff\x07",
    "\x1b]7501;state=working\x07",
    "\x1bPq#\x1b\\",
    "\x1b[",
    "\x1b]",
    "\x1b",
    "\x18",
];
const TEXTS: &[&str] = &[
    "x",
    "word ",
    "世界",
    "e\u{301}",
    "\u{301}",
    "👩\u{200d}👧",
    "👍🏽",
    "\u{fe0f}",
    "नमस्ते",
    "\u{202e}",
    "    ",
    "0123456789012345678901234567890123456789",
    "\u{ad}",
    "\u{200d}",
    "\u{200c}",
    "\u{e0067}",
    "می\u{200c}خ",
    "❤\u{fe0f}",
    "1\u{fe0f}\u{20e3}",
    "\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}",
    "\u{115f}",
    "ﷺ",
];

fn rounds() -> u64 {
    match std::env::var("TERMINAL_ROUNDS") {
        Ok(number) => number.parse().expect("TERMINAL_ROUNDS is a number"),
        Err(_) => ROUNDS,
    }
}

fn number(random: &mut Rng) -> u16 {
    match random.u8(..10) {
        0..=5 => random.u16(..6),
        6..=8 => random.u16(..200),
        _ => u16::MAX,
    }
}

fn output(random: &mut Rng) -> Vec<u8> {
    let mut output = Vec::new();
    for _ in 0..random.usize(1..40) {
        match random.u8(..20) {
            0 => output.push(random.u8(..)),
            1..=6 => output.extend(TEXTS[random.usize(..TEXTS.len())].bytes()),
            _ => {
                let mut parts = SEQUENCES[random.usize(..SEQUENCES.len())].split('#');
                let first = parts.next().unwrap_or_default();
                output.extend(first.replace("LONG", &"x".repeat(2_000)).bytes());
                for part in parts {
                    output.extend(number(random).to_string().bytes());
                    output.extend(part.replace("LONG", &"x".repeat(2_000)).bytes());
                }
            }
        }
    }
    output
}

fn random_size(random: &mut Rng) -> Size {
    match random.u8(..4) {
        0 => size(random.u16(..4), random.u16(..4)),
        1 if random.u8(..20) == 0 => size(random.u16(..), random.u16(..)),
        _ => size(random.u16(..100), random.u16(..40)),
    }
}

fn assert_sound(row: &Row, size: Size) {
    assert!(row.width() <= size.columns, "{row:?}");
    let text = row.text();
    assert_eq!(clean(&text), text, "something is hidden");
    for run in &row.runs {
        assert!(!run.text.contains(char::is_control), "{run:?}");
        let width: u16 = run.cells().map(|(_, width)| width).sum();
        assert_eq!(width, run.width, "{run:?}");
    }
}

fn assert_sound_view(view: &View) {
    assert_eq!(view.rows.len(), usize::from(view.size.rows));
    assert!(view.cursor.row < view.size.rows && view.cursor.column < view.size.columns);
    for row in &view.rows {
        assert_sound(row, view.size);
    }
}

/// A message about the view stays small, and no step of the program costs much.
fn assert_sound_size(screen: &mut Screen, view: &View) {
    let json = serde_json::to_string(view).expect("json").len();
    let links = 600 * 1024;
    assert!(json < 2_000 + links + 90 * cells(view.size), "{json} bytes");
    let program = screen.program_size();
    let emulator = &mut screen.parts.as_mut().expect("no crash").emulator;
    let most = usize::from(program.columns);
    assert!(emulator.heaviest <= most, "{} cells", emulator.heaviest);
    emulator.heaviest = 0;
}

/// No answer holds a text that the program chose.
fn assert_harmless(effects: &[Effect]) {
    for effect in effects {
        assert_ne!(effect, &Effect::Broken);
        if let Effect::Answer(answer) = effect {
            let answer = String::from_utf8_lossy(answer);
            let chosen = ["title", "example", "word", "x"];
            assert!(
                !chosen.iter().any(|text| answer.contains(text)),
                "{answer:?}"
            );
        }
    }
}

/// Feeds two screens the same with different splits.
fn round(random: &mut Rng) {
    let start = random_size(random);
    let scrollback = [0, 1, 50][random.usize(..3)];
    let mut whole = Screen::new(start, scrollback);
    let mut split = Screen::new(start, scrollback);
    let mut shown = whole.view();
    for _ in 0..random.usize(1..=STEPS) {
        if random.u8(..3) == 0 {
            let size = random_size(random);
            assert_eq!((whole.resize(size), split.resize(size)), (vec![], vec![]));
        }
        if random.u8(..8) == 0 {
            whole.end_update();
            split.end_update();
        }
        let output = output(random);
        assert_harmless(&whole.feed(&output));
        for piece in output.chunks(random.usize(1..8)) {
            assert_harmless(&split.feed(piece));
        }
        let view = whole.view();
        assert_sound_view(&view);
        // After a jump, the numbers depend on the pieces.
        let other = split.view();
        let first = view.first;
        assert_eq!(view, View { first, ..other });
        view.changes_since(&shown).apply(&mut shown);
        assert_eq!(shown, view);
        assert_sound_size(&mut whole, &view);
        let history = above(&mut whole, 60);
        let other = above(&mut split, 60);
        assert_eq!((&history.rows, history.more), (&other.rows, other.more));
        for row in &history.rows {
            assert_sound(row, whole.program_size());
        }
    }
}

#[test]
fn random_output_never_crashes_and_every_change_arrives() {
    for index in 0..rounds() {
        let seed = SEED + index;
        let result = std::panic::catch_unwind(|| round(&mut Rng::with_seed(seed)));
        assert!(result.is_ok(), "round {index} failed");
    }
}

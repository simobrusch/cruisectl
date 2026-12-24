//! How an open terminal looks.

use super::terminal_support::*;

const OUTPUT: &str = "\x1b]0;~/work/api\x07$ ls\n\
    \x1b[34mdocs\x1b[0m  \x1b[1;32mrun.sh\x1b[0m  日本語.txt  \u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467} family\n\
    $ cargo test\n\
    test result: \x1b[32mok\x1b[0m. 12 passed\n\
    $ ";

fn sizes(name: &str, look: impl Fn((u16, u16)) -> Running) {
    for size in [(80, 24), (160, 45)] {
        let name = format!("{name}_{}x{}", size.0, size.1);
        insta::assert_snapshot!(name, look(size).ui.text());
    }
}

#[test]
fn typing_looks_like_this() {
    sizes("typing", |size| Running::typing(OUTPUT, size));
}

#[test]
fn navigation_looks_like_this() {
    sizes("navigation", |size| Running::open(OUTPUT, size));
}

#[test]
fn reading_looks_like_this() {
    sizes("reading", |size| {
        let mut open = Running::open(OUTPUT, size);
        let lines: String = (1..=99).map(|n| format!("row {n}\n")).collect();
        open.write(&lines);
        open.ui
            .keys("kkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkk");
        open.load();
        open.ui.ctrl('u');
        open
    });
}

#[test]
fn a_question_looks_like_this() {
    sizes("paste", |size| {
        let mut open = Running::typing(OUTPUT, size);
        open.ui.app.on_paste("cd /tmp\nrm notes.txt\n");
        open
    });
}

/// Every column in the window belongs to exactly one thing.
#[test]
fn nothing_leaves_the_place_of_the_program() {
    let hostile = "\x1b[?1049h\x1b[1;1H\x1b[999;999Hend\x1b[1;1H日日\u{202e}\x1b]52;c;aGk=\x07\
        \x1b[?25l\x1b[3J\x1bcover";
    for size in [(80, 24), (160, 45)] {
        let clean = Running::typing("", size).ui.lines();
        let open = Running::typing(hostile, size);
        let lines = open.ui.lines();
        assert_eq!(lines[..3], clean[..3]);
        assert_eq!(lines.last(), clean.last());
        for cell in open.ui.buffer().content {
            assert!(!cell.symbol().contains(char::is_control));
        }
    }
}

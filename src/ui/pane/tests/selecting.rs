//! What the mouse has marked on the screen is what gets copied, whatever the
//! program does meanwhile.

use ratatui::buffer::Cell;
use ratatui::style::Color;

use super::*;

/// The program has this size, and at most so many lines above the screen. The pane
/// has asked for the usual size.
fn open_in(size: Size, history: usize, output: &str) -> (Screen, Pane) {
    let mut screen = Screen::new(size, history);
    write(&mut screen, output);
    let mut pane = Pane::new(Uuid::max(), SIZE);
    pane.on_tick(true, NOW);
    show(&mut screen, &mut pane);
    (screen, pane)
}

fn write(screen: &mut Screen, output: &str) {
    screen.feed(output.replace('\n', "\r\n").as_bytes());
}

/// The engine answers what the pane asks for now.
fn answer(screen: &mut Screen, pane: &mut Pane) -> usize {
    let mut lines = 0;
    for message in pane.on_tick(true, NOW) {
        if let ToEngine::History { before, count, .. } = message {
            let page = screen.history(before, count);
            lines += page.rows.len();
            pane.on_history(before, page);
        }
    }
    lines
}

fn point(pane: &mut Pane, kind: MouseEventKind, (column, row): (u16, u16), area: Rect) {
    let event = MouseEvent {
        kind,
        column: area.x + column,
        row: area.y + row,
        modifiers: KeyModifiers::NONE,
    };
    pane.on_mouse(event, area);
}

/// The rows of the pane, and what is marked in them.
fn look(pane: &Pane, area: Rect) -> (Vec<String>, String) {
    let mut terminal = Terminal::new(TestBackend::new(60, 20)).expect("a terminal");
    let draw =
        |frame: &mut ratatui::Frame| pane.draw(frame, area, Theme::default(), true, Rect::ZERO);
    terminal.draw(draw).expect("draw");
    let buffer = terminal.backend().buffer();
    let row = |y, is_marked: bool| {
        let cells = area.columns().map(|column| &buffer[(column.x, y)]);
        let has_mark = |cell: &&Cell| cell.bg != Color::Reset || !cell.modifier.is_empty();
        let cells = cells.filter(|cell| !is_marked || has_mark(cell));
        let text: String = cells.map(Cell::symbol).collect();
        text.trim_end().to_string()
    };
    let rows = area.rows().map(|line| row(line.y, false)).collect();
    let marked: Vec<String> = area.rows().map(|line| row(line.y, true)).collect();
    (rows, marked.join("\n").trim_matches('\n').to_string())
}

fn copied(pane: &mut Pane) -> String {
    match pane.on_cmd(Cmd::Copy) {
        Wish::Copy(text) => text,
        other => panic!("{other:?}"),
    }
}

#[test]
fn older_lines_that_arrive_do_not_move_the_start() {
    let (mut screen, mut pane) = open(&many(90));
    mouse(&mut pane, DOWN, (0, 0));
    mouse(&mut pane, DRAG, (3, 1));
    assert!(answer(&mut screen, &mut pane) > 0);
    mouse(&mut pane, DRAG, (6, 3));
    mouse(&mut pane, UP, (6, 3));

    let (_, marked) = look(&pane, AREA);
    assert_eq!(marked, "line 86\nline 87\nline 88\nline 89");
    assert_eq!(copied(&mut pane), marked);
}

/// Older lines can also arrive before the pointer moves, if the user reads.
#[test]
fn the_start_stays_while_older_lines_arrive_before_the_first_move() {
    let (mut screen, mut pane) = open(&many(90));
    mouse(&mut pane, MouseEventKind::ScrollUp, (0, 0));
    let (rows, _) = look(&pane, AREA);
    mouse(&mut pane, DOWN, (0, 0));
    assert!(answer(&mut screen, &mut pane) > 0);
    mouse(&mut pane, DRAG, (6, 1));

    assert_eq!(copied(&mut pane), rows[..2].join("\n"));
}

/// The user has pressed the button on a text, and not on a place of the screen.
#[test]
fn the_start_is_the_text_under_the_button_and_not_what_came_there_since() {
    for lines in [2, 40, 1_000] {
        // Then the oldest lines are cut off.
        let (mut screen, mut pane) = open_in(SIZE, 20, &many(90));
        mouse(&mut pane, DOWN, (0, 1));
        write(&mut screen, &"new\n".repeat(lines));
        show(&mut screen, &mut pane);
        mouse(&mut pane, DRAG, (6, 2));
        answer(&mut screen, &mut pane);
        write(&mut screen, "\x1b[2J\x1b[Hnothing is left");
        show(&mut screen, &mut pane);
        mouse(&mut pane, DRAG, (6, 3));
        answer(&mut screen, &mut pane);
        mouse(&mut pane, UP, (6, 3));

        let (_, marked) = look(&pane, AREA);
        assert_eq!(marked, "line 87\nline 88\nline 89", "after {lines} lines");
        assert_eq!(copied(&mut pane), marked);
    }
}

#[test]
fn the_wheel_goes_on_with_a_selection() {
    let (mut screen, mut pane) = open(&many(90));
    mouse(&mut pane, DOWN, (6, 4));
    mouse(&mut pane, DRAG, (3, 4));
    answer(&mut screen, &mut pane);
    mouse(&mut pane, MouseEventKind::ScrollUp, (3, 4));
    mouse(&mut pane, DRAG, (0, 4));
    mouse(&mut pane, UP, (0, 4));

    assert_eq!(copied(&mut pane), "line 87\nline 88\nline 89\nline 90");
}

/// The text of the command isn't the one under the button.
#[test]
fn a_command_ends_what_the_button_began() {
    let (mut screen, mut pane) = open(&many(90));
    mouse(&mut pane, DOWN, (0, 0));
    write(&mut screen, "new\nnew\n");
    show(&mut screen, &mut pane);
    pane.on_cmd(Cmd::MoveUp);
    mouse(&mut pane, DRAG, (3, 3));

    assert_eq!(copied(&mut pane), "new");
}

/// Another window can be larger, and the program has its size then.
#[test]
fn a_part_of_a_larger_program_stands_still_while_the_user_selects() {
    let size = Size {
        columns: 50,
        rows: 12,
    };
    let lines: Vec<String> = (1..=11).map(|line| format!("{line:-<45}")).collect();
    let (mut screen, mut pane) = open_in(size, 100, &lines.join("\n"));
    let area = Rect::new(2, 3, 20, 5);
    let (before, _) = look(&pane, area);
    assert!(before[4].starts_with("-----"), "{before:?}");

    point(&mut pane, DOWN, (4, 3), area);
    for to in [(6, 3), (2, 1), (0, 0), (9, 3)] {
        point(&mut pane, DRAG, to, area);
        assert_eq!(look(&pane, area).0, before, "at {to:?}");
        answer(&mut screen, &mut pane);
    }
    point(&mut pane, UP, (9, 3), area);

    let (rows, marked) = look(&pane, area);
    assert_eq!(rows, before);
    assert_eq!(marked, "------");
    assert_eq!(copied(&mut pane), marked);
}

/// The right end of a program that is wider than all of our panes.
#[test]
fn every_column_of_a_wider_program_can_be_selected() {
    let size = Size {
        columns: 100,
        ..SIZE
    };
    let (_, mut pane) = open_in(size, 100, &format!("{:90}end", "begin"));
    let (rows, _) = look(&pane, AREA);
    let column = u16::try_from(rows[0].find("end").expect("the end")).expect("small");
    point(&mut pane, DOWN, (column, 0), AREA);
    point(&mut pane, DRAG, (column + 2, 0), AREA);

    assert_eq!(copied(&mut pane), "end");
}

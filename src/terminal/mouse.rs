//! Clicks, drags and the wheel on their way to a program.

use serde::{Deserialize, Serialize};

use super::Size;
use super::keys::{Held, Key, KeyName, encode_key};
use super::view::{Modes, MouseEvents, MouseFormat};

const MOVES: u8 = 32;
const NO_BUTTON: u8 = 3;
/// The last column or row that fits into a byte.
const LAST: u16 = 255 - 32;
/// How many lines one step of the wheel moves in a program without a mouse.
const WHEEL_LINES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MouseInput {
    pub action: MouseAction,
    /// Both from 0.
    pub column: u16,
    pub row: u16,
    pub held: Held,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseAction {
    Press(Button),
    Release(Button),
    Drag(Button),
    Move,
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Button {
    Left,
    Middle,
    Right,
}

/// `None` if the program didn't ask for this. A place outside of the program's
/// screen is brought to its edge.
pub fn encode_mouse(input: MouseInput, modes: Modes, screen: Size) -> Option<Vec<u8>> {
    let wanted = match input.action {
        MouseAction::Move => modes.mouse == MouseEvents::All,
        MouseAction::Drag(_) => {
            matches!(modes.mouse, MouseEvents::ClicksAndDrags | MouseEvents::All)
        }
        _ => modes.mouse != MouseEvents::None,
    };
    if !wanted {
        return wheel_as_arrows(input.action, modes);
    }
    // Programs count from 1.
    let column = input.column.saturating_add(1).min(screen.columns);
    let row = input.row.saturating_add(1).min(screen.rows);
    let code = code(input.action) + modifiers(input.held);
    let released = matches!(input.action, MouseAction::Release(_));
    match modes.mouse_format {
        MouseFormat::Digits => {
            let end = if released { 'm' } else { 'M' };
            Some(format!("\x1b[<{code};{column};{row}{end}").into_bytes())
        }
        // The old forms can't tell which button was released. It is told at
        // any place, or the program would think that the button is still down.
        MouseFormat::Bytes if released => {
            let code = NO_BUTTON + modifiers(input.held);
            old_form([code.into(), column.min(LAST), row.min(LAST)], false)
        }
        format => {
            let code = if released {
                NO_BUTTON + modifiers(input.held)
            } else {
                code
            };
            let numbers = [code.into(), column, row];
            old_form(numbers, format == MouseFormat::Characters)
        }
    }
}

fn code(action: MouseAction) -> u8 {
    let number = |button| match button {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
    };
    match action {
        MouseAction::Press(button) | MouseAction::Release(button) => number(button),
        MouseAction::Drag(button) => number(button) + MOVES,
        MouseAction::Move => NO_BUTTON + MOVES,
        MouseAction::WheelUp => 64,
        MouseAction::WheelDown => 65,
        MouseAction::WheelLeft => 66,
        MouseAction::WheelRight => 67,
    }
}

fn modifiers(held: Held) -> u8 {
    let add = |key, value| if held.has(key) { value } else { 0 };
    add(Held::SHIFT, 4) + add(Held::ALT, 8) + add(Held::CTRL, 16)
}

/// Each number as one byte, or as one character of at most two bytes.
/// `None` for places too far out.
fn old_form(numbers: [u16; 3], characters: bool) -> Option<Vec<u8>> {
    let mut bytes = b"\x1b[M".to_vec();
    for number in numbers {
        let value = number.checked_add(32)?;
        if characters {
            let character = char::from_u32(value.into()).filter(|c| c.len_utf8() <= 2)?;
            bytes.extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());
        } else {
            bytes.push(u8::try_from(value).ok()?);
        }
    }
    Some(bytes)
}

fn wheel_as_arrows(action: MouseAction, modes: Modes) -> Option<Vec<u8>> {
    let name = match action {
        MouseAction::WheelUp => KeyName::Up,
        MouseAction::WheelDown => KeyName::Down,
        _ => return None,
    };
    let scrolls = modes.mouse == MouseEvents::None && modes.alternate_screen;
    let arrow = encode_key(Key::new(name), modes);
    (scrolls && modes.wheel_as_arrows).then(|| arrow.repeat(WHEEL_LINES))
}

#[cfg(test)]
mod tests;

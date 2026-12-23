//! What programs want to know about keys, after the
//! [keyboard protocol of Kitty](https://sw.kovidgoyal.net/kitty/keyboard-protocol/).
//!
//! The emulator can do this too, but its version 0.26 crashes when a program
//! asks for it too often.

/// More drop the oldest one.
const MAX_DEPTH: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KeyboardOrder {
    Tell,
    Push(u8),
    Pop(u16),
    Set(u8, SetHow),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SetHow {
    Replace,
    Add,
    Remove,
}

/// The flags of a screen. The main and the alternate one have their own.
#[derive(Debug, Default)]
pub(super) struct Keyboard {
    main: Vec<u8>,
    alternate: Vec<u8>,
}

impl Keyboard {
    pub(super) fn flags(&self, alternate: bool) -> u8 {
        let stack = if alternate {
            &self.alternate
        } else {
            &self.main
        };
        stack.last().copied().unwrap_or(0)
    }

    pub(super) fn change(&mut self, alternate: bool, order: KeyboardOrder) {
        let now = self.flags(alternate);
        let stack = if alternate {
            &mut self.alternate
        } else {
            &mut self.main
        };
        match order {
            KeyboardOrder::Tell => {}
            KeyboardOrder::Push(flags) => {
                if stack.len() >= MAX_DEPTH {
                    stack.remove(0);
                }
                stack.push(flags);
            }
            KeyboardOrder::Pop(count) => {
                stack.truncate(stack.len().saturating_sub(usize::from(count)));
            }
            KeyboardOrder::Set(flags, how) => {
                stack.pop();
                stack.push(match how {
                    SetHow::Replace => flags,
                    SetHow::Add => now | flags,
                    SetHow::Remove => now & !flags,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests;

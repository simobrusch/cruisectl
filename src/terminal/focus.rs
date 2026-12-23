//! Tells a program whether the user looks at it.

use super::view::Modes;

/// `None` if the program doesn't want to know.
pub fn encode_focus(has_focus: bool, modes: Modes) -> Option<Vec<u8>> {
    let bytes = if has_focus { b"\x1b[I" } else { b"\x1b[O" };
    modes.focus.then(|| bytes.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_program_that_asked_is_told() {
        let modes = Modes {
            focus: true,
            ..Modes::default()
        };

        assert_eq!(encode_focus(true, modes).as_deref(), Some(&b"\x1b[I"[..]));
        assert_eq!(encode_focus(false, modes).as_deref(), Some(&b"\x1b[O"[..]));
        assert_eq!(encode_focus(true, Modes::default()), None);
    }
}

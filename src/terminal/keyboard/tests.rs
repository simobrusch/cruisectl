use super::KeyboardOrder::*;
use super::*;

fn after(orders: &[KeyboardOrder]) -> Keyboard {
    let mut keyboard = Keyboard::default();
    for order in orders {
        keyboard.change(false, *order);
    }
    keyboard
}

#[test]
fn a_program_gets_back_what_was_before() {
    assert_eq!(after(&[]).flags(false), 0);
    assert_eq!(after(&[Push(1), Push(5)]).flags(false), 5);
    assert_eq!(after(&[Push(1), Push(5), Pop(1)]).flags(false), 1);
    assert_eq!(after(&[Push(1), Push(5), Pop(9)]).flags(false), 0);
}

#[test]
fn flags_can_be_replaced_added_and_removed() {
    let set = |flags, how| after(&[Push(3), Set(flags, how)]).flags(false);

    assert_eq!(set(4, SetHow::Replace), 4);
    assert_eq!(set(4, SetHow::Add), 7);
    assert_eq!(set(1, SetHow::Remove), 2);
    assert_eq!(after(&[Set(1, SetHow::Replace), Tell]).flags(false), 1);
}

#[test]
fn only_the_newest_32_are_kept() {
    let mut keyboard = Keyboard::default();
    for _ in 0..5_000 {
        keyboard.change(false, Push(1));
    }
    keyboard.change(false, Push(2));

    assert_eq!(keyboard.main.len(), MAX_DEPTH);
    assert_eq!(keyboard.flags(false), 2);
}

#[test]
fn each_screen_has_its_own_flags() {
    let mut keyboard = after(&[Push(1)]);
    keyboard.change(true, Push(2));

    assert_eq!((keyboard.flags(false), keyboard.flags(true)), (1, 2));
}

//! Which part of a long row of things is visible.

use std::ops::Range;

/// Which of `count` things fit into `room`, given the gap between them. Asks
/// only for the sizes near the result, because they can be slow to find out.
/// Each thing has a size of at least 1.
///
/// Starts at `first` as last time and moves only as far as needed to show the
/// one with the cursor, or to leave no room unused at the end. Never empty
/// unless there is nothing at all.
pub(super) fn window(
    count: usize,
    size: impl Fn(usize) -> usize,
    gap: usize,
    room: usize,
    first: usize,
    cursor: Option<usize>,
) -> Range<usize> {
    let end_from = |first: usize| {
        let mut used = 0;
        let fitting = (first..count).take_while(|index| {
            used += size(*index) + gap;
            used <= room + gap
        });
        (first + fitting.count().max(1)).min(count)
    };
    let mut first = first.min(count.saturating_sub(1));
    if let Some(cursor) = cursor.filter(|cursor| *cursor < count) {
        let most = ((room + gap) / (1 + gap)).max(1);
        first = first.clamp((cursor + 1).saturating_sub(most), cursor);
        while end_from(first) <= cursor {
            first += 1;
        }
    }
    while first > 0 && end_from(first - 1) == count {
        first -= 1;
    }
    first..end_from(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn window(
        sizes: &[usize],
        gap: usize,
        room: usize,
        first: usize,
        cursor: Option<usize>,
    ) -> Range<usize> {
        super::window(sizes.len(), |index| sizes[index], gap, room, first, cursor)
    }

    #[test]
    fn it_asks_only_for_sizes_near_the_result() {
        for (first, cursor) in [(0, 0), (0, 999), (999, 0), (500, 501), (0, 500)] {
            let asked = RefCell::new(Vec::new());
            let size = |index| {
                asked.borrow_mut().push(index);
                3
            };
            let visible = super::window(1000, size, 1, 20, first, Some(cursor));
            assert_eq!(visible.len(), 5);
            assert!(visible.contains(&cursor));
            let mut asked = asked.into_inner();
            asked.sort_unstable();
            asked.dedup();
            assert!(asked.len() <= 20, "{first} {cursor}: {asked:?}");
        }
    }

    #[test]
    fn it_moves_only_as_far_as_needed() {
        let sizes = [2, 2, 2, 2, 2];
        for (first, cursor, visible) in [
            (0, Some(0), 0..2),
            (0, Some(2), 1..3),
            (2, Some(3), 2..4),
            (3, Some(1), 1..3),
            (2, None, 2..4),
            (9, None, 3..5),
        ] {
            // Two of them and the gap take five.
            assert_eq!(window(&sizes, 1, 5, first, cursor), visible);
        }
    }

    #[test]
    fn something_is_visible_even_without_room() {
        assert_eq!(window(&[9, 9], 1, 3, 0, Some(1)), 1..2);
        assert_eq!(window(&[], 1, 3, 4, Some(2)), 0..0);
    }

    #[test]
    fn different_sizes_are_added_up() {
        assert_eq!(window(&[1, 5, 1, 1], 1, 5, 0, Some(3)), 2..4);
        assert_eq!(window(&[1, 1, 1, 5], 1, 5, 0, None), 0..3);
    }
}

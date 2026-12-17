//! Reordering tabs by dragging: the dragged tab takes the place of the one it is dropped on.

/// Moves the item at `from` to position `to` (the slot of the tab it was dropped on; past
/// the end means last). Returns where `active` (the index of the active item before the
/// move) is afterwards, so the same tab stays active.
pub fn move_item<T>(items: &mut Vec<T>, from: usize, to: usize, active: usize) -> usize {
    if from >= items.len() {
        return active;
    }
    let to = to.min(items.len() - 1);
    if from == to {
        return active;
    }
    let item = items.remove(from);
    items.insert(to, item);
    if active == from {
        to
    } else if from < active && active <= to {
        active - 1
    } else if to <= active && active < from {
        active + 1
    } else {
        active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn moves_and_keeps_the_active_tab() {
        let mut v = vec!['a', 'b', 'c', 'd'];
        // Drag "a" onto "c": a lands in c's slot, c shifts left.
        assert_eq!(move_item(&mut v, 0, 2, 0), 2);
        assert_eq!(v, ['b', 'c', 'a', 'd']);
        // Drag "d" onto "b"; active was "c" (index 1), which shifts right.
        assert_eq!(move_item(&mut v, 3, 0, 1), 2);
        assert_eq!(v, ['d', 'b', 'c', 'a']);
        // Past the end means last; the moved tab stays the active one.
        assert_eq!(move_item(&mut v, 0, 99, 0), 3);
        assert_eq!(v, ['b', 'c', 'a', 'd']);
        // Active between from and to shifts left.
        assert_eq!(move_item(&mut v, 0, 2, 1), 0);
        assert_eq!(v, ['c', 'a', 'b', 'd']);
        // No-ops.
        assert_eq!(move_item(&mut v, 1, 1, 3), 3);
        assert_eq!(move_item(&mut v, 9, 0, 2), 2);
        assert_eq!(v, ['c', 'a', 'b', 'd']);
    }
}

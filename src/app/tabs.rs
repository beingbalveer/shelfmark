use std::path::{Path, PathBuf};

use crate::store::ViewMode;

/// Maximum number of closed tabs remembered for `⌘⇧T`.
pub(super) const REOPEN_LIMIT: usize = 10;

/// A tab that was closed and can be reopened with its path, mode, and
/// best-effort preview scroll position.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ClosedTab {
    pub(super) path: PathBuf,
    pub(super) mode: ViewMode,
    /// Vertical preview scroll offset in pixels, captured at close time.
    pub(super) scroll_y: Option<f32>,
}

/// Bounded LIFO list of recently closed tabs.
#[derive(Debug, Default)]
pub(super) struct ReopenStack {
    entries: Vec<ClosedTab>,
}

impl ReopenStack {
    /// Adds a tab as the most recent entry. Re-closing a path that is already
    /// in the stack moves it to the top instead of duplicating it.
    pub(super) fn push(&mut self, tab: ClosedTab) {
        self.entries.retain(|entry| entry.path != tab.path);
        self.entries.push(tab);
        if self.entries.len() > REOPEN_LIMIT {
            let excess = self.entries.len() - REOPEN_LIMIT;
            self.entries.drain(..excess);
        }
    }

    pub(super) fn pop(&mut self) -> Option<ClosedTab> {
        self.entries.pop()
    }

    /// Drops a path from the stack, used when the file is opened normally so a
    /// later reopen does not resurrect a stale duplicate.
    pub(super) fn forget(&mut self, path: &Path) {
        self.entries.retain(|entry| entry.path != path);
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Destination index for a tab dragged from `from` onto `to`.
///
/// A rightward drag lands after the target and a leftward drag lands before
/// it. Pinned tabs stay inside the leading pinned block, and unpinned tabs
/// cannot move into it.
pub(super) fn move_index(from: usize, to: usize, pinned_count: usize) -> Option<usize> {
    if from == to {
        return None;
    }
    let target = if from < pinned_count {
        to.min(pinned_count.saturating_sub(1))
    } else {
        to.max(pinned_count)
    };
    (target != from).then_some(target)
}

/// Destination index for a pin toggle: pinning joins the end of the pinned
/// block, unpinning joins the start of the unpinned block.
pub(super) fn repin_index(index: usize, pinned_count: usize, pin: bool) -> usize {
    if pin {
        index.min(pinned_count)
    } else if index < pinned_count {
        pinned_count.saturating_sub(1)
    } else {
        index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed(path: &str, mode: ViewMode) -> ClosedTab {
        ClosedTab {
            path: PathBuf::from(path),
            mode,
            scroll_y: None,
        }
    }

    #[test]
    fn reopen_stack_is_lifo() {
        let mut stack = ReopenStack::default();
        stack.push(closed("/a.md", ViewMode::Preview));
        stack.push(closed("/b.md", ViewMode::Edit));

        assert_eq!(stack.pop().unwrap().path, PathBuf::from("/b.md"));
        assert_eq!(stack.pop().unwrap().mode, ViewMode::Preview);
        assert!(stack.pop().is_none());
    }

    #[test]
    fn reopen_stack_is_bounded() {
        let mut stack = ReopenStack::default();
        for index in 0..REOPEN_LIMIT + 4 {
            stack.push(closed(&format!("/{index}.md"), ViewMode::Preview));
        }

        assert_eq!(stack.len(), REOPEN_LIMIT);
        // The oldest entries were dropped.
        let mut paths = Vec::new();
        while let Some(entry) = stack.pop() {
            paths.push(entry.path);
        }
        assert_eq!(
            paths.first().unwrap(),
            &PathBuf::from(format!("/{}.md", REOPEN_LIMIT + 3))
        );
        assert_eq!(paths.last().unwrap(), &PathBuf::from("/4.md"));
    }

    #[test]
    fn reclosing_a_path_moves_it_to_the_top_without_duplicating() {
        let mut stack = ReopenStack::default();
        stack.push(closed("/a.md", ViewMode::Preview));
        stack.push(closed("/b.md", ViewMode::Edit));
        stack.push(closed("/a.md", ViewMode::Edit));

        assert_eq!(stack.len(), 2);
        assert_eq!(stack.pop().unwrap().mode, ViewMode::Edit);
        assert_eq!(stack.pop().unwrap().path, PathBuf::from("/b.md"));
    }

    #[test]
    fn forgetting_a_path_drops_it_from_the_stack() {
        let mut stack = ReopenStack::default();
        stack.push(closed("/a.md", ViewMode::Preview));
        stack.push(closed("/b.md", ViewMode::Preview));

        stack.forget(Path::new("/a.md"));

        assert_eq!(stack.len(), 1);
        assert_eq!(stack.pop().unwrap().path, PathBuf::from("/b.md"));
    }

    #[test]
    fn moving_right_lands_after_the_target() {
        assert_eq!(move_index(0, 2, 0), Some(2));
        assert_eq!(move_index(1, 3, 0), Some(3));
    }

    #[test]
    fn moving_left_lands_before_the_target() {
        assert_eq!(move_index(2, 0, 0), Some(0));
        assert_eq!(move_index(3, 1, 0), Some(1));
        assert_eq!(move_index(1, 1, 0), None);
    }

    #[test]
    fn pinned_tabs_stay_in_the_pinned_block() {
        // [P0, P1, U2, U3] with two pinned tabs.
        assert_eq!(move_index(0, 3, 2), Some(1));
        assert_eq!(move_index(1, 2, 2), None);
        // Unpinned tabs cannot move into the pinned block.
        assert_eq!(move_index(3, 0, 2), Some(2));
        assert_eq!(move_index(3, 1, 2), Some(2));
    }

    #[test]
    fn all_pinned_tabs_can_still_reorder() {
        assert_eq!(move_index(0, 3, 4), Some(3));
        assert_eq!(move_index(3, 0, 4), Some(0));
    }

    #[test]
    fn repin_index_moves_between_blocks() {
        // Pinning an unpinned tab at the end of four tabs with two pinned.
        assert_eq!(repin_index(3, 2, true), 2);
        // Unpinning a pinned tab joins the start of the unpinned block.
        assert_eq!(repin_index(0, 2, false), 1);
        // Toggling in the wrong direction is a no-op.
        assert_eq!(repin_index(1, 2, true), 1);
        assert_eq!(repin_index(3, 2, false), 3);
    }
}

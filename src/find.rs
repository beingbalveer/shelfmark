//! In-document find helpers.
//!
//! Matching is case-insensitive for ASCII and exact for everything else, and
//! every range is a UTF-8 byte range into the haystack, so the result can be
//! handed to `TextViewState::set_range_highlights` without conversion.
//!
//! Lowercasing is byte-preserving: only ASCII letters change, so offsets stay
//! valid even when the text contains multi-byte characters.

use std::ops::Range;

/// Case-insensitive (ASCII only) non-overlapping matches of `needle`.
pub fn find_matches(haystack: &str, needle: &str) -> Vec<Range<usize>> {
    if needle.is_empty() {
        return Vec::new();
    }

    let haystack = ascii_lowercase(haystack);
    let needle = ascii_lowercase(needle);
    let mut matches = Vec::new();
    let mut start = 0usize;

    while start + needle.len() <= haystack.len() {
        if haystack[start..].starts_with(&needle) {
            matches.push(start..start + needle.len());
            start += needle.len();
        } else {
            start += 1;
        }
    }

    matches
}

/// Wraps `current` by one step through `len` matches.
///
/// `None` when there is nothing to step through.
pub fn step_index(len: usize, current: usize, forward: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(if forward {
        (current + 1) % len
    } else {
        (current + len - 1) % len
    })
}

fn ascii_lowercase(value: &str) -> Vec<u8> {
    value
        .bytes()
        .map(|byte| byte.to_ascii_lowercase())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{find_matches, step_index};

    #[test]
    fn an_empty_needle_has_no_matches() {
        assert!(find_matches("anything", "").is_empty());
        assert!(find_matches("", "").is_empty());
    }

    #[test]
    fn matching_is_ascii_case_insensitive() {
        assert_eq!(find_matches("Hello WORLD", "world"), vec![6..11]);
        assert_eq!(find_matches("aaa", "A"), vec![0..1, 1..2, 2..3]);
        assert_eq!(
            find_matches("abc", "abd"),
            Vec::<std::ops::Range<usize>>::new()
        );
    }

    #[test]
    fn adjacent_and_repeated_matches_do_not_overlap() {
        assert_eq!(find_matches("aaaa", "aa"), vec![0..2, 2..4]);
        assert_eq!(find_matches("foo bar foo", "foo"), vec![0..3, 8..11]);
    }

    #[test]
    fn non_ascii_offsets_stay_on_character_boundaries() {
        // "Ä" is exact-matched only, so the first occurrence is skipped when
        // the needle uses the lowercase form.
        assert_eq!(find_matches("Ärger ärger", "ärger"), vec![7..13]);
        assert_eq!(find_matches("🙂x🙂", "🙂"), vec![0..4, 5..9]);
    }

    #[test]
    fn stepping_wraps_in_both_directions() {
        assert_eq!(step_index(0, 0, true), None);
        assert_eq!(step_index(0, 0, false), None);
        assert_eq!(step_index(1, 0, true), Some(0));
        assert_eq!(step_index(1, 0, false), Some(0));
        assert_eq!(step_index(3, 2, true), Some(0));
        assert_eq!(step_index(3, 0, false), Some(2));
        assert_eq!(step_index(3, 1, true), Some(2));
        assert_eq!(step_index(3, 1, false), Some(0));
    }
}

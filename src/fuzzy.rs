//! Dependency-free fuzzy matching for the Quick Switcher.
//! Rewards consecutive matches and word/camel boundaries; penalises late first matches and long candidates.

fn lower(ch: char) -> char {
    ch.to_lowercase().next().unwrap_or(ch)
}

fn is_word_start(chars: &[char], idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    let prev = chars[idx - 1];
    let cur = chars[idx];
    matches!(prev, ' ' | '-' | '_' | '/' | '.') || (prev.is_lowercase() && cur.is_uppercase())
}

/// Score `query` against `candidate`.
///
/// Returns `None` when the query is not a case-insensitive subsequence of the
/// candidate. An empty query scores `Some(0)`.
pub fn score(query: &str, candidate: &str) -> Option<i32> {
    let query: Vec<char> = query.chars().map(lower).collect();
    if query.is_empty() {
        return Some(0);
    }

    let chars: Vec<char> = candidate.chars().collect();
    let lowered: Vec<char> = chars.iter().copied().map(lower).collect();

    let mut total = 0i32;
    let mut cursor = 0usize;
    let mut last: Option<usize> = None;
    let mut first: Option<usize> = None;

    for q in query {
        let idx = lowered
            .iter()
            .enumerate()
            .skip(cursor)
            .find(|(_, ch)| **ch == q)
            .map(|(idx, _)| idx)?;

        total += 10;
        if last == Some(idx.wrapping_sub(1)) {
            total += 15;
        }
        if is_word_start(&chars, idx) {
            total += 12;
        }
        if first.is_none() {
            first = Some(idx);
        }
        last = Some(idx);
        cursor = idx + 1;
    }

    // Earlier matches rank higher; long candidates get a mild penalty.
    total -= first.unwrap_or(0) as i32 * 2;
    total -= chars.len() as i32 / 4;
    Some(total)
}

/// Best score `query` achieves against any of `candidates`.
///
/// Returns `None` when no candidate matches. An empty query scores `Some(0)`
/// because [`score`] treats every candidate as a match.
pub fn best_score<'a>(query: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<i32> {
    candidates
        .into_iter()
        .filter_map(|candidate| score(query, candidate))
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_insensitive_subsequence_matches() {
        assert!(score("GIT", "git").is_some());
        assert!(score("abc", "aBc").is_some());
        assert!(score("gs", "GitHub Storage").is_some());
        assert!(score("mfs", "My File System").is_some());
    }

    #[test]
    fn no_match_returns_none() {
        assert_eq!(score("xyz", "abc"), None);
        assert_eq!(score("ba", "ab"), None);
        assert_eq!(score("abc", "ab"), None);
    }

    #[test]
    fn contiguous_beats_scattered() {
        let contiguous = score("abc", "abc").unwrap();
        let scattered = score("abc", "a-b-c").unwrap();
        assert!(contiguous > scattered, "{} vs {}", contiguous, scattered);
    }

    #[test]
    fn prefix_and_word_start_beat_mid_string() {
        let prefix = score("ab", "ab-test").unwrap();
        let mid = score("ab", "xxab").unwrap();
        assert!(prefix > mid, "{} vs {}", prefix, mid);

        let word = score("app", "my_app").unwrap();
        let inner = score("app", "myxappx").unwrap();
        assert!(word > inner, "{} vs {}", word, inner);

        let camel = score("fb", "fooBar").unwrap();
        let camel_mid = score("fb", "foobar").unwrap();
        assert!(camel > camel_mid, "{} vs {}", camel, camel_mid);
    }

    #[test]
    fn empty_query_scores_zero() {
        assert_eq!(score("", "anything"), Some(0));
    }

    #[test]
    fn best_score_picks_the_highest_field() {
        assert_eq!(
            best_score("ab", ["xxab", "ab-test"]),
            score("ab", "ab-test")
        );
    }

    #[test]
    fn best_score_returns_none_without_a_match() {
        assert_eq!(best_score("zz", ["alpha", "beta"]), None);
    }

    #[test]
    fn best_score_empty_query_scores_zero() {
        assert_eq!(best_score("", ["alpha"]), Some(0));
    }
}

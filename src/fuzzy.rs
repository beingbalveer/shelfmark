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

/// Return candidate indices ordered by descending score.
///
/// Ties are broken stably by the original index. An empty query returns every
/// index in its original order.
#[allow(dead_code)]
pub fn rank(query: &str, candidates: &[String]) -> Vec<usize> {
    if query.is_empty() {
        return (0..candidates.len()).collect();
    }

    let mut scored: Vec<(usize, i32)> = candidates
        .iter()
        .enumerate()
        .filter_map(|(idx, candidate)| score(query, candidate).map(|s| (idx, s)))
        .collect();

    scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    scored.into_iter().map(|(idx, _)| idx).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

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
    fn empty_query_keeps_original_order() {
        let items = strings(&["zeta", "alpha", "beta"]);
        assert_eq!(rank("", &items), vec![0, 1, 2]);
    }

    #[test]
    fn ties_break_stably_by_index() {
        let items = strings(&["abc", "abd", "abe"]);
        assert_eq!(rank("ab", &items), vec![0, 1, 2]);
    }

    #[test]
    fn rank_sorts_by_descending_score() {
        let items = strings(&["xxab", "ab-test", "a-b"]);
        let ranked = rank("ab", &items);
        assert_eq!(ranked, vec![1, 2, 0]);
    }
}

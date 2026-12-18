//! Fuzzy matching for the chat search.
//!
//! A query matches a candidate when its characters appear in order, in any
//! case, with anything in between: `gh` finds "Grace Hopper". Among the ways
//! to line the query up, the best one is kept, preferring characters that
//! start words and runs of adjacent characters, so "gh" ranks "Grace Hopper"
//! above "Rough Draft".

/// Points for each matched character.
const MATCH: i32 = 16;
/// Extra for a character at the start of a word, or the string.
const WORD_START: i32 = 12;
/// Extra for a lower-to-upper case change, as in "camelCase".
const CAMEL: i32 = 8;
/// Extra for following the previous match directly.
const CONSECUTIVE: i32 = 10;
/// Taken off for each skipped character between two matches.
const GAP: i32 = 2;
/// Taken off for each character before the first match, up to a limit.
const LEADING: i32 = 1;
const LEADING_MAX: i32 = 8;

/// How well a query fits a candidate, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    pub score: i32,
    /// Character (not byte) positions in the candidate that matched.
    pub positions: Vec<usize>,
}

fn bonus(chars: &[char], at: usize) -> i32 {
    let Some(&here) = chars.get(at) else { return 0 };
    match at.checked_sub(1).and_then(|p| chars.get(p)) {
        None => WORD_START,
        Some(prev) if !prev.is_alphanumeric() && here.is_alphanumeric() => WORD_START,
        Some(prev) if prev.is_lowercase() && here.is_uppercase() => CAMEL,
        _ => 0,
    }
}

fn same(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// What a gap between two matched characters costs, or the bonus for
/// none: `from` and `to` are their positions in the candidate.
fn link(from: usize, to: usize) -> i32 {
    if from + 1 == to {
        CONSECUTIVE
    } else {
        let skipped = i32::try_from(to - from - 1).unwrap_or(i32::MAX / GAP);
        -GAP.saturating_mul(skipped)
    }
}

/// What starting the match `at` characters in costs.
fn lead(at: usize) -> i32 {
    i32::try_from(at)
        .unwrap_or(i32::MAX)
        .saturating_mul(LEADING)
        .min(LEADING_MAX)
}

/// Score `query` against `candidate`, or `None` when it does not match.
/// An empty query matches everything with a score of zero.
pub fn score(query: &str, candidate: &str) -> Option<Match> {
    let wanted: Vec<char> = query.chars().collect();
    let text: Vec<char> = candidate.chars().collect();
    if wanted.is_empty() {
        return Some(Match {
            score: 0,
            positions: Vec::new(),
        });
    }
    if wanted.len() > text.len() {
        return None;
    }

    // One row per query character, one cell per candidate character: the
    // best score with the query so far placed and this character on that
    // cell, and where the previous query character sat on that best path.
    let mut rows: Vec<Vec<Option<(i32, usize)>>> = Vec::with_capacity(wanted.len());
    for &want in &wanted {
        let row = text
            .iter()
            .enumerate()
            .map(|(at, &have)| {
                if !same(want, have) {
                    return None;
                }
                let here = MATCH + bonus(&text, at);
                rows.last().map_or_else(
                    || Some((here - lead(at), 0)),
                    |previous| {
                        previous
                            .iter()
                            .take(at)
                            .enumerate()
                            .filter_map(|(from, cell)| {
                                cell.map(|(total, _)| (total + link(from, at), from))
                            })
                            // On a tie, the earliest previous position.
                            .max_by_key(|&(total, from)| (total, std::cmp::Reverse(from)))
                            .map(|(total, from)| (total + here, from))
                    },
                )
            })
            .collect();
        rows.push(row);
    }

    let (mut at, score) = rows
        .last()?
        .iter()
        .enumerate()
        .filter_map(|(at, cell)| cell.map(|(total, _)| (at, total)))
        .max_by_key(|&(at, total)| (total, std::cmp::Reverse(at)))?;
    // Walk the best path back from the last query character.
    let mut positions = Vec::with_capacity(rows.len());
    for row in rows.iter().rev() {
        positions.push(at);
        at = row.get(at).copied().flatten().map_or(0, |(_, from)| from);
    }
    positions.reverse();
    Some(Match { score, positions })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(query: &str, candidate: &str) -> i32 {
        score(query, candidate).map_or(i32::MIN, |m| m.score)
    }

    #[test]
    fn letters_must_appear_in_order() {
        assert!(score("gh", "Grace Hopper").is_some());
        assert!(score("hg", "Grace Hopper").is_none());
        assert!(score("xyz", "Grace Hopper").is_none());
        assert!(score("toolong", "short").is_none());
    }

    #[test]
    fn case_is_ignored() {
        assert!(score("GRACE", "grace hopper").is_some());
        assert!(score("grace", "GRACE HOPPER").is_some());
    }

    #[test]
    fn word_starts_beat_letters_mid_word() {
        assert!(s("gh", "Grace Hopper") > s("gh", "Rough Draft"));
    }

    #[test]
    fn runs_beat_scattered_letters() {
        assert!(s("ops", "Ops review") > s("ops", "on public slack"));
    }

    #[test]
    fn earlier_matches_beat_later_ones() {
        assert!(s("team", "team standup") > s("team", "the platform team"));
    }

    #[test]
    fn the_best_alignment_is_kept() {
        // Greedy would take the first "h" in "the"; the word start is better.
        let m = score("hop", "the Hopper chat").unwrap_or_else(|| Match {
            score: 0,
            positions: vec![],
        });
        assert_eq!(m.positions, vec![4, 5, 6]);
    }

    #[test]
    fn positions_count_characters_not_bytes() {
        let m = score("zo", "Zoë Örn").unwrap_or_else(|| Match {
            score: 0,
            positions: vec![],
        });
        assert_eq!(m.positions, vec![0, 1]);
        assert!(score("ör", "Zoë Örn").is_some());
    }
}

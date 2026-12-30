//! The order `GSScoreboard.ranked()` shows: score (high first), kills (high first), deaths (low first), then the key
//! (code points, low first). The key makes the order total, so every machine agrees. The script stays the specification.

use std::cmp::Ordering;

pub mod assists;
pub mod goals;
pub mod stat_tally;
pub mod table;

/// One record's sort fields.
pub struct Row<'a> {
    pub score: i64,
    pub kills: i64,
    pub deaths: i64,
    pub key: &'a str,
}

fn before(a: &Row, b: &Row) -> Ordering {
    b.score
        .cmp(&a.score)
        .then(b.kills.cmp(&a.kills))
        .then(a.deaths.cmp(&b.deaths))
        // `String <` in script compares code points; `str` compares bytes of UTF-8, which orders the same.
        .then(a.key.cmp(b.key))
}

/// Indices of `rows` in display order.
pub fn order(rows: &[Row]) -> Vec<i32> {
    let mut idx: Vec<i32> = (0..rows.len() as i32).collect();
    idx.sort_unstable_by(|&a, &b| before(&rows[a as usize], &rows[b as usize]));
    idx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(score: i64, kills: i64, deaths: i64, key: &str) -> Row<'_> {
        Row {
            score,
            kills,
            deaths,
            key,
        }
    }

    #[test]
    fn score_then_kills_then_fewest_deaths_then_key() {
        let rows = [
            row(5, 5, 2, "b"),
            row(9, 1, 9, "z"),
            row(5, 6, 9, "y"),
            row(5, 5, 1, "x"),
            row(5, 5, 2, "a"),
        ];
        assert_eq!(order(&rows), vec![1, 2, 3, 4, 0]);
    }

    #[test]
    fn keys_compare_by_code_point() {
        let rows = [
            row(0, 0, 0, "é"),
            row(0, 0, 0, "z"),
            row(0, 0, 0, "10"),
            row(0, 0, 0, "9"),
        ];
        assert_eq!(order(&rows), vec![2, 3, 1, 0]);
    }

    #[test]
    fn empty() {
        assert!(order(&[]).is_empty());
    }
}

//! Changed words within a replaced line, for `diff hunks`.
//!
//! A run of deleted rows followed by a run of added rows is a replacement:
//! the k-th deleted row pairs with the k-th added one, and each pair gets a
//! word diff. A "\ No newline at end of file" row between the two runs does
//! not break the pair. Unpaired rows and context rows get no word changes.

use std::ops::Range;
use std::time::Instant;

use similar::{Algorithm, ChangeTag, TextDiff};

use crate::doc::{Row, RowKind};

/// Rows `del..del+n` pair with rows `add..add+n`, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pair {
    pub del: u32,
    pub add: u32,
    pub n: u32,
}

/// Every replacement in a file's rows, in row order.
pub fn pairs(rows: &[Row]) -> Vec<Pair> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        if rows[i].kind != RowKind::Del {
            i += 1;
            continue;
        }
        let del = i;
        while i < rows.len() && rows[i].kind == RowKind::Del {
            i += 1;
        }
        let dels = i - del;
        while i < rows.len() && rows[i].kind == RowKind::Meta {
            i += 1;
        }
        let add = i;
        while i < rows.len() && rows[i].kind == RowKind::Add {
            i += 1;
        }
        let n = dels.min(i - add);
        if n > 0 {
            out.push(Pair { del: del as u32, add: add as u32, n: n as u32 });
        }
    }
    out
}

/// The changed byte ranges of each line: (old's, new's), split at word
/// boundaries and merged where they touch. Past `deadline` the diff comes
/// back coarse: the whole line changed.
pub fn word_ranges(old: &str, new: &str, deadline: Instant) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let diff = TextDiff::configure().algorithm(Algorithm::Myers).deadline(deadline).diff_words(old, new);
    let (mut o, mut n) = (Vec::new(), Vec::new());
    let (mut oi, mut ni) = (0, 0);
    let add = |v: &mut Vec<Range<usize>>, r: Range<usize>| match v.last_mut() {
        Some(last) if last.end == r.start => last.end = r.end,
        _ => v.push(r),
    };
    for c in diff.iter_all_changes() {
        let len = c.value().len();
        match c.tag() {
            ChangeTag::Equal => {
                oi += len;
                ni += len;
            }
            ChangeTag::Delete => {
                add(&mut o, oi..oi + len);
                oi += len;
            }
            ChangeTag::Insert => {
                add(&mut n, ni..ni + len);
                ni += len;
            }
        }
    }
    (o, n)
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(2)
    }

    fn row(kind: RowKind) -> Row {
        Row { kind, old: 0, new: 0, line: 0 }
    }

    #[test]
    fn pairs_runs_and_skips_a_meta_row_between_them() {
        use RowKind::*;
        let rows: Vec<Row> = [Hunk, Ctx, Del, Del, Add, Ctx, Del, Meta, Add, Add, Add, Ctx, Add]
            .into_iter()
            .map(row)
            .collect();
        let p = pairs(&rows);
        assert_eq!(p, [Pair { del: 2, add: 4, n: 1 }, Pair { del: 6, add: 8, n: 1 }]);
    }

    #[test]
    fn ranges_are_bytes_of_each_line() {
        // a word is a run of non-space: "compute(1);" is one
        let (o, n) = word_ranges("let x = compute(1);", "let yy = compute(2);", soon());
        assert_eq!(o, [4..5, 8..19]);
        assert_eq!(n, [4..6, 9..20]);
        let (o, n) = word_ranges("a b c", "a c", soon());
        assert_eq!((o, n), (vec![2..4], vec![]));
    }
}

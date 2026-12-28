//! Changed words within a replaced line, for `diff hunks` and the page.
//!
//! A run of deleted rows followed by a run of added rows is a replacement:
//! the k-th deleted row pairs with the k-th added one, and each pair gets a
//! word diff. A "\ No newline at end of file" row between the two runs does
//! not break the pair. Unpaired rows and context rows get no word changes.

use std::ops::Range;
use std::time::{Duration, Instant};

use similar::{Algorithm, ChangeTag, TextDiff};

use crate::doc::{FileDiff, Row, RowKind};

/// The most time one window spends on word diffs, not counting the
/// highlighting around them; rows past it are drawn without marks.
pub const WINDOW_BUDGET: Duration = Duration::from_millis(20);
/// A pair with a line longer than this, in bytes, is drawn without marks.
const MAX_LINE: usize = 1000;
/// Lines more different than this are drawn without marks: marking nearly
/// everything says less than marking nothing. delta's default.
const MAX_DISTANCE: f64 = 0.6;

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

/// The row paired with row `i`, given `pairs(rows)`: (deleted row, added row).
pub fn partner(pairs: &[Pair], i: u32) -> Option<(u32, u32)> {
    let k = pairs.partition_point(|p| p.del <= i).checked_sub(1)?;
    let p = pairs[k];
    if i < p.del + p.n {
        Some((i, p.add + (i - p.del)))
    } else if i >= p.add && i < p.add + p.n {
        Some((p.del + (i - p.add), i))
    } else {
        None
    }
}

/// A line cut into tokens: each run of letters, digits and underscores, each
/// run of whitespace, and each other character on its own, as GitHub and
/// delta cut it. `handle(` becomes `handle` and `(`, so adding `p.` in front
/// marks only `p.`.
fn tokens(line: &str) -> Vec<&str> {
    let class = |c: char| {
        if c.is_alphanumeric() || c == '_' {
            0
        } else if c.is_whitespace() {
            1
        } else {
            2
        }
    };
    let mut out = Vec::new();
    let mut start = 0;
    let mut prev: Option<u8> = None;
    for (i, c) in line.char_indices() {
        let k = class(c);
        if i > start && (prev != Some(k) || k == 2) {
            out.push(&line[start..i]);
            start = i;
        }
        prev = Some(k);
    }
    if start < line.len() {
        out.push(&line[start..]);
    }
    out
}

/// The changed byte ranges of each line: (old's, new's), split at word and
/// punctuation boundaries and merged where they touch. Past `deadline` the
/// diff comes back coarse: the whole line changed. With `ignore_whitespace`
/// a run of whitespace is never a change of its own.
pub fn word_ranges(old: &str, new: &str, ignore_whitespace: bool, deadline: Instant) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let (old_tokens, new_tokens) = (tokens(old), tokens(new));
    let diff = TextDiff::configure().algorithm(Algorithm::Myers).deadline(deadline).diff_slices(&old_tokens, &new_tokens);
    let (mut o, mut n) = (Vec::new(), Vec::new());
    let (mut oi, mut ni) = (0, 0);
    let add = |v: &mut Vec<Range<usize>>, r: Range<usize>| match v.last_mut() {
        Some(last) if last.end == r.start => last.end = r.end,
        _ => v.push(r),
    };
    for c in diff.iter_all_changes() {
        let len = c.value().len();
        let marked = !(ignore_whitespace && c.value().trim().is_empty());
        match c.tag() {
            ChangeTag::Equal => {
                oi += len;
                ni += len;
            }
            ChangeTag::Delete => {
                if marked {
                    add(&mut o, oi..oi + len);
                }
                oi += len;
            }
            ChangeTag::Insert => {
                if marked {
                    add(&mut n, ni..ni + len);
                }
                ni += len;
            }
        }
    }
    (o, n)
}

/// How different two lines are, from 0 (same) to 1 (nothing shared): the
/// changed bytes of both over the bytes of both, as delta measures it.
pub fn distance(old: &str, new: &str, ranges: &(Vec<Range<usize>>, Vec<Range<usize>>)) -> f64 {
    let total = old.len() + new.len();
    if total == 0 {
        return 0.0;
    }
    let changed: usize = ranges.0.iter().chain(&ranges.1).map(|r| r.len()).sum();
    changed as f64 / total as f64
}

/// The changed ranges of row `i` of `f` as the page marks them, or None:
/// an unpaired row, a long line, lines too unlike, or `budget` spent. The
/// time taken comes off `budget`.
pub fn row_marks(f: &FileDiff, i: u32, budget: &mut Duration) -> Option<Vec<Range<usize>>> {
    let (d, a) = partner(f.pairs(), i)?;
    let old = f.old.line(f.rows[d as usize].line);
    let new = f.new.line(f.rows[a as usize].line);
    if old.len() > MAX_LINE || new.len() > MAX_LINE || budget.is_zero() {
        return None;
    }
    let t = Instant::now();
    let ranges = word_ranges(old, new, f.ignore_whitespace, t + *budget);
    *budget = budget.saturating_sub(t.elapsed());
    if distance(old, new, &ranges) > MAX_DISTANCE {
        return None;
    }
    Some(if i == d { ranges.0 } else { ranges.1 })
}

/// The raw length of the HTML entity at the start of `s` ("&amp;" -> 1),
/// and the entity's own length; None if `s` does not start with one.
fn entity(s: &str) -> Option<(usize, usize)> {
    let end = s.bytes().take(12).position(|b| b == b';')?;
    let body = &s[1..end];
    let raw = match body.strip_prefix('#') {
        Some(num) => {
            let code = match num.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => num.parse().ok()?,
            };
            char::from_u32(code)?.len_utf8()
        }
        None => match body {
            "amp" | "lt" | "gt" | "quot" | "apos" => 1,
            _ => return None,
        },
    };
    Some((raw, end + 1))
}

/// Wrap the text of `html` that falls in `marks` in `<span class="dw">`.
///
/// `html` is a line as the window draws it: the raw line's text, escaped,
/// inside syntax spans. `marks` are byte ranges of the raw line, sorted.
/// The marks only ever hold text: one is closed before every tag and opened
/// again after it, so a word that crosses a token's edge becomes one mark
/// per token and every span stays nested. An entity counts as the one
/// character it stands for and is never split.
pub fn mark(html: &str, marks: &[Range<usize>]) -> String {
    if marks.is_empty() {
        return html.to_string();
    }
    let mut out = String::with_capacity(html.len() + marks.len() * 32);
    let (mut raw, mut m, mut open) = (0usize, 0usize, false);
    let mut i = 0;
    while i < html.len() {
        let rest = &html[i..];
        if rest.starts_with('<') {
            let len = rest.find('>').map(|e| e + 1).unwrap_or(rest.len());
            if open {
                out.push_str("</span>");
                open = false;
            }
            out.push_str(&rest[..len]);
            i += len;
            continue;
        }
        let (raw_len, len) = if rest.starts_with('&') {
            entity(rest).unwrap_or((1, 1))
        } else {
            let c = rest.chars().next().unwrap().len_utf8();
            (c, c)
        };
        while m < marks.len() && marks[m].end <= raw {
            m += 1;
        }
        let inside = m < marks.len() && marks[m].start <= raw;
        if inside != open {
            out.push_str(if inside { "<span class=\"dw\">" } else { "</span>" });
            open = inside;
        }
        out.push_str(&rest[..len]);
        raw += raw_len;
        i += len;
    }
    if open {
        out.push_str("</span>");
    }
    out
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::highlight::{escape, line_html, syntax_for};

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
        assert_eq!(partner(&p, 2), Some((2, 4)));
        assert_eq!(partner(&p, 4), Some((2, 4)));
        assert_eq!(partner(&p, 3), None);
        assert_eq!(partner(&p, 8), Some((6, 8)));
        assert_eq!(partner(&p, 9), None);
        assert_eq!(partner(&p, 12), None);
        assert_eq!(partner(&p, 0), None);
    }

    #[test]
    fn ranges_are_bytes_of_each_line() {
        // punctuation is its own token, so only the digit inside "compute(1);" changes
        let (o, n) = word_ranges("let x = compute(1);", "let yy = compute(2);", false, soon());
        assert_eq!(o, [4..5, 16..17]);
        assert_eq!(n, [4..6, 17..18]);
        let (o, n) = word_ranges("a b c", "a c", false, soon());
        assert_eq!((o, n), (vec![2..4], vec![]));
    }

    #[test]
    fn ignoring_whitespace_marks_no_indentation() {
        let (old, new) = ("  f(a);", "      f(a, b);");
        assert_eq!(word_ranges(old, new, false, soon()).1[0], 0..6);
        assert_eq!(word_ranges(old, new, true, soon()), (vec![], vec![9..10, 11..12]));
    }

    #[test]
    fn a_prefix_before_punctuation_marks_only_the_prefix() {
        let (o, n) = word_ranges("Ok(handle(&name, x))", "Ok(p.handle(&name, x))", false, soon());
        assert_eq!((o, n), (vec![], vec![3..5]));
    }

    #[test]
    fn mark_plain_escaped_text_never_splits_an_entity() {
        // raw "a < b && c": the "<" is byte 2, "&&" bytes 6..8
        let html = escape("a < b && c");
        assert_eq!(mark(&html, &[2..3]), "a <span class=\"dw\">&lt;</span> b &amp;&amp; c");
        assert_eq!(mark(&html, &[6..8]), "a &lt; b <span class=\"dw\">&amp;&amp;</span> c");
        // a mark that starts on the entity's raw byte, ends inside text
        assert_eq!(mark(&html, &[7..10]), "a &lt; b &amp;<span class=\"dw\">&amp; c</span>");
        assert_eq!(mark("it&#39;s", &[2..3]), "it<span class=\"dw\">&#39;</span>s");
        assert_eq!(mark("caf\u{e9} ok", &[3..5]), "caf<span class=\"dw\">\u{e9}</span> ok");
        assert_eq!(mark(&html, &[]), html);
    }

    #[test]
    fn mark_across_two_tokens_closes_and_reopens_at_the_tag() {
        // one word "foobar" drawn as two tokens
        let html = "<span class=\"a\">foo</span><span class=\"b\">bar</span>;";
        assert_eq!(
            mark(html, &[1..5]),
            "<span class=\"a\">f<span class=\"dw\">oo</span></span><span class=\"b\"><span class=\"dw\">ba</span>r</span>;"
        );
    }

    #[test]
    fn mark_on_highlighted_rust_keeps_the_text_and_balances() {
        let old = "let s = \"<a>\" && ok;";
        let new = "let s = \"<b>\" && ok;";
        let mut side = crate::doc::Side::new(std::sync::Arc::from(new));
        side.push(0, new.len());
        let html = line_html(&side, 0, syntax_for("x.rs"));
        let (_, n) = word_ranges(old, new, false, soon());
        let marked = mark(&html, &n);
        assert_eq!(marked.matches("<span").count(), marked.matches("</span>").count(), "{marked}");
        // only the letter inside the brackets changed
        assert!(marked.contains("&lt;<span class=\"dw\">b</span>&gt;"), "{marked}");
        assert_eq!(marked.matches("class=\"dw\"").count(), 1, "{marked}");
        // drop every tag and the text is the line's, escaped
        let mut text = String::new();
        let mut in_tag = false;
        for c in marked.chars() {
            match c {
                '<' => in_tag = true,
                '>' if in_tag => in_tag = false,
                _ if !in_tag => text.push(c),
                _ => {}
            }
        }
        assert_eq!(text, escape(new));
    }

    #[test]
    fn distance_of_same_and_unrelated_lines() {
        let same = word_ranges("a b", "a b", false, soon());
        assert_eq!(distance("a b", "a b", &same), 0.0);
        let r = word_ranges("alpha", "omega", false, soon());
        assert_eq!(distance("alpha", "omega", &r), 1.0);
    }
}

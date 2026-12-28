//! A diff as plain data for `diff hunks`: hunks of rows, no HTML.
//!
//! Built over the same `FileDiff` that sources.rs and patch.rs make for the
//! page, so both inputs number and split lines the same way, and paired
//! over the same replacements the page marks (words.rs).

use std::ops::Range;
use std::time::Instant;

use nu_protocol::{record, Span, Value};

use crate::doc::{FileDiff, RowKind};
use crate::patch::parse_hunk_header;
use crate::words::{pairs, word_ranges};

#[derive(Debug, PartialEq)]
pub struct Seg {
    pub text: String,
    pub emphasized: bool,
}

#[derive(Debug)]
pub struct HunkRow {
    pub kind: &'static str,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
    pub changes: Option<Vec<Seg>>,
}

#[derive(Debug)]
pub struct Hunk {
    pub header: String,
    pub old_start: u32,
    pub old_len: u32,
    pub new_start: u32,
    pub new_len: u32,
    pub rows: Vec<HunkRow>,
}

fn num(n: u32) -> Option<u32> {
    (n != 0).then_some(n)
}

/// The file's hunks. Meta rows (the binary marker, "\ No newline at end of
/// file") are dropped. Word diffs past `deadline` come back coarse: the
/// whole line emphasized.
pub fn hunks(f: &FileDiff, deadline: Instant) -> Vec<Hunk> {
    let mut out: Vec<Hunk> = Vec::new();
    // where each of the file's rows landed: (hunk, row)
    let mut at: Vec<Option<(usize, usize)>> = vec![None; f.rows.len()];
    for (i, r) in f.rows.iter().enumerate() {
        let (kind, text) = match r.kind {
            RowKind::Hunk => {
                let header = f.extra[r.line as usize].clone();
                let (old_start, old_len, new_start, new_len) = parse_hunk_header(&header).unwrap_or_default();
                out.push(Hunk { header, old_start, old_len, new_start, new_len, rows: Vec::new() });
                continue;
            }
            RowKind::Meta => continue,
            RowKind::Ctx => ("context", f.new.line(r.line)),
            RowKind::Add => ("add", f.new.line(r.line)),
            RowKind::Del => ("delete", f.old.line(r.line)),
        };
        let n = out.len();
        if let Some(h) = out.last_mut() {
            at[i] = Some((n - 1, h.rows.len()));
            h.rows.push(HunkRow { kind, old: num(r.old), new: num(r.new), text: text.to_string(), changes: None });
        }
    }
    for p in pairs(&f.rows) {
        for k in 0..p.n {
            let (Some(d), Some(a)) = (at[(p.del + k) as usize], at[(p.add + k) as usize]) else { continue };
            let (o, n) = word_ranges(&out[d.0].rows[d.1].text, &out[a.0].rows[a.1].text, f.ignore_whitespace, deadline);
            let row = &mut out[d.0].rows[d.1];
            row.changes = Some(segs(&row.text, &o));
            let row = &mut out[a.0].rows[a.1];
            row.changes = Some(segs(&row.text, &n));
        }
    }
    out
}

/// A line cut at its changed ranges: the whole line, in order.
fn segs(text: &str, ranges: &[Range<usize>]) -> Vec<Seg> {
    let mut out = Vec::new();
    let mut at = 0;
    for r in ranges {
        if r.start > at {
            out.push(Seg { text: text[at..r.start].to_string(), emphasized: false });
        }
        out.push(Seg { text: text[r.clone()].to_string(), emphasized: true });
        at = r.end;
    }
    if at < text.len() {
        out.push(Seg { text: text[at..].to_string(), emphasized: false });
    }
    out
}

fn opt_int(n: Option<u32>, s: Span) -> Value {
    n.map(|n| Value::int(n as i64, s)).unwrap_or_else(|| Value::nothing(s))
}

pub fn to_value(hunks: &[Hunk], s: Span) -> Value {
    let row = |r: &HunkRow| {
        let changes = match &r.changes {
            Some(segs) => Value::list(
                segs.iter()
                    .map(|g| Value::record(record! { "text" => Value::string(&g.text, s), "emphasized" => Value::bool(g.emphasized, s) }, s))
                    .collect(),
                s,
            ),
            None => Value::nothing(s),
        };
        Value::record(
            record! {
                "kind" => Value::string(r.kind, s),
                "old" => opt_int(r.old, s),
                "new" => opt_int(r.new, s),
                "text" => Value::string(&r.text, s),
                "changes" => changes,
            },
            s,
        )
    };
    let hunk = |h: &Hunk| {
        Value::record(
            record! {
                "header" => Value::string(&h.header, s),
                "old_start" => Value::int(h.old_start as i64, s),
                "old_len" => Value::int(h.old_len as i64, s),
                "new_start" => Value::int(h.new_start as i64, s),
                "new_len" => Value::int(h.new_len as i64, s),
                "rows" => Value::list(h.rows.iter().map(row).collect(), s),
            },
            s,
        )
    };
    Value::list(hunks.iter().map(hunk).collect(), s)
}

/// One record per file of a patch, its hunks inside.
pub fn file_value(f: &FileDiff, deadline: Instant, s: Span) -> Value {
    Value::record(
        record! {
            "path" => Value::string(&f.path, s),
            "old_path" => Value::string(&f.old_path, s),
            "status" => Value::string(f.status, s),
            "binary" => Value::bool(f.binary, s),
            "adds" => Value::int(f.adds as i64, s),
            "dels" => Value::int(f.dels as i64, s),
            "hunks" => to_value(&hunks(f, deadline), s),
        },
        s,
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;
    use crate::patch::parse_patch;
    use crate::sources::{diff_file, FileInput};

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(2)
    }

    fn input(old: Option<&str>, new: Option<&str>) -> FileInput {
        FileInput { path: "a.rs".into(), old_path: None, old: old.map(Into::into), new: new.map(Into::into), binary: false }
    }

    fn seg(text: &str, emphasized: bool) -> Seg {
        Seg { text: text.into(), emphasized }
    }

    #[test]
    fn modified_line_has_word_changes() {
        let old = "fn a() {\n    let x = compute(1);\n}\n";
        let new = "fn a() {\n    let y = compute(1);\n}\n";
        let hs = hunks(&diff_file(&input(Some(old), Some(new)), 3, false).unwrap(), soon());
        assert_eq!(hs.len(), 1);
        let h = &hs[0];
        assert_eq!((h.header.as_str(), h.old_start, h.old_len, h.new_start, h.new_len), ("@@ -1,3 +1,3 @@", 1, 3, 1, 3));
        let kinds: Vec<&str> = h.rows.iter().map(|r| r.kind).collect();
        assert_eq!(kinds, ["context", "delete", "add", "context"]);
        let (d, a) = (&h.rows[1], &h.rows[2]);
        assert_eq!((d.old, d.new, d.text.as_str()), (Some(2), None, "    let x = compute(1);"));
        assert_eq!((a.old, a.new), (None, Some(2)));
        assert_eq!(d.changes.as_deref(), Some(&[seg("    let ", false), seg("x", true), seg(" = compute(1);", false)][..]));
        assert_eq!(a.changes.as_deref(), Some(&[seg("    let ", false), seg("y", true), seg(" = compute(1);", false)][..]));
        assert!(h.rows[0].changes.is_none());
        assert_eq!((h.rows[3].old, h.rows[3].new), (Some(3), Some(3)));
    }

    #[test]
    fn added_file_is_one_hunk_of_adds() {
        let hs = hunks(&diff_file(&input(None, Some("one\ntwo\n")), 3, false).unwrap(), soon());
        assert_eq!(hs.len(), 1);
        assert_eq!((hs[0].old_start, hs[0].old_len, hs[0].new_start, hs[0].new_len), (0, 0, 1, 2));
        let rows: Vec<_> = hs[0].rows.iter().map(|r| (r.kind, r.old, r.new, r.text.as_str(), r.changes.is_none())).collect();
        assert_eq!(rows, [("add", None, Some(1), "one", true), ("add", None, Some(2), "two", true)]);
    }

    #[test]
    fn empty_diff_has_no_hunks() {
        let same = "a\nb\n";
        assert!(hunks(&diff_file(&input(Some(same), Some(same)), 3, false).unwrap(), soon()).is_empty());
        assert!(parse_patch(Arc::from("")).unwrap().is_empty());
    }

    #[test]
    fn patch_pairs_deletes_with_adds_and_drops_meta() {
        let p = "--- a/x\n+++ b/x\n@@ -1,3 +1,2 @@ fn x\n keep\n-old one\n-old two\n+new one\n\\ No newline at end of file\n";
        let files = parse_patch(Arc::from(p)).unwrap();
        let hs = hunks(&files[0], soon());
        assert_eq!(hs[0].header, "@@ -1,3 +1,2 @@ fn x");
        let rows: Vec<_> = hs[0].rows.iter().map(|r| (r.kind, r.old, r.new, r.changes.is_some())).collect();
        assert_eq!(
            rows,
            [("context", Some(1), Some(1), false), ("delete", Some(2), None, true), ("delete", Some(3), None, false), ("add", None, Some(2), true)]
        );
        assert_eq!(hs[0].rows[3].changes.as_deref(), Some(&[seg("new", true), seg(" one", false)][..]));
    }

    #[test]
    fn a_missing_newline_between_the_runs_keeps_the_pair() {
        let p = "--- a/x\n+++ b/x\n@@ -1 +1 @@\n-same old\n\\ No newline at end of file\n+same new\n";
        let files = parse_patch(Arc::from(p)).unwrap();
        let hs = hunks(&files[0], soon());
        assert_eq!(hs[0].rows.len(), 2);
        assert_eq!(hs[0].rows[0].changes.as_deref(), Some(&[seg("same ", false), seg("old", true)][..]));
        assert_eq!(hs[0].rows[1].changes.as_deref(), Some(&[seg("same ", false), seg("new", true)][..]));
    }
}

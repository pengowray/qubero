//! JSON inside a file, as nodes of the tree like any other field.
//!
//! A `Ty::Json` field is read once, when something first asks what is inside
//! it, and the parsed values are kept beside the memo. Every value in it then
//! answers like a field the template declared: it has a place in the file, a
//! size, a name, and children. That is what lets the rest of the evaluator
//! reach into a JSON header without knowing it is one, so a safetensors
//! template can say "the offsets are in `header[i].data_offsets`" the same way
//! a GGUF template says they are in `tensors[i].offset`.

use std::sync::Arc;

use super::*;
use crate::json::{self, Kind, Shape, Val};

impl Evaluator {
    /// The path of the JSON field `path` sits in, and its parsed text.
    /// `path` may be the field itself or any value inside it.
    pub(super) fn json_doc<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<(Vec<usize>, Arc<Val>)> {
        let root = (0..=path.len())
            .rev()
            .find(|k| matches!(self.memo.get(&path[..*k]).map(|r| &r.ty), Some(Ty::Json(Shape::Doc, _))));
        let Some(k) = root else { return fail("not inside a JSON field") };
        let root = path[..k].to_vec();
        match self.memo.json_read(&root) {
            Some(Ok(v)) => return Ok((root, v.clone())),
            Some(Err(e)) => return fail(format!("this isn't JSON: {e}")),
            None => {}
        }
        let r = self.memo[&root].clone();
        let size = r.declared_size.unwrap_or(r.limit - r.offset);
        let text = self.read(doc, &r, r.offset, size)?;
        // A text that does not parse is remembered as not parsing, the same
        // way a parse is remembered. A read that has to wait for its bytes
        // has not got as far as the parse, and is not remembered at all.
        match json::parse(&text) {
            Ok(v) => {
                let val = Arc::new(v);
                self.memo.remember_json(root.clone(), Ok(val.clone()));
                Ok((root, val))
            }
            Err(e) => {
                let said = format!("this isn't JSON: {e}");
                self.memo.remember_json(root, Err(Arc::new(e)));
                fail(said)
            }
        }
    }

    /// Why the JSON document at `path` did not parse, or None where it did.
    /// `path` is the document itself. Reads and parses it if nothing has yet.
    ///
    /// Only a document inside a record is read as its text when it does not
    /// parse, so that one bad value in a Parquet footer costs one row. A
    /// document that is the whole file, read by the JSON template or a glTF
    /// one, still fails to read: a `.json` file that is not JSON is the
    /// template's to refuse.
    #[cold]
    #[inline(never)]
    pub(super) fn json_refusal<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Option<Arc<json::JsonError>>> {
        if path.is_empty() {
            return self.json_doc(doc, path).map(|_| None);
        }
        match self.json_doc(doc, path) {
            Ok(_) => Ok(None),
            Err(e) => match self.memo.json_read(path) {
                Some(Err(why)) => Ok(Some(why.clone())),
                _ => Err(e),
            },
        }
    }

    /// What is wrong with the JSON node at `path`, beyond what every value is
    /// checked for. A number standard JSON cannot write, which `value` holds
    /// as the word the file wrote, is a value Qubero has a name for but the
    /// format does not allow. A whole text that does not parse is invalid,
    /// unless it parsed as far as a value nested deeper than this reader
    /// goes, in which case the text may be JSON and is only not read as it.
    #[cold]
    #[inline(never)]
    pub(super) fn json_problem<S: Source>(&mut self, doc: &Document<S>, path: &[usize], r: &Resolved, value: &Value) -> R<Option<Problem>> {
        Ok(match (&r.ty, value) {
            (Ty::Json(Shape::Number, _), Value::Str(_)) => {
                Some(Problem { tier: Tier::Undefined, text: "Not allowed in standard JSON".into() })
            }
            (Ty::Json(Shape::Doc, _), _) => match self.json_refusal(doc, path)?.as_deref() {
                None => None,
                Some(json::JsonError::Syntax(said)) => Some(Problem { tier: Tier::Invalid, text: format!("Not valid JSON: {said}") }),
                Some(json::JsonError::TooDeep { at }) => Some(Problem {
                    tier: Tier::Undefined,
                    text: format!("Not read as JSON: nested more than {} levels deep at byte {at}", json::JsonError::MAX_DEPTH),
                }),
            },
            _ => None,
        })
    }

    /// The JSON document at `path` as one line of its own text: whitespace
    /// outside strings closed up to single spaces, and the whole cut at
    /// [`PREVIEW_CHARS`] characters with `…` after it. Reads at most
    /// [`PREVIEW_BYTES`] of the document and parses none of it, so the line
    /// for a record holding a document of hundreds of kilobytes costs one
    /// short read, inside a stream as well as in the file.
    #[cold]
    #[inline(never)]
    pub(super) fn json_preview<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<String> {
        self.resolve(doc, path)?;
        let bytes = self.size_of(doc, path)? / 8;
        let r = self.memo[path].clone();
        let read = bytes.min(PREVIEW_BYTES);
        let text = self.read(doc, &r, r.offset, read * 8)?;
        Ok(one_line(&text, bytes > read))
    }

    /// The parsed value at `path`, which must be a JSON node.
    fn json_val<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<(u64, Arc<Val>)> {
        let (root, tree) = self.json_doc(doc, path)?;
        let base = self.memo[&root].offset;
        let mut val = tree;
        for &i in &path[root.len()..] {
            let Some(child) = val.child(i) else { return fail("no such value") };
            val = Arc::new(child.clone());
        }
        Ok((base, val))
    }

    /// Place child `idx` of the JSON node at `parent`. Where it sits is where
    /// its text sits, which the parse already worked out, so nothing is read
    /// and nothing is walked.
    pub(super) fn resolve_json_child<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<()> {
        let (parent, idx) = (&path[..path.len() - 1], path[path.len() - 1]);
        let (base, val) = self.json_val(doc, parent)?;
        let (Some(child), Some(name)) = (val.child(idx), val.child_name(idx)) else {
            return fail("no such value");
        };
        // What the template said this value would be, if it said anything.
        // The schema walks down with the tree: the parent's entry for this
        // key is the child's whole schema.
        let schema = match &self.memo[parent].ty {
            Ty::Json(_, Some(s)) => s.member(&name),
            _ => None,
        };
        // What the member covers, rather than what its value covers: from its
        // key to the start of the next member, which takes the colon, the
        // comma and the whitespace between them with it. The members of an
        // object then tile the whole of it bar its braces, so nothing between
        // two of them falls through as bytes nobody accounts for. The last
        // one stops at its value: the closing brace is the object's own.
        let outer = base + val.child_outer_start(idx).unwrap_or(child.start) as u64 * 8;
        let next = match val.child_outer_start(idx + 1) {
            Some(at) => base + at as u64 * 8,
            None => base + child.end as u64 * 8,
        };
        let offset = base + child.start as u64 * 8;
        let end = base + child.end as u64 * 8;
        let r = Resolved {
            name: Name::Field(name.into()),
            ty: Ty::Json(child.kind.shape(), schema),
            offset: outer,
            lsb: false,
            limit: next,
            declared_size: None,
            sized_how: None,
            origin: false,
            size: Some(next - outer),
            payload: Some((offset, end - offset)),
            computed: None,
            // JSON is parsed out of the bytes the field covers, wherever those
            // bytes are: a header inside a decoded stream holds its values
            // there too.
            space: self.memo[parent].space,
            machinery: false,
            elsewhere: false,
            aside: false,
            trace_kind: None,
        };
        self.remember(path, r);
        Ok(())
    }

    /// How many values are inside the JSON node at `path`. None for a
    /// document that does not parse, which reads as its text instead.
    pub(super) fn json_child_count<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<u64> {
        if matches!(self.memo[path].ty, Ty::Json(Shape::Doc, _)) && self.json_refusal(doc, path)?.is_some() {
            return Ok(0);
        }
        Ok(self.json_val(doc, path)?.1.child_count() as u64)
    }

    /// What the JSON node at `path` is worth. Objects and arrays hold their
    /// values rather than being one, and are counted instead.
    pub(super) fn json_value<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Value> {
        let (_, val) = self.json_val(doc, path)?;
        Ok(match &val.kind {
            Kind::Object(_) | Kind::Array(_) => Value::Composite { count: val.child_count() as u64 },
            Kind::Text(s) => Value::Str(s.clone()),
            Kind::Int(v) => Value::Int(*v),
            // NaN and the infinities, which standard JSON cannot write, are
            // shown as the words the file wrote: a float would print `inf`.
            Kind::Float(v) if !v.is_finite() => Value::Str(non_finite_word(*v).into()),
            Kind::Float(v) => Value::Float(*v),
            // Written as words in the file, and shown as the words they are.
            Kind::Bool(b) => Value::Str(if *b { "true".into() } else { "false".into() }),
            Kind::Null => Value::Str("null".into()),
        })
    }

    /// Which child of the JSON node at `path` is called `name`: a key of an
    /// object, or an index of an array written as a number.
    pub(super) fn json_index<S: Source>(&mut self, doc: &Document<S>, path: &[usize], name: &str) -> R<Option<usize>> {
        Ok(self.json_val(doc, path)?.1.index_of(name))
    }
}

/// How many bytes of a JSON document [`Evaluator::json_preview`] reads.
const PREVIEW_BYTES: u64 = 1024;

/// How many characters of a JSON document [`Evaluator::json_preview`] keeps.
const PREVIEW_CHARS: usize = 256;

/// The word a JSON reader that allows them writes for a float with no digits,
/// which is what Python's `json` module writes.
fn non_finite_word(v: f64) -> &'static str {
    if v.is_nan() {
        "NaN"
    } else if v > 0.0 {
        "Infinity"
    } else {
        "-Infinity"
    }
}

/// The start of a JSON text as one line. Each run of spaces, tabs and line
/// breaks outside a string becomes one space, and the whitespace before the
/// first character goes. A string is copied as it is, escapes and all, so a
/// key or a value reads as the file wrote it. `more` says the document goes
/// on past `text`, which earns the `…` too.
fn one_line(text: &[u8], more: bool) -> String {
    let mut out: Vec<u8> = Vec::with_capacity(text.len());
    let (mut in_string, mut escaped, mut space) = (false, false, false);
    for &b in text {
        if in_string {
            out.push(b);
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            continue;
        }
        if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(b' ');
            space = false;
        }
        if b == b'"' {
            in_string = true;
        }
        out.push(b);
    }
    // A read that stopped part way through a character leaves its first bytes
    // at the end, and those are not a character yet.
    if more {
        if let Err(e) = std::str::from_utf8(&out) {
            if e.error_len().is_none() {
                out.truncate(e.valid_up_to());
            }
        }
    }
    let text = String::from_utf8_lossy(&out);
    let mut line: String = text.chars().take(PREVIEW_CHARS).collect();
    if !line.is_empty() && (more || text.chars().nth(PREVIEW_CHARS).is_some()) {
        line.push('\u{2026}');
    }
    line
}

#[cfg(test)]
mod tests {
    use super::one_line;

    #[test]
    fn a_document_on_one_line_keeps_its_strings_and_closes_up_the_rest() {
        let text = b"  {\n  \"a b\":  [1,\t2],\r\n  \"q\": \"x \\\"  y\"\n}\n";
        assert_eq!(one_line(text, false), r#"{ "a b": [1, 2], "q": "x \"  y" }"#);
        assert_eq!(one_line(b"", false), "");
        assert_eq!(one_line(b"  \n ", true), "");
    }

    #[test]
    fn a_long_document_is_cut_with_an_ellipsis() {
        let text = format!("[{}]", "1,".repeat(200));
        let line = one_line(text.as_bytes(), false);
        assert_eq!(line.chars().count(), 257);
        assert!(line.starts_with("[1,1,") && line.ends_with(",1\u{2026}"), "{line}");
        // A document that goes on past what was read says so, however short
        // the part that was read.
        assert_eq!(one_line(b"{\"a\": 1", true), "{\"a\": 1\u{2026}");
        // A read that stopped inside a character drops the start of it.
        assert_eq!(one_line("[\"\u{e9}".as_bytes().split_last().unwrap().1, true), "[\"\u{2026}");
    }
}

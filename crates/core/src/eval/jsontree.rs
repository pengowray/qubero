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

/// Fields read under a folded string before its entry in the column says how
/// many of them are wrong.
const FOLD_READ: u64 = 64;

/// The bits of a JSON string holding one byte as hex: two digits and the
/// quotes.
const ONE_BYTE_STRING: u64 = 4 * 8;

/// A JSON string read as something is three nodes in the tree, all with the
/// member's name: the string, the decoded run over its digits, and what the
/// run holds. The linear views and the listing draw them as one, and this says
/// what that one holds.
pub(super) enum JsonFold {
    /// The run holds one plain value, a run of bytes or a number. The string
    /// reads as that value and has nothing to open.
    Value(Box<NodeInfo>),
    /// The run holds a structure or a list, read from hex digits. The string
    /// keeps its digits as its value, and its fields are the structure's. See
    /// [`FoldedFields`].
    Fields(Box<NodeInfo>),
}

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
            Some(Err(e)) => return fail(not_json(e)),
            None => {}
        }
        let r = self.memo[&root].clone();
        let size = r.declared_size.unwrap_or(r.limit - r.offset);
        let text = self.read(doc, &r, r.offset, size)?;
        // A text that does not parse is remembered as not parsing, the same
        // way a parse is remembered. A read that has to wait for its bytes
        // has not got as far as the parse, and is not remembered at all.
        let comments = matches!(&r.ty, Ty::Json(_, Some(s)) if s.comments);
        match json::parse_allowing(&text, comments) {
            Ok(v) => {
                let val = Arc::new(v);
                self.memo.remember_json(root.clone(), Ok(val.clone()));
                Ok((root, val))
            }
            Err(e) => {
                let said = not_json(&e);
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
            (Ty::Json(Shape::Doc, _), _) => self.json_refusal(doc, path)?.map(|why| {
                let place = |at: usize| listing::address_text(r.offset + at as u64 * 8, r.space).trim_start_matches('@').to_string();
                match &*why {
                    json::JsonError::Syntax { .. } => Problem { tier: Tier::Invalid, text: format!("Not valid JSON: {}", why.worded(place)) },
                    json::JsonError::TooDeep { .. } => Problem { tier: Tier::Undefined, text: capitalized(&why.worded(place)) },
                }
            }),
            _ => None,
        })
    }

    /// The start of the JSON document at `path` as the text it is, the way a
    /// text field's value is cut: what a row shows for a document that does not
    /// parse. A byte the problem's address points at is where it is here too,
    /// which it would not be in [`Evaluator::json_preview`].
    #[cold]
    #[inline(never)]
    pub(super) fn json_as_text<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<String> {
        let bytes = self.size_of(doc, path)? / 8;
        let r = self.memo[path].clone();
        let shown = bytes.min(TEXT_SHOWN);
        let mut text = self.read(doc, &r, r.offset, shown * 8)?;
        if bytes == shown {
            return Ok(String::from_utf8_lossy(&text).into_owned());
        }
        whole_characters(&mut text);
        Ok(String::from_utf8_lossy(&text).into_owned() + "\u{2026}")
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

    /// `f` asked of the parsed value at `path`, which must be a JSON node,
    /// with where the JSON field starts. The value is borrowed from the parse
    /// rather than copied: a dump's `blocks` object is asked about once for
    /// each of its members, and copying it each time made opening one grow
    /// with the square of its block count.
    fn json_val<S: Source, T>(&mut self, doc: &Document<S>, path: &[usize], f: impl FnOnce(u64, &Val) -> T) -> R<T> {
        let (root, tree) = self.json_doc(doc, path)?;
        let base = self.memo[&root].offset;
        let mut val: &Val = &tree;
        for &i in &path[root.len()..] {
            let Some(child) = val.child(i) else { return fail("no such value") };
            val = child;
        }
        Ok(f(base, val))
    }

    /// Place child `idx` of the JSON node at `parent`. Where it sits is where
    /// its text sits, which the parse already worked out, so nothing is read
    /// and nothing is walked.
    pub(super) fn resolve_json_child<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<()> {
        let (parent, idx) = (&path[..path.len() - 1], path[path.len() - 1]);
        let found = self.json_val(doc, parent, |base, val| {
            let (child, name) = (val.child(idx)?, val.child_name(idx)?);
            let outer = val.child_outer_start(idx).unwrap_or(child.start);
            let next = val.child_outer_start(idx + 1);
            Some((base, child.kind.shape(), child.start, child.end, outer, next, name))
        })?;
        let Some((base, shape, start, end, outer, next, name)) = found else {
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
        let outer = base + outer as u64 * 8;
        let next = match next {
            Some(at) => base + at as u64 * 8,
            None => base + end as u64 * 8,
        };
        let offset = base + start as u64 * 8;
        let end = base + end as u64 * 8;
        let r = Resolved {
            name: Name::Field(name.into()),
            ty: Ty::Json(shape, schema),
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
            case: CasePath::NONE,
        };
        self.remember(path, r);
        Ok(())
    }

    /// Place the reading of the JSON string `parent`, which is its one child.
    ///
    /// The reading covers the characters between the quotes and nothing else.
    /// A string's node covers its member's key, colon and comma too, and its
    /// payload starts at the opening quote, so the reading starts one byte
    /// into the payload and stops one byte before its end. A join that takes
    /// a block from this node then takes the digits, not the punctuation.
    ///
    /// The string is not parsed again: where its quotes are is on the node.
    pub(super) fn place_json_reading(&self, parent: &[usize], reading: &Ty) -> R<Option<Place>> {
        let pr = &self.memo[parent];
        let Some((at, len)) = pr.payload else { return fail("no such value") };
        if len < 16 {
            return fail("no such value");
        }
        Ok(Some(Place {
            name: pr.name.clone(),
            ty: reading.clone(),
            offset: at + 8,
            limit: at + len - 8,
            space: pr.space,
            machinery: false,
            elsewhere: false,
            aside: false,
            trace_kind: None,
        }))
    }

    /// How many values are inside the JSON node at `path`. A string the
    /// template reads as something holds that reading and nothing else, and a
    /// document that does not parse holds nothing: it reads as its text.
    pub(super) fn json_child_count<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<u64> {
        if let Ty::Json(shape, schema) = &self.memo[path].ty {
            if JsonSchema::reading_of(*shape, schema).is_some() {
                return Ok(1);
            }
            if *shape == Shape::Doc && self.json_refusal(doc, path)?.is_some() {
                return Ok(0);
            }
        }
        self.json_val(doc, path, |_, val| val.child_count() as u64)
    }

    /// What the JSON node at `path` is worth. Objects and arrays hold their
    /// values rather than being one, and are counted instead.
    pub(super) fn json_value<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Value> {
        self.json_val(doc, path, |_, val| match &val.kind {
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

    /// What is wrong with the digits of the JSON string at `path`, when the
    /// template reads them as hex and they will not decode: the character
    /// that stopped them and where it is, or how many digits there are. The
    /// refusal on the reading carries only which of the two it was.
    #[inline(never)]
    pub(super) fn hex_fault<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Option<Problem>> {
        let Ty::Json(shape, schema) = &self.memo[path].ty else { return Ok(None) };
        if JsonSchema::reading_of(*shape, schema).is_none() {
            return Ok(None);
        }
        // Digits that cannot be read leave the string with no mark rather
        // than failing its row, as a check that cannot be worked out does.
        match self.hex_digits(doc, path) {
            Ok(Some((codec, text))) => Ok(crate::codec::hex::fault_in(codec, &text).map(|f| Problem { tier: Tier::Invalid, text: f.message() })),
            Ok(None) | Err(EvalError::Failed(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// How the JSON string at `path` and its reading fold into one row, when
    /// they do. See [`JsonFold`]. Nothing for a string with no reading, and
    /// for one whose reading will not decode: that one keeps its rows, since
    /// the row of the reading is where the refusal is.
    ///
    /// The tree keeps all three levels: the cursor still reaches the decoded
    /// run and the bytes in it, which is what maps a digit pair to its byte.
    #[cold]
    #[inline(never)]
    pub(super) fn json_fold<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Option<JsonFold>> {
        let Ty::Json(shape, schema) = &self.memo[path].ty else { return Ok(None) };
        if JsonSchema::reading_of(*shape, schema).is_none() {
            return Ok(None);
        }
        let hex = reads_as_hex(*shape, schema);
        let mut run = path.to_vec();
        run.push(0);
        match self.resolve(doc, &run) {
            Ok(()) => {}
            Err(e) if e.interrupted() => return Err(e),
            Err(_) => return Ok(None),
        }
        if !matches!(self.memo[&run].ty, Ty::Decoded { .. }) || matches!(self.spaces.get(&run), Some(space::Opened::Refused(_))) {
            return Ok(None);
        }
        let mut inner = run;
        inner.push(0);
        match self.row(doc, &inner) {
            Ok(n) if n.absent => Ok(None),
            Ok(n) if !n.composite => Ok(Some(JsonFold::Value(Box::new(n)))),
            // A stream inside the hex, or a field read somewhere else, has a
            // name and an offer to open of its own, so only a structure or a
            // list gives its children to the string.
            Ok(n) if hex.is_some() && n.child_count > 0 && matches!(self.memo[&inner].ty.base(), Ty::Struct(_) | Ty::Array { .. } | Ty::Repeat { .. }) => {
                Ok(Some(JsonFold::Fields(Box::new(n))))
            }
            Ok(_) => Ok(None),
            Err(e) if e.interrupted() => Err(e),
            Err(_) => Ok(None),
        }
    }

    /// The entry in the column for the JSON string at `path` whose fields are
    /// at `info.fields_at`.
    ///
    /// The column shows none of the fields, so the entry is the only place it
    /// can say one of them is wrong. A fault is counted when the field it is
    /// on is read, so the fields are read first: the first [`FOLD_READ`] of
    /// them, which is all of them for every structure the formats declare.
    #[cold]
    #[inline(never)]
    pub(super) fn folded_span<S: Source>(&mut self, doc: &Document<S>, path: &[usize], info: &NodeInfo) -> R<Span> {
        if let Some(fields) = &info.fields_at {
            match self.children(doc, &fields.path, 0, fields.count.min(FOLD_READ)) {
                Err(e) if e.interrupted() => return Err(e),
                _ => {}
            }
        }
        let mut span = self.span_of(doc, path, info)?;
        span.problems_within = self.problems.within(path);
        // One decoded byte is not worth a document of its own, and the chip is
        // marked for what opens. The listing and the inspector still offer it.
        span.opens = self.memo[path].payload.is_some_and(|(_, bits)| bits > ONE_BYTE_STRING);
        Ok(span)
    }

    /// The path of the structure whose fields a view lists under the node at
    /// `path`, when that is not the node itself. See [`FoldedFields`].
    pub(super) fn fields_under<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Option<Vec<usize>>> {
        self.resolve(doc, path)?;
        if !matches!(self.memo[path].ty, Ty::Json(Shape::Text, Some(_))) {
            return Ok(None);
        }
        Ok(match self.json_fold(doc, path)? {
            Some(JsonFold::Fields(inner)) => Some(inner.path),
            _ => None,
        })
    }

    /// The characters between the quotes of the JSON string at `path`, when
    /// its reading is a hex run, and the codec that reads them.
    pub(super) fn hex_digits<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Option<(crate::codec::Codec, Vec<u8>)>> {
        use crate::codec::Codec;
        let mut digits = path.to_vec();
        digits.push(0);
        self.resolve(doc, &digits)?;
        let Ty::Decoded { codec: Packing::Fixed(codec @ (Codec::Hex | Codec::HexOrDash)), .. } = self.memo[&digits].ty else {
            return Ok(None);
        };
        let size = self.size_of(doc, &digits)?;
        let r = self.memo[&digits].clone();
        Ok(Some((codec, self.read(doc, &r, r.offset, size)?)))
    }

    /// What a JSON string read as one value shows when some of its bytes are
    /// unknown: the pairs of digits there are, and `??` for the others.
    #[cold]
    #[inline(never)]
    pub(super) fn known_pairs<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<String> {
        // As many as the preview of a run of bytes has.
        const SHOWN: usize = 16;
        let digits = match self.hex_digits(doc, path)? {
            Some((_, text)) => text,
            None => Vec::new(),
        };
        let digits: Vec<u8> = digits.into_iter().filter(|c| c.is_ascii_hexdigit() || *c == b'-').collect();
        let pairs: Vec<String> = digits
            .chunks(2)
            .take(SHOWN)
            .map(|p| if p.iter().all(u8::is_ascii_hexdigit) { String::from_utf8_lossy(p).to_ascii_lowercase() } else { "??".to_string() })
            .collect();
        Ok(format!("{}{}", pairs.join(" "), if digits.len() > SHOWN * 2 { "\u{2026}" } else { "" }))
    }

    /// Which member of the JSON object at `path` has the key `n` written in
    /// decimal, the first in the file when more than one has. Nothing when
    /// none has, and for a node that is not an object. See
    /// [`Expr::JsonMember`].
    pub(super) fn json_numbered<S: Source>(&mut self, doc: &Document<S>, path: &[usize], n: i128) -> R<Option<usize>> {
        self.resolve(doc, path)?;
        if !matches!(self.memo[path].ty, Ty::Json(json::Shape::Doc | json::Shape::Object, _)) {
            return Ok(None);
        }
        self.json_val(doc, path, |_, val| match &val.kind {
            Kind::Object(members) => members.iter().position(|(key, _)| super::expr::decimal_key(key).is_some_and(|k| k as i128 == n)),
            _ => None,
        })
    }

    /// Which child of the JSON node at `path` is called `name`: a key of an
    /// object, or an index of an array written as a number.
    pub(super) fn json_index<S: Source>(&mut self, doc: &Document<S>, path: &[usize], name: &str) -> R<Option<usize>> {
        self.json_val(doc, path, |_, val| val.index_of(name))
    }
}

/// How many bytes of a JSON document [`Evaluator::json_preview`] reads.
const PREVIEW_BYTES: u64 = 1024;

/// How many bytes of one [`Evaluator::json_as_text`] shows, as many as the
/// value of a text field does.
const TEXT_SHOWN: u64 = 256;

/// Take the start of a character off the end of `text`, where a read that
/// stopped part way through one left it.
fn whole_characters(text: &mut Vec<u8>) {
    if let Err(e) = std::str::from_utf8(text) {
        if e.error_len().is_none() {
            text.truncate(e.valid_up_to());
        }
    }
}

/// How many characters of a JSON document [`Evaluator::json_preview`] keeps.
const PREVIEW_CHARS: usize = 256;

/// The word a JSON reader that allows them writes for NaN and the infinities,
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
    if more {
        whole_characters(&mut out);
    }
    let text = String::from_utf8_lossy(&out);
    let mut line: String = text.chars().take(PREVIEW_CHARS).collect();
    if !line.is_empty() && (more || text.chars().nth(PREVIEW_CHARS).is_some()) {
        line.push('\u{2026}');
    }
    line
}

/// Why a text is not read as JSON, for a document that then does not read at
/// all. A text nested too deep may be JSON, so nothing says it is not.
fn not_json(why: &json::JsonError) -> String {
    match why {
        json::JsonError::Syntax { .. } => format!("this isn't JSON: {why}"),
        json::JsonError::TooDeep { .. } => why.to_string(),
    }
}

/// `said` with its first letter in upper case, for a message that is a
/// sentence on one row and the end of one on another.
fn capitalized(said: &str) -> String {
    let mut chars = said.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

#[cfg(test)]
mod tests {
    use super::one_line;
    use crate::document::Document;
    use crate::eval::{EvalError, Evaluator, FoldedFields, Tab, Value};
    use crate::source::MemSource;
    use crate::template::{Expr as E, JsonSchema, Template, Ty as T};

    /// A dump of the shape Proxmark3 writes, cut down: a card's identity, and
    /// two blocks of its memory as hex. `Bad` is not hex at all. The members
    /// after `Empty` are the cases a real dump should not have: digits written
    /// as JSON escapes, a number and an object where hex was expected, an odd
    /// number of digits, and a table of rows each keyed by a hex byte.
    const DUMP: &str = concat!(
        "{\n",
        "  \"Card\": {\"UID\": \"01020304\", \"SAK\": \"08\", \"Note\": \"plain\"},\n",
        "  \"Block\": \"aabb08\",\n",
        "  \"Bad\": \"0G\",\n",
        "  \"Empty\": \"\",\n",
        "  \"Escaped\": \"\\u0030\\u0031\",\n",
        "  \"Num\": 8,\n",
        "  \"Obj\": {\"x\": 1},\n",
        "  \"Odd\": \"123\",\n",
        "  \"Rows\": {\"z\": {\"Id\": \"zz\", \"Val\": \"09\"}, \"a\": {\"Id\": \"0a\", \"Val\": \"01\"}, \"b\": {\"Id\": \"14\", \"Val\": \"02\"}}\n",
        "}\n",
    );

    fn block() -> T {
        T::structure("block", vec![("a", T::u8()), ("b", T::u8()), ("c", T::u8())])
    }

    fn template() -> Template {
        let schema = JsonSchema::object(
            None,
            vec![
                (
                    "Card",
                    JsonSchema::object(
                        Some("card"),
                        vec![("UID", JsonSchema::hex("uid", T::bytes(E::Remaining))), ("SAK", JsonSchema::hex("sak", T::u8()))],
                    ),
                ),
                ("Block", JsonSchema::hex("block", block())),
                ("Bad", JsonSchema::hex("block", block())),
                ("Empty", JsonSchema::hex("bytes", T::bytes(E::Remaining))),
                ("Escaped", JsonSchema::hex("esc", T::u8())),
                ("Num", JsonSchema::hex("num", T::u8())),
                ("Obj", JsonSchema::hex("obj", T::u8())),
                ("Odd", JsonSchema::hex("bytes", T::bytes(E::Remaining))),
                (
                    "Rows",
                    JsonSchema::table("rows", JsonSchema::object(Some("row"), vec![("Id", JsonSchema::hex("id", T::u8())), ("Val", JsonSchema::hex("val", T::u8()))])),
                ),
            ],
        );
        let rows = || E::within(&["json", "Rows"]);
        Template::new(
            "dump",
            T::structure(
                "dump",
                vec![
                    ("json", T::json_as(schema)),
                    ("sak", T::computed(E::within(&["json", "Card", "SAK"]))),
                    ("c", T::computed(E::within(&["json", "Block", "c"]))),
                    ("bad", T::computed(E::within(&["json", "Bad", "c"]))),
                    ("num", T::computed(E::within(&["json", "Num"]))),
                    ("odd", T::computed(E::within(&["json", "Odd"]))),
                    ("row", T::computed(E::tagged_in(rows(), &["Id"], 0x14, &["Val"]))),
                    ("row_by_digits", T::computed(E::tagged_text_any_case(rows(), &["Id"], "14", &["Val"]))),
                ],
            ),
        )
    }

    fn eval(text: &str) -> (Document<MemSource>, Evaluator) {
        (Document::new(MemSource(text.as_bytes().to_vec())), Evaluator::new(template()))
    }

    fn byte_of(text: &str, needle: &str) -> u64 {
        text.find(needle).expect("in the dump") as u64 * 8
    }

    /// The string keeps its row and its text to edit, and reads as the value
    /// its digits stand for; the reading is still its one child in the tree,
    /// over the digits and nothing else.
    #[test]
    fn a_string_with_a_reading_holds_it_over_its_digits() {
        let (d, mut ev) = eval(DUMP);
        let sak = ev.node(&d, &[0, 0, 1]).unwrap();
        assert_eq!(sak.name, "SAK");
        assert_eq!(sak.type_name, "sak");
        assert_eq!(sak.value, Value::Str("8".into()));
        assert_eq!(sak.edit_text.as_deref(), Some("08"));
        assert_eq!(sak.read_as.as_deref(), Some("Hex digits as stored in the file. They read as 8."));
        // A run of bytes reads as the same digits, and says nothing more.
        assert_eq!(ev.node(&d, &[0, 0, 0]).unwrap().read_as, None);
        assert_eq!(sak.child_count, 0, "one row, not three");
        assert!(!sak.composite);
        assert!(sak.editable, "the string stays text that can be edited");
        assert_eq!(sak.problem, None);
        let reading = ev.node(&d, &[0, 0, 1, 0]).unwrap();
        assert_eq!(reading.name, "SAK");
        assert_eq!(reading.offset_bits, byte_of(DUMP, "08\""));
        assert_eq!(reading.size_bits, 16);
        assert!(reading.decoded);
        let byte = ev.node(&d, &[0, 0, 1, 0, 0]).unwrap();
        assert_eq!(byte.value, Value::UInt(8));
        assert_ne!(byte.space, 0);
        // A string the template gives no reading is a leaf, as before.
        let note = ev.node(&d, &[0, 0, 2]).unwrap();
        assert_eq!((note.child_count, note.composite), (0, false));
        assert_eq!(note.value, Value::Str("plain".into()));
    }

    #[test]
    fn a_reading_of_a_structure_reads_each_byte() {
        let (d, mut ev) = eval(DUMP);
        let reading = ev.node(&d, &[0, 1, 0]).unwrap();
        assert_eq!(reading.offset_bits, byte_of(DUMP, "aabb08"));
        assert_eq!(reading.size_bits, 6 * 8);
        let seen: Vec<Value> = (0..3).map(|i| ev.node(&d, &[0, 1, 0, 0, i]).unwrap().value).collect();
        assert_eq!(seen, [Value::UInt(0xaa), Value::UInt(0xbb), Value::UInt(8)]);
    }

    /// A path that reaches a string with a reading goes on into what it is
    /// read as: `json.Card.SAK` is the byte, not the text.
    #[test]
    fn a_path_goes_through_the_reading() {
        let (d, mut ev) = eval(DUMP);
        assert_eq!(ev.node(&d, &[1]).unwrap().value, Value::Int(8));
        assert_eq!(ev.node(&d, &[2]).unwrap().value, Value::Int(8));
    }

    /// Digits that are not hex refuse that one reading. The string is still
    /// a string, and every other reading is unharmed.
    #[test]
    fn a_bad_string_refuses_only_its_own_reading() {
        let (d, mut ev) = eval(DUMP);
        let bad = ev.node(&d, &[0, 2]).unwrap();
        assert_eq!(bad.value, Value::Str("0G".into()));
        assert_eq!(bad.child_count, 1);
        assert_eq!(bad.problem.map(|p| p.text).as_deref(), Some("Not hex: \"G\" at character 2 of the string"));
        let reading = ev.node(&d, &[0, 2, 0]).unwrap();
        assert!(reading.refused.is_some(), "{reading:?}");
        assert_eq!(reading.child_count, 0);
        assert_eq!(ev.node(&d, &[0, 1, 0, 0, 2]).unwrap().value, Value::UInt(8));
        assert_eq!(ev.node(&d, &[1]).unwrap().value, Value::Int(8));
        // A path into it stops at the refusal, and only that field fails.
        match ev.node(&d, &[3]) {
            Err(EvalError::Failed(why)) => assert_eq!(why, "can't read Bad (not hex: a character isn't a hex digit)"),
            other => panic!("{other:?}"),
        }
        assert_eq!(ev.node(&d, &[2]).unwrap().value, Value::Int(8));
        assert_eq!(ev.node(&d, &[]).unwrap().child_count, 8);
    }

    /// Typing new digits into the string changes what it reads as.
    #[test]
    fn an_edit_to_the_string_changes_the_reading() {
        let (mut d, mut ev) = eval(DUMP);
        assert_eq!(ev.node(&d, &[1]).unwrap().value, Value::Int(8));
        let w = match ev.prepare_write(&d, &[0, 0, 1], "88") {
            Ok(w) => w,
            Err(EvalError::Failed(why)) => panic!("{why}"),
            Err(other) => panic!("{other:?}"),
        };
        assert_eq!(w.n_bits, w.old_bits);
        d.replace_bits(w.offset_bits, &w.data, w.n_bits, w.old_bits);
        ev.invalidate_from(w.offset_bits);
        assert_eq!(ev.node(&d, &[0, 0, 1]).unwrap().edit_text.as_deref(), Some("88"));
        assert_eq!(ev.node(&d, &[0, 0, 1, 0, 0]).unwrap().value, Value::UInt(0x88));
        assert_eq!(ev.node(&d, &[1]).unwrap().value, Value::Int(0x88));
    }

    /// A string read as hex takes hex digits, as the file stores them. The
    /// value its row shows, typed back, is refused with why, and nothing is
    /// written.
    #[test]
    fn a_hex_string_takes_only_hex_digits() {
        let (d, mut ev) = eval(DUMP);
        for typed in ["0x88", "8", "zz"] {
            match ev.prepare_write(&d, &[0, 0, 1], typed) {
                Err(EvalError::Failed(why)) => assert!(why.ends_with("Type the hex digits as the file stores them, two for each byte."), "{typed}: {why}"),
                other => panic!("{typed}: {other:?}"),
            }
        }
        assert!(ev.prepare_write(&d, &[0, 0, 1], "8A").is_ok());
        // A string with no reading still takes any text.
        assert!(ev.prepare_write(&d, &[0, 0, 2], "0x88").is_ok());
    }

    /// In the annotation column a string read as one value is one entry over
    /// its key, digits and quotes, saying the value. One read as a structure
    /// is one entry too, saying its digits, and opens as a document.
    #[test]
    fn a_string_read_as_one_value_is_one_span() {
        let (d, mut ev) = eval(DUMP);
        let line_start = byte_of(DUMP, "  \"Card\"");
        let line_end = byte_of(DUMP, "  \"Block\"");
        let spans = ev.spans(&d, line_start, line_end, 100).unwrap();
        let sak: Vec<_> = spans.iter().filter(|s| s.name == "SAK").collect();
        assert_eq!(sak.len(), 1, "{spans:#?}");
        assert_eq!((sak[0].path.clone(), sak[0].value.clone()), (vec![0, 0, 1], Value::Str("8".into())));
        let block_end = byte_of(DUMP, "  \"Bad\"");
        let block = ev.spans(&d, line_end, block_end, 100).unwrap();
        let block: Vec<_> = block.iter().filter(|s| s.name == "Block").collect();
        assert_eq!(block.len(), 1, "{block:#?}");
        assert_eq!((block[0].path.clone(), block[0].value.clone(), block[0].opens), (vec![0, 1], Value::Str("aabb08".into()), true));
        assert_eq!((block[0].offset_bits, block[0].size_bits), (byte_of(DUMP, "\"Block\""), byte_of(DUMP, "\"Bad\"") - byte_of(DUMP, "\"Block\"")));
        // Digits that will not decode keep the entry for the run, which says
        // why, beside the string's own.
        let bad = ev.spans(&d, byte_of(DUMP, "\"Bad\""), byte_of(DUMP, "\"Empty\""), 100).unwrap();
        assert!(bad.iter().filter(|s| s.name == "Bad").count() > 1, "{bad:#?}");
    }

    /// A string read as a structure opens straight onto the structure's
    /// fields in a tab, with the paths the tree has for them. The tree itself
    /// keeps the run and the structure, each where it was.
    #[test]
    fn a_string_read_as_a_structure_lists_the_fields() {
        let (d, mut ev) = eval(DUMP);
        let tree = ev.node(&d, &[0, 1]).unwrap();
        assert_eq!(tree.child_count, 1);
        assert_eq!(tree.fields_at, Some(FoldedFields { path: vec![0, 1, 0, 0], count: 3, unit: None }));
        assert_eq!(ev.children(&d, &[0, 1], 0, 9).unwrap()[0].path, [0, 1, 0]);

        let mut tab = Tab::new(&mut ev, &d, Vec::new());
        let block = tab.node(&[0, 1]).unwrap();
        assert_eq!((block.child_count, block.value.clone()), (3, Value::Str("aabb08".into())));
        assert!(block.composite && block.editable);
        let fields = tab.children(&[0, 1], 0, block.child_count).unwrap();
        let seen: Vec<_> = fields.iter().map(|f| (f.name.as_str(), f.path.clone())).collect();
        assert_eq!(seen, [("a", vec![0, 1, 0, 0, 0]), ("b", vec![0, 1, 0, 0, 1]), ("c", vec![0, 1, 0, 0, 2])]);
        assert_eq!(tab.children_ready(&[0, 1], 1, 2).0[0].name, "b");
        // The run is still there to open, and the cursor still reaches it.
        assert!(tab.node(&[0, 1, 0]).unwrap().decoded);
        assert_eq!(tab.locate(byte_of(DUMP, "aabb08")).unwrap(), [0, 1, 0]);
        // A plain reading, a refused one and an ordinary object are not.
        for path in [vec![0, 0, 1], vec![0, 2], vec![0, 0]] {
            assert_eq!(tab.node(&path).unwrap().fields_at, None, "{path:?}");
        }
        assert_eq!(tab.children(&[0, 2], 0, 9).unwrap()[0].path, [0, 2, 0]);
    }

    /// A wrong value inside the structure is counted once, under the string.
    #[test]
    fn a_fault_under_a_folded_string_is_counted_once() {
        let word = T::structure("word", vec![("a", T::u8()), ("b", T::u8())]).field_valid("a", crate::template::Valid::Eq(E::lit(1)));
        let schema = JsonSchema::object(None, vec![("Word", JsonSchema::hex("word", word))]);
        let (d, _) = eval("{\"Word\": \"0203\"}");
        let mut ev = Evaluator::new(Template::new("dump", T::structure("dump", vec![("json", T::json_as(schema))])));
        let mut tab = Tab::new(&mut ev, &d, Vec::new());
        assert!(tab.children(&[0, 0], 0, 2).unwrap()[0].problem.is_some());
        let word = tab.node(&[0, 0]).unwrap();
        assert_eq!((word.problem, word.problems_within), (None, (1, 0)));
        assert_eq!(tab.node(&[]).unwrap().problems_within, (1, 0));
    }

    /// The string's entry in the annotation column counts the wrong values
    /// among the fields, which the column does not show, and is marked as one
    /// that opens when it holds more than a byte.
    #[test]
    fn a_folded_string_says_in_the_column_what_is_wrong_inside() {
        let word = T::structure("word", vec![("a", T::u8()), ("rest", T::bytes(E::Remaining))]).field_valid("a", crate::template::Valid::Eq(E::lit(1)));
        let schema = JsonSchema::object(None, vec![("Word", JsonSchema::hex("word", word.clone())), ("Good", JsonSchema::hex("word", word.clone())), ("Byte", JsonSchema::hex("word", word))]);
        let text = "{\"Word\": \"0203\", \"Good\": \"0103\", \"Byte\": \"01\"}";
        let (d, _) = eval(text);
        let mut ev = Evaluator::new(Template::new("dump", T::structure("dump", vec![("json", T::json_as(schema))])));
        let spans = ev.spans(&d, 0, text.len() as u64 * 8, 100).unwrap();
        let seen: Vec<_> = spans.iter().filter(|s| !s.gap && s.name != "json").map(|s| (s.name.as_str(), s.problems_within, s.opens)).collect();
        assert_eq!(seen, [("Word", (1, 0), true), ("Good", (0, 0), true), ("Byte", (0, 0), false)]);
    }

    /// Typing hex digits into a string read as a structure changes its
    /// fields, and anything else is refused.
    #[test]
    fn a_folded_string_takes_only_hex_digits() {
        let (mut d, mut ev) = eval(DUMP);
        assert!(ev.prepare_write(&d, &[0, 1], "aabbzz").is_err());
        let Ok(w) = ev.prepare_write(&d, &[0, 1], "010203") else { panic!("refused") };
        d.replace_bits(w.offset_bits, &w.data, w.n_bits, w.old_bits);
        ev.invalidate_from(w.offset_bits);
        let fields = Tab::new(&mut ev, &d, Vec::new()).children(&[0, 1], 0, 3).unwrap();
        assert_eq!(fields[2].value, Value::UInt(3));
    }

    /// An empty string still holds its reading, which is no bytes long and
    /// sits between the two quotes.
    #[test]
    fn an_empty_string_reads_as_nothing() {
        let (d, mut ev) = eval(DUMP);
        let empty = ev.node(&d, &[0, 3]).unwrap();
        assert_eq!((empty.name.as_str(), empty.value.clone()), ("Empty", Value::Str(String::new())));
        let reading = ev.node(&d, &[0, 3, 0]).unwrap();
        assert_eq!(reading.offset_bits, byte_of(DUMP, "\"\",\n") + 8);
        assert_eq!(reading.size_bits, 0);
        assert!(reading.refused.is_none(), "{reading:?}");
    }

    /// The reading covers the digits, and the member still covers its key,
    /// quotes and comma: nothing in the file is left to no field, and a bit of
    /// the key is the member's while a bit of the digits is the reading's.
    #[test]
    fn the_file_is_still_covered_end_to_end() {
        let (d, mut ev) = eval(DUMP);
        let spans = ev.spans(&d, 0, DUMP.len() as u64 * 8, 200).unwrap();
        let gaps: Vec<_> = spans.iter().filter(|s| s.gap).map(|s| (s.offset_bits / 8, s.size_bits / 8, s.name.clone())).collect();
        assert!(gaps.is_empty(), "{gaps:?}");
        assert_eq!(ev.locate(&d, byte_of(DUMP, "\"SAK\"")).unwrap(), [0, 0, 1]);
        assert_eq!(ev.locate(&d, byte_of(DUMP, "08\"")).unwrap(), [0, 0, 1, 0]);
        let mut walk = crate::eval::KindWalk::new(DUMP.len() as u64 * 8);
        let totals = loop {
            let out = ev.kind_totals_step(&d, &mut walk).unwrap();
            if out.done {
                break out;
            }
        };
        assert_eq!(totals.unmapped_bits, 0, "{totals:?}");
        assert_eq!(totals.covered_bits, DUMP.len() as u64 * 8, "{totals:?}");
        // The key and quotes of a string read as something count as text, as
        // they do with no reading, and an object's braces as the object's.
        let kind_of = |name: &str| totals.totals.iter().filter(|t| t.type_name == name).map(|t| t.kind).collect::<Vec<_>>();
        assert_eq!(kind_of("sak"), ["str"], "{totals:?}");
        assert!(kind_of("card").contains(&"composite"), "{totals:?}");
    }

    /// New digits of another length move the reading's end and every member
    /// after it, and the readings after it still read their own digits.
    #[test]
    fn an_edit_that_shortens_the_string_moves_what_follows() {
        let (mut d, mut ev) = eval(DUMP);
        let block_at = ev.node(&d, &[0, 1, 0]).unwrap().offset_bits;
        let w = match ev.prepare_write(&d, &[0, 0, 0], "0102") {
            Ok(w) => w,
            Err(EvalError::Failed(why)) => panic!("{why}"),
            Err(other) => panic!("{other:?}"),
        };
        assert_eq!(w.old_bits - w.n_bits, 4 * 8);
        d.replace_bits(w.offset_bits, &w.data, w.n_bits, w.old_bits);
        ev.invalidate_from(w.offset_bits);
        assert_eq!(ev.node(&d, &[0, 0, 0, 0]).unwrap().size_bits, 4 * 8);
        assert_eq!(ev.node(&d, &[0, 1, 0]).unwrap().offset_bits, block_at - 4 * 8);
        assert_eq!(ev.node(&d, &[0, 1, 0, 0, 2]).unwrap().value, Value::UInt(8));
        assert_eq!(ev.node(&d, &[1]).unwrap().value, Value::Int(8));
    }

    /// The reading is of the characters the file wrote, so digits written as
    /// JSON escapes are refused even though the row shows them as digits.
    #[test]
    fn escaped_digits_are_shown_but_not_read() {
        let (d, mut ev) = eval(DUMP);
        let escaped = ev.node(&d, &[0, 4]).unwrap();
        assert_eq!(escaped.value, Value::Str("01".into()));
        assert_eq!(escaped.child_count, 1);
        assert_eq!(escaped.problem.map(|p| p.text).as_deref(), Some("Not hex: \"\\\\\" at character 1 of the string"));
        let reading = ev.node(&d, &[0, 4, 0]).unwrap();
        assert!(reading.refused.is_some(), "{reading:?}");
    }

    /// A reading is given to strings only. A number or an object the file
    /// wrote where the template expects hex is what it is, with no reading.
    #[test]
    fn a_member_that_is_not_a_string_has_no_reading() {
        let (d, mut ev) = eval(DUMP);
        let num = ev.node(&d, &[0, 5]).unwrap();
        assert_eq!((num.child_count, num.composite), (0, false));
        assert_eq!(num.value, Value::Int(8));
        assert_eq!(ev.node(&d, &[4]).unwrap().value, Value::Int(8));
        let obj = ev.node(&d, &[0, 6]).unwrap();
        assert_eq!(obj.child_count, 1);
        let x = ev.node(&d, &[0, 6, 0]).unwrap();
        assert_eq!((x.name.as_str(), x.value.clone(), x.child_count), ("x", Value::Int(1), 0));
    }

    /// An odd number of digits refuses the reading, and a path into it says
    /// so.
    #[test]
    fn odd_digits_refuse_the_reading() {
        let (d, mut ev) = eval(DUMP);
        let odd = ev.node(&d, &[0, 7]).unwrap();
        assert_eq!(odd.problem.map(|p| p.text).as_deref(), Some("Odd number of hex digits: 3"));
        let reading = ev.node(&d, &[0, 7, 0]).unwrap();
        assert!(reading.refused.is_some(), "{reading:?}");
        match ev.node(&d, &[5]) {
            Err(EvalError::Failed(why)) => assert_eq!(why, "can't read Odd (odd number of hex digits)"),
            other => panic!("{other:?}"),
        }
    }

    /// Members the schema reaches through `rest` get their readings too.
    #[test]
    fn a_table_gives_every_row_its_readings() {
        let (d, mut ev) = eval(DUMP);
        let id = ev.node(&d, &[0, 8, 2, 0]).unwrap();
        assert_eq!((id.name.as_str(), id.type_name.as_str(), id.value.clone()), ("Id", "id", Value::Str("20".into())));
        assert_eq!(ev.node(&d, &[0, 8, 2, 0, 0, 0]).unwrap().value, Value::UInt(0x14));
    }

    /// A lookup keyed by a string with a reading compares what the string
    /// reads as, as every other path does: the row whose `Id` is the byte
    /// 0x14 is found by the number, the row before it whose `Id` is not hex is
    /// passed over, and the digits as text match nothing, since the key is a
    /// byte.
    /// The join (A3) does not go this way: its `Step::Field` stops at the
    /// member, since `through_at` steps only through an `At`, and A3 plans a
    /// `Step::Stream` that takes the reading from there.
    #[test]
    fn a_keyed_lookup_compares_what_the_key_reads_as() {
        let (d, mut ev) = eval(DUMP);
        assert_eq!(ev.node(&d, &[6]).unwrap().value, Value::Int(2));
        // A lookup that finds nothing comes to 0, as it does for any list.
        assert_eq!(ev.node(&d, &[7]).unwrap().value, Value::Int(0));
    }

    #[test]
    fn the_template_text_writes_the_reading() {
        let text = crate::template_text::render(&template());
        assert!(text.contains("SAK: sak as sized(remaining) decoded(hex) u8"), "{text}");
        assert!(text.contains("Block: block as sized(remaining) decoded(hex) block {"), "{text}");
    }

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

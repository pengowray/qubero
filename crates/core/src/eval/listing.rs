//! What the linear views read: the name a row is given, the field under a
//! bit, and the run of spans that covers a stretch of the file.

use super::*;
use super::cells::{kind_of, settle_pieces};

/// One entry in the annotation column: a field, a run of them, or a stretch
/// the template does not describe. Produced by `Evaluator::spans`.
#[derive(Debug, Clone)]
pub struct Span {
    pub path: Vec<usize>,
    pub offset_bits: u64,
    pub size_bits: u64,
    /// Whether the two numbers above count each byte's bits from the bottom.
    /// See `NodeInfo::lsb_first`.
    pub lsb_first: bool,
    pub name: String,
    /// What it sits inside, outermost first.
    pub trail: Vec<String>,
    pub type_name: String,
    pub value: Value,
    /// No field covers these bits.
    pub gap: bool,
    /// How many fields this entry stands for, when a large run of values or
    /// records is shown as one. Zero for a single field.
    pub count: u64,
    /// What one of those is called, singular, when the format has a word for
    /// it: a deflate block holds symbols, not values. None when it has none.
    pub unit: Option<String>,
    /// A structure marked to read on one row, already joined: `local.get 0`
    /// rather than an `op` row and an `imm` row. None for everything else,
    /// which reads as its own value.
    pub line: Option<String>,
    /// The first few values of a run shown as one entry. `512 values` says how
    /// many and nothing about what, and a run of zeroes and a run of samples
    /// are worth telling apart without opening either.
    pub sample: Vec<String>,
    /// The first few element extents of a collapsed run. These let a compact
    /// view show the run's on-disk rhythm without spelling it as `8|12|...`.
    pub parts: Vec<SpanPart>,
    /// The fields a structure read on one row is made of, one per reading in
    /// `line` plus any field that measures another, so a view can draw each
    /// one apart and let a reader select it. Empty for everything else. See
    /// [`LinePiece`].
    pub pieces: Vec<LinePiece>,
    /// How the field's bits divide into framing and value, for the numbers
    /// whose bytes do not read as bytes. None for everything else, and for a
    /// varint whose bytes have not been read yet: the split is worth drawing
    /// when it is known and worth nothing guessed.
    pub bits: Option<crate::varintbits::BitRoles>,
    /// True when the template wrote this structure to hold one value in
    /// several fields, so the name it gave the structure is its own
    /// bookkeeping: `Elsewhere` is not a word the TIFF specification uses, and
    /// a tooltip offering it names a thing nobody can look up. See
    /// [`crate::template::StructDef::inline`].
    pub inline: bool,
    /// What is wrong with this field's value, when something is. The node's
    /// own, since a span is a node: the hex view's chips are built from these
    /// and not from nodes, and a chip that cannot say a signature is wrong is
    /// a view the reader has to leave to find out. See `NodeInfo::problem`.
    pub problem: Option<Problem>,
    /// Wrong values found under this span so far, invalid then undefined. See
    /// `NodeInfo::problems_within`.
    pub problems_within: (u32, u32),
    /// The field this one should be the same as, when the two differ. See
    /// `NodeInfo::copy_differs`. A structure has no entry of its own here, so
    /// the first field of one that differs says it for the structure.
    pub copy_differs: Option<String>,
    /// True when these bytes are a document of their own and can be opened as
    /// one: a compressed run that unpacked, or the contents of one.
    ///
    /// The listing has always been able to work this out, because it holds the
    /// node and the node carries `decoded` and `space_root`. A span does not
    /// carry the node, so the hex view's annotation column could not, and a
    /// reader running down the bytes had no way of knowing there was a file in
    /// front of them. It is the same question either surface asks, so it is
    /// answered once, here.
    pub opens: bool,
    /// What sort of node a decoder's trace laid down this is. See
    /// `NodeInfo::trace_kind`.
    pub trace_kind: Option<crate::codec::tracekind::TraceKind>,
    /// The colour this structure says it is. See `NodeInfo::colour`.
    pub colour: Option<String>,
    /// The element of a list this field is part of, where its bytes hold the
    /// field. The hex view names it in front of its first field and shades
    /// every other one, so a reader can see where one TIFF entry ends and the
    /// next begins without hovering over each chip.
    pub element: Option<SpanElement>,
    /// What points at this field, when it is the first field of something a
    /// pointer placed: the hex view says so on the chip, so a value far from
    /// the entry that locates it still names that entry.
    pub placed_by: Option<SpanPointer>,
    /// What the template works out from this field alone, where a field of
    /// no bits beside it does: `red_x` is stored as 35400 and is worth 0.708.
    /// The chip shows both, so a reader does not have to open the listing to
    /// find the number the stored one stands for.
    pub worth: Option<SpanWorth>,
    /// True when a sibling uses this field's value as a position. See
    /// `NodeInfo::locates`.
    pub locates: bool,
    /// Which of these bytes cannot be read, when some cannot. A field with one
    /// is not a gap: it is known what the bytes are for, and not what they
    /// are. See [`SpanUnread`].
    pub unread: Option<SpanUnread>,
}

/// The bytes of a field that are in a hole: a block missing from a dump, or
/// a byte a hex string has `-` for. See [`Span::unread`] and
/// [`NodeInfo::unread`](super::NodeInfo::unread).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpanUnread {
    /// How many of the span's bits. All of them, or only some: the rest of
    /// the field's bytes are known, and the field has no value without these.
    pub bits: u64,
    /// How many bits were looked at: the field's own, which for a JSON string
    /// folded into one row are those its digits stand for.
    pub of: u64,
    pub state: crate::source::UnreadState,
    /// The reasons, as a read of the bytes gives them, one to a line.
    pub why: String,
}

/// A value worked out from one stored field. See [`Span::worth`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpanWorth {
    /// The worked-out field's name, or None where the template calls it only
    /// `worth`, which says nothing the arrow does not.
    pub name: Option<String>,
    pub value: String,
}

/// The innermost list element whose own bytes hold a span. See
/// [`Span::element`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpanElement {
    /// As the listing names it: `[1] orientation`.
    pub label: String,
    pub path: Vec<usize>,
    /// Its place in its list, counted from 0.
    pub index: u64,
    pub offset_bits: u64,
    pub size_bits: u64,
}

/// The field holding the offset that placed a span. See [`Span::placed_by`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpanPointer {
    /// What holds the offset, named the way a reader would look for it: the
    /// list element it is in where there is one, `[0] image description`.
    pub label: String,
    pub path: Vec<usize>,
    pub offset_bits: u64,
    pub size_bits: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpanPart {
    pub size_bits: u64,
    pub label: String,
    /// The uninspected remainder of the run rather than one element.
    pub rest: bool,
}

/// A gap over a stretch of bits, saying nothing yet, for the entries that are
/// not made from a node.
fn blank_span(path: &[usize], offset_bits: u64, size_bits: u64) -> Span {
    Span {
        path: path.to_vec(),
        offset_bits,
        size_bits,
        lsb_first: false,
        name: String::new(),
        trail: Vec::new(),
        type_name: String::new(),
        value: Value::Str(String::new()),
        gap: true,
        count: 0,
        unit: None,
        line: None,
        sample: Vec::new(),
        parts: Vec::new(),
        pieces: Vec::new(),
        bits: None,
        inline: false,
        problem: None,
        problems_within: (0, 0),
        copy_differs: None,
        opens: false,
        trace_kind: None,
        colour: None,
        element: None,
        placed_by: None,
        worth: None,
        locates: false,
        unread: None,
    }
}

/// Values from the front of a collapsed run, at most this many.
const SAMPLE: u64 = 4;

/// One value on a shared row, which is terser than the same value on a row of
/// its own: a named number gives its name and drops the number behind it,
/// because the row already has several values competing for the eye.
pub(super) fn brief(v: &Value) -> String {
    match v {
        Value::UInt(n) => n.to_string(),
        Value::Int(n) => n.to_string(),
        Value::Float(n) => format!("{n}"),
        Value::Str(s) => s.clone(),
        // A named value gives its name and drops the number behind it, which
        // is this reading's whole point. A value with no name has only the
        // number, and says so in the words the node says them in, so that a
        // row and the panel beside it do not word the same value two ways.
        Value::Enum { raw, name, hex } => match name {
            Some(n) => n.clone(),
            None if *hex && *raw >= 0 => format!("0x{raw:02x} (unrecognised)"),
            None => format!("{raw} (unrecognised)"),
        },
        Value::Flags { set, unnamed, .. } => {
            let mut s = set.join("|");
            if *unnamed > 0 {
                if !s.is_empty() {
                    s.push('|');
                }
                let _ = std::fmt::Write::write_fmt(&mut s, format_args!("{unnamed} more"));
            }
            s
        }
        Value::Bytes { len, preview } => {
            let s: String = preview.iter().map(|b| format!("{b:02x} ")).collect();
            let s = s.trim_end().to_string();
            if *len as usize > preview.len() { format!("{s}…") } else { s }
        }
        // The bytes are on their way; the row says where and how long.
        Value::Unread { .. } => "\u{2026}".to_string(),
        // A slot nobody filled in. The number underneath is in the file and in
        // the hex view; saying -12345 here would read as a measurement.
        Value::Unset { name, .. } => unset_reading(name.as_deref()).to_string(),
        Value::Magic { bytes, .. } => magic_reading(bytes),
        Value::Composite { .. } => String::new(),
    }
}

/// How many bytes something is, where its bytes are what there is to say
/// about it. Counted in bytes rather than rounded to KiB: this stands beside
/// the bytes themselves.
pub(super) fn byte_text(n: u64) -> String {
    if n == 1 { "1 byte".to_string() } else { format!("{} bytes", grouped(n)) }
}

/// An address as the reader sees it everywhere else: `@0x9e4`, with the bit
/// spelled out as `@0x9e4+3b` where the field starts inside a byte, and a `+`
/// after the mark for an address counted inside an unpacked stream rather than
/// in the file.
///
/// The same spelling `formatAddress` writes in the web app, and here rather
/// than there because a reading built in the core has to say an address in the
/// middle of a line: a chip and the panel beside it both show that line, and
/// two formatters would be two chances for them to disagree.
pub fn address_text(bits: u64, space: u32) -> String {
    let (byte, rem) = (bits / 8, bits % 8);
    let plus = if space == 0 { "" } else { "+" };
    let bit = if rem == 0 { String::new() } else { format!("+{rem}b") };
    format!("@{plus}0x{byte:x}{bit}")
}

/// A number with its thousands marked off, which is what makes `626,038`
/// readable at a glance and `626038` a thing to be counted.
pub(super) fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// How many of something, named by what they are: `64 values`, `3 components`.
pub(super) fn count_text(n: u64, unit: &str) -> String {
    if n == 1 { format!("1 {unit}") } else { format!("{} {}", grouped(n), plural(unit)) }
}

/// What a reader sees said in the empty space where a reading should be, for
/// a field that was read and holds nothing: ELF section 0 has a name, the name
/// is at an address, and the string at that address is the empty string.
pub(super) const EMPTY: &str = "(empty)";

/// What a field read somewhere else reads as, after the address it was read
/// at: the last step of the reading, shared by the line drawn over the pointer
/// and the clause under the Points to row, so the two cannot disagree.
///
/// `said` is what the walk over the far end came back with. Where that is
/// nothing there are two more answers to try before giving up. A list has no
/// line of its own, since its elements are a table rather than a row, so it
/// says how many it holds in the word the panel counts them by. And a value
/// that is genuinely empty says so: without this an address with nothing after
/// it reads as a reading the core could not produce, which is the one thing
/// that is not the case.
pub(super) fn far_end(there: &NodeInfo, said: String) -> String {
    if !said.is_empty() {
        return said;
    }
    if there.list {
        return count_text(there.child_count, there.unit.as_deref().unwrap_or("value"));
    }
    // Only a value the core read and found empty. A composite has no value of
    // its own, and bytes still on their way read as `…` rather than as nothing.
    match &there.value {
        Value::Str(s) if s.is_empty() => EMPTY.to_string(),
        Value::Bytes { len: 0, .. } => EMPTY.to_string(),
        _ => String::new(),
    }
}

/// More than one of them. The nouns here are the words formats use for what
/// they hold, so this covers the endings those run to and no more.
fn plural(noun: &str) -> String {
    let last = noun.chars().last().unwrap_or(' ');
    let before = noun.chars().rev().nth(1).unwrap_or(' ');
    if last == 'y' && !matches!(before, 'a' | 'e' | 'i' | 'o' | 'u') {
        return format!("{}ies", &noun[..noun.len() - 1]);
    }
    if noun.ends_with('s') || noun.ends_with('x') || noun.ends_with('z') || noun.ends_with("ch") || noun.ends_with("sh") {
        return format!("{noun}es");
    }
    format!("{noun}s")
}

/// How an unset value reads: the format's own word for it when the template
/// gives one, and "unset" when it does not. The listing, the node the web app
/// is sent and everything built from them read it from here.
pub fn unset_reading(name: Option<&str>) -> &str {
    name.unwrap_or("unset")
}

/// How a signature reads in one line.
///
/// The bytes as C would write a string, so a reader sees the name in them and
/// the bytes that are not a name at once. What was wanted instead, for a
/// signature that is not what the template asked for, is not said here: the
/// value column says what the bytes are and `NodeInfo::problem` says what is
/// wrong with them, in one place every view reads. See `eval::problem`.
///
/// One caveat, and it is not this function's: `text::c_string` puts two bases
/// in one line, so Matroska's reads `"\032E\xdf\xa3"` where `\032` is the byte
/// the gutter calls `0x1a`. See the gap of its own about that.
pub fn magic_reading(bytes: &[u8]) -> String {
    crate::text::c_string(bytes)
}

/// A run of these is worth one entry rather than one each.
const COLLAPSE_RUN: u64 = 8;
/// Records carry more meaning than scalar samples, so short lists stay open.
/// Beyond this point the list's section row and a few record names are a more
/// useful first view than scores of repeated internal fields.
const COLLAPSE_COMPLEX_RUN: u64 = 32;
/// A run of records folds only when the records are small. A model's tensor
/// table is hundreds of records a few dozen bytes each, and a row per field
/// would fill the column with nothing but its insides; a frame file's hundred
/// and sixty structures are kilobytes each, and one chip standing for the
/// whole megabyte says nothing about any of them.
const COLLAPSE_ELEMENT_BYTES: u64 = 256;

/// How many placed stretches covering one bit `locate` walks down from before
/// it settles for a gap. They nest, so this is how deep the nesting has to be
/// before an answer is missed, and each try is a descent from a stretch to the
/// bit. An HDF5 name inside a heap inside an object header is three.
const PLACEMENTS_TRIED: usize = 8;

/// Whether a node of this type is made of other nodes, so that one with none
/// of them covering a bit is a gap rather than the field at that bit. The
/// same types `Evaluator::node` calls composite.
fn holds_fields(ty: &Ty) -> bool {
    match ty {
        Ty::Struct(_)
        | Ty::Array { .. }
        | Ty::Repeat { .. }
        | Ty::PointerList { .. }
        | Ty::Chain { .. }
        | Ty::Gather { .. }
        | Ty::At { .. }
        | Ty::Decoded { .. }
        | Ty::Traced { .. }
        | Ty::Stitched { .. }
        | Ty::Raster { .. } => true,
        Ty::Json(shape, schema) => JsonSchema::holds(*shape, schema),
        Ty::Pickle(..) => true,
        _ => false,
    }
}

/// A type that holds one number or one run of bytes, and nothing inside it.
pub(super) fn plain(ty: &Ty) -> bool {
    match ty {
        Ty::Enum { inner, .. } | Ty::Flags { inner, .. } | Ty::Nullable { inner, .. } => plain(inner),
        Ty::UInt { .. }
        | Ty::Int { .. }
        | Ty::SignMagnitude { .. }
        | Ty::UIntExpr { .. }
        | Ty::F16(_)
        | Ty::BF16(_)
        | Ty::F32(_)
        | Ty::F64(_)
        | Ty::IbmF32(_)
        | Ty::Fixed { .. }
        | Ty::Leb128 { .. }
        | Ty::Zigzag
        | Ty::EbmlVint { .. }
        | Ty::Vlq
        | Ty::SqliteVarint
        | Ty::SevenZipNumber
        | Ty::F8 { .. }
        | Ty::Magic(_)
        | Ty::TextInt { .. }
        | Ty::Bytes(_)
        // An instruction is one thing, however many bytes it took to write.
        | Ty::Insn { .. } => true,
        // A number or a piece of text inside JSON is a value like any other;
        // an object or an array holds them, and so does a string read as
        // something.
        Ty::Json(shape, schema) => !JsonSchema::holds(*shape, schema),
        _ => false,
    }
}

impl Evaluator {
    /// The deepest field containing `bit`, as a path from the root. Its
    /// ancestors are the prefixes of that path, so one call gives the whole
    /// chain the hex cursor is standing in.
    ///
    /// Walking a repeat has to resolve its elements, so on a large templated
    /// file this costs what displaying it costs; the memo makes the second call
    /// cheap until the next edit.
    /// What to call this node: its field name, and what the structure says
    /// names it. `[9]` alone does not say which section it is; `[9] code`
    /// does, and keeping the index says which of the two custom ones this is.
    ///
    /// This is worked out here rather than when the node is resolved, because
    /// it means reading a sibling and resolving has to stay cheap.
    pub(super) fn label<S: Source>(&mut self, doc: &Document<S>, path: &[usize], r: &Resolved) -> R<String> {
        // A field whose displayed name the format writes somewhere: a FITS
        // column is `col3` in every path and `col3 flux` on the row. The
        // declared name comes first, because that is the one an expression or
        // an edit has to be written with. See `Field::name_from`, and
        // `Field::elem_name_from` for the elements of a list, which read
        // `[1] y`. Asked before the borrowed name below, since this one the
        // template asked for by name.
        if let Some(from) = self.name_from(path) {
            let here = Some((r.offset, r.limit));
            if let Ok(text) = self.text_at(doc, path, &from, here) {
                let text = text.trim();
                if !text.is_empty() {
                    return Ok(format!("{} {text}", r.name.text()));
                }
            }
        }
        // A pointer-list child borrows the name of the record its offset came
        // from: tensor data called `[7] x_embedder.bias` says which weights
        // these are, where `[7]` says nothing. A record with no name of its
        // own contributes nothing, and the child keeps its index.
        if let Some(name) = self.pointed_from_name(doc, path) {
            return Ok(name);
        }
        let Ty::Struct(s) = r.ty.base() else { return Ok(r.name.text()) };
        let Some(by) = s.named_by.clone() else { return Ok(r.name.text()) };
        // A field that cannot be read yet leaves the node with the name it had.
        let Some(value) = self.naming_value_along(doc, path, &by) else { return Ok(r.name.text()) };
        let text = brief(&value);
        let text = text.trim_end();
        Ok(if text.is_empty() { r.name.text() } else { format!("{} {text}", r.name.text()) })
    }

    /// What field `field` of the structure at `path` says, read as a name: the
    /// value at the end of whatever the format wrapped it in. None when it
    /// cannot be read yet.
    ///
    /// A name a format wraps in something of its own is still the name. Two
    /// wrappers to step through, and a name may be behind both:
    ///
    ///   - a structure whose `contents` field is the whole of it, which is how
    ///     GGUF writes every string as a length and then its bytes;
    ///   - a placement, which is how a format that keeps its names in one
    ///     table writes them. An ELF section header holds an offset into the
    ///     section name table and no name at all, so the name is read with
    ///     `at`, and `at` is a node with the string inside it. Without this
    ///     step `named_by` reached the wrapper, found a composite, and labelled
    ///     the record with the number of things in it.
    pub(super) fn naming_value<S: Source>(&mut self, doc: &Document<S>, path: &[usize], field: usize) -> Option<Value> {
        let mut child = path.to_vec();
        child.push(field);
        self.name_read(doc, child)
    }

    /// The same, for a name that is a path rather than a field: `body.name`
    /// goes into `body`, through whatever it turned out to be, and reads
    /// `name` there. None when some step of the path is not there. See
    /// [`StructDef::named_by`].
    pub(super) fn naming_value_along<S: Source>(&mut self, doc: &Document<S>, path: &[usize], by: &str) -> Option<Value> {
        // The first path that reaches something and reads as something: a
        // ZIP record is named by the file name inside its body, and the
        // records that hold no file by what their signature says they are.
        for alternative in by.split('|') {
            let steps: Vec<String> = alternative.split('.').map(|s| s.trim().to_string()).collect();
            let mut child = path.to_vec();
            if !self.descend(doc, &mut child, &steps).ok()? {
                continue;
            }
            if let Some(v) = self.name_read(doc, child) {
                if !brief(&v).trim().is_empty() {
                    return Some(v);
                }
            }
        }
        None
    }

    /// What the node at `child` reads as when it is read for a name: its own
    /// value where it has one, and where it is a structure, whatever the
    /// structure says names it, and failing that its contents. A wrapper
    /// named by a field of no bytes and holding its name in its contents,
    /// which is what a bencode byte string is, reads as the contents.
    fn name_read<S: Source>(&mut self, doc: &Document<S>, mut child: Vec<usize>) -> Option<Value> {
        let mut info = self.node(doc, &child).ok()?;
        while info.composite {
            let inner = self.memo[&child].ty.base().clone();
            match inner {
                Ty::Struct(s) => {
                    // A structure that says what names it is named by that,
                    // when it reads and says something. The recursion is
                    // bounded the way the file is: a path only goes down.
                    if let Some(by) = s.named_by.clone() {
                        if let Some(v) = self.naming_value_along(doc, &child, &by) {
                            if !brief(&v).trim().is_empty() {
                                return Some(v);
                            }
                        }
                    }
                    let Some(c) = s.contents.clone() else { break };
                    let Some(j) = s.fields.iter().position(|f| *f.name == *c) else { break };
                    child.push(j);
                }
                // One child and nothing of its own: the placement is where the
                // value is, not what it is.
                Ty::At { .. } | Ty::Origin { .. } => child.push(0),
                _ => break,
            }
            let Ok(next) = self.node(doc, &child) else { break };
            info = next;
        }
        // A number written as hex or octal digits names a record by those
        // digits, as the file writes them: an RTF `\'e9` is the byte `e9`,
        // and 233 is a number nobody reading the file would look for.
        if let Some(r) = self.memo.get(&child).cloned() {
            if matches!(r.ty.base(), Ty::TextInt { radix, .. } if *radix != 10) {
                if let Ok(bytes) = self.read(doc, &r, r.offset, info.size_bits) {
                    let text = String::from_utf8_lossy(&bytes).trim().to_string();
                    if !text.is_empty() {
                        return Some(Value::Str(text));
                    }
                }
            }
        }
        Some(info.value)
    }

    /// Where the field at `path` gets its displayed name from, when its
    /// structure says the file holds one. A property of the parent's
    /// declaration, the same as `contents` and `machinery` are.
    ///
    /// An element of a list is asked one level further out: the list is a
    /// field of a structure, and that field says what its elements are called.
    /// See [`crate::template::Field::elem_name_from`]. Either way the
    /// expression is worked out from `path` itself, so for an element `Idx`
    /// is its own index.
    pub(super) fn name_from(&self, path: &[usize]) -> Option<Expr> {
        let (&idx, parent) = path.split_last()?;
        match self.memo.get(parent)?.ty.base() {
            Ty::Struct(s) => s.fields.get(idx)?.name_from.clone(),
            Ty::Array { .. } | Ty::Repeat { .. } | Ty::PointerList { .. } | Ty::Chain { .. } | Ty::Gather { .. } | Ty::Raster { .. } => {
                let (&list, grand) = parent.split_last()?;
                let Ty::Struct(s) = self.memo.get(grand)?.ty.base() else { return None };
                s.fields.get(list)?.elem_name_from.clone()
            }
            _ => None,
        }
    }

    /// Whether the field at `path` is a second reading of bytes something else
    /// describes, and so belongs in no total. A property of the parent's
    /// declaration, the same as `name_from` is. See [`crate::template::Field::aside`].
    pub(super) fn aside(&self, path: &[usize]) -> bool {
        // A node a parse made says it on itself: nothing declared it, so there
        // is no field for the rule below to read. See [`Resolved::aside`].
        if self.memo.get(path).is_some_and(|r| r.aside) {
            return true;
        }
        let Some((&idx, parent)) = path.split_last() else { return false };
        let Some(r) = self.memo.get(parent) else { return false };
        let Ty::Struct(s) = r.ty.base() else { return false };
        // Every field of a union but the first is a second reading of bytes
        // the first already describes, so only the first is counted. Without
        // this a union of four readings of sixteen bytes would be sixty-four
        // bytes as far as any total is concerned. See `StructDef::overlap`.
        if s.overlap && idx > 0 {
            return true;
        }
        s.fields.get(idx).is_some_and(|f| f.aside)
    }

    /// The name of the record whose offset placed this pointer-list child, when
    /// that record says more than the child's own index does.
    fn pointed_from_name<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> Option<String> {
        let (&idx, parent) = path.split_last()?;
        let Ty::PointerList { offsets, .. } = &self.memo.get(parent)?.ty else { return None };
        let offsets = offsets.clone();
        let mut p = self.find_field(parent, &offsets)?;
        p.push(idx);
        let name = self.node(doc, &p).ok()?.name;
        (name != format!("[{idx}]")).then_some(name)
    }

    /// The deepest field covering `bit`.
    ///
    /// A bit the root's own extent covers is found by walking down from it. A
    /// bit outside it may still be covered by a field that reads its contents
    /// somewhere else, which is how every object in an HDF5 file is placed, so
    /// the index of those stretches is asked next and the walk carries on from
    /// whichever placed the bit. A bit nothing covers is the root, which is
    /// what a gap has always been.
    ///
    /// The index is asked about a bit inside the root as well, when the walk
    /// down from the root ends in a structure none of whose fields cover it.
    /// Being inside what the root covers is no promise that walking down finds
    /// everything there: an AppleDouble attribute's value is placed by a field
    /// three levels inside the entry before it, a COFF section's relocations
    /// by a field of the section, and neither the entry nor the section covers
    /// the bytes it points at. The descent stops at whatever does cover them,
    /// and that reads as a gap unless the index has a narrower answer. Asking
    /// adds no walk: a gap already asks the same index where the placed
    /// stretches around it begin and end.
    ///
    /// Several placed stretches can cover one bit, and the narrowest is not
    /// always the one with a field there. An Impulse Tracker module puts its
    /// instruments, its samples and its patterns each in a list reaching over
    /// the whole file, and a module with no instruments has an empty one
    /// first. So each is tried in turn, narrowest first, until one has a field
    /// at the bit, and when none has, the answer is where the first one led.
    pub fn locate<S: Source>(&mut self, doc: &Document<S>, bit: u64) -> R<Vec<usize>> {
        self.locate_under(doc, &[], bit)
    }

    /// The same for the fields under `root`, and a bit of the space those are
    /// counted in: what a stream opened as a tab asks, with its contents read
    /// where the stream was declared. See [`Tab`](super::Tab).
    ///
    /// A tab asks the index of placed stretches about its own space, which is
    /// where a decoded stream's offsets put what they point at.
    pub(super) fn locate_under<S: Source>(&mut self, doc: &Document<S>, root: &[usize], bit: u64) -> R<Vec<usize>> {
        self.locate_down(doc, root, bit, false)
    }

    /// The same, except that where the fields at the bit are placed by bytes in
    /// a hole, the answer is the structure or list they are in rather than a
    /// failure. [`Evaluator::spans_under`] asks for the failure, whose reason
    /// it gives for those bytes.
    pub(super) fn locate_placed<S: Source>(&mut self, doc: &Document<S>, root: &[usize], bit: u64) -> R<Vec<usize>> {
        match self.locate_under(doc, root, bit) {
            Err(e) if Self::ends_at_a_hole(&e) => {
                let mut holder = root.to_vec();
                match self.walk_down_into(doc, &mut holder, bit, false) {
                    Err(e) if e.interrupted() => Err(e),
                    _ => Ok(holder),
                }
            }
            got => got,
        }
    }

    /// The same as [`Evaluator::locate_under`], stopping at a run of numbers
    /// or instructions, or a packed stream, rather than going on to the one
    /// element or block holding the bit. Finding the run that holds the bit needs no walk. Finding the
    /// instruction that covers it means stepping over every instruction before
    /// it in the run, and in x86 code that means decoding each one. See
    /// [`Evaluator::read_as_under`].
    pub(super) fn locate_run_under<S: Source>(&mut self, doc: &Document<S>, root: &[usize], bit: u64) -> R<Vec<usize>> {
        self.locate_down(doc, root, bit, true)
    }

    fn locate_down<S: Source>(&mut self, doc: &Document<S>, root: &[usize], bit: u64, runs: bool) -> R<Vec<usize>> {
        self.resolve(doc, root)?;
        let size = self.size_of(doc, root)?;
        let top = self.memo[root].clone();
        if bit >= self.len_in(doc, top.space) {
            return fail("past the end of the file");
        }
        let inside = top.offset <= bit && bit < top.offset + size;
        let (found, settled) = if inside { self.walk_down_to(doc, root.to_vec(), bit, runs)? } else { (root.to_vec(), false) };
        // A structure of the file other than its root has no stretches of its
        // own to ask about: what it places may be anywhere in the file.
        let Some(space) = self.placed_space(doc, root)? else { return Ok(found) };
        // A field the template calls a second reading is not where its bytes
        // belong, so a field placed over the same bit that reads them as what
        // they are is the better answer, even where the walk ended on a field.
        // A ZIP holding a BP5 directory reads each entry as bytes and places
        // the dataset's files over them.
        let second = if inside { self.outermost_aside(root, &found) } else { None };
        if settled && second.is_none() {
            return Ok(found);
        }
        // Only a stretch narrower than the structure the walk stopped in says
        // more about the bit than that structure does, and a wider one would
        // lead back down to it. Narrower, for a second reading, than the
        // structure holding it.
        let widest = if let Some(holder) = &second {
            self.size_of(doc, holder)?
        } else if inside {
            let at = self.memo[&found].offset;
            let size = self.size_of(doc, &found)?;
            if at <= bit && bit < at + size { size } else { u64::MAX }
        } else {
            u64::MAX
        };
        let mut answer = if inside { Some(found) } else { None };
        let mut padding = None;
        for (width, placed) in self.placements_at(doc, space, bit)?.into_iter().take(PLACEMENTS_TRIED) {
            if width >= widest {
                break;
            }
            let (deeper, settled) = self.walk_down_to(doc, placed, bit, runs)?;
            if settled {
                return Ok(deeper);
            }
            // Padding inside a structure placed over a second reading, such as
            // the 4 bytes after an HDF5 message's datatype in a ZIP entry, is
            // that structure's and not the second reading's. A list that ends
            // before the bit is no answer: one placed over the whole file can
            // be empty.
            if second.is_some() && padding.is_none() && matches!(self.memo[&deeper].ty.base(), Ty::Struct(_)) {
                padding = Some(deeper);
                continue;
            }
            answer.get_or_insert(deeper);
        }
        Ok(padding.or(answer).unwrap_or_else(|| root.to_vec()))
    }

    /// The structure holding the outermost field on `path` that is a second
    /// reading of its bytes, where there is one. Only fields under `root`
    /// count. A tab over a stream asks about bits of the stream, and a field
    /// above the stream, such as a ZIP entry's `data`, is in another space.
    fn outermost_aside(&self, root: &[usize], path: &[usize]) -> Option<Vec<usize>> {
        (root.len() + 1..=path.len()).find(|&k| self.aside(&path[..k])).map(|k| path[..k - 1].to_vec())
    }

    /// Walk down from `path` to the deepest field covering `bit`, and say
    /// whether the walk ended on a field, rather than in a structure or a
    /// list none of whose children cover the bit.
    ///
    /// With `runs`, a run of numbers or instructions, or a packed stream, is
    /// where the walk ends.
    fn walk_down_to<S: Source>(&mut self, doc: &Document<S>, mut path: Vec<usize>, bit: u64, runs: bool) -> R<(Vec<usize>, bool)> {
        let settled = self.walk_down_into(doc, &mut path, bit, runs)?;
        Ok((path, settled))
    }

    /// The same, walking `path` itself down, so that it says how far the walk
    /// came when the walk fails.
    fn walk_down_into<S: Source>(&mut self, doc: &Document<S>, path: &mut Vec<usize>, bit: u64, runs: bool) -> R<bool> {
        loop {
            // The cursor stops at a decoded stream's *contents*: those are at
            // offsets of the decoded bytes, and no bit of the file is any one
            // of them. What the decoder read to produce them is bits of the
            // file, though, and is what the cursor lands on: a bit of the run
            // is a bit of some block's header, or of its tables, or of one
            // literal. For a codec whose trace has no blocks the run is still
            // the answer, whole.
            self.resolve(doc, path)?;
            if runs && self.not_text(path).is_some() {
                return Ok(true);
            }
            if matches!(self.memo[path].ty, Ty::Decoded { .. }) {
                let blocks = self.child_count(doc, path)? >= 2;
                if blocks {
                    let mut into = path.to_vec();
                    into.push(1);
                    self.resolve(doc, &into)?;
                    let (at, size) = (self.memo[&into].offset, self.size_of(doc, &into)?);
                    // Bits of the run a wrapper put there -- zlib's two header
                    // bytes, its Adler-32 -- are not in any block, and the
                    // answer for those is still the run.
                    if (at..at + size).contains(&bit) {
                        *path = into;
                        continue;
                    }
                }
                return Ok(true);
            }
            // Counting a run that fills its room with elements of different
            // sizes means walking the whole run, and in an x86 code section
            // that means decoding every instruction. Finding the element that
            // covers a byte means walking only as far as that byte. So the
            // count is asked only where it is cheap, and otherwise the element
            // is found by walking to it from the nearest kept offset. In a run
            // of Thumb, RISC-V or ARM instructions, both walks step along the
            // bytes without decoding: see `insnrun.rs`.
            let Some(n) = self.count_unless_walk(doc, path)? else {
                match self.child_covering(doc, path, u64::MAX, bit) {
                    Ok(Some(i)) => {
                        path.push(i);
                        continue;
                    }
                    Ok(None) => return Ok(false),
                    Err(e) if e.interrupted() => return Err(e),
                    // The run ended on something that would not parse, which
                    // is what the bytes after the last whole element of a run
                    // look like. Counting the run would have stopped there
                    // too, and the answer for a bit past the end of it is the
                    // run itself, which reads as a gap.
                    Err(_) => return Ok(false),
                }
            };
            if n == 0 {
                // A field with nothing inside it is the answer. A structure or
                // a list with nothing inside it is bytes nothing describes.
                let holds = holds_fields(&self.memo[path].ty);
                return Ok(!holds);
            }
            match self.child_at(doc, path, n, bit)? {
                Some(i) => path.push(i),
                // Inside the parent but in none of its children: padding, or a
                // struct whose fields do not fill it.
                None => return Ok(false),
            }
        }
    }

    /// The outermost enclosing structure that reads as one row, or the field
    /// itself when nothing on the way to it is marked that way. `locate` has
    /// already resolved every step, so this only reads what it left behind.
    ///
    /// Only a structure whose own bytes hold `bit` can stand for it. A TIFF
    /// entry's value is one row, an offset and the values it points at, and
    /// the values are somewhere else in the file: a bit of them lifted to the
    /// row would be drawn at the entry, and the bytes where the values really
    /// are would be left looking like nothing covers them.
    pub(super) fn inline_ancestor<S: Source>(&mut self, doc: &Document<S>, root: &[usize], path: &[usize], bit: u64) -> R<Vec<usize>> {
        for n in root.len()..path.len() {
            let prefix = &path[..n];
            let inline = matches!(self.memo.get(prefix).map(|r| r.ty.base()), Some(Ty::Struct(s)) if s.inline);
            if !inline {
                continue;
            }
            let at = self.memo[prefix].offset;
            if at <= bit && bit < at + self.size_of(doc, prefix)? {
                return Ok(prefix.to_vec());
            }
        }
        Ok(path.to_vec())
    }

    /// Every field across a stretch of the file, in order, for the annotation
    /// column. One call covers what is on screen rather than one field, so the
    /// column can be drawn without a round trip per byte.
    ///
    /// Two things are not one field each. A stretch no field covers, which is
    /// the slack at the end of a structure, comes back as a gap. A long run of
    /// values, such as W4V's 512 codes, or records, such as a model's tensor
    /// table, comes back as the run itself: several hundred internal rows would
    /// fill the column with less than one entry saying what the section is.
    pub fn spans<S: Source>(&mut self, doc: &Document<S>, from: u64, to: u64, max: usize) -> R<Vec<Span>> {
        self.spans_under(doc, &[], from, to, max)
    }

    /// The same for the fields under `root`, across a stretch of the space
    /// those are counted in. See [`Evaluator::locate_under`].
    pub(super) fn spans_under<S: Source>(&mut self, doc: &Document<S>, root: &[usize], from: u64, to: u64, max: usize) -> R<Vec<Span>> {
        self.resolve(doc, root)?;
        let root_size = self.size_of(doc, root)?;
        let (root_offset, space) = (self.memo[root].offset, self.memo[root].space);
        // As far as the file goes rather than as far as the root's own fields
        // go: what a placed field covers is past the second and inside the
        // first, and it is most of an HDF5 file.
        let _ = root_size;
        let end = to.min(self.len_in(doc, space));
        let mut at = from.max(root_offset);
        let mut out: Vec<Span> = Vec::new();
        while at < end && out.len() < max {
            let path = match self.locate_under(doc, root, at) {
                Ok(path) => path,
                // A field that cannot be placed, because it is placed by bytes
                // that will not read, takes the fields after it in the same
                // structure with it. What is outside that structure is placed.
                Err(e) => {
                    let Some(gap) = self.unplaced_gap(doc, root, at, &e)? else { return Err(e) };
                    at = gap.offset_bits + gap.size_bits;
                    out.push(gap);
                    continue;
                }
            };
            // A structure marked to read on one row stands for its fields here.
            let path = self.inline_ancestor(doc, root, &path, at)?;
            // Everything a decoder's trace laid down stands for the block it
            // belongs to. The cursor goes all the way to one literal, because
            // a reader who clicks a byte of a deflate stream is asking which
            // symbol it is; the column does not, because a screenful of them
            // is three hundred entries reading `9 bits` and none of them says
            // what the stream is doing.
            let path = self.traced_block(&path);
            let path = self.folded_member(doc, root, path)?;
            let inline = matches!(self.memo[&path].ty.base(), Ty::Struct(s) if s.inline);
            // A field in bytes the source could not give (a block missing from
            // a dump, a part that would not unpack) does not read, and that
            // is no reason to fail every other field in the stretch asked
            // for: the column says so once, over the bytes that are missing.
            let span = match self.span_here(doc, root, &path, inline, at) {
                Ok(span) => span,
                Err(e) if e.interrupted() => return Err(e),
                Err(e) => match self.unread_span(doc, root, &path, at)? {
                    Some(span) => span,
                    None => match self.hole_span(doc, &path, at, &e)? {
                        // One entry for one stretch, however many fields fail in it.
                        Some(hole) => match out.last_mut() {
                            // Within a byte of the last: a field of a few bits
                            // between two that fail may read on its own.
                            Some(prev) if prev.gap && prev.value == hole.value && hole.offset_bits <= prev.offset_bits + prev.size_bits + 8 && hole.offset_bits >= prev.offset_bits => {
                                prev.size_bits = (hole.offset_bits + hole.size_bits).max(prev.offset_bits + prev.size_bits) - prev.offset_bits;
                                at = (hole.offset_bits + hole.size_bits).max(at + 8);
                                continue;
                            }
                            _ => hole,
                        },
                        None => self.unplaced_gap(doc, root, at, &e)?.ok_or(e)?,
                    },
                },
            };
            let in_one_byte = |offset: u64, size: u64| size > 0 && offset / 8 == (offset + size - 1) / 8;
            let next = if span.lsb_first && !span.gap && in_one_byte(span.offset_bits, span.size_bits) {
                // The bits this span covers are not one stretch in the
                // column's count, so the next bit to ask about is the first
                // after `at` that the span does not hold.
                let holds = |b: u64| (span.offset_bits..span.offset_bits + span.size_bits).contains(&crate::decode::mirror_in_byte(b));
                let mut n = at + 1;
                while n < end && holds(n) {
                    n += 1;
                }
                n
            } else {
                span.offset_bits + span.size_bits
            };
            at = if next > at { next } else { at + 8 };
            if span.size_bits > 0 {
                out.push(span);
            }
        }
        Ok(out)
    }

    /// The entry for the field at `path`, which covers bit `at`. See
    /// `spans_under`.
    fn span_here<S: Source>(&mut self, doc: &Document<S>, root: &[usize], path: &[usize], inline: bool, at: u64) -> R<Span> {
        let path = path.to_vec();
        let info = self.node(doc, &path)?;
        let in_one_byte = |offset: u64, size: u64| size > 0 && offset / 8 == (offset + size - 1) / 8;
        let mine = if info.lsb_first && in_one_byte(info.offset_bits, info.size_bits) { crate::decode::mirror_in_byte(at) } else { at };
        Ok(if mine < info.offset_bits || mine >= info.offset_bits + info.size_bits {
            self.gap_before_the_next_placement(doc, root, &path, &info, at)?
        } else if inline {
            // A structure that reads on one row is still one of many when
            // it is an element of a long run: a quantised tensor is
            // thousands of packed blocks, and the run of them says more
            // than a row per block, and gives the value table its cells.
            match self.run_of(doc, &path, at)? {
                Some(run) => run,
                None => self.one_row(doc, &path, &info)?,
            }
        } else if info.fields_at.is_some() {
            // A JSON string read as a structure is one entry over its key and
            // its digits, as one read as a plain value is. Its fields are at
            // bits of the decoded bytes and not of this space. Before
            // `composite`, for the same reason as the run below.
            self.folded_span(doc, &path, &info)?
        } else if matches!(self.memo[&path].ty, Ty::Decoded { .. }) {
            // The whole run, as one entry that says what it is and how
            // many fields are inside. Before `composite`: its one child is
            // at offset 0 of the decoded bytes, and treating that as a bit
            // of the file would put the stream's contents at the front of
            // it.
            let run = self.decoded_run(doc, &path, &info, at)?;
            // A stored ZIP entry that the template also reads in place, such
            // as the HDF5 file in `hdf5zip`: the run is only the bytes
            // between the fields placed over it, as for a catch-all below.
            match self.aside(&path) && !self.has_blocks(&path) {
                true => self.between_placements(doc, root, &info, run, at)?,
                false => run,
            }
        } else if matches!(self.memo[&path].ty, Ty::Traced { part: TracedPart::Block(_) }) {
            self.traced_block_span(doc, &path, &info)?
        } else if info.composite {
            self.gap_inside(doc, root, &path, &info, at)?
        } else if self.aside(&path) {
            let whole = self.span_of(doc, &path, &info)?;
            self.between_placements(doc, root, &info, whole, at)?
        } else {
            self.field_or_its_run(doc, &path, &info, at)?
        })
    }

    /// The JSON string `path` is in or on, when that string and its reading
    /// fold into one row, so that its key and its digits are one entry in the
    /// column; `path` itself otherwise. See `json_fold`.
    fn folded_member<S: Source>(&mut self, doc: &Document<S>, root: &[usize], path: Vec<usize>) -> R<Vec<usize>> {
        for k in root.len() + 1..=path.len() {
            if matches!(self.memo.get(&path[..k]).map(|r| &r.ty), Some(Ty::Json(crate::json::Shape::Text, Some(_)))) {
                if self.json_fold(doc, &path[..k])?.is_some() {
                    return Ok(path[..k].to_vec());
                }
                break;
            }
        }
        Ok(path)
    }

    /// The bits of a stretch that are in a hole of the space, or `None` when
    /// none is.
    pub(super) fn unread_in<S: Source>(&self, doc: &Document<S>, space: u32, from: u64, size: u64) -> Option<SpanUnread> {
        let end = from + size;
        let mut found: Option<SpanUnread> = None;
        let mut at = from;
        while at < end {
            let next = match space {
                0 => doc.unreadable_bits(at, end - at),
                _ => self.spaces.hole_in(space, at / 8, end.div_ceil(8) - at / 8).map(|h| (h.at * 8..(h.at + h.len) * 8, h.why)),
            };
            let Some((hole, why)) = next else { break };
            let bits = hole.end.min(end).saturating_sub(hole.start.max(at));
            let state = crate::source::UnreadState::of(&why);
            match &mut found {
                None => found = Some(SpanUnread { bits, of: size, state, why }),
                Some(f) => {
                    f.bits += bits;
                    if f.state != state {
                        f.state = crate::source::UnreadState::Mixed;
                    }
                    if f.why.lines().count() < 3 && !f.why.lines().any(|l| l == why) {
                        f.why = format!("{}\n{why}", f.why);
                    }
                }
            }
            at = hole.end.max(at + 1);
        }
        found
    }

    /// The entry for the field at `path`, which would not read, when some of
    /// its bytes are in a hole. The whole field is one entry, as it is when it
    /// reads. Where all of it is in the hole, it is the outermost field of a
    /// structure that is all in the hole: the trailer missing from a dump is
    /// one entry, not one for each field of it. An element of a list is passed
    /// over for this, since `[1]` beside fields of other lists would not say
    /// which list it is in. One of a long run of values is the run. Nothing for a field that did not read for another reason.
    #[cold]
    #[inline(never)]
    fn unread_span<S: Source>(&mut self, doc: &Document<S>, root: &[usize], path: &[usize], at: u64) -> R<Option<Span>> {
        // Where a field is and how much of it is in a hole, for one that has
        // its place in `space` and holds `at`.
        let space = self.space_at(path);
        let look = |ev: &mut Self, p: &[usize]| -> R<Option<(u64, u64, SpanUnread)>> {
            let Some(r) = ev.memo.get(p).filter(|r| r.space == space) else { return Ok(None) };
            let offset = r.offset;
            let size = match ev.size_of(doc, p) {
                Ok(size) if offset <= at && at < offset + size => size,
                Ok(_) => return Ok(None),
                Err(e) if e.interrupted() => return Err(e),
                Err(_) => return Ok(None),
            };
            Ok(ev.unread_in(doc, space, offset, size).map(|u| (offset, size, u)))
        };
        let Some(mut found) = look(self, path)? else { return Ok(None) };
        let mut path = path.to_vec();
        if found.2.bits == found.1 {
            for k in (root.len() + 1..path.len()).rev() {
                match look(self, &path[..k])? {
                    Some(up) if up.2.bits == up.1 => {
                        if self.struct_of(&self.memo[&path[..k - 1]].ty.clone()).is_some() {
                            found = up;
                            path.truncate(k);
                        }
                    }
                    _ => break,
                }
            }
        }
        let mut count = 0;
        match self.collapsible(doc, &path, at) {
            Ok(Some((run, n))) if run.len() > root.len() => {
                if let Some(whole) = look(self, &run)? {
                    (found, path, count) = (whole, run, n);
                }
            }
            Err(e) if e.interrupted() => return Err(e),
            _ => {}
        }
        let (offset_bits, size_bits, unread) = found;
        let r = self.memo[&path].clone();
        let unit = if count > 0 { self.unit_of(&path, &r.ty).map(str::to_string) } else { None };
        let mut span = blank_span(&path, offset_bits, size_bits);
        span.name = self.label(doc, &path, &r)?;
        span.trail = self.trail_of(doc, &path)?;
        span.type_name = r.ty.display_name();
        span.value = Value::Bytes { len: 0, preview: Vec::new() };
        span.gap = false;
        span.count = count;
        span.unit = unit;
        span.element = self.element_of(doc, &path, offset_bits)?;
        span.unread = Some(unread);
        Ok(Some(span))
    }

    /// The rest of the structure or list holding bit `at`, as a gap that says
    /// why, when a field or element of it at or before `at` cannot be placed.
    /// Nothing when that structure is the root: then nothing is known of what comes after.
    #[cold]
    #[inline(never)]
    fn unplaced_gap<S: Source>(&mut self, doc: &Document<S>, root: &[usize], at: u64, failed: &EvalError) -> R<Option<Span>> {
        let EvalError::Failed(why) = failed else { return Ok(None) };
        let mut holder = root.to_vec();
        if let Err(e) = self.walk_down_into(doc, &mut holder, at, false) {
            if e.interrupted() {
                return Err(e);
            }
        }
        while holder.len() > root.len() {
            if let Some((from, end)) = self.unplaced_from(doc, &holder, at)?.filter(|&(from, end)| from <= at && at < end) {
                let r = self.memo[&holder].clone();
                let mut span = blank_span(&holder, from, end - from);
                span.name = self.label(doc, &holder, &r)?;
                span.trail = self.trail_of(doc, &holder)?;
                span.value = Value::Str(why.clone());
                return Ok(Some(span));
            }
            holder.pop();
        }
        Ok(None)
    }

    /// The bits of the structure or list at `path` from the end of the last
    /// field or element that can be placed, and measured, to its own end, when
    /// one at or before bit `at` cannot be. Nothing for anything else.
    fn unplaced_from<S: Source>(&mut self, doc: &Document<S>, path: &[usize], at: u64) -> R<Option<(u64, u64)>> {
        let ty = self.memo[path].ty.clone();
        let fields = match (self.struct_of(&ty), &ty) {
            (Some(def), _) => def.fields.len(),
            (None, Ty::Array { .. } | Ty::Repeat { .. }) => usize::MAX,
            _ => return Ok(None),
        };
        let mut from = self.memo[path].offset;
        let end = match self.size_of(doc, path) {
            Ok(size) => from + size,
            Err(e) if e.interrupted() => return Err(e),
            Err(_) => return Ok(None),
        };
        for i in 0..fields {
            // A list is followed as far as `at`, however many it has.
            if fields == usize::MAX && from > at {
                break;
            }
            let field = [path, &[i]].concat();
            match self.resolve(doc, &field).and_then(|()| self.size_of(doc, &field)) {
                // Only a field that follows the one before it: one read
                // somewhere else says nothing about where these bytes end.
                Ok(size) if self.memo[&field].offset == from && (size > 0 || fields != usize::MAX) => from += size,
                // With elements of no bits, a list could be followed forever.
                Ok(_) if fields == usize::MAX => return Ok(None),
                Ok(_) => {}
                Err(e) if e.interrupted() => return Err(e),
                Err(_) => return Ok(Some((from, end))),
            }
        }
        Ok(None)
    }

    /// What `path` sits inside, outermost first, for [`Span::trail`].
    fn trail_of<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Vec<String>> {
        let mut trail = Vec::new();
        for k in 1..path.len() {
            self.resolve(doc, &path[..k])?;
            // A field a structure calls its contents adds a step to the trail
            // and nothing to what it says.
            if self.is_contents(&path[..k]) {
                continue;
            }
            // Nor does a field that reads its contents somewhere else: the one
            // thing it points at keeps its name, so the step is that name
            // twice over. See the `Ty::At` arm of `place_child`.
            if matches!(self.memo[&path[..k]].ty, Ty::At { .. }) {
                continue;
            }
            let r = self.memo[&path[..k]].clone();
            trail.push(self.label(doc, &path[..k], &r)?);
        }
        Ok(trail)
    }

    /// The field at `path` that would not read, `failed` saying why, as a gap
    /// carrying the reason: over the whole stretch of bytes the source could
    /// not give around bit `at` where the source knows it, and over the
    /// field's own bits otherwise. Nothing for a field that cannot even be
    /// placed. See `spans_under`.
    #[cold]
    #[inline(never)]
    fn hole_span<S: Source>(&mut self, doc: &Document<S>, path: &[usize], at: u64, failed: &EvalError) -> R<Option<Span>> {
        let space = self.space_at(path);
        let known = if space == 0 {
            doc.unreadable_bits(at, 8)
        } else {
            self.hole_at(space, at / 8).map(|hole| (hole.at * 8..(hole.at + hole.len) * 8, hole.why))
        };
        let (bits, why) = match known {
            Some(found) => found,
            None => {
                let EvalError::Failed(why) = failed else { return Ok(None) };
                let Some(offset) = self.memo.get(path).map(|r| r.offset) else { return Ok(None) };
                let size = match self.size_of(doc, path) {
                    Ok(size) if offset <= at && at < offset + size => size,
                    Ok(_) | Err(EvalError::Failed(_)) => return Ok(None),
                    Err(e) => return Err(e),
                };
                (offset..offset + size, why.clone())
            }
        };
        let mut span = blank_span(path, bits.start, bits.end - bits.start);
        span.value = Value::Str(why);
        Ok(Some(span))
    }

    /// A field that is a second reading of its bytes, at a bit nothing placed
    /// over it covers: only the stretch between the placed things either side
    /// of the bit. A TIFF's `body` is everything after the header, and its
    /// directories and values are placed over it. Drawn whole from the first
    /// bit of it the column reached, it would run over every directory after
    /// that bit and hide them.
    fn between_placements<S: Source>(
        &mut self,
        doc: &Document<S>,
        root: &[usize],
        info: &NodeInfo,
        mut span: Span,
        at: u64,
    ) -> R<Span> {
        let mut begins = info.offset_bits;
        let mut ends = info.offset_bits + info.size_bits;
        if let Some(end) = self.placement_end_before(doc, root, at)? {
            begins = begins.max(end);
        }
        if let Some(next) = self.placement_after(doc, root, at)? {
            ends = ends.min(next);
        }
        let ends = ends.max(at + 8);
        span.offset_bits = begins.min(at);
        span.size_bits = ends - span.offset_bits;
        Ok(span)
    }

    /// A bit no field covers at all, which in a format whose objects are all
    /// placed by address is the space between two of them. It runs to wherever
    /// the next placed stretch begins.
    fn gap_before_the_next_placement<S: Source>(
        &mut self,
        doc: &Document<S>,
        root: &[usize],
        path: &[usize],
        info: &NodeInfo,
        at: u64,
    ) -> R<Span> {
        let mut span = self.span_of(doc, path, info)?;
        // The gap is the whole stretch between what ends before `at` and what
        // begins after it, not the part of it from `at` on: `at` is wherever
        // the view happens to start, and a gap that began at the top of the
        // screen would shrink as the view scrolled down through it.
        let root_end = self.memo[root].offset + self.size_of(doc, root)?;
        let mut begins = if root_end <= at { root_end } else { 0 };
        if let Some(end) = self.placement_end_before(doc, root, at)? {
            begins = begins.max(end);
        }
        let len = self.len_in(doc, self.memo[root].space);
        let mut ends = self.placement_after(doc, root, at)?.unwrap_or(len);
        let (before, after) = self.scattered_around(doc, root, at)?;
        if let Some(end) = before {
            begins = begins.max(end);
        }
        if let Some(next) = after {
            ends = ends.min(next);
        }
        let ends = ends.max(at + 8);
        span.gap = true;
        span.offset_bits = begins;
        span.size_bits = ends - begins;
        span.count = 0;
        Ok(span)
    }

    /// Inside a structure, but in none of its children: the template has
    /// nothing to say about these bytes.
    ///
    /// The gap runs to whatever comes next, which need not be a child of the
    /// structure it is in. In a PDF whose objects a cross-reference stream
    /// places, the list of them is empty and stretches to the end of the file,
    /// while the table, the trailer and the end marker are placed beside it
    /// rather than inside it. Ending the gap where the list ends would swallow
    /// all three and leave most of the file unannotated.
    fn gap_inside<S: Source>(&mut self, doc: &Document<S>, root: &[usize], path: &[usize], info: &NodeInfo, at: u64) -> R<Span> {
        let mut span = self.span_of(doc, path, info)?;
        // From where the last thing before `at` ends, not from `at` itself,
        // which is only where the view starts: see `gap_before_the_next_placement`.
        let mut begins = info.offset_bits;
        if let Some(end) = self.prev_child_end(doc, path, at)? {
            begins = begins.max(end);
        }
        if let Some(end) = self.placement_end_before(doc, root, at)? {
            begins = begins.max(end);
        }
        // A list placed over the whole file begins where the file does, and
        // the root's own fields are not part of a gap past them.
        let root_end = self.memo[root].offset + self.size_of(doc, root)?;
        if root_end <= at {
            begins = begins.max(root_end);
        }
        let mut ends = info.offset_bits + info.size_bits;
        for k in (root.len()..=path.len()).rev() {
            if let Some(next) = self.next_child_start(doc, &path[..k], at)? {
                ends = ends.min(next);
            }
        }
        if let Some(next) = self.placement_after(doc, root, at)? {
            ends = ends.min(next);
        }
        let (before, after) = self.scattered_around(doc, root, at)?;
        if let Some(end) = before {
            begins = begins.max(end);
        }
        if let Some(next) = after {
            ends = ends.min(next);
        }
        // A framed structure's leftovers are its own punctuation rather than
        // bytes nothing describes: the braces of a JSON object are the object,
        // and the column says so instead of calling them unmapped.
        span.gap = !info.framed;
        span.offset_bits = begins;
        span.size_bits = ends - begins;
        span.count = 0;
        // A run that stopped short says why: the stretch after its last
        // element is not bytes nobody described but bytes the template could
        // not read, and the gap carries the reason.
        span.value = match self.list(path).repeat_trouble.clone() {
            Some(why) if begins >= self.list(path).repeat_end.unwrap_or(0) => Value::Str(why),
            _ => Value::Str(String::new()),
        };
        Ok(span)
    }

    /// Where the nearest element before `at` ends and the nearest after it
    /// begins, among the lists of scattered elements a placed stretch over
    /// `at` holds.
    ///
    /// A gap is bounded by the structure it was found in and by the placed
    /// stretches around it, and neither of those sees a list that is placed
    /// over the gap without being the one `locate` found. An Impulse Tracker
    /// module's instrument list, sample list and pattern list each reach over
    /// the whole file: the bytes between the last instrument and the first
    /// sample are in the instrument list and in none of its elements, and
    /// ending that gap where the next placed stretch begins ran it over every
    /// sample header to the first sample's data. Only lists that know where
    /// their elements start in order are asked, which is a halving each.
    fn scattered_around<S: Source>(&mut self, doc: &Document<S>, root: &[usize], at: u64) -> R<(Option<u64>, Option<u64>)> {
        let mut before: Option<u64> = None;
        let mut after: Option<u64> = None;
        let Some(space) = self.placed_space(doc, root)? else { return Ok((before, after)) };
        for (_, mut placed) in self.placements_at(doc, space, at)?.into_iter().take(PLACEMENTS_TRIED) {
            self.resolve(doc, &placed)?;
            if matches!(self.memo[&placed].ty, Ty::At { .. }) {
                placed.push(0);
                self.resolve(doc, &placed)?;
            }
            if !matches!(self.memo[&placed].ty, Ty::PointerList { .. } | Ty::Chain { .. } | Ty::Gather { .. }) {
                continue;
            }
            if let Some(end) = self.prev_child_end(doc, &placed, at)? {
                before = Some(before.map_or(end, |b| b.max(end)));
            }
            if let Some(next) = self.next_child_start(doc, &placed, at)? {
                after = Some(after.map_or(next, |a| a.min(next)));
            }
        }
        Ok((before, after))
    }

    /// A compressed run, as the one entry it is: the whole run, named by its
    /// codec, standing for however many fields are inside it.
    ///
    /// The count comes from the template rather than from opening the stream.
    /// The hex view scrolls past every stream in the file and wants none of
    /// them unpacked to draw a row, and what a template declares inside a
    /// stream is the same whatever the bytes turn out to be.
    fn decoded_run<S: Source>(&mut self, doc: &Document<S>, path: &[usize], info: &NodeInfo, at: u64) -> R<Span> {
        let mut span = self.span_of(doc, path, info)?;
        // A run whose decoder kept a trace is not one entry: the blocks are
        // entries of their own, and what is left of the run is whatever a
        // wrapper put in front of them and after them. Drawing the whole run
        // here would cover the blocks and the view would step past all of
        // them.
        if self.has_blocks(path) {
            let mut blocks = path.to_vec();
            blocks.push(1);
            self.resolve(doc, &blocks)?;
            let (from, size) = (self.memo[&blocks].offset, self.size_of(doc, &blocks)?);
            let end = info.offset_bits + info.size_bits;
            let (a, b) = if at < from { (info.offset_bits, from) } else { (from + size, end) };
            span.offset_bits = a;
            span.size_bits = b.saturating_sub(a);
        }
        let Ty::Decoded { inner, .. } = &self.memo[path].ty else { return Ok(span) };
        let mut inner = (**inner).clone();
        for _ in 0..8 {
            let Ty::Named(n) = &inner else { break };
            match self.template.types.get(&**n) {
                Some(t) => inner = t.clone(),
                None => break,
            }
        }
        span.count = match inner.base() {
            Ty::Struct(s) => s.fields.len() as u64,
            _ => 1,
        };
        Ok(span)
    }

    /// The block of a decoder's trace this path is inside, or the path itself
    /// when it is not inside one. The outermost such node, since a trace is
    /// one level of blocks and the rest is what is in them.
    fn traced_block(&self, path: &[usize]) -> Vec<usize> {
        for k in 0..path.len() {
            if matches!(self.memo.get(&path[..k + 1]).map(|r| &r.ty), Some(Ty::Traced { part: TracedPart::Block(_) })) {
                return path[..k + 1].to_vec();
            }
        }
        path.to_vec()
    }

    /// One block of a decoded stream, as the one entry it is: what coded it,
    /// and how many codes it holds.
    ///
    /// The whole block rather than its parts. A dynamic block's header is five
    /// fields and then three hundred code lengths, and its payload is tens of
    /// thousands of codes; every one of those is worth a row to a reader who
    /// opens the block, and none of them is worth a chip beside the bytes.
    fn traced_block_span<S: Source>(&mut self, doc: &Document<S>, path: &[usize], info: &NodeInfo) -> R<Span> {
        // A stored block codes nothing: its one step is the bytes copied
        // through, and counting it says less than the block's size does. So
        // no count for those, and the chip falls back to the size.
        // A JPEG MCU is counted in the 8×8 blocks it holds, which is what it is
        // made of; its codes are one level further in.
        let blocks = self.blocks_for(path).map(|(_, b)| b);
        let (symbols, unit) = match (blocks, &self.memo[path].ty) {
            (Some(b), Ty::Traced { part: TracedPart::Block(i) }) if b.whole().is_some_and(|t| !t.units().is_empty()) => {
                (b.whole().map_or(0, |t| t.units_of(*i as usize).len() as u64), "block")
            }
            (Some(b), Ty::Traced { part: TracedPart::Block(i) }) => (
                b.trace_of(*i)?.map_or(0, |(trace, j)| {
                    super::traced::BlockView::of(&trace, j)
                        .filter(|v| !matches!(v.block.kind, crate::codec::BlockKind::Stored | crate::codec::BlockKind::Scanline))
                        .map_or(0, |v| v.symbols.len() as u64)
                }),
                "code",
            ),
            _ => (0, "code"),
        };
        let mut span = self.span_of(doc, path, info)?;
        span.count = symbols;
        span.unit = (symbols > 0).then(|| unit.to_string());
        // The block's own value is its number in the stream, which beside the
        // bytes reads as a count of something. The size says more.
        if symbols == 0 {
            span.value = Value::Str(String::new());
        }
        Ok(span)
    }

    /// A structure marked to read on one row, as the one row it reads as.
    fn one_row<S: Source>(&mut self, doc: &Document<S>, path: &[usize], info: &NodeInfo) -> R<Span> {
        let mut span = self.span_of(doc, path, info)?;
        if let Some(colour) = &info.colour {
            span.line = Some(colour.clone());
            return Ok(span);
        }
        // What the format says one of these reads as, where it has said. The
        // same declaration the value table's cells are written from, so the
        // chip beside the bytes and the cell over them say the same thing
        // about the same record.
        let line = match self.struct_of(&self.memo[path].ty.clone()) {
            Some(def) if !def.line.is_empty() => Some(def.line.clone()),
            _ => None,
        };
        let mut pieces = Vec::new();
        span.line = Some(match line {
            Some(line) => self.record_line(doc, path, &line, Some(&mut pieces))?,
            None => {
                let mut parts = Vec::new();
                self.one_line(doc, path, &mut parts, Some(&mut pieces))?;
                parts.join(" ")
            }
        });
        span.pieces = settle_pieces(pieces, info.offset_bits, info.size_bits);
        Ok(span)
    }

    /// A field, or the long run of values or records it belongs to. Several
    /// hundred rows of a model's tensor table would fill the column with less
    /// than one entry saying what the section is, so the run stands for them,
    /// with the first few sampled to say what is in it.
    fn field_or_its_run<S: Source>(
        &mut self,
        doc: &Document<S>,
        path: &[usize],
        info: &NodeInfo,
        at: u64,
    ) -> R<Span> {
        match self.run_of(doc, path, at)? {
            Some(run) => Ok(run),
            None => self.span_of(doc, path, info),
        }
    }

    /// The long run of values or records a field belongs to, as one entry, or
    /// None when it belongs to none that is worth folding.
    fn run_of<S: Source>(&mut self, doc: &Document<S>, path: &[usize], at: u64) -> R<Option<Span>> {
        let Some((run, count)) = self.collapsible(doc, path, at)? else { return Ok(None) };
        let run_info = self.node(doc, &run)?;
        // Pointer-heavy formats can reach a leaf through an overlapping
        // placement whose repeated ancestor has already ended. Collapsing that
        // ancestor would return a span behind `at` forever. Only substitute the
        // run when it covers the byte this request is actually advancing from.
        if run_info.offset_bits > at || at >= run_info.offset_bits + run_info.size_bits {
            return Ok(None);
        }
        let mut span = self.span_of(doc, &run, &run_info)?;
        span.count = count;
        span.unread = self.unread_in(doc, run_info.space, run_info.offset_bits, run_info.size_bits);
        // What the format calls one of these, so a run of records counts in its
        // own word rather than in `value`, which is what a run of numbers is
        // made of and a run of packets is not.
        let ty = self.memo[&run].ty.clone();
        span.unit = self.unit_of(&run, &ty).map(str::to_string);
        let mut covered = 0u64;
        for i in 0..count.min(SAMPLE) {
            let mut elem = run.clone();
            elem.push(i as usize);
            let info = match self.node(doc, &elem) {
                Ok(info) => info,
                Err(e) if e.interrupted() => return Err(e),
                // One value in a hole is no reason to lose the run.
                Err(_) => continue,
            };
            let value = brief(&info.value);
            if !value.is_empty() {
                span.sample.push(value);
            } else if info.composite {
                // A named record such as `[81] phonemizer.rules.keys`
                // contributes the useful name, not its array index.
                let index = format!("[{i}]");
                let named = info.name.strip_prefix(&index).unwrap_or(&info.name).trim();
                if !named.is_empty() {
                    span.sample.push(named.to_string());
                }
            }
            if info.size_bits > 0 {
                span.parts.push(SpanPart { size_bits: info.size_bits, label: info.name, rest: false });
                covered = covered.saturating_add(info.size_bits);
            }
        }
        // A run of values that each read as nothing, such as matching
        // signatures, is better left to say only how many there are.
        if span.sample.iter().all(|s| s.is_empty()) {
            span.sample.clear();
        }
        if covered < span.size_bits {
            span.parts.push(SpanPart {
                size_bits: span.size_bits - covered,
                label: format!("{} more", count.saturating_sub(SAMPLE)),
                rest: true,
            });
        }
        Ok(Some(span))
    }

    pub(super) fn span_of<S: Source>(&mut self, doc: &Document<S>, path: &[usize], info: &NodeInfo) -> R<Span> {
        let trail = self.trail_of(doc, path)?;
        Ok(Span {
            path: path.to_vec(),
            offset_bits: info.offset_bits,
            size_bits: info.size_bits,
            lsb_first: info.lsb_first,
            name: info.name.clone(),
            trail,
            type_name: info.type_name.clone(),
            value: info.value.clone(),
            gap: false,
            count: 0,
            unit: None,
            line: None,
            sample: Vec::new(),
            parts: Vec::new(),
            pieces: Vec::new(),
            bits: self.bit_roles(doc, path, info),
            inline: matches!(self.memo[path].ty.base(), Ty::Struct(s) if s.inline),
            problem: info.problem.clone(),
            problems_within: info.problems_within,
            copy_differs: match &info.copy_differs {
                Some(mark) => Some(mark.clone()),
                None => self.copy_mark_above(doc, path, info.size_bits)?,
            },
            // A stream that would not open is not an offer. `space_root` is
            // the node the stream holds, which is what the listing hangs Open
            // unpacked off; a template may fold the stream itself away and
            // show only its contents, so both spellings have to be caught.
            opens: (info.decoded && info.refused.is_none()) || info.space_root,
            trace_kind: info.trace_kind,
            colour: info.colour.clone(),
            element: self.element_of(doc, path, info.offset_bits)?,
            placed_by: self.pointer_placing(doc, path, info.offset_bits)?,
            worth: self.worth_of(doc, path)?,
            locates: info.locates,
            unread: None,
        })
    }

    /// The value a field of no bits works out from this field and nothing
    /// else: a sibling of a stored field, or, for a structure drawn on one
    /// row, a field of its own worked out from one of its stored fields. A
    /// value the structure's one-line reading gives is left out.
    fn worth_of<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Option<SpanWorth>> {
        let Some((&idx, parent)) = path.split_last() else { return Ok(None) };
        let inline = self.struct_of(&self.memo[path].ty.clone()).filter(|d| d.inline);
        let (holder, def, stored) = match inline {
            // A structure on one row, the way PNG writes a scaled number:
            // which of its own fields is stored is settled below.
            Some(def) => (path.to_vec(), def, None),
            None => match self.struct_of(&self.memo[parent].ty.clone()) {
                Some(def) if idx < def.fields.len() => {
                    let name = def.fields[idx].name.clone();
                    (parent.to_vec(), def, Some(name))
                }
                _ => return Ok(None),
            },
        };
        for (j, f) in def.fields.iter().enumerate() {
            let e = match f.ty.base() {
                Ty::Computed(e) | Ty::ComputedReal(e) => e,
                _ => continue,
            };
            // The row's own line says this value already.
            if stored.is_none() && def.line.iter().any(|p| p.field == f.name || p.shows.as_ref() == Some(&f.name)) {
                continue;
            }
            let names = crate::machinery::names_in(e);
            let [only] = names.as_slice() else { continue };
            let reads_stored = match &stored {
                Some(name) => **only == **name,
                None => def.fields.iter().any(|g| *g.name == **only && !matches!(g.ty.base(), Ty::Computed(_) | Ty::ComputedReal(_))),
            };
            if !reads_stored {
                continue;
            }
            let mut at = holder.clone();
            at.push(j);
            let Ok(node) = self.node(doc, &at) else { continue };
            let value = brief(&node.value);
            if value.is_empty() {
                continue;
            }
            let name = (&*f.name != "worth").then(|| f.name.to_string());
            return Ok(Some(SpanWorth { name, value }));
        }
        Ok(None)
    }

    /// The innermost element of a list that `path` is inside and whose own
    /// bytes hold `bit`. None past a pointer: what a pointer placed is not
    /// inside the element the pointer is in, whatever the tree says.
    fn element_of<S: Source>(&mut self, doc: &Document<S>, path: &[usize], bit: u64) -> R<Option<SpanElement>> {
        let space = self.memo[path].space;
        for k in (1..path.len()).rev() {
            let p = &path[..k];
            let r = self.memo[p].clone();
            if matches!(r.ty, Ty::At { .. }) || r.space != space {
                return Ok(None);
            }
            let in_list = matches!(
                self.memo[&path[..k - 1]].ty,
                Ty::Array { .. } | Ty::Repeat { .. } | Ty::PointerList { .. } | Ty::Chain { .. } | Ty::Gather { .. }
            );
            if !in_list || !holds_fields(r.ty.base()) {
                continue;
            }
            let size = self.size_of(doc, p)?;
            if bit < r.offset || bit >= r.offset + size {
                return Ok(None);
            }
            let label = self.label(doc, p, &r)?;
            return Ok(Some(SpanElement {
                label,
                path: p.to_vec(),
                index: path[k - 1] as u64,
                offset_bits: r.offset,
                size_bits: size,
            }));
        }
        Ok(None)
    }

    /// What placed the thing `path` is the first field of, through the
    /// nearest pointer above it. None for a field further into it, so that
    /// the many fields of a placed directory do not all repeat it.
    fn pointer_placing<S: Source>(&mut self, doc: &Document<S>, path: &[usize], bit: u64) -> R<Option<SpanPointer>> {
        for k in (1..path.len()).rev() {
            let at = match &self.memo[&path[..k]].ty {
                Ty::At { at, .. } => at.clone(),
                _ => continue,
            };
            // The thing placed is the pointer's one child, next on the path.
            let target = &path[..k + 1];
            if self.memo.get(target).map(|t| t.offset) != Some(bit) {
                return Ok(None);
            }
            let holder = path[..k - 1].to_vec();
            // The offset itself, where it is a field beside the pointer: a
            // TIFF entry's value is `offset` and the values it points at.
            let mut pointer = holder.clone();
            let def = self.struct_of(&self.memo[&holder].ty.clone());
            if let (Expr::Ref(name), Some(def)) = (&at, def) {
                if let Some(i) = def.fields.iter().position(|f| *f.name == **name) {
                    pointer.push(i);
                    self.resolve(doc, &pointer)?;
                } else {
                    pointer = holder.clone();
                }
            }
            let offset_bits = self.memo[&pointer].offset;
            let size_bits = self.size_of(doc, &pointer)?;
            // The list element the offset is in, where the offset is one of
            // its own few fields: a TIFF entry's offset is in its `value`,
            // and the entry's name says which tag it is. An element further
            // up, a whole JPEG segment, says less than the offset's own name.
            let near = |e: &SpanElement| e.path.len() + 2 >= pointer.len();
            let label = match self.element_of(doc, &pointer, offset_bits)? {
                Some(e) if near(&e) => e.label,
                _ => {
                    let r = self.memo[&pointer].clone();
                    self.label(doc, &pointer, &r)?
                }
            };
            return Ok(Some(SpanPointer { label, path: pointer, offset_bits, size_bits }));
        }
        Ok(None)
    }

    /// The framing-and-value split of a field that stores a variable-length
    /// number. Reading its bytes is a second read of bytes the value was
    /// already decoded from, so a range that is not loaded means the split is
    /// simply not offered on this pass; the view redraws when the bytes land.
    fn bit_roles<S: Source>(
        &mut self,
        doc: &Document<S>,
        path: &[usize],
        info: &NodeInfo,
    ) -> Option<crate::varintbits::BitRoles> {
        if info.size_bits == 0 || info.size_bits % 8 != 0 || info.offset_bits % 8 != 0 {
            return None;
        }
        let r = self.memo.get(path)?.clone();
        let ty = r.ty.clone();
        if !crate::varintbits::splits(&ty) {
            return None;
        }
        let bytes = self.read(doc, &r, info.offset_bits, info.size_bits).ok()?;
        crate::varintbits::bit_roles(&ty, &bytes)
    }

    /// Whether this node is the field its parent calls its own contents.
    pub(super) fn is_contents(&self, path: &[usize]) -> bool {
        let Some((&last, parent)) = path.split_last() else { return false };
        let Some(r) = self.memo.get(parent) else { return false };
        let Ty::Struct(s) = r.ty.base() else { return false };
        let Some(by) = &s.contents else { return false };
        s.fields.get(last).is_some_and(|f| *f.name == *by)
    }

    /// What a small structure reads as on one line, for [`NodeInfo::line`].
    ///
    /// Only a structure of a few fields. The walk goes through every leaf
    /// under the node, and a panel listing a header's three hundred fields
    /// asks this of every row it draws: a line for a record that long would
    /// be unreadable anyway, so the count it falls back to is both cheaper and
    /// better. A list is left out for the same reason and one more: its
    /// elements are a table, and `one_line` answers for one with a count.
    ///
    /// A reading that cannot be had yet is no reading rather than an error.
    /// The panel is drawn again as the bytes land, and a structure whose
    /// values are still coming has the count to show in the meantime.
    pub(super) fn node_line<S: Source>(
        &mut self,
        doc: &Document<S>,
        path: &[usize],
        worth_a_line: bool,
        child_count: u64,
    ) -> R<Option<String>> {
        const FIELDS: u64 = 8;
        if self.lining || !worth_a_line || child_count == 0 {
            return Ok(None);
        }
        // A structure that says what it reads as reads only the fields it
        // names, so how many fields it has costs nothing: an ELF section
        // header is ten fields and a line of three.
        let declared = self.struct_of(&self.memo[path].ty.clone()).is_some_and(|d| !d.line.is_empty());
        if !declared && child_count > FIELDS {
            return Ok(None);
        }
        match self.record_reading(doc, path) {
            Ok(said) => Ok(Some(said).filter(|s| !s.is_empty())),
            Err(e) if e.interrupted() => Err(e),
            Err(_) => Ok(None),
        }
    }

    /// What a node reads as on one line: the line its structure declares, or
    /// else its fields in order.
    ///
    /// A structure drawn on one row reads as its values alone, the way an
    /// instruction reads as its operands. Any other structure with no line of
    /// its own says which field each number is: a MIDI note is `note 72 ·
    /// velocity 0`, and `72 0` is two numbers the reader has to count off
    /// against the field tree.
    pub(super) fn record_reading<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<String> {
        // Past this many parts a line is a list of the record's fields, and
        // the field tree already is one.
        const PARTS: usize = 6;
        let def = self.struct_of(&self.memo[path].ty.clone());
        let labels = def.as_ref().is_some_and(|d| d.line.is_empty() && !d.inline);
        let mut said = Vec::new();
        let was = std::mem::replace(&mut self.lining, true);
        let got = self.one_line_walk(doc, path, labels, &mut said, None);
        self.lining = was;
        got?;
        if !labels {
            return Ok(said.join(" "));
        }
        if said.len() > PARTS {
            said.truncate(PARTS);
            said.push("\u{2026}".to_string());
        }
        Ok(said.join(" \u{b7} "))
    }

    /// A structure that reads on one row, as its fields' values in order. A
    /// field that is itself a structure contributes its own fields, so a wasm
    /// instruction whose immediate has two parts still reads as one line.
    ///
    /// With `parts`, each field the line is made of is also written down as a
    /// [`LinePiece`], so a view can draw and select the fields one by one.
    pub(super) fn one_line<S: Source>(
        &mut self,
        doc: &Document<S>,
        path: &[usize],
        out: &mut Vec<String>,
        parts: Option<&mut Vec<LinePiece>>,
    ) -> R<()> {
        // A line is a walk through every leaf under the node, and each step of
        // it asks for a node. Working out a line for each of those as well
        // would read the same leaves once per level of nesting, so the walk
        // says it is under way and the nodes it asks for come back without one.
        let was = std::mem::replace(&mut self.lining, true);
        let got = self.one_line_walk(doc, path, false, out, parts);
        self.lining = was;
        got
    }

    /// A JSON document on a record's line: the start of its own text, on one
    /// line, as [`Evaluator::json_preview`] makes it. Its leaves alone would be
    /// its strings and numbers without the keys that say what each one is
    /// (`visit null null unicode str`), and the pandas metadata in a Parquet
    /// footer can be hundreds of kilobytes, all of which a walk would read and
    /// parse. This reads at most 1 KiB of the document and parses none of it.
    /// The text is not prefixed with the field's name: a document starts with
    /// its own keys.
    #[cold]
    #[inline(never)]
    fn json_line<S: Source>(&mut self, doc: &Document<S>, path: &[usize], out: &mut Vec<String>, parts: Option<&mut Vec<LinePiece>>) -> R<()> {
        let text = self.json_preview(doc, path)?;
        if text.is_empty() {
            return Ok(());
        }
        if let Some(parts) = parts {
            let r = self.memo[path].clone();
            parts.push(LinePiece {
                path: path.to_vec(),
                offset_bits: r.offset,
                size_bits: self.size_of(doc, path)?,
                kind: "str",
                name: self.label(doc, path, &r)?,
                type_name: r.ty.display_name(),
                text: text.clone(),
                sep: " ",
                value: text.clone(),
                here: true,
            });
        }
        out.push(text);
        Ok(())
    }

    /// The walk under [`Self::one_line`]. With `labels`, a part that does
    /// not say what it is on its own goes after its field's name: a number,
    /// a count, a run of bytes. A named value, text and a magic number say
    /// what they are already.
    ///
    /// With `parts`, every reading pushed to `out` is also written down as a
    /// [`LinePiece`] of the field it was read from. So is a field that measures
    /// another one, which the line leaves out: its bytes are still bytes of
    /// the record, and a view that draws the parts lets a reader select them.
    fn one_line_walk<S: Source>(
        &mut self,
        doc: &Document<S>,
        path: &[usize],
        labels: bool,
        out: &mut Vec<String>,
        mut parts: Option<&mut Vec<LinePiece>>,
    ) -> R<()> {
        // A JSON document is answered before node(), which parses all of it.
        self.resolve(doc, path)?;
        if matches!(self.memo[path].ty, Ty::Json(crate::json::Shape::Doc, _)) {
            return self.json_line(doc, path, out, parts);
        }
        let info = self.node(doc, path)?;
        // A structure drawn on one row inside a record still reads as its
        // values alone.
        let labels = labels && !(info.composite && self.struct_of(&self.memo[path].ty.clone()).is_some_and(|d| d.inline));
        let named = |text: String| if labels { format!("{} {text}", info.name) } else { text };
        if !info.composite {
            // A field of no bits is an absence, not an empty value: the switch
            // for an opcode with no immediate selects one.
            if info.size_bits > 0 {
                // Raw bytes read as how many there are. A JPEG scan is two
                // hundred kilobytes of entropy-coded data, and the first
                // sixteen of them written out in hex say nothing that the
                // sixteen in the column to the left do not.
                let text = match &info.value {
                    Value::Bytes { .. } | Value::Unread { .. } => byte_text(info.size_bits / 8),
                    v => brief(v),
                };
                let says_itself = matches!(&info.value, Value::Enum { name: Some(_), .. } | Value::Str(_) | Value::Magic { .. });
                if !text.is_empty() {
                    let shown = if says_itself { text.clone() } else { named(text.clone()) };
                    if let Some(parts) = parts {
                        parts.push(LinePiece::of(&info, kind_of(&info.value), shown.clone(), text));
                    }
                    out.push(shown);
                }
            }
            return Ok(());
        }
        // A list on a line says how many it holds. A quantisation table is
        // sixty-four numbers, and sixty-four numbers written across a chip is
        // not a reading of the table: it is the table with the reader left to
        // do the work. The field tree opens it for anyone who wants them.
        let ty = self.memo[path].ty.clone();
        // A stream reads as how many bytes it is. Asking what is inside it
        // would unpack it, and the line for the record a stream sits in is
        // asked for every row the annotation column draws: a reader scrolling
        // past a file of streams would unpack the file. The same answer raw
        // bytes give, and for the same reason.
        if matches!(ty, Ty::Decoded { .. } | Ty::Stitched { .. }) {
            if info.size_bits > 0 {
                let mut text = byte_text(info.size_bits / 8);
                // Text encoded as text is about as long as what it decodes
                // to, so a bare size has two readings: 3,980 bytes of base64
                // hold 2,984 bytes. The encoding says which size this is. A
                // stream that would not decode is just bytes.
                if let Ty::Decoded { codec: Packing::Fixed(codec @ (crate::codec::Codec::Base64 | crate::codec::Codec::QuotedPrintable)), .. } = &ty {
                    if info.refused.is_none() {
                        text = format!("{text} of {}", codec.as_str());
                    }
                }
                if let Some(parts) = parts {
                    parts.push(LinePiece::of(&info, "bytes", named(text.clone()), text.clone()));
                }
                out.push(named(text));
            }
            return Ok(());
        }
        // A field read somewhere else says where before it says what. Without
        // the address the line hands back a value from the far side of the
        // file with nothing to say it did not come from the bytes the line is
        // drawn over, and the offset beside it, which is the only clue, is
        // exactly the field a reading folds away as machinery.
        if matches!(ty, Ty::At { .. }) && info.child_count == 1 {
            let mut child = path.to_vec();
            child.push(0);
            let there = self.node(doc, &child)?;
            let said = self.record_reading(doc, &child)?;
            let reading = far_end(&there, said);
            // An address that is only how the encoding gets to the value is
            // left off, and the line says the value: a FlatBuffers field
            // reads as what it holds.
            let holder = match path.len() > 1 {
                true => self.struct_of(&self.memo[&path[..path.len() - 1]].ty.clone()),
                false => None,
            };
            if let Some(holder) = holder.filter(|d| d.encoding_offsets) {
                // A list reads as how many it holds, as a list read where it
                // is does, and not as the encoding's own list inside it: a
                // FlatBuffers vector's elements.
                let list = self.wrapped_list(doc, &child)?;
                let reading = match &list {
                    Some(l) => count_text(l.child_count, l.unit.as_deref().unwrap_or("value")),
                    None => reading,
                };
                if reading.is_empty() {
                    return Ok(());
                }
                // The field an offset stands for is called `table`, `string`
                // or `vector`, which is the encoding's word and not a name.
                // Any other field is named before a value that does not say
                // what it is, as it is when read where it is: a number, a
                // list, and a true or false, which does not say what it
                // answers. A record reads as its own fields, unnamed, as a
                // record inside a record does. An Arrow integer type reads
                // `bitWidth 64 · is_signed true`, and a record batch message
                // `V5 · RecordBatch · length 3 · nodes 15 values`.
                let field = holder.fields.get(path[path.len() - 1]).map(|f| &*f.name);
                let through = matches!(&holder.encoding, Some(crate::template::EncodingStep::Wrapper { through }) if Some(&**through) == field);
                let says_itself = through
                    || (there.composite && list.is_none())
                    || match &there.value {
                        Value::Enum { name: Some(n), .. } => n != "true" && n != "false",
                        Value::Str(_) | Value::Magic { .. } => true,
                        _ => false,
                    };
                let shown = if says_itself { reading.clone() } else { named(reading.clone()) };
                if let Some(parts) = parts {
                    let kind = if there.composite { "composite" } else { kind_of(&there.value) };
                    parts.push(LinePiece::of(&info, kind, shown.clone(), reading));
                }
                out.push(shown);
                return Ok(());
            }
            let at = address_text(there.offset_bits, there.space);
            let text = if reading.is_empty() { at } else { format!("{at} · {reading}") };
            if let Some(parts) = parts {
                parts.push(LinePiece::of(&info, kind_of(&there.value), named(text.clone()), text.clone()));
            }
            out.push(named(text));
            return Ok(());
        }
        if matches!(
            ty.base(),
            Ty::Array { .. } | Ty::Repeat { .. } | Ty::PointerList { .. } | Ty::Chain { .. } | Ty::Gather { .. } | Ty::Raster { .. }
        ) {
            let unit = self.unit_of(path, &ty).unwrap_or("value").to_string();
            let text = count_text(info.child_count, &unit);
            if let Some(parts) = parts {
                parts.push(LinePiece::of(&info, "composite", named(text.clone()), text.clone()));
            }
            out.push(named(text));
            return Ok(());
        }
        // A structure that has said what it reads as says it here too, so a
        // field naming another structure gets that structure's reading rather
        // than a walk through its leaves.
        if let Some(def) = self.struct_of(&ty) {
            if !def.line.is_empty() {
                let said = self.record_line(doc, path, &def.line.clone(), parts)?;
                if !said.is_empty() {
                    out.push(said);
                }
                return Ok(());
            }
        }
        // A field that exists to say how long or how many another field is has
        // nothing to say on a line beside the field it measures: every JPEG
        // segment's reading opened with its own length, which is the extent
        // the row is already drawn at. A field that picks a shape is left
        // alone, since that is usually the word the record is about, and a
        // format that wants a measurement back on the line says so with
        // `payload`.
        // For each field: whether the line leaves it out, and whether that is
        // because it measures another field.
        let quiet: Vec<(bool, bool)> = match self.struct_of(&ty) {
            Some(def) => {
                let m = crate::machinery::measurers(&def);
                // A line that names its fields also leaves out the ones the
                // structure calls its own plumbing: a b-tree page's free-block
                // offsets are numbers, and a label does not make them worth
                // reading.
                (0..def.fields.len())
                    .map(|i| {
                        let hint = crate::machinery::hint(&def, i);
                        let measures = m[i].is_some() && hint != Some(false);
                        // A structure an encoding draws on one row, such as a
                        // FlatBuffers string, leaves its plumbing out even
                        // where the line names nothing: the zero after the
                        // text is the encoding's, not a value of the string.
                        let plumbing = labels || (def.inline && def.encoding.is_some());
                        (measures || (hint == Some(true) && plumbing), measures)
                    })
                    .collect()
            }
            None => Vec::new(),
        };
        for i in 0..info.child_count as usize {
            let mut child = path.to_vec();
            child.push(i);
            match quiet.get(i) {
                Some(&(true, measures)) => {
                    if let (true, Some(parts)) = (measures, parts.as_deref_mut()) {
                        self.measurer_piece(doc, &child, parts)?;
                    }
                }
                _ => self.one_line_walk(doc, &child, labels, out, parts.as_deref_mut())?,
            }
        }
        Ok(())
    }

    /// The list `path` holds, looking through the addresses and wrappers an
    /// encoding puts around it: a FlatBuffers offset to a vector, and the
    /// vector's count before its elements. None for anything else.
    fn wrapped_list<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Option<NodeInfo>> {
        let mut p = path.to_vec();
        for _ in 0..8 {
            let info = self.node(doc, &p)?;
            if info.list {
                return Ok(Some(info));
            }
            let ty = self.memo[&p].ty.clone();
            if matches!(ty, Ty::At { .. }) && info.child_count == 1 {
                p.push(0);
                continue;
            }
            let Some(def) = self.struct_of(&ty) else { return Ok(None) };
            let Some(crate::template::EncodingStep::Wrapper { through }) = &def.encoding else { return Ok(None) };
            let Some(i) = def.fields.iter().position(|f| *f.name == **through) else { return Ok(None) };
            if i as u64 >= info.child_count {
                return Ok(None);
            }
            p.push(i);
        }
        Ok(None)
    }

    /// The structure a type is, following the names in the template's own
    /// table. None for anything that is not one.
    pub(super) fn struct_of(&self, ty: &Ty) -> Option<std::sync::Arc<crate::template::StructDef>> {
        let mut ty = ty.base();
        for _ in 0..8 {
            match ty {
                Ty::Struct(s) => return Some(s.clone()),
                Ty::Named(n) => ty = self.template.types.get(&**n)?.base(),
                _ => return None,
            }
        }
        None
    }

    /// The nearest repeated run `path` sits in, if it is long enough to be
    /// worth showing as one entry. Records use the higher threshold above.
    pub(super) fn collapsible<S: Source>(&mut self, doc: &Document<S>, path: &[usize], at: u64) -> R<Option<(Vec<usize>, u64)>> {
        for k in 0..path.len() {
            let ty = self.memo[&path[..k]].ty.clone();
            let elem = match &ty {
                Ty::Array { elem, .. } | Ty::Repeat { elem, .. } if !self.unfolded(&path[..k]) => (**elem).clone(),
                _ => continue,
            };
            // A list whose bytes do not hold `at` reached it through a pointer
            // further down: a TIFF directory's entries are a list, and the
            // values an entry points at are somewhere else. The run worth
            // folding is a list nearer the field, if there is one.
            // Only asked of a list in the same space as the field: `at` is a
            // bit of that space.
            let (start, space) = (self.memo[&path[..k]].offset, self.memo[&path[..k]].space);
            if space == self.memo[path].space && (at < start || at >= start + self.size_of(doc, &path[..k])?) {
                continue;
            }
            // Instructions stay one entry per line however many there are.
            // A run of them is a program, and a row saying "245,678
            // instructions" is the one thing a reader of a program does not
            // want in place of the program.
            if matches!(elem.base(), Ty::Insn { .. }) {
                continue;
            }
            // Text stays one entry per line: GUANO lines are each worth reading.
            // A type that only says what it is once it is placed, such as a
            // WAVE sample whose width an earlier chunk declared, is judged by
            // what the first element turned out to be.
            let complex = if !plain(&elem) {
                let mut first = path[..k].to_vec();
                first.push(0);
                match self.node(doc, &first) {
                    Ok(info) => info.composite,
                    _ => continue,
                }
            } else {
                false
            };
            let n = self.child_count(doc, &path[..k])?;
            let threshold = if complex { COLLAPSE_COMPLEX_RUN } else { COLLAPSE_RUN };
            if complex && n > 0 && self.size_of(doc, &path[..k])? / n > COLLAPSE_ELEMENT_BYTES * 8 {
                continue;
            }
            if n >= threshold {
                return Ok(Some((path[..k].to_vec(), n)));
            }
        }
        Ok(None)
    }

    /// Whether the list at `path` keeps an entry per field however long it is.
    /// See [`crate::template::Field::unfolded`].
    fn unfolded(&self, path: &[usize]) -> bool {
        let Some((&idx, parent)) = path.split_last() else { return false };
        let Some(Ty::Struct(s)) = self.memo.get(parent).map(|r| r.ty.base()) else { return false };
        s.fields.get(idx).is_some_and(|f| f.unfolded)
    }

    /// Which child of a `Traced` node covers a bit of the file, worked out
    /// from the trace rather than by placing anything. A run read through an
    /// index reads its compressed bytes to find the block or make its trace,
    /// and answers `Pending` when chunks of them are missing. Out of line,
    /// since `child_at` is asked at every level of a walk to the cursor.
    #[cold]
    #[inline(never)]
    fn traced_at(&self, path: &[usize], part: crate::template::TracedPart, bit: u64) -> R<Option<usize>> {
        use crate::template::TracedPart as P;
        // The trace counts bits from the front of the run, and the cursor
        // counts them from the front of the file.
        let Some((base, blocks)) = self.blocks_for(path) else { return Ok(None) };
        // A stream that fills its bytes from the low bit is counted that way.
        let bit = if blocks.lsb_first() { mirror_in_byte(bit) } else { bit };
        let Some(want) = bit.checked_sub(base) else { return Ok(None) };
        let units = blocks.whole().filter(|t| !t.units().is_empty());
        // What is read from the run, first: the block that holds the bit, or
        // the trace of the block whose rows are asked about.
        let held = match part {
            P::Blocks => return Ok(blocks.at_bit(want)?.map(|i| i as usize)),
            P::Block(i) if units.is_none() => blocks.trace_of(i)?,
            P::Symbols(i) => blocks.trace_of(i)?,
            P::Block(_) | P::Unit(_) => None,
        };
        Ok(Self::traced_step_at(part, units, held, want))
    }

    /// [`Self::traced_at`] once whatever it reads from the run is read:
    /// `units` the trace of a JPEG scan, `held` the trace of the block a
    /// `Block` or `Symbols` row of a deflate stream is about, and `want` the
    /// bit, counted from the front of the run.
    fn traced_step_at(part: crate::template::TracedPart, units: Option<&crate::codec::Trace>, held: Option<(super::traced::TraceRef<'_>, u32)>, want: u64) -> Option<usize> {
        use crate::template::TracedPart as P;
        match part {
            P::Blocks => None,
            P::Block(i) if units.is_some() => {
                let trace = units?;
                let view = super::traced::UnitsView::of(trace, i)?;
                let block = trace.blocks().get(i as usize)?;
                if !block.in_bits.contains(&want) {
                    return None;
                }
                view.index_of_step(trace, trace.index_in(want)? as u32)
            }
            P::Unit(j) => {
                let trace = units?;
                let unit = trace.units().get(j as usize)?;
                let k = trace.index_in(want)? as u32;
                unit.steps.contains(&k).then(|| (k - unit.steps.start) as usize)
            }
            P::Block(_) => {
                let (trace, j) = held?;
                let trace = &*trace;
                let view = super::traced::BlockView::of(trace, j)?;
                if want >= view.symbols_at(trace) {
                    return (!view.symbols.is_empty()).then_some(view.head.len());
                }
                let k = trace.index_in(want)?;
                (view.head.contains(&(k as u32))).then(|| k - view.head.start as usize)
            }
            P::Symbols(_) => {
                let (trace, j) = held?;
                let trace = &*trace;
                let view = super::traced::BlockView::of(trace, j)?;
                let k = trace.index_in(want)?;
                (view.symbols.contains(&(k as u32))).then(|| k - view.symbols.start as usize)
            }
        }
    }

    pub(super) fn child_at<S: Source>(&mut self, doc: &Document<S>, path: &[usize], n: u64, bit: u64) -> R<Option<usize>> {
        let r = self.memo[path].clone();
        // A trace already knows which step covers a bit, and knows it by
        // halving. So a symbol run of a hundred thousand answers the cursor
        // without placing a single symbol before the one under it.
        if let Ty::Traced { part } = &r.ty {
            return self.traced_at(path, *part, bit);
        }
        // A raster knows which pixel holds a bit the same way it knows where
        // a pixel is, by arithmetic, whatever order it keeps them in.
        if let Ty::Raster { .. } = &r.ty {
            return Ok(self.raster_at(doc, path, bit)?.filter(|&i| (i as u64) < n));
        }
        // Same-sized elements: go straight to the one that covers the bit,
        // without putting a single other element in memory.
        if let Some(each) = self.stride(doc, path, &r.ty)? {
            if each > 0 {
                // Elements read low bit first are counted from the bottom of
                // each byte, and so is the bit that finds one.
                let bottom = (r.offset % 8 != 0 || each % 8 != 0) && crate::decode::packs_low_bit_first(&r.ty, 1);
                let bit = if bottom { mirror_in_byte(bit) } else { bit };
                if bit < r.offset {
                    return Ok(None);
                }
                let i = (bit - r.offset) / each;
                return Ok(if i < n { Some(i as usize) } else { None });
            }
        }
        // A long list is walked from the nearest kept offset instead, so that
        // finding the element under the cursor does not put the list back in
        // memory element by element.
        if matches!(r.ty, Ty::Array { .. } | Ty::Repeat { .. }) && self.guarded(doc, path, &r)? {
            return self.child_covering(doc, path, n, bit);
        }
        // A pointer list knows where its children start, in order: the one
        // that covers a bit is the last one starting at or before it. Asking
        // all four hundred tensors of a model which of them the cursor is in,
        // for every row of every screen, is what this is instead of.
        // A chain's children are scattered the same way, and are found the
        // same way once the walk has followed it: sorted by where they start,
        // which is not the order they are numbered in. So are a gather's, once
        // its walk has reached every record.
        if matches!(r.ty, Ty::Chain { .. } | Ty::PointerList { .. } | Ty::Gather { .. }) {
            let starts = self.scattered_starts(doc, path, &r)?;
            let k = starts.partition_point(|(s, _)| *s <= bit);
            if k > 0 {
                let i = starts[k - 1].1;
                let mut p = path.to_vec();
                p.push(i);
                let covers = match self.resolve(doc, &p) {
                    Ok(()) => self.size_of(doc, &p).map(|size| bit < self.memo[&p].offset + size),
                    Err(e) => Err(e),
                };
                match covers {
                    Ok(true) => return Ok(Some(i)),
                    Err(e) if e.interrupted() => return Err(e),
                    // Between two children, or a child that will not parse:
                    // fall through and look properly, since children may
                    // overlap or be missing and the nearest start is only a
                    // good guess.
                    _ => {}
                }
            }
        }
        // Children of a pointer list are in the order their offsets are in,
        // not the order they sit in, so every one has to be looked at, and one
        // that does not parse is passed over rather than taking the page with it.
        // A structure holding a field that points elsewhere has children that
        // are not in the order they sit in, the same as a pointer list, so
        // every one has to be looked at rather than stopping at the first that
        // starts past the bit.
        let scattered = matches!(r.ty, Ty::PointerList { .. } | Ty::Chain { .. } | Ty::Gather { .. })
            || self.has_pointing_field(&r.ty)
            || self.has_low_bit_first_field(&r.ty);
        // A field that is a second reading of its bytes is asked only when no
        // other field covers the bit. A SQLite freelist is read from the
        // header before the pages, and the trunk it reaches is also a page of
        // the run declared after it: the page is where those bytes belong. And
        // a second reading may be a list the length of the file, which a bit
        // that some page holds then never has to ask.
        let later: Vec<usize> = match r.ty.base() {
            Ty::Struct(s) => s.fields.iter().enumerate().filter(|(_, f)| f.aside).map(|(i, _)| i).collect(),
            _ => Vec::new(),
        };
        let mut p = path.to_vec();
        for i in (0..n as usize).filter(|i| !later.contains(i)) {
            match self.child_covers(doc, &mut p, i, bit, scattered)? {
                Cover::Yes => return Ok(Some(i)),
                Cover::Past => break,
                Cover::No => {}
            }
        }
        for i in later {
            if (i as u64) < n && matches!(self.child_covers(doc, &mut p, i, bit, scattered)?, Cover::Yes) {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }

    /// Whether child `i` of the node at `p` covers `bit`, for [`Self::child_at`]
    /// looking at the children one at a time. `p` is the node's path and is
    /// left as it was found.
    ///
    /// `Past` is a child that starts after the bit, in a node whose children
    /// are in the order they sit in, so none of the rest can cover it either.
    fn child_covers<S: Source>(&mut self, doc: &Document<S>, p: &mut Vec<usize>, i: usize, bit: u64, scattered: bool) -> R<Cover> {
        p.push(i);
        // A chain covers no bytes where it is declared, so asking how long
        // it is says nothing about whether the bit is inside it: what
        // covers bytes is the elements the walk found, wherever they are.
        // Asking the chain itself is the same halving `child_at` does for
        // any list of scattered children.
        // A gather with no region of its own is the same. One a `Sized`
        // made a region covers its bytes, and is asked the ordinary way.
        let chain = match self.resolve(doc, p) {
            Ok(()) => {
                let r = &self.memo[p.as_slice()];
                matches!(r.ty, Ty::Chain { .. }) || (matches!(r.ty, Ty::Gather { .. }) && r.declared_size.is_none())
            }
            Err(e) if scattered && !e.interrupted() => {
                p.pop();
                return Ok(Cover::No);
            }
            Err(e) => {
                p.pop();
                return Err(e);
            }
        };
        if chain {
            let inside = match self.child_count(doc, p) {
                Ok(count) => self.child_at(doc, p, count, bit),
                Err(e) => Err(e),
            };
            p.pop();
            return match inside {
                Ok(Some(_)) => Ok(Cover::Yes),
                Err(e) if e.interrupted() => Err(e),
                _ => Ok(Cover::No),
            };
        }
        let mut elsewhere = false;
        // Where the child is, and whether it counts each byte's bits from the
        // bottom, in which case the bit is turned round to be compared.
        let placed_at = |ev: &mut Self, p: &[usize]| {
            ev.size_of(doc, p).map(|size| {
                let r = &ev.memo[p];
                (r.offset, size, from_bottom(r, size))
            })
        };
        let placed = match self.resolve(doc, p) {
            Ok(()) => match self.memo[p.as_slice()].ty {
                // The field covers nothing where it is declared; what it
                // points at is what the cursor can be inside of.
                Ty::At { .. } => {
                    elsewhere = true;
                    p.push(0);
                    let inner = match self.resolve(doc, p) {
                        Ok(()) => placed_at(self, p),
                        Err(e) => Err(e),
                    };
                    p.pop();
                    inner
                }
                _ => placed_at(self, p),
            },
            Err(e) => Err(e),
        };
        p.pop();
        let (off, size, bottom) = match placed {
            Ok(v) => v,
            Err(e) if scattered && !e.interrupted() => return Ok(Cover::No),
            Err(e) => return Err(e),
        };
        // A child placed somewhere else says nothing about where the
        // children declared after it are. `scattered` sees an `At` only
        // when it is the declared field, and a template that follows an
        // offset only when it is set writes a switch round it: a COFF
        // object's symbol table is one, placed past the section data that
        // is declared after it, and stopping there left every section's
        // bytes reading as a gap.
        let bit = if bottom { mirror_in_byte(bit) } else { bit };
        if bit < off && !scattered && !elsewhere {
            return Ok(Cover::Past);
        }
        Ok(if bit >= off && bit < off + size { Cover::Yes } else { Cover::No })
    }

    /// Whether a structure has a field whose contents are somewhere else in
    /// the file, which is what stops its children from being in order.
    fn has_pointing_field(&self, ty: &Ty) -> bool {
        matches!(ty.base(), Ty::Struct(s) if s.fields.iter().any(|f| matches!(f.ty, Ty::At { .. } | Ty::Chain { .. } | Ty::Gather { .. })))
    }

    /// Whether a structure packs any of its fields from the bottom of a byte.
    ///
    /// Such a structure's fields are not in the order they sit in either: the
    /// first field declared inside a byte is the last one in it, so the search
    /// for what covers a bit cannot stop at the first field starting past it.
    /// See [`crate::decode::lsb_offset`].
    fn has_low_bit_first_field(&self, ty: &Ty) -> bool {
        matches!(ty.base(), Ty::Struct(s) if s.fields.iter().any(|f| {
            matches!(crate::decode::packed_int(&f.ty), Some((bits, e)) if bits % 8 != 0 && e == crate::template::Endian::Little)
        }))
    }

    /// The first child of a pointer list that starts after `bit`. What is
    /// between them belongs to no field, and saying so needs to know where the
    /// next one begins: free space inside a page sits between cells, not after
    /// all of them.
    pub(super) fn next_child_start<S: Source>(&mut self, doc: &Document<S>, path: &[usize], bit: u64) -> R<Option<u64>> {
        // The starts are in order, so the first one past the bit is a halving.
        if matches!(self.memo[path].ty, Ty::PointerList { .. } | Ty::Chain { .. } | Ty::Gather { .. }) {
            let r = self.memo[path].clone();
            let starts = self.scattered_starts(doc, path, &r)?;
            return Ok(starts.get(starts.partition_point(|(s, _)| *s <= bit)).map(|(s, _)| *s));
        }
        // A run whose count is a walk of the whole container says nothing here
        // rather than decoding a code section to bound a gap. The gap keeps the
        // wider edge the node's own extent gives it, which is what it had
        // before there was anything to narrow it with.
        let Some(n) = self.count_unless_walk(doc, path)? else { return Ok(None) };
        let mut best: Option<u64> = None;
        let mut p = path.to_vec();
        for i in 0..n as usize {
            p.push(i);
            let placed = self.resolve(doc, &p).map(|()| self.memo[&p].offset);
            p.pop();
            match placed {
                Ok(off) if off > bit => best = Some(best.map_or(off, |b: u64| b.min(off))),
                Ok(_) => {}
                Err(e) if e.interrupted() => return Err(e),
                Err(_) => {}
            }
        }
        Ok(best)
    }

    /// Where the child of `path` that begins last at or before `bit` ends, if
    /// it ends at or before `bit`. None when no child begins by then, or when
    /// the one that does runs past `bit`, which means `bit` is inside it.
    pub(super) fn prev_child_end<S: Source>(&mut self, doc: &Document<S>, path: &[usize], bit: u64) -> R<Option<u64>> {
        let mut p = path.to_vec();
        let last: Option<usize> = if matches!(self.memo[path].ty, Ty::PointerList { .. } | Ty::Chain { .. } | Ty::Gather { .. }) {
            let r = self.memo[path].clone();
            let starts = self.scattered_starts(doc, path, &r)?;
            let n = starts.partition_point(|(s, _)| *s <= bit);
            starts[..n].iter().max_by_key(|(s, _)| *s).map(|(_, i)| *i)
        } else {
            // A run whose count is a walk of its container is asked where the
            // bit is instead, which walks no further than the bit. The walk
            // leaves behind where the element before it ended, which is
            // exactly what this wanted: the slack at the end of a run of
            // records begins where the last whole record stopped, not where
            // the run did.
            let Some(n) = self.count_unless_walk(doc, path)? else {
                return match self.child_covering(doc, path, u64::MAX, bit) {
                    // Inside a child, so nothing ends before the bit.
                    Ok(Some(_)) => Ok(None),
                    Err(e) if e.interrupted() => Err(e),
                    _ => Ok(self.list(path).walk_at.map(|(_, at)| at).filter(|at| *at <= bit)),
                };
            };
            let mut best: Option<(u64, usize)> = None;
            for i in 0..n as usize {
                p.push(i);
                let placed = self.resolve(doc, &p).map(|()| self.memo[&p].offset);
                p.pop();
                match placed {
                    Ok(off) if off <= bit && best.map_or(true, |(b, _)| off >= b) => best = Some((off, i)),
                    Ok(_) => {}
                    Err(e) if e.interrupted() => return Err(e),
                    Err(_) => {}
                }
            }
            best.map(|(_, i)| i)
        };
        let Some(i) = last else { return Ok(None) };
        p.push(i);
        self.resolve(doc, &p)?;
        let end = self.memo[&p].offset + self.size_of(doc, &p)?;
        Ok((end <= bit).then_some(end))
    }
}

/// What [`Evaluator::child_covers`] found out about one child.
enum Cover {
    Yes,
    No,
    /// Starts after the bit, among children in the order they sit in.
    Past,
}

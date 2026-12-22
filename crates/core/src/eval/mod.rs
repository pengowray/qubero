//! Lazy template evaluation over a document.
//!
//! Nodes are addressed by path (child indices from the root). Offsets and sizes
//! are memoised per path and thrown away when the document changes. A read that
//! touches an unloaded chunk yields `EvalError::Pending` rather than a value, so
//! zero-filled bytes can never be mistaken for data.

use crate::bits::bytes_for;
use crate::codec::Refusal;
use crate::decode::{be_int, f8_to_f64, f80_to_f64, fixed_bits, gather_lsb, ibm32_to_f64, low_bit_first, lsb_offset, lsb_packed, mirror_in_byte, narrow_bf16, narrow_f16, narrow_f32, read_int, read_sign_magnitude, read_uint};
use crate::document::Document;
use crate::encode;
use crate::json;
use crate::codec::tracekind::TraceKind;
use crate::machinery;
use crate::source::{Missing, Source};
use crate::template::{Anchor, Encoding, Expr, JsonSchema, Packing, StrLen, Tag, TaggedRef, Template, TracedPart, Ty, Until};
use crate::text::{self, Settled};

mod again;
mod cells;
mod census;
mod check;
mod colour;
mod copies;
mod deduced;
mod entryof;
mod diagram;
mod directory;
mod explain;
mod gather;
mod go;
mod graph;
mod held;
mod insnrun;
mod jpegscan;
mod jsontree;
mod kinds;
mod ledger;
mod listing;
mod memo;
mod origin;
mod picklecells;
mod pickleframe;
mod pickleobjects;
mod picklenames;
mod pickleparts;
mod raster;
mod picklesaid;
mod picklesummary;
mod picklestd;
mod pickletorch;
pub(crate) use pickletorch::element_ty;
mod pickletree;
mod placed;
mod problem;
mod profile;
mod expr;
mod extent;
mod read;
mod readas;
mod relate;
mod schema;
mod shape;
mod shortpath;
mod size;
mod space;
mod stitch;
mod survey;
mod tab;
mod table;
mod textnum;
mod time;
mod traced;
mod unread;
mod valid;
mod walk;
mod watch;

#[cfg(test)]
mod tests;

pub use census::{BoxCount, Census, CensusState, CensusWalk, RowCount};
pub use diagram::{diagram, diagram_with, BoxKind, CaseGroup, Diagram, DiagramEdge, DiagramOpen, Row, SwitchForm, SwitchInfo, TypeBox, BOX_CAP, FOCUS_CASES, SMALL_SWITCH};
pub use explain::{Explain, FlagBit, GribPlace, GribValue};
pub use graph::{kind_of, value_kind, Graph, GraphEdge, GraphNode, NO_PARENT};
pub use held::{Held, HeldSource};
pub use space::{Holed, Joined, JoinedRun, PartNote, SingleRun, Space, SpaceId, SpaceSource, View};
pub use tab::{BytesOf, Tab};
pub use jpegscan::{JpegBitTotals, JpegBlockCost, JpegBlockTrace, JpegChannel, JpegCode, JpegScanMap};
pub use stitch::{JoinFacts, PartHit};
pub use cells::{Cell, LinePiece};
pub use picklecells::{CellAt, FrameCell};
pub use copies::{Copied, CopyLink, CopyState};
pub use check::{Blanked, CheckInfo, Verdict};
pub use valid::ValidVerdict;
pub use table::{TableFactInfo, TableShapeInfo};
pub use time::{leap_seconds, Moment, TimeInfo, TimeNote, FIRST_SECOND, LAST_SECOND};
pub(crate) use listing::grouped;
pub use kinds::{KindTotal, KindTotals, KindWalk};
pub use profile::{template_profile, ChoiceUse, Profile, ProfileFacts, ProfileRow};
pub use ledger::{Ledger, LedgerRow};
pub use extent::{ExtentAudit, ExtentCheck};
pub use directory::{Directories, Directory, DirectoryEntry, DirectoryTarget};
pub use survey::ReportWalk;
pub use listing::{magic_reading, unset_reading, Span, SpanElement, SpanPart, SpanPointer, SpanWorth, SpanUnread};
pub use readas::{NotText, ReadAs};
pub use textnum::{NumbersWithText, TextInNumbers, TextRun, TEXT_MIN_CHARS};
pub use relate::write_expr;
pub use schema::Descriptions;

/// A bounded walk over variable-size array elements that has enough samples to
/// project the array's eventual extent. This is deliberately a projection,
/// not a node: the exact node remains unavailable until the walk finishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtentEstimate {
    pub path: Vec<usize>,
    pub measured_items: u64,
    pub total_items: u64,
    pub measured_bits: u64,
    pub estimated_bits: u64,
}
pub use origin::{Origin, Role};
pub use placed::PlacedWalk;
pub use relate::Relation;
pub use shape::{Placed, Shape, Sizing};

#[derive(Debug, Clone, PartialEq)]
pub enum EvalError {
    Pending(Vec<Missing>),
    /// The work allowed for one go ran out before this could be worked out.
    /// Asking again carries on from where it stopped. `reached_bits` is how far
    /// into the file the reading has got, which is what someone watching it
    /// wants to know.
    Busy { reached_bits: u64 },
    Failed(String),
}

impl EvalError {
    /// The work is not finished rather than not possible: bytes are on their
    /// way, or the time allowed for one go ran out. Either way the answer is to
    /// ask again, and neither means the field is wrong.
    pub fn interrupted(&self) -> bool {
        matches!(self, EvalError::Pending(_) | EvalError::Busy { .. })
    }
}

pub type R<T> = Result<T, EvalError>;

/// How far the pass unpacking a deflate, zlib, gzip or zstd stream has got,
/// for a stream large enough that the pass takes more than one go. The pass reads
/// the compressed run once from front to back, so `read_bits` of `run_bits`
/// is how much of it is done. The pass that lays out an xz stream reads its
/// footer and index first and then its block headers from front to back:
/// `read_bits` is where the last block header it read starts, and nothing is
/// unpacked.
///
/// The walk that finds where a gzip member's deflate stream ends is reported
/// the same way while it is under way. Its `run_bits` are the bytes it
/// measures, from the start of the run to the end of the file or 64 MiB on,
/// and `unpacked_bytes` the output it has counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unpacking {
    /// Where the compressed run is: the space it is a field of, 0 for the
    /// file, and the bit it starts at there.
    pub run_space: u32,
    pub run_offset_bits: u64,
    pub read_bits: u64,
    pub run_bits: u64,
    /// The bytes it has come to so far.
    pub unpacked_bytes: u64,
}

impl Unpacking {
    /// The pass over the run at `key`, as far as `p` says it has got.
    pub(crate) fn of((run_space, run_offset_bits, _): space::RunKey, p: crate::codec::lazy::Progress) -> Unpacking {
        Unpacking { run_space, run_offset_bits, read_bits: p.read_bits, run_bits: p.run_bits, unpacked_bytes: p.unpacked }
    }
}

fn fail<T>(msg: impl Into<String>) -> R<T> {
    Err(EvalError::Failed(msg.into()))
}

/// Why a run of bytes sized by [`Expr::PadTo`] is there, for a field nobody
/// wrote prose for. Padding is the one kind of field a reader meets in every
/// other format and is told nothing about, and its size expression already
/// says all there is to say: what it pads and to what boundary. A field of no
/// bytes is the case that puzzles most, so that one says why there are none,
/// but only when the size is the padding itself and not the padding cut short
/// by the end of the file.
fn padding_doc(ty: &Ty, size_bits: u64) -> Option<String> {
    let Ty::Bytes(len) = ty.base() else { return None };
    let (pad, whole) = match len {
        Expr::PadTo { .. } => (len, true),
        Expr::Min(a, _) if matches!(**a, Expr::PadTo { .. }) => (&**a, false),
        _ => return None,
    };
    let Expr::PadTo { n, align } = pad else { return None };
    let what = match &**n {
        Expr::SizeOf(name) => name.to_string(),
        _ => "the data before it".to_string(),
    };
    let mut text = format!("Alignment padding: pads {what} to a {align}-byte boundary.");
    if whole && size_bits == 0 {
        text.push_str(&format!(" 0 bytes here because {what} already ends on one."));
    }
    Some(text)
}

/// What a stream comes to when it is opened as a document of its own: its
/// bytes, the trace of how they were made, what made them, what it declared
/// they hold, and where the run it came from is: each run, for a stream joined
/// from several, or the one.
struct Unpacked {
    source: space::SpaceSource,
    trace: crate::codec::Trace,
    codec: crate::codec::Codec,
    inner: Ty,
    runs: Vec<JoinedRun>,
    run: Option<space::SingleRun>,
    /// What the file the stream holds is called, worked out before it was
    /// unpacked. See [`Evaluator::held_name`].
    name: Option<Held>,
}

/// Whether a stream's declared contents say nothing about what they are.
///
/// A template that says a run unpacks into bytes, or into a wrapper holding
/// one field of bytes or of text, has no opinion worth keeping: the bytes
/// themselves know better, and a gzip of a tar should open as a tar. A
/// template that says anything else is believed.
fn says_only_bytes(ty: &Ty) -> bool {
    match ty {
        Ty::Bytes(_) | Ty::Str { .. } => true,
        Ty::Sized { inner, .. } | Ty::SizedBits { inner, .. } | Ty::When { inner, .. } => says_only_bytes(inner),
        // A piece of something longer is bytes whatever it looks like the
        // front of. See [`StructDef::cut`](crate::template::StructDef::cut).
        Ty::Struct(s) if s.cut => false,
        Ty::Struct(s) => s.fields.len() == 1 && says_only_bytes(&s.fields[0].ty),
        _ => false,
    }
}

/// How far down a node may be before reading it is refused, counted in path
/// components. Components, not levels of the format: one level of CBOR is two
/// of these, one level of bencode about six, so this is thirty of the first
/// and ten of the second: deeper than a file means anything by, and nowhere
/// near what one can be made to say.
///
/// Measured rather than picked, in a debug build, whose frames are several
/// times a release build's. A megabyte of stack, which is what a thread on
/// Windows starts with and half what the web build gives wasm, carries about
/// 280 components of a run that stops on what it reads (how bencode nests)
/// and about 390 of a list of lists. So this is under half of the smaller of
/// those, on the smallest stack any of it runs on, and there is several times
/// the room in the build that ships.
///
/// Per component, not per level: the two shapes are much further apart per
/// level than they are here, because a level of the first is four or five
/// components and a level of the second is two.
///
/// This is also the ceiling on `no_ring`'s `DEEPEST`, which it will now never
/// reach: following a pointer adds components too, so a chain of them stops
/// here first. Real nesting stops at three.
///
/// `cargo run --example stack_probe -- <levels> <array|repeat> <MiB>` is where
/// these numbers come from, and is how to take them again after a change.
const DEEPEST_PATH: usize = 128;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    UInt(u128),
    Int(i128),
    Float(f64),
    Bytes { len: u64, preview: Vec<u8> },
    Str(String),
    /// The bytes a format fixes, and whether the file has them. The bytes
    /// are kept so the value can be read rather than only judged: a
    /// signature is a name as often as it is a number. `expected` is what the
    /// template asked for, carried along so that a file which does not have
    /// it can be told what it was, which is the whole of what a reader wants
    /// from a signature that is wrong.
    Magic { ok: bool, bytes: Vec<u8>, expected: Vec<u8> },
    Composite { count: u64 },
    /// A named integer. `name` is None when the file holds a value the enum
    /// does not list. `hex` is how the number should be shown.
    Enum { raw: i128, name: Option<String>, hex: bool },
    /// A run of bytes whose first few have not arrived yet. The field's place
    /// and length are known; only what it holds is still coming.
    Unread { len: u64 },
    /// A slot holding the value its format writes to mean nobody filled it in.
    /// The number is kept rather than thrown away: it is what the bytes say,
    /// it is what an expression reading this field gets, and a reader who
    /// wants to see -12345 can still be shown it. `name` is the format's word
    /// for the value when the template gives one, and the value reads as that
    /// word; see [`unset_reading`]. See [`crate::template::Ty::Nullable`].
    Unset { value: Box<Value>, name: Option<std::sync::Arc<str>> },
    /// An integer read as independent bits. `set` names the bits that are on,
    /// in bit order; `unnamed` counts the bits that are on and have no name,
    /// which is worth saying rather than hiding.
    Flags { raw: u128, set: Vec<String>, unnamed: u32 },
}

impl Value {
    pub fn as_int(&self) -> Option<i128> {
        match self {
            Value::UInt(v) => i128::try_from(*v).ok(),
            Value::Int(v) => Some(*v),
            Value::Composite { count } => Some(*count as i128),
            Value::Enum { raw, .. } => Some(*raw),
            Value::Flags { raw, .. } => i128::try_from(*raw).ok(),
            // An unset slot is still the number the file holds. A count that
            // nobody filled in is -12345, and the clamp in front of it is
            // there to deal with exactly that.
            Value::Unset { value, .. } => value.as_int(),
            // Short text/byte fields used in expressions are their bytes as a
            // big-endian number, so a switch can key on e.g. "IHDR".
            Value::Bytes { len, preview } if *len <= 15 => Some(be_int(preview)),
            // A field whose bytes have not arrived is not a number yet.
            Value::Unread { .. } => None,
            Value::Str(s) if s.len() <= 15 => Some(be_int(s.as_bytes())),
            _ => None,
        }
    }
}

/// Who says a value is wrong, which is what decides how loudly it is marked.
/// See `docs/DESIGN-wrong-values.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// The format rules the value out: a signature that is not the one the
    /// template requires, a sum that is not the sum of the bytes it covers.
    /// A file with one of these is damaged, not the format the template
    /// thinks it is, or written by a tool that got the specification wrong.
    Invalid,
    /// Qubero has no name for the value, and the format may well allow it: an
    /// enum value with no case, flag bits nobody named, a NaN in a field whose
    /// format never said its values are finite. Not a finding, so not red.
    Undefined,
}

/// What is wrong with a value, when something is. The words are built in the
/// core so that the listing, the chip tooltip, the inspector and the value
/// table say the same thing about the same bytes. See [`problem`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub tier: Tier,
    /// One line, state first: `Does not match: expected \x89PNG`.
    pub text: String,
}

/// Where the fields of a JSON string read as a structure are.
///
/// In the tree such a string holds one decoded run, which holds the structure,
/// which holds the fields, and all three have the member's name. A view draws
/// the three as one row that opens onto the fields. [`Evaluator::node`] and
/// [`Evaluator::children`] answer for the tree as it is, where child `i` of a
/// node is at the node's path and then `i`; [`Tab::node`] and
/// [`Tab::children`], which every view reads through, answer with the fields
/// in place of the run. The fields keep the paths they have in the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldedFields {
    /// The structure's path. The run is one step above it.
    pub path: Vec<usize>,
    pub count: u64,
    /// What one of them is called, for counting them, where the format has a
    /// word for it.
    pub unit: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NodeInfo {
    pub path: Vec<usize>,
    pub name: String,
    pub type_name: String,
    pub offset_bits: u64,
    pub size_bits: u64,
    /// True when `offset_bits` and `size_bits` count each byte's bits from
    /// the bottom rather than the top: a number read low bit first, a node
    /// holding them that starts or ends partway through a byte, or a code a
    /// decoder read from a stream that fills its bytes from the low bit. Whole
    /// bytes are the same either way; in a byte the field covers part of, its
    /// bits are that many from the bottom, so a field running into the next
    /// byte covers the top of one byte and the bottom of the next.
    pub lsb_first: bool,
    pub value: Value,
    pub child_count: u64,
    /// True for structs, arrays and repeats.
    pub composite: bool,
    /// Where the fields a view lists under this node are, when they are not
    /// its own children: a JSON string of hex digits read as a structure. None
    /// for every other node. See [`FoldedFields`].
    pub fields_at: Option<FoldedFields>,
    /// True when the children are the elements of a list: all declared as one
    /// type and named by their index. That is an array, a repeat, and the
    /// three lists whose elements are placed rather than laid end to end: by a
    /// table of offsets, by a chain of links, and by a descriptor each.
    ///
    /// A view that wants to know whether a node is a list asks this rather
    /// than the type column, which writes the five of them four ways.
    ///
    /// Said of the type the file took, so a switch whose case is an array is
    /// a list here. Not a list: a pointer (one child, named for the pointer),
    /// a stream (one thing inside), a decoder's blocks and codes (each named
    /// for what it is), and a JSON array, whose elements are values of any
    /// shape and are named by their keys the way an object's are.
    pub list: bool,
    /// True when `write` accepts text for this field.
    pub editable: bool,
    /// What an editor should start from, where that is not the value read back
    /// as text. A JSON number is the digits the file wrote: reading `1.5e10`
    /// as a number and writing the number back would leave `15000000000` in a
    /// file nobody meant to reformat, and `1.0` would become `1`.
    pub edit_text: Option<String>,
    /// How many bytes of the field the value occupies. Same as the field's size
    /// except for padded and terminated text, where the padding and the
    /// terminator are the format's business, not the value's.
    pub value_bytes: u64,
    /// Where the value starts, which is past a byte-order mark if there is one.
    pub value_offset_bits: u64,
    /// Where the bytes were read, for a field written in one place and read in
    /// another: an offset in a header and the record at the far end of it.
    /// None for every field that is where it is written, which is nearly all
    /// of them.
    ///
    /// Apart from `value_offset_bits`, which is the same address here but is
    /// also where a value starts past a byte-order mark or a field's framing.
    /// A view saying "read at" wants the one fact and not the three.
    pub read_at: Option<u64>,
    /// How the encoding was settled when the template did not say outright, or
    /// that the bytes do not fit the encoding the template named.
    pub read_as: Option<String>,
    /// What one child of this list is called, for counting them: `value` for a
    /// run of numbers, whatever the format calls them for a run it has a word
    /// for, and nothing at all when the honest answer is `item`.
    pub unit: Option<String>,
    /// The sibling whose length, count, type or position this field settles,
    /// as an index among the parent's children. This is the fact behind
    /// folding a structure's machinery away: what a field is machinery *for*.
    /// Whether it is folded is the view's to decide, since that depends on
    /// where the two of them end up on screen. See [`crate::machinery`].
    pub consumed_by: Option<usize>,
    /// True when the template uses this field's value as a position in the
    /// file: where an `At` reads, where a chain starts and the `next` in each
    /// of its records, the offsets a pointer list or a gather reads, each
    /// element of a table of offsets. A view writes such a value in the base
    /// its addresses are in. See [`crate::machinery::Positions`].
    pub locates: bool,
    /// True when this node's own bytes include punctuation its children do not
    /// account for: the braces of a JSON object, the brackets of an array. The
    /// children of such a node tile what is between them and nothing else, so
    /// what is left over is the node's own syntax rather than bytes nothing
    /// describes, and a listing should not call it unmapped.
    pub framed: bool,
    /// Which address space the offsets above are counted in. 0 is the file,
    /// which is what all but a decoded stream's contents are. See
    /// [`crate::template::Ty::Decoded`].
    pub space: u32,
    /// For a `Decoded` field whose stream would not open: which of the three
    /// ways it would not, as [`crate::codec::Refusal::as_str`] words it. None
    /// for every other field, and for a stream that opened.
    pub refused: Option<String>,
    /// True for a compressed run: the field is a stream, and what it holds is
    /// read over the bytes it comes to rather than over the file. A run that
    /// opened can be opened as a document of its own; see [`crate::eval::spaces`].
    pub decoded: bool,
    /// For a `Decoded` field, what its codec does to the bytes: compression,
    /// encoding, scrambling and so on. None for every other field.
    pub codec_kind: Option<crate::codec::CodecKind>,
    /// For a node a decoder's trace laid down, what sort of node it is apart
    /// from the values in its name: `deflate.literal`, `jpegscan.mcu`. None
    /// for every node a template declared, and for the nodes of a codec that
    /// does not name its kinds yet. See [`crate::codec::tracekind`].
    pub trace_kind: Option<TraceKind>,
    /// True for the first node inside a space: the one thing a `Decoded` field
    /// holds, whose parent is the stream. There is exactly one per space and it
    /// is always drawn, which the stream itself is not: a template may fold the
    /// `Decoded` field away and show only its contents. So this, rather than
    /// `decoded`, is where a listing hangs Open unpacked, and the stream it
    /// opens is this node's parent.
    pub space_root: bool,
    /// True for a field read inside a stream joined from several runs, whose
    /// offsets count from the front of the joined stream: see
    /// [`crate::template::Ty::Stitched`]. A view saying what an address counts
    /// from says "joined" rather than "unpacked" for these, since a PDB page
    /// was never packed, and asks [`Evaluator::part_of`] which run a byte is
    /// kept in.
    pub joined: bool,
    /// What the template says about this field regardless of the shapes:
    /// `Some(true)` for machinery, `Some(false)` for payload, `None` when it
    /// has no opinion.
    pub machinery: Option<bool>,
    /// True when the template says this field is a second reading of bytes
    /// another field describes, which is the field the hex view names them by.
    /// See [`crate::template::Field::aside`].
    pub aside: bool,
    /// True when the template says a listing shows this field shut when it
    /// first draws it. See `StructDef::shut`.
    pub arrives_shut: bool,
    /// Which of this structure's fields, by index, the template says a view
    /// offers to open wherever the cursor is: a joined stream with no bytes
    /// of its own in the file. Empty for nearly every node. See
    /// `StructDef::open_anywhere`.
    pub open_anywhere: Vec<usize>,
    /// True when this field is only its parent's contents: a name that says
    /// nothing the parent has not already said. A ZIP entry is a signature and
    /// a `body`, and a view that gives `body` a heading of its own has spent a
    /// level of structure on the word "body". See `StructDef::contents`.
    pub contents: bool,
    /// True when the template said this structure is one row rather than one
    /// row per field. A view that draws headings has no other way to know that
    /// a structure is a value with parts rather than a part of the file.
    /// See `StructDef::inline`.
    pub inline: bool,
    /// True when the file did not write this field at all: the condition on a
    /// [`crate::template::Ty::When`] came to nothing.
    ///
    /// Apart from a size of zero, which several other things are: a run of no
    /// bytes the format wrote a length of zero for, a computed field, a
    /// pointer. Those are fields the file has. This one is not there, and the
    /// difference is what a reader counting a record's fields is looking at.
    pub absent: bool,
    /// What the format's own description says this field is, when the template
    /// carries it. See [`crate::template::Field::doc`].
    ///
    /// The field's own prose, and where it has none, the prose on the
    /// structure it is: a Kaitai type's `doc` describes the record and a
    /// field's describes one thing in it, and a field whose type is that
    /// record is described by both. Never an enum value's prose, which
    /// describes the number the field happens to hold rather than the field,
    /// and belongs beside that value in a list of them.
    pub doc: Option<String>,
    /// What a structure of a few fields reads as on one line, which is the
    /// same reading the annotation column puts beside the bytes: a length and
    /// the string it sizes read as the string, and an offset and the value it
    /// places read as `@0x9e4 · 2003:07:19 13:30:49`.
    ///
    /// None for a leaf, which reads as its own value, for a list, whose
    /// elements are a table rather than a line, and for a structure of more
    /// fields than a line can hold. A panel with one line to spend on a
    /// structure shows this before it falls back to counting the fields.
    pub line: Option<String>,
    /// True when the format says which fields that line is made of, as a
    /// Parquet column chunk names its unit and description. Any other
    /// structure of a few fields reads as all of them in order, which says
    /// less than the fields themselves where a view already shows each one.
    pub line_declared: bool,
    /// What is wrong with this field's value, when something is. None for the
    /// overwhelming majority of fields, which hold what their format allows.
    pub problem: Option<Problem>,
    /// How many descendants carry a problem: invalid first, then undefined.
    /// Zero on a leaf.
    ///
    /// Counted over the children the core has already read, never by reading
    /// more: a collapsed run of 40,000 records has had a handful read, so this
    /// is a count so far and the row that draws it says so. The count becomes
    /// exact when the run is opened. No view triggers a walk of the file to
    /// complete one.
    pub problems_within: (u32, u32),
    /// Which field should hold the same bytes as this one and does not, in
    /// words: `sak is 0x08 here, but 0x18 in the JSON (Card.SAK)`. Not a
    /// problem with the value, and not in either count above. See `eval/copies.rs`.
    pub copy_differs: Option<String>,
    /// True when the template says this field reads as a table: a run of
    /// samples with the channels interleaved, a list of records. What the
    /// table is made of is [`Evaluator::table_shape`]; this is the one bit a
    /// view needs to know whether to offer it. See
    /// [`crate::template::TableShape`].
    pub table: bool,
    /// The colour this structure says it is, as CSS writes one: `#dccd80`, or
    /// `#dccd8080` with an alpha. None for every structure that is not a
    /// colour, and for one whose samples cannot be read as one. See
    /// [`crate::template::Colour`].
    pub colour: Option<String>,
    /// What the file this field holds is called, for a field the template
    /// says holds a whole file: a ZIP entry's data, a tar entry's, what a
    /// gzip unpacks to. None for every other field. A stream and the pointer
    /// to it both carry it. See [`Evaluator::held_name`].
    pub held: Option<Held>,
    /// Which of the field's bytes cannot be read, for a field that has no
    /// value because of them, as [`Evaluator::row`] gives it. A JSON string
    /// that folds into one row has it for the value its digits stand for, and
    /// shows the digits there are. None for a structure with such a field.
    pub unread: Option<SpanUnread>,
}

/// What an expression reads of a field. See [`Evaluator::value_of`].
pub(super) struct FieldValue {
    pub(super) value: Value,
    pub(super) size_bits: u64,
    /// True when the file did not write the field. See [`NodeInfo::absent`].
    pub(super) absent: bool,
}

/// Bits to write, and where. Produced by `Evaluator::prepare_write`.
#[derive(Debug, Clone, PartialEq)]
pub struct Write {
    pub offset_bits: u64,
    /// MSB-first packed, `n_bits` long.
    pub data: Vec<u8>,
    pub n_bits: u64,
    /// How many bits at `offset_bits` this replaces. The same as `n_bits` for
    /// every fixed-width field, which is all of them bar a JSON scalar: a
    /// shorter or longer literal takes the place of the old one and everything
    /// after it moves, so the caller splices rather than overwrites.
    pub old_bits: u64,
}

/// Where a text field's value sits inside it, and what its bytes mean.
struct StrSpan {
    /// Bytes before the value: a byte-order mark, or none.
    start: u64,
    /// Bytes of value, before any padding or terminator.
    len: u64,
    settled: Settled,
    /// The padding holds something other than padding.
    dirty: bool,
    /// How the encoding was decided, when the template did not say outright.
    note: Option<String>,
}

/// What a list has learned about itself as it is walked. This is kept apart
/// from `Resolved` because resolving a child clones its parent, and a list
/// that has been walked a million elements holds a thousand checkpoints:
/// cloning those per child is what turns reading a long list into a crawl.
#[derive(Debug, Default, Clone)]
struct ListState {
    /// For `Repeat`: how many elements the walk has reached, where the last
    /// of them ends, and whether the walk reached its terminating
    /// condition. A count and one offset rather than one offset per
    /// element, since a repeat can run to millions of them.
    repeat_len: usize,
    repeat_end: Option<u64>,
    repeat_done: bool,
    /// Why the walk stopped short of the end of its room, when it did: the
    /// element after the last one could not be read. The elements before it
    /// stand, and what is left is a gap that says this. A run that ends where
    /// its room ends, or on its terminating condition, has none.
    repeat_trouble: Option<String>,
    /// How far a walk over this list has got: an element index and where it
    /// starts. Walking on from here is what keeps reading a list in order
    /// one step per element rather than one walk per element.
    walk_at: Option<(usize, u64)>,
    /// An array's declared count. Repeats do not know theirs until they finish,
    /// so only arrays can project a total extent while being walked.
    expected_count: Option<u64>,
    /// The offset of every thousandth element of a long list, so one can be
    /// reached without walking from the start. See `walk.rs`.
    checkpoints: Vec<(usize, u64)>,
    /// For `PointerList` with `to_next`: every child's start, sorted, worked
    /// out once so each child can find the one after it without a walk.
    /// Where each child of a pointer list starts, in order of where rather
    /// than in order of which, with the child it belongs to. Sorted, so the
    /// child covering a bit is a halving rather than a walk through all of them.
    pointer_starts: Option<Vec<(u64, usize)>>,
    /// For `Chain`: where each element found so far starts, in the order the
    /// pointers were followed, and whether the walk reached its end. A chain
    /// cannot say how long it is without being walked, and element `n` is
    /// found by reading element `n - 1`, so the walk is kept here and carried
    /// on rather than started again per element.
    chain_starts: Vec<u64>,
    chain_done: bool,
    /// For `Chain`, by the same index as `chain_starts`: the furthest bit that
    /// anything read to find the element reaches, counting what was read to
    /// find every element before it. The link that placed an element is in
    /// the element before, wherever that is, so an overwrite judges the
    /// element by this rather than by where the element itself is. See
    /// `Memo::forget_after`.
    chain_reach: Vec<u64>,
    /// The same for what ended the walk, once `chain_done` says it has.
    chain_end_reach: u64,
    /// For `Gather`: what its walk has found and where the walk stands. Boxed
    /// because every other list leaves it empty, and a list state is kept for
    /// every list anything has been learned about.
    gather: Option<Box<GatherState>>,
    /// For `Stitched`: the walk to its parts and what it has found, until the
    /// walk is over and the parts become a space. Boxed for the reason
    /// `gather` is.
    stitch: Option<Box<stitch::StitchWalk>>,
    /// For `Raster`: where its passes and rows are, worked out once from its
    /// expressions, since every pixel placed asks.
    raster: Option<std::sync::Arc<crate::codec::scanlines::Geometry>>,
    /// For a run whose room was stretched to take in an element that overran
    /// it: the room it had before each stretch, `(limit, declared_size)`, the
    /// first one being what the template gave it. An edit to an element that
    /// overran puts back the room from before it. See `stretch_to`.
    stretched: Vec<(u64, Option<u64>)>,
    /// Children `0..seq_end` are resolved and sized, so child `seq_end` can
    /// be placed without walking back. Keeps sibling resolution iterative.
    seq_end: usize,
}

/// What the walk of a [`Ty::Gather`] has found, and where it has got to.
///
/// A gather cannot say how many children it has without walking to every
/// record, and a child's type may ask its record a question long after the
/// walk has moved on. So both are kept: where each child starts, and the path
/// of the record that placed it. A path per child rather than the design's
/// one index per fanning step: `Placer`, the origins and the relations all
/// want the record itself, re-walking the steps to find it again would put a
/// search back into every one of those, and the formats that have one of
/// these hold hundreds or thousands of records, not millions.
#[derive(Debug, Default, Clone)]
struct GatherState {
    /// Where each child starts, in the order the walk found its record.
    starts: Vec<u64>,
    /// The record that placed each child, by the same index.
    records: Vec<Vec<usize>>,
    /// How far the walk had read when it placed each child, by the same
    /// index: `walk.reach` at that moment. Every record before a child's own
    /// decides which child it is, so this counts all of them.
    reaches: Vec<u64>,
    walk: Walk,
    done: bool,
    /// Every start with its child, sorted by where, once the walk is done:
    /// what the search for the child under a bit halves. Shared, because that
    /// search is made for every row of every screen.
    sorted: Option<std::sync::Arc<Vec<(u64, usize)>>>,
}

/// Where a walk down a run of [`crate::template::Step`]s stands, for the two
/// types that take one: a gather walking to its records and a stitched stream
/// walking to its parts.
#[derive(Debug, Default, Clone)]
struct Walk {
    /// The walk's own stack: one frame per step taken, holding the node the
    /// step is taken from and the candidate it stands on. Kept rather than
    /// rebuilt, so that a go that runs out part way through carries on from
    /// the record it stopped at, and a go that comes back to a list it has
    /// finished pays nothing to be told so.
    frames: Vec<GatherFrame>,
    /// Whether the frames have been set up. The walk is over when they have
    /// been and are empty again.
    started: bool,
    /// The furthest bit anything the walk has read so far reaches: each
    /// record it stood on, and what said a step had nothing more to stand on.
    /// An overwrite before this may have changed what the walk would find.
    reach: u64,
}

/// One step of a gather's walk that is under way: the node it was taken from,
/// and which of that node's children it stands on.
#[derive(Debug, Clone)]
struct GatherFrame {
    node: Vec<usize>,
    next: usize,
    /// For a [`crate::template::Step::Deep`], which of its landings the step
    /// stood on last and where that was. A search at any depth has no child
    /// index to count by, so it carries on from the place instead.
    last: Option<(usize, Vec<usize>)>,
}

/// What to call a node: the name of the field it is, or where it sits in the
/// list it belongs to. An index is kept as a number and spelled `[7]` only
/// when something asks for it, because placing a million elements would
/// otherwise spell a million names that nobody reads.
#[derive(Debug, Clone)]
enum Name {
    Field(std::sync::Arc<str>),
    Index(usize),
}

impl Name {
    fn text(&self) -> String {
        match self {
            Name::Field(s) => s.to_string(),
            Name::Index(i) => format!("[{i}]"),
        }
    }
}

/// Whether the node `r`, `size` bits long, counts each byte's bits from the
/// bottom: a number read low bit first, or a node holding them whose ends are
/// not on byte boundaries. A bit asked about from the top of its byte, as the
/// cursor is, is turned round with [`mirror_in_byte`] before it is compared
/// with such a node's offset.
fn from_bottom(r: &Resolved, size: u64) -> bool {
    r.lsb || ((r.offset % 8 != 0 || (r.offset + size) % 8 != 0) && crate::decode::packs_low_bit_first(&r.ty, 3))
}

#[derive(Debug, Clone)]
struct Resolved {
    name: Name,
    /// Effective type after unwrapping `Sized` and `Switch`.
    ty: Ty,
    /// Where the field starts, as the count of bits laid down before it.
    offset: u64,
    /// Whether this is a number read low bit first, whose `offset` and size
    /// count each byte's bits from the bottom. See
    /// [`crate::decode::low_bit_first`].
    lsb: bool,
    /// Exclusive bit limit this node may not read past.
    limit: u64,
    /// Size fixed by an enclosing `Sized`, if any.
    declared_size: Option<u64>,
    /// How that size was arrived at: a number the template wrote down, an
    /// expression that read the file, or whatever room was left. Kept here
    /// because this is the only place that sees the expression: the walk down
    /// the declaration passes switches, and by the time a panel asks, which
    /// case was taken is settled and the `Sized` inside it is out of reach.
    /// See [`shape::Sizing`].
    sized_how: Option<shape::Sizing>,
    /// True when a [`Ty::Origin`] was unwrapped to reach this type, so the
    /// offsets under it count from here. See [`Anchor::Origin`].
    origin: bool,
    size: Option<u64>,
    /// A computed field's value, once worked out. Element `n` of a list asks
    /// element `n - 1` for its value, so without this a track of ten thousand
    /// events is ten thousand deep rather than one.
    computed: Option<Computed>,
    /// Which address space `offset` and `limit` are bits of. 0 is the file.
    space: u32,
    /// The bits of this field its value proper occupies, when that is less
    /// than the field: `(offset, size)` in bits. A JSON member's field is the
    /// key, the colon, the value and the comma after it, so that the members
    /// of an object tile it with nothing falling between them; its value is
    /// the part an editor writes and a reader is shown. None for a field
    /// whose value is the whole of it, which is nearly all of them.
    payload: Option<(u64, u64)>,
    /// True for a field that is the structure's own plumbing rather than
    /// anything it holds, where nothing declared it and so
    /// [`machinery::hint`] has nothing to read. A node placed from a parse
    /// rather than from a template says so here: the instructions a Familiar
    /// Pickle Form fixed are machinery of the value they build.
    machinery: bool,
    /// True for a node whose bytes are somewhere other than after the sibling
    /// before it: it was put where something the file says, rather than laid
    /// out in order.
    ///
    /// What [`Ty::At`] says in a template, for a node a parse placed instead.
    /// A torch tensor's numbers are in another entry of the archive, and the
    /// pickle tree hands them back at that offset; a reading that laid them
    /// out after the tensor's own bytes would leave every byte in between
    /// reading as a gap. Everything that walks a node's children in file
    /// order asks this the way it asks whether the type places its own
    /// children. False for every node a template placed, which say it in
    /// their type.
    elsewhere: bool,
    /// True for a node that is a second reading of bytes another field of
    /// this file already describes, so that nothing counts them twice.
    ///
    /// What [`crate::template::Field::aside`] says about a field a template
    /// declared, for a node a parse made instead. A tensor in a legacy
    /// checkpoint reads the numbers its own storage field has already placed,
    /// and the storage is where those bytes are counted.
    aside: bool,
    /// What sort of node a decoder's trace laid down this is, for a node
    /// under a stream's `blocks` row. None for every node a template
    /// declared. See [`crate::codec::tracekind`].
    trace_kind: Option<TraceKind>,
    /// Which case of the switch this field was declared as it took, as a row
    /// of that switch's diagram box: the index of the case whose key the tag
    /// value matched, or the number of cases for the default. Recorded when the
    /// switch is resolved, since that is the one moment the value read is in
    /// hand. Asked afterwards by the type the case picked, two cases that
    /// pick the same type cannot be told apart. A case that is itself a
    /// switch adds the case it took in turn. Empty when no switch was passed
    /// on the way to this node's type.
    case: CasePath,
}

/// The cases a node took through a switch and any switches its case picked,
/// outermost first, packed into one word: four levels of sixteen bits, each
/// the case index plus one, so a node that passed no switch costs nothing.
/// A fifth level, or a case index past 65,534, is not recorded; the census
/// then falls back to working the case out from the type.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CasePath(u64);

impl CasePath {
    pub(crate) const NONE: CasePath = CasePath(0);

    fn push(&mut self, case: usize) {
        let depth = self.len();
        if depth >= 4 || case >= 0xffff {
            // Marks the path as cut short, so no deeper level is recorded
            // against the wrong switch.
            self.0 |= 0xffff << 48;
            return;
        }
        self.0 |= ((case as u64) + 1) << (depth * 16);
    }

    pub(crate) fn len(self) -> usize {
        (0..4).take_while(|&i| (self.0 >> (i * 16)) & 0xffff != 0).count()
    }

    /// The case taken at `depth`, outermost first.
    pub(crate) fn get(self, depth: usize) -> Option<usize> {
        if depth >= 4 {
            return None;
        }
        match (self.0 >> (depth * 16)) & 0xffff {
            0 | 0xffff => None,
            n => Some(n as usize - 1),
        }
    }
}

/// What a computed field came to, kept on its node: a whole number for a
/// [`Ty::Computed`], a real for a [`Ty::ComputedReal`] and text for a
/// [`Ty::ComputedText`].
///
/// One slot for all three rather than one beside another, since a node is one
/// type or the other, and [`Resolved`] is cloned for every element of every
/// list: an `Option<i128>` and an `Option<f64>` side by side would widen all of
/// them to hold a value only one kind of field ever has. Text is shared rather
/// than owned for the same reason: a clone of a node holding it is a count
/// going up, and the slot is no wider than the whole number already made it.
#[derive(Debug, Clone, PartialEq)]
enum Computed {
    Int(i128),
    Real(f64),
    Text(std::sync::Arc<str>),
}

/// Where a child sits before its type is unwrapped: what it is called, what
/// the template says it is, and the stretch of the file it may read.
struct Place {
    name: Name,
    ty: Ty,
    offset: u64,
    limit: u64,
    space: u32,
    /// See [`Resolved::machinery`]. False for every place a template made.
    machinery: bool,
    /// See [`Resolved::elsewhere`]. False for every place a template made,
    /// which says it in the type instead.
    elsewhere: bool,
    /// See [`Resolved::aside`]. False for every place a template made, which
    /// says it on the field instead.
    aside: bool,
    /// See [`Resolved::trace_kind`]. None for every place a template made.
    trace_kind: Option<TraceKind>,
}

pub struct Evaluator {
    template: Template,
    memo: memo::Memo,
    /// What each guarded walk has added to the memo, so it can drop the nodes
    /// it has moved past. One entry per walk, since a list can hold a list.
    journals: Vec<walk::WalkJournal>,
    /// What this go of reading may spend and has spent, which is the one
    /// thing here that does not outlive the answer being asked for.
    go: go::Go,
    /// Every stretch of the file a field placed somewhere other than where it
    /// was declared, so a bit outside what the root covers can still be named,
    /// and how far the walk that finds them has got. See [`placed`].
    placed: placed::Index,
    /// Reachability in the template's named-type graph, independent of bytes.
    /// Once for each [`placed::Reach`]: the file's walk in the file, the
    /// file's walk inside a stream, and a stream's own walk.
    placing_types: std::cell::OnceCell<[rustc_hash::FxHashSet<String>; 3]>,
    /// Which fields of the template's structures hold a position, and what
    /// each structure's fields are machinery for, worked out once per
    /// structure rather than at every node read. See [`machinery::Positions`].
    positions: std::cell::RefCell<machinery::Positions>,
    /// The decoded streams this reading has opened, and what each one came to.
    spaces: space::Spaces,
    /// The streams opened as documents of their own, which is what a tab is.
    /// Numbered across every level of nesting, so a stream inside a stream is
    /// a space beside its parent rather than inside it: the interface names
    /// one number and this says which one it means. A slot is taken out while
    /// something is being asked of it, which is why they are options.
    open: Vec<Option<Box<space::Space>>>,
    /// A stream [`Evaluator::open_space`] unpacked and could not open yet,
    /// because the bytes it looks at to see what they are were not loaded,
    /// kept by the space and path it was asked for until the next call for
    /// the same stream takes it. A joined stream is joined by a walk over
    /// every part, which would otherwise be made again, and a walk over
    /// more of the file than the store keeps pushes out the very bytes it
    /// waited for.
    unopened: Option<(SpaceId, Vec<usize>, Unpacked)>,
    /// The types [`Ty::Schema`] nodes were built as, by kind and key, and the
    /// builds under way. See [`schema`].
    schemas: schema::Schemas,
    /// True while [`NodeInfo::line`] is being worked out. The line is a walk
    /// through the node's own children, and that walk asks each child for its
    /// node: without this the answer for a structure would be the answer for
    /// its first child, and so on down, which is a loop rather than a reading.
    lining: bool,
    /// Every field found to have a problem so far, and how many of them sit
    /// under each ancestor. A field is counted once however often its node is
    /// asked for, and the tally is what [`NodeInfo::problems_within`] reads:
    /// an answer that costs nothing to give and never reads a byte on its own.
    /// Dropped whole whenever the memo is, since a value that is read again
    /// may not be the value it was.
    problems: problems::Tally,
    /// True while a checksum is being taken without being asked. Reading the
    /// stored sum to compare against asks for the field's own node, and that
    /// node would ask for the sum again: the same loop `lining` exists to
    /// stop. See [`Evaluator::eager_check`].
    summing: bool,
    /// What came of the checksums taken without being asked, by field: the
    /// verdict, or why there is none. See
    /// [`Evaluator::eager_check`]. Dropped with the memo, since a sum over
    /// bytes that have changed is a verdict about bytes that are gone.
    sums: rustc_hash::FxHashMap<Vec<usize>, check::Kept>,
    /// The fields compared with the ones that repeat them. Dropped with the
    /// memo, so that an edit to either side compares the two again. See
    /// [`copies`].
    copies: copies::Copies,
    /// The field a constraint is being worked out about, which is what
    /// [`Expr::This`](crate::template::Expr::This) means. Set only while
    /// [`Evaluator::valid_of`] is running an expression, and put back to what
    /// it was afterwards: a bound may name a field whose own reading asks
    /// another question, and the `this` of the outer bound has to survive it.
    this: Option<Vec<usize>>,
    /// What the document being read is called, when the caller said: the
    /// file's name, or for a stream's own reading, what the stream holds is
    /// called. See [`Evaluator::set_doc_name`].
    doc_name: Option<std::sync::Arc<str>>,
}

/// The running count of fields found wrong, kept as the file is read.
mod problems {
    use rustc_hash::{FxHashMap, FxHashSet};

    use super::Tier;

    #[derive(Default)]
    pub(super) struct Tally {
        /// The fields already counted, so a node asked for twice is not two.
        seen: FxHashSet<Vec<usize>>,
        /// Invalid and undefined descendants, by ancestor. Depth is small, so
        /// this is written on the way up and read in one lookup.
        within: FxHashMap<Vec<usize>, (u32, u32)>,
    }

    impl Tally {
        pub(super) fn note(&mut self, path: &[usize], tier: Tier) {
            if !self.seen.insert(path.to_vec()) {
                return;
            }
            for k in 0..path.len() {
                let entry = self.within.entry(path[..k].to_vec()).or_default();
                match tier {
                    Tier::Invalid => entry.0 += 1,
                    Tier::Undefined => entry.1 += 1,
                }
            }
        }

        pub(super) fn within(&self, path: &[usize]) -> (u32, u32) {
            self.within.get(path).copied().unwrap_or((0, 0))
        }

        pub(super) fn forget(&mut self) {
            self.seen.clear();
            self.within.clear();
        }
    }
}

impl Evaluator {
    pub fn new(template: Template) -> Self {
        Self {
            template,
            memo: memo::Memo::default(),
            journals: Vec::new(),
            go: go::Go::default(),
            placed: placed::Index::default(),
            placing_types: std::cell::OnceCell::new(),
            positions: std::cell::RefCell::default(),
            spaces: space::Spaces::default(),
            open: Vec::new(),
            unopened: None,
            schemas: schema::Schemas::default(),
            lining: false,
            problems: problems::Tally::default(),
            summing: false,
            sums: rustc_hash::FxHashMap::default(),
            copies: copies::Copies::default(),
            this: None,
            doc_name: None,
        }
    }

    pub fn template(&self) -> &Template {
        &self.template
    }

    /// Work in goes of `elements` at a time, handing back `EvalError::Busy` in
    /// between so the caller can draw what it has and say how far it has got.
    /// None, the default, works until the answer is ready however long that
    /// takes.
    pub fn set_slice(&mut self, elements: Option<u64>) {
        self.go.set_slice(elements);
    }

    /// Read the compressed runs opened from here on under `limits`, and hold
    /// a joined stream whole only up to `whole_cap` bytes, in place of the
    /// default limits. For tests outside this crate that reach the limits
    /// with a few megabytes, such as the wasm crate's; nothing else calls it.
    #[doc(hidden)]
    pub fn set_stream_limits(&mut self, limits: crate::codec::lazy::Limits, whole_cap: usize) {
        self.spaces.set_stream_limits(limits, whole_cap);
    }

    /// Start another go. What was worked out already is kept; only the
    /// allowance is refilled.
    pub fn begin_slice(&mut self) {
        self.go.begin();
    }

    /// Bytes wanted for previews that were answered without them, since the
    /// last `begin_slice`. Fetching these and asking again fills them in.
    pub fn wanted(&self) -> Vec<Missing> {
        self.go.wanted()
    }

    pub(super) fn want(&mut self, missing: Vec<Missing>) {
        self.go.want(missing);
    }

    /// How far into the file the reading has got, at its furthest.
    pub fn reached_bits(&self) -> u64 {
        self.go.reached_bits()
    }

    /// The most advanced unfinished variable-size array walk. Its average
    /// element extent is projected over the declared count; callers mark the
    /// result approximate until the ordinary node succeeds.
    pub fn extent_estimate(&self) -> Option<ExtentEstimate> {
        self.extent_estimate_under(&[])
    }

    /// The same among the lists under `root`, which for a stream opened as a
    /// tab are the ones inside the stream. See [`Tab`].
    pub(super) fn extent_estimate_under(&self, root: &[usize]) -> Option<ExtentEstimate> {
        self.memo
            .lists()
            .filter(|(path, _)| path.starts_with(root))
            .filter_map(|(path, state)| {
                let total = state.expected_count?;
                let (measured, at) = state.walk_at?;
                if measured == 0 || measured as u64 >= total {
                    return None;
                }
                let start = self.memo.get(path)?.offset;
                let measured_bits = at.saturating_sub(start);
                if measured_bits == 0 {
                    return None;
                }
                let estimated_bits = measured_bits
                    .saturating_mul(total)
                    .checked_div(measured as u64)?;
                Some(ExtentEstimate {
                    path: path.clone(),
                    measured_items: measured as u64,
                    total_items: total,
                    measured_bits,
                    estimated_bits,
                })
            })
            .max_by_key(|estimate| (estimate.measured_items, estimate.measured_bits))
    }

    /// Charge one element against this go's allowance, and note how far the
    /// reading has reached.
    pub(super) fn spend(&mut self, at_bits: u64) -> R<()> {
        self.go.spend(at_bits)
    }

    /// Charge `n` elements' worth of work at once. See `Go::spend_n`.
    pub(super) fn spend_n(&mut self, at_bits: u64, n: u64) -> R<()> {
        self.go.spend_n(at_bits, n)
    }

    /// Read something with one more read open, and close it again afterwards.
    ///
    /// The pair has to be kept exactly: a read left open would have the next
    /// one think the stack was further down than it is. So this is the only
    /// place that keeps it, and whatever `f` does or answers, the read is
    /// closed on the way out.
    pub(super) fn deeper<T>(&mut self, depth: usize, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        self.go.enter(depth)?;
        let out = f(self);
        self.go.leave();
        out
    }

    /// How many nodes are currently memoised. What a walk over a long list
    /// costs in memory is measured here rather than guessed at.
    pub fn memo_len(&self) -> usize {
        self.memo.len()
    }

    /// Drop what an overwrite at `bit` could have changed, and keep the rest.
    /// Call instead of `invalidate` when an edit replaced bits in place: an
    /// insertion or a deletion moves everything behind it, and needs the whole
    /// memo thrown away.
    ///
    /// Every expression a template can write looks backwards: a length, a
    /// count or a switch reads fields before the one it places, and the bytes
    /// after `bit` cannot have been what it read. So a node that ends at or
    /// before `bit` still starts where it did and is still the size it was,
    /// and what a list learned about its own first elements still holds.
    ///
    /// Three kinds of node can sit before the field that placed them. An `At`
    /// can point back at one, a chain's element is placed by the link in the
    /// element before it, and a gather's element by a record its walk
    /// reached. `Memo::forget_after` says what it keeps of each.
    ///
    /// This is what makes editing a large file bearable: a byte changed in a
    /// GGUF's weights leaves the walk over its two million metadata elements
    /// standing, where throwing everything away would do that walk again.
    pub fn invalidate_from(&mut self, bit: u64) {
        // A type built from a description the file carries is a claim about
        // the bytes of that description, which may be anywhere: ROOT keeps
        // its class descriptions at the end of the file and every object
        // before them is typed by them. An edit that could have changed one
        // leaves no node typed by it standing, and which nodes those are is
        // not written down anywhere, so everything goes.
        if self.schemas.reaches_past(bit) {
            self.invalidate();
            return;
        }
        self.journals.clear();
        // Every placement is where a resolved node turned out to be, and this
        // is about to drop some of those nodes. Coarse, like the memo's own
        // invalidation, and cheap to build again.
        self.placed.forget();
        // Only when there is something to drop: this is the path that exists
        // to keep an edit to a large file cheap, and most files hold no stream
        // at all.
        if self.spaces.any() {
            self.spaces.forget();
            self.memo.forget_decoded();
            // A space is a reading of bytes worked out from the file, so an
            // edit anywhere in the file drops every one of them. A tab over a
            // stream that is gone opens it again, which is one inflate.
            self.open.clear();
        }
        self.unopened = None;
        self.memo.forget_after(bit);
        // A value read again may not be the value it was, so the running count
        // of wrong ones starts over rather than keeping a verdict on bytes
        // that have changed. Coarse, like the memo's own invalidation: the
        // count is a count so far in any case, and it fills again as the views
        // ask for their rows. The sums taken go with it, and for a stronger
        // reason: an overwrite anywhere inside a covered run changes the
        // answer, and a checksum is written before the bytes it covers, so a
        // verdict kept from before the edit would be about the file as it was.
        self.problems.forget();
        self.sums.clear();
        self.copies.forget();
    }

    /// Drop every cached offset/size. Call after any document change that is
    /// not an overwrite, and whenever the template changes.
    pub fn invalidate(&mut self) {
        self.memo.forget();
        self.placed.forget();
        self.spaces.forget();
        self.open.clear();
        self.unopened = None;
        self.problems.forget();
        self.sums.clear();
        self.copies.forget();
        self.journals.clear();
        self.forget_schemas();
        self.go.restart();
    }

    /// What the list at `path` has learned about itself. A node that is not
    /// a list, or one nothing has been learned about yet, has learned
    /// nothing, which is what the default says.
    ///
    /// Lent rather than handed over. The walk asks this once an element, and
    /// a list it has walked a million elements into holds a thousand
    /// checkpoints: a copy an element is the crawl this type was split out of
    /// `Resolved` to avoid.
    fn list(&self, path: &[usize]) -> &ListState {
        self.memo.list(path)
    }

    fn list_mut(&mut self, path: &[usize]) -> &mut ListState {
        self.memo.list_mut(path)
    }

    /// The child of `path` that a structure calls `name`, if it has one.
    ///
    /// A reader that walks a file in the format's own terms rather than the
    /// template's needs this: the field indices of a template are its own
    /// business and change when a field is added, but a format's names do not.
    pub fn child_named<S: Source>(&mut self, doc: &Document<S>, path: &[usize], name: &str) -> R<Option<Vec<usize>>> {
        Ok(self.child_index(doc, path, name)?.map(|i| {
            let mut p = path.to_vec();
            p.push(i);
            p
        }))
    }

    /// The names of the fields of the structure at `path`, in order, or None
    /// when what is there is not a structure.
    ///
    /// For a reader finding its way by the shape of what is around it rather
    /// than by a path it already knows. `node` answers the same question and
    /// costs more than it can afford: it counts the children of a list, and a
    /// list that runs to the end of the file is counted by walking the file.
    /// This resolves the one field and reads nothing inside it.
    pub fn field_names<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Option<Vec<String>>> {
        self.resolve(doc, path)?;
        let Ty::Struct(s) = self.memo[path].ty.base() else { return Ok(None) };
        Ok(Some(s.fields.iter().map(|f| f.name.to_string()).collect()))
    }

    /// Where the one thing a pointer field holds actually sits, and how many
    /// bytes of it there are. None for every field that is where it is
    /// written, which is nearly all of them.
    ///
    /// A value that could not be read yet is no answer rather than an error:
    /// the field keeps its own extent, which is nothing, until the bytes land.
    fn read_elsewhere<S: Source>(
        &mut self,
        doc: &Document<S>,
        path: &[usize],
        r: &Resolved,
        child_count: u64,
    ) -> R<Option<(u64, u64)>> {
        if !matches!(r.ty, Ty::At { .. }) || child_count != 1 {
            return Ok(None);
        }
        let mut child = path.to_vec();
        child.push(0);
        match self.node(doc, &child) {
            Ok(there) => Ok(Some((there.offset_bits, there.size_bits / 8))),
            Err(e) if e.interrupted() => Err(e),
            Err(_) => Ok(None),
        }
    }

    /// A float field's own bit pattern and the layout it is in, for working
    /// out which sort of NaN the file holds. None for a float with no stored
    /// pattern -- a computed real, a JSON number -- and for IBM hexadecimal,
    /// which has neither NaN nor infinity. The bytes are already loaded, since
    /// the value was read from them; a read that fails anyway leaves the
    /// classification to the double.
    fn float_pattern<S: Source>(&mut self, doc: &Document<S>, r: &Resolved) -> Option<(u128, problem::Layout)> {
        let ty = r.ty.without_sentinel();
        let endian = match ty {
            Ty::F16(e) | Ty::BF16(e) | Ty::F32(e) | Ty::F64(e) | Ty::F80(e) => *e,
            // One byte, so there is no order to it.
            Ty::F8 { .. } => crate::template::Endian::Big,
            _ => return None,
        };
        let l = problem::layout(ty)?;
        let raw = self.read(doc, r, r.offset, u64::from(l.width)).ok()?;
        Some((read_uint(&raw, l.width, endian), l))
    }

    pub fn node<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<NodeInfo> {
        self.resolve(doc, path)?;
        let size = self.size_of(doc, path)?;
        let r = self.memo.get(path).expect("resolved").clone();
        let (value, child_count, composite) = self.value_parts(doc, path, &r, size)?;
        // A JSON string read as one plain value is that value, on one row.
        let folded = match &r.ty {
            Ty::Json(json::Shape::Text, Some(_)) if child_count == 1 => self.json_fold(doc, path)?,
            _ => None,
        };
        // One read as a structure keeps its digits and says where its fields
        // are: the count here stays the tree's. See `FoldedFields`.
        let (folded, fields) = match folded {
            Some(jsontree::JsonFold::Value(inner)) => (Some(inner), None),
            Some(jsontree::JsonFold::Fields(inner)) => (None, Some(inner)),
            None => (None, None),
        };
        let framed_children = child_count;
        let (value, child_count, composite, text) = match &folded {
            Some(inner) if inner.unread.is_some() => (Value::Str(self.known_pairs(doc, path)?), 0, false, Some(value)),
            Some(inner) => (Value::Str(reading_text(&inner.value)), 0, false, Some(value)),
            None => (value, child_count, composite, None),
        };
        let reading = self.reading(doc, &r, size)?;
        // A field that is more than its value says where the value is: a JSON
        // member covers its key and the comma after it, and the value the
        // inspector shows and an editor would write is the part between them.
        let reading = match r.payload {
            Some((at, bits)) => ((at, bits / 8), reading.1, reading.2),
            None => reading,
        };
        let (consumed_by, mut machinery, contents, locates) = self.in_parent(path);
        // A node nothing declared says for itself whether it is plumbing.
        if r.machinery {
            machinery = Some(true);
        }
        let list = matches!(
            r.ty.base(),
            Ty::Array { .. } | Ty::Repeat { .. } | Ty::PointerList { .. } | Ty::Chain { .. } | Ty::Gather { .. } | Ty::Raster { .. }
        );
        // Only a structure and a pointer to one thing. The rest of what is
        // composite is a list, whose elements are a table rather than a line,
        // or a stream, and asking a stream what it reads as would unpack it:
        // a panel drawing a row per field would unpack every stream in a
        // record to write a line none of them needs.
        let worth_a_line = matches!(r.ty.base(), Ty::Struct(_)) || matches!(r.ty, Ty::At { .. });
        // A colour reads as the colour, and its samples are a click further
        // in: `#dccd80` says what `220 205 128` only spells.
        let colour = if composite { self.colour_of(doc, path)? } else { None };
        let line = match &colour {
            Some(c) => Some(c.clone()),
            None => self.node_line(doc, path, worth_a_line && !list, child_count)?,
        };
        // A field read somewhere else covers no bytes where it is written, so
        // the value it holds is the one at the far end: a row saying `0 bytes`
        // beside twenty bytes of text reads as the text not being there.
        let elsewhere = self.read_elsewhere(doc, path, &r, child_count)?;
        let (value_offset_bits, value_bytes) = match elsewhere {
            Some(there) => there,
            None => (reading.0 .0, reading.0 .1),
        };
        // What the decoder read is machinery for what it produced: a reader
        // who wants the contents of a stream is not asking about its Huffman
        // tables, and a view that folds machinery should fold these.
        if self.is_trace_field(path) {
            machinery = Some(true);
        }
        // What is wrong with the value, if anything, and how many wrong values
        // have been found under this node so far. A float is classified from
        // its own bits rather than from the double it was read into: widening
        // an f32 quiets a signalling NaN.
        let mut problem = match &value {
            Value::Float(f) if !f.is_finite() => problem::of(&value, &r.ty, self.float_pattern(doc, &r)),
            v => problem::of(v, &r.ty, None),
        };
        if problem.is_none() && matches!(r.ty, Ty::Json(..)) {
            problem = self.json_problem(doc, path, &r, &value)?;
        }
        // A constraint the template declared outranks a name Qubero lacks: a
        // colour type PNG never defined is undefined until the template says
        // it must be one of five, and then it is invalid. A constraint that
        // cannot be worked out (a bound over a real, a field of the wrong
        // kind) is not checked rather than failed, which is the checksum rule.
        // Pending is passed on as it is for every other reading.
        if !matches!(problem, Some(Problem { tier: Tier::Invalid, .. })) {
            match self.valid_of(doc, path) {
                Ok(Some(v)) if !v.ok => problem = Some(Problem { tier: Tier::Invalid, text: v.text }),
                Ok(_) | Err(EvalError::Failed(_)) => {}
                Err(e) => return Err(e),
            }
        }
        // A checksum over a short run of bytes that are already here is taken
        // on the way past, so a file with a bad one says so where the field is
        // rather than only in the inspector. The value column keeps the stored
        // sum; what was computed instead is the reason. Everything larger, and
        // everything that would unpack a stream, stays the inspector's to run.
        if problem.is_none() && !self.summing {
            self.summing = true;
            let took = self.eager_check(doc, path);
            self.summing = false;
            match took {
                Ok(Some(v)) if !v.ok => {
                    problem = Some(Problem { tier: Tier::Invalid, text: format!("Mismatch: computed {}", v.computed) });
                }
                Ok(_) | Err(EvalError::Failed(_)) => {}
                Err(e) => return Err(e),
            }
        }
        // A JSON string whose hex digits will not decode says which character
        // stopped them, on the string itself, where the digits can be fixed.
        if problem.is_none() && matches!(&r.ty, Ty::Json(crate::json::Shape::Text, Some(_))) {
            problem = self.hex_fault(doc, path)?;
        }
        // And one read as a plain value carries what is wrong with the value.
        // That fault was counted where it is, on the value under the string,
        // so it is not counted again here.
        // The same goes for a fault of the structure itself, whose own row is
        // the one folded away.
        let copied = problem.is_none() && folded.as_ref().or(fields.as_ref()).is_some_and(|inner| inner.problem.is_some());
        if copied {
            problem = folded.as_ref().or(fields.as_ref()).and_then(|inner| inner.problem.clone());
        }
        if let Some(p) = &problem {
            if !copied {
                self.problems.note(path, p.tier);
            }
        }
        // A folded row has no children to open, so nothing is inside it: what
        // is wrong with its value is its own mark.
        let problems_within = if folded.is_some() { (0, 0) } else { self.problems.within(path) };
        // A name that cannot be read is no name, and the row still reads; one
        // still on its way is waited for like the rest of the row.
        let held = match self.held_decl(path) {
            None => None,
            Some(_) => match self.held_name(doc, path) {
                Ok(held) => held,
                Err(e) if e.interrupted() => return Err(e),
                Err(_) => None,
            },
        };
        Ok(NodeInfo {
            path: path.to_vec(),
            problem,
            problems_within,
            copy_differs: match self.same_as(path) {
                Some(_) => self.copy_mark(doc, path)?,
                None => None,
            },
            space: r.space,
            refused: match self.spaces.get(path) {
                Some(space::Opened::Refused(why)) => Some(why.as_str().to_string()),
                _ => None,
            },
            decoded: matches!(&r.ty, Ty::Decoded { .. }),
            codec_kind: match &r.ty {
                Ty::Decoded { codec, .. } => Some(codec.kind()),
                _ => None,
            },
            trace_kind: r.trace_kind,
            space_root: r.space != 0
                && !path.is_empty()
                && self.memo.get(&path[..path.len() - 1]).is_none_or(|p| p.space != r.space),
            joined: self.spaces.stitch(r.space).is_some(),
            // Nothing inside a decoded stream is written back: there is no
            // mapping from a decoded byte to a byte of the file, so a change
            // made there has nowhere to go.
            // Except where a joined stream's field lies wholly in one run
            // stored as it sits in the file, which is a stretch of the file
            // under another address.
            // A JSON string read as something holds its reading and is still
            // a string, written back as one.
            editable: (r.space == 0 || self.joined_write(&r, size).is_ok())
                && (!composite || matches!(r.ty, Ty::Json(json::Shape::Text, _)))
                && encode::editable(&r.ty, size)
                && (!r.lsb || lsb_offset(size as u32, r.offset).is_some())
                && self.padding_is_clean(doc, &r, size)?
                && !reading.1,
            edit_text: match &r.ty {
                // The string as the file writes it, which is what an edit
                // replaces, though the row reads as what the string stands for.
                _ if text.is_some() => match &text {
                    Some(Value::Str(s)) => Some(s.clone()),
                    _ => None,
                },
                Ty::Json(json::Shape::Number, _) => {
                    let (at, bits) = reading.0;
                    Some(String::from_utf8_lossy(&self.read(doc, &r, at, bits * 8)?).into_owned())
                }
                _ => None,
            },
            value_offset_bits,
            value_bytes,
            read_at: elsewhere.map(|(at, _)| at),
            // A string read as one number is edited as its digits, and the
            // row shows the number: the editor says which it holds. A run of
            // bytes reads as the same digits, so it needs no note.
            read_as: match (&r.ty, &folded) {
                (Ty::Json(shape, schema), Some(inner)) if reads_as_hex(*shape, schema).is_some() && matches!(inner.value, Value::UInt(_) | Value::Int(_) | Value::Enum { .. }) => {
                    Some(encode::json_hex_note(&reading_text(&inner.value)))
                }
                _ => reading.2,
            },
            name: self.label(doc, path, &r)?,
            type_name: r.ty.display_name(),
            unit: self.unit_of(path, &r.ty).map(str::to_string),
            offset_bits: r.offset,
            size_bits: size,
            lsb_first: from_bottom(&r, size) || (self.is_trace_field(path) && self.blocks_for(path).is_some_and(|(_, b)| b.lsb_first())),
            value,
            child_count,
            composite,
            list,
            line,
            line_declared: matches!(r.ty.base(), Ty::Struct(s) if !s.line.is_empty()),
            consumed_by,
            locates,
            // The braces of an object and the brackets of an array are the
            // node's own, and its members account for everything between them.
            // A string read as something is framed the same way: its quotes,
            // and its member's key and comma, are its own.
            framed: matches!(&r.ty, Ty::Json(shape, schema) if JsonSchema::holds(*shape, schema)) && framed_children > 0,
            machinery,
            aside: self.aside(path),
            // A structure drawn as the row of the string that holds it opens
            // shut when it says so itself.
            arrives_shut: self.said_shut(path) || fields.as_ref().is_some_and(|inner| inner.arrives_shut),
            open_anywhere: match r.ty.base() {
                Ty::Struct(s) if !s.open_anywhere.is_empty() => {
                    s.fields.iter().enumerate().filter(|(_, f)| s.open_anywhere.iter().any(|n| **n == *f.name)).map(|(i, _)| i).collect()
                }
                _ => Vec::new(),
            },
            contents,
            inline: matches!(r.ty.base(), Ty::Struct(s) if s.inline),
            // A `When` that is still a `When` once resolved is one the file
            // did not write: a field that is there resolves to what is inside.
            absent: matches!(r.ty, Ty::When { .. }),
            doc: self.doc_of(path, &r.ty, size).or_else(|| fields.as_ref().and_then(|inner| inner.doc.clone())),
            fields_at: fields.map(|inner| FoldedFields {
                path: inner.path,
                count: inner.child_count,
                unit: inner.unit.or_else(|| inner.list.then(|| "item".into())),
            }),
            table: self.table_declared(path),
            colour,
            held,
            unread: folded.and_then(|inner| inner.unread),
        })
    }

    /// What a node holds, how many children it has, and whether it has any to
    /// open: the part of [`Evaluator::node`] that an expression reading the
    /// field needs too. `r` is the node at `path`, placed and `size` bits long.
    fn value_parts<S: Source>(&mut self, doc: &Document<S>, path: &[usize], r: &Resolved, size: u64) -> R<(Value, u64, bool)> {
        Ok(match &r.ty {
            // A field the file left out. No children to count and no bytes to
            // read a value from, and not a composite either: there is nothing
            // to open. `absent` is what says so.
            Ty::When { .. } => (Value::Composite { count: 0 }, 0, false),
            Ty::Struct(s) => (Value::Composite { count: s.fields.len() as u64 }, s.fields.len() as u64, true),
            Ty::Array { .. }
            | Ty::Repeat { .. }
            | Ty::PointerList { .. }
            | Ty::Chain { .. }
            | Ty::Gather { .. }
            | Ty::At { .. }
            | Ty::Raster { .. } => {
                let n = self.child_count(doc, path)?;
                (Value::Composite { count: n }, n, true)
            }
            // A text that does not read as JSON reads as the start of its
            // text as the file wrote it, line breaks and all, and the problem
            // says why. Asking what is inside it is what failed.
            Ty::Json(json::Shape::Doc, _) if self.json_refusal(doc, path)?.is_some() => {
                (Value::Str(self.json_as_text(doc, path)?), 0, false)
            }
            Ty::Json(shape, _) if shape.composite() => {
                let n = self.child_count(doc, path)?;
                (Value::Composite { count: n }, n, true)
            }
            // A string read as something is still the string: its row shows
            // the text the file wrote, and the reading is a click further in,
            // the way a recognised pickle's entry shows what it holds.
            Ty::Json(shape, schema) if JsonSchema::holds(*shape, schema) => {
                let n = self.child_count(doc, path)?;
                (self.json_value(doc, path)?, n, true)
            }
            // Every node of a recognised pickle that kept this type holds
            // others: the leaves were given the types their bytes are. A node
            // with a word for itself says it instead of counting: the class
            // row reads as the whole dotted path, so a reader sees what an
            // object is without opening it.
            Ty::Pickle(..) => {
                let n = self.child_count(doc, path)?;
                let value = match &r.computed {
                    Some(Computed::Text(said)) => Value::Str(said.to_string()),
                    _ => Value::Composite { count: n },
                };
                (value, n, true)
            }
            // A stream holds one thing when it opens and nothing when it does
            // not, so asking about the node opens it. That is a read of the
            // whole run, done once and kept: what stops it from being a read
            // per row is that `locate` stops at the run, so only a stream
            // something is actually drawing is ever unpacked, and the row has
            // to say whether it opened.
            Ty::Decoded { .. } | Ty::Traced { .. } => {
                let n = self.child_count(doc, path)?;
                (Value::Composite { count: n }, n, true)
            }
            // The same for a stream joined from parts, whose opening is a walk
            // to every part and no unpacking.
            Ty::Stitched { .. } => {
                let n = self.child_count(doc, path)?;
                (Value::Composite { count: n }, n, true)
            }
            _ => (self.primitive_value(doc, path, r, &r.ty, size)?, 0, false),
        })
    }

    /// The value of the field at `path`, how many bits it takes, and whether
    /// the file left it out: what an expression reads of a field, and nothing
    /// else [`Evaluator::node`] works out.
    ///
    /// A field one expression names can be a field whose own value names
    /// another, as deep as a chain goes, and every link of that chain is a
    /// call of this with the rest of the chain under it. Building a whole
    /// `NodeInfo` for each link works out its name, its type's name, its unit,
    /// its prose, whether it can be edited and how its text reads, all to be
    /// thrown away, and working out the name can read another field. So this
    /// places the field, measures it and reads its value, and the frame that
    /// stays open while the rest of the chain is read holds no more than that.
    pub(super) fn value_of<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<FieldValue> {
        self.resolve(doc, path)?;
        let size_bits = self.size_of(doc, path)?;
        self.value_placed(doc, path, size_bits)
    }

    /// The rest of `value_of`, once the field is placed and measured. Out of
    /// line so that its copy of the node is not in `value_of`'s frame while
    /// `resolve` and `size_of` read what they need beneath it.
    #[inline(never)]
    fn value_placed<S: Source>(&mut self, doc: &Document<S>, path: &[usize], size_bits: u64) -> R<FieldValue> {
        // A computed value already worked out is the common case for a field
        // an expression names, since a list read in order asks each element's
        // the moment the next element needs it, and it needs no copy of the
        // node to hand back.
        let r = self.memo.get(path).expect("resolved");
        let kept = match (&r.ty, &r.computed) {
            (Ty::Computed(_), Some(Computed::Int(v))) => Some(Value::Int(*v)),
            (Ty::ComputedReal(_), Some(Computed::Real(v))) => Some(Value::Float(*v)),
            (Ty::ComputedText(_), Some(Computed::Text(v))) => Some(Value::Str(v.to_string())),
            _ => None,
        };
        if let Some(value) = kept {
            return Ok(FieldValue { value, size_bits, absent: false });
        }
        let r = r.clone();
        let (value, _, _) = self.value_parts(doc, path, &r, size_bits)?;
        Ok(FieldValue { value, size_bits, absent: matches!(r.ty, Ty::When { .. }) })
    }

    /// What the format says this field is: the declaration's own prose, and
    /// failing that the prose on the structure the field turned out to be.
    ///
    /// The declaration first because it is the more specific of the two: a
    /// dozen fields may all be `Chunk`, and what this one is for is written
    /// where it was declared. See [`NodeInfo::doc`].
    fn doc_of(&self, path: &[usize], ty: &Ty, size_bits: u64) -> Option<String> {
        let declared = path.split_last().and_then(|(&last, parent)| match self.memo.get(parent).map(|r| &r.ty) {
            Some(Ty::Struct(s)) => s.fields.get(last).and_then(|f| f.doc.clone()),
            _ => None,
        });
        declared
            .or_else(|| match ty.base() {
                Ty::Struct(s) => s.doc.clone(),
                _ => None,
            })
            .map(|d| d.to_string())
            .or_else(|| padding_doc(ty, size_bits))
    }

    /// What the field at `path` is machinery for, what its structure says about
    /// it, and whether it is only that structure's contents. All three are
    /// properties of the parent structure's declaration, so a child of a list
    /// has none of them: the elements of a list are all the same shape and none
    /// of them places another.
    ///
    /// The last of the four, whether the field holds a position, is asked of
    /// an element of a list too: the elements of a table of offsets are each
    /// a position, and the list's own field in its structure says so.
    ///
    /// What the structure's fields are machinery for and which hold a
    /// position are looked up in [`machinery::Positions`], which works each
    /// structure out once.
    fn in_parent(&self, path: &[usize]) -> (Option<usize>, Option<bool>, bool, bool) {
        let Some((&last, parent)) = path.split_last() else { return (None, None, false, false) };
        let s = match self.memo.get(parent).map(|r| &r.ty) {
            Some(Ty::Struct(s)) => s,
            Some(Ty::Array { .. } | Ty::Repeat { .. }) => return (None, None, false, self.each_locates(parent)),
            _ => return (None, None, false, false),
        };
        let name = s.fields.get(last).map(|f| &f.name);
        let contents = match (&s.contents, name) {
            (Some(c), Some(n)) => **n == **c,
            _ => false,
        };
        let mut p = self.positions.borrow_mut();
        let locates = p.flags(&self.template, s, last) & machinery::AT != 0;
        (p.consumer(&self.template, s, last), machinery::hint(s, last), contents, locates)
    }

    /// Whether the structure `path` is a field of says it arrives shut. See
    /// `StructDef::shut`.
    fn said_shut(&self, path: &[usize]) -> bool {
        let Some((&last, parent)) = path.split_last() else { return false };
        match self.memo.get(parent).map(|r| r.ty.base()) {
            Some(Ty::Struct(s)) if !s.shut.is_empty() => s.fields.get(last).is_some_and(|f| s.shut.iter().any(|n| **n == *f.name)),
            _ => false,
        }
    }

    /// Whether every element of the list at `list`, which is an `Array` or a
    /// `Repeat`, is a position: the list is
    /// a field of a structure, or what an `At` in one points at, and that
    /// field is marked [`machinery::EACH`].
    #[inline(never)]
    fn each_locates(&self, list: &[usize]) -> bool {
        let mut field = list;
        loop {
            let Some((&i, parent)) = field.split_last() else { return false };
            match self.memo.get(parent).map(|r| &r.ty) {
                Some(Ty::At { .. }) => field = parent,
                Some(Ty::Struct(s)) => return self.positions.borrow_mut().flags(&self.template, s, i) & machinery::EACH != 0,
                _ => return false,
            }
        }
    }

    /// The whole text of a text field, decoded in its own encoding, up to the
    /// length that can be edited. The node's value is only a preview.
    pub fn text_value<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<(String, bool)> {
        self.resolve(doc, path)?;
        let size = self.size_of(doc, path)?;
        let r = self.memo[path].clone();
        // A JSON value is offered as the value rather than as the literal: a
        // string without the quotes and escapes that hold it in the file, and
        // everything else as the digits or the word the file wrote. That is
        // what an editor takes back, so what it shows and what it accepts are
        // the same thing.
        if let Ty::Json(shape, _) = r.ty.clone() {
            // A text that does not read as JSON is offered as its text.
            if shape == json::Shape::Doc && self.json_refusal(doc, path)?.is_some() {
                let shown = (size / 8).min(crate::encode::EDIT_LIMIT_BYTES);
                let bytes = self.read(doc, &r, r.offset, shown * 8)?;
                return Ok((String::from_utf8_lossy(&bytes).into_owned(), shown < size / 8));
            }
            if shape.composite() {
                return fail("not a text field");
            }
            let text = if shape == json::Shape::Text {
                match self.json_value(doc, path)? {
                    Value::Str(s) => s,
                    _ => return fail("not a text field"),
                }
            } else {
                let (at, bits) = r.payload.unwrap_or((r.offset, size));
                let shown = (bits / 8).min(crate::encode::EDIT_LIMIT_BYTES);
                String::from_utf8_lossy(&self.read(doc, &r, at, shown * 8)?).into_owned()
            };
            let limit = crate::encode::EDIT_LIMIT_BYTES as usize;
            let cut = text.len() > limit;
            return Ok((if cut { text.chars().take(limit).collect() } else { text }, cut));
        }
        // Text the template works out has no bytes to decode, and is all in the
        // node's value.
        if matches!(r.ty.base(), Ty::ComputedText(_)) {
            return Ok((self.text_of(doc, path)?, false));
        }
        let Some(span) = self.str_span(doc, &r, size)? else { return fail("not a text field") };
        let shown = span.len.min(crate::encode::EDIT_LIMIT_BYTES);
        let bytes = self.read(doc, &r, r.offset + span.start * 8, shown * 8)?;
        let (text, _) = text::decode_settled(span.settled, &bytes);
        Ok((text, span.len > shown))
    }

    /// The first `limit` bytes of the field at `path`, read where the field
    /// actually is.
    ///
    /// A caller with the node in hand knows its offset and could read the
    /// document itself, and that is exactly the mistake this exists to stop: a
    /// field inside a decoded stream is at an offset of that stream, and the
    /// file at the same offset is other bytes entirely. `true` says the field
    /// runs on past what came back.
    pub fn field_bytes<S: Source>(&mut self, doc: &Document<S>, path: &[usize], limit: u64) -> R<(Vec<u8>, bool)> {
        self.field_bytes_at(doc, path, 0, limit)
    }

    /// [`Evaluator::field_bytes`] from byte `from` of the field's value on, at
    /// most `limit` bytes of it, so that a few bytes deep in a long field read
    /// only the chunks they are in. Nothing comes back for a `from` at or past
    /// the value's end.
    pub fn field_bytes_at<S: Source>(&mut self, doc: &Document<S>, path: &[usize], from: u64, limit: u64) -> R<(Vec<u8>, bool)> {
        self.resolve(doc, path)?;
        let size = self.size_of(doc, path)?;
        let r = self.memo[path].clone();
        // The value rather than the whole field, so padding and a terminator
        // are left out the way the node's own reading leaves them out.
        let (at, len) = match (r.payload, self.str_span(doc, &r, size)?) {
            // Same again for a field whose value is only part of it: the bytes
            // of a JSON member are the bytes of its value, not of its key.
            (Some((at, bits)), _) => (at, bits / 8),
            (None, Some(span)) => (r.offset + span.start * 8, span.len),
            (None, None) => (r.offset, size / 8),
        };
        let from = from.min(len);
        let want = (len - from).min(limit);
        Ok((self.read(doc, &r, at + from * 8, want * 8)?, len - from > want))
    }

    /// Encode `text` for the field at `path`, ready to be written.
    ///
    /// Resolving a field can touch unloaded chunks, so this reports the same
    /// tri-state as a read: the caller fetches the chunks and asks again.
    /// Nothing is written here. The caller applies the result to the document
    /// and then calls `invalidate`.
    pub fn prepare_write<S: Source>(&mut self, doc: &Document<S>, path: &[usize], text: &str) -> R<Write> {
        self.resolve(doc, path)?;
        let size = self.size_of(doc, path)?;
        let r = self.memo.get(path).expect("resolved").clone();
        // A decoded byte is a function of every compressed byte before it, so
        // there is no run of the file this text could be written to. `editable`
        // already says so; this is the same answer where it cannot be ignored,
        // since the offset below would otherwise be a bit of the stream used as
        // a bit of the file.
        //
        // A field of a joined stream that lies wholly in one stored run of the
        // file is the exception: those bits are in the file, at the run's
        // place, and `shift` is how far the write moves to get there.
        let shift: i128 = if r.space == 0 {
            0
        } else {
            match self.joined_write(&r, size) {
                Ok(file_bits) => file_bits as i128 - r.offset as i128,
                Err(why) => return fail(why),
            }
        };
        let to_file = |at: u64| (at as i128 + shift) as u64;
        if !encode::editable(&r.ty, size) {
            return fail(match &r.ty {
                Ty::Magic(_) => encode::MAGIC_MSG.to_string(),
                Ty::CodeBits { .. } => encode::CODE_BITS_MSG.to_string(),
                // Keeps its own verdict rather than taking the family's
                // opener. `Too long to edit` is as short as `Can't edit here`
                // and carries the reason inside it, so the general prefix would
                // buy nothing and push the two counts a word further along. The
                // web says the same thing over a truncated value box; see
                // `SHOW_LIMIT` in `web/src/inspector.ts`.
                Ty::Bytes(_) | Ty::Str { .. } => format!(
                    "Too long to edit: {} bytes; the limit is {}. Use the hex view.",
                    encode::commas(size / 8),
                    encode::commas(encode::EDIT_LIMIT_BYTES)
                ),
                _ => encode::NOT_EDITABLE_MSG.to_string(),
            });
        }
        // Two refusals of one shape, and they stay parallel: what the field
        // holds, then what writing would do to it, then the way round. `so`
        // rather than a semicolon, because the second clause follows from the
        // first and a reader should not have to work that out. The terminated
        // one names the byte the template declares as the end, since a reader
        // looking for it in the hex view needs to know what to look for.
        if !self.padding_is_clean(doc, &r, size)? {
            return fail(match &r.ty {
                Ty::Str { len: StrLen::Terminated { end, .. }, .. } => format!(
                    "Can't edit here: this text has no 0x{end:02x} to end it, so writing would add one and make the field longer. Use the hex view."
                ),
                // `aren't shown` without a second `here`: after `Can't edit
                // here` it would point at the same box twice. The field holds
                // the hidden bytes, and the box is precisely where they are not.
                Ty::Str { len: StrLen::Padded { pad, .. }, .. } => format!(
                    "Can't edit here: this field has bytes after the first 0x{pad:02x} that aren't shown, so writing would overwrite them. Use the hex view."
                ),
                _ => encode::NOT_EDITABLE_MSG.to_string(),
            });
        }
        // A text field is written back in the encoding it was read in, with the
        // byte-order mark it already had.
        let state = match self.str_span(doc, &r, size)? {
            Some(span) => encode::StrState {
                settled: Some(span.settled),
                bom: if span.start == 0 { Vec::new() } else { self.read(doc, &r, r.offset, span.start * 8)? },
            },
            None => encode::StrState::default(),
        };
        // Only the value is written back. A field that is more than its value
        // has bytes the format owns on either side, and an edit that took the
        // field's whole run would write over them.
        let (at, n_bits) = r.payload.unwrap_or((r.offset, size));
        // A number read low bit first is written as a run of bits numbered
        // from the top of its byte, which only one that stays inside a byte
        // is. `editable` already says no to the rest.
        let at = match r.lsb {
            true => match lsb_offset(n_bits as u32, at) {
                Some(at) => at,
                None => return fail(encode::NOT_EDITABLE_MSG),
            },
            false => at,
        };
        // A JSON scalar is written as the literal it is, which is as long as
        // the value needs rather than as long as the old one was.
        if let Ty::Json(shape, schema) = &r.ty {
            // A string read as hex is edited as the digits the file stores,
            // and the row shows what they stand for: `0x0005` typed where the
            // file has `0400` is the value, not the digits, and would leave a
            // string that no longer reads.
            if let Some(why) = not_hex_digits(*shape, schema, text) {
                return fail(why);
            }
            let literal = match json::scalar_literal(*shape, text, &encode::JSON_SCALAR_MSGS) {
                Some(Ok(s)) => s,
                Some(Err(why)) => return fail(why),
                None => return fail(encode::NOT_EDITABLE_MSG),
            };
            let data = literal.into_bytes();
            let new_bits = data.len() as u64 * 8;
            // A run of a joined stream is as long as its page, whatever the
            // text in it says, so its length is recorded too.
            if new_bits != n_bits && (r.space != 0 || self.json_length_is_recorded(path)) {
                return fail(encode::JSON_FIXED_LENGTH.to_string());
            }
            return Ok(Write { offset_bits: to_file(at), data, n_bits: new_bits, old_bits: n_bits });
        }
        let data = encode::encode(&r.ty, text, n_bits, &state).map_err(EvalError::Failed)?;
        Ok(Write { offset_bits: to_file(at), data, n_bits, old_bits: n_bits })
    }

    /// Whether anything this field sits inside has a length the file already
    /// recorded, as a safetensors header does in the `header_len` in front of
    /// it. Text written there may not change length: that number would be
    /// wrong, and every byte the file counts from the end of it would have
    /// moved. Every ancestor is asked, not only the JSON field itself: a
    /// header inside a sized record is just as fixed as one sized outright.
    fn json_length_is_recorded(&self, path: &[usize]) -> bool {
        (0..=path.len()).any(|k| self.memo.get(&path[..k]).is_some_and(|r| r.declared_size.is_some()))
    }

    /// Children `from..to` of the node at `path` (clamped to the child count).
    /// The slice is answered whole: when any child waits, so does the slice.
    pub fn children<S: Source>(&mut self, doc: &Document<S>, path: &[usize], from: u64, to: u64) -> R<Vec<NodeInfo>> {
        let (ready, rest) = self.children_ready(doc, path, from, to);
        rest.map(|()| ready)
    }

    /// Children `from..to` of the node at `path`, as far as they can be given
    /// now: every child before the first one that waits, and what the rest
    /// wait on. `Ok(())` when none waits, and the children are then all of
    /// them, as [`Evaluator::children`] gives them.
    ///
    /// A gzip member's header fields are ready while its stream is still being
    /// unpacked a go at a time, and a listing can show them above the stream
    /// rather than waiting for the whole member.
    ///
    /// A child that waits on more work (`Busy`) ends the slice there, since the
    /// go has nothing left to read the rest with. One that waits on bytes
    /// (`Pending`) does not: the children after it are still read, for the
    /// chunks they want, and the wait names them all. Only those before the
    /// first child that waits are given. A child that fails gives nothing,
    /// and the failure. One whose place or length is in a hole ends the slice:
    /// the children before it are given, and the failure says why there are no
    /// more. One with a place and a length is a child like the others, with no
    /// value. See [`Evaluator::row`].
    pub fn children_ready<S: Source>(&mut self, doc: &Document<S>, path: &[usize], from: u64, to: u64) -> (Vec<NodeInfo>, R<()>) {
        let (n, short) = match self.rows_under(doc, path) {
            Ok(found) => found,
            Err(e) => return (Vec::new(), Err(e)),
        };
        let mut out = Vec::new();
        let mut missing: Vec<Missing> = Vec::new();
        let mut p = path.to_vec();
        for i in from..to.min(n) {
            p.push(i as usize);
            let got = self.row(doc, &p);
            p.pop();
            match got {
                Ok(info) if missing.is_empty() => out.push(info),
                Ok(_) => {}
                // Children placed by offsets sit apart from one another, so the
                // bytes one of them needs say nothing about the next. Asking
                // for all of them together is one wait; stopping at the first
                // is one wait per child, and a page of two hundred tensors
                // would trickle in over two hundred goes.
                Err(EvalError::Pending(m)) => missing.extend(m),
                Err(busy @ EvalError::Busy { .. }) => return (out, Err(busy)),
                Err(e) if missing.is_empty() && Self::ends_at_a_hole(&e) => return (out, Err(e)),
                Err(e) => return (Vec::new(), Err(e)),
            }
        }
        if !missing.is_empty() {
            missing.sort_by_key(|m| m.chunk);
            missing.dedup();
            return (out, Err(EvalError::Pending(missing)));
        }
        (out, short.map_or(Ok(()), Err))
    }

    // ----- resolution -----

    /// What one child of this list is called. A run of numbers holds values; a
    /// run of anything the format has a word for holds those; everything else
    /// holds items, which is what saying nothing here means. A list of a named
    /// type is looked up, since that is how a format that reaches its own types
    /// by name writes one.
    fn unit_of<'a>(&'a self, path: &[usize], ty: &'a Ty) -> Option<&'a str> {
        // JSON counts what it holds: an object holds entries, an array holds
        // values. The whole text holds whichever of the two it turned out to
        // be, which is known once it has been read.
        if let Ty::Json(shape, _) = ty {
            let shape = match shape {
                crate::json::Shape::Doc => self.memo.json(path)?.kind.shape(),
                other => *other,
            };
            return match shape {
                crate::json::Shape::Object => Some("entry"),
                crate::json::Shape::Array => Some("value"),
                _ => None,
            };
        }
        // Nothing here has a word of its own. A recognised pickle's
        // containers hold the instructions that built them as well as what
        // they hold, and counting a dictionary's rows as entries would say
        // there are more entries in it than there are.
        if let Ty::Pickle(_) = ty {
            return None;
        }
        // What a trace holds at each level: blocks, and then codes. An LZ4
        // block has one run of sequences rather than blocks, and counting
        // those as blocks would say something the format does not.
        if let Ty::Traced { part } = ty {
            return match part {
                // Only a whole trace is asked: a run read through an index
                // is deflate, whose blocks are blocks whatever their kind.
                TracedPart::Blocks => Some(traced::blocks_unit(self.blocks_for(path).and_then(|(_, b)| b.whole()?.blocks().first()).map(|b| b.kind))),
                TracedPart::Block(_) => None,
                TracedPart::Symbols(_) | TracedPart::Unit(_) => Some("code"),
            };
        }
        let mut elem = match ty {
            Ty::Array { elem, .. }
            | Ty::Repeat { elem, .. }
            | Ty::PointerList { elem, .. }
            | Ty::Chain { elem, .. }
            | Ty::Gather { elem, .. }
            | Ty::Raster { pixel: elem, .. } => elem.base(),
            _ => return None,
        };
        // Through a name, through an origin and through a size: saying where
        // the addresses inside a thing count from, or how many bytes it is
        // given, says nothing about what the thing is, so a list of them
        // still counts them by whatever they are called. A GUPPI block's
        // channels are each a window of `BLOCSIZE / OBSNCHAN` bytes, and are
        // channels.
        for _ in 0..8 {
            match elem {
                Ty::Named(n) => elem = self.template.types.get(&**n)?.base(),
                Ty::Origin { inner } | Ty::When { inner, .. } | Ty::Sized { inner, .. } | Ty::SizedBits { inner, .. } => elem = inner.base(),
                // A run of optional fields is a run of whatever they are
                // optional instances of, so the unit is that type's, not
                // "items". The switch has to be seen through to reach it,
                // since what carries the word is the struct underneath. Only
                // when the branches agree: a run of a dozen unrelated shapes
                // has no word of its own and falls back to items. See
                // [`Ty::agreed_case`].
                //
                // Branches of different shapes can still agree on what one of
                // them is called: a PNG pixel is a grey, an RGB or an RGBA
                // structure as the header says, and each of them is a pixel.
                Ty::Switch { .. } | Ty::Match { .. } => match elem.agreed_case() {
                    Some(ty) => elem = ty.base(),
                    None => return shared_unit(elem),
                },
                _ => break,
            }
        }
        if let Ty::Struct(s) = elem {
            if let Some(unit) = &s.unit {
                return Some(unit);
            }
        }
        listing::plain(elem).then_some("value")
    }

    /// Whether a failure is the reader giving up rather than the bytes not
    /// reading: nested past what the stack can hold, however the nesting is
    /// spelled. A run that meets one of these does not carry on past it as it
    /// does past an element that cannot be read (see `walk.rs`), since the
    /// elements after it are as deep as the one that stopped it, and a file
    /// nested past the limit is refused rather than read around.
    pub(super) fn is_refusal(why: &str) -> bool {
        why.contains("nested more than") || why.contains("nested too deep") || why.contains("too deeply nested")
    }

    fn resolve<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<()> {
        if self.memo.contains_key(path) {
            return Ok(());
        }
        // Placing a node opens the line of ancestors above it, one call deep
        // for each, and measuring a list opens its elements the same way. So
        // the length of the path is how deep the stack goes, and a format that
        // can hold itself has no length it stops at: bencode nested 908 deep
        // is a real file someone has written down. Past this the answer is an
        // error rather than the stack running out under it.
        if path.len() > DEEPEST_PATH {
            return fail(format!("nested more than {DEEPEST_PATH} fields deep"));
        }
        if path.is_empty() {
            let limit = doc.len_bits();
            let root = self.template.root.clone();
            let r = self.effective(doc, &[], Name::Field("file".into()), root, 0, limit, 0)?;
            self.remember(&[], r);
            return Ok(());
        }
        let (parent, idx) = (&path[..path.len() - 1], path[path.len() - 1]);
        self.resolve(doc, parent)?;
        // Where the child goes is worked out in a call of its own, so that
        // what it took to work out is off the stack before the child is read.
        // Reading the child is what goes deeper, and a file that nests pays
        // for every frame still open above it.
        let Some(place) = self.place_child(doc, path, parent, idx)? else { return Ok(()) };
        let (machinery, elsewhere, aside, trace_kind) = (place.machinery, place.elsewhere, place.aside, place.trace_kind);
        let mut r = self.effective(doc, path, place.name, place.ty, place.offset, place.limit, place.space)?;
        r.machinery = machinery;
        r.elsewhere = elsewhere;
        r.aside = aside;
        r.trace_kind = trace_kind;
        self.remember(path, r);
        Ok(())
    }

    /// Where child `idx` of the node at `parent` goes: what it is called, what
    /// the template says it is, and the stretch of the file it may read.
    ///
    /// `None` when the child has been settled here and there is nothing left
    /// to read: a value inside JSON, whose place the parse already knows, or
    /// an entry in a pointer list that points at nothing.
    fn place_child<S: Source>(&mut self, doc: &Document<S>, path: &[usize], parent: &[usize], idx: usize) -> R<Option<Place>> {
        let pr = self.memo.get(parent).expect("parent resolved").clone();
        // A value inside JSON is placed where its text is, which the parse
        // already knows. Nothing below applies to it.
        if let Ty::Json(shape, schema) = &pr.ty {
            // A string read as something holds only that reading, which is
            // placed like any declared field so that what it reads is read,
            // shown and written back by the ordinary machinery.
            if let Some(reading) = JsonSchema::reading_of(*shape, schema) {
                if idx != 0 {
                    return fail("no such value");
                }
                return self.place_json_reading(parent, reading);
            }
            self.resolve_json_child(doc, path)?;
            return Ok(None);
        }
        // The same for a value inside a recognised pickle: the form said where
        // every value is, so nothing below applies to one either.
        if matches!(pr.ty, Ty::Pickle(..)) {
            return self.place_pickle_child(doc, path);
        }
        // The one thing a stitched stream holds, in the space its parts make.
        if let Ty::Stitched { inner, .. } = &pr.ty {
            return self.place_stitched(doc, parent, &pr, idx, inner);
        }
        let (name, ty) = match &pr.ty {
            Ty::Struct(s) => match s.fields.get(idx) {
                Some(f) => (Name::Field(f.name.clone()), f.ty.clone()),
                None => return fail("no such field"),
            },
            Ty::Array { elem, .. }
            | Ty::Repeat { elem, .. }
            | Ty::PointerList { elem, .. }
            | Ty::Chain { elem, .. }
            | Ty::Gather { elem, .. } => (Name::Index(idx), (**elem).clone()),
            // The one thing it points at keeps the field's own name: a row
            // saying `directory` twice says nothing the once did not.
            Ty::At { inner, .. } => (pr.name.clone(), (**inner).clone()),
            // Same again for what a stream holds: the field is the stream, and
            // its first child is what came out of it. Its second, when the
            // codec keeps a trace with blocks in it, is what the decoder read
            // to get there: payload first, machinery second.
            Ty::Decoded { inner, .. } if idx == 0 => (pr.name.clone(), (**inner).clone()),
            Ty::Decoded { .. } => {
                // The trace comes of opening the stream, so a reader who asks
                // for the blocks before asking what came out opens it here.
                self.open_space_at(doc, parent)?;
                // Where the first block starts, which for a wrapped stream is
                // past whatever the wrapper put in front of it.
                let (at, trace_kind) = match self.blocks_for(parent) {
                    Some((base, b)) => (base + b.first_start()?, b.kind(crate::codec::tracekind::Role::Blocks)),
                    None => return fail("this stream is no longer open"),
                };
                return Ok(Some(Place {
                    name: Name::Field("blocks".into()),
                    ty: Ty::Traced { part: TracedPart::Blocks },
                    offset: at,
                    limit: pr.limit,
                    space: pr.space,
                    machinery: false,
                    elsewhere: false,
                    aside: false,
                    trace_kind,
                }));
            }
            Ty::Traced { part } => return self.place_traced(parent, &pr, *part, idx),
            // A pixel, placed by arithmetic rather than after the one before.
            Ty::Raster { .. } => return self.place_raster(doc, parent, &pr, idx),
            _ => return fail("not a composite"),
        };
        // What a stream holds is read over the bytes it came to, not over the
        // file. The space is opened here, once, and every field below this one
        // inherits it; a field that counts from the start of the file goes
        // back to the file, which is how an RNTuple anchor inside a compressed
        // record still finds its envelopes. See [`space`].
        if let Ty::Decoded { .. } = &pr.ty {
            let space = match self.open_space_at(doc, parent)? {
                space::Opened::Space(id) => id,
                // The stream would not open. `child_count` already said it has
                // nothing inside, so nothing should be asking; answering with
                // an error rather than a wrong place is what is left.
                space::Opened::Refused(_) => return fail("this stream did not open"),
            };
            let limit = self.spaces.len_bits(space);
            return Ok(Some(Place { name, ty, offset: 0, limit, space, machinery: false, elsewhere: false, aside: false, trace_kind: None }));
        }
        // A field that reads its contents from somewhere else in the file is
        // not bounded by the structure it was declared in: an object header
        // message is sixteen bytes long and the heap it names is half a
        // kilobyte further on. What such a child is bounded by is the file.
        let mut escapes = None;
        // Offset: read from the pointer array, or after the previous sibling,
        // or at the parent's start.
        let offset = if matches!(pr.ty, Ty::PointerList { .. }) {
            match self.pointer_offset(doc, parent, &pr, idx)? {
                Some(at) => at,
                // An entry that points at nothing, in a list that allows for
                // one. It keeps its place among the children and covers no
                // bytes: a safetensors header holds the file's own metadata
                // among the tensors, and no weights belong to it.
                None => {
                    let r = Resolved {
                        name,
                        ty: Ty::Bytes(Expr::Lit(0)),
                        offset: pr.offset,
                        lsb: false,
                        limit: pr.offset,
                        declared_size: Some(0),
                        // An entry pointing at nothing covers no bytes, and
                        // that is a fact about the entry rather than a size
                        // anything worked out.
                        sized_how: Some(shape::Sizing::Nothing),
                        origin: false,
                        size: Some(0),
                        computed: None,
                        space: pr.space,
                        payload: None,
                        machinery: false,
                        elsewhere: false,
                        aside: false,
                        trace_kind: None,
                        case: CasePath::NONE,
                    };
                    self.remember(path, r);
                    return Ok(None);
                }
            }
        } else if let Ty::Chain { anchor, .. } = &pr.ty {
            // Where the walk found this element. A chain's elements are placed
            // like an `At`'s child rather than one after another, so a file
            // counting from its own start lets them go anywhere in it.
            let anchor = *anchor;
            self.extend_chain_to(doc, parent, idx)?;
            let Some(&at) = self.list(parent).chain_starts.get(idx) else {
                return fail("past the end of the chain");
            };
            // As for an `At`: an element named by a file address reaches the
            // whole file, and one named from an origin reaches the whole of
            // that copy of the format, whatever window the pointer was in.
            if matches!(anchor, Anchor::File | Anchor::Origin | Anchor::Space) {
                escapes = Some(self.chain_room(doc, parent, anchor));
            }
            at
        } else if let Ty::Gather { anchor, .. } = &pr.ty {
            // Where the walk found this child's record said it was. Placed like
            // a chain's element: anywhere the room lets it be, in any order.
            let anchor = *anchor;
            self.extend_gather_to(doc, parent, idx)?;
            let Some(&at) = self.list(parent).gather.as_ref().and_then(|g| g.starts.get(idx)) else {
                return fail("past the last element its descriptors place");
            };
            escapes = Some(self.gather_room(doc, parent, &pr, anchor));
            at
        } else if let Ty::At { anchor, at, inner } = &pr.ty {
            // Bytes from the anchor, which is how a header names the place it
            // keeps a table: from the start of the file, or from the start of
            // the copy of the format this one is written inside.
            let (anchor, at, what) = (*anchor, at.clone(), self.settled_name(inner));
            let n = self.eval_expr(doc, parent, &at)?;
            if n < 0 {
                return fail("negative offset");
            }
            let Some(to) = size::bits_in(n).and_then(|bits| self.anchor_base(parent, pr.offset, anchor).checked_add(bits)) else {
                return fail("field extends beyond its parent");
            };
            let into = if anchor == Anchor::File { 0 } else { pr.space };
            self.no_ring(parent, to, into, &what)?;
            // Both of these name a place outside whatever window they were
            // written in, so neither is held to that window's end: a file
            // address reaches the whole file, and one counted from an origin
            // reaches the whole of that copy of the format.
            if anchor == Anchor::File {
                escapes = Some(doc.len_bits());
            } else if anchor == Anchor::Origin {
                escapes = Some(self.origin_of(parent).map_or(doc.len_bits(), |(_, limit)| limit));
            } else if anchor == Anchor::Space {
                // The whole of the space it is read in, whatever window or
                // record it was written inside.
                escapes = Some(self.space_room(doc, pr.space));
            }
            to
        } else if idx == 0 {
            pr.offset
        } else if matches!(&pr.ty, Ty::Struct(s) if s.overlap) {
            // Every field of a union starts where the union does: one stretch
            // of bytes with several readings laid over it. See
            // `StructDef::overlap`.
            pr.offset
        } else if let Some(stride) = self.stride(doc, parent, &pr.ty)? {
            let Some(at) = stride.checked_mul(idx as u64).and_then(|bits| pr.offset.checked_add(bits)) else {
                return fail("field extends beyond its parent");
            };
            at
        } else {
            // Place after the previous sibling, walking the elements in
            // between. A long list drops what the walk moves past, so this
            // stays bounded in memory; see `walk.rs`.
            // Note: asking for an element past a Repeat's terminating condition
            // is not prevented here; `children()` clamps, direct callers must too.
            self.walk_to(doc, parent, idx)?
        };
        let mut limit = escapes.unwrap_or(pr.limit);
        if offset > limit {
            return fail("field extends beyond its parent");
        }
        // A pointer-list child with no size of its own runs to the next child
        // above it: its limit is that child's start.
        if let Ty::PointerList { to_next: true, .. } = &pr.ty {
            let starts = self.pointer_starts(doc, parent, &pr)?;
            if let Some((next, _)) = starts.get(starts.partition_point(|(s, _)| *s <= offset)) {
                limit = limit.min(*next);
            }
        }
        // An offset counted from the start of the file means the file, whatever
        // space the field naming it was read in. This is what an RNTuple anchor
        // needs: the anchor is inside a compressed record and its two envelopes
        // are at file offsets it names.
        let space = match &pr.ty {
            Ty::At { anchor: Anchor::File, .. }
            | Ty::PointerList { anchor: Anchor::File, .. }
            | Ty::Gather { anchor: Anchor::File, .. } => 0,
            _ => pr.space,
        };
        if space != pr.space {
            limit = doc.len_bits();
            if offset > limit {
                return fail("field extends beyond the end of the file");
            }
        }
        Ok(Some(Place { name, ty, offset, limit, space, machinery: false, elsewhere: false, aside: false, trace_kind: None }))
    }

    /// Refuse an offset that points back at something already open above it.
    ///
    /// Every other way of placing a child moves forward, so a type that refers
    /// to itself is bounded by whatever contains it and must end. An `At` is
    /// the one that does not: it names a place, and a file is free to name a
    /// place that is already being read. A directory whose entry points at
    /// that directory is a ring, and following one is not slow but endless,
    /// since the cursor asking what covers a byte would go round it forever.
    ///
    /// A ring has to come back to something it has already opened, and what
    /// makes two nodes the same node is being the same type in the same
    /// place. So the line of ancestors is asked whether any of them is that,
    /// and one that is means the pointer closes a ring. Only ancestors: two
    /// entries pointing at the same string are not a ring, they are two
    /// entries pointing at the same string, and that is allowed and common.
    ///
    /// The count of pointers above is kept as well, for the file that is not a
    /// ring but is trying to be difficult: a chain of a million distinct
    /// offsets ends, but not soon enough to be worth waiting for. The limit is
    /// far past any real nesting, which in practice is a JPEG holding a TIFF
    /// holding a sub-directory and stops at three.
    /// What a type is called once a name has been looked up. A ring is
    /// recognised by what is at the far end of the pointer, and the pointer
    /// says `tiff.Ifd` while the node already open there remembers the
    /// structure that name stands for. Comparing the two as written would
    /// have the guard quietly never fire on the one shape that needs it.
    fn settled_name(&self, ty: &Ty) -> String {
        let mut ty = ty;
        for _ in 0..64 {
            let Ty::Named(n) = ty else { break };
            match self.template.types.get(&**n) {
                Some(t) => ty = t,
                None => break,
            }
        }
        ty.display_name()
    }

    fn no_ring(&self, parent: &[usize], to: u64, into: u32, what: &str) -> R<()> {
        const DEEPEST: usize = 1024;
        let mut jumps = 0;
        for k in (0..=parent.len()).rev() {
            let Some(r) = self.memo.get(&parent[..k]) else { continue };
            if matches!(r.ty, Ty::At { .. }) {
                jumps += 1;
            }
            if r.offset == to && r.space == into && r.ty.display_name() == what {
                return fail("points back at something already being read");
            }
        }
        if jumps >= DEEPEST {
            return fail(format!("pointers nested more than {DEEPEST} deep"));
        }
        Ok(())
    }

    /// What an offset is counted from, in bits. Shared by the two types that
    /// place something away from where it is declared: a pointer list and an
    /// `At`. `own` is the start of the field doing the pointing, which only
    /// the aligned anchor uses.
    fn anchor_base(&self, path: &[usize], own: u64, anchor: Anchor) -> u64 {
        match anchor {
            Anchor::File => 0,
            // The nearest window around it, which is the page or the table or
            // the embedded copy the offsets are counted inside. The field's
            // own path is not searched: a list that is itself a window counts
            // from the one outside it, not from itself.
            // Only a window in the same space: a stream's own field sits in
            // the file, and counting a decoded offset from where the
            // compressed run happens to start would be counting from a number
            // that means nothing here.
            Anchor::Window => {
                let space = self.memo.get(path).map_or(0, |r| r.space);
                (0..path.len())
                    .rev()
                    .find_map(|k| {
                        self.memo.get(&path[..k]).filter(|r| r.declared_size.is_some() && r.space == space)
                    })
                    .map(|r| r.offset)
                    .unwrap_or(0)
            }
            // Where this copy of the format begins, which is the only thing a
            // marker put there for the purpose can mean. Unlike `Window` it
            // steps over the windows in between: an HDF5 message body is sized
            // and an address inside one still counts from the front of the
            // file the message is in.
            Anchor::Origin => self.origin_of(path).map_or(0, |(offset, _)| offset),
            // The front of whichever space the field is in, which for the file
            // is where `File` counts from too.
            Anchor::Space => 0,
            // Its own start, aligned. `align` is bytes; offsets are bits.
            Anchor::SelfAligned(align) => {
                let a = u64::from(align) * 8;
                if a == 0 { own } else { own.div_ceil(a) * a }
            }
        }
    }

    /// How far a chain's elements may run, which is what its anchor reaches
    /// and not what the file happens to be: a file address reaches the whole
    /// file, an origin reaches the whole of that copy of the format, and a
    /// window reaches the end of the window the chain was declared in.
    ///
    /// The same question [`gather_room`](Self::gather_room) answers for a
    /// gathered child, and it matters for the same reason twice over. A chain
    /// followed inside an unpacked run is in a space of its own, and measuring
    /// it against the length of the file the run came out of would end it
    /// wherever the packing left off. A compressed CDF is the case: sixty-six
    /// kilobytes of file holding a hundred and twenty, with the variables past
    /// the point where the file stops.
    fn chain_room<S: Source>(&self, doc: &Document<S>, list: &[usize], anchor: Anchor) -> u64 {
        match anchor {
            Anchor::File => doc.len_bits(),
            Anchor::Origin => self.origin_of(list).map_or(doc.len_bits(), |(_, limit)| limit),
            Anchor::Space => self.space_room(doc, self.memo.get(list).map_or(0, |r| r.space)),
            Anchor::Window | Anchor::SelfAligned(_) => self.memo.get(list).map_or(doc.len_bits(), |r| r.limit),
        }
    }

    /// How many bits space `space` holds: the file's length for the file, and
    /// what the stream came to for any other.
    pub(super) fn space_room<S: Source>(&self, doc: &Document<S>, space: u32) -> u64 {
        if space == 0 { doc.len_bits() } else { self.spaces.len_bits(space) }
    }

    /// Where this copy of the format begins and how far it runs, for the
    /// nearest [`Ty::Origin`] around `path`. Nothing when there is none, which
    /// is the ordinary case of a format read on its own.
    ///
    /// The space comes from [`space_at`](Self::space_at), so a field that is
    /// not placed yet inside an unpacked run looks for an origin in the run's
    /// space and not in the file's.
    fn origin_of(&self, path: &[usize]) -> Option<(u64, u64)> {
        let space = self.space_at(path);
        (0..path.len())
            .rev()
            .find_map(|k| self.memo.get(&path[..k]).filter(|r| r.origin && r.space == space))
            .map(|r| (r.offset, r.limit))
    }

    /// Where child `idx` of a pointer list starts. The offsets are bytes from
    /// the anchor, so a child can sit anywhere in the list's stretch, in any
    /// order. One that points outside it is an error for that child alone.
    fn pointer_offset<S: Source>(&mut self, doc: &Document<S>, list: &[usize], lr: &Resolved, idx: usize) -> R<Option<u64>> {
        let Ty::PointerList { offsets, field, anchor, adjust, skip_missing, skip_zero, .. } = &lr.ty else {
            return fail("not a pointer list");
        };
        let (offsets, field, anchor, adjust) = (offsets.clone(), field.clone(), *anchor, adjust.clone());
        let (skip_missing, skip_zero) = (*skip_missing, *skip_zero);
        let base = self.anchor_base(list, lr.offset, anchor);
        let e = Expr::Elem { array: offsets, index: Box::new(Expr::Lit(idx as i128)), field };
        let at = match self.eval_expr(doc, list, &e) {
            Ok(at) => at,
            // Nothing to read there. In a list that allows for it that is an
            // entry pointing at nothing rather than a broken file.
            Err(err) if skip_missing && !err.interrupted() => return Ok(None),
            Err(err) => return Err(err),
        };
        // Zero before anything is added to it: what the table holds is what
        // says the entry points at nothing, not where the arithmetic lands.
        if skip_zero && at == 0 {
            return Ok(None);
        }
        let adj = self.eval_expr(doc, list, &adjust)?;
        let bits = base as i128 + (at + adj) * 8;
        // The end of the list is a place a child may start: an entry holding
        // nothing sits there, and a safetensors file writes one. A child that
        // starts there and reads anything fails when it reads.
        if bits < lr.offset as i128 || bits > lr.limit as i128 {
            return fail(format!("offset {at} points outside {}", lr.name.text()));
        }
        Ok(Some(bits as u64))
    }

    /// Every child start of a pointer list, sorted, worked out once and kept.
    /// A child whose offset does not parse is left out rather than taking the
    /// list with it; a child whose bytes are not loaded yet is still an answer
    /// the caller has to wait for.
    fn pointer_starts<S: Source>(&mut self, doc: &Document<S>, list: &[usize], lr: &Resolved) -> R<Vec<(u64, usize)>> {
        if let Some(starts) = self.list(list).pointer_starts.clone() {
            return Ok(starts);
        }
        let n = self.child_count(doc, list)?;
        let mut starts = Vec::with_capacity(n as usize);
        for i in 0..n as usize {
            match self.pointer_offset(doc, list, lr, i) {
                Ok(Some(off)) => starts.push((off, i)),
                Ok(None) => {}
                Err(e) if e.interrupted() => return Err(e),
                Err(_) => {}
            }
        }
        starts.sort_unstable();
        self.list_mut(list).pointer_starts = Some(starts.clone());
        Ok(starts)
    }

    /// Follow the chain at `list` until element `want` has been found, or the
    /// walk has ended. See [`Ty::Chain`] for what ends it.
    ///
    /// Iterative, and it has to be: element `n` is found by reading element
    /// `n - 1`, and doing that by recursion would put a chain of a thousand
    /// records a thousand frames deep. Each step reads one field of the
    /// element before it, which is already resolved because this put it there.
    fn extend_chain_to<S: Source>(&mut self, doc: &Document<S>, list: &[usize], want: usize) -> R<()> {
        loop {
            let state = self.list(list);
            if state.chain_done || state.chain_starts.len() > want {
                return Ok(());
            }
            let n = state.chain_starts.len();
            let lr = self.memo[list].clone();
            let Ty::Chain { first, next, anchor, adjust, .. } = &lr.ty else { return fail("not a chain") };
            let (first, next, anchor, adjust) = (first.clone(), next.clone(), *anchor, adjust.clone());
            let base = self.anchor_base(list, lr.offset, anchor);
            // Where the first element is, or where the one before this said
            // the next one is. An element with no such field ends the chain
            // rather than failing: a record too short to hold its own pointer
            // is a file cut off, and the records before it are still worth
            // showing.
            //
            // How far what was read reaches goes with every answer, for an
            // overwrite to judge it by. The first offset is read before the
            // list, like any expression of it. A link reaches as far as its
            // own end and as far as whatever placed the element it is in,
            // which counts every link before it.
            let (at, reach) = if n == 0 {
                (self.eval_expr(doc, list, &first)?, self.memo.placed_from(list))
            } else {
                let mut prev = list.to_vec();
                prev.push(n - 1);
                self.resolve(doc, &prev)?;
                if !self.descend(doc, &mut prev, &next)? {
                    // What says there is no link is the element's type, and
                    // nothing here says how far that was read. Walking this
                    // one step again after any edit costs one element.
                    self.end_chain(list, u64::MAX);
                    return Ok(());
                }
                let info = self.value_of(doc, &prev)?;
                let offset_bits = self.memo.get(&prev).expect("resolved").offset;
                let reach = self.memo.placed_from(&prev).max(offset_bits.saturating_add(info.size_bits));
                let v = info.value.as_int().unwrap_or(0);
                // All ones for the width of the field it was read from: the
                // other way a format writes "no more". Judged by that field's
                // width, since 0xffff is a terminator in a 16-bit field and an
                // ordinary offset in a 32-bit one.
                if info.size_bits > 0 && info.size_bits < 127 && v == (1i128 << info.size_bits) - 1 {
                    self.end_chain(list, reach);
                    return Ok(());
                }
                (v, reach)
            };
            // The adjustment moves where the element is read; it does not move
            // the tests above, which are about what the file wrote. And the
            // room is the anchor's, not the file's: a chain followed inside an
            // unpacked run runs to the end of that run, and measuring it
            // against the length of the file it came out of would cut it off
            // wherever the packing happened to leave it.
            let adj = self.eval_expr(doc, list, &adjust)?;
            let bits = base as i128 + (at + adj) * 8;
            let room = self.chain_room(doc, list, anchor);
            let ends = at <= 0
                || bits < 0
                || bits as u64 >= room
                || n >= crate::template::CHAIN_CAP
                || self.list(list).chain_starts.contains(&(bits as u64));
            if ends {
                self.end_chain(list, reach);
                return Ok(());
            }
            // Charged like any other element, so a chain long enough to be
            // worth watching hands the caller its screen back.
            self.spend(bits as u64)?;
            let l = self.list_mut(list);
            l.chain_starts.push(bits as u64);
            l.chain_reach.push(reach);
        }
    }

    /// Mark the chain at `list` as walked to its end, by a read that reaches
    /// as far as `reach`.
    fn end_chain(&mut self, list: &[usize], reach: u64) {
        let l = self.list_mut(list);
        l.chain_done = true;
        l.chain_end_reach = reach;
    }

    /// Every element of the chain at `list`, walked to the end.
    fn chain_starts<S: Source>(&mut self, doc: &Document<S>, list: &[usize]) -> R<Vec<u64>> {
        self.extend_chain_to(doc, list, usize::MAX)?;
        Ok(self.list(list).chain_starts.clone())
    }

    /// Where every child of a list whose children are not laid out one after
    /// another starts, sorted, with the child it belongs to. All three kinds
    /// answer it: a pointer list from its table of offsets, a chain by
    /// following it, a gather by walking to its records. What asks is the
    /// search for the child covering a bit, which for a list in this shape is
    /// a halving rather than a walk through all of them.
    ///
    /// Shared rather than copied. A gather keeps its sorted starts once its
    /// walk is done and hands out the same ones every time; the other two are
    /// still worked out per call.
    fn scattered_starts<S: Source>(
        &mut self,
        doc: &Document<S>,
        list: &[usize],
        lr: &Resolved,
    ) -> R<std::sync::Arc<Vec<(u64, usize)>>> {
        if matches!(lr.ty, Ty::Chain { .. }) {
            let mut starts: Vec<(u64, usize)> =
                self.chain_starts(doc, list)?.into_iter().enumerate().map(|(i, s)| (s, i)).collect();
            starts.sort_unstable();
            return Ok(std::sync::Arc::new(starts));
        }
        if matches!(lr.ty, Ty::Gather { .. }) {
            return self.gather_sorted(doc, list);
        }
        Ok(std::sync::Arc::new(self.pointer_starts(doc, list, lr)?))
    }

    /// Resolve and size children `0..idx` of `parent`, in order, without recursion.
    fn resolve_upto<S: Source>(&mut self, doc: &Document<S>, parent: &[usize], idx: usize) -> R<()> {
        let mut j = self.list(parent).seq_end;
        let mut p = parent.to_vec();
        while j < idx {
            p.push(j);
            self.resolve(doc, &p)?;
            self.size_of(doc, &p)?;
            p.pop();
            j += 1;
            self.list_mut(parent).seq_end = j;
        }
        Ok(())
    }

    /// Unwrap `Sized` and `Switch` wrappers into the type actually parsed here.
    fn effective<S: Source>(
        &mut self,
        doc: &Document<S>,
        path: &[usize],
        name: Name,
        mut ty: Ty,
        offset: u64,
        mut limit: u64,
        space: u32,
    ) -> R<Resolved> {
        let mut declared_size = None;
        let mut sized_how = None;
        let mut origin = false;
        let mut case = CasePath::NONE;
        let mut hops = 0;
        let mut schema_kept = false;
        loop {
            match ty {
                Ty::Named(n) => {
                    hops += 1;
                    if hops > 64 {
                        return fail(format!("type {n} refers to itself with nothing in between"));
                    }
                    match self.template.types.get(&*n) {
                        Some(t) => ty = t.clone(),
                        None => return fail(format!("no type named {n} in this template")),
                    }
                }
                Ty::Sized { size, inner } => {
                    let bytes = self.eval_expr_at(doc, path, &size, Some((offset, limit)))?;
                    if bytes < 0 {
                        return fail("negative size");
                    }
                    let Some(bits) = size::bits_in(bytes).filter(|bits| offset.checked_add(*bits).is_some_and(|end| end <= limit)) else {
                        return fail(format!("field of {bytes} bytes extends beyond its parent"));
                    };
                    limit = offset + bits;
                    declared_size = Some(bits);
                    sized_how = Some(shape::expr_sizing(&size));
                    ty = *inner;
                }
                Ty::SizedBits { bits, inner } => {
                    let n = self.eval_expr_at(doc, path, &bits, Some((offset, limit)))?;
                    if n < 0 {
                        return fail("negative size");
                    }
                    // A code's width is a literal here because the trace
                    // measured it, not because anything in the template chose
                    // it, so the expression cannot say where it came from and
                    // the type inside does. See [`Ty::CodeBits`].
                    sized_how = Some(match &*inner {
                        Ty::CodeBits { width, .. } => *width,
                        _ => shape::expr_sizing(&bits),
                    });
                    let Some(bits) = u64::try_from(n).ok().filter(|bits| offset.checked_add(*bits).is_some_and(|end| end <= limit)) else {
                        return fail(format!("{n} bits run past the end of the container"));
                    };
                    limit = offset + bits;
                    declared_size = Some(bits);
                    ty = *inner;
                }
                // A marker and nothing else: it takes no bytes and bounds
                // nothing, and what it says is where the addresses below it
                // count from.
                Ty::Origin { inner } => {
                    origin = true;
                    ty = *inner;
                }
                Ty::Switch { on, cases, default } => {
                    // The node is not in the memo yet, so where it starts has
                    // to be handed over: a switch that looks at the byte it is
                    // about to read needs to know where that byte is.
                    let v = self.eval_expr_at(doc, path, &on, Some((offset, limit)))?;
                    // Only the case this file takes is cloned; the others
                    // stay shared. A table keyed by position (a pickle's
                    // thousand dtypes) is reached at the position rather than
                    // scanned for; anything else falls back to the scan, and
                    // the key is checked either way so a table with holes in
                    // it cannot answer with the wrong case.
                    let at_index = usize::try_from(v).ok().filter(|&i| cases.get(i).is_some_and(|(k, _)| *k == v));
                    let taken = at_index.or_else(|| cases.iter().position(|(k, _)| *k == v));
                    // The first switch passed is the one the field was
                    // declared as, and each one after it is the case before
                    // it picking another switch.
                    case.push(taken.unwrap_or(cases.len()));
                    ty = match taken.and_then(|i| cases.get(i)) {
                        Some((_, t)) => t.clone(),
                        None => (*default).clone(),
                    };
                }
                // A field the file may not have written. Asked in the frame
                // the field would have been read in, so the question may name
                // an earlier sibling or look at the bytes about to be read.
                Ty::When { cond, inner } => {
                    if self.eval_expr_at(doc, path, &cond, Some((offset, limit)))? != 0 {
                        ty = *inner;
                        continue;
                    }
                    // Absent: no bytes, nothing inside, and nowhere to read.
                    // The node keeps the `When` as its type, which is the one
                    // thing that only ever happens when the field is not
                    // there, so `NodeInfo::absent` is exact without anything
                    // else having to be remembered.
                    return Ok(Resolved {
                        name,
                        ty: Ty::When { cond, inner },
                        offset,
                        lsb: false,
                        limit: offset,
                        declared_size: Some(0),
                        sized_how: Some(shape::Sizing::Nothing),
                        origin,
                        size: Some(0),
                        computed: None,
                        space,
                        payload: None,
                        machinery: false,
                        elsewhere: false,
                        aside: false,
                        trace_kind: None,
                        case,
                    });
                }
                Ty::Match { on, cases, default } => {
                    let v = self.text_at(doc, path, &on, Some((offset, limit)))?;
                    let taken = cases.iter().position(|(k, _)| *k == v);
                    case.push(taken.unwrap_or(cases.len()));
                    ty = match taken.and_then(|i| cases.get(i)) {
                        Some((_, t)) => t.clone(),
                        None => (*default).clone(),
                    };
                }
                // A switch whose cases are in the file. The key is worked out
                // in the frame the node is read in, as a switch's expression
                // is, and what the builder made of it is read here as the
                // case would be. What it made may be another wrapper, and the
                // loop goes on through that too.
                Ty::Schema { kind, table, key } => {
                    hops += 1;
                    if hops > 64 {
                        return fail(format!("a {kind} schema was built as another schema with nothing in between"));
                    }
                    let (built, slot) = self.schema_type(doc, path, &kind, &table, &key, (offset, limit), declared_size.is_some())?;
                    // Kept with the node, for the panel that asks later where
                    // its type was described: by then a switch round the
                    // schema has chosen, and the declaration no longer says.
                    // The outermost, which is the one declared.
                    if !schema_kept {
                        schema_kept = true;
                        self.memo.remember_schema(path, schema::Declared::new(table, key, slot));
                    }
                    ty = built.ty.clone();
                }
                other => {
                    let lsb = low_bit_first(&other, offset);
                    return Ok(Resolved {
                        name,
                        ty: other,
                        offset,
                        lsb,
                        limit,
                        declared_size,
                        sized_how,
                        origin,
                        size: None,
                        computed: None,
                        space,
                        payload: None,
                        machinery: false,
                        elsewhere: false,
                        aside: false,
                        trace_kind: None,
                        case,
                    });
                }
            }
        }
    }

    /// Open the stream at `path`, or say why it would not open. Done once per
    /// node: a stream is unpacked when something first asks what is inside it,
    /// and the answer is kept until the memo is thrown away.
    ///
    /// The bytes have to be read before anything can be decided, so this
    /// reports `Pending` like any other read. Everything after that is an
    /// answer rather than an error: a stream that will not open is a fact
    /// about the file, and it should not take the listing down with it.
    pub(super) fn open_space_at<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<space::Opened> {
        if let Some(known) = self.spaces.get(path) {
            return Ok(known);
        }
        self.resolve(doc, path)?;
        let size = self.size_of(doc, path)?;
        let r = self.memo[path].clone();
        if !matches!(r.ty, Ty::Decoded { .. }) {
            return fail("not a decoded stream");
        }
        // What the file says it was packed with, which for one codec is three
        // numbers written in its header rather than a fact about the format.
        // A template that named a field holding none of them has said
        // something it cannot mean, and the run stays bytes with the reason on
        // it, the way a stream that will not unpack does.
        let Some(codec) = self.codec_at(doc, path)? else {
            self.spaces.refuse(path, Refusal::Settings);
            return Ok(space::Opened::Refused(Refusal::Settings));
        };
        // No decoder reads half a byte, and a compressed run that does not
        // start on one is a template saying something it cannot mean.
        if r.offset % 8 != 0 || size % 8 != 0 {
            self.spaces.refuse(path, Refusal::Unaligned);
            return Ok(space::Opened::Refused(Refusal::Unaligned));
        }
        // A run of no bytes opens into no bytes. Not a refusal: an LZ4 frame's
        // end mark is a block of nothing, and saying it would not unpack would
        // be saying something went wrong where nothing did.
        if size == 0 {
            return Ok(space::Opened::Space(self.spaces.add(path, Vec::new(), crate::codec::Trace::default(), codec)));
        }
        // A run that can be indexed is held to the limit of the way its pass
        // reads it, which `index_pass` decides; any other is read whole.
        if !crate::codec::lazy::can_index(codec) && size / 8 > crate::codec::CAP_BYTES as u64 {
            self.spaces.refuse(path, Refusal::TooLargeCopy);
            return Ok(space::Opened::Refused(Refusal::TooLargeCopy));
        }
        // Deflate, zlib, gzip, zstd and xz are decoded whole when they fit and
        // indexed when they do not, and an index is shared by every node over
        // the same run. The pass over each of them is done a step at a time
        // (`lazy::can_step`). See `codec::lazy`.
        if crate::codec::lazy::can_index(codec) {
            let key = (r.space, r.offset, size);
            if let Some(index) = self.spaces.indexed(key, codec) {
                return Ok(space::Opened::Space(self.spaces.add_lazy(path, index)));
            }
            return Ok(match self.index_run(doc, key, codec, false)? {
                Ok(crate::codec::lazy::Decoded::Whole(bytes, trace)) => space::Opened::Space(self.spaces.add(path, bytes, trace, codec)),
                Ok(crate::codec::lazy::Decoded::Indexed(index)) => {
                    let index = std::sync::Arc::new(index);
                    self.spaces.keep_index(key, codec, index.clone());
                    space::Opened::Space(self.spaces.add_lazy(path, index))
                }
                Err(why) => {
                    self.spaces.refuse(path, why);
                    space::Opened::Refused(why)
                }
            });
        }
        // The settings first: the run is read a window at a time across goes
        // when it is long (see `gather_run`), and its copy is handed over
        // once it is complete, so nothing that could still wait for bytes
        // should come after it.
        let Some(settings) = self.settings_at(doc, path, &r)? else {
            self.spaces.refuse(path, Refusal::Settings);
            return Ok(space::Opened::Refused(Refusal::Settings));
        };
        if r.offset.checked_add(size).is_none_or(|end| end > r.limit) {
            return fail("field extends beyond its parent");
        }
        let gathered = match r.lsb {
            true => Ok(self.read(doc, &r, r.offset, size)?),
            false => self.gather_run(doc, r.space, r.offset, size)?,
        };
        let packed = match gathered {
            Ok(packed) => packed,
            Err(why) => {
                self.spaces.refuse(path, why);
                return Ok(space::Opened::Refused(why));
            }
        };
        Ok(match crate::codec::decode_traced_with(codec, &packed, &settings) {
            Ok((bytes, trace)) => {
                let id = self.spaces.add(path, bytes, trace, codec);
                if codec == crate::codec::Codec::HexOrDash {
                    self.spaces.set_unknown(id, crate::codec::hex::unknown(&packed));
                }
                space::Opened::Space(id)
            }
            Err(why) => {
                self.spaces.refuse(path, why);
                space::Opened::Refused(why)
            }
        })
    }

    /// Which codec the `Decoded` node at `path` was packed with, once the
    /// numbers a template named have been read out of the file.
    ///
    /// [`Packing::Fixed`] is nearly all of them and costs nothing. `Lzma1`
    /// reads three fields, which is the point of the whole arrangement: a 7z
    /// coder writes how it packed a stream into the archive's header, so the
    /// codec is a property of the file and not of the format.
    ///
    /// The expressions are worked out where the node stands, as a size or a
    /// count would be, so they reach what was declared before it or what it
    /// sits inside. Nothing when one of them will not resolve or holds a
    /// number the codec cannot take: a run packed a way this cannot work out
    /// is a run that stays bytes.
    ///
    /// A name that is not there is one of the ways that happens, and it must
    /// answer nothing rather than fail. The field holding the settings is
    /// often chosen by a switch on what the file says the codec is, so the
    /// template naming it is right for the archives that have it and names
    /// nothing in the ones that do not: a 7z header packed with `copy` writes
    /// no properties at all. A run whose reason to stay bytes took the whole
    /// listing down with it would be the one refusal that is worse than the
    /// bytes. `Pending` is not one of these and is passed on, as everywhere:
    /// bytes that have not arrived are asked for again.
    ///
    /// Out of line, since opening a stream is on the way down through every
    /// node that asks how many children a stream has, and the numbers worked
    /// out here would otherwise sit in that frame at every level.
    #[inline(never)]
    pub(super) fn codec_at<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Option<crate::codec::Codec>> {
        let Some(Ty::Decoded { codec, .. }) = self.memo.get(path).map(|r| r.ty.clone()) else { return Ok(None) };
        macro_rules! number {
            ($e:expr) => {
                match self.eval_expr(doc, path, $e) {
                    Ok(v) => v,
                    Err(e) if e.interrupted() => return Err(e),
                    Err(_) => return Ok(None),
                }
            };
        }
        Ok(match codec {
            Packing::Fixed(c) => Some(c),
            Packing::Lzma1 { props, dict_size, unpacked } => {
                let props = number!(&props);
                let dict = number!(&dict_size);
                let out = match unpacked {
                    Some(e) => Some(number!(&e)),
                    None => None,
                };
                let (Ok(props), Ok(dict_size)) = (u8::try_from(props), u32::try_from(dict)) else {
                    return Ok(None);
                };
                let unpacked = match out {
                    Some(n) => match u64::try_from(n) {
                        Ok(n) => Some(n),
                        Err(_) => return Ok(None),
                    },
                    None => None,
                };
                Some(crate::codec::Codec::Lzma1 { props, dict_size, unpacked })
            }
            Packing::Rar5 { dictionary, unpacked } => {
                let dict = number!(&dictionary);
                let out = number!(&unpacked);
                // The header spends four bits on the dictionary and counts
                // powers of two up from 128K, so this is 17 to 32 and a number
                // outside it did not come from that field.
                let (Ok(dict), Ok(unpacked)) = (u8::try_from(dict), u64::try_from(out)) else {
                    return Ok(None);
                };
                if dict > 15 {
                    return Ok(None);
                }
                Some(crate::codec::Codec::Rar5 { window_bits: 17 + dict, unpacked })
            }
            Packing::PngScanlines(h) => {
                let numbers = [number!(&h.width), number!(&h.height), number!(&h.bit_depth), number!(&h.color_type), number!(&h.interlace)];
                png_scanlines(numbers)
            }
            // The settings are bytes, read when the run is opened. See
            // `settings_at`.
            Packing::JpegScan { .. } => Some(crate::codec::Codec::JpegBaseline),
        })
    }

    /// The bytes a `Decoded` node's codec takes its settings from, for a
    /// packing whose settings are written elsewhere as bytes rather than as
    /// numbers. Empty for every other packing.
    ///
    /// A JPEG scan's are every segment of the image before it: from where the
    /// template says the segments start to where the run does, which takes in
    /// the scan's own header. Nothing when the expression will not resolve or
    /// points past the run, which is a run whose settings nothing says.
    fn settings_at<S: Source>(&mut self, doc: &Document<S>, path: &[usize], r: &Resolved) -> R<Option<Vec<u8>>> {
        let Ty::Decoded { codec: Packing::JpegScan { segments }, .. } = &r.ty else { return Ok(Some(Vec::new())) };
        let from = match self.eval_expr(doc, path, &segments.clone()) {
            Ok(v) => v,
            Err(e) if e.interrupted() => return Err(e),
            Err(_) => return Ok(None),
        };
        let Ok(from) = u64::try_from(from) else { return Ok(None) };
        let (from, to) = (from * 8, r.offset);
        if from > to || to - from > crate::codec::CAP_BYTES as u64 * 8 {
            return Ok(None);
        }
        Ok(Some(self.read_in(doc, r.space, from, to - from)?))
    }

    /// Open the `Decoded` node at `path` of space `space` as a document of its
    /// own, and say which space that is. Nothing when the stream would not
    /// open, which is a fact about the file rather than an error.
    ///
    /// Done once per node: asking again for a stream already open hands back
    /// the space it opened. `space` is 0 for a node of the file, and the id of
    /// an already-open space for a stream inside a stream, which is how a zip
    /// inside a gzip is reached.
    pub fn open_space<S: Source>(
        &mut self,
        doc: &Document<S>,
        space: SpaceId,
        path: &[usize],
    ) -> R<Option<SpaceId>> {
        if let Some(id) =
            self.open.iter().flatten().find(|s| s.parent == space && s.path == path).map(|s| s.id)
        {
            return Ok(Some(id));
        }
        // The run is unpacked by whichever reading holds it: the file's own,
        // or the one over the space it sits in, or, for a space read where it
        // was declared, the reading that one is read in, further down. A space
        // with a reading is taken out of the registry for the length of the
        // call, since that reading is about to be asked to do work.
        let within = match space {
            0 => View { reading: 0, root: Vec::new() },
            id => match self.space(id) {
                None => return fail("no such space"),
                Some(held) => held.view().cloned().unwrap_or(View { reading: id, root: Vec::new() }),
            },
        };
        let at = [within.root.as_slice(), path].concat();
        let kept = self.unopened.take_if(|(s, p, _)| *s == space && p == path).map(|(_, _, unpacked)| unpacked);
        let unpacked = match (kept, within.reading) {
            (Some(kept), _) => Some(kept),
            (None, 0) => self.unpack(doc, &at)?,
            (None, id) => {
                let mut held = self.take(id).expect("a space that was just there");
                let got = match held.reading() {
                    Some((ev, sub)) => ev.unpack(sub, &at),
                    None => unreachable!("a view is always into a space with a reading of its own"),
                };
                self.put(held);
                got?
            }
        };
        let Some(unpacked) = unpacked else { return Ok(None) };
        let name = unpacked.name.as_ref().map(|held| held.text.as_str());
        let (template, recognised) = match self.template_for(&unpacked.inner, &unpacked.source, name) {
            Ok(found) => found,
            Err(e) => {
                if e.interrupted() {
                    self.unopened = Some((space, path.to_vec(), unpacked));
                }
                return Err(e);
            }
        };
        let Unpacked { source, trace, codec, runs, run, name, .. } = unpacked;
        // A template the stream declared reads the stream where it was
        // declared, under the node that holds what the stream opened to. One
        // that came from looking at the bytes needs nothing outside them.
        let view = (!recognised).then(|| View { reading: within.reading, root: [at.as_slice(), &[0]].concat() });
        let id = self.open.len() as SpaceId + 1;
        self.open.push(Some(Box::new(space::Space::new(
            id,
            space,
            path.to_vec(),
            codec,
            source,
            trace,
            runs,
            run,
            template,
            view,
            name,
        ))));
        Ok(Some(id))
    }

    /// The bytes and the trace of the stream at `path`, or nothing when it
    /// would not open. The step every `open_space` starts with, whichever
    /// reading is being asked.
    fn unpack<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Option<Unpacked>> {
        self.resolve(doc, path)?;
        // Before the stream is unpacked, which can take many goes: a name
        // whose bytes are not loaded yet is asked for again from here, with
        // nothing unpacked twice.
        let name = self.held_name(doc, path)?;
        // A stream joined from parts is read a part at a time where it is
        // declared, and held whole only here, when it is to be a document of
        // its own. Past the cap a decoded stream has, it is read a part at a
        // time here too, each part through a handle onto where its bytes are,
        // or from a copy where no handle reaches them, and refused when the
        // copies come to more than the cap. It still reads a part at a time
        // in the listing either way, so the refusal is kept apart from the
        // stream's own opening.
        if let Ty::Stitched { inner, .. } = self.memo[path].ty.clone() {
            return Ok(match self.join_whole(doc, path)? {
                Ok(stitch::Joining::Whole(whole)) => Some(Unpacked {
                    source: match whole.holes.is_empty() {
                        true => space::SpaceSource::Whole(std::sync::Arc::new(whole.bytes)),
                        false => space::SpaceSource::Holed(std::sync::Arc::new(space::Holed::new(std::sync::Arc::new(whole.bytes), whole.holes))),
                    },
                    trace: whole.trace,
                    codec: crate::codec::Codec::Stored,
                    inner: *inner,
                    runs: whole.runs,
                    run: None,
                    name,
                }),
                Ok(stitch::Joining::Lazy { joined, runs }) => Some(Unpacked {
                    source: space::SpaceSource::Joined(joined),
                    trace: crate::codec::Trace::default(),
                    codec: crate::codec::Codec::Stored,
                    inner: *inner,
                    runs,
                    run: None,
                    name,
                }),
                Err(why) => {
                    self.spaces.refuse_whole(path, why);
                    None
                }
            });
        }
        let id = match self.open_space_at(doc, path)? {
            space::Opened::Space(id) => id,
            space::Opened::Refused(_) => return Ok(None),
        };
        let Ty::Decoded { inner, .. } = self.memo[path].ty.clone() else {
            return fail("not a decoded stream");
        };
        let Some(codec) = self.codec_at(doc, path)? else { return Ok(None) };
        // Where the run is, which the trace does not know: it counts from the
        // run's first bit, wherever in the reading's document that is.
        let run_bits = self.size_of(doc, path)?;
        let placed = &self.memo[path];
        let run = space::SingleRun { run_space: placed.space, run_offset_bits: placed.offset, run_bits };
        // A run too large to hold whole keeps no trace of its own; the space
        // makes one a span at a time.
        if let Some(index) = self.spaces.lazy(id) {
            return Ok(Some(Unpacked {
                source: space::SpaceSource::Lazy(index.clone()),
                trace: crate::codec::Trace::default(),
                codec,
                inner: (*inner).clone(),
                runs: Vec::new(),
                run: Some(run),
                name,
            }));
        }
        let (Some(bytes), Some(trace)) = (self.spaces.buf(id), self.spaces.trace(id)) else {
            return fail("this stream is no longer open");
        };
        Ok(Some(Unpacked {
            source: match self.spaces.unknown_in(id) {
                [] => space::SpaceSource::Whole(bytes.clone()),
                unknown => space::SpaceSource::Holed(std::sync::Arc::new(space::Holed::new(bytes.clone(), unknown.iter().map(space::unknown_digits).collect()))),
            },
            trace: trace.clone(),
            codec,
            inner: (*inner).clone(),
            runs: Vec::new(),
            run: Some(run),
            name,
        }))
    }

    /// How far the pass this go ran out of allowance in has got, or the pass
    /// that waits for bytes of the file: an index pass over a large
    /// compressed stream, or the walk measuring where a gzip member's stream
    /// ends. That is the stream the call that just handed back `Busy`, or the
    /// `Pending` of an index pass reading its run a window at a time, waits
    /// on, so asked right after the call, it is that call's stream and not
    /// one another call carried on in between. Nothing when this go has not
    /// run out or waited in a pass, and from `begin_slice` on until it does.
    /// See [`Unpacking`].
    pub fn unpacking(&self) -> Option<Unpacking> {
        self.go.waits_on()
    }

    /// Why the stream at `path` of the file did not open as a document of its
    /// own, when [`Evaluator::open_space`] was asked and answered nothing.
    ///
    /// A `Decoded` stream says so on its node as well, since a stream that
    /// will not unpack is not read at all. A joined stream says so only here:
    /// one too long to hold whole is still read a part at a time where it is
    /// declared, and its node reads as it did.
    pub fn open_refusal(&self, path: &[usize]) -> Option<Refusal> {
        match self.spaces.get(path) {
            Some(space::Opened::Refused(why)) => Some(why),
            _ => self.spaces.whole_refusal(path),
        }
    }

    /// What a space's bytes read as: what the stream's own template said, or,
    /// when that said only that they are bytes, whatever they turn out to be.
    ///
    /// This is what makes a gzip of a tar open as a tar. A template that says
    /// something more than "bytes" is believed: a ROOT record's object is an
    /// object whatever a sniffer would make of the first four bytes of it.
    ///
    /// The bytes looked at are the stream's first 36 KiB, or as many as one
    /// read of the stream may ask for when that is less
    /// ([`Source::resident_limit`]), which only a test's small store makes
    /// it. A stream read through an index or through handles onto the file
    /// may find chunks of the file missing, and then this answers `Pending`
    /// with them rather than look at zeroes. A stream the decoder refuses is
    /// looked at as zeroes, as before.
    ///
    /// `name` is what the stream holds is called, when the file or the
    /// document's own name says (see [`Evaluator::held_name`]), and settles
    /// what the bytes alone cannot: a TGA, which has no signature, or a Rubin
    /// alert, whose first five bytes are a zero and a schema number.
    fn template_for(&self, inner: &Ty, source: &space::SpaceSource, name: Option<&str>) -> R<(Template, bool)> {
        if says_only_bytes(inner) {
            let len = source.len_bytes();
            let mut head = vec![0u8; len.min(0x9000).min(source.resident_limit().unwrap_or(u64::MAX)) as usize];
            match source.read(0, &mut head) {
                Err(crate::codec::lazy::ReadError::Missing(missing)) => return Err(EvalError::Pending(missing)),
                // A part of a joined stream that will not unpack reads as
                // zeroes, and zeroes are not what the stream holds: only
                // the bytes before it are looked at.
                Err(crate::codec::lazy::ReadError::Refused(_)) => {
                    let readable = source.unreadable(0, head.len() as u64).map_or(0, |u| u.at);
                    head.truncate(readable as usize);
                }
                Ok(()) => {}
            }
            let found = match name {
                Some(name) => crate::formats::sniff_named(&head, len, name),
                None => crate::formats::sniff(&head, len),
            };
            if let Some(found) = found {
                if let Some(t) = crate::formats::template(found) {
                    return Ok((t, true));
                }
            }
        }
        let mut t = Template::new(&self.template.name, inner.clone());
        // The stream's fields may name types the file's template declared, and
        // a reading that does not know them cannot place them.
        t.types = self.template.types.clone();
        // Same for what runs the format: these are the file's own fields read
        // in a space of their own, so a field of them asking what the file
        // builds is asking the same question it would have asked outside.
        t.deducer = self.template.deducer.clone();
        // And for what builds the types the file describes, which a stream
        // holding a record typed that way asks the same way the file does.
        t.schemas = self.template.schemas.clone();
        Ok((t, false))
    }

    /// The bytes of the address space an offset counts in, which is the
    /// numbering [`NodeInfo::space`] and a [`FrameCell`]'s address use. 0 is
    /// the file, whose bytes the caller already has.
    ///
    /// Not the same numbering as [`Evaluator::space`]: that one is the
    /// readings opened as documents of their own, and this is the buffers the
    /// addresses in this reading belong to. Nothing for a space that was never
    /// opened, and for one joined from parts, which holds no whole buffer.
    pub fn space_bytes(&self, space: u32) -> Option<&[u8]> {
        self.spaces.buf(space).map(|b| b.as_slice())
    }

    /// What the decoder recorded while unpacking the space numbered `space`,
    /// in the same numbering as [`Self::space_bytes`]: which bits of the run it
    /// was unpacked from made which of its bytes. Nothing for a space that was
    /// never opened, and for one joined from parts, which each have their own.
    pub fn space_trace(&self, space: u32) -> Option<&crate::codec::Trace> {
        self.spaces.trace(space)
    }

    /// A space this reading has opened.
    pub fn space(&self, id: SpaceId) -> Option<&Space> {
        self.open.get(id.checked_sub(1)? as usize)?.as_deref()
    }

    /// A space this reading has opened, to ask something of.
    pub fn space_mut(&mut self, id: SpaceId) -> Option<&mut Space> {
        self.open.get_mut(id.checked_sub(1)? as usize)?.as_deref_mut()
    }

    /// The node at `path` of the tab over space `id`, as the tab reads it:
    /// counted from the front of the stream and in the tab's own bytes. `doc`
    /// is the file, which a stream read where it was declared is read in.
    /// See [`Tab`].
    pub fn tab_node<S: Source>(&mut self, doc: &Document<S>, id: SpaceId, path: &[usize]) -> R<NodeInfo> {
        let Some(space) = self.space(id) else { return fail("no such space") };
        match space.view().cloned() {
            Some(View { reading: 0, root }) => Tab::new(self, doc, root).node(path),
            // A space with a reading of its own, or a stream declared inside
            // one, which is read in that one.
            view => {
                let (reading, root) = view.map_or((id, Vec::new()), |v| (v.reading, v.root));
                let mut held = self.take(reading).expect("a space that was just there");
                let got = match held.reading() {
                    Some((ev, sub)) => Tab::new(ev, sub, root).node(path),
                    None => unreachable!("a view is always into a space with a reading of its own"),
                };
                self.put(held);
                got
            }
        }
    }

    /// Every space open, in the order they were opened.
    pub fn spaces_open(&self) -> impl Iterator<Item = &Space> {
        self.open.iter().flatten().map(|s| &**s)
    }

    /// Which step of a decoding produced a byte of `space`, counted in bits of
    /// the run it was read from. [`Space::run`] says where that run is for a
    /// stream unpacked from one, and [`Evaluator::run_at`] for a stream joined
    /// from several, whose step is its part's own.
    ///
    /// A stream read through an index makes the step's trace from its
    /// compressed run, and answers `Pending` with the chunks of the file the
    /// run is missing.
    pub fn map_out(&self, space: SpaceId, byte: u64) -> R<Option<crate::codec::Step>> {
        match self.space(space) {
            Some(s) => s.map_out(byte).map_err(EvalError::Pending),
            None => Ok(None),
        }
    }

    /// Which step read a bit of the run `space` was unpacked from. `bit` is a
    /// bit of the space the run is a field of, which is where the stream was
    /// declared, and not a bit of the run. `Pending` as for
    /// [`Evaluator::map_out`].
    pub fn map_in(&self, space: SpaceId, bit: u64) -> R<Option<crate::codec::Step>> {
        match self.space(space) {
            Some(s) => s.map_in(bit).map_err(EvalError::Pending),
            None => Ok(None),
        }
    }

    /// Which run a byte of `space` was read from, when `space` is a stream
    /// joined from several: the run a step [`Evaluator::map_out`] gives counts
    /// its bits from. Nothing for a stream unpacked from one run.
    pub fn run_at(&self, space: SpaceId, byte: u64) -> Option<&JoinedRun> {
        self.space(space)?.run_at(byte)
    }

    fn take(&mut self, id: SpaceId) -> Option<Box<Space>> {
        self.open.get_mut(id.checked_sub(1)? as usize)?.take()
    }

    fn put(&mut self, space: Box<Space>) {
        let at = space.id as usize - 1;
        self.open[at] = Some(space);
    }

    /// Where a `Traced` node's child sits, which is where the decoder said it
    /// read it. Nothing is walked and nothing is measured: a step knows its
    /// own bits, so element a million of a symbol run is one lookup.
    #[inline(never)]
    fn place_traced(
        &mut self,
        parent: &[usize],
        pr: &Resolved,
        part: TracedPart,
        idx: usize,
    ) -> R<Option<Place>> {
        let Some((base, blocks)) = self.blocks_for(parent) else {
            return fail("this stream is no longer open");
        };
        let place = |name: String, ty: Ty, at: u64, trace_kind: Option<TraceKind>| {
            Ok(Some(Place { name: Name::Field(name.into()), ty, offset: base + at, limit: pr.limit, space: pr.space, machinery: false, elsewhere: false, aside: false, trace_kind }))
        };
        // What sort of node each child is, chosen here from the step or the
        // row and never from the name. See `codec::tracekind`.
        let family = blocks.family();
        let row_kind = |role| family.and_then(|f| TraceKind::of(f, role));
        let step_kind = |step: &crate::codec::Step, outside_units| family.and_then(|f| TraceKind::of(f, f.step_role(step.kind, outside_units)));
        use crate::codec::tracekind::Role;
        // A JPEG scan's trace, which is the one kind with units.
        let units = blocks.whole().filter(|t| !t.units().is_empty());
        match part {
            TracedPart::Blocks => {
                let Some(block) = blocks.get(idx as u64)? else { return fail("no such block") };
                let at = block.in_bits.start;
                place(blocks.name(&block), Ty::Traced { part: TracedPart::Block(idx as u32) }, at, row_kind(Role::Block))
            }
            // A JPEG MCU: its 8×8 blocks, and the padding and restart marker
            // after them.
            TracedPart::Block(i) if units.is_some_and(|t| t.blocks().get(i as usize).is_some()) => {
                let trace = units.expect("a trace with units");
                let view = traced::UnitsView::of(trace, i).expect("a trace with units");
                match view.child(idx) {
                    Some(traced::UnitsChild::Unit(j)) => {
                        let unit = &trace.units()[j];
                        let at = trace.step(unit.steps.start as usize).map_or(0, |s| s.in_bits.start);
                        place(traced::unit_name(trace, unit), Ty::Traced { part: TracedPart::Unit(j as u32) }, at, row_kind(Role::Unit))
                    }
                    Some(traced::UnitsChild::Step(k)) => {
                        let step = trace.step(k as usize).expect("in range");
                        let (name, ty) = traced::unit_step_ty(&step, trace.stuffed_in(step.in_bits.clone()), true);
                        place(name, ty, step.in_bits.start, step_kind(&step, true))
                    }
                    None => fail("no such field"),
                }
            }
            TracedPart::Unit(j) => {
                let Some(trace) = units else { return fail("no such block") };
                let Some(unit) = trace.units().get(j as usize) else { return fail("no such block") };
                let k = unit.steps.start as usize + idx;
                if k >= unit.steps.end as usize {
                    return fail("no such code");
                }
                let step = trace.step(k).expect("in range");
                let (name, ty) = traced::unit_step_ty(&step, trace.stuffed_in(step.in_bits.clone()), false);
                place(name, ty, step.in_bits.start, step_kind(&step, false))
            }
            TracedPart::Block(i) => {
                let Some((trace, j)) = blocks.trace_of(i)? else { return fail("no such block") };
                let trace = &*trace;
                let Some(view) = traced::BlockView::of(trace, j) else { return fail("no such block") };
                let head = view.head.len();
                if idx < head {
                    let step = trace.step(view.head.start as usize + idx).expect("in range");
                    let (name, ty) = traced::head_field(&step, family);
                    place(name, ty, step.in_bits.start, step_kind(&step, false))
                } else if idx == head && view.block.kind == crate::codec::BlockKind::Scanline && view.symbols.len() == 1 {
                    // A scanline's one payload step is its filtered row, and a
                    // run of one row under a row of its own would be a level
                    // with nothing to open. So the row is the block's last
                    // field, beside the filter byte that says how to read it.
                    let step = trace.step(view.symbols.start as usize).expect("in range");
                    let (name, ty) = traced::symbol_ty(&step, view.block.kind);
                    place(name, ty, step.in_bits.start, step_kind(&step, false))
                } else if idx == head && !view.symbols.is_empty() {
                    let at = view.symbols_at(trace);
                    // RFC 1951's own word: the block is a sequence of codes,
                    // each of which stands for a symbol. Calling the run
                    // "symbols" meant the tooltip over a nine-bit code said
                    // `symbol 0` about a thing that is alphabet symbol 77.
                    place("codes".into(), Ty::Traced { part: TracedPart::Symbols(i) }, at, row_kind(Role::Codes))
                } else {
                    fail("no such field")
                }
            }
            TracedPart::Symbols(i) => {
                let Some((trace, j)) = blocks.trace_of(i)? else { return fail("no such block") };
                let trace = &*trace;
                let Some(view) = traced::BlockView::of(trace, j) else { return fail("no such block") };
                let k = view.symbols.start as usize + idx;
                if k >= view.symbols.end as usize {
                    return fail("no such symbol");
                }
                let step = trace.step(k).expect("in range");
                let (name, ty) = traced::symbol_ty(&step, view.block.kind);
                place(name, ty, step.in_bits.start, step_kind(&step, false))
            }
        }
    }

    /// The trace behind a `Traced` node, and where the run it describes starts.
    ///
    /// Found by walking up to the stream that opened it, the same way a space
    /// is: a `Traced` node is always inside one, and the trace belongs to the
    /// stream rather than to the node.
    pub(super) fn trace_for(&self, path: &[usize]) -> Option<(u64, &crate::codec::Trace)> {
        for k in (0..=path.len()).rev() {
            let Some(r) = self.memo.get(&path[..k]) else { continue };
            if matches!(r.ty, Ty::Decoded { .. }) {
                let space::Opened::Space(id) = self.spaces.get(&path[..k])? else { return None };
                return Some((r.offset, self.spaces.trace(id)?));
            }
        }
        None
    }

    /// Whether this node is one of the fields a trace laid down, which is the
    /// `blocks` child of a stream and everything under it.
    pub(super) fn is_trace_field(&self, path: &[usize]) -> bool {
        (0..path.len()).any(|k| {
            path[k] == 1 && matches!(self.memo.get(&path[..k]).map(|r| &r.ty), Some(Ty::Decoded { .. }))
        })
    }

    /// Whether a stream's trace has anything to show, which decides whether
    /// the stream has a `blocks` child at all. zstd and xz are traced at the
    /// block and have no blocks to open, so they do not get one.
    pub(super) fn has_blocks(&self, path: &[usize]) -> bool {
        self.blocks_for(path).is_some_and(|(_, b)| b.len() > 0)
    }

    /// How many bits space `space` holds, which for 0 is the file's length.
    pub(super) fn len_in<S: Source>(&self, doc: &Document<S>, space: SpaceId) -> u64 {
        match space {
            0 => doc.len_bits(),
            other => self.spaces.len_bits(other),
        }
    }

    /// Which address space a read at `path` belongs to.
    ///
    /// The node's own, when it has been resolved. While it is still being
    /// placed it is not in the memo yet and the answer comes from the nearest
    /// ancestor that is, by the same rule `place_child` follows: below a
    /// stream the space is the one that stream opened, and an offset counted
    /// from the start of the file means the file.
    pub(super) fn space_at(&self, path: &[usize]) -> u32 {
        for k in (0..=path.len()).rev() {
            let Some(r) = self.memo.get(&path[..k]) else { continue };
            if k == path.len() {
                return r.space;
            }
            if matches!(r.ty, Ty::Decoded { .. }) {
                // The stream's second child is what the decoder read, which is
                // bits of the run and so of the space the run is in. Only the
                // first child is on the other side of the codec.
                if path.get(k) == Some(&1) {
                    return r.space;
                }
                return match self.spaces.get(&path[..k]) {
                    Some(space::Opened::Space(id)) => id,
                    _ => r.space,
                };
            }
            // A stitched stream has no second child: everything below it is
            // in the space its parts make.
            if matches!(r.ty, Ty::Stitched { .. }) {
                return match self.spaces.get(&path[..k]) {
                    Some(space::Opened::Space(id)) => id,
                    _ => r.space,
                };
            }
            if matches!(
                r.ty,
                Ty::At { anchor: Anchor::File, .. }
                    | Ty::PointerList { anchor: Anchor::File, .. }
                    | Ty::Gather { anchor: Anchor::File, .. }
            ) {
                return 0;
            }
            return r.space;
        }
        0
    }

    /// The value of a named field directly inside the struct at `path`, as a
    /// number, or nothing when it has no numeric reading.
    fn child_int<S: Source>(&mut self, doc: &Document<S>, path: &[usize], field: &str) -> R<Option<i128>> {
        // Asked rather than assumed. The memo is a cache and a walk that has
        // moved past this node may have given it back, so a reading that finds
        // it gone opens it again instead of indexing into nothing.
        self.resolve(doc, path)?;
        let idx = match &self.memo[path].ty {
            Ty::Struct(s) => s.fields.iter().position(|f| *f.name == *field),
            _ => None,
        };
        let Some(idx) = idx else { return fail(format!("no field named {field}")) };
        let mut p = path.to_vec();
        p.push(idx);
        Ok(self.value_of(doc, &p)?.value.as_int())
    }

    /// Raw bytes of a named field directly inside the struct at `path`.
    fn child_raw_bytes<S: Source>(&mut self, doc: &Document<S>, path: &[usize], field: &str) -> R<Vec<u8>> {
        // The same: opened again if a walk has given it back. See `child_int`.
        self.resolve(doc, path)?;
        let idx = match &self.memo[path].ty {
            Ty::Struct(s) => s.fields.iter().position(|f| *f.name == *field),
            _ => None,
        };
        let Some(idx) = idx else { return fail(format!("no field named {field}")) };
        let mut p = path.to_vec();
        p.push(idx);
        self.resolve(doc, &p)?;
        let size = self.size_of(doc, &p)?;
        let r = self.memo[&p].clone();
        self.read(doc, &r, r.offset, size)
    }
}

/// The codec a PNG's scanlines are unfiltered with, from the five numbers of
/// its header: width, height, bit depth, colour type and interlace method.
/// Nothing for a header no decoder would read. Out of line, since
/// [`Evaluator::codec_at`] is on the way down through every stream.
#[inline(never)]
fn png_scanlines([w, h, depth, colour, interlace]: [i128; 5]) -> Option<crate::codec::Codec> {
    let bits = crate::codec::scanlines::bits_per_pixel(depth, colour)?;
    let (width, height) = (u32::try_from(w).ok()?, u32::try_from(h).ok()?);
    // Nought is not a size, and 2^31 and over is not a PNG's.
    if width == 0 || height == 0 || width > i32::MAX as u32 || height > i32::MAX as u32 || !(0..=1).contains(&interlace) {
        return None;
    }
    Some(crate::codec::Codec::PngScanlines { width, height, bits_per_pixel: bits, interlace: interlace == 1 })
}

/// The word every branch of a choice is counted by, where they all have the
/// same one: the cases of a PNG pixel are four different structures and every
/// one of them is a pixel. None when any branch has no word or another word.
/// The zero-length filler gets no vote, as in [`Ty::agreed_case`].
/// Why `text` cannot be written into a JSON string whose reading is hex
/// digits, when it cannot: a character that is not a hex digit, or an odd
/// number of them. Nothing for any other JSON value.
#[cold]
#[inline(never)]
fn not_hex_digits(shape: json::Shape, schema: &Option<std::sync::Arc<JsonSchema>>, text: &str) -> Option<String> {
    crate::codec::hex::fault_in(reads_as_hex(shape, schema)?, text.as_bytes()).map(|f| encode::json_hex_msg(&f.message()))
}

/// The codec a JSON value of this shape is read with, when it is a string
/// whose reading is hex digits.
fn reads_as_hex(shape: json::Shape, schema: &Option<std::sync::Arc<JsonSchema>>) -> Option<crate::codec::Codec> {
    use crate::codec::Codec;
    let reading = match JsonSchema::reading_of(shape, schema) {
        Some(Ty::Sized { inner, .. }) => &**inner,
        Some(other) => other,
        None => return None,
    };
    match reading {
        Ty::Decoded { codec: Packing::Fixed(codec @ (Codec::Hex | Codec::HexOrDash)), .. } => Some(*codec),
        _ => None,
    }
}

/// What a JSON string read as one plain value shows: the bytes as pairs of
/// hex digits, a named value with its number after it, as the listing shows
/// that field elsewhere, and a number as itself. See `json_fold`.
fn reading_text(v: &Value) -> String {
    match v {
        Value::Enum { raw, name: Some(n), hex } if !(*hex && n.starts_with("0x")) => {
            if *hex && *raw >= 0 { format!("{n} (0x{raw:02x})") } else { format!("{n} ({raw})") }
        }
        other => listing::brief(other),
    }
}

fn shared_unit(choice: &Ty) -> Option<&str> {
    let arms: Vec<&Ty> = match choice {
        Ty::Switch { cases, default, .. } => cases.iter().map(|(_, t)| t).chain(std::iter::once(&**default)).collect(),
        Ty::Match { cases, default, .. } => cases.iter().map(|(_, t)| t).chain(std::iter::once(&**default)).collect(),
        _ => return None,
    };
    let mut shared = None;
    for arm in arms {
        if matches!(arm, Ty::Bytes(Expr::Lit(0))) {
            continue;
        }
        let Ty::Struct(s) = arm.base() else { return None };
        let unit = s.unit.as_deref()?;
        if shared.is_some_and(|u| u != unit) {
            return None;
        }
        shared = Some(unit);
    }
    shared
}

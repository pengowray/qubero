//! The format as boxes and arrows, read off the template rather than off a file.
//!
//! `graph.rs` answers about one file: these are the fields it turned out to
//! have, and this one decided that one's length. That is a picture of a
//! reading. A reader asking what a format *is* wants the other picture: the
//! types the format declares, the fields of each, and which field of which type
//! settles the shape of which other. Nothing in it depends on a file being
//! open, and nothing in it is read from one.
//!
//! So this walks a [`Template`] and hands back one box per type, one row per
//! field, and one edge per connection. No coordinates and no colours: the row's
//! `kind` is the same word [`crate::eval::value_kind`] gives the listing, so a
//! view can colour a row the way it colours the same field everywhere else, and
//! that is the whole of what is decided here.
//!
//! Two kinds of edge, which are the two questions a structure diagram answers:
//!
//! - **What is in this field**, which is [`Role::Type`]: the field is read as
//!   a type that has a box of its own, or as a switch whose cases have boxes.
//!   A switch is a box too (its rows are its cases), so the fan-out is drawn
//!   once rather than once per case out of one row.
//! - **What decided this field**, which is every other role: the expression
//!   that sized it, counted it, placed it or named it, with an edge from the
//!   row of every field the expression reads. Written with the same renderer
//!   the relations panel uses, so the diagram and the panel say the same thing.
//!
//! What is deliberately not here: any walk that needs bytes. A name an
//! expression uses that no row in scope answers produces no edge rather than a
//! guess, the same rule `graph.rs` follows for an arrow whose far end is
//! outside the subtree.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::graph::value_kind;
use super::origin::Role;
use super::relate::write_expr;
use crate::template::{EnumDef, Expr, Packing, StrLen, StructDef, Template, Ty, Until};
use crate::template_text::{tag_lit, ty_text};

/// How many boxes one diagram may hold. A format whose switch cases are all
/// written inline can declare hundreds of shapes, and past a few hundred boxes
/// the picture is a wall rather than a diagram. What is left out is counted.
pub const BOX_CAP: usize = 300;

/// What a box stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxKind {
    /// A structure: its rows are its fields, in the order the format writes
    /// them.
    Seq,
    /// Fields worked out rather than written, which a format declares apart
    /// from the ones it lays out. Nothing produces one yet: the IR has no
    /// instances of its own, and the converter that will bring them (a Kaitai
    /// `instances` block) is a later wave.
    // TODO: emit these once `instances` lowers to something the walk can tell
    // apart from a trailing `Computed` or `At` field.
    Instances,
    /// A choice: its rows are the cases, and each case names the type taken
    /// when the switch reads that value.
    Switch,
}

impl BoxKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BoxKind::Seq => "seq",
            BoxKind::Instances => "instances",
            BoxKind::Switch => "switch",
        }
    }
}

/// One row of a box: one field of a structure, or one case of a switch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    /// The type as the listing's type column writes it. See
    /// [`Ty::display_name`].
    pub type_text: String,
    /// How long the field runs, when the template says: `4 bytes`, or the
    /// expression that decides it. Empty when only reading the file settles it.
    pub size_text: String,
    /// Where the field starts, counted from the front of this type, when every
    /// field before it is a fixed width. The expression instead for a field
    /// read at an address. Empty when neither.
    pub pos_text: String,
    /// True when the field holds a list of elements: an array, a repeat, or
    /// one of the lists whose elements are placed. The type column writes those
    /// four ways, so a view drawing a list as one asks this instead. See
    /// [`lists`].
    pub list: bool,
    /// The word [`crate::eval::value_kind`] gives this field, so a view colours
    /// it the way it colours the same field in the listing: `uint`, `str`,
    /// `magic`, `enum`, `composite` and the rest.
    pub kind: &'static str,
    /// For a case whose key the tag's enum names, the key as a number, in the
    /// base the enum is read in: `name` is then the enum's name for it
    /// (`BINGET`, with `0x68` here). Empty otherwise, and for every field.
    pub key_num: String,
    /// True for a case whose key reads the same as the type it picks: the
    /// PNG chunk `'IHDR'` reads an `IHDR`. A view writes it once.
    pub same: bool,
}

/// One type of the format, and its fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeBox {
    /// What the type is called. A type declared inside a field rather than in
    /// the template's table is named for where it was found: `Header.entry`.
    pub name: String,
    /// Where the walk first reached it: `png.chunks.data.'IHDR'`. The name is
    /// what the type is called and is what a box is labelled with; this is how
    /// to get to it, which is a different question and belongs on a second
    /// line. A type read in nine places has one of these, the first.
    pub path: String,
    /// What tells this type from every other: the structural key the walk
    /// shares boxes by. A caller that has counted the open file's nodes by the
    /// same key can say how many of each box the file holds; see
    /// [`crate::eval::census`].
    pub key: String,
    pub kind: BoxKind,
    /// The type this one was declared inside, for a box that has no name of its
    /// own in the template. None for a named type, which may be used from
    /// anywhere.
    pub parent: Option<String>,
    pub rows: Vec<Row>,
    /// How a switch box's cases are drawn. None for every other box.
    pub switch: Option<SwitchInfo>,
}

/// How many rows a switch box may have, its default included, and still be
/// drawn whole: every case on a row of its own and an arrow to each case's
/// type. Past this a box is a column of cases nobody reads, and every box
/// beside it has been pushed off the screen.
pub const SMALL_SWITCH: usize = 8;

/// How many cases a big switch draws on rows of their own, when it draws
/// some and puts the rest in its case list.
pub const FOCUS_CASES: usize = 8;

/// How a switch box draws its cases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchForm {
    /// Every case on a row of its own: a switch of [`SMALL_SWITCH`] rows or
    /// fewer.
    Whole,
    /// Every case sets a number and reads nothing. Drawn one row per value,
    /// with runs of keys written as a range: MOD's 196 signatures are six
    /// rows.
    Lookup,
    /// Many cases read the same type. Drawn one row per type, with the keys
    /// that pick it: MIDI's 112 channel messages are one row.
    Groups,
    /// Big, with nothing shared: the cases in [`SwitchInfo::inline`] are
    /// drawn, and the rest are in the case list.
    Focus,
}

impl SwitchForm {
    pub fn as_str(self) -> &'static str {
        match self {
            SwitchForm::Whole => "whole",
            SwitchForm::Lookup => "lookup",
            SwitchForm::Groups => "groups",
            SwitchForm::Focus => "focus",
        }
    }
}

/// Cases drawn as one row: the ones that read the same type, or set the same
/// number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseGroup {
    /// The cases, as rows of the box, in template order.
    pub rows: Vec<usize>,
    /// Their keys as written on the row, with runs of three or more written
    /// as `'10CH' to '99CH'`.
    pub keys: Vec<String>,
    /// In step with `keys`: the number each key stands for, when the key is
    /// the tag's enum's name for it (`0x80 to 0x8f` for a range). Empty
    /// otherwise.
    pub nums: Vec<String>,
    /// What they read: the type's name, or `= 10 to 99` for a lookup.
    pub value: String,
}

/// What a switch box adds to a box: how its cases are drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchInfo {
    pub form: SwitchForm,
    /// What the switch reads, written out: `code`, `header.descr`.
    pub tag: String,
    /// The whole title, when the box's name is a shortened one. Empty when
    /// the name is the whole of it.
    pub full_title: String,
    /// The rows of a [`SwitchForm::Lookup`] or [`SwitchForm::Groups`] box,
    /// in template order. The default is not in any of them.
    pub groups: Vec<CaseGroup>,
    /// The cases drawn on rows of their own, in template order, the default
    /// last. Every row for a box drawn whole; for a [`SwitchForm::Focus`]
    /// box, the cases the open file holds (see [`DiagramOpen::found`]) or the
    /// first [`FOCUS_CASES`], and any the reader added.
    pub inline: Vec<usize>,
    /// Values of the tag's enum that no case names, as `(name, number)`:
    /// they take the default.
    pub unnamed: Vec<(String, String)>,
    /// Per row, the default included: which type the case reads, as a number
    /// shared by the rows that read exactly the same type. Two types with the
    /// same name and different fields get different numbers, so a view that
    /// folds cases by type folds what the core folds.
    pub type_ids: Vec<u32>,
}

/// Which cases of the big switches to draw, and so which of their types get
/// boxes.
#[derive(Debug, Clone, Default)]
pub struct DiagramOpen {
    /// Per switch box key, the cases the open file holds, as `(row, count)`.
    /// The ones it holds most of, up to [`FOCUS_CASES`], are drawn; a switch
    /// with none, or not listed, draws its first [`FOCUS_CASES`].
    pub found: HashMap<String, Vec<(usize, u64)>>,
    /// Per switch box key, cases the reader asked to see as well.
    pub added: HashMap<String, Vec<usize>>,
    /// The file has been counted, so a big switch missing from `found` was
    /// never reached, and one listed with only its default holds no named
    /// case: either draws no case on a row of its own but the default.
    pub counted: bool,
}

/// One connection, drawn from the row that decides to the row it decides about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagramEdge {
    /// The box and the row the edge leaves: the field that decided, or the
    /// field whose type is being named.
    pub from: (usize, usize),
    /// The box the edge arrives at, and the row in it when the edge is about
    /// one row. None for an edge to the box as a whole, which is what naming a
    /// type is.
    pub to: (usize, Option<usize>),
    pub role: Role,
    /// The expression the edge stands for, as the template writes it. Empty for
    /// an edge that is a declaration rather than an expression: a field read as
    /// a named type, or a switch case.
    pub label: String,
}

/// The whole picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagram {
    pub types: Vec<TypeBox>,
    pub edges: Vec<DiagramEdge>,
    /// Named types of the template with no box here: the ones nothing reachable
    /// from the root refers to, the ones that are not structures, and the ones
    /// past [`BOX_CAP`].
    pub omitted: u32,
}

/// The template as boxes and arrows.
///
/// The walk starts at the root and follows every type it can reach: a field's
/// declared type, the element type of a list, the cases of a switch. A named
/// type gets its box the first time it is reached and is never drawn twice, so
/// a type that refers to itself is one box with an edge back to it.
pub fn diagram(t: &Template) -> Diagram {
    diagram_with(t, &DiagramOpen::default())
}

/// [`diagram`], drawing the cases `open` names of every big switch rather
/// than the first few. A case not drawn has a row and no box: its type is
/// drawn only if something drawn reaches it some other way.
pub fn diagram_with(t: &Template, open: &DiagramOpen) -> Diagram {
    let mut w = Walk {
        t,
        open,
        behind: HashSet::new(),
        boxes: Vec::new(),
        defs: Vec::new(),
        by_text: HashMap::new(),
        by_path: HashMap::new(),
        edges: Vec::new(),
        named_drawn: 0,
        capped: 0,
        later: Vec::new(),
    };
    // A root that is one of the named types is that type's box, not a second
    // copy of it under another name.
    match root_name(&t.root) {
        Some(name) => {
            w.named_box(&name);
        }
        // A root that is a choice is a choice: an HDF5 file is a superblock or
        // a user block and then a superblock, and the template says so at the
        // root. Drawn as a structure it drew nothing at all.
        None => match as_switch(&t.root) {
            Some(sw) => {
                let sw = sw.clone();
                let key = switch_key(&sw);
                w.switch_box(t.name.clone(), None, &sw, key);
            }
            None => {
                if let Some(sd) = as_struct(t, &t.root) {
                    let sd = sd.clone();
                    w.struct_box(t.name.clone(), None, &sd);
                }
            }
        },
    }
    // What is inside a stream, once everything outside one has its box: a
    // stream one level in, then one two levels in, and so on.
    while !w.later.is_empty() {
        for l in std::mem::take(&mut w.later) {
            if let Some((to, label)) = w.box_for(&l.owner, &l.label, &l.ty) {
                w.edges.push(DiagramEdge { from: l.from, to: (to, None), role: l.role, label });
            }
        }
    }
    w.link();
    // Named types reached only through cases not drawn are not missing from
    // the picture: they are a click away in the case list.
    let behind = w
        .behind
        .iter()
        .filter(|n| !w.by_path.contains_key(n.as_str()))
        .filter(|n| t.types.get(n.as_str()).is_some_and(|ty| as_struct(t, ty).is_some() || as_switch(ty).is_some()))
        .count() as u32;
    let omitted = (t.types.len() as u32).saturating_sub(w.named_drawn).saturating_sub(behind) + w.capped;
    Diagram { types: w.boxes, edges: w.edges, omitted }
}

/// The name of the template's root, when the root is just a reference into the
/// type table. Wrappers that say where the root sits or how big it is do not
/// change which type it is.
///
/// A root that is a list of a named type is drawn from that type. GRIB and
/// BUFR files are a run of chunks, each a message or trailing bytes, and the
/// chunk is the whole of what there is to draw; looking no further than the
/// list drew nothing at all.
fn root_name(ty: &Ty) -> Option<String> {
    match ty {
        Ty::Named(n) => Some(n.to_string()),
        Ty::Sized { inner, .. } | Ty::SizedBits { inner, .. } | Ty::Origin { inner } | Ty::At { inner, .. } => {
            root_name(inner)
        }
        Ty::Array { elem, .. } | Ty::Repeat { elem, .. } => root_name(elem),
        _ => None,
    }
}

/// The structure inside a type, past the wrappers that say where it is, how big
/// it is, or how it is packed. None for a type that is not one: a number, a
/// string, a list of numbers.
///
/// The `Arc` rather than the `StructDef` behind it, because which structure
/// this is, is the pointer: a format that reads the same record in nine places
/// clones one `Arc` nine times, and that is what says the nine are one type and
/// not nine that happen to have the same fields.
pub(crate) fn struct_of<'a>(t: &'a Template, ty: &'a Ty) -> Option<&'a Arc<StructDef>> {
    as_struct(t, ty)
}

fn as_struct<'a>(t: &'a Template, ty: &'a Ty) -> Option<&'a Arc<StructDef>> {
    match ty {
        Ty::Struct(sd) => Some(sd),
        Ty::Sized { inner, .. } | Ty::SizedBits { inner, .. } | Ty::Origin { inner } | Ty::At { inner, .. } => {
            as_struct(t, inner)
        }
        Ty::Nullable { inner, .. } | Ty::Decoded { inner, .. } | Ty::When { inner, .. } => as_struct(t, inner),
        Ty::Stitched { inner, .. } => as_struct(t, inner),
        Ty::Raster { pixel, .. } => as_struct(t, pixel),
        Ty::Array { elem, .. }
        | Ty::Repeat { elem, .. }
        | Ty::PointerList { elem, .. }
        | Ty::Chain { elem, .. }
        | Ty::Gather { elem, .. } => as_struct(t, elem),
        Ty::Named(n) => t.types.get(&**n).and_then(|inner| as_struct(t, inner)),
        _ => None,
    }
}

/// The switch inside a type, past the same wrappers. Told apart from a
/// structure because a switch is drawn as a box of its own whose rows are the
/// cases, which is the one shape a structure's rows cannot say.
/// What a switch is called: the question it asks. A switch has no name of its
/// own in the IR, and what a reader wants to know about a choice is what
/// decides it, so the box and the row that reaches it say the same words.
///
/// Only a switch written here, not one reached through a named type or a list:
/// those have a name already, and `foo` is a better answer than the question
/// asked inside it. None when the expression has no reading.
fn switch_title(ty: &Ty) -> Option<String> {
    match ty {
        Ty::Switch { on, .. } | Ty::Match { on, .. } => write_expr(on).map(|e| format!("switch on {e}")),
        _ => None,
    }
}

/// [`as_switch`], for the census, which follows a case that picks another
/// switch into that switch's box.
pub(crate) fn as_switch_pub(ty: &Ty) -> Option<&Ty> {
    as_switch(ty)
}

fn as_switch(ty: &Ty) -> Option<&Ty> {
    match ty {
        Ty::Switch { .. } | Ty::Match { .. } => Some(ty),
        Ty::Sized { inner, .. } | Ty::SizedBits { inner, .. } | Ty::Origin { inner } | Ty::At { inner, .. } => {
            as_switch(inner)
        }
        Ty::Nullable { inner, .. } | Ty::Decoded { inner, .. } | Ty::When { inner, .. } => as_switch(inner),
        Ty::Stitched { inner, .. } => as_switch(inner),
        Ty::Raster { pixel, .. } => as_switch(pixel),
        Ty::Array { elem, .. }
        | Ty::Repeat { elem, .. }
        | Ty::PointerList { elem, .. }
        | Ty::Chain { elem, .. }
        | Ty::Gather { elem, .. } => as_switch(elem),
        _ => None,
    }
}

/// The named type a field is read as, when it is read as one. A list of a named
/// type answers with the element's name: what the arrow should reach is the
/// type the elements are, and that a hundred of them are read changes the row's
/// own type column rather than where the arrow goes.
fn named_target(ty: &Ty) -> Option<String> {
    match ty {
        Ty::Named(n) => Some(n.to_string()),
        Ty::Sized { inner, .. } | Ty::SizedBits { inner, .. } | Ty::Origin { inner } | Ty::At { inner, .. } => {
            named_target(inner)
        }
        Ty::Nullable { inner, .. } | Ty::Decoded { inner, .. } | Ty::When { inner, .. } => named_target(inner),
        Ty::Stitched { inner, .. } => named_target(inner),
        Ty::Raster { pixel, .. } => named_target(pixel),
        Ty::Array { elem, .. }
        | Ty::Repeat { elem, .. }
        | Ty::PointerList { elem, .. }
        | Ty::Chain { elem, .. }
        | Ty::Gather { elem, .. } => named_target(elem),
        _ => None,
    }
}

/// How many bits a type takes whatever file it is read in, for the types whose
/// width the template fixes outright. None as soon as anything about it is read
/// from the file, which is what stops a running offset once one field's length
/// depends on the bytes.
fn static_bits(t: &Template, ty: &Ty, depth: u32) -> Option<u64> {
    if depth > 16 {
        return None;
    }
    match ty {
        Ty::UInt { bits, .. } | Ty::Int { bits, .. } | Ty::SignMagnitude { bits, .. } => Some(u64::from(*bits)),
        Ty::Fixed { bits, .. } => Some(u64::from(*bits)),
        Ty::F16(_) | Ty::BF16(_) => Some(16),
        Ty::F32(_) => Some(32),
        Ty::F64(_) => Some(64),
        Ty::F80(_) => Some(80),
        Ty::IbmF32(_) => Some(32),
        Ty::F8 { .. } => Some(8),
        Ty::Magic(b) => Some(b.len() as u64 * 8),
        // Worked out rather than read, so it covers nothing at all.
        Ty::Computed(_) | Ty::ComputedText(_) | Ty::ComputedReal(_) => Some(0),
        // The field itself is nothing; its contents are somewhere else.
        Ty::At { .. } => Some(0),
        // Through `try_from` rather than `as`: a negative literal is not a
        // length, and taken as one it is eighteen million terabytes and a
        // multiplication that panics. No builtin writes one; a converted format
        // may.
        Ty::Bytes(Expr::Lit(n)) => u64::try_from(*n).ok()?.checked_mul(8),
        Ty::Str { len: StrLen::Fixed(Expr::Lit(n)) | StrLen::Padded { size: Expr::Lit(n), .. }, .. }
        | Ty::TextInt { len: StrLen::Fixed(Expr::Lit(n)) | StrLen::Padded { size: Expr::Lit(n), .. }, .. } => {
            u64::try_from(*n).ok()?.checked_mul(8)
        }
        Ty::Sized { size: Expr::Lit(n), .. } => u64::try_from(*n).ok()?.checked_mul(8),
        Ty::SizedBits { bits: Expr::Lit(n), .. } => u64::try_from(*n).ok(),
        Ty::Nullable { inner, .. } | Ty::Enum { inner, .. } | Ty::Flags { inner, .. } | Ty::Origin { inner } => {
            static_bits(t, inner, depth + 1)
        }
        // A field that may not be there has no width the template fixes: what
        // it costs depends on what the file says. Saying its inner width would
        // put every field after it at an offset no file need agree with.
        Ty::When { .. } => None,
        Ty::Array { elem, count: Expr::Lit(n) } => {
            static_bits(t, elem, depth + 1).and_then(|b| b.checked_mul(u64::try_from(*n).ok()?))
        }
        Ty::Struct(sd) => {
            let mut total = 0u64;
            for f in &sd.fields {
                // A second reading of bytes another field already covers
                // advances nothing.
                if f.aside {
                    continue;
                }
                let bits = static_bits(t, &f.ty, depth + 1)?;
                // A union is as wide as its widest field: every field of one
                // starts where the record does, so a sibling after it would
                // be drawn at an offset no file agrees with if these added
                // up. See `StructDef::overlap`.
                total = match sd.overlap {
                    true => total.max(bits),
                    false => total.checked_add(bits)?,
                };
            }
            Some(total)
        }
        Ty::Named(n) => t.types.get(&**n).and_then(|inner| static_bits(t, inner, depth + 1)),
        _ => None,
    }
}

/// A width in the words a size column uses. Bits only where the field is not a
/// whole number of bytes, since that is the only time the distinction matters
/// and a column of `32 bits` reads worse than one of `4 bytes`.
fn bits_text(bits: u64) -> String {
    if bits % 8 == 0 {
        let bytes = bits / 8;
        if bytes == 1 { "1 byte".to_string() } else { format!("{bytes} bytes") }
    } else if bits == 1 {
        "1 bit".to_string()
    } else {
        format!("{bits} bits")
    }
}

/// The size column for one field: what the template fixes, or the expression
/// that decides it, written the way the relations panel writes it.
fn size_text(t: &Template, ty: &Ty) -> String {
    if let Some(bits) = static_bits(t, ty, 0) {
        return bits_text(bits);
    }
    match ty {
        Ty::Bytes(e) | Ty::Sized { size: e, .. } => {
            write_expr(e).map_or(String::new(), |s| format!("{s} bytes"))
        }
        Ty::Str { len: StrLen::Fixed(e) | StrLen::Padded { size: e, .. }, .. }
        | Ty::TextInt { len: StrLen::Fixed(e) | StrLen::Padded { size: e, .. }, .. } => {
            write_expr(e).map_or(String::new(), |s| format!("{s} bytes"))
        }
        Ty::SizedBits { bits: e, .. } => write_expr(e).map_or(String::new(), |s| format!("{s} bits")),
        Ty::UIntExpr { bits: e, .. } => write_expr(e).map_or(String::new(), |s| format!("{s} bits")),
        // A run is as long as its count times its element, which is a size and
        // says where the count came from in the same breath. The element's own
        // width goes in where the template fixes it; where it does not, the
        // word stands in for it rather than a number no file would agree with.
        Ty::Array { count, elem } => write_expr(count).map_or(String::new(), |s| {
            match static_bits(t, elem, 0) {
                Some(b) => format!("{s} \u{d7} {}", bits_text(b)),
                None => format!("{s} \u{d7} element"),
            }
        }),
        Ty::Nullable { inner, .. } | Ty::Enum { inner, .. } | Ty::Flags { inner, .. } | Ty::Origin { inner } => {
            size_text(t, inner)
        }
        // Nothing at all, or whatever is inside it. The type column already
        // says `optional`, so the size says what it is when it is there.
        Ty::When { inner, .. } => size_text(t, inner),
        // Where a run stops, which is the nearest thing it has to a length. The
        // two that compare one field say which field; a condition is written
        // out the way every other expression here is.
        Ty::Repeat { until, .. } => match until {
            Until::End => "to the end".to_string(),
            Until::FieldValue { field, value } => format!("until {field} = {}", tag_lit(*value)),
            Until::FieldBytes { field, bytes } => match std::str::from_utf8(bytes) {
                Ok(text) if text.chars().all(|c| c.is_ascii_graphic()) => format!("until {field} = '{text}'"),
                _ => format!("until {field} matches"),
            },
            Until::Cond(e) => write_expr(e).map_or(String::new(), |s| format!("until {s}")),
            // Read before each element rather than after it, and the word
            // says which: the run carries on while this holds.
            Until::While(e) => write_expr(e).map_or(String::new(), |s| format!("while {s}")),
        },
        _ => String::new(),
    }
}

/// The address a field reads its contents at, for a field that reads them
/// somewhere else. Empty for every field that sits where it is declared.
fn at_text(ty: &Ty) -> Option<String> {
    match ty {
        Ty::At { at, .. } => write_expr(at),
        Ty::Sized { inner, .. }
        | Ty::SizedBits { inner, .. }
        | Ty::Origin { inner }
        | Ty::Nullable { inner, .. }
        | Ty::When { inner, .. } => at_text(inner),
        _ => None,
    }
}

/// What tells one type definition from another: its name and everything it
/// says.
///
/// Two structures with the same key are the same type however many times the
/// template built one, and are drawn once. Two with different keys are two
/// types however alike they look, and are drawn twice. The name is in the key
/// as well as the body because a format may give two shapes the same fields and
/// different names, and a box is labelled by its name: sharing them would put
/// one name on bytes the format calls something else.
fn struct_key(sd: &Arc<StructDef>) -> String {
    format!("struct\u{0}{}\u{0}{}", sd.name, crate::template_text::ty_text(&Ty::Struct(sd.clone())))
}

/// The same question for a switch, which the IR does not put behind an `Arc`:
/// what it reads and what each case picks.
fn switch_key(sw: &Ty) -> String {
    format!("switch\u{0}{}", crate::template_text::ty_text(sw))
}

/// Which box a type is drawn as, named the way the walk names it, or nothing
/// for a type that is drawn as a row rather than a box.
///
/// The one place the question is answered, because two callers ask it and a
/// second answer would be a second opinion: the walk uses it to decide whether
/// a type it has reached is one it has already drawn, and
/// [`crate::eval::census`] uses it to say which box a node of the open file
/// belongs to. A census keyed even slightly differently would count real
/// fields against boxes that are not there.
///
/// A switch first, for the reason `box_for` takes one first: a switch whose
/// cases are structures is both, and the choice is what the reader has to see.
/// Whether a type is a run of something rather than one of it.
///
/// [`box_key`] answers for a field's *contents*, so a list of chunks answers
/// with the chunk's box: that is the box the field's arrow points at, which is
/// what the drawing wants. A census counting nodes wants the other reading. The
/// list node itself is not a chunk; its elements are, and counting it as one
/// would make every run one longer than the file.
pub(crate) fn is_run(t: &Template, ty: &Ty) -> bool {
    match ty {
        Ty::Array { .. } | Ty::Repeat { .. } | Ty::PointerList { .. } | Ty::Chain { .. } | Ty::Gather { .. } | Ty::Raster { .. } => true,
        Ty::Sized { inner, .. }
        | Ty::SizedBits { inner, .. }
        | Ty::Origin { inner }
        | Ty::At { inner, .. }
        | Ty::Nullable { inner, .. }
        | Ty::Decoded { inner, .. }
        | Ty::When { inner, .. } => is_run(t, inner),
        Ty::Named(n) => t.types.get(&**n).is_some_and(|inner| is_run(t, inner)),
        _ => false,
    }
}

/// Whether a row stands for a list, which is [`is_run`] short of a stream.
///
/// A row is the field as declared, so it is read past what the declaration
/// wraps round the list: a size, an origin, a name, a condition, and an address
/// to read it at, which the row's position column already says. Not past a
/// stream. A compressed field holding a list is the stream, and its type column
/// names the codec; a census counting what the stream holds wants the other
/// answer, which is why this is not `is_run`. A stream joined from parts is not
/// looked into by either.
fn lists(t: &Template, ty: &Ty) -> bool {
    match ty {
        Ty::Decoded { .. } => false,
        Ty::Sized { inner, .. }
        | Ty::SizedBits { inner, .. }
        | Ty::Origin { inner }
        | Ty::At { inner, .. }
        | Ty::Nullable { inner, .. }
        | Ty::When { inner, .. } => lists(t, inner),
        Ty::Named(n) => t.types.get(&**n).is_some_and(|inner| lists(t, inner)),
        other => is_run(t, other),
    }
}

/// Whether a type is a choice, so that what one of it turns out to be is not
/// settled by the declaration alone.
pub(crate) fn is_choice(ty: &Ty) -> bool {
    as_switch(ty).is_some()
}

/// A cheap stand-in for [`box_key`], for a caller asking the same question of
/// thousands of nodes.
///
/// The key is the type written out, which costs what writing a type out costs;
/// asked once per type that is nothing, asked once per node of a file it is the
/// whole cost of a census. So this answers "which type is this" by the pointer
/// the IR already shares: a structure by its `Arc`, a switch by the `Arc` its
/// cases live in. Two types with the same identity have the same key, which is
/// what a cache needs; two with different identities may still share a key, and
/// the cache simply computes it twice.
///
/// Nothing for a type that is neither, which is the case a caller has to
/// compute without the cache.
pub(crate) fn box_identity(t: &Template, ty: &Ty) -> Option<usize> {
    if let Some(sw) = as_switch(ty) {
        return match sw {
            Ty::Switch { cases, .. } => Some(Arc::as_ptr(cases) as *const u8 as usize),
            Ty::Match { cases, .. } => Some(Arc::as_ptr(cases) as *const u8 as usize),
            _ => None,
        };
    }
    as_struct(t, ty).map(|sd| Arc::as_ptr(sd) as usize)
}

pub(crate) fn box_key(t: &Template, ty: &Ty) -> Option<String> {
    if let Some(sw) = as_switch(ty) {
        return Some(switch_key(sw));
    }
    as_struct(t, ty).map(struct_key)
}

/// One expression a row holds, and what it decides about the row.
struct Source {
    expr: Expr,
    role: Role,
    /// True when the expression is worked out inside one element of this row
    /// rather than beside the row: a run's stopping condition reads the
    /// element's own fields, and looking them up among this structure's would
    /// find the wrong field or none.
    inside: bool,
}

/// Every expression a field's declaration holds, with the role each plays.
/// The same list `origin.rs` walks, read off a declared type rather than off a
/// resolved node: this is the template, and nothing here has been resolved.
fn sources(ty: &Ty, out: &mut Vec<Source>, depth: u32) {
    if depth > 32 {
        return;
    }
    let add = |e: &Expr, role: Role, out: &mut Vec<Source>| out.push(Source { expr: e.clone(), role, inside: false });
    match ty {
        Ty::Sized { size, inner } => {
            add(size, Role::Length, out);
            sources(inner, out, depth + 1);
        }
        Ty::SizedBits { bits, inner } => {
            add(bits, Role::Width, out);
            sources(inner, out, depth + 1);
        }
        Ty::At { at, inner, .. } => {
            add(at, Role::Position, out);
            sources(inner, out, depth + 1);
        }
        Ty::Origin { inner } | Ty::Nullable { inner, .. } | Ty::Enum { inner, .. } | Ty::Flags { inner, .. } => {
            sources(inner, out, depth + 1)
        }
        // Whether the field is there at all, which is its own question
        // wherever it is shown: the panel and the origins say `condition` too.
        // See [`Role::Condition`].
        Ty::When { cond, inner } => {
            add(cond, Role::Condition, out);
            sources(inner, out, depth + 1);
        }
        Ty::Switch { on, .. } | Ty::Match { on, .. } => add(on, Role::Type, out),
        Ty::Bytes(e) => add(e, Role::Length, out),
        Ty::Str { len: StrLen::Fixed(e) | StrLen::Padded { size: e, .. }, .. }
        | Ty::TextInt { len: StrLen::Fixed(e) | StrLen::Padded { size: e, .. }, .. } => add(e, Role::Length, out),
        Ty::UIntExpr { bits, .. } => add(bits, Role::Width, out),
        Ty::Computed(e) | Ty::ComputedText(e) | Ty::ComputedReal(e) => add(e, Role::Value, out),
        Ty::Array { count, elem } => {
            add(count, Role::Count, out);
            sources(elem, out, depth + 1);
        }
        // Where the run stops, which is how many elements it has. Read inside
        // the element: `until type = 'IEND'` names the element's `type`, and
        // the arrow belongs on that row of the element's box.
        Ty::Repeat { elem, until } => {
            match until {
                Until::Cond(e) => out.push(Source { expr: e.clone(), role: Role::Count, inside: true }),
                // Asked beside the list, not inside the element: the arrow
                // belongs on the row of a sibling of the list, since that is
                // what the names in it reach. See `Until::While`.
                Until::While(e) => out.push(Source { expr: e.clone(), role: Role::Count, inside: false }),
                Until::FieldValue { field, .. } | Until::FieldBytes { field, .. } => {
                    out.push(Source { expr: Expr::field(field), role: Role::Count, inside: true })
                }
                Until::End => {}
            }
            sources(elem, out, depth + 1);
        }
        Ty::PointerList { offsets, adjust, elem, .. } => {
            add(&Expr::Ref(offsets.clone()), Role::Position, out);
            add(adjust, Role::Position, out);
            sources(elem, out, depth + 1);
        }
        Ty::Chain { first, adjust, elem, .. } => {
            add(first, Role::Position, out);
            add(adjust, Role::Position, out);
            sources(elem, out, depth + 1);
        }
        Ty::Gather { offset, adjust, elem, .. } => {
            add(offset, Role::Position, out);
            add(adjust, Role::Position, out);
            sources(elem, out, depth + 1);
        }
        // How many pixels there are, and how far apart: the three numbers
        // every pixel's place is worked out from.
        Ty::Raster { width, height, bits_per_pixel, pixel, .. } => {
            add(width, Role::Count, out);
            add(height, Role::Count, out);
            add(bits_per_pixel, Role::Position, out);
            sources(pixel, out, depth + 1);
        }
        Ty::Decoded { codec, inner } => {
            match codec {
                Packing::Fixed(_) => {}
                Packing::Lzma1 { props, dict_size, unpacked } => {
                    add(props, Role::Type, out);
                    add(dict_size, Role::Length, out);
                    if let Some(e) = unpacked {
                        add(e, Role::Length, out);
                    }
                }
                Packing::Rar5 { dictionary, unpacked } => {
                    add(dictionary, Role::Length, out);
                    add(unpacked, Role::Length, out);
                }
                // The header numbers that say how long each row is and in
                // what order the rows come, which is what the unpacked run's
                // length and shape are made of.
                Packing::PngScanlines(h) => {
                    for e in [&h.width, &h.height, &h.bit_depth, &h.color_type, &h.interlace] {
                        add(e, Role::Length, out);
                    }
                }
                Packing::JpegScan { segments } => add(segments, Role::Position, out),
            }
            sources(inner, out, depth + 1);
        }
        // The two lengths a stitched stream may be given, and what it holds.
        // The walk's steps are names of places rather than expressions, the
        // way a gather's are.
        Ty::Stitched { part_len, len, inner, at, .. } => {
            if let Some(e) = at {
                add(e, Role::Position, out);
            }
            if let Some(e) = part_len {
                add(e, Role::Length, out);
            }
            if let Some(e) = len {
                add(e, Role::Length, out);
            }
            sources(inner, out, depth + 1);
        }
        _ => {}
    }
}

/// Every field an expression reads, by name, in the order it reads them.
///
/// The same walk `origin.rs::from_expr` makes, without a file to resolve the
/// names against: what comes back is what the expression says, and whether a
/// row of that name is in scope is settled by the caller.
fn names_in(e: &Expr, out: &mut Vec<String>) {
    match e {
        Expr::Ref(n) | Expr::SizeOf(n) | Expr::BitsOf(n) | Expr::ProductOf(n) | Expr::SumOf(n) | Expr::MaxOf(n)
        | Expr::PopCount(n) | Expr::Prev(n) | Expr::LenOf(n) => out.push(n.to_string()),
        // A path into an earlier field. The field is its first name; the rest
        // are that field's own, and belong to no row of this box.
        Expr::Within(f) | Expr::Sibling(f) => {
            if let Some(first) = f.first() {
                out.push(first.clone());
            }
        }
        Expr::Elem { array, index, .. } | Expr::Product { array, index, .. } => {
            out.push(array.to_string());
            names_in(index, out);
        }
        Expr::ElemWithin { path, index, .. } | Expr::JsonMember { path, key: index, .. } => {
            if let Some(first) = path.first() {
                out.push(first.clone());
            }
            names_in(index, out);
        }
        // The records of an archive, and what says which entry of them.
        Expr::EntryOf { records, name } => {
            if let Some(first) = records.first() {
                out.push(first.clone());
            }
            names_in(name, out);
        }
        Expr::Tagged(t) => {
            if let Some(array) = &t.array {
                names_in(array, out);
            }
            if let crate::template::Tag::Computed(inner) | crate::template::Tag::ComputedText(inner) = &t.tag {
                names_in(inner, out);
            }
        }
        Expr::Placer(inner)
        | Expr::Log2(inner)
        | Expr::Bit(inner, _)
        | Expr::PadTo { n: inner, .. }
        | Expr::Not(inner)
        | Expr::BitNot(inner)
        | Expr::StartOf(inner)
        | Expr::BytesIn(inner)
        | Expr::BytesEq { field: inner, .. }
        | Expr::RealText(inner)
        | Expr::Words { value: inner, .. }
        | Expr::Lower(inner)
        | Expr::Prefixed { text: inner, .. }
        | Expr::Join { list: inner, .. }
        | Expr::Pow2(inner)
        | Expr::Pow10(inner)
        | Expr::Trunc(inner) => names_in(inner, out),
        Expr::PeekAt { skip, .. } => names_in(skip, out),
        Expr::PeekIn { at, .. } => names_in(at, out),
        Expr::Readable { at, len } => {
            names_in(at, out);
            names_in(len, out);
        }
        // The field whose text the needle is made of.
        Expr::FindText(f) => names_in(&f.text, out),
        Expr::Cond { when, then, otherwise } => {
            names_in(when, out);
            names_in(then, out);
            names_in(otherwise, out);
        }
        Expr::Or(a, b)
        | Expr::Add(a, b)
        | Expr::Sub(a, b)
        | Expr::Mul(a, b)
        | Expr::Div(a, b)
        | Expr::DivCeil(a, b)
        | Expr::Mod(a, b)
        | Expr::Less(a, b)
        | Expr::Eq(a, b)
        | Expr::Ne(a, b)
        | Expr::Le(a, b)
        | Expr::Gt(a, b)
        | Expr::Ge(a, b)
        | Expr::Both(a, b)
        | Expr::Either(a, b)
        | Expr::Shl(a, b)
        | Expr::Shr(a, b)
        | Expr::And(a, b)
        | Expr::BitOr(a, b)
        | Expr::BitXor(a, b)
        | Expr::Min(a, b)
        | Expr::Max(a, b) => {
            names_in(a, out);
            names_in(b, out);
        }
        // What is left names no field: a literal, an index, a peek at bits, a
        // search for a pattern, where the cursor is, how big the window is.
        // `Pos`, `WindowSize`, `SpacePos` and `SpaceSize` are facts about the
        // frame rather than about any row, so there is nothing to draw an
        // arrow from.
        _ => {}
    }
}

struct Walk<'a> {
    t: &'a Template,
    /// Which cases of the big switches to draw.
    open: &'a DiagramOpen,
    /// Named types a case not drawn reads, so they are not counted as left
    /// out.
    behind: HashSet<String>,
    boxes: Vec<TypeBox>,
    /// The structure each box was drawn from, in step with `boxes`. Kept rather
    /// than looked up again: a box named for where it was found (`Outer.field`)
    /// has no entry in the type table, and finding it by walking the name back
    /// down the template is a second answer to a question already answered.
    /// None for a switch box, whose rows are cases rather than fields.
    defs: Vec<Option<StructDef>>,
    /// Box index by what the type *says*, so one type written in nine places is
    /// one box.
    ///
    /// This is what makes the picture the size of the format rather than the
    /// size of the walk. An ID3 tag's `switch on id` names `TextFrame` in
    /// thirteen cases and the template builds a fresh `StructDef` for each, so
    /// a WAV carrying one drew ninety-six identical `TextFrame` boxes and a
    /// hundred and four identical `switch on encoding` boxes beside them: a
    /// column of the same picture over and over, which says nothing thirteen
    /// times.
    ///
    /// Keyed on the structure's name and its rendering by
    /// [`crate::template_text::ty_text`] rather than on the `Arc` it came in.
    /// Pointer identity is the wrong question: it says whether two fields were
    /// handed the same object, and what a reader wants to know is whether they
    /// are the same type. The rendering answers that exactly, and it keeps
    /// apart what should be kept apart — an ELF's four class-and-endianness
    /// section headers print `u32 le` against `u32 be` and stay four boxes.
    ///
    /// Filled in before the box's own fields are walked, so a type holding
    /// itself stops.
    by_text: HashMap<String, usize>,
    /// Box index by the path it was first reached down, for the boxes neither
    /// key reaches.
    by_path: HashMap<String, usize>,
    edges: Vec<DiagramEdge>,
    /// How many of the template's named types got a box.
    named_drawn: u32,
    /// Boxes the cap refused.
    capped: u32,
    /// Types inside a decoded or joined stream, drawn after every type that
    /// can be reached without going into one. A Parquet footer's key-value
    /// pair can hold an Arrow schema in base64, and that schema reaches the
    /// whole Arrow vocabulary; drawn where the walk met it, it took the boxes
    /// of Parquet's own statistics and page index past [`BOX_CAP`].
    later: Vec<Later>,
}

/// An edge to a type inside a stream, kept until the types outside every
/// stream are drawn. See [`Walk::later`].
struct Later {
    from: (usize, usize),
    role: Role,
    owner: String,
    label: String,
    ty: Ty,
}

/// Whether a type is a decoded or joined stream, once the wrappers that say
/// where it is and how big it is are taken off.
fn enters_stream(ty: &Ty) -> bool {
    match ty {
        Ty::Sized { inner, .. }
        | Ty::SizedBits { inner, .. }
        | Ty::Origin { inner }
        | Ty::At { inner, .. }
        | Ty::When { inner, .. }
        | Ty::Nullable { inner, .. } => enters_stream(inner),
        Ty::Decoded { .. } | Ty::Stitched { .. } => true,
        _ => false,
    }
}

impl<'a> Walk<'a> {
    /// The box for a named type, drawing it if this is the first time it has
    /// been reached. None for a name the template does not define, and for one
    /// that is not a structure or a switch: a named integer is a type column
    /// entry, not a box.
    fn named_box(&mut self, name: &str) -> Option<usize> {
        if let Some(&at) = self.by_path.get(name) {
            return Some(at);
        }
        let ty = self.t.types.get(name)?;
        if let Some(sd) = as_struct(self.t, ty) {
            let sd = sd.clone();
            // Already drawn where it was written inline, or under another of
            // its names. One type, one box, whichever way the walk got here
            // first; the table's name for it is recorded all the same so a
            // second `Named` lookup is answered without another search.
            if let Some(&at) = self.by_text.get(&struct_key(&sd)) {
                self.by_path.insert(name.to_string(), at);
                self.named_drawn += 1;
                return Some(at);
            }
            if self.boxes.len() >= BOX_CAP {
                self.capped += 1;
                return None;
            }
            self.named_drawn += 1;
            return Some(self.struct_box(name.to_string(), None, &sd));
        }
        if let Some(sw) = as_switch(ty) {
            if self.boxes.len() >= BOX_CAP {
                self.capped += 1;
                return None;
            }
            self.named_drawn += 1;
            let sw = sw.clone();
            let key = switch_key(&sw);
            if let Some(&at) = self.by_text.get(&key) {
                self.by_path.insert(name.to_string(), at);
                return Some(at);
            }
            return Some(self.switch_box(name.to_string(), None, &sw, key));
        }
        None
    }

    /// One structure as a box: a row per field, then the boxes its fields reach.
    ///
    /// `path` is where the walk found it. What the box is *called* is the
    /// structure's own name, which is what the format calls the thing:
    /// `IHDR`, not `png.chunks.data.'IHDR'`. The path stays, on the box, for
    /// the reader who wants to know how they would get there.
    fn struct_box(&mut self, path: String, parent: Option<String>, sd: &Arc<StructDef>) -> usize {
        let here = self.boxes.len();
        let key = struct_key(sd);
        self.by_text.insert(key.clone(), here);
        self.by_path.insert(path.clone(), here);
        let name = if sd.name.is_empty() { path.clone() } else { sd.name.clone() };
        let sd = (**sd).clone();
        self.boxes.push(TypeBox {
            name,
            path: path.clone(),
            key,
            kind: BoxKind::Seq,
            parent,
            rows: Vec::new(),
            switch: None,
        });
        self.defs.push(Some(sd.clone()));
        // The running offset, which stops for good at the first field whose
        // width the file rather than the template settles. A position that
        // carried on past one would be a number nothing in any file agrees
        // with.
        let mut at: Option<u64> = Some(0);
        for f in &sd.fields {
            let pos = match at_text(&f.ty) {
                Some(e) => e,
                None => match at {
                    Some(bits) if bits % 8 == 0 => format!("0x{:x}", bits / 8),
                    Some(bits) => format!("0x{:x}+{}", bits / 8, bits % 8),
                    None => String::new(),
                },
            };
            self.boxes[here].rows.push(Row {
                name: f.name.to_string(),
                type_text: f.ty.display_name(),
                size_text: size_text(self.t, &f.ty),
                pos_text: pos,
                list: lists(self.t, &f.ty),
                kind: value_kind(self.t, &f.ty),
                key_num: String::new(),
                same: false,
            });
            at = match (at, static_bits(self.t, &f.ty, 0)) {
                // Every field of a union is drawn at the record's own start,
                // so the running offset never moves on. See
                // `StructDef::overlap`.
                (Some(a), _) if sd.overlap => Some(a),
                (Some(a), Some(b)) if !f.aside => Some(a + b),
                (Some(a), Some(_)) => Some(a),
                _ => None,
            };
        }
        // The types the fields reach, once every row of this box exists: a
        // field whose type is this very structure has to find the box already
        // there. Named down the path rather than down the title, so two types
        // the format happens to call the same thing do not claim each other's
        // children.
        for (i, f) in sd.fields.iter().enumerate() {
            self.field_target(here, i, &path, &f.name, &f.ty);
        }
        here
    }

    /// Where one field's type edge goes, and what the edge says.
    fn field_target(&mut self, here: usize, row: usize, owner: &str, field: &str, ty: &Ty) {
        if enters_stream(ty) {
            let later = Later { from: (here, row), role: Role::Type, owner: owner.to_string(), label: field.to_string(), ty: ty.clone() };
            self.later.push(later);
            return;
        }
        let Some((to, label)) = self.box_for(owner, field, ty) else { return };
        self.edges.push(DiagramEdge { from: (here, row), to: (to, None), role: Role::Type, label });
    }

    /// The box a type is drawn as, making it if this is the first time it has
    /// been reached: a switch's own box, a named type's box, or a box made here
    /// for a structure written inline. The label is the expression a switch
    /// reads, and empty for everything else.
    ///
    /// `owner` and `label` name the inline box when one is made, so a type the
    /// template never named is named for where it was found. Nothing for a type
    /// that is not one of the three, which is every number and every run of
    /// bytes: those say what they are in their own type column.
    fn box_for(&mut self, owner: &str, label: &str, ty: &Ty) -> Option<(usize, String)> {
        // A switch first, since a switch whose cases are structures is both and
        // the choice is what the reader has to see: skipping to the structure
        // would draw one case as though it were the only one.
        if let Some(sw) = as_switch(ty) {
            let sw = sw.clone();
            let name = format!("{owner}.{label}");
            let on = match &sw {
                Ty::Switch { on, .. } | Ty::Match { on, .. } => write_expr(on).unwrap_or_default(),
                _ => String::new(),
            };
            // One choice, one box, however many fields make it. Not scoped to
            // the type it was found in: two fields that read the same value and
            // pick between the same shapes are making one choice, and the box
            // says what that choice is rather than who is making it.
            let key = switch_key(&sw);
            if let Some(&at) = self.by_text.get(&key) {
                return Some((at, on));
            }
            if self.boxes.len() >= BOX_CAP {
                self.capped += 1;
                return None;
            }
            let to = self.switch_box(name, Some(owner.to_string()), &sw, key);
            return Some((to, on));
        }
        if let Some(target) = named_target(ty) {
            return self.named_box(&target).map(|to| (to, String::new()));
        }
        // A structure written where it is used rather than declared in the
        // table. It is still a type and still worth a box; it is named for
        // where it was found, since the template gave it no name of its own.
        let sd = as_struct(self.t, ty)?.clone();
        // The same structure reached a second time is the same box, whether it
        // was reached by another name or from another case.
        if let Some(&at) = self.by_text.get(&struct_key(&sd)) {
            return Some((at, String::new()));
        }
        let name = format!("{owner}.{label}");
        if self.boxes.len() >= BOX_CAP {
            self.capped += 1;
            return None;
        }
        Some((self.struct_box(name, Some(owner.to_string()), &sd), String::new()))
    }

    /// One switch as a box: a row per case, and an edge from each case it
    /// draws to the type that case picks.
    ///
    /// Every case gets a row, whatever is drawn: the row index is the case
    /// index, which is what the census counts by and what the case list reads.
    /// How the rows are drawn, and so which cases' types get boxes, is the
    /// [`SwitchInfo`].
    fn switch_box(&mut self, name: String, parent: Option<String>, sw: &Ty, key: String) -> usize {
        let here = self.boxes.len();
        self.by_text.insert(key.clone(), here);
        self.by_path.insert(name.clone(), here);
        // A switch has no name of its own in the IR, so it is called what it
        // reads. Not the last step of the path: a switch reached from a case of
        // another switch would then be titled by that case's value, and an ELF
        // would have three boxes called `1`. What the reader wants to know
        // about a choice is what decides it.
        let (title, full_title) = match switch_title(sw) {
            Some(full) => {
                let short = shorten_title(&full);
                let full = if short == full { String::new() } else { full };
                (short, full)
            }
            // A tag with no reading. Under a field, the field's name says
            // what is chosen (a pickle's `value`). Under a case of another
            // switch, the last step of the path is that case's key, which
            // says nothing about this choice, so the title says which case
            // it is found under, and never `_`.
            None => {
                let parent_is_switch =
                    parent.as_ref().and_then(|p| self.by_path.get(p)).is_some_and(|&i| self.boxes[i].kind == BoxKind::Switch);
                let tail = parent.as_ref().and_then(|p| name.strip_prefix(&format!("{p}."))).map(str::to_string);
                match tail {
                    Some(k) if parent_is_switch && k == "_" => ("switch under other".to_string(), String::new()),
                    Some(k) if parent_is_switch => (shorten_title(&format!("switch under {k}")), String::new()),
                    _ => (name.rsplit_once('.').map_or(name.clone(), |(_, l)| l.to_string()), String::new()),
                }
            }
        };
        self.boxes.push(TypeBox {
            name: title,
            path: name.clone(),
            key: key.clone(),
            kind: BoxKind::Switch,
            parent: parent.clone(),
            rows: Vec::new(),
            switch: None,
        });
        self.defs.push(None);
        let owner = parent.as_ref().and_then(|p| self.by_path.get(p)).copied();
        let (on, cases): (Option<&Expr>, Vec<(Key, Ty)>) = match sw {
            Ty::Switch { on, cases, default } => (
                Some(on),
                cases
                    .iter()
                    .map(|(k, ty)| (Key::Int(*k), ty.clone()))
                    .chain(std::iter::once((Key::Default, (**default).clone())))
                    .collect(),
            ),
            Ty::Match { on, cases, default } => (
                Some(on),
                cases
                    .iter()
                    .map(|(k, ty)| (Key::Text(k.clone()), ty.clone()))
                    .chain(std::iter::once((Key::Default, (**default).clone())))
                    .collect(),
            ),
            _ => (None, Vec::new()),
        };
        let tag = on.and_then(write_expr).unwrap_or_default();
        let named = on.and_then(|on| self.tag_enum(owner, on));
        let n = cases.len().saturating_sub(1);
        // Which cases read exactly the same type. The text of the whole type,
        // not its name: two structures both called `Message` with different
        // fields are two types.
        let type_ids: Vec<u32> = {
            let mut at: HashMap<String, u32> = HashMap::new();
            cases
                .iter()
                .map(|(_, ty)| {
                    let next = at.len() as u32;
                    *at.entry(ty_text(ty)).or_insert(next)
                })
                .collect()
        };
        // A case that picks another switch says which question that one
        // asks. Different types that would read the same name get the names
        // of their first fields as well, so MIDI's six `Message` rows say
        // which message each is.
        let mut texts: Vec<String> = cases.iter().map(|(_, ty)| case_type_text(ty)).collect();
        {
            // The cases of each name, where the name stands for more than one
            // type. A hint is added only when it tells every one of those
            // types apart: the field names, else the field types, else the
            // size. A hint that two of them share would add width and say
            // nothing.
            let mut by_text: HashMap<&str, Vec<usize>> = HashMap::new();
            for (i, t) in texts.iter().enumerate() {
                by_text.entry(t.as_str()).or_default().push(i);
            }
            let mut hints: Vec<(usize, String)> = Vec::new();
            for members in by_text.values() {
                let ids: HashSet<u32> = members.iter().map(|&i| type_ids[i]).collect();
                if ids.len() < 2 {
                    continue;
                }
                for how in 0..3 {
                    let got: Vec<Option<String>> = members.iter().map(|&i| type_hint(self.t, &cases[i].1, how)).collect();
                    let mut of_id: HashMap<u32, &str> = HashMap::new();
                    let mut ok = got.iter().all(Option::is_some);
                    for (&i, h) in members.iter().zip(&got) {
                        let Some(h) = h else { break };
                        match of_id.get(&type_ids[i]) {
                            Some(prev) if *prev != h.as_str() => ok = false,
                            _ => {
                                of_id.insert(type_ids[i], h);
                            }
                        }
                    }
                    let distinct: HashSet<&str> = of_id.values().copied().collect();
                    if ok && distinct.len() == ids.len() {
                        hints.extend(members.iter().zip(got).filter_map(|(&i, h)| h.map(|h| (i, h))));
                        break;
                    }
                }
            }
            for (i, h) in hints {
                texts[i] = format!("{} ({h})", texts[i]);
            }
        }
        for ((k, ty), type_text) in cases.iter().zip(texts) {
            let (label, key_num) = k.label(named.as_deref());
            let same = !matches!(k, Key::Default) && label.trim_matches(|c| c == '\'' || c == '"') == type_text;
            self.boxes[here].rows.push(Row {
                type_text,
                name: label,
                size_text: size_text(self.t, ty),
                pos_text: String::new(),
                list: lists(self.t, ty),
                kind: value_kind(self.t, ty),
                key_num,
                same,
            });
        }
        let unnamed = match &named {
            Some(def) => def
                .cases
                .iter()
                .filter(|(v, _)| !cases.iter().any(|(k, _)| matches!(k, Key::Int(x) if x == v)))
                .map(|(v, nm)| (nm.clone(), enum_number(def, *v)))
                .collect(),
            None => Vec::new(),
        };
        // How the rows are drawn: whole when there are few; else as a lookup
        // table, or grouped by the type they read, when that makes few rows;
        // else a few of the cases and the rest in the case list.
        let rows = &self.boxes[here].rows;
        let keys: Vec<KeyInfo> = cases[..n]
            .iter()
            .zip(rows.iter())
            .map(|((k, _), r)| KeyInfo {
                label: r.name.clone(),
                val: if let Key::Int(v) = k { Some(*v) } else { None },
                num: r.key_num.clone(),
            })
            .collect();
        let raw: Vec<String> = cases[..n].iter().map(|(k, _)| k.raw()).collect();
        let tys: Vec<&Ty> = cases[..n].iter().map(|(_, t)| t).collect();
        let mut groups = Vec::new();
        let form = if n < SMALL_SWITCH {
            SwitchForm::Whole
        } else if let Some(g) = lookup_groups(&keys, &raw, &tys).filter(|g| g.len() <= FOCUS_CASES) {
            groups = g;
            SwitchForm::Lookup
        } else {
            let g = type_groups(&keys, &type_ids[..n], &rows[..n]);
            if g.len() <= FOCUS_CASES && g.len() * 2 <= n {
                groups = g;
                SwitchForm::Groups
            } else {
                SwitchForm::Focus
            }
        };
        let inline: Vec<usize> = match form {
            SwitchForm::Focus => self.focus_rows(&key, n),
            _ => (0..=n).collect(),
        };
        // Which cases' types are drawn: one per group for a grouped box,
        // since every case of a group reads the same type.
        let drawn: Vec<usize> = match form {
            SwitchForm::Groups => groups.iter().filter_map(|g| g.rows.first().copied()).chain(std::iter::once(n)).collect(),
            _ => inline.clone(),
        };
        let quiet: HashSet<usize> = match form {
            SwitchForm::Groups => groups.iter().flat_map(|g| g.rows.iter().skip(1).copied()).collect(),
            _ => HashSet::new(),
        };
        self.boxes[here].switch = Some(SwitchInfo { form, tag, full_title, groups, inline, unnamed, type_ids });
        for (i, (k, ty)) in cases.iter().enumerate() {
            if !drawn.contains(&i) {
                if !quiet.contains(&i) {
                    names_reached(self.t, ty, &mut self.behind, 0);
                }
                continue;
            }
            // A case that picks a type with a box of its own fans out to it;
            // one that picks a number or a run of bytes says so in its own
            // type column and reaches nothing. A case that is itself a switch
            // gets its own box too: an ELF picks a width and then picks an
            // endianness, and stopping at the first choice would leave the
            // whole of the format behind one unopened row.
            if enters_stream(ty) {
                let later = Later { from: (here, i), role: Role::Case, owner: name.clone(), label: k.raw(), ty: ty.clone() };
                self.later.push(later);
                continue;
            }
            if let Some((to, label)) = self.box_for(&name, &k.raw(), ty) {
                self.edges.push(DiagramEdge { from: (here, i), to: (to, None), role: Role::Case, label });
            }
        }
        here
    }

    /// The cases of a big switch drawn on rows of their own: the ones the open
    /// file holds most of, or the first few, and any the reader added, in
    /// template order and the default last.
    fn focus_rows(&self, key: &str, n: usize) -> Vec<usize> {
        let found = self.open.found.get(key);
        // Listed at all, the default included, means this switch was counted.
        let counted = self.open.counted || found.is_some();
        let mut held: Vec<(usize, u64)> =
            found.map(|f| f.iter().copied().filter(|&(r, c)| r < n && c > 0).collect()).unwrap_or_default();
        let mut rows: Vec<usize> = if !counted {
            (0..n.min(FOCUS_CASES)).collect()
        } else {
            held.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            held.into_iter().take(FOCUS_CASES).map(|(r, _)| r).collect()
        };
        if let Some(added) = self.open.added.get(key) {
            rows.extend(added.iter().copied().filter(|&r| r < n));
        }
        rows.sort_unstable();
        rows.dedup();
        rows.push(n);
        rows
    }

    /// The enum the tag of a switch is read as, when the tag is a field of the
    /// structure the switch is in (or one that structure is in) and that field
    /// is an enum.
    fn tag_enum(&self, owner: Option<usize>, on: &Expr) -> Option<Arc<EnumDef>> {
        let Expr::Ref(want) = on else { return None };
        let mut at = owner;
        let mut hops = 0;
        while let Some(b) = at {
            if hops > 16 {
                break;
            }
            if let Some(Some(sd)) = self.defs.get(b) {
                if let Some(f) = sd.fields.iter().rev().find(|f| f.name.to_string() == want.to_string()) {
                    return enum_in(self.t, &f.ty, 0);
                }
            }
            at = self.boxes.get(b).and_then(|x| x.parent.as_ref()).and_then(|p| self.by_path.get(p)).copied();
            hops += 1;
        }
        None
    }

    /// The dependency edges: for every expression in every row, an edge from
    /// the row of each field it names to the row that reads it.
    ///
    /// Drawn the way the reader follows it, which is the way `graph.rs` draws
    /// the same connection: from the field that decided to the field it decided
    /// about. A name no row in scope answers produces nothing.
    fn link(&mut self) {
        // The declared types again, box by box, since the rows kept only what
        // is shown.
        let mut owed: Vec<(usize, usize, Vec<Source>)> = Vec::new();
        for (bi, b) in self.boxes.iter().enumerate() {
            let Some(sd) = self.defs[bi].as_ref() else { continue };
            for (ri, f) in sd.fields.iter().enumerate() {
                if ri >= b.rows.len() {
                    break;
                }
                let mut found = Vec::new();
                sources(&f.ty, &mut found, 0);
                if let Some(e) = &f.name_from {
                    found.push(Source { expr: e.clone(), role: Role::Name, inside: false });
                }
                if let Some(e) = &f.elem_name_from {
                    found.push(Source { expr: e.clone(), role: Role::Name, inside: false });
                }
                if !found.is_empty() {
                    owed.push((bi, ri, found));
                }
            }
        }
        for (bi, ri, found) in owed {
            for s in found {
                let Some(label) = write_expr(&s.expr) else { continue };
                let mut names = Vec::new();
                names_in(&s.expr, &mut names);
                for name in names {
                    // A run's stopping condition is worked out inside the
                    // element, so its names are the element's fields and not
                    // this structure's. Resolved from anywhere in the element's
                    // box, which then climbs out to this one exactly as a name
                    // read there would.
                    let from = match s.inside {
                        true => self.elem_box(bi, ri).and_then(|eb| self.find_row(eb, usize::MAX, &name)),
                        false => self.find_row(bi, ri, &name),
                    };
                    let Some((fb, fr)) = from else { continue };
                    self.edges.push(DiagramEdge {
                        from: (fb, fr),
                        to: (bi, Some(ri)),
                        role: s.role,
                        label: label.clone(),
                    });
                }
            }
        }
        self.edges.sort_by_key(|e| (e.from, e.to, e.role.as_str(), e.label.clone()));
        self.edges.dedup();
    }

    /// The box of what one row's elements are, for a row that is a list. That
    /// is the box its own `Type` edge reaches, which is already drawn by the
    /// time the dependency edges are worked out.
    fn elem_box(&self, from_box: usize, from_row: usize) -> Option<usize> {
        self.edges
            .iter()
            .find(|e| e.from == (from_box, from_row) && e.role == Role::Type && e.to.1.is_none())
            .map(|e| e.to.0)
    }

    /// The row a name means, seen from one row of one box: an earlier field of
    /// the same type first, then the types this one was declared inside.
    ///
    /// The same order `Expr::Ref` resolves in. A later field of the same box is
    /// taken as well, because a template may read a field declared after this
    /// one from inside a list, and an edge saying so is worth more than none.
    fn find_row(&self, from_box: usize, from_row: usize, name: &str) -> Option<(usize, usize)> {
        let mut at = Some(from_box);
        let mut row_cap = from_row;
        let mut hops = 0;
        while let Some(b) = at {
            if hops > 16 {
                break;
            }
            let boxed = &self.boxes[b];
            // Earlier in this type, which is where the format wrote it.
            if let Some(i) = boxed.rows[..row_cap.min(boxed.rows.len())].iter().rposition(|r| r.name == name) {
                return Some((b, i));
            }
            // Then anywhere in it: a list's element may read a field of its
            // container declared after the list.
            if hops > 0 {
                if let Some(i) = boxed.rows.iter().position(|r| r.name == name) {
                    return Some((b, i));
                }
            }
            at = boxed.parent.as_ref().and_then(|p| self.by_path.get(p)).copied();
            row_cap = usize::MAX;
            hops += 1;
        }
        None
    }
}

/// One key of a switch: a number, a word for a switch on text, or the default.
enum Key {
    Int(i128),
    Text(String),
    Default,
}

impl Key {
    /// The key as the template writes it, which is what the path of a box made
    /// for a case is named with.
    fn raw(&self) -> String {
        match self {
            Key::Int(k) => tag_lit(*k),
            // Quoted, so a case a format keys on the word `F32` is not read as
            // a number, and so an empty key is visible as one.
            Key::Text(k) => format!("{k:?}"),
            Key::Default => "_".to_string(),
        }
    }

    /// What the row says the key is, and the number beside it when that is
    /// the enum's name for it. A name that only spells the key's own letters
    /// (`'M.K.'`) is the key, and is written once.
    fn label(&self, named: Option<&EnumDef>) -> (String, String) {
        let raw = self.raw();
        let (Key::Int(k), Some(def)) = (self, named) else { return (raw, String::new()) };
        match def.name_of(*k) {
            Some(name) if raw == format!("'{name}'") || raw == name => (raw, String::new()),
            Some(name) => (name, enum_number(def, *k)),
            None => (raw, String::new()),
        }
    }
}

/// A value of an enum written in the base the enum is read in.
fn enum_number(def: &EnumDef, v: i128) -> String {
    if def.hex && v >= 0 {
        format!("0x{v:02x}")
    } else {
        v.to_string()
    }
}

/// The enum a field is read as, past the wrappers that do not change what its
/// value is.
fn enum_in(t: &Template, ty: &Ty, depth: u32) -> Option<Arc<EnumDef>> {
    if depth > 16 {
        return None;
    }
    match ty {
        Ty::Enum { def, .. } => Some(def.clone()),
        Ty::Sized { inner, .. }
        | Ty::SizedBits { inner, .. }
        | Ty::Origin { inner }
        | Ty::When { inner, .. }
        | Ty::Nullable { inner, .. } => enum_in(t, inner, depth + 1),
        Ty::Named(n) => t.types.get(&**n).and_then(|inner| enum_in(t, inner, depth + 1)),
        _ => None,
    }
}

/// What a case's type column says: the question a nested switch asks, the
/// number a lookup case sets, or the type's own name.
fn case_type_text(ty: &Ty) -> String {
    // Past a size or a condition round it: a FITS card's value is a switch
    // with the card's room round it, and its type column said `switch`.
    let mut inner = ty;
    for _ in 0..16 {
        inner = match inner {
            Ty::Sized { inner, .. } | Ty::SizedBits { inner, .. } | Ty::Origin { inner } | Ty::When { inner, .. } | Ty::Nullable { inner, .. } => inner,
            _ => break,
        };
    }
    // Only the last step of what it reads: the row's arrow goes to the
    // switch's own box, which has the whole title, and the row writing it
    // all out again had it cut twice.
    if let Ty::Switch { on, .. } | Ty::Match { on, .. } = inner {
        return match write_expr(on) {
            // A bare path is cut to its last step; an expression is kept whole
            // (shortened), since its last step (`record` of
            // `0 < header.record`) would misstate what is read.
            Some(e) if !space_outside_brackets(&e) => shorten_title(&format!("switch on {}", last_step(&e))),
            Some(e) => shorten_title(&format!("switch on {e}")),
            None => "switch".to_string(),
        };
    }
    match ty {
        Ty::Computed(Expr::Lit(v)) => format!("= {v}"),
        // A value worked out from others: the expression, which is what a
        // reader wants rather than the word `computed`.
        Ty::Computed(e) => match write_expr(e) {
            Some(text) => shorten_title(&format!("= {text}")),
            None => ty.display_name(),
        },
        _ => ty.display_name(),
    }
}

/// The last step of a path written out: `color_type` of
/// `earlier[…].data.color_type`. Dots inside brackets are not steps. A step
/// that is only an index keeps the step before it (`parts.0`).
fn last_step(path: &str) -> &str {
    let mut depth = 0i32;
    let mut cuts: Vec<usize> = Vec::new();
    for (i, c) in path.char_indices() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth -= 1,
            '.' if depth == 0 => cuts.push(i),
            _ => {}
        }
    }
    let mut from = match cuts.last() {
        Some(&i) => i + 1,
        None => return path,
    };
    if path[from..].chars().all(|c| c.is_ascii_digit()) && cuts.len() >= 2 {
        from = cuts[cuts.len() - 2] + 1;
    }
    &path[from..]
}

/// Whether a written expression has a space outside its brackets: an
/// operator rather than a path (`0 < header.record`, not
/// `cards[keynum = 6].body`).
fn space_outside_brackets(e: &str) -> bool {
    let mut depth = 0i32;
    for c in e.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth -= 1,
            ' ' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

/// What may tell apart two types a switch picks that have the same name, by
/// `how`: 0, the names of a structure's first fields; 1, their types; 2, the
/// size. None where there is nothing of that kind to say.
fn type_hint(t: &Template, ty: &Ty, how: u8) -> Option<String> {
    if how == 2 {
        return Some(size_text(t, ty)).filter(|s| !s.is_empty());
    }
    let sd = as_struct(t, ty)?;
    let parts: Vec<String> =
        sd.fields.iter().take(3).map(|f| if how == 0 { f.name.to_string() } else { f.ty.display_name() }).collect();
    if parts.is_empty() {
        return None;
    }
    let more = if sd.fields.len() > 3 { ", …" } else { "" };
    Some(format!("{}{more}", parts.join(", ")))
}

/// How long a switch's title may be before it is shortened.
const TITLE_CHARS: usize = 40;

/// A switch title short enough for a box. Past [`TITLE_CHARS`], the inside of
/// every bracket longer than a dozen characters becomes `…`, which keeps the
/// path the switch reads and drops the index worked out along it: FITS reads
/// `cards[keynum = 6072628362453450752 + …].body`. If that is still too long
/// the end is cut.
pub(crate) fn shorten_title(title: &str) -> String {
    if title.chars().count() <= TITLE_CHARS {
        return title.to_string();
    }
    let chars: Vec<char> = title.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        out.push(c);
        i += 1;
        if c != '[' {
            continue;
        }
        // The matching close, counting brackets opened inside.
        let mut depth = 1;
        let mut j = i;
        while j < chars.len() && depth > 0 {
            match chars[j] {
                '[' => depth += 1,
                ']' => depth -= 1,
                _ => {}
            }
            j += 1;
        }
        let inside = j.saturating_sub(1).saturating_sub(i);
        if depth == 0 && inside > 12 {
            out.push('…');
            i = j - 1;
        }
    }
    if out.chars().count() > TITLE_CHARS {
        out = out.chars().take(TITLE_CHARS - 1).collect::<String>() + "…";
    }
    out
}

/// Every named type `ty` reads, and every one those read, into `out`.
fn names_reached(t: &Template, ty: &Ty, out: &mut HashSet<String>, depth: u32) {
    if depth > 64 {
        return;
    }
    let go = |ty: &Ty, out: &mut HashSet<String>| names_reached(t, ty, out, depth + 1);
    match ty {
        Ty::Named(n) => {
            if out.insert(n.to_string()) {
                if let Some(inner) = t.types.get(&**n) {
                    go(inner, out);
                }
            }
        }
        Ty::Struct(sd) => {
            for f in &sd.fields {
                go(&f.ty, out);
            }
        }
        Ty::Switch { cases, default, .. } => {
            for (_, c) in cases.iter() {
                go(c, out);
            }
            go(default, out);
        }
        Ty::Match { cases, default, .. } => {
            for (_, c) in cases.iter() {
                go(c, out);
            }
            go(default, out);
        }
        Ty::Sized { inner, .. }
        | Ty::SizedBits { inner, .. }
        | Ty::Origin { inner }
        | Ty::At { inner, .. }
        | Ty::Nullable { inner, .. }
        | Ty::Decoded { inner, .. }
        | Ty::When { inner, .. }
        | Ty::Stitched { inner, .. }
        | Ty::Enum { inner, .. }
        | Ty::Flags { inner, .. } => go(inner, out),
        Ty::Raster { pixel, .. } => go(pixel, out),
        Ty::Array { elem, .. }
        | Ty::Repeat { elem, .. }
        | Ty::PointerList { elem, .. }
        | Ty::Chain { elem, .. }
        | Ty::Gather { elem, .. } => go(elem, out),
        _ => {}
    }
}

/// The run of digits in `raw` that spells `value`, as a pattern the run's
/// neighbours share: `'10CH'` setting 10 is `'#CH'`. None when no run of its
/// digits is the value.
fn family(raw: &str, value: i128) -> Option<String> {
    let b = raw.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if raw[start..i].parse::<i128>().ok() == Some(value) {
            return Some(format!("{}#{}", &raw[..start], &raw[i..]));
        }
    }
    None
}

/// One case key of a switch, as the grouping reads it.
struct KeyInfo {
    /// As the row writes it: the enum's name, or the key itself.
    label: String,
    /// The key's number, for a switch on a number.
    val: Option<i128>,
    /// The number beside an enum's name, in the enum's base. Empty when the
    /// label is not an enum's name.
    num: String,
}

/// A key with every run of digits written as `#`: `note on ch#` for
/// `note on ch12`. Two keys with the same pattern are a numbered sequence.
fn digit_pattern(s: &str) -> String {
    let mut out = String::new();
    let mut in_digits = false;
    for c in s.chars() {
        if c.is_ascii_digit() {
            if !in_digits {
                out.push('#');
            }
            in_digits = true;
        } else {
            out.push(c);
            in_digits = false;
        }
    }
    out
}

/// Whether two keys a run of consecutive values starts and ends with can be
/// written as `first to last` and be read right: plain numbers, or names
/// numbered the same way (`pitch bend ch1`, `pitch bend ch16`). Names that
/// are not a sequence (`text` and `device name`) cannot, since a reader could
/// not tell which keys lie between them.
fn rangeable(a: &KeyInfo, b: &KeyInfo) -> bool {
    let plain = |k: &KeyInfo| k.num.is_empty() && !k.label.starts_with('\'') && !k.label.starts_with('"');
    if plain(a) && plain(b) {
        return true;
    }
    digit_pattern(&a.label) == digit_pattern(&b.label) && a.label.chars().any(|c| c.is_ascii_digit())
}

/// A run of keys as `first to last`. When the two names differ only in their
/// last word, the words before it are written once: `pitch bend ch1 to ch16`,
/// not `pitch bend ch1 to pitch bend ch16`.
fn range_text(first: &str, last: &str) -> String {
    match (first.rsplit_once(' '), last.rsplit_once(' ')) {
        (Some((a, _)), Some((b, tail))) if a == b => format!("{first} to {tail}"),
        _ => format!("{first} to {last}"),
    }
}

/// The numbers of a range of enum-named keys, `0x80 to 0x8f`; empty when the
/// keys are not names.
fn range_num(first: &KeyInfo, last: &KeyInfo) -> String {
    if first.num.is_empty() || last.num.is_empty() {
        String::new()
    } else {
        format!("{} to {}", first.num, last.num)
    }
}

/// Splits values sorted by value into runs of consecutive numbers.
fn runs<T: Copy>(sorted: &[(i128, T)]) -> Vec<Vec<(i128, T)>> {
    let mut out: Vec<Vec<(i128, T)>> = Vec::new();
    for &(v, x) in sorted {
        match out.last_mut() {
            Some(run) if run.last().is_some_and(|&(p, _)| p + 1 == v) => run.push((v, x)),
            _ => out.push(vec![(v, x)]),
        }
    }
    out
}

/// The rows of a switch whose every case sets a number and reads nothing,
/// one per value. Keys that spell the number they set and run on from each
/// other (`'1CHN'` to `'9CHN'`) are one row of their own, written as a range.
/// None for a switch with any other kind of case.
fn lookup_groups(keys: &[KeyInfo], raw: &[String], tys: &[&Ty]) -> Option<Vec<CaseGroup>> {
    let vals: Vec<i128> = tys
        .iter()
        .map(|t| match t {
            Ty::Computed(Expr::Lit(v)) => Some(*v),
            _ => None,
        })
        .collect::<Option<_>>()?;
    if vals.is_empty() {
        return None;
    }
    let n = vals.len();
    let mut used = vec![false; n];
    let mut out: Vec<CaseGroup> = Vec::new();
    let mut families: Vec<(String, Vec<(i128, usize)>)> = Vec::new();
    for i in 0..n {
        let Some(p) = family(&raw[i], vals[i]) else { continue };
        match families.iter_mut().find(|(q, _)| *q == p) {
            Some((_, members)) => members.push((vals[i], i)),
            None => families.push((p, vec![(vals[i], i)])),
        }
    }
    for (_, mut members) in families {
        members.sort();
        members.dedup_by_key(|m| m.0);
        for run in runs(&members) {
            if run.len() < 3 {
                continue;
            }
            let (Some(&(lo, first)), Some(&(hi, last))) = (run.first(), run.last()) else { continue };
            let mut rows: Vec<usize> = run.iter().map(|&(_, i)| i).collect();
            rows.sort_unstable();
            for &r in &rows {
                used[r] = true;
            }
            // The keys spell the numbers, so the run is a sequence; written
            // with the names only when those are numbered the same way too.
            let (a, b) = (&keys[first], &keys[last]);
            let (text, num) = if rangeable(a, b) {
                (range_text(&a.label, &b.label), range_num(a, b))
            } else {
                (format!("{} to {}", raw[first], raw[last]), String::new())
            };
            out.push(CaseGroup { rows, keys: vec![text], nums: vec![num], value: format!("= {lo} to {hi}") });
        }
    }
    let mut by_value: Vec<(i128, Vec<usize>)> = Vec::new();
    for i in (0..n).filter(|&i| !used[i]) {
        match by_value.iter_mut().find(|(v, _)| *v == vals[i]) {
            Some((_, rows)) => rows.push(i),
            None => by_value.push((vals[i], vec![i])),
        }
    }
    for (v, rows) in by_value {
        // In template order, which is the order the format lists them in:
        // `'M.K.'` first, the signature nearly every file has.
        let (keys, nums) = rows.iter().map(|&r| (keys[r].label.clone(), keys[r].num.clone())).unzip();
        out.push(CaseGroup { keys, nums, rows, value: format!("= {v}") });
    }
    out.sort_by_key(|g| g.rows.first().copied().unwrap_or(usize::MAX));
    Some(out)
}

/// The keys of some cases as a row writes them, with the number beside each
/// enum name: in order of value, with runs of three or more consecutive
/// values written as a range where [`rangeable`] says the range reads right.
/// A run whose names change stem part way (`note off ch16`, `note on ch1`) is
/// split where they change.
fn key_list(keys: &[KeyInfo], rows: &[usize]) -> (Vec<String>, Vec<String>) {
    let one = |r: usize| (keys[r].label.clone(), keys[r].num.clone());
    let nums: Option<Vec<(i128, usize)>> = rows.iter().map(|&r| keys[r].val.map(|v| (v, r))).collect();
    let Some(mut nums) = nums else { return rows.iter().map(|&r| one(r)).unzip() };
    nums.sort();
    let mut out: Vec<(String, String)> = Vec::new();
    for run in runs(&nums) {
        // Cut the run wherever a key does not continue the sequence the one
        // before it is in.
        let mut pieces: Vec<Vec<usize>> = Vec::new();
        for &(_, r) in &run {
            match pieces.last_mut() {
                Some(p) if p.last().is_some_and(|&q| rangeable(&keys[q], &keys[r])) => p.push(r),
                _ => pieces.push(vec![r]),
            }
        }
        for p in pieces {
            match (p.first(), p.last()) {
                (Some(&a), Some(&b)) if p.len() >= 3 => {
                    out.push((range_text(&keys[a].label, &keys[b].label), range_num(&keys[a], &keys[b])))
                }
                _ => out.extend(p.iter().map(|&r| one(r))),
            }
        }
    }
    out.into_iter().unzip()
}

/// The cases of a switch grouped by the type they read: the same type
/// exactly (`ids`, see [`SwitchInfo::type_ids`]), so a `u8` and an `f64` are
/// two groups however alike their rows look. In template order of each
/// group's first case.
fn type_groups(keys: &[KeyInfo], ids: &[u32], rows: &[Row]) -> Vec<CaseGroup> {
    let mut order: Vec<Vec<usize>> = Vec::new();
    let mut at: HashMap<u32, usize> = HashMap::new();
    for (i, id) in ids.iter().enumerate() {
        match at.get(id) {
            Some(&g) => order[g].push(i),
            None => {
                at.insert(*id, order.len());
                order.push(vec![i]);
            }
        }
    }
    order
        .into_iter()
        .map(|members| {
            let (keys, nums) = key_list(keys, &members);
            CaseGroup { keys, nums, value: rows.get(members[0]).map(|r| r.type_text.clone()).unwrap_or_default(), rows: members }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::{Endian, Expr as E, Ty as T};

    fn strukt(name: &str, fields: Vec<(&str, T)>) -> T {
        T::structure(name, fields)
    }

    /// The types a stream unpacks to are drawn after every type outside it,
    /// a stream inside that one after those, and each arrow still leaves the
    /// row the stream is on: a field, or a case of a switch.
    #[test]
    fn what_a_stream_holds_is_drawn_after_everything_outside_it() {
        let packed = |inner: T| T::decoded(E::lit(8), crate::codec::Codec::Base64, inner);
        let one = |name: &str| strukt(name, vec![("n", T::u8())]);
        let deepest = packed(one("Deepest"));
        let root = strukt(
            "root",
            vec![
                ("tag", T::u8()),
                ("body", T::switch(E::field("tag"), vec![(1, packed(strukt("InCase", vec![("more", deepest)]))), (2, one("Beside"))], T::bytes(E::lit(0)))),
                ("packed", packed(one("InField"))),
                ("last", one("Last")),
            ],
        );
        let d = diagram(&Template::new("test", root));
        let at = |name: &str| d.types.iter().position(|b| b.name.ends_with(name)).unwrap_or_else(|| panic!("no {name} box"));
        for outside in ["Beside", "Last"] {
            for inside in ["InCase", "InField"] {
                assert!(at(outside) < at(inside), "{outside} comes after {inside}");
            }
        }
        assert!(at("InField") < at("Deepest"), "a stream in a stream comes last");
        let into = |name: &str| d.edges.iter().find(|e| e.to.0 == at(name)).unwrap_or_else(|| panic!("no arrow to {name}"));
        assert_eq!(into("InField").from, (at("root"), 2));
        assert_eq!((into("InCase").from.1, into("InCase").role), (0, Role::Case));
    }

    #[test]
    fn a_length_draws_an_arrow_to_the_run_it_sizes() {
        let root = strukt("root", vec![("len", T::u32(Endian::Big)), ("data", T::bytes(E::field("len")))]);
        let d = diagram(&Template::new("test", root));
        assert_eq!(d.types.len(), 1);
        assert_eq!(d.types[0].rows.len(), 2);
        assert_eq!(d.types[0].rows[0].pos_text, "0x0");
        assert_eq!(d.types[0].rows[0].size_text, "4 bytes");
        assert_eq!(d.types[0].rows[0].kind, "uint");
        assert_eq!(d.types[0].rows[1].pos_text, "0x4");
        assert_eq!(d.types[0].rows[1].size_text, "len bytes");
        assert_eq!(d.edges.len(), 1);
        let e = &d.edges[0];
        assert_eq!((e.from, e.to, e.role), ((0, 0), (0, Some(1)), Role::Length));
        // The label is what the relations panel writes for the same expression.
        assert_eq!(e.label, "len");
    }

    #[test]
    fn a_type_that_holds_itself_is_one_box_with_an_arrow_back_to_it() {
        let node = strukt("node", vec![("tag", T::u8()), ("child", T::Named("node".into()))]);
        let t = Template::new("tree", T::Named("node".into())).with_type("node", node);
        let d = diagram(&t);
        assert_eq!(d.types.len(), 1, "{:?}", d.types);
        assert_eq!(d.types[0].name, "node");
        assert_eq!(d.edges.len(), 1);
        assert_eq!((d.edges[0].from, d.edges[0].to, d.edges[0].role), ((0, 1), (0, None), Role::Type));
        assert_eq!(d.omitted, 0);
    }

    #[test]
    fn a_switch_is_a_box_of_its_cases() {
        let body = strukt("body", vec![("x", T::u16(Endian::Little))]);
        let root = strukt(
            "root",
            vec![
                ("kind", T::u8()),
                (
                    "payload",
                    T::Switch {
                        on: E::field("kind"),
                        cases: vec![(1i128, T::Named("body".into()))].into(),
                        default: std::sync::Arc::new(T::bytes(E::Remaining)),
                    },
                ),
            ],
        );
        let t = Template::new("test", root).with_type("body", body);
        let d = diagram(&t);
        let switch = d.types.iter().position(|b| b.kind == BoxKind::Switch).expect("a switch box");
        assert_eq!(d.types[switch].name, "switch on kind");
        assert_eq!(d.types[switch].path, "test.payload");
        assert_eq!(d.types[switch].parent.as_deref(), Some("test"));
        assert_eq!(d.types[switch].rows.len(), 2);
        assert_eq!(d.types[switch].rows[0].name, "1");
        assert_eq!(d.types[switch].rows[1].name, "_");
        // The field names the switch, the switch's case names the type, and
        // the value the switch reads names the field.
        let body_box = d.types.iter().position(|b| b.name == "body").expect("a body box");
        assert!(d.edges.iter().any(|e| e.to == (switch, None) && e.role == Role::Type && e.label == "kind"));
        assert!(d.edges.iter().any(|e| e.from == (switch, 0) && e.to == (body_box, None) && e.role == Role::Case));
        assert!(d.edges.iter().any(|e| e.to == (0, Some(1)) && e.role == Role::Type && e.label == "kind"));
    }

    /// A case whose type is another switch says which question that one asks,
    /// in the words its own box is titled with. `switch` on its own would be
    /// the same word in every such row, and the reader could not tell an ELF's
    /// choice of width from its choice of endianness.
    #[test]
    fn a_case_that_picks_another_switch_says_what_that_one_reads() {
        let inner = T::Switch {
            on: E::field("endian"),
            cases: vec![(1i128, T::u16(Endian::Little))].into(),
            default: std::sync::Arc::new(T::bytes(E::Remaining)),
        };
        let root = strukt(
            "root",
            vec![
                ("width", T::u8()),
                ("endian", T::u8()),
                (
                    "rest",
                    T::Switch {
                        on: E::field("width"),
                        cases: vec![(1i128, inner)].into(),
                        default: std::sync::Arc::new(T::bytes(E::Remaining)),
                    },
                ),
            ],
        );
        let d = diagram(&Template::new("test", root));
        let outer = d.types.iter().position(|b| b.name == "switch on width").expect("the outer switch");
        assert_eq!(d.types[outer].rows[0].type_text, "switch on endian");
        // And the box that case reaches is titled the same way, so the row and
        // the box it points at say one thing.
        assert!(d.types.iter().any(|b| b.name == "switch on endian"));
    }

    #[test]
    fn a_structure_written_inside_a_field_is_named_for_where_it_was_found() {
        let inner = strukt("inner", vec![("a", T::u8()), ("b", T::u8())]);
        let root = strukt("root", vec![("count", T::u8()), ("items", T::Array { elem: Box::new(inner), count: E::field("count") })]);
        let d = diagram(&Template::new("test", root));
        assert_eq!(d.types.len(), 2);
        assert_eq!(d.types[1].name, "inner");
        assert_eq!(d.types[1].path, "test.items");
        assert_eq!(d.types[1].parent.as_deref(), Some("test"));
        // The count is a field of the container and the element is a box of its
        // own, so both edges exist and they run in different directions.
        assert!(d.edges.iter().any(|e| e.from == (0, 0) && e.to == (0, Some(1)) && e.role == Role::Count));
        assert!(d.edges.iter().any(|e| e.from == (0, 1) && e.to == (1, None) && e.role == Role::Type));
    }

    #[test]
    fn an_element_reaching_its_containers_field_finds_it() {
        let inner = strukt("inner", vec![("body", T::bytes(E::field("width")))]);
        let root = strukt(
            "root",
            vec![("width", T::u8()), ("rows", T::Array { elem: Box::new(inner), count: E::lit(4) })],
        );
        let d = diagram(&Template::new("test", root));
        let elem = d.types.iter().position(|b| b.path == "test.rows").expect("an element box");
        assert!(d.edges.iter().any(|e| e.from == (0, 0) && e.to == (elem, Some(0)) && e.role == Role::Length));
    }

    #[test]
    fn the_same_template_draws_the_same_diagram_twice() {
        for name in crate::formats::builtin_names() {
            let Some(t) = crate::formats::builtin(name) else { continue };
            let a = diagram(&t);
            let b = diagram(&t);
            assert_eq!(a, b, "{name} drew two different diagrams");
        }
    }

    #[test]
    fn a_signature_case_reads_as_the_signature_it_is() {
        // Through the same function the IR text uses, so a case is spelled one
        // way across the whole interface: the letters where a tag spells
        // something, hex where it does not.
        let png = strukt(
            "root",
            vec![
                ("tag", T::u32(Endian::Big)),
                (
                    "body",
                    T::Switch {
                        on: E::field("tag"),
                        cases: vec![(0x4948_4452i128, T::u8()), (3i128, T::u8())].into(),
                        default: std::sync::Arc::new(T::bytes(E::Remaining)),
                    },
                ),
            ],
        );
        let d = diagram(&Template::new("test", png));
        let sw = d.types.iter().find(|b| b.kind == BoxKind::Switch).expect("a switch box");
        assert_eq!(sw.rows[0].name, "'IHDR'");
        assert_eq!(sw.rows[1].name, "3");
    }

    #[test]
    fn one_type_read_in_two_places_is_one_box() {
        let record = strukt("Record", vec![("a", T::u8())]);
        let root = strukt("root", vec![("head", record.clone()), ("tail", record)]);
        let d = diagram(&Template::new("test", root));
        // Two fields, one type, one box: `Ty::Struct` holds an `Arc`, and
        // cloning the type shares it.
        assert_eq!(d.types.len(), 2, "{:?}", d.types.iter().map(|b| &b.name).collect::<Vec<_>>());
        assert_eq!(d.types[1].name, "Record");
        let to_record: Vec<_> = d.edges.iter().filter(|e| e.to == (1, None) && e.role == Role::Type).collect();
        assert_eq!(to_record.len(), 2, "both fields point at it");
    }

    #[test]
    fn a_box_is_titled_by_the_structures_own_name_and_keeps_the_path() {
        let inner = strukt("IHDR", vec![("width", T::u32(Endian::Big))]);
        let root = strukt("png", vec![("head", inner)]);
        let d = diagram(&Template::new("test", root));
        assert_eq!(d.types[1].name, "IHDR");
        assert_eq!(d.types[1].path, "test.head");
    }

    #[test]
    fn an_optional_field_says_so_and_names_what_decides_it() {
        let root = strukt(
            "root",
            vec![("flags", T::u8()), ("extra", T::when(E::field("flags").and(E::lit(1)), T::u16(Endian::Little)))],
        );
        let d = diagram(&Template::new("test", root));
        assert_eq!(d.types[0].rows[1].type_text, "optional u16 le");
        let e = d.edges.iter().find(|e| e.role == Role::Condition).expect("a condition edge");
        assert_eq!((e.from, e.to), ((0, 0), (0, Some(1))));
        assert_eq!(e.label, "flags & 1");
    }

    #[test]
    fn a_run_that_stops_at_a_value_points_from_the_field_it_reads() {
        let elem = strukt("Chunk", vec![("kind", T::u8()), ("body", T::u8())]);
        let root = strukt(
            "root",
            vec![("chunks", T::Repeat { elem: Box::new(elem), until: Until::FieldValue { field: "kind".into(), value: 0 } })],
        );
        let d = diagram(&Template::new("test", root));
        let chunk = d.types.iter().position(|b| b.name == "Chunk").expect("an element box");
        // The field the run stops on is the element's, not the container's, so
        // the arrow leaves the element's box.
        assert!(d.edges.iter().any(|e| e.from == (chunk, 0) && e.to == (0, Some(0)) && e.role == Role::Count));
    }

    #[test]
    fn a_type_written_out_once_per_case_is_drawn_once() {
        // ID3 builds a fresh `StructDef` for each of the thirteen cases that
        // name a text frame, so nothing about the objects says they are one
        // type. What they say does.
        let Some(t) = crate::formats::builtin("id3") else { return };
        let d = diagram(&t);
        let frames: Vec<_> = d.types.iter().filter(|b| b.name == "TextFrame").collect();
        assert_eq!(frames.len(), 1, "one text frame, not {}", frames.len());
        // And the choice inside it, which used to be drawn once per copy.
        let under = frames[0].path.clone();
        let inside: Vec<_> =
            d.types.iter().filter(|b| b.kind == BoxKind::Switch && b.parent.as_deref() == Some(&under)).collect();
        assert_eq!(inside.len(), 1, "one choice inside it, not {}", inside.len());
    }

    #[test]
    fn an_elf_keeps_the_headers_it_reads_two_ways_apart() {
        // The opposite case, and the one sharing must not break: an ELF's four
        // section headers are one shape read at two widths and two byte
        // orders, and `u32 le` is not `u32 be`. Four boxes, and their rows say
        // why.
        let Some(t) = crate::formats::builtin("elf") else { return };
        let d = diagram(&t);
        let heads: Vec<_> = d.types.iter().filter(|b| b.name == "SectionHeader").collect();
        assert!(heads.len() > 1, "the endianness variants were merged into {}", heads.len());
        let spellings: std::collections::HashSet<String> =
            heads.iter().map(|b| b.rows.iter().map(|r| r.type_text.clone()).collect::<Vec<_>>().join(",")).collect();
        assert_eq!(spellings.len(), heads.len(), "two of them say the same thing and should have been shared");
    }

    /// A row says whether its field holds a list, past what the declaration
    /// wraps round it, and without reading the type column, which writes a
    /// placed list with an arrow and a run of bytes with brackets.
    #[test]
    fn a_row_says_whether_its_field_holds_a_list() {
        let root = strukt(
            "root",
            vec![
                ("n", T::u8()),
                ("nums", T::array(T::u8(), E::field("n"))),
                ("rest", T::repeat(T::u8(), crate::template::Until::End)),
                ("far", T::at(E::lit(0), T::array(T::u8(), E::lit(2)))),
                ("named", T::Named("Nums".into())),
                ("maybe", T::when(E::field("n"), T::array(T::u8(), E::lit(2)))),
                ("recs", T::chain(E::field("n"), &["n"], crate::template::Anchor::File, strukt("rec", vec![("n", T::u8())]))),
                ("data", T::bytes(E::field("n"))),
                ("packed", T::decoded(E::lit(4), crate::codec::Codec::Zlib, T::array(T::u8(), E::lit(2)))),
                ("one", strukt("one", vec![("a", T::u8())])),
            ],
        );
        let t = Template::new("test", root).with_type("Nums", T::array(T::u8(), E::lit(3)));
        let d = diagram(&t);
        let rows: Vec<(&str, bool)> = d.types[0].rows.iter().map(|r| (r.name.as_str(), r.list)).collect();
        assert_eq!(
            rows,
            vec![
                ("n", false),
                ("nums", true),
                ("rest", true),
                ("far", true),
                ("named", true),
                ("maybe", true),
                ("recs", true),
                ("data", false),
                ("packed", false),
                ("one", false),
            ]
        );
        assert_eq!(d.types[0].rows[7].type_text, "bytes[]");
    }

    #[test]
    fn every_builtin_draws_something() {
        // Templates that read the whole file as one value: a JSON document, a
        // pickle read as the object it builds, a schema, a run of machine
        // code. There is no fixed layout in them to draw.
        const WHOLE_VALUE: &[&str] = &["com", "claudetheme", "json", "omezarr", "torchlegacy", "picklefpf", "joblib", "gltf", "vrm"];
        for name in crate::formats::builtin_names() {
            let Some(t) = crate::formats::builtin(name) else { continue };
            let d = diagram(&t);
            assert_eq!(d.types.is_empty(), WHOLE_VALUE.contains(&name), "{name}: {} boxes", d.types.len());
            // Every edge lands on a row that exists: a view indexes straight
            // into these, and an index past the end is a crash in the browser
            // rather than a missing arrow.
            for e in &d.edges {
                let from = d.types.get(e.from.0).unwrap_or_else(|| panic!("{name}: edge from a box that is not there"));
                assert!(e.from.1 < from.rows.len(), "{name}: edge from row {} of {}", e.from.1, from.name);
                let to = d.types.get(e.to.0).unwrap_or_else(|| panic!("{name}: edge to a box that is not there"));
                if let Some(r) = e.to.1 {
                    assert!(r < to.rows.len(), "{name}: edge to row {r} of {}", to.name);
                }
            }
        }
    }

    /// A switch of `n` cases, each reading a structure of its own, in a record
    /// beside the tag it reads.
    fn many_cases(n: i128) -> (Template, T) {
        let cases: Vec<(i128, T)> = (0..n).map(|k| (k, strukt(&format!("Case{k}"), vec![(&*format!("f{k}"), T::u8())]))).collect();
        let sw = T::switch(E::field("kind"), cases, T::bytes(E::Remaining));
        let root = strukt("root", vec![("kind", T::u8()), ("body", sw.clone())]);
        (Template::new("test", root), sw)
    }

    fn switch_box_of<'d>(d: &'d Diagram) -> (usize, &'d TypeBox, &'d SwitchInfo) {
        let i = d.types.iter().position(|b| b.kind == BoxKind::Switch).expect("a switch box");
        let b = &d.types[i];
        (i, b, b.switch.as_ref().expect("switch info"))
    }

    #[test]
    fn a_switch_of_eight_rows_is_drawn_whole() {
        let (t, _) = many_cases(7);
        let d = diagram(&t);
        let (i, b, sw) = switch_box_of(&d);
        assert_eq!(sw.form, SwitchForm::Whole);
        assert_eq!(b.rows.len(), 8);
        assert_eq!(sw.inline, (0..8).collect::<Vec<_>>());
        assert_eq!(d.edges.iter().filter(|e| e.from.0 == i && e.role == Role::Case).count(), 7, "every case reaches its type");
    }

    #[test]
    fn a_big_switch_draws_the_first_cases_until_the_file_is_counted() {
        let (t, _) = many_cases(20);
        let d = diagram(&t);
        let (i, b, sw) = switch_box_of(&d);
        assert_eq!(sw.form, SwitchForm::Focus);
        assert_eq!(b.rows.len(), 21, "a row per case, the default last");
        assert_eq!(sw.inline, vec![0, 1, 2, 3, 4, 5, 6, 7, 20]);
        let reached: Vec<usize> = d.edges.iter().filter(|e| e.from.0 == i && e.role == Role::Case).map(|e| e.from.1).collect();
        assert_eq!(reached, (0..8).collect::<Vec<_>>(), "only the cases drawn reach a box");
        assert!(!d.types.iter().any(|b| b.name == "Case12"), "a case not drawn has no box");
        assert_eq!(d.omitted, 0, "and is not counted as left out");
    }

    #[test]
    fn a_big_switch_draws_the_cases_the_file_has_most_of_in_template_order() {
        let (t, sw_ty) = many_cases(20);
        let key = box_key(&t, &sw_ty).expect("a key");
        let mut open = DiagramOpen::default();
        // Ten cases found: the eight with the most, then put back in order.
        let found: Vec<(usize, u64)> = (0..10).map(|r| (r + 5, if r == 0 { 1 } else { 10 + r as u64 })).collect();
        open.found.insert(key.clone(), found);
        open.added.insert(key.clone(), vec![2, 99]);
        let d = diagram_with(&t, &open);
        let (i, _, sw) = switch_box_of(&d);
        // Rows 5 (×1) and 6 (×11) are the two the file holds least of, and
        // are left out. Row 2 the reader added; 99 is no row at all.
        assert_eq!(sw.inline, vec![2, 7, 8, 9, 10, 11, 12, 13, 14, 20]);
        let reached: Vec<usize> = d.edges.iter().filter(|e| e.from.0 == i && e.role == Role::Case).map(|e| e.from.1).collect();
        assert_eq!(reached, vec![2, 7, 8, 9, 10, 11, 12, 13, 14]);
    }

    #[test]
    fn cases_reading_one_type_are_one_row_and_a_u8_is_not_an_f64() {
        let shared = strukt("Message", vec![("a", T::u8()), ("b", T::u8())]);
        let mut cases: Vec<(i128, T)> = (0x80..0x90).map(|k| (k, shared.clone())).collect();
        cases.push((1, T::u8()));
        cases.push((2, T::u8()));
        cases.push((3, T::F64(Endian::Big)));
        let root = strukt("root", vec![("kind", T::u8()), ("body", T::switch(E::field("kind"), cases, T::u8()))]);
        let d = diagram(&Template::new("test", root));
        let (i, _, sw) = switch_box_of(&d);
        assert_eq!(sw.form, SwitchForm::Groups);
        let got: Vec<(Vec<String>, String, usize)> = sw.groups.iter().map(|g| (g.keys.clone(), g.value.clone(), g.rows.len())).collect();
        assert_eq!(
            got,
            vec![
                (vec!["128 to 143".to_string()], "Message".to_string(), 16),
                (vec!["1".to_string(), "2".to_string()], "u8".to_string(), 2),
                (vec!["3".to_string()], "f64 be".to_string(), 1),
            ]
        );
        // One box for the sixteen cases, reached from the first of them.
        let reached: Vec<usize> = d.edges.iter().filter(|e| e.from.0 == i && e.role == Role::Case).map(|e| e.from.1).collect();
        assert_eq!(reached, vec![0]);
    }

    #[test]
    fn a_lookup_table_is_a_row_per_value_and_a_range_per_run_of_keys() {
        let t = crate::formats::builtin("mod").expect("the MOD template");
        let d = diagram(&t);
        let b = d.types.iter().find(|b| b.name == "switch on signature").expect("the signature switch");
        let sw = b.switch.as_ref().expect("switch info");
        assert_eq!(sw.form, SwitchForm::Lookup);
        assert_eq!(b.rows.len(), 197, "196 signatures, each once, and the default");
        let got: Vec<(String, String)> = sw.groups.iter().map(|g| (g.keys.join(" "), g.value.clone())).collect();
        assert_eq!(
            got,
            vec![
                ("'M.K.' 'M!K!' 'M&K!' 'FLT4'".to_string(), "= 4".to_string()),
                ("'FLT8' 'OKTA' 'CD81'".to_string(), "= 8".to_string()),
                ("'1CHN' to '9CHN'".to_string(), "= 1 to 9".to_string()),
                ("'10CH' to '99CH'".to_string(), "= 10 to 99".to_string()),
                ("'10CN' to '99CN'".to_string(), "= 10 to 99".to_string()),
            ]
        );
        assert_eq!(b.rows[0].type_text, "= 4", "a lookup case says what it sets");
    }

    #[test]
    fn a_key_the_tags_enum_names_is_written_by_name() {
        let names: Vec<(i128, String)> = (0..12).map(|k| (k, format!("OP{k}"))).collect();
        let named: Vec<(i128, &str)> = names.iter().map(|(k, n)| (*k, n.as_str())).collect();
        let cases: Vec<(i128, T)> = (0..10).map(|k| (k, strukt(&format!("S{k}"), vec![(&*format!("f{k}"), T::u8())]))).collect();
        let root = strukt(
            "root",
            vec![("code", T::enumeration_hex("Op", T::u8(), &named)), ("body", T::switch(E::field("code"), cases, T::u8()))],
        );
        let d = diagram(&Template::new("test", root));
        let (_, b, sw) = switch_box_of(&d);
        assert_eq!((b.rows[3].name.as_str(), b.rows[3].key_num.as_str()), ("OP3", "0x03"));
        assert_eq!(sw.unnamed, vec![("OP10".to_string(), "0x0a".to_string()), ("OP11".to_string(), "0x0b".to_string())]);
        assert_eq!(sw.tag, "code");
    }

    #[test]
    fn a_key_that_reads_as_its_type_is_marked_the_same() {
        let t = crate::formats::builtin("png").expect("the PNG template");
        let d = diagram(&t);
        let b = d.types.iter().find(|b| b.name == "switch on type").expect("the chunk switch");
        let ihdr = b.rows.iter().find(|r| r.name == "'IHDR'").expect("an IHDR row");
        assert!(ihdr.same);
        assert_eq!(ihdr.type_text, "IHDR");
    }

    #[test]
    fn once_counted_a_big_switch_the_file_reached_only_through_its_default_draws_only_the_default() {
        let (t, sw_ty) = many_cases(20);
        let key = box_key(&t, &sw_ty).expect("a key");
        let mut open = DiagramOpen::default();
        open.found.insert(key.clone(), vec![(20, 5)]);
        let d = diagram_with(&t, &open);
        let (_, _, sw) = switch_box_of(&d);
        assert_eq!(sw.inline, vec![20], "only the default, not the first eight");
        // And a switch the count never reached at all, once the count is done.
        let open = DiagramOpen { counted: true, ..DiagramOpen::default() };
        let d = diagram_with(&t, &open);
        assert_eq!(switch_box_of(&d).2.inline, vec![20]);
        assert!(!d.types.iter().any(|b| b.name == "Case0"), "no case drawn, so no case's box");
    }

    /// Keys named by an enum, `names[k]` for key `k`, each case reading `ty(k)`.
    fn named_switch(names: &[(i128, &str)], ty: impl Fn(i128) -> T) -> Diagram {
        let cases: Vec<(i128, T)> = names.iter().map(|&(k, _)| (k, ty(k))).collect();
        let root = strukt(
            "root",
            vec![("code", T::enumeration_hex("Op", T::u8(), names)), ("body", T::switch(E::field("code"), cases, T::u8()))],
        );
        diagram(&Template::new("test", root))
    }

    #[test]
    fn a_run_of_enum_names_is_a_range_only_when_the_names_are_numbered_alike() {
        let mut names: Vec<(i128, String)> = (0..16).map(|k| (0x80 + k, format!("note off ch{}", k + 1))).collect();
        names.extend((0..16).map(|k| (0x90 + k, format!("note on ch{}", k + 1))));
        names.extend([(1, "text"), (2, "copyright"), (3, "track name"), (4, "device name")].map(|(k, n)| (k, n.to_string())));
        let named: Vec<(i128, &str)> = names.iter().map(|(k, n)| (*k, n.as_str())).collect();
        let msg = strukt("Message", vec![("note", T::u8()), ("velocity", T::u8())]);
        let d = named_switch(&named, |k| if k < 0x80 { T::u8() } else { msg.clone() });
        let (_, _, sw) = switch_box_of(&d);
        assert_eq!(sw.form, SwitchForm::Groups);
        let got: Vec<(Vec<String>, Vec<String>)> = sw.groups.iter().map(|g| (g.keys.clone(), g.nums.clone())).collect();
        assert_eq!(
            got,
            vec![
                (
                    vec!["note off ch1 to ch16".to_string(), "note on ch1 to ch16".to_string()],
                    vec!["0x80 to 0x8f".to_string(), "0x90 to 0x9f".to_string()]
                ),
                (
                    vec!["text".to_string(), "copyright".to_string(), "track name".to_string(), "device name".to_string()],
                    vec!["0x01".to_string(), "0x02".to_string(), "0x03".to_string(), "0x04".to_string()]
                ),
            ],
            "a range across two stems is split, and names that are no sequence are listed"
        );
    }

    #[test]
    fn types_with_one_name_and_different_fields_are_told_apart_and_numbered_apart() {
        let names: Vec<(i128, String)> = (0..20).map(|k| (k, format!("op{k}"))).collect();
        let named: Vec<(i128, &str)> = names.iter().map(|(k, n)| (*k, n.as_str())).collect();
        let d = named_switch(&named, |k| {
            if k < 10 {
                strukt("Message", vec![("note", T::u8()), ("velocity", T::u8())])
            } else {
                strukt("Message", vec![("program", T::u8())])
            }
        });
        let (_, b, sw) = switch_box_of(&d);
        let values: Vec<&str> = sw.groups.iter().map(|g| g.value.as_str()).collect();
        assert_eq!(values, vec!["Message (note, velocity)", "Message (program)"]);
        assert_eq!(sw.type_ids.len(), b.rows.len(), "an id per row, the default included");
        assert_eq!(sw.type_ids[0], sw.type_ids[9]);
        assert_ne!(sw.type_ids[0], sw.type_ids[10]);
    }

    #[test]
    fn a_nested_switch_with_no_readable_tag_is_titled_by_the_case_it_is_under() {
        let inner = T::switch(E::Deduced(crate::template::Deduce::PayloadShape), vec![(1, T::u8()), (2, T::u16(Endian::Big))], T::u8());
        let outer = T::switch(E::field("kind"), vec![(1, T::u8())], inner);
        let root = strukt("root", vec![("kind", T::u8()), ("body", outer)]);
        let d = diagram(&Template::new("test", root));
        let names: Vec<&str> = d.types.iter().filter(|b| b.kind == BoxKind::Switch).map(|b| b.name.as_str()).collect();
        assert!(!names.contains(&"_"), "{names:?}");
        assert!(names.contains(&"switch under other"), "{names:?}");
    }

    #[test]
    fn a_long_switch_title_is_shortened_inside_its_brackets() {
        let long = "switch on cards[keynum = 6072628362453450752 + (index + 1 < 10) * 4].body.value.form.code";
        assert_eq!(shorten_title(long), "switch on cards[…].body.value.form.code");
        assert_eq!(shorten_title("switch on code"), "switch on code");
        assert_eq!(range_text("note on ch1", "note on ch16"), "note on ch1 to ch16");
        assert_eq!(range_text("note off ch1", "note on ch16"), "note off ch1 to note on ch16");
        assert_eq!(range_text("'10CH'", "'99CH'"), "'10CH' to '99CH'");
        let still = shorten_title("switch on a_very_long_field_name.another_long_field_name.and_more");
        assert_eq!(still.chars().count(), 40);
        assert!(still.ends_with('…'));
    }

}

#[cfg(test)]
mod survey_forms {
    /// Prints how every big switch of every builtin template is drawn. Run by
    /// hand: `cargo test -p qubero-core --lib survey_forms -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn print_switch_forms() {
        let mut names: Vec<String> = crate::formats::builtin_names().into_iter().map(|n| n.to_string()).collect();
        names.sort();
        for name in names {
            let Some(t) = crate::formats::builtin(&name) else { continue };
            let d = super::diagram(&t);
            let capped = d.types.len() >= super::BOX_CAP;
            println!("## {name} boxes={} omitted={}{}", d.types.len(), d.omitted, if capped { " CAP" } else { "" });
            for b in &d.types {
                let Some(sw) = &b.switch else { continue };
                if sw.form == super::SwitchForm::Whole {
                    continue;
                }
                let g: Vec<String> = sw.groups.iter().map(|g| format!("{} -> {} ({})", g.keys.join(" "), g.value, g.rows.len())).collect();
                println!("{name}\t{}\t{}\trows={}\tgroups={}\n\t{}", b.name, sw.form.as_str(), b.rows.len(), sw.groups.len(), g.join("\n\t"));
            }
        }
    }
}

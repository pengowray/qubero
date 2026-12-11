//! Whether a field holds the same bytes as another field that repeats them.
//!
//! The relation is [`Field::same_as`](crate::template::Field::same_as), declared
//! on one of the two fields. A Proxmark3 dump writes a card's UID in
//! `Card.UID` and again at the start of block 0, and says so on the UID in the
//! block.
//!
//! This is not a validity rule. Neither field is wrong because the other one
//! differs: the format allows it, and real dumps have it. So the answer has no
//! part in [`NodeInfo::problem`] or the counts of wrong values. A difference
//! goes in [`NodeInfo::copy_differs`], which a view draws with the muted mark.
//!
//! There are four answers: the same, different, different in the way this field
//! usually is, and could not be compared. Only the second is marked. A field
//! that is not in this file is none of them, and there is nothing to show: a
//! dump without `SectorKeys` is an ordinary dump.
//!
//! Nothing is compared until a view asks for the node or for its copies. The
//! answer is kept until the next edit, which can be to either field.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::jsontree::JsonFold;
use super::*;
use crate::codec::{hex, Codec};
use crate::decode::read_uint;
use crate::json::Shape as J;
use crate::source::UnreadState;
use crate::template::SameAs;

/// The most bytes that are compared. The declared copies are keys and
/// identifiers of a few bytes each.
const COMPARED_BYTES: u64 = 64 * 1024;

/// The most bytes a value is shown with before it is cut short.
const SHOWN_BYTES: usize = 32;

/// The most elements of one list, and the most nodes in all, that are read to
/// find which fields repeat a JSON member. See [`Evaluator::repeats_index`].
const INDEXED_ELEMENTS: u64 = 4096;
const INDEXED_NODES: usize = 100_000;

/// What comparing a field with the field it is declared the same as came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyState {
    Same,
    Differs,
    /// They differ only in bits the template says usually differ, and the text
    /// is the sentence it says so with. See [`crate::template::UsuallySet`].
    DiffersAsUsual(String),
    /// The other field is there, and one of the two could not be read as that
    /// many bytes. The text names the one and says why: `Card.UID is empty`.
    NotCompared(String),
}

/// A field that holds the same bytes as the one asked about, as a view lists
/// it. See [`Evaluator::copies`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyLink {
    pub state: CopyState,
    /// The field in words: `Card.SAK`, or `sectors[0].manufacturer.sak`.
    pub name: String,
    /// Which bytes of the JSON value are the ones in the memory, when they are
    /// not all of them: `byte 4 of 4`.
    pub part: Option<String>,
    /// Whether the field is a JSON value, rather than one of the fields that a
    /// JSON value is repeated in.
    pub in_json: bool,
    /// Empty for a field outside the tab asking, which has `in_file` instead.
    pub path: Vec<usize>,
    /// The bits of the file the field is written in, for a field the tab asking
    /// has no path to. Only [`super::Tab`] fills it in.
    pub in_file: Option<(u64, u64)>,
    /// Its bytes, or nothing when it has none. Written as the field asked about
    /// writes its own value, so that the two can be compared by eye: `04 00`
    /// beside a run of bytes, and `0x0004` beside a little-endian number shown
    /// in hex.
    pub value: String,
    /// The bytes it was compared with, when a view of the field asked about
    /// does not show just those: a part of a JSON value, or a structure whose
    /// fields are what is shown.
    pub compared: Option<String>,
}

/// One field and the field it is declared the same as, compared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copied {
    pub state: CopyState,
    /// The other field. For a JSON value it is the string, not what the string
    /// is read as, so that going there goes to the digits.
    pub path: Vec<usize>,
    /// The other field in words: `Card.SAK`, from the JSON object's own
    /// members when it is in one.
    pub name: String,
    pub in_json: bool,
    /// Which of its bytes these are, when not all: `bytes 1 to 3 of 4`.
    pub part: Option<String>,
    /// The other field's bytes as the field that declares the copy writes its
    /// own value, or nothing when it has none.
    pub value: String,
    /// The other field's bytes, or nothing when it has none.
    bytes: Option<Vec<u8>>,
    /// The name of the field that declares the copy, and its bytes written as
    /// `value` is, or nothing when they cannot be read.
    own_name: String,
    own_value: String,
    /// The bits that differ are the ones set here, a byte for each byte of the
    /// field. Empty for two that do not differ or were not compared.
    differing: Vec<u8>,
    /// Where the bytes compared are written: the space and the bits of it. For
    /// a JSON string they are the digits, without the quotes.
    pub space: u32,
    pub start_bits: u64,
    pub end_bits: u64,
}

impl Copied {
    /// Whether bits `from` to `to` of the field, the first bit of its first
    /// byte being 0, have one that differs.
    fn differs_in(&self, from: u64, to: u64) -> bool {
        (from..to.min(self.differing.len() as u64 * 8)).any(|bit| self.differing[(bit / 8) as usize] & (0x80 >> (bit % 8)) != 0)
    }

    /// The line a view shows with the muted mark, when the two differ.
    fn mark(&self) -> Option<String> {
        if self.state != CopyState::Differs {
            return None;
        }
        let part = self.part.as_ref().map(|p| format!(", {p}")).unwrap_or_default();
        let place = if self.in_json { format!("the JSON ({}{part})", self.name) } else { format!("{}{part}", self.name) };
        Some(format!("{} is {} here, but {} in {place}", self.own_name, self.own_value, self.value))
    }
}

/// What has been compared since the last edit.
#[derive(Debug, Default)]
pub(super) struct Copies {
    /// By the field the relation is declared on. Nothing for one whose other
    /// field is not in the file.
    compared: FxHashMap<Vec<usize>, Option<Arc<Copied>>>,
    /// The fields declared the same as each field, by that field. Built when
    /// a view first asks about a JSON value.
    repeats: Option<Arc<FxHashMap<Vec<usize>, Vec<Vec<usize>>>>>,
}

impl Copies {
    pub(super) fn forget(&mut self) {
        self.compared.clear();
        self.repeats = None;
    }
}

/// The other field, found by the names the template gives.
struct Found {
    path: Vec<usize>,
    /// The names on the way to it, from the JSON object's members when it is
    /// in one.
    name: String,
    in_json: bool,
}

impl Evaluator {
    /// Compare the field at `path` with the field it is declared the same as.
    /// Nothing when no such field is declared, when either is not in the file,
    /// and for nearly every field there is.
    pub fn copy_of<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Option<Arc<Copied>>> {
        let Some(same) = self.same_as(path) else { return Ok(None) };
        if let Some(kept) = self.copies.compared.get(path) {
            return Ok(kept.clone());
        }
        let found = self.compare(doc, path, &same)?.map(Arc::new);
        self.copies.compared.insert(path.to_vec(), found.clone());
        Ok(found)
    }

    /// The text of [`NodeInfo::copy_differs`]. Out of line, so that what it
    /// builds adds nothing to the frame of `node`.
    #[cold]
    #[inline(never)]
    pub(super) fn copy_mark<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Option<String>> {
        match self.copy_of(doc, path) {
            Ok(found) => Ok(found.and_then(|c| c.mark())),
            Err(EvalError::Failed(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// The mark of a structure around the field at `path`, when bits of this
    /// field are among those that differ. The structure has no entry of its own
    /// beside the bytes, so the mark goes on the fields in it.
    pub(super) fn copy_mark_above<S: Source>(&mut self, doc: &Document<S>, path: &[usize], size: u64) -> R<Option<String>> {
        let Some(r) = self.memo.get(path) else { return Ok(None) };
        let (space, mut from, mut to) = (r.space, r.offset, r.offset + size);
        if size == 0 {
            return Ok(None);
        }
        // Bits counted from the other end of the byte: the bytes it is in.
        if from_bottom(r, size) {
            (from, to) = (from / 8 * 8, to.div_ceil(8) * 8);
        }
        for k in (1..path.len()).rev() {
            let Some(up) = self.memo.get(&path[..k]).filter(|up| up.space == space) else { break };
            let start = up.offset;
            if self.same_as(&path[..k]).is_none() {
                continue;
            }
            return match self.copy_of(doc, &path[..k]) {
                Ok(Some(c)) if c.differs_in(from.saturating_sub(start), to.saturating_sub(start)) => Ok(c.mark()),
                Ok(_) | Err(EvalError::Failed(_)) => Ok(None),
                Err(e) => Err(e),
            };
        }
        Ok(None)
    }

    /// What the structure around `path` declares the field at it the same as.
    pub(super) fn same_as(&self, path: &[usize]) -> Option<Arc<SameAs>> {
        let (&idx, parent) = path.split_last()?;
        match &self.memo.get(parent)?.ty {
            Ty::Struct(s) => s.fields.get(idx)?.same_as.clone(),
            _ => None,
        }
    }

    /// The fields that hold the same bytes as the one at `path`, each with how
    /// the two compare: the field its declaration names, or, for a JSON value,
    /// the fields declared the same as it.
    ///
    /// Apart from [`Evaluator::origins`], which says what decided a field. A
    /// copy decides nothing, so it is not an arrow in a diagram or a reason on
    /// a chip. And the second half is not cheap: it reads every structure that
    /// declares a copy, so only a view about one field asks.
    pub fn copies<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Vec<CopyLink>> {
        self.resolve(doc, path)?;
        if let Some(c) = self.copy_of(doc, path)? {
            let c = (*c).clone();
            let compared = matches!(self.memo[path].ty.base(), Ty::Struct(_)).then_some(c.own_value);
            return Ok(vec![CopyLink { state: c.state, name: c.name, part: c.part, in_json: c.in_json, path: c.path, in_file: None, value: c.value, compared }]);
        }
        self.repeated_by(doc, path)
    }

    /// The fields declared the same as the JSON value that `path` is, or is
    /// inside the reading of.
    #[cold]
    #[inline(never)]
    fn repeated_by<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Vec<CopyLink>> {
        let member = (0..=path.len()).rev().map(|k| &path[..k]).find(|p| matches!(self.memo.get(*p).map(|r| &r.ty), Some(Ty::Json(..))));
        let Some(member) = member.map(<[usize]>::to_vec) else { return Ok(Vec::new()) };
        let index = self.repeats_index(doc)?;
        let mut out = Vec::new();
        for field in index.get(&member).into_iter().flatten() {
            let Some(c) = self.copy_of(doc, field)? else { continue };
            let value = match self.own_bytes(doc, field) {
                Ok(Ok(bytes)) => self.shown_as(doc, &member, &bytes)?,
                Ok(Err(_)) | Err(EvalError::Failed(_)) => String::new(),
                Err(e) => return Err(e),
            };
            let name = self.names_to(doc, field)?;
            let compared = c.part.as_ref().map(|_| c.bytes.as_deref().map(shown).unwrap_or_default());
            out.push(CopyLink { state: c.state.clone(), name, part: c.part.clone(), in_json: false, path: field.clone(), in_file: None, value, compared });
        }
        Ok(out)
    }

    /// Every field that declares a copy, by the field it names. Reads the
    /// structures that declare one and the lists and streams they are in, and
    /// nothing else: a template that declares none costs one look at its types.
    #[inline(never)]
    fn repeats_index<S: Source>(&mut self, doc: &Document<S>) -> R<Arc<FxHashMap<Vec<usize>, Vec<Vec<usize>>>>> {
        if let Some(kept) = &self.copies.repeats {
            return Ok(kept.clone());
        }
        let mut index: FxHashMap<Vec<usize>, Vec<Vec<usize>>> = FxHashMap::default();
        let mut walk = vec![Vec::new()];
        let mut read = 0;
        while let Some(at) = walk.pop() {
            read += 1;
            if read > INDEXED_NODES {
                break;
            }
            match self.resolve(doc, &at) {
                Ok(()) => {}
                Err(e) if e.interrupted() => return Err(e),
                Err(_) => continue,
            }
            let ty = self.memo[&at].ty.clone();
            if !self.declares_copies(&ty, &mut FxHashSet::default()) {
                continue;
            }
            let children = match ty.base() {
                Ty::Struct(s) => {
                    let mut inside = Vec::new();
                    for (i, f) in s.fields.iter().enumerate() {
                        let child = [at.as_slice(), &[i]].concat();
                        if f.same_as.is_some() {
                            match self.resolve(doc, &child).and_then(|()| self.copy_of(doc, &child)) {
                                Ok(Some(c)) => index.entry(c.path.clone()).or_default().push(child.clone()),
                                Err(e) if e.interrupted() => return Err(e),
                                _ => {}
                            }
                        }
                        if self.declares_copies(&f.ty, &mut FxHashSet::default()) {
                            inside.push(child);
                        }
                    }
                    inside
                }
                _ => match self.child_count(doc, &at) {
                    Ok(n) => (0..n.min(INDEXED_ELEMENTS) as usize).map(|i| [at.as_slice(), &[i]].concat()).collect(),
                    Err(e) if e.interrupted() => return Err(e),
                    Err(_) => Vec::new(),
                },
            };
            // Last first, since the walk takes from the end: the fields come
            // out in the order the file has them.
            walk.extend(children.into_iter().rev());
        }
        let index = Arc::new(index);
        self.copies.repeats = Some(index.clone());
        Ok(index)
    }

    /// Whether any structure in `ty` declares a copy. `seen` holds the named
    /// types already looked in, since a type can contain itself.
    fn declares_copies(&self, ty: &Ty, seen: &mut FxHashSet<Arc<str>>) -> bool {
        match ty {
            Ty::Struct(s) => s.fields.iter().any(|f| f.same_as.is_some() || self.declares_copies(&f.ty, seen)),
            Ty::Array { elem, .. } | Ty::Repeat { elem, .. } => self.declares_copies(elem, seen),
            Ty::At { inner, .. }
            | Ty::Sized { inner, .. }
            | Ty::When { inner, .. }
            | Ty::Origin { inner }
            | Ty::Decoded { inner, .. }
            | Ty::Stitched { inner, .. } => self.declares_copies(inner, seen),
            Ty::Switch { cases, default, .. } => cases.iter().any(|(_, t)| self.declares_copies(t, seen)) || self.declares_copies(default, seen),
            Ty::Match { cases, default, .. } => cases.iter().any(|(_, t)| self.declares_copies(t, seen)) || self.declares_copies(default, seen),
            Ty::Named(n) => seen.insert(n.clone()) && self.template.types.get(&**n).is_some_and(|t| self.declares_copies(t, seen)),
            _ => false,
        }
    }

    /// The comparison itself.
    #[cold]
    #[inline(never)]
    fn compare<S: Source>(&mut self, doc: &Document<S>, path: &[usize], same: &SameAs) -> R<Option<Copied>> {
        self.resolve(doc, path)?;
        if matches!(self.memo[path].ty, Ty::When { .. }) {
            return Ok(None);
        }
        // One past the last field of the structure, as a constraint is: the
        // other field may be written after this one.
        let Some((_, parent)) = path.split_last() else { return Ok(None) };
        let Some(Ty::Struct(s)) = self.memo.get(parent).map(|r| &r.ty) else { return Ok(None) };
        let end = [parent, &[s.fields.len()]].concat();
        let Some(found) = self.other_field(doc, &end, &same.field)? else { return Ok(None) };

        let size = self.size_of(doc, path)?;
        let ours = match self.own_bytes(doc, path) {
            Ok(got) => got,
            Err(EvalError::Failed(why)) if !Self::is_refusal(&why) => Err(why),
            Err(e) => return Err(e),
        };
        let (theirs, (space, start, stop), digits) = self.their_bytes(doc, &found)?;
        let (mut start_bits, mut end_bits) = (start, stop);
        let len = size / 8;
        let (at, expected) = same.part.map_or((0, len), |p| (p.at, p.of));
        // Counted from 1 with the total beside it, since `byte 3` alone could
        // be counted from either.
        let part = same.part.map(|_| match len {
            1 => format!("byte {} of {expected}", at + 1),
            _ => format!("bytes {} to {} of {expected}", at + 1, at + len),
        });
        let theirs = match theirs {
            Err(why) => Err(why),
            Ok(b) if b.len() as u64 != expected || at + len > expected => Err(format!("{} has {}, expected {expected}", found.name, bytes_text(b.len() as u64))),
            Ok(b) => {
                // Only the digits of the bytes compared, when every digit is
                // one of a pair: spaces between them would put this out.
                let per = if digits { 16 } else { 8 };
                if b.len() as u64 * per == stop - start {
                    (start_bits, end_bits) = (start + at * per, start + (at + len) * per);
                }
                Ok(b[at as usize..(at + len) as usize].to_vec())
            }
        };
        let bytes = theirs.as_ref().ok().cloned();
        let value = match &bytes {
            Some(b) => self.shown_as(doc, path, b)?,
            None => String::new(),
        };
        let own_name = self.memo[path].name.text().to_string();
        let own_value = match &ours {
            Ok(b) => self.shown_as(doc, path, b)?,
            Err(_) => String::new(),
        };
        let mut differing = Vec::new();
        let state = match (self.stands_in(doc, &end, same)?, ours, theirs) {
            (_, _, Err(why)) | (Some(why), ..) | (_, Err(why), _) => CopyState::NotCompared(why),
            (_, Ok(a), Ok(b)) if a == b => CopyState::Same,
            (_, Ok(a), Ok(b)) => {
                differing = a.iter().zip(&b).map(|(a, b)| a ^ b).collect();
                match &same.usually_set {
                    Some(u) if u.bits.len() == a.len() && (0..a.len()).all(|i| differing[i] & !(u.bits[i] & a[i]) == 0) => CopyState::DiffersAsUsual(u.why.to_string()),
                    _ => CopyState::Differs,
                }
            }
        };
        Ok(Some(Copied { state, path: found.path, name: found.name, in_json: found.in_json, part, value, bytes, own_name, own_value, differing, space, start_bits, end_bits }))
    }

    /// Why the other field's value is only a stand-in, when the template says
    /// how to tell and it is one. See [`crate::template::UnlessEmpty`].
    fn stands_in<S: Source>(&mut self, doc: &Document<S>, end: &[usize], same: &SameAs) -> R<Option<String>> {
        let Some(u) = &same.unless_empty else { return Ok(None) };
        let Some(found) = self.other_field(doc, end, &u.field)? else { return Ok(None) };
        let size = self.size_of(doc, &found.path)?;
        let r = &self.memo[&found.path];
        let empty = match &r.ty {
            // Nothing between the quotes.
            Ty::Json(J::Text, _) => r.payload.map_or(size, |(_, bits)| bits) <= 16,
            Ty::Json(..) => false,
            _ => size == 0,
        };
        Ok(empty.then(|| u.why.to_string()))
    }

    /// `bytes` written as the field at `path` writes its own value: as one
    /// number in hex when that is how it reads that many bytes, and otherwise
    /// as the bytes. A JSON string is asked as what its digits are read as.
    #[cold]
    #[inline(never)]
    fn shown_as<S: Source>(&mut self, doc: &Document<S>, path: &[usize], bytes: &[u8]) -> R<String> {
        self.resolve(doc, path)?;
        let mut at = path.to_vec();
        if matches!(self.memo[path].ty, Ty::Json(..)) {
            if let Some(JsonFold::Value(inner)) = self.json_fold(doc, path)? {
                at = inner.path;
            }
        }
        Ok(match &self.memo[&at].ty {
            Ty::Enum { inner, def } if def.hex => match **inner {
                Ty::UInt { bits, endian } if bits <= 64 && u64::from(bits) == bytes.len() as u64 * 8 => {
                    read::hex_spelling(read_uint(bytes, bits, endian) as i128, bits.into())
                }
                _ => shown(bytes),
            },
            _ => shown(bytes),
        })
    }

    /// The bytes of the field at `path`, or why there are none to compare.
    fn own_bytes<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Result<Vec<u8>, String>> {
        self.resolve(doc, path)?;
        let size = self.size_of(doc, path)?;
        let (space, at) = (self.memo[path].space, self.memo[path].offset);
        if size % 8 != 0 || at % 8 != 0 || size > COMPARED_BYTES * 8 {
            return Ok(Err(format!("{} is not a short run of whole bytes", self.memo[path].name.text())));
        }
        if self.hole_under(doc, space, at, size) {
            return Ok(Err(not_read(&self.memo[path].name.text(), self.unread_in(doc, space, at, size))));
        }
        let r = self.memo[path].clone();
        Ok(Ok(self.read(doc, &r, at, size)?))
    }

    /// The bytes the other field holds, or why it has none to compare; where
    /// they are written; and whether they are written as hex digits.
    #[allow(clippy::type_complexity)]
    fn their_bytes<S: Source>(&mut self, doc: &Document<S>, found: &Found) -> R<(Result<Vec<u8>, String>, (u32, u64, u64), bool)> {
        let p = &found.path;
        let size = self.size_of(doc, p)?;
        let r = self.memo[p.as_slice()].clone();
        let (at, bits) = r.payload.unwrap_or((r.offset, size));
        let Ty::Json(shape, _) = &r.ty else {
            let bytes = match self.own_bytes(doc, p) {
                Err(EvalError::Failed(why)) if !Self::is_refusal(&why) => Err(why),
                other => other?,
            };
            return Ok((bytes, (r.space, at, at + bits), false));
        };
        if *shape != J::Text {
            return Ok((Err(format!("{} is not a string", found.name)), (r.space, at, at + bits), false));
        }
        // Between the quotes.
        let place = (r.space, at + 8, (at + bits).saturating_sub(8).max(at + 8));
        if bits > COMPARED_BYTES * 16 {
            return Ok((Err(format!("{} is too long to compare", found.name)), place, true));
        }
        let Some((codec, text)) = self.hex_digits(doc, p)? else {
            return Ok((Err(format!("{} is not read as hex digits", found.name)), place, false));
        };
        if text.is_empty() {
            return Ok((Err(format!("{} is empty", found.name)), place, true));
        }
        // The codec's own words, which are on the string's row as well.
        if let Some(fault) = hex::fault_in(codec, &text) {
            return Ok((Err(format!("{}: {}", found.name, fault.message())), place, true));
        }
        let unknown = codec == Codec::HexOrDash && !hex::unknown(&text).is_empty();
        let bytes = match hex::hex(&text) {
            _ if unknown => Err(format!("{} has \"-\" in place of hex digits", found.name)),
            Ok((bytes, _)) => Ok(bytes),
            Err(_) => Err(format!("{} is not hex", found.name)),
        };
        Ok((bytes, place, true))
    }

    /// The node `field` names, seen from `at`. Nothing when the file has no
    /// such node. Found a name at a time rather than by evaluating the
    /// expression, so that a member that is not there is told from one that is
    /// there and does not read; and it stops on the JSON string itself rather
    /// than going on into what the string is read as.
    fn other_field<S: Source>(&mut self, doc: &Document<S>, at: &[usize], field: &Expr) -> R<Option<Found>> {
        let one = |n: &Arc<str>| vec![n.to_string()];
        let (names, key, rest) = match field {
            Expr::Ref(name) => (one(name), None, Vec::new()),
            Expr::Within(names) => (names.to_vec(), None, Vec::new()),
            Expr::JsonMember { path, key, field } => match self.eval_expr(doc, at, key) {
                Ok(k) => (path.to_vec(), Some(k), field.to_vec()),
                Err(EvalError::Failed(why)) if !Self::is_refusal(&why) => return Ok(None),
                Err(e) => return Err(e),
            },
            _ => {
                debug_assert!(false, "same_as names a field, and {field:?} does not");
                return Ok(None);
            }
        };
        let Some((first, names)) = names.split_first() else { return Ok(None) };
        let Some(mut p) = self.find_field(at, first) else { return Ok(None) };
        let steps: Vec<Step> = names.iter().map(|n| Step::Name(n)).chain(key.map(Step::Key)).chain(rest.iter().map(|n| Step::Name(n))).collect();
        let mut name = vec![first.clone()];
        let mut in_json = false;
        for step in &steps {
            // Into what the last one turned out to be, as a path does.
            match self.enter_at(doc, &mut p).and_then(|()| self.resolve(doc, &p)) {
                Ok(()) => {}
                Err(EvalError::Failed(why)) if !Self::is_refusal(&why) => return Ok(None),
                Err(e) => return Err(e),
            }
            if !in_json && matches!(self.memo[&p].ty, Ty::Json(..)) {
                in_json = true;
                name.clear();
            }
            let child = match step {
                Step::Name(n) => self.child_index(doc, &p, n),
                Step::Key(k) => self.json_numbered(doc, &p, *k),
            };
            match child {
                Ok(Some(i)) => p.push(i),
                Ok(None) => return Ok(None),
                Err(EvalError::Failed(why)) if !Self::is_refusal(&why) => return Ok(None),
                Err(e) => return Err(e),
            }
            name.push(match step {
                Step::Name(n) => n.to_string(),
                Step::Key(k) => k.to_string(),
            });
        }
        self.resolve(doc, &p)?;
        Ok(Some(Found { path: p, name: name.join("."), in_json }))
    }

    /// The names on the way to `path` from what its stream holds, or from the
    /// root for a field of the file: `sectors[3].trailer.key_a`, which are the
    /// names the stream's own tab gives it.
    fn names_to<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<String> {
        let mut out = String::new();
        for k in 1..=path.len() {
            if matches!(self.memo.get(&path[..k - 1]).map(|r| &r.ty), Some(Ty::Stitched { .. } | Ty::Decoded { .. })) {
                out.clear();
                continue;
            }
            let r = match self.memo.get(&path[..k]) {
                Some(r) => r.clone(),
                None => {
                    self.resolve(doc, &path[..k])?;
                    self.memo[&path[..k]].clone()
                }
            };
            let name = r.name.text();
            if !out.is_empty() && !name.starts_with('[') {
                out.push('.');
            }
            out.push_str(&name);
        }
        Ok(out)
    }
}

/// One step of the way to the other field.
enum Step<'a> {
    Name(&'a str),
    Key(i128),
}

/// Bytes as every other view writes them, so that the two can be compared by
/// eye: `a0 a1 a2 a3 a4 a5`.
fn shown(bytes: &[u8]) -> String {
    let digits: Vec<_> = bytes.iter().take(SHOWN_BYTES).map(|b| format!("{b:02x}")).collect();
    let more = if bytes.len() > SHOWN_BYTES { "…" } else { "" };
    format!("{}{more}", digits.join(" "))
}

/// Why the field `name` was not compared, when some of its bytes, or all of
/// them, cannot be read. In the words its own row has: `2 bytes unknown`.
fn not_read(name: &str, unread: Option<SpanUnread>) -> String {
    let Some(u) = unread else { return format!("{name} can't be read") };
    let (n, of) = (u.bits.div_ceil(8), u.of.div_ceil(8));
    let (one, rest) = match u.state {
        UnreadState::Missing => ("is missing", " from the file"),
        UnreadState::Unknown => ("is unknown", ": its digits in the file are \"-\""),
        UnreadState::Undecoded => ("couldn't be decoded", ""),
        UnreadState::Packed => ("couldn't be unpacked", ""),
        UnreadState::Mixed => ("can't be read", ""),
    };
    if n == of {
        return format!("{name} {one}{rest}");
    }
    let verb = if n == 1 { one.to_string() } else { one.replace("is ", "are ") };
    format!("{n} of {of} bytes of {name} {verb}")
}

fn bytes_text(n: u64) -> String {
    if n == 1 { "1 byte".into() } else { format!("{n} bytes") }
}

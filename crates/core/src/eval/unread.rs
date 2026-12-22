//! The row of a field whose bytes are in a hole: a block missing from a dump,
//! or a byte a hex string has `-` for.
//!
//! [`Evaluator::node`] fails for such a field, and everything that works from
//! a field's value relies on that. A view lists the field all the same, since
//! where it is and what it is for are known, so the views ask for
//! [`Evaluator::row`].

use super::{CasePath, EvalError, Evaluator, NodeInfo, R, Resolved, SpanUnread, Value};
use crate::decode::fixed_bits;
use crate::document::Document;
use crate::source::{Source, UnreadState};
use crate::template::Ty;

/// Elements counted of a list whose own count is in a hole.
const PLACED: u64 = 100_000;

/// Whether `why` is a hole's reason. A field that would not read for another
/// reason, such as the end of a cut-short file, has no row.
pub(super) fn from_a_hole(why: &str) -> bool {
    UnreadState::of(why) != UnreadState::Packed
}

impl Evaluator {
    /// The node at `path` as a view lists it: [`Evaluator::node`], or a row
    /// with no value and [`NodeInfo::unread`] set for a field in a hole.
    pub fn row<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<NodeInfo> {
        match self.node(doc, path) {
            Err(EvalError::Failed(why)) => self.unread_row(doc, path, why),
            Ok(mut info) if info.list => {
                info.child_count = self.short_of_a_hole(doc, path, info.child_count)?.0;
                self.nothing_to_open(doc, path, info)
            }
            Ok(info) => self.nothing_to_open(doc, path, info),
            got => got,
        }
    }

    /// A structure or list that takes no bytes, and whose first field cannot
    /// be read for a hole, has nothing to list under it and no bytes to say
    /// anything about. Its own row says what it depends on.
    fn nothing_to_open<S: Source>(&mut self, doc: &Document<S>, path: &[usize], mut info: NodeInfo) -> R<NodeInfo> {
        if !info.composite || info.size_bits > 0 || info.child_count == 0 || self.spaces.stitch(info.space).is_none() {
            return Ok(info);
        }
        let first = [path, &[0]].concat();
        match self.resolve(doc, &first) {
            Err(EvalError::Failed(why)) if from_a_hole(&why) => {
                info.unread = Some(SpanUnread { bits: 0, of: 0, state: UnreadState::of(&why), why });
                plain_row(&mut info);
                Ok(info)
            }
            Err(e) if e.interrupted() => Err(e),
            _ => Ok(info),
        }
    }

    /// How many children a view lists under the node at `path`, and why there
    /// are not more when the file has more of them than can be found: those a
    /// list has before the one whose length is in a hole.
    pub(super) fn rows_under<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<(u64, Option<EvalError>)> {
        match self.child_count(doc, path) {
            Ok(n) => self.short_of_a_hole(doc, path, n),
            Err(EvalError::Failed(why)) if from_a_hole(&why) => Ok((self.placed_elements(doc, path)?, Some(EvalError::Failed(why)))),
            Err(e) => Err(e),
        }
    }

    /// A list counted as ending before an element that is in a hole: that
    /// element too, where it has fields of its own, and why there are no more.
    /// Only where no field comes after the list: one that does is placed where
    /// the list was counted as ending, and covers those bytes.
    fn short_of_a_hole<S: Source>(&mut self, doc: &Document<S>, path: &[usize], n: u64) -> R<(u64, Option<EvalError>)> {
        if !matches!(self.memo[path].ty, Ty::Repeat { .. }) {
            return Ok((n, None));
        }
        let Some(why) = self.list(path).repeat_trouble.clone().filter(|why| from_a_hole(why)) else { return Ok((n, None)) };
        let next = [path, &[n as usize]].concat();
        let opens = match self.resolve(doc, &next) {
            Ok(()) => {
                if !self.ends_what_holds_it(doc, path, self.memo[&next].offset)? {
                    return Ok((n, None));
                }
                has_fields(&self.memo[&next].ty)
            }
            Err(e) if e.interrupted() => return Err(e),
            Err(_) => false,
        };
        Ok((n + u64::from(opens), Some(EvalError::Failed(why))))
    }

    /// Whether the node at `path`, which ends at bit `end`, is the last field
    /// of every structure around it up to one that goes on after `end`.
    fn ends_what_holds_it<S: Source>(&mut self, doc: &Document<S>, path: &[usize], end: u64) -> R<bool> {
        for k in (0..path.len()).rev() {
            let up = &path[..k];
            let Some(r) = self.memo.get(up).filter(|r| r.space == self.memo[path].space).cloned() else { return Ok(true) };
            match &r.ty {
                Ty::Struct(s) if path[k] + 1 == s.fields.len() => {}
                _ => return Ok(false),
            }
            match self.size_of(doc, up) {
                Ok(size) if r.offset + size > end => return Ok(true),
                Err(e) if e.interrupted() => return Err(e),
                _ => {}
            }
        }
        Ok(true)
    }

    /// Whether the children before one that failed with `e` are still worth
    /// listing: it is in a hole, or placed by a field that is.
    pub(super) fn ends_at_a_hole(e: &EvalError) -> bool {
        matches!(e, EvalError::Failed(why) if from_a_hole(why))
    }

    /// The elements of the list at `path` that have a place, up to the first
    /// that would not read. That one is counted where a hole is why and it has
    /// fields of its own, since some of them may read. One that does not fit
    /// in the list is no element.
    #[cold]
    #[inline(never)]
    fn placed_elements<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<u64> {
        // A field that could not be placed has none.
        if !self.memo.get(path).is_some_and(|r| matches!(r.ty, Ty::Array { .. } | Ty::Repeat { .. })) {
            return Ok(0);
        }
        // Any number of elements that take no bytes would fit, so where they
        // stop says nothing about how many there are.
        match self.size_of(doc, path) {
            Ok(0) => return Ok(0),
            Err(e) if e.interrupted() => return Err(e),
            _ => {}
        }
        let mut at = path.to_vec();
        for i in 0..PLACED {
            at.push(i as usize);
            let got = self.resolve(doc, &at).and_then(|()| self.size_of(doc, &at));
            let opens = got.as_ref().is_err_and(Self::ends_at_a_hole) && self.memo.get(&at).is_some_and(|r| has_fields(&r.ty));
            at.pop();
            match got {
                Ok(_) => {}
                Err(e) if e.interrupted() => return Err(e),
                Err(_) => return Ok(i + u64::from(opens)),
            }
        }
        Ok(PLACED)
    }

    /// The row for the field at `path`, which failed to read with `why`. The
    /// failure again when that is not because of a hole, and for a field that
    /// cannot be placed or measured: a view has no bytes to draw for it. One
    /// that has no bytes anywhere keeps its row (see [`Self::unplaced_row`]). A
    /// structure or list that can be placed and not measured is listed up to
    /// the end of what it is in, so that the fields before the hole are.
    #[cold]
    #[inline(never)]
    fn unread_row<S: Source>(&mut self, doc: &Document<S>, path: &[usize], why: String) -> R<NodeInfo> {
        let failed = || Err(EvalError::Failed(why.clone()));
        match self.resolve(doc, path) {
            Err(EvalError::Failed(_)) => return self.unplaced_row(doc, path, &why)?.map_or_else(failed, Ok),
            other => other?,
        }
        let r = self.memo[path].clone();
        let opens = has_fields(&r.ty);
        let size = match self.size_of(doc, path) {
            Ok(size) => size,
            Err(EvalError::Failed(_)) if opens && from_a_hole(&why) => match self.room_after(doc, path, r.offset)? {
                Some(size) => size,
                None => return failed(),
            },
            Err(EvalError::Failed(_)) => return failed(),
            Err(e) => return Err(e),
        };
        let unread = match self.unread_in(doc, r.space, r.offset, size) {
            Some(unread) => unread,
            // Worked out from bytes in a hole, and in none itself.
            None if from_a_hole(&why) => SpanUnread { bits: 0, of: size, state: UnreadState::of(&why), why },
            None => return failed(),
        };
        let child_count = match (&r.ty, opens) {
            (_, false) => 0,
            (Ty::Struct(s), true) => s.fields.len() as u64,
            (_, true) => self.rows_under(doc, path)?.0,
        };
        let mut info = self.row_with_no_value(doc, path, &r, size, unread, child_count)?;
        if opens && size == 0 && child_count == 0 {
            plain_row(&mut info);
        }
        Ok(info)
    }

    /// The row for a field at `path` that `why` kept from being placed: it is
    /// there only under a condition that is in a hole, or a byte in a hole
    /// picks its type. Where it starts is known, and how long it is when there
    /// are no bytes it could have, so the row is one of no bytes that says
    /// what it depends on. Nothing for a field that may have bytes.
    #[cold]
    #[inline(never)]
    fn unplaced_row<S: Source>(&mut self, doc: &Document<S>, path: &[usize], why: &str) -> R<Option<NodeInfo>> {
        let Some((&idx, parent)) = path.split_last() else { return Ok(None) };
        if !from_a_hole(why) || !self.memo.contains_key(parent) {
            return Ok(None);
        }
        let Some(place) = self.place_child(doc, path, parent, idx)? else { return Ok(None) };
        if place.limit != place.offset && !self.takes_no_bytes(&place.ty, 0) {
            return Ok(None);
        }
        // The type under the size and the condition, which is the one the row
        // would name if it were known to be there.
        let mut ty = place.ty;
        while let Ty::Sized { inner, .. } | Ty::SizedBits { inner, .. } | Ty::Origin { inner } | Ty::When { inner, .. } = ty {
            ty = (*inner).clone();
        }
        let r = Resolved {
            name: place.name,
            ty,
            offset: place.offset,
            lsb: false,
            limit: place.offset,
            declared_size: Some(0),
            sized_how: None,
            origin: false,
            size: Some(0),
            computed: None,
            space: place.space,
            payload: None,
            machinery: place.machinery,
            elsewhere: place.elsewhere,
            aside: place.aside,
            trace_kind: place.trace_kind,
            case: CasePath::NONE,
        };
        let unread = SpanUnread { bits: 0, of: 0, state: UnreadState::of(why), why: why.to_string() };
        // A type still to be picked by the byte in the hole has no name.
        let picked = !matches!(r.ty.base(), Ty::Switch { .. } | Ty::Match { .. });
        let mut info = self.row_with_no_value(doc, path, &r, 0, unread, 0)?;
        if !picked {
            info.type_name.clear();
        }
        plain_row(&mut info);
        Ok(Some(info))
    }

    /// Whether a field declared as `ty` has no bytes of its own, whatever the
    /// file says: a value worked out, a field placed elsewhere, or either of
    /// them under a condition.
    fn takes_no_bytes(&self, ty: &Ty, depth: u32) -> bool {
        if depth > 16 {
            return false;
        }
        match ty.base() {
            Ty::When { inner, .. } | Ty::Origin { inner } => self.takes_no_bytes(inner, depth + 1),
            Ty::Switch { cases, default, .. } => cases.iter().all(|(_, ty)| self.takes_no_bytes(ty, depth + 1)) && self.takes_no_bytes(default, depth + 1),
            Ty::Named(n) => self.template.types.get(&**n).is_some_and(|ty| self.takes_no_bytes(ty, depth + 1)),
            other => fixed_bits(other) == Some(0),
        }
    }

    /// The row for a field that has no value to show, for the reason `unread`
    /// gives.
    #[cold]
    #[inline(never)]
    fn row_with_no_value<S: Source>(&mut self, doc: &Document<S>, path: &[usize], r: &Resolved, size: u64, unread: SpanUnread, child_count: u64) -> R<NodeInfo> {
        let opens = has_fields(&r.ty);
        let (consumed_by, machinery, contents, locates) = self.in_parent(path);
        let value = if opens { Value::Composite { count: child_count } } else { Value::Unread { len: size / 8 } };
        Ok(NodeInfo {
            // Bytes the file does not have cannot differ from a copy of them.
            copy_differs: None,
            path: path.to_vec(),
            name: self.label(doc, path, r)?,
            type_name: r.ty.display_name(),
            unit: self.unit_of(path, &r.ty).map(str::to_string),
            offset_bits: r.offset,
            size_bits: size,
            unread: Some(unread),
            value,
            child_count,
            composite: opens,
            list: matches!(r.ty.base(), Ty::Array { .. } | Ty::Repeat { .. }),
            problem: None,
            problems_within: self.problems.within(path),
            space: r.space,
            space_root: r.space != 0 && path.split_last().is_some_and(|(_, up)| self.memo.get(up).is_none_or(|p| p.space != r.space)),
            joined: self.spaces.stitch(r.space).is_some(),
            lsb_first: super::from_bottom(r, size),
            consumed_by,
            locates,
            machinery: if r.machinery { Some(true) } else { machinery },
            contents,
            aside: self.aside(path),
            arrives_shut: self.said_shut(path),
            inline: matches!(r.ty.base(), Ty::Struct(s) if s.inline),
            doc: self.doc_of(path, &r.ty, size),
            table: self.table_declared(path),
            value_offset_bits: r.offset,
            value_bytes: size / 8,
            editable: false,
            edit_text: None,
            read_at: None,
            read_as: None,
            refused: None,
            decoded: false,
            codec_kind: None,
            trace_kind: r.trace_kind,
            fields_at: None,
            framed: false,
            open_anywhere: Vec::new(),
            absent: false,
            line: None,
            line_declared: false,
            colour: None,
            held: None,
        })
    }

    /// The bits from `offset`, where the node at `path` starts, to the end of
    /// the innermost thing around it that has been measured.
    fn room_after<S: Source>(&mut self, doc: &Document<S>, path: &[usize], offset: u64) -> R<Option<u64>> {
        let space = self.memo[path].space;
        for k in (0..path.len()).rev() {
            let Some(up) = self.memo.get(&path[..k]).filter(|r| r.space == space).map(|r| r.offset) else { break };
            match self.size_of(doc, &path[..k]) {
                // A list can have been counted as ending before this element.
                Ok(size) if up + size > offset => return Ok(Some(up + size - offset)),
                Ok(_) => {}
                Err(e) if e.interrupted() => return Err(e),
                Err(_) => {}
            }
        }
        // Nothing around it has been: it runs to the end of the stream.
        let end = match space {
            0 => doc.len_bits(),
            _ => self.spaces.len_bits(space),
        };
        Ok(end.checked_sub(offset).filter(|&n| n > 0))
    }
}

/// Makes `info` a row with nothing to open under it.
fn plain_row(info: &mut NodeInfo) {
    info.value = Value::Unread { len: 0 };
    (info.composite, info.list, info.child_count) = (false, false, 0);
}

/// Whether a node of this type has fields or elements a view lists under it.
fn has_fields(ty: &Ty) -> bool {
    matches!(ty.base(), Ty::Struct(_) | Ty::Array { .. } | Ty::Repeat { .. })
}

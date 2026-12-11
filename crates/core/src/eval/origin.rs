//! Where a field's shape came from.
//!
//! Most fields are what the template says they are and nothing more. The
//! interesting ones are not: a GGUF string is as long as the number in front of
//! it, a metadata value is whatever type the entry named two fields back, and a
//! tensor's weights sit wherever its record said. A reader looking at 128 bytes
//! of packed nibbles needs to know which field decided that, and be able to go
//! and look at it.
//!
//! So this answers, for one field: which other fields settled its length, its
//! count, its type or its place, and where each of those is. It also answers
//! the question the other way round, for a field holding an offset: which bit
//! of the file does this number point at.

use super::listing::brief;
use super::*;

/// What one other field decided about this one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// How many bytes this field runs for.
    Length,
    /// How many bits wide the number is. Apart from `Length` because it is not
    /// bytes and because it is a different question: a run of grid values is
    /// as long as the count says, and each value in it is as wide as the
    /// packing said. See [`crate::template::Ty::UIntExpr`].
    Width,
    /// How many children it has.
    Count,
    /// Which type it is read as.
    Type,
    /// Where it starts.
    Position,
    /// What it says. A field of no bits is worked out from other fields, and
    /// those are the fields to name.
    Value,
    /// What it is called. Apart from `Value` because it decides nothing about
    /// the field's contents: a FITS column is the same bytes whatever its
    /// `TTYPE` card says, and a reader wondering where the word `flux` came
    /// from is asking a different question from one wondering where the
    /// numbers came from. See [`crate::template::Field::name_from`].
    Name,
    /// Not about this field at all: this field is an offset, and points there.
    Points,
    /// Whether the field is there at all: the expression a [`Ty::When`] is
    /// guarded by, and the fields that expression reads.
    ///
    /// Apart from `Type`, which is what a switch's expression decides, because
    /// the two read differently once they are drawn side by side. `Type` is
    /// the heavy arrow from a field to the box of the type it is read as, and
    /// an arrow saying `type` from a flag to an optional field would read as
    /// that flag naming the type. The flag decides whether the field is there,
    /// not what it is. See [`crate::eval::diagram`].
    ///
    /// The panel about one field still shows both on its Type row, where
    /// "which of these is this" covers them together; it is the word that
    /// differs, not the place. See `properties` in `web/src/inspector.ts`.
    Condition,
    /// One value a switch may read, and the type it picks when it reads it.
    ///
    /// Not `Type`, which is the connection between a field and what it is read
    /// as: this is one branch of that, and a diagram draws the two differently
    /// because they answer different questions. The field's own arrow says
    /// "this field is a choice"; a case's arrow says "and this value is what
    /// picks that shape". Nothing produces one from a file, since a resolved
    /// node has taken its case already; see [`crate::eval::diagram`].
    Case,
    /// Not about the field's shape at all: this field says what the one asking
    /// *holds*. A run of samples is as long as the chunk says whatever the
    /// sound in it is, and the channel count, the rate and the sample width
    /// are what make the run a table of sound rather than a run of numbers.
    /// See [`crate::template::TableShape`].
    Describes,
    /// Nothing decided: the field named holds the same bytes, by the format's
    /// own account. Only [`Evaluator::copies`] gives one. See
    /// [`crate::template::Field::same_as`].
    Copy,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Length => "length",
            Role::Width => "width",
            Role::Count => "count",
            Role::Type => "type",
            Role::Position => "position",
            Role::Value => "value",
            Role::Name => "name",
            Role::Points => "points",
            Role::Condition => "condition",
            Role::Case => "case",
            Role::Describes => "describes",
            Role::Copy => "copy",
        }
    }
}

/// One answer: a field, what it decided, and what it says.
#[derive(Debug, Clone, PartialEq)]
pub struct Origin {
    pub role: Role,
    /// The field as the reader would name it: `len`, or `tensors[3].offset`,
    /// or `meta_data.data_page_offset` for a field of a Parquet footer, in the
    /// names the format's specification uses.
    pub label: String,
    /// The same field named by every step the file stores on the way to it,
    /// where that differs from `label`: `fields[id = 3].value.fields[7].value`
    /// for that Parquet field, since Thrift keeps a struct as a list of
    /// entries. None for nearly every field, whose label is already that. See
    /// [`crate::template::EncodingStep`].
    pub stored: Option<String>,
    /// Where that field is, so the reader can go there. Empty when the number
    /// came from somewhere with no field of its own.
    pub path: Vec<usize>,
    /// What it says, in brief. Empty when it could not be read.
    pub value: String,
    /// For `Points`: the bit this field's value points at.
    pub target_bits: Option<u64>,
    /// For `Copy`: how the two compare.
    pub copy: Option<super::CopyState>,
    /// The bits of the file the named field is in, for a field outside the tab
    /// asking, which has no path there: a JSON value that a field of a joined
    /// stream was worked out from. Only [`super::Tab`] fills it in.
    pub in_file: Option<(u64, u64)>,
}

/// Where the answers are being collected, and whether the collector wants each
/// named field's value read back.
///
/// One reader wants both halves: a row saying `len = 40` is the whole of what
/// an inspector panel is for. The other wants only which field it was, because
/// it is asking the same question of every field in a subtree at once, and
/// reading a value means placing that field and fetching its bytes. Asking a
/// hundred thousand of those to say what they hold, so that none of it is
/// shown, is the difference between a graph that draws and one that does not.
/// See [`Evaluator::graph`].
///
/// So this is what the collection is handed instead of a bare `Vec`: the
/// expression walking below is one piece of code, and the decision about
/// values is made once, here.
pub(super) struct Sink {
    pub(super) out: Vec<Origin>,
    /// Read what each named field says, and work out what an aggregate over a
    /// list comes to.
    values: bool,
}

impl Sink {
    /// An empty collection, saying whether the reader wants what each field
    /// says as well as which field it was.
    pub(super) fn told(values: bool) -> Sink {
        Sink { out: Vec::new(), values }
    }

    fn push(&mut self, o: Origin) {
        self.out.push(o);
    }
}

impl Evaluator {
    /// Which fields settled the shape of the one at `path`, and where this one
    /// points if it is an offset. Empty for a field the template placed and
    /// sized outright, which is most of them.
    pub fn origins<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Vec<Origin>> {
        let mut sink = Sink::told(true);
        self.collect_origins(doc, path, &mut sink)?;
        Ok(sink.out)
    }

    /// The same connections, without reading what any of the named fields say.
    ///
    /// What comes back is the `(role, path)` pairs `origins` would give, with
    /// every `value` left empty. `Points` is left out as well: that answer is
    /// a bit of the file rather than a field, and the one caller wanting a
    /// field on the far end of a pointer asks [`Evaluator::points_at`] itself.
    pub(super) fn origins_no_values<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Vec<Origin>> {
        let mut sink = Sink::told(false);
        self.collect_origins(doc, path, &mut sink)?;
        Ok(sink.out)
    }

    /// Every connection into the field at `path`, in the order a reader would
    /// meet them: what placed it, what named it, what stream it came out of,
    /// what its declaration made of it, and what it points at.
    fn collect_origins<S: Source>(&mut self, doc: &Document<S>, path: &[usize], out: &mut Sink) -> R<()> {
        self.resolve(doc, path)?;
        self.placed_by(doc, path, out)?;
        self.placed_from(doc, path, out)?;
        self.joined_by(doc, path, out)?;
        // Where the name on the row came from, when the file rather than the
        // template says what the field is called.
        if let Some(from) = self.name_from(path) {
            self.from_expr(doc, path, &from, Role::Name, out)?;
        }
        self.decoded_from(doc, path, out)?;
        self.decoded_with(doc, path, out)?;
        // The declared type, before the switch picked a case and before `Sized`
        // was unwrapped: that is where the deciding expressions are.
        let declared = self.declared_ty(path)?;
        self.wrapper_origins(doc, path, declared, out)?;
        // Where the file described this node's type, when it did: the record a
        // builder read, and the description of this member inside it.
        for o in self.schema_origins(doc, path)? {
            out.push(o);
        }
        let base = self.memo[path].ty.without_sentinel().clone();
        self.base_origins(doc, path, &base, out)?;
        // A bit of the file rather than a field, so only the reader who can
        // show a bit is told about it.
        if out.values {
            if let Some((label, bits, _)) = self.points_at(doc, path)? {
                out.push(Origin {
                    role: Role::Points,
                    label,
                    stored: None,
                    path: Vec::new(),
                    value: String::new(),
                    target_bits: Some(bits),
                    copy: None,
                    in_file: None,
                });
            } else if let Some(o) = self.points_from(doc, path)? {
                out.push(o);
            }
        }
        Ok(())
    }

    /// Where this field points, for an offset a sibling reads to place what it
    /// holds: a TIFF entry's four bytes and the text they lead to, a header's
    /// address and the table at it. The commonest pointer in any format, and
    /// the one a table of offsets does not cover.
    ///
    /// The far end is the sibling's contents rather than the sibling, since
    /// the sibling covers no bytes of its own: it is written here and read
    /// there. What comes back names it as the reader sees it, `values`, and
    /// says what is at the other end, so a row can lead with the address and
    /// still say what is there.
    fn points_from<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Option<Origin>> {
        let Some((&idx, parent)) = path.split_last() else { return Ok(None) };
        let Some(Ty::Struct(def)) = self.memo.get(parent).map(|r| r.ty.base().clone()) else { return Ok(None) };
        let Some(me) = def.fields.get(idx).map(|f| f.name.clone()) else { return Ok(None) };
        // The sibling this field settles the shape of, which the template
        // already says. Asking it rather than every sibling in turn keeps a
        // record of three hundred fields to one field resolved.
        let Some(j) = crate::machinery::consumers(&def).get(idx).copied().flatten() else { return Ok(None) };
        let Some(name) = def.fields.get(j).map(|f| f.name.to_string()) else { return Ok(None) };
        let mut there = parent.to_vec();
        there.push(j);
        if self.resolve(doc, &there).is_err() {
            return Ok(None);
        }
        // What the field turned out to be, not what it was declared as: an
        // ELF section's name is a switch over whether the file has a name
        // table at all, and only the case this file took is read at an
        // address. A case nobody took points nowhere.
        let Some(at) = self.address_of(&there) else { return Ok(None) };
        // The sibling may be placed by an address of its own that this field
        // has nothing to do with: it settled its length, or how many of it
        // there are. Then the two are related, but not by pointing.
        if !crate::machinery::names_in(&at).iter().any(|n| *n == me) {
            return Ok(None);
        }
        // The one thing the pointer holds, which is where the bytes are.
        there.push(0);
        let Ok(info) = self.node(doc, &there) else { return Ok(None) };
        // A list, and a value that is there and empty, have their own answers:
        // the same ones the line over the pointer's own bytes gives.
        let said = match &info.line {
            Some(line) => line.clone(),
            None => brief(&info.value),
        };
        let value = super::listing::far_end(&info, said);
        Ok(Some(Origin {
            role: Role::Points,
            label: name,
            stored: None,
            path: Vec::new(),
            value,
            target_bits: Some(info.offset_bits),
            copy: None,
            in_file: None,
        }))
    }

    /// The address a resolved field is read at, for a field that is somewhere
    /// other than where it is written. None for a field that is where it is
    /// written, which is nearly all of them.
    fn address_of(&self, path: &[usize]) -> Option<Expr> {
        let mut ty = self.memo.get(path)?.ty.clone();
        for _ in 0..8 {
            match ty {
                Ty::At { at, .. } => return Some(at),
                Ty::Named(n) => ty = self.template.types.get(&*n)?.clone(),
                Ty::Sized { inner, .. } | Ty::Origin { inner } => ty = *inner,
                _ => return None,
            }
        }
        None
    }

    /// Where this field points, for a field an earlier list of pointers reads
    /// its offsets from. The answer is where that list put the matching child,
    /// which is the same arithmetic the list already did.
    ///
    /// Three things come back, because two readers want different halves of
    /// the same fact. An inspector wants the bit, since what it can do with the
    /// answer is put the cursor there. A graph wants the node, since what it
    /// can do is draw an arrow to it, and working the node out again from the
    /// bit would be a second, worse answer: the bit is counted in whatever
    /// space the list was read in, and a stream's offsets are not the file's.
    pub(super) fn points_at<S: Source>(
        &mut self,
        doc: &Document<S>,
        path: &[usize],
    ) -> R<Option<(String, u64, Vec<usize>)>> {
        let Some((list, idx, name)) = self.pointer_use(doc, path) else { return Ok(None) };
        let mut child = list;
        child.push(idx);
        if self.resolve(doc, &child).is_err() {
            return Ok(None);
        }
        Ok(Some((name, self.memo[&child].offset, child)))
    }

    /// The pointer list that reads this field as one of its offsets: where the
    /// list is, which of its children this field places, and what that child is
    /// called.
    fn pointer_use<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> Option<(Vec<usize>, usize, String)> {
        for k in 0..path.len().saturating_sub(1) {
            let (parent, arr, idx) = (&path[..k], path[k], path[k + 1]);
            let Some(Ty::Struct(s)) = self.memo.get(parent).map(|r| &r.ty).cloned() else { continue };
            let Some(array) = s.fields.get(arr).cloned() else { continue };
            for (j, f) in s.fields.iter().enumerate() {
                let Ty::PointerList { offsets, field, .. } = &f.ty else { continue };
                if **offsets != *array.name || !self.names_field(doc, path, k + 2, &field.clone()) {
                    continue;
                }
                let mut list = parent.to_vec();
                list.push(j);
                return Some((list, idx, format!("{}[{idx}]", f.name)));
            }
        }
        None
    }

    /// Whether what is left of the path past `from` is the field a pointer list
    /// names, which is one named field of the element, or the element itself.
    fn names_field<S: Source>(&mut self, doc: &Document<S>, path: &[usize], from: usize, field: &[String]) -> bool {
        if path.len() != from + field.len() {
            return false;
        }
        let mut p = path[..from].to_vec();
        matches!(self.descend(doc, &mut p, field), Ok(true)) && p == path
    }

    /// The offset that placed a child of a pointer list.
    fn placed_by<S: Source>(&mut self, doc: &Document<S>, path: &[usize], out: &mut Sink) -> R<()> {
        let Some((&idx, list)) = path.split_last() else { return Ok(()) };
        let Some(r) = self.memo.get(list) else { return Ok(()) };
        let Ty::PointerList { offsets, field, .. } = &r.ty else { return Ok(()) };
        let (offsets, field) = (offsets.to_string(), field.clone());
        let Some(mut p) = self.find_field(list, &offsets) else { return Ok(()) };
        p.push(idx);
        let mut label = format!("{offsets}[{idx}]");
        if !field.is_empty() {
            if !self.descend(doc, &mut p, &field)? {
                return Ok(());
            }
            label = format!("{label}.{}", field.join("."));
        }
        let o = self.origin_from(doc, out.values, Role::Position, label, p, list)?;
        out.push(o);
        Ok(())
    }

    /// The address that placed a field, for the two ways a format writes one
    /// down that are not a table of offsets.
    ///
    /// Both are facts about the thing above: what an `At` holds is at the
    /// address the `At` names, and an element of a chain is where the element
    /// before it said. The node the cursor lands on is the child in either
    /// case, since neither the `At` nor the chain covers any bytes of its own,
    /// so answering only for the parent would answer for a node nobody is
    /// standing on.
    fn placed_from<S: Source>(&mut self, doc: &Document<S>, path: &[usize], out: &mut Sink) -> R<()> {
        let Some((_, parent)) = path.split_last() else { return Ok(()) };
        let Some(r) = self.memo.get(parent) else { return Ok(()) };
        match &r.ty {
            // Read where the `At` was declared, which is where its expression
            // was evaluated: `program_header_offset` is a field of the header,
            // not of the table it places.
            Ty::At { at, .. } => {
                let at = at.clone();
                self.from_expr(doc, parent, &at, Role::Position, out)
            }
            Ty::Chain { .. } => self.placed_in_chain(doc, path, out),
            Ty::Gather { .. } => self.placed_in_gather(doc, path, out),
            _ => Ok(()),
        }
    }

    /// Where one element of a gather came from: the record the walk found, and
    /// then the fields of it the offset was read from. The record first,
    /// because it is the answer to "which of the three hundred descriptors put
    /// this here", and the fields second, for the arithmetic.
    fn placed_in_gather<S: Source>(&mut self, doc: &Document<S>, path: &[usize], out: &mut Sink) -> R<()> {
        let Some((&idx, list)) = path.split_last() else { return Ok(()) };
        let Some(Ty::Gather { offset, .. }) = self.memo.get(list).map(|r| r.ty.clone()) else { return Ok(()) };
        let record = self.gathered_record(doc, list, idx)?;
        let label = self.gathered_label(doc, list, &record)?;
        let o = self.origin_from(doc, out.values, Role::Position, label, record.clone(), list)?;
        out.push(o);
        let (end, _) = self.record_frame(doc, &record)?;
        self.from_expr(doc, &end, &offset, Role::Position, out)
    }

    /// Where one element of a chain came from: the expression that found the
    /// first element, or the field of the element before it that named this
    /// one. The second is the answer a reader of a linked list wants, and it is
    /// a field they can go to and read.
    fn placed_in_chain<S: Source>(&mut self, doc: &Document<S>, path: &[usize], out: &mut Sink) -> R<()> {
        let Some((&idx, list)) = path.split_last() else { return Ok(()) };
        let Some(r) = self.memo.get(list) else { return Ok(()) };
        let Ty::Chain { first, next, .. } = &r.ty else { return Ok(()) };
        let (first, next, name) = (first.clone(), next.clone(), r.name.text());
        if idx == 0 {
            return self.from_expr(doc, list, &first, Role::Position, out);
        }
        let mut p = list.to_vec();
        p.push(idx - 1);
        if !self.descend(doc, &mut p, &next)? {
            return Ok(());
        }
        let label = format!("{name}[{}].{}", idx - 1, next.join("."));
        let o = self.origin_from(doc, out.values, Role::Position, label, p, list)?;
        out.push(o);
        Ok(())
    }

    /// What measured the one thing a joined stream holds: the total that cut
    /// it, worked out where the stream is declared, and what a part was
    /// claimed to come to, worked out in the structure the part's run is a
    /// field of. The diagram draws the same two as lengths of the stream.
    ///
    /// The first part stands for every part, which are all measured the same
    /// way, each in its own structure. A field named there is written with that
    /// structure in front of it, `blocks[0].original_size`, since a bare
    /// `original_size` beside a stream of sixteen thousand blocks names none
    /// of them. A field the name reaches outside the structure, as Godot's
    /// `block_size` is one field beside the stream for every block, is written
    /// as it is.
    fn joined_by<S: Source>(&mut self, doc: &Document<S>, path: &[usize], out: &mut Sink) -> R<()> {
        let Some((_, parent)) = path.split_last() else { return Ok(()) };
        let Some(Ty::Stitched { from, part_len, len, .. }) = self.memo.get(parent).map(|r| r.ty.clone()) else {
            return Ok(());
        };
        if let Some(len) = &len {
            self.from_expr(doc, parent, len, Role::Length, out)?;
        }
        let Some(part_len) = &part_len else { return Ok(()) };
        let frame = match self.first_part_frame(doc, parent) {
            Ok(Some(frame)) => frame,
            Err(e) if e.interrupted() => return Err(e),
            _ => return Ok(()),
        };
        let mut named = Sink::told(out.values);
        self.from_expr(doc, &frame.end, part_len, Role::Length, &mut named)?;
        let holder = self.walk_label(doc, parent, &from, &frame.holder)?;
        let short = match out.values.then(|| self.short_label(doc, parent, &frame.holder)) {
            Some(Ok(Some(short))) => short,
            Some(Err(e)) if e.interrupted() => return Err(e),
            _ => holder.clone(),
        };
        for mut o in named.out {
            if !holder.is_empty() && o.path.starts_with(&frame.holder) && !parent.starts_with(&frame.holder) {
                let stored = format!("{holder}.{}", o.stored.as_deref().unwrap_or(&o.label));
                o.label = format!("{short}.{}", o.label);
                o.stored = (stored != o.label).then_some(stored);
            }
            out.push(o);
        }
        Ok(())
    }

    /// The stream a field came out of, for anything read inside a decoded run.
    ///
    /// This is the connection a reader most needs and the one the offsets
    /// cannot show: the field is at `+0x1c`, and `+0x1c` of *what* is the
    /// question. The answer is the compressed run, which is a field of the
    /// file with a place of its own to go and look at.
    fn decoded_from<S: Source>(&mut self, doc: &Document<S>, path: &[usize], out: &mut Sink) -> R<()> {
        if self.memo.get(path).is_none_or(|r| r.space == 0) {
            return Ok(());
        }
        // The nearest stream above it, which is the one whose bytes these are.
        // A stream inside a stream names the inner one: that is the space the
        // field's offset counts in.
        let found = (0..path.len()).rev().find_map(|k| match self.memo.get(&path[..k]) {
            Some(r) => match &r.ty {
                Ty::Decoded { codec, .. } => Some((path[..k].to_vec(), codec.as_str(), r.name.text())),
                _ => None,
            },
            None => None,
        });
        let Some((stream, codec, label)) = found else { return Ok(()) };
        let mut o = self.origin(doc, out.values, Role::Value, label, stream);
        // What the run says, as a field, is a preview of compressed bytes and
        // tells the reader nothing. What is worth saying is which codec opened
        // it.
        o.value = if out.values { codec.to_string() } else { String::new() };
        out.push(o);
        Ok(())
    }

    /// The table a symbol was decoded with, for anything laid out from a trace.
    ///
    /// A literal in a deflate stream is nine bits, and which nine bits is not
    /// a fact about those bits: it is a fact about the Huffman table the block
    /// declared thirty rows above. That table is a field with a place of its
    /// own, so the answer is a row saying which block, that the reader can go
    /// to.
    fn decoded_with<S: Source>(&mut self, doc: &Document<S>, path: &[usize], out: &mut Sink) -> R<()> {
        // The nearest block above this node, which is the one whose header and
        // tables settled what its symbols mean.
        let found = (0..path.len()).rev().find_map(|k| match self.memo.get(&path[..k]).map(|r| &r.ty) {
            Some(Ty::Traced { part: crate::template::TracedPart::Block(_) }) => Some(path[..k].to_vec()),
            _ => None,
        });
        let Some(block) = found else { return Ok(()) };
        if block == path {
            return Ok(());
        }
        // A JPEG MCU settles nothing about its codes: the tables do, and they
        // are segments of the file before the scan. So a code names the table
        // it was read with, and the blocks and markers of an MCU name nothing.
        if self.trace_for(path).is_some_and(|(_, t)| !t.units().is_empty()) {
            if let Some(o) = self.jpeg_table(doc, path, out.values)? {
                out.push(o);
            }
            return Ok(());
        }
        let label = self.memo.get(&block).map(|r| r.name.text()).unwrap_or_default();
        let mut o = self.origin(doc, out.values, Role::Type, label, block);
        // What the block reads as is a count of its children, which says
        // nothing. What settled the symbol is how the block coded them.
        o.value = String::new();
        out.push(o);
        Ok(())
    }

    /// The Huffman table a JPEG code was read with: the one the scan header
    /// named by class and id for the code's channel, as defined in the last
    /// segment before the scan that defined it.
    ///
    /// The decoder says where that definition is, as bytes of the segments it
    /// was handed; those start where the stream's packing says, so the
    /// definition is a stretch of the file, and the field covering the whole
    /// of it is the table the listing shows. Nothing for a node that is not a
    /// code of an 8×8 block, and nothing for a JPEG read inside another
    /// stream, whose segments are not bits of the file this reading locates
    /// in.
    fn jpeg_table<S: Source>(&mut self, doc: &Document<S>, path: &[usize], values: bool) -> R<Option<Origin>> {
        let Some((&idx, parent)) = path.split_last() else { return Ok(None) };
        let Some(Ty::Traced { part: crate::template::TracedPart::Unit(j) }) = self.memo.get(parent).map(|r| r.ty.clone()) else {
            return Ok(None);
        };
        let Some(k) = (0..path.len()).rev().find(|&k| matches!(self.memo.get(&path[..k]).map(|r| &r.ty), Some(Ty::Decoded { .. }))) else {
            return Ok(None);
        };
        let stream = path[..k].to_vec();
        let (space, segments) = match &self.memo[&stream] {
            Resolved { space, ty: Ty::Decoded { codec: Packing::JpegScan { segments }, .. }, .. } => (*space, segments.clone()),
            _ => return Ok(None),
        };
        if space != 0 {
            return Ok(None);
        }
        let from = match self.eval_expr(doc, &stream, &segments) {
            Ok(v) => v as u64,
            Err(e) if e.interrupted() => return Err(e),
            Err(_) => return Ok(None),
        };
        let found = self.trace_for(path).and_then(|(_, t)| {
            let unit = t.units().get(j as usize)?;
            let step = t.step(unit.steps.start as usize + idx)?;
            let sc = t.jpeg()?.scan.iter().find(|s| s.index == unit.channel)?;
            Some(match step.kind {
                crate::codec::StepKind::Dc { .. } => (format!("DC table {}", sc.dc_table), sc.dc_at),
                crate::codec::StepKind::Ac { .. } | crate::codec::StepKind::Zrl { .. } | crate::codec::StepKind::Eob { .. } => {
                    (format!("AC table {}", sc.ac_table), sc.ac_at)
                }
                _ => return None,
            })
        });
        let Some((label, (start, end))) = found else { return Ok(None) };
        let (start, end) = ((from + start as u64) * 8, (from + end as u64) * 8);
        let mut table = self.locate(doc, start)?;
        loop {
            let n = self.node(doc, &table)?;
            if n.offset_bits <= start && end <= n.offset_bits + n.size_bits {
                break;
            }
            if table.pop().is_none() {
                return Ok(None);
            }
        }
        let mut o = self.origin(doc, values, Role::Type, label, table);
        // What the table reads as is its name again; the label says it.
        o.value = String::new();
        Ok(Some(o))
    }

    /// What the type says before the file has been consulted: the field's own
    /// declaration, with nothing chosen and no window unwrapped yet.
    pub(super) fn declared_ty(&self, path: &[usize]) -> R<Ty> {
        let Some((&idx, parent)) = path.split_last() else { return Ok(self.template.root.clone()) };
        match self.memo.get(parent).map(|r| &r.ty) {
            Some(Ty::Struct(s)) => match s.fields.get(idx) {
                Some(f) => Ok(f.ty.clone()),
                None => fail("no such field"),
            },
            Some(
                Ty::Array { elem, .. }
                | Ty::Repeat { elem, .. }
                | Ty::PointerList { elem, .. }
                | Ty::Chain { elem, .. }
                | Ty::Gather { elem, .. },
            ) => Ok((**elem).clone()),
            // The one thing these hold, which is what the child was declared
            // as. Without this, asking what shaped a stream's contents, or
            // what an `At` points at, is an error rather than an answer.
            Some(Ty::Decoded { .. }) if idx == 1 => Ok(Ty::Traced { part: crate::template::TracedPart::Blocks }),
            Some(Ty::At { inner, .. } | Ty::Decoded { inner, .. }) => Ok((**inner).clone()),
            Some(Ty::Stitched { inner, .. }) => Ok((**inner).clone()),
            // A node laid out from a trace has no declaration to give back:
            // the decoder made it, and what it is, is what it turned out to
            // be. So the answer is the node itself.
            Some(Ty::Traced { .. }) => match self.memo.get(path) {
                Some(r) => Ok(r.ty.clone()),
                None => fail("not resolved"),
            },
            _ => fail("not a composite"),
        }
    }

    /// The wrappers around a type: a window with a size, and a switch that
    /// picks by an earlier value. Stops at the switch, since which case it took
    /// is already in the memo and is where `base_origins` reads from.
    fn wrapper_origins<S: Source>(
        &mut self,
        doc: &Document<S>,
        path: &[usize],
        mut ty: Ty,
        out: &mut Sink,
    ) -> R<()> {
        for _ in 0..64 {
            match ty {
                Ty::Named(n) => match self.template.types.get(&*n) {
                    Some(t) => ty = t.clone(),
                    None => return Ok(()),
                },
                Ty::Sized { size, inner } => {
                    self.from_expr(doc, path, &size, Role::Length, out)?;
                    ty = *inner;
                }
                // Not the address an `At` names: that is where its *contents*
                // are, and the field itself sits where it was declared and
                // covers nothing. Answering here would put the expression
                // under a position it did not decide. See `placed_from`, which
                // answers for the node that is actually at that address.
                Ty::At { inner, .. } => ty = *inner,
                Ty::Origin { inner } => ty = *inner,
                // Whether the field is here at all, which is its own question
                // and not the one a switch asks: the flag decides that the row
                // exists, and a switch decides which of several shapes a row
                // that does exist has. See [`Role::Condition`].
                Ty::When { cond, inner } => {
                    self.from_expr(doc, path, &cond, Role::Condition, out)?;
                    ty = *inner;
                }
                Ty::Switch { on, .. } | Ty::Match { on, .. } => {
                    self.from_expr(doc, path, &on, Role::Type, out)?;
                    return Ok(());
                }
                // The fields the key was read from, which chose the type the
                // way a switch's field chooses its case.
                Ty::Schema { key, .. } => {
                    for part in key.iter() {
                        if let crate::template::KeyPart::Int(e) | crate::template::KeyPart::Text(e) = part {
                            self.from_expr(doc, path, e, Role::Type, out)?;
                        }
                    }
                    return Ok(());
                }
                _ => return Ok(()),
            }
        }
        Ok(())
    }

    /// The type the field is actually read as: how long it runs, or how many
    /// children it has.
    fn base_origins<S: Source>(&mut self, doc: &Document<S>, path: &[usize], ty: &Ty, out: &mut Sink) -> R<()> {
        match ty {
            Ty::Bytes(e) => self.from_expr(doc, path, &e.clone(), Role::Length, out),
            Ty::Str { len: StrLen::Fixed(e) | StrLen::Padded { size: e, .. }, .. } => {
                self.from_expr(doc, path, &e.clone(), Role::Length, out)
            }
            // Which field decided how many bits this number is.
            Ty::UIntExpr { bits, .. } => self.from_expr(doc, path, &(**bits).clone(), Role::Width, out),
            Ty::Array { count, .. } => self.from_expr(doc, path, &count.clone(), Role::Count, out),
            Ty::Computed(e) | Ty::ComputedText(e) | Ty::ComputedReal(e) => {
                self.from_expr(doc, path, &e.clone(), Role::Value, out)
            }
            _ => Ok(()),
        }
    }

    /// Every field an expression reads, in the order it reads them. An
    /// expression made only of numbers names no field and produces nothing.
    pub(super) fn from_expr<S: Source>(
        &mut self,
        doc: &Document<S>,
        at: &[usize],
        e: &Expr,
        role: Role,
        out: &mut Sink,
    ) -> R<()> {
        match e {
            Expr::Ref(name) => {
                if let Some(p) = self.find_field(at, name) {
                    let o = self.origin(doc, out.values, role, name.to_string(), p);
                    out.push(o);
                }
            }
            // A field of an earlier element of the enclosing list, which is
            // how one chunk reads what another declared: a WAV `data` chunk
            // asks the `fmt ` chunk before it how wide its samples are. The
            // number is somewhere a reader can go, so it is an answer like any
            // other, named by the path the template wrote.
            Expr::Sibling(field) => {
                let field = field.clone();
                if let Some(p) = self.sibling_field_path(doc, at, &field)? {
                    let o = self.origin_from(doc, out.values, role, field.join("."), p, at)?;
                    out.push(o);
                }
            }
            Expr::SizeOf(name) | Expr::BitsOf(name) => {
                if let Some(p) = self.find_field(at, name) {
                    let mut o = self.origin(doc, out.values, role, format!("size of {name}"), p);
                    // How long the field is, not what it says. The row names a
                    // size and used to answer with the value, which is a
                    // different number and reads as this one being wrong.
                    //
                    // Measuring the field is what answering costs, and a
                    // collector that shows no values is not going to spend it:
                    // sizing a run of a million elements to fill in a number
                    // nobody reads is exactly what `values` is here to stop.
                    if out.values {
                        o.value = self.eval_expr(doc, at, e)?.to_string();
                    }
                    out.push(o);
                }
            }
            Expr::ProductOf(name) | Expr::SumOf(name) | Expr::MaxOf(name) | Expr::PopCount(name) | Expr::LenOf(name) => {
                if let Some(p) = self.find_field(at, name) {
                    let mut o = self.origin(doc, out.values, role, name.to_string(), p);
                    // An aggregate reads every element of the list it names, so
                    // the same rule applies: the connection is the answer, and
                    // what it comes to is only worth the walk when it is shown.
                    if out.values {
                        o.value = self.eval_expr(doc, at, e)?.to_string();
                    }
                    out.push(o);
                }
            }
            // The element of a list inside an earlier field. The list is
            // reached by a path rather than by a name, so the label carries
            // the path: `header.record[2].format`.
            Expr::ElemWithin { path: into, index, field } => {
                let (into, index, field) = (into.clone(), index.clone(), field.clone());
                let i = self.eval_expr(doc, at, &index)?;
                if i < 0 {
                    return Ok(());
                }
                let Ok(mut p) = self.within_path(doc, at, &into) else { return Ok(()) };
                p.push(i as usize);
                let mut label = format!("{}[{i}]", into.join("."));
                for name in field.iter() {
                    match self.child_index(doc, &p, name)? {
                        Some(j) => p.push(j),
                        None => return Ok(()),
                    }
                    label = format!("{label}.{name}");
                }
                let o = self.origin_from(doc, out.values, role, label, p, at)?;
                out.push(o);
            }
            // A member of a JSON object found by its key, named by the key
            // the way the listing names it: `json.SectorKeys.3.KeyA`.
            Expr::JsonMember { path: into, key, field } => {
                let (into, key, field) = (into.clone(), key.clone(), field.clone());
                let p = match self.json_member_path(doc, at, &into, &key, &field, None) {
                    Ok(p) => p,
                    Err(e) if e.interrupted() => return Err(e),
                    Err(_) => return Ok(()),
                };
                let k = self.eval_expr(doc, at, &key)?;
                let mut label = format!("{}.{k}", into.join("."));
                for name in field.iter() {
                    label = format!("{label}.{name}");
                }
                let o = self.origin_from(doc, out.values, role, label, p, at)?;
                out.push(o);
            }
            // A field inside an earlier one, reached by a path:
            // `header.thread_id`, which a VDIF frame's table states as a fact.
            Expr::Within(field) => {
                let field = field.clone();
                let Ok(p) = self.within_path(doc, at, &field) else { return Ok(()) };
                let o = self.origin_from(doc, out.values, role, field.join("."), p, at)?;
                out.push(o);
            }
            Expr::Elem { array, index, field } | Expr::Product { array, index, field } => {
                // A shape is an array, and its own value is a count of numbers
                // rather than a number. What it decided is the numbers
                // multiplied together, so that is what this says it says.
                let product = matches!(e, Expr::Product { .. });
                let i = self.eval_expr(doc, at, index)?;
                if i < 0 {
                    return Ok(());
                }
                let Some(mut p) = self.find_field(at, array) else { return Ok(()) };
                p.push(i as usize);
                let mut label = format!("{array}[{i}]");
                for name in field.iter() {
                    match self.child_index(doc, &p, name)? {
                        Some(j) => p.push(j),
                        None => return Ok(()),
                    }
                    label = format!("{label}.{name}");
                }
                let mut o = self.origin_from(doc, out.values, role, label, p, at)?;
                if product && out.values {
                    o.value = self.eval_expr(doc, at, e)?.to_string();
                }
                out.push(o);
            }
            // The name that said which entry of an archive, and the records
            // the entry was looked for among. A torch tensor's numbers come
            // from a key the pickle holds and from the records that hold the
            // entry of that name, and a reader asking why the run is where it
            // is wants both rows.
            Expr::EntryOf { records, name } => {
                self.from_expr(doc, at, &name.clone(), role, out)?;
                if let Some(first) = records.first() {
                    if let Some(p) = self.find_field(at, first) {
                        let said = records.join(".");
                        let o = self.origin(doc, out.values, role, said, p);
                        out.push(o);
                    }
                }
            }
            // The element that says what it is, rather than one at a known
            // place: the answer came from wherever in the list the tag was,
            // and that is the element to point at.
            Expr::Tagged(t) => {
                // The label may be read from this record rather than fixed by
                // the format, and then the field holding it is half the
                // connection: a GWF structure's class byte is what sent the
                // lookup to the structure it found. Naming only the far end
                // would leave the reader at the answer with no way back to the
                // question.
                if let crate::template::Tag::Computed(e) | crate::template::Tag::ComputedText(e) = &t.tag {
                    self.from_expr(doc, at, &e.clone(), role, out)?;
                }
                let t = t.clone();
                let here = self.memo.get(at).map(|r| (r.offset, r.limit));
                if let Some((p, label)) = self.tagged_path(doc, at, &t, here)? {
                    let o = self.origin_from(doc, out.values, role, label, p, at)?;
                    out.push(o);
                }
            }
            Expr::Add(a, b)
            | Expr::Sub(a, b)
            | Expr::Mul(a, b)
            | Expr::Div(a, b)
            | Expr::Mod(a, b)
            | Expr::DivCeil(a, b)
            | Expr::Or(a, b)
            | Expr::Either(a, b)
            | Expr::Both(a, b)
            | Expr::Less(a, b)
            | Expr::Eq(a, b)
            | Expr::Ne(a, b)
            | Expr::Le(a, b)
            | Expr::Gt(a, b)
            | Expr::Ge(a, b)
            | Expr::Shl(a, b)
            | Expr::Shr(a, b)
            | Expr::And(a, b)
            | Expr::BitOr(a, b)
            | Expr::BitXor(a, b)
            | Expr::Min(a, b)
            | Expr::Max(a, b) => {
                self.from_expr(doc, at, a, role, out)?;
                self.from_expr(doc, at, b, role, out)?;
            }
            // The condition, and then only the branch this file took. A field
            // in the branch nobody took settled nothing here, and offering it
            // as a place the answer came from would send a reader to a number
            // that had no part in it.
            Expr::Cond { when, then, otherwise } => {
                self.from_expr(doc, at, when, role, out)?;
                let taken = match self.eval_expr(doc, at, when) {
                    Ok(0) => otherwise,
                    Ok(_) => then,
                    // Which branch is unknown, so neither is named: the
                    // condition alone is the honest answer.
                    Err(e) if e.interrupted() => return Err(e),
                    Err(_) => return Ok(()),
                };
                self.from_expr(doc, at, &taken.clone(), role, out)?;
            }
            Expr::Log2(a) | Expr::Not(a) | Expr::BitNot(a) => self.from_expr(doc, at, a, role, out)?,
            // The field whose start this is. It decided where something else
            // went, so the row a reader wants is the one naming it, not a
            // number with nowhere to go.
            Expr::StartOf(a) => self.from_expr(doc, at, a, role, out)?,
            // The field whose bytes were compared, which is the row to go and
            // look at to see why the answer came out as it did.
            Expr::BytesEq { field, .. } => self.from_expr(doc, at, field, role, out)?,
            // The fields of the record that placed this element, read from
            // where that record's offset was: a heap array's length is the
            // `count` of its own descriptor, which is a field a reader can go
            // to, and not a field anywhere near the array.
            Expr::Placer(inner) => {
                let (end, _) = self.placer_frame(doc, at)?;
                self.from_expr(doc, &end, &inner.clone(), role, out)?
            }
            // Padding is decided by whatever said how long the run before it
            // was, which is the field worth pointing at.
            Expr::PadTo { n, .. } => self.from_expr(doc, at, n, role, out)?,
            // One bit of a number is still that number's field. Left out
            // until now, which showed as a field guarded by a flag naming
            // nothing at all, and the flag word is exactly the field a reader
            // asking why the row is there wants to go to.
            Expr::Bit(a, _) => self.from_expr(doc, at, a, role, out)?,
            // The field a real is read from, the power a scale is raised to,
            // and the float whose whole part places bytes: each is the field
            // under it. A NIfTI's voxels start where `vox_offset` says, and
            // the row a reader wants is that one, not the truncation.
            Expr::RealText(a) | Expr::Pow2(a) | Expr::Pow10(a) | Expr::Trunc(a) => {
                self.from_expr(doc, at, a, role, out)?
            }
            // A number written into words comes from the fields its number does.
            Expr::Words { value, .. } => self.from_expr(doc, at, value, role, out)?,
            // A word in lower case comes from the field it was read from.
            Expr::Lower(a) => self.from_expr(doc, at, a, role, out)?,
            // A search for text the file holds was decided by the field that
            // holds it: a MIME part ends where its boundary is written, and the
            // row to go to is the parameter that says what the boundary is.
            Expr::FindText(f) => {
                let f = f.clone();
                self.from_expr(doc, at, &f.text, role, out)?
            }
            // Bytes looked at, or asked after, at an address a field gave: the
            // field is what decided which bytes.
            Expr::PeekAt { skip: a, .. } | Expr::PeekIn { at: a, .. } => self.from_expr(doc, at, a, role, out)?,
            Expr::Readable { at: a, len } => {
                self.from_expr(doc, at, a, role, out)?;
                self.from_expr(doc, at, len, role, out)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// One answer, with the named field's value if it can be read. A value that
    /// cannot be read yet is left out rather than waited for: where the number
    /// came from is worth saying without it.
    ///
    /// `values` is what the collector asked for. Reading the field means
    /// placing it, sizing it and fetching its bytes, so a collector that shows
    /// nothing says so here and the answer is the connection alone.
    fn origin<S: Source>(
        &mut self,
        doc: &Document<S>,
        values: bool,
        role: Role,
        label: String,
        path: Vec<usize>,
    ) -> Origin {
        let value = match values.then(|| self.node(doc, &path)) {
            Some(Ok(info)) => brief(&info.value),
            _ => String::new(),
        };
        Origin { role, label, stored: None, path, value, target_bits: None, copy: None, in_file: None }
    }

    /// The same answer, for a label written as a path from `at`: named the
    /// way the format names it where the path goes through an encoding's own
    /// steps, with the label as stored kept beside it. See `shortpath.rs`.
    ///
    /// Only for a collector that shows what it collects. The names are read
    /// from the file, a member's tag at a time, and a graph asking the same of
    /// every field in a subtree draws no labels.
    fn origin_from<S: Source>(
        &mut self,
        doc: &Document<S>,
        values: bool,
        role: Role,
        label: String,
        path: Vec<usize>,
        at: &[usize],
    ) -> R<Origin> {
        let mut o = self.origin(doc, values, role, label, path);
        if values {
            match self.short_label(doc, at, &o.path) {
                Ok(Some(short)) if short != o.label => o.stored = Some(std::mem::replace(&mut o.label, short)),
                Err(e) if e.interrupted() => return Err(e),
                _ => {}
            }
        }
        Ok(o)
    }
}

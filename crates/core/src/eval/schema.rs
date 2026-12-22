//! The reading behind a [`Ty::Schema`]: working out its key, handing the
//! format's builder the descriptions it asks for, and keeping what it built.
//!
//! The evaluator does not know what a description means. It knows how to walk
//! to one, the way a gather walks to its records (see `gather.rs`), and how to
//! read a node. So the builder is handed a [`Descriptions`], which is those two
//! things and nothing else, and says what the node is.
//!
//! The walk is lazy, and that is not an economy but the thing that makes a
//! self-describing format readable at all. ROOT's descriptions are streamed
//! objects themselves, typed by schema nodes of the same kind. If every build
//! walked the table first, reading the first description would walk to the
//! descriptions, which is where it already is. A builder that knows the classes
//! descriptions are written in answers those keys without asking for a record,
//! and nothing is walked.
//!
//! What was built is kept per kind, key and the field the walk to the
//! descriptions starts from: a thousand branches of one class are one build,
//! and two documents read in one evaluator are two, even where they write the
//! same key. A key that is being built is refused when something reads it
//! again before the build is done, wherever its walk starts, since that is a
//! description being read with itself, and following it is not slow but
//! endless.
//!
//! Only builds that come out are kept. A build that failed is asked again the
//! next time a node of its key is read: the same key read from inside the
//! descriptions and from outside them can see different tables, and a failure
//! where the table cannot be seen says nothing about a node that can see it.

use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::Arc;

use super::expr::is_list;
use super::gather::Landing;
use super::origin::{Origin, Role};
use super::*;
use crate::template::{Built, KeyPart, KeyValue, Step};

/// What a builder reads the file's descriptions through.
///
/// Paths are the evaluator's own, so anything a builder finds it can name in
/// what it builds: a member's description is where [`Built::members_from`]
/// points, and a reader asking why a row is typed the way it is is sent there.
pub trait Descriptions {
    /// Every record the table walks to, in the order the walk found them. The
    /// walk is taken the first time this is asked, and not before.
    fn records(&mut self) -> R<Vec<Vec<usize>>>;
    /// The node at `path`, read the way any view reads it.
    fn node(&mut self, path: &[usize]) -> R<NodeInfo>;
    /// Down from `from` a name at a time: a field of a structure, or an
    /// element of a list written as its index. Through a field that points
    /// elsewhere and into what a stream holds, the way every path goes.
    /// Nothing when a name is not there.
    fn find(&mut self, from: &[usize], names: &[&str]) -> R<Option<Vec<usize>>>;
    /// How many children the node at `path` has.
    fn count(&mut self, path: &[usize]) -> R<u64>;
    /// The whole text of the field at `path`.
    fn text(&mut self, path: &[usize]) -> R<String>;
    /// The first element of the list at `list` whose field at `names` is the
    /// text `text`. An index of the list's texts is kept from one build to the
    /// next, so that a build for each of many nodes does not read the whole
    /// list each time.
    fn labelled(&mut self, list: &[usize], names: &[&str], text: &str) -> R<Option<Vec<usize>>>;
    /// The number the field at `path` holds, if it holds one.
    fn int(&mut self, path: &[usize]) -> R<Option<i128>> {
        Ok(self.node(path)?.value.as_int())
    }
    /// `len` bytes of the file from `at`, for a build whose descriptions are
    /// not fields of the template.
    ///
    /// A ZIP says where its entries are in records the template already
    /// places, so a builder over one asks for those fields by name. A format
    /// that says where its parts are in a language of its own does not: the
    /// five pickles of a legacy torch checkpoint are found by walking their
    /// opcodes, and there is nothing to walk until the bytes are in hand.
    /// What is read counts towards how far the build reaches, so an edit
    /// inside it builds the node again.
    ///
    /// Always the file's own bytes, whatever space the node being built is
    /// in. For the bytes of a description the walk found, use `bytes_of`.
    fn bytes(&mut self, at: u64, len: u64) -> R<Vec<u8>>;
    /// The bytes of the field at `path`, whole, from the space it is in: a
    /// description inside a stream is read from the stream. For a description
    /// written in a language of its own, such as the JSON of an Avro schema,
    /// whose text would be cut short.
    fn bytes_of(&mut self, path: &[usize]) -> R<Vec<u8>>;
    /// How long the whole file is, for a build that has to hold what it
    /// places to the end of it.
    fn file_len(&self) -> u64;
}

/// What the builds have come to, and which are under way.
#[derive(Default)]
pub(super) struct Schemas {
    built: FxHashMap<Arc<Slot>, Kept>,
    /// By kind and key alone. A description read with itself is the same key
    /// asked again before its build is done, and the second asking may come
    /// from inside the descriptions, where the walk does not start where it
    /// did outside them: a ROOT class's members are read with the class's own
    /// streamer.
    building: FxHashSet<(Arc<str>, Vec<KeyValue>)>,
}

/// Which build a schema node's type is: its kind, the field the walk to its
/// descriptions starts from, and its key.
///
/// The key says which description, and the field says whose. Two FITS files
/// inside one container write the same key for their masks and have
/// different cards, and an Avro file's thousand records in a hundred blocks
/// all find the same header. A key could say where its node is, but not in a
/// way that tells streams apart: every stream starts at nought.
#[derive(Debug, PartialEq, Eq, Hash)]
pub(super) struct Slot {
    kind: Arc<str>,
    /// See [`Evaluator::table_start`].
    start: Option<Vec<usize>>,
    key: Vec<KeyValue>,
}

/// What a schema node was read as, kept by the memo with the node: the
/// declaration, and the build it came to.
///
/// Asked for after the node is read, by whoever wants to know where its type
/// was described. The declaration cannot say by then when a switch is round
/// the schema, since which case the file took is not in it: a FITS mask's
/// pixels are a schema behind a choice on `EXTTYPE`, then on `BITPIX`.
#[derive(Debug, Clone)]
pub(super) struct Declared {
    table: Arc<[Step]>,
    key: Arc<[KeyPart]>,
    slot: Arc<Slot>,
}

impl Declared {
    pub(super) fn new(table: Arc<[Step]>, key: Arc<[KeyPart]>, slot: Arc<Slot>) -> Declared {
        Declared { table, key, slot }
    }
}

/// One build, and how far into the file what it read reaches.
struct Kept {
    built: Arc<Built>,
    /// The end of the furthest description the build read, in bits of the
    /// file. An edit before this may have changed what the type is. Nought for
    /// a type built by heart, and the largest bit there is for one whose
    /// descriptions were read inside a stream, since where an edit to the
    /// stream's bytes lands in the file is not something the stream can say.
    reach: u64,
}

impl Schemas {
    /// Forget every build. For a change of document or of template.
    pub(super) fn forget(&mut self) {
        self.built.clear();
        self.building.clear();
    }

    /// Whether an overwrite at `bit` may have changed a description some type
    /// was built from.
    pub(super) fn reaches_past(&self, bit: u64) -> bool {
        self.built.values().any(|k| k.reach > bit)
    }
}

/// The reading a builder is handed: the evaluator and the document, the node
/// being built and the walk to its descriptions, and how far what has been
/// read reaches.
struct Reader<'a, S: Source> {
    ev: &'a mut Evaluator,
    doc: &'a Document<S>,
    at: &'a [usize],
    table: &'a [Step],
    reach: u64,
}

impl<S: Source> Reader<'_, S> {
    /// Note that the node at `path` has been read, so the build reaches at
    /// least to its end.
    ///
    /// `path` may not be placed yet: `count` and `text` note before they
    /// read, and `find` ends on what a pointer points at without placing it.
    /// So the space comes from [`space_at`](Evaluator::space_at), and a node
    /// inside a stream is never measured as if its offset were in the file.
    fn note(&mut self, path: &[usize]) -> R<()> {
        let space = self.ev.space_at(path);
        if space != 0 {
            self.reach = u64::MAX;
            return Ok(());
        }
        let size = self.ev.size_of(self.doc, path)?;
        let end = self.ev.memo[path].offset + size;
        self.reach = self.reach.max(end);
        Ok(())
    }
}

impl<S: Source> Descriptions for Reader<'_, S> {
    fn records(&mut self) -> R<Vec<Vec<usize>>> {
        let (ev, doc, at) = (&mut *self.ev, self.doc, self.at);
        loop {
            if ev.list(at).gather.as_deref().is_some_and(|g| g.done) {
                break;
            }
            let Some(record) = ev.walk_next(doc, at, self.table, Landing::Records)? else {
                ev.list_mut(at).gather.get_or_insert_with(Default::default).done = true;
                break;
            };
            // Charged once per record reached, before anything is read from
            // it, as a gather's walk is: a go that runs out here stands on
            // this record when it is asked again.
            let reached = ev.memo.get(&record).map_or(0, |r| r.offset);
            ev.spend(reached)?;
            ev.list_mut(at).gather.get_or_insert_with(Default::default).records.push(record);
            ev.walk_past(at, Landing::Records);
        }
        let records = ev.list(at).gather.as_deref().map(|g| g.records.clone()).unwrap_or_default();
        for r in &records {
            self.note(r)?;
        }
        Ok(records)
    }

    fn node(&mut self, path: &[usize]) -> R<NodeInfo> {
        let info = self.ev.node(self.doc, path)?;
        self.note(path)?;
        Ok(info)
    }

    /// The number alone, without the rest of what `node` works out: a build
    /// reads a count or a version out of every description it walks.
    fn int(&mut self, path: &[usize]) -> R<Option<i128>> {
        let value = self.ev.value_of(self.doc, path)?.value;
        self.note(path)?;
        Ok(value.as_int())
    }

    fn find(&mut self, from: &[usize], names: &[&str]) -> R<Option<Vec<usize>>> {
        let mut p = from.to_vec();
        for name in names {
            self.ev.into_contents(self.doc, &mut p)?;
            match self.ev.child_index(self.doc, &p, name)? {
                Some(j) => p.push(j),
                None => return Ok(None),
            }
            self.ev.through_at(self.doc, &mut p)?;
        }
        Ok(Some(p))
    }

    fn count(&mut self, path: &[usize]) -> R<u64> {
        self.note(path)?;
        self.ev.child_count(self.doc, path)
    }

    fn text(&mut self, path: &[usize]) -> R<String> {
        self.note(path)?;
        self.ev.text_of(self.doc, path)
    }

    fn labelled(&mut self, list: &[usize], names: &[&str], text: &str) -> R<Option<Vec<usize>>> {
        let key: Arc<[String]> = names.iter().map(|s| s.to_string()).collect();
        let found = self.ev.tag_search(self.doc, list, &key, &Tag::Text(text.into()))?.map(|(mut p, i)| {
            p.push(i);
            p
        });
        // Not finding it takes every element.
        self.note(found.as_deref().unwrap_or(list))?;
        Ok(found)
    }

    /// Through the evaluator's own read, the way a deduced run is read, so
    /// that a chunk the file has not handed over yet says `Pending` rather
    /// than reading as a run of noughts.
    fn bytes(&mut self, at: u64, len: u64) -> R<Vec<u8>> {
        let end = at.saturating_add(len).min(self.doc.len_bits() / 8);
        let want = end.saturating_sub(at);
        let out = self.ev.read_in(self.doc, 0, at * 8, want * 8)?;
        self.reach = self.reach.max(end * 8);
        Ok(out)
    }

    /// The same read, at the node's own offset in the node's own space.
    fn bytes_of(&mut self, path: &[usize]) -> R<Vec<u8>> {
        let size = self.ev.size_of(self.doc, path)?;
        let (space, at) = {
            let r = &self.ev.memo[path];
            (r.space, r.offset)
        };
        let out = self.ev.read_in(self.doc, space, at, size)?;
        self.note(path)?;
        Ok(out)
    }

    fn file_len(&self) -> u64 {
        self.doc.len_bits() / 8
    }
}

impl Evaluator {
    /// Forget what every build came to, for a change after which no
    /// description can be trusted to say what it said.
    pub(super) fn forget_schemas(&mut self) {
        self.schemas.forget();
    }

    /// What the builder of `kind` makes of the node at `path`, which starts at
    /// `offset` and may read to `limit`: kept from before where it was built
    /// before, and built now where it was not. `windowed` says a `Sized` round
    /// the node has settled how long it is, which is what lets a build that
    /// fails read as bytes rather than fail the node.
    ///
    /// With the build, which one it is, for the memo to keep with the node.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn schema_type<S: Source>(
        &mut self,
        doc: &Document<S>,
        path: &[usize],
        kind: &Arc<str>,
        table: &Arc<[Step]>,
        key: &[KeyPart],
        here: (u64, u64),
        windowed: bool,
    ) -> R<(Arc<Built>, Arc<Slot>)> {
        let Some(builder) = self.template.schemas.get(&**kind).cloned() else {
            return fail(format!("this template does not build a {kind} schema"));
        };
        let key = self.key_values(doc, path, key, Some(here))?;
        let slot = Slot { kind: kind.clone(), start: self.table_start(path, table), key };
        if let Some((slot, kept)) = self.schemas.built.get_key_value(&slot) {
            return Ok((kept.built.clone(), slot.clone()));
        }
        let slot = Arc::new(slot);
        let asked = (kind.clone(), slot.key.clone());
        if self.schemas.building.contains(&asked) {
            let named = builder.key_text(&slot.key);
            return fail(format!("{named}'s description depends on itself"));
        }
        self.schemas.building.insert(asked.clone());
        let key = &slot.key;
        // The walk the builder may ask for is kept on the node's own list
        // state, the way a gather's is, so a go that runs out part way through
        // carries on from the record it stood on. It is dropped once the build
        // is over: the node is about to be something else.
        let (out, reach) = {
            let mut reader = Reader { ev: self, doc, at: path, table, reach: 0 };
            let out = builder.build(key, &mut reader);
            (out, reader.reach)
        };
        self.schemas.building.remove(&asked);
        let built = match out {
            Ok(built) => Arc::new(built),
            // Waiting for bytes, or out of go: the walk is kept and the build
            // is asked again.
            Err(e) if e.interrupted() => return Err(e),
            // A node whose room is already settled reads as that room's bytes,
            // with the reason on it, rather than failing: the window was
            // measured by something outside the description, and what is
            // after it is still where it was. A ROOT object's members are
            // this, inside the byte count that says how long the object is,
            // and a class the file does not describe is one object's worth of
            // bytes and not a broken record. Not kept, since a build asked
            // from somewhere that can see more of the file may come out.
            Err(EvalError::Failed(why)) if windowed => {
                self.list_mut(path).gather = None;
                let unbuilt = Ty::structure(&builder.key_text(key), vec![("bytes", Ty::bytes(Expr::Remaining))]).doc(&why);
                return Ok((Arc::new(Built::by_heart(unbuilt)), slot));
            }
            Err(e) => {
                self.list_mut(path).gather = None;
                return Err(e);
            }
        };
        self.list_mut(path).gather = None;
        self.schemas.built.insert(slot.clone(), Kept { built: built.clone(), reach });
        Ok((built, slot))
    }

    /// The field the walk to a schema node's descriptions starts from, as the
    /// node at `at` finds it: the first step's name, looked up the way
    /// [`find_field`](Self::find_field) looks up any name, which is where the
    /// walk itself starts (see `walk_step` in `gather.rs`). Nothing for a
    /// table that is empty, or that starts at the record which placed the
    /// node.
    ///
    /// Read from the memo alone and from nothing in the file, so working it
    /// out for every schema node read costs no bytes and no walk.
    fn table_start(&self, at: &[usize], table: &[Step]) -> Option<Vec<usize>> {
        let Some(Step::Field(first)) = table.first() else { return None };
        self.find_field(at, first)
    }

    /// The key a schema node is looked up by, each part worked out in the
    /// node's own frame.
    pub(super) fn key_values<S: Source>(
        &mut self,
        doc: &Document<S>,
        path: &[usize],
        key: &[KeyPart],
        here: Option<(u64, u64)>,
    ) -> R<Vec<KeyValue>> {
        let mut out = Vec::with_capacity(key.len());
        for part in key {
            out.push(match part {
                KeyPart::Int(e) => KeyValue::Int(self.eval_expr_at(doc, path, e, here)?),
                KeyPart::Text(e) => KeyValue::Text(self.text_at(doc, path, e, here)?.into()),
                KeyPart::TextLit(s) => KeyValue::Text(s.clone()),
            });
        }
        Ok(out)
    }

    /// Step `path` from a stream to what the stream holds, where it is one. A
    /// name taken from a compressed run or a joined stream means a field of
    /// its contents, the way a name taken from a field that points elsewhere
    /// means a field of what it points at.
    pub(super) fn into_contents<S: Source>(&mut self, doc: &Document<S>, path: &mut Vec<usize>) -> R<()> {
        self.resolve(doc, path)?;
        if matches!(self.memo[path.as_slice()].ty, Ty::Decoded { .. } | Ty::Stitched { .. }) {
            path.push(0);
            self.resolve(doc, path)?;
        }
        Ok(())
    }

    /// The first compressed run or joined stream under `node`, going down
    /// through structures and the fields that point elsewhere and never into
    /// a list. See [`Step::Stream`].
    ///
    /// A field on the way that will not read is passed over rather than
    /// ending the search: the stream is further on, and a broken checksum in
    /// front of it is not the stream.
    pub(super) fn stream_under<S: Source>(&mut self, doc: &Document<S>, node: &[usize]) -> R<Option<Vec<usize>>> {
        /// How many nodes the search opens before it gives up. The wrappers a
        /// container borrows put their run a handful of fields in; a search
        /// that has opened this many is in something that is not a wrapper.
        const LOOKED_AT: usize = 256;
        let mut stack = vec![node.to_vec()];
        let mut looked = 0;
        while let Some(p) = stack.pop() {
            looked += 1;
            if looked > LOOKED_AT {
                break;
            }
            match self.resolve(doc, &p) {
                Ok(()) => {}
                Err(e) if e.interrupted() => return Err(e),
                Err(_) => continue,
            }
            match &self.memo[&p].ty {
                Ty::Decoded { .. } | Ty::Stitched { .. } => return Ok(Some(p)),
                Ty::Struct(s) => {
                    for j in (0..s.fields.len()).rev() {
                        let mut child = p.clone();
                        child.push(j);
                        stack.push(child);
                    }
                }
                Ty::At { .. } => {
                    let mut child = p;
                    child.push(0);
                    stack.push(child);
                }
                // A JSON string the template reads as something holds its
                // reading as its one child, which for a hex block of a dump is
                // the decoded run.
                Ty::Json(shape, schema) if JsonSchema::reading_of(*shape, schema).is_some() => {
                    let mut child = p;
                    child.push(0);
                    stack.push(child);
                }
                _ => {}
            }
        }
        Ok(None)
    }

    /// The schema the node at `path` was read as, if it was read as one: the
    /// walk and the key it was declared with, and the build they came to.
    /// The outermost, where a build was itself a schema.
    fn declared_schema(&self, path: &[usize]) -> Option<Declared> {
        self.memo.schema(path).cloned()
    }

    /// Where the type of the node at `path` was looked up, for a node read as
    /// a schema, and where it was described, for a node inside one: a member
    /// of a structure built that way, or an element of a list.
    ///
    /// The key first, since it is what the file said this node is, and then
    /// the record the builder found for it. A member's own description last,
    /// as a type: `fBasketSeek` is a pointer because the element in
    /// `TBranch`'s description says so.
    pub(super) fn schema_origins<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Vec<Origin>> {
        let mut out = Vec::new();
        let own = self.declared_schema(path);
        if let Some(d) = &own {
            if let Some(from) = self.built_at(d).and_then(|b| b.from.clone()) {
                let label = self.description_label(doc, d, &from)?;
                out.push(schema_origin(label, from));
            }
        }
        let Some((&idx, parent)) = path.split_last() else { return Ok(out) };
        let Some(d) = self.declared_schema(parent) else { return Ok(out) };
        let Some(built) = self.built_at(&d) else { return Ok(out) };
        let from = match built.members_from.get(idx) {
            // A field of a structure a builder made, and the description the
            // builder laid that field out from.
            Some(Some(from)) => Some(from.clone()),
            // An element of a list a builder made is the type the description
            // said, as every element is: a FITS mask's pixels are named by
            // the header's cards. One that is a schema node itself was looked
            // up again, and has its own answer above: an Avro block's records
            // are a list the codec entry shaped, and each record is the type
            // the schema entry names.
            _ if own.is_none() && self.memo.get(parent).is_some_and(|r| is_list(&r.ty)) => built.from.clone(),
            _ => None,
        };
        if let Some(from) = from {
            let label = self.description_label(doc, &d, &from)?;
            out.push(schema_origin(label, from));
        }
        Ok(out)
    }

    /// What was built for a schema node, from what is kept. The node has been
    /// read, so its build is kept unless it failed.
    fn built_at(&self, d: &Declared) -> Option<Arc<Built>> {
        self.schemas.built.get(&*d.slot).map(|k| k.built.clone())
    }

    /// A description as a reader would name it: the field the table starts
    /// from, and every name down from there to the part meant, with the index
    /// each list took. `streamer_info.object.members.elements[7].ref.object`.
    ///
    /// Named from the path rather than from the walk's steps, because what is
    /// named is often further down than a record: a member's description is
    /// an element inside a class's record, and the walk says nothing past the
    /// record. A step through a field that points elsewhere, or into what a
    /// stream holds, adds no name, since the name before it already says it.
    fn description_label<S: Source>(&mut self, doc: &Document<S>, d: &Declared, to: &[usize]) -> R<String> {
        let (Some(Step::Field(first)), Some(start)) = (d.table.first(), &d.slot.start) else { return Ok(String::new()) };
        if !to.starts_with(start) {
            return Ok(String::new());
        }
        for k in 0..=to.len() {
            self.resolve(doc, &to[..k])?;
        }
        let mut label = first.to_string();
        for k in start.len()..to.len() {
            match self.memo.get(&to[..k]).map(|r| r.ty.base().clone()) {
                Some(Ty::Struct(s)) => {
                    if let Some(f) = s.fields.get(to[k]) {
                        label.push('.');
                        label.push_str(&f.name);
                    }
                }
                Some(Ty::Array { .. } | Ty::Repeat { .. } | Ty::PointerList { .. } | Ty::Chain { .. } | Ty::Gather { .. }) => {
                    label.push_str(&format!("[{}]", to[k]));
                }
                _ => {}
            }
        }
        Ok(label)
    }

    /// The relation a schema node's key makes: the key as the template writes
    /// it, and as this file filled it in. `fClassName.text, version` and
    /// `"TTree", 19`, coming to `TTree v19`.
    pub(super) fn schema_relation(&self, path: &[usize]) -> Option<Relation> {
        let Declared { key, slot, .. } = self.declared_schema(path)?;
        let builder = self.template.schemas.get(&*slot.kind)?.clone();
        let values = &slot.key;
        // Nothing to say about a key the template fixed outright: that is the
        // type the declaration names, and the type column says it already.
        if key.iter().all(|k| matches!(k, KeyPart::TextLit(_))) {
            return None;
        }
        let written = key
            .iter()
            .map(|k| match k {
                KeyPart::Int(e) | KeyPart::Text(e) => write_expr(e),
                KeyPart::TextLit(s) => Some(format!("{s:?}")),
            })
            .collect::<Option<Vec<_>>>()?
            .join(", ");
        let substituted = values
            .iter()
            .map(|v| match v {
                KeyValue::Int(n) => n.to_string(),
                KeyValue::Text(s) => format!("{s:?}"),
            })
            .collect::<Vec<_>>()
            .join(", ");
        Some(Relation { role: Role::Type, written, template: None, substituted, result: builder.key_text(values) })
    }
}

/// One answer naming a description. Its value is left empty: what a
/// description reads as is a count of its fields, which says nothing about why
/// this is the type it is, and the label already names it.
fn schema_origin(label: String, path: Vec<usize>) -> Origin {
    Origin { role: Role::Type, label, stored: None, path, value: String::new(), target_bits: None }
}

/// A made-up format whose records say which description lays them out, so
/// the evaluator's half of [`Ty::Schema`] is tested apart from any real one.
///
/// A description is an id and a list of named fields, each a name and a
/// width in bytes. A record is an id and then its fields, laid out as the
/// description with that id says.
#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::source::MemSource;
    use crate::template::{Endian::Big, Expr as E, Ty as T, Until};

    /// Builds a record's fields from the description with the record's id,
    /// and counts how many times it was asked.
    #[derive(Debug, Default)]
    struct Fields {
        builds: Arc<AtomicUsize>,
        /// Read what the description's own `layout` field is before building,
        /// for the description that is typed by itself.
        read_layout: bool,
    }

    impl crate::template::SchemaBuilder for Fields {
        fn build(&self, key: &[KeyValue], table: &mut dyn Descriptions) -> R<Built> {
            self.builds.fetch_add(1, Ordering::SeqCst);
            let Some(want) = key.first().and_then(KeyValue::as_int) else { return fail("no id") };
            for record in table.records()? {
                let Some(id) = table.find(&record, &["id"])? else { continue };
                if table.int(&id)? != Some(want) {
                    continue;
                }
                if self.read_layout {
                    let layout = table.find(&record, &["layout"])?.expect("a layout");
                    table.node(&layout)?;
                }
                let list = table.find(&record, &["fields"])?.expect("fields");
                let mut fields = Vec::new();
                let mut from = Vec::new();
                for i in 0..table.count(&list)? {
                    let i = i.to_string();
                    let name = table.find(&list, &[&i, "name"])?.expect("name");
                    let width = table.find(&list, &[&i, "width"])?.expect("width");
                    let name = table.text(&name)?;
                    let bits = table.int(&width)?.unwrap_or(0) as u32 * 8;
                    fields.push((name, T::UInt { bits, endian: Big }));
                    from.push(Some(table.find(&list, &[&i])?.expect("a field description")));
                }
                let fields: Vec<(&str, T)> = fields.iter().map(|(n, t)| (n.as_str(), t.clone())).collect();
                return Ok(Built { ty: T::structure(&format!("Laid{want}"), fields), from: Some(record), members_from: from });
            }
            fail(format!("no description {want}"))
        }

        fn key_text(&self, key: &[KeyValue]) -> String {
            format!("layout {}", key.first().and_then(KeyValue::as_int).unwrap_or(0))
        }
    }

    fn field_desc() -> T {
        T::structure("FieldDesc", vec![("len", T::u8()), ("name", T::utf8(E::field("len"))), ("width", T::u8())])
    }

    fn desc() -> T {
        T::structure("Desc", vec![("id", T::u8()), ("n", T::u8()), ("fields", T::array(field_desc(), E::field("n")))])
    }

    fn laid(table: Vec<Step>) -> T {
        T::structure("Record", vec![("id", T::u8()), ("body", T::schema("fields", table, vec![KeyPart::Int(E::field("id"))]))])
    }

    fn template(builder: Fields) -> Template {
        let root = T::structure(
            "Root",
            vec![
                ("count", T::u8()),
                ("descs", T::array(desc(), E::field("count"))),
                ("records", T::repeat(laid(vec![Step::field("descs"), Step::each()]), Until::End)),
            ],
        );
        Template::new("t", root).with_schema("fields", Arc::new(builder))
    }

    /// Two descriptions and three records. Description 1 is a byte called `a`
    /// and two bytes called `cd`; description 2 is four bytes called `x`.
    fn bytes() -> Vec<u8> {
        let mut b = vec![2];
        b.extend([1, 2, 1, b'a', 1, 2, b'c', b'd', 2]);
        b.extend([2, 1, 1, b'x', 4]);
        b.extend([1, 0x11, 0x22, 0x33]);
        b.extend([2, 0, 0, 1, 0]);
        b.extend([1, 0x44, 0x55, 0x66]);
        b
    }

    fn doc(bytes: Vec<u8>) -> Document<MemSource> {
        Document::new(MemSource(bytes))
    }

    #[test]
    fn a_type_is_built_from_the_records_the_file_describes_it_with() {
        let d = doc(bytes());
        let mut ev = Evaluator::new(template(Fields::default()));
        let body = [2, 0, 1];
        let node = ev.node(&d, &body).unwrap();
        assert_eq!(node.type_name, "Laid1");
        assert_eq!(node.child_count, 2);
        assert_eq!(node.size_bits, 3 * 8);
        assert_eq!(ev.node(&d, &[2, 0, 1, 1]).unwrap().name, "cd");
        assert_eq!(ev.node(&d, &[2, 0, 1, 1]).unwrap().value, Value::UInt(0x2233));
        // The second record is laid out by the other description.
        assert_eq!(ev.node(&d, &[2, 1, 1, 0]).unwrap().value, Value::UInt(256));

        // The key is a relation like a switch's: as written, as read, and the
        // description that names.
        let relations = ev.relations(&d, &body).unwrap();
        let typed = relations.iter().find(|r| r.role == Role::Type).expect("a type relation");
        assert_eq!((typed.written.as_str(), typed.substituted.as_str(), typed.result.as_str()), ("id", "1", "layout 1"));
        // And a member says which description of a field it was laid out from.
        let origins = ev.origins(&d, &[2, 0, 1, 1]).unwrap();
        let from = origins.iter().find(|o| o.role == Role::Type).expect("a description");
        assert_eq!((from.label.as_str(), from.path.as_slice()), ("descs[0].fields[1]", &[1, 0, 2, 1][..]));
        let whole = ev.origins(&d, &body).unwrap();
        assert!(whole.iter().any(|o| o.role == Role::Type && o.label == "descs[0]" && o.path == vec![1, 0]), "{whole:?}");
    }

    #[test]
    fn two_nodes_of_one_key_share_one_built_type() {
        let d = doc(bytes());
        let builds = Arc::new(AtomicUsize::new(0));
        let mut ev = Evaluator::new(template(Fields { builds: builds.clone(), read_layout: false }));
        assert_eq!(ev.node(&d, &[2, 0, 1, 0]).unwrap().value, Value::UInt(0x11));
        assert_eq!(builds.load(Ordering::SeqCst), 1);
        assert_eq!(ev.node(&d, &[2, 1, 1, 0]).unwrap().size_bits, 4 * 8);
        assert_eq!(builds.load(Ordering::SeqCst), 2);
        // The third record is laid out like the first, and nothing is built.
        assert_eq!(ev.node(&d, &[2, 2, 1, 1]).unwrap().value, Value::UInt(0x5566));
        assert_eq!(ev.node(&d, &[2, 2, 1]).unwrap().type_name, "Laid1");
        assert_eq!(builds.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_schema_that_describes_itself_is_refused_with_its_name() {
        // A description whose own layout is typed by the description with its
        // id: building layout 1 reads description 1's layout, which is layout 1.
        let desc = T::structure(
            "Desc",
            vec![
                ("id", T::u8()),
                ("n", T::u8()),
                ("fields", T::array(field_desc(), E::field("n"))),
                ("layout", T::schema("fields", vec![Step::field("descs"), Step::each()], vec![KeyPart::Int(E::field("id"))])),
            ],
        );
        // The descriptions are pointed at rather than laid out in front, so
        // that placing `data` does not measure them first: measured from the
        // front, a description's layout is asked before `data` is, and from
        // there the table is not in sight at all.
        let root = T::structure(
            "Root",
            vec![
                ("count", T::u8()),
                ("descs", T::at(E::lit(1), T::array(desc, E::field("count")))),
                ("data", T::schema("fields", vec![Step::field("descs"), Step::each()], vec![KeyPart::Int(E::lit(1))])),
            ],
        );
        let t = Template::new("t", root).with_schema("fields", Arc::new(Fields { read_layout: true, ..Default::default() }));
        let d = doc(vec![1, 1, 1, 1, b'a', 1, 0x7f]);
        let mut ev = Evaluator::new(t);
        match ev.node(&d, &[2]) {
            Err(EvalError::Failed(why)) => assert!(why.contains("layout 1"), "{why}"),
            other => panic!("a description read with itself should be refused, not {other:?}"),
        }
    }

    #[test]
    fn an_edit_to_a_description_rebuilds_what_it_typed() {
        let mut d = doc(bytes());
        let mut ev = Evaluator::new(template(Fields::default()));
        assert_eq!(ev.node(&d, &[2, 0, 1]).unwrap().size_bits, 3 * 8);
        // `cd` is two bytes wide; the description now says one. The width is
        // the ninth byte of the file.
        d.overwrite_bits(9 * 8, &[1], 8);
        ev.invalidate_from(9 * 8);
        let body = ev.node(&d, &[2, 0, 1]).unwrap();
        assert_eq!(body.size_bits, 2 * 8);
        assert_eq!(ev.node(&d, &[2, 0, 1, 1]).unwrap().value, Value::UInt(0x22));
        // An edit after every description leaves what was built standing: a
        // record's own byte is not what typed it.
        let builds = Arc::new(AtomicUsize::new(0));
        let mut ev = Evaluator::new(template(Fields { builds: builds.clone(), read_layout: false }));
        ev.node(&d, &[2, 0, 1, 1]).unwrap();
        d.overwrite_bits(17 * 8, &[0x99], 8);
        ev.invalidate_from(17 * 8);
        assert_eq!(ev.node(&d, &[2, 0, 1, 1]).unwrap().value, Value::UInt(0x99));
        assert_eq!(builds.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_walk_steps_into_the_stream_under_a_field() {
        // The descriptions are inside a stream, under a wrapper that puts a
        // byte in front of it. The walk says "the stream in here" rather than
        // naming the run, and a name taken from the run means its contents.
        let descs = T::structure("Descs", vec![("count", T::u8()), ("descs", T::array(desc(), E::field("count")))]);
        let packed = T::structure(
            "Packed",
            vec![("tag", T::u8()), ("run", T::decoded(E::Remaining, crate::codec::Codec::Stored, descs))],
        );
        let table = vec![Step::field("packed"), Step::stream(), Step::field("descs"), Step::each()];
        let root = T::structure(
            "Root",
            vec![("packed_len", T::u8()), ("packed", T::sized(E::field("packed_len"), packed)), ("records", T::repeat(laid(table), Until::End))],
        );
        let t = Template::new("t", root).with_schema("fields", Arc::new(Fields::default()));
        let mut b = vec![16, 0xee];
        b.extend(bytes().iter().take(15));
        b.extend([1, 0x11, 0x22, 0x33]);
        let d = doc(b);
        let mut ev = Evaluator::new(t);
        assert_eq!(ev.node(&d, &[2, 0, 1]).unwrap().type_name, "Laid1");
        assert_eq!(ev.node(&d, &[2, 0, 1, 1]).unwrap().value, Value::UInt(0x2233));
        let origins = ev.origins(&d, &[2, 0, 1, 1]).unwrap();
        let from = origins.iter().find(|o| o.role == Role::Type && !o.path.is_empty()).expect("a description");
        assert_eq!(from.label, "packed.run.descs[0].fields[1]");
        // A description in a stream is a claim about bytes the stream cannot
        // place in the file, so any edit rebuilds.
        assert!(ev.schemas.reaches_past(0));
    }

    /// Names its type after the text of `run.name`, found from the top of the
    /// file without walking any records.
    #[derive(Debug)]
    struct NamedAfter;

    impl crate::template::SchemaBuilder for NamedAfter {
        fn build(&self, _key: &[KeyValue], table: &mut dyn Descriptions) -> R<Built> {
            let name = table.find(&[], &["run", "name"])?.expect("a name");
            let name = table.text(&name)?;
            Ok(Built::by_heart(T::structure(&format!("Named_{name}"), vec![])))
        }

        fn key_text(&self, _key: &[KeyValue]) -> String {
            "named".into()
        }
    }

    #[test]
    fn a_description_read_through_a_pointer_in_a_stream_rebuilds_on_any_edit() {
        // `name` points two bytes into the run's own space. The path `find`
        // hands back is what the pointer points at, which nothing has placed
        // yet when `text` notes it as read.
        let inner = T::structure("Inner", vec![("name", T::at_space(E::lit(1), T::utf8(E::lit(2))))]);
        let root = T::structure(
            "Root",
            vec![
                ("pad", T::bytes(E::lit(4))),
                ("run", T::decoded(E::lit(3), crate::codec::Codec::Stored, inner)),
                ("body", T::schema("named", vec![], vec![KeyPart::Int(E::lit(1))])),
            ],
        );
        let t = Template::new("t", root).with_schema("named", Arc::new(NamedAfter));
        let mut d = doc(vec![0, 0, 0, 0, b'?', b'a', b'b']);
        let mut ev = Evaluator::new(t);
        assert_eq!(ev.node(&d, &[2]).unwrap().type_name, "Named_ab");
        // The name is in the run, so where it is in the file is not something
        // the build can say.
        assert!(ev.schemas.built.values().all(|k| k.reach == u64::MAX));
        // Byte 1 of the run is byte 5 of the file. In the run's space the name
        // ends at bit 24, which is before the edit.
        d.overwrite_bits(5 * 8, &[b'x'], 8);
        ev.invalidate_from(5 * 8);
        assert_eq!(ev.node(&d, &[2]).unwrap().type_name, "Named_xb");
    }

    /// Names its type after the text of the first record its walk reaches.
    #[derive(Debug)]
    struct NamedAfterFirst;

    impl crate::template::SchemaBuilder for NamedAfterFirst {
        fn build(&self, _key: &[KeyValue], table: &mut dyn Descriptions) -> R<Built> {
            let Some(first) = table.records()?.into_iter().next() else { return fail("no name") };
            // Read as a builder reads a description it parses itself, so that
            // a description inside a stream is read from the stream.
            let name = String::from_utf8_lossy(&table.bytes_of(&first)?).into_owned();
            Ok(Built { ty: T::structure(&format!("Named_{name}"), vec![]), from: Some(first), members_from: Vec::new() })
        }

        fn key_text(&self, _key: &[KeyValue]) -> String {
            "named".into()
        }
    }

    #[test]
    fn two_streams_of_one_length_and_key_each_build_from_their_own_description() {
        // Two runs alike in everything but their bytes, each a name and a node
        // typed after it. The key is the same for both and says nothing about
        // where they are, as a format that assumes one document per evaluator
        // writes it. What tells them apart is where each walk starts.
        let inner = T::structure("Inner", vec![("name", T::utf8(E::lit(2))), ("body", T::schema("named", vec![Step::field("name")], vec![KeyPart::TextLit("x".into())]))]);
        let root = T::structure(
            "Root",
            vec![
                ("a", T::decoded(E::lit(2), crate::codec::Codec::Stored, inner.clone())),
                ("b", T::decoded(E::lit(2), crate::codec::Codec::Stored, inner)),
            ],
        );
        let t = Template::new("t", root).with_schema("named", Arc::new(NamedAfterFirst));
        let d = doc(b"abcd".to_vec());
        let mut ev = Evaluator::new(t);
        assert_eq!(ev.node(&d, &[0, 0, 1]).unwrap().type_name, "Named_ab");
        assert_eq!(ev.node(&d, &[1, 0, 1]).unwrap().type_name, "Named_cd");
    }

    /// Two elements of the type it is given, described by the first record
    /// its walk reaches.
    #[derive(Debug)]
    struct Pair(T);

    impl crate::template::SchemaBuilder for Pair {
        fn build(&self, _key: &[KeyValue], table: &mut dyn Descriptions) -> R<Built> {
            let from = table.records()?.into_iter().next();
            Ok(Built { ty: T::array(self.0.clone(), E::lit(2)), from, members_from: Vec::new() })
        }

        fn key_text(&self, _key: &[KeyValue]) -> String {
            "pair".into()
        }
    }

    #[test]
    fn an_element_of_a_built_list_names_the_description_the_list_was_built_from() {
        let named = T::schema("named", vec![Step::field("name")], vec![KeyPart::TextLit("x".into())]);
        // The first list is behind a switch, so its declaration says nothing
        // once the file has chosen. The second holds schema nodes of their
        // own, described somewhere else than the list is.
        let bytes = T::switch(E::lit(1), vec![(1, T::schema("bytes", vec![Step::field("name")], vec![]))], T::bytes(E::lit(0)));
        let root = T::structure(
            "Root",
            vec![
                ("name", T::utf8(E::lit(2))),
                ("other", T::utf8(E::lit(2))),
                ("bytes", bytes),
                ("named", T::schema("named_pair", vec![Step::field("other")], vec![])),
            ],
        );
        let t = Template::new("t", root)
            .with_schema("bytes", Arc::new(Pair(T::u8())))
            .with_schema("named_pair", Arc::new(Pair(named)))
            .with_schema("named", Arc::new(NamedAfterFirst));
        let d = doc(b"abcd\x01\x02".to_vec());
        let mut ev = Evaluator::new(t);
        let mut typed = |path: &[usize]| -> Vec<(String, Vec<usize>)> {
            ev.origins(&d, path).unwrap().into_iter().filter(|o| o.role == Role::Type).map(|o| (o.label, o.path)).collect()
        };
        let (name, other) = (("name".to_string(), vec![0]), ("other".to_string(), vec![1]));
        assert_eq!(typed(&[2]), vec![name.clone()]);
        assert_eq!(typed(&[2, 1]), vec![name.clone()]);
        assert_eq!(typed(&[3]), vec![other]);
        // Looked up again, so described by its own record and not the list's.
        assert_eq!(typed(&[3, 0]), vec![name]);
    }
}

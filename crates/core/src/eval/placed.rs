//! Where the fields that read their contents somewhere else put them.
//!
//! A field declared with [`Ty::At`](crate::template::Ty::At) costs no bytes
//! where it stands and covers a stretch of the file that may be nowhere near
//! it. For most formats that is a detail: a WAD's directory sits inside the
//! region the lumps cover, so a reader landing on a byte is already inside
//! something the walk from the root reaches by ordinary descent.
//!
//! HDF5 is the format where that stopped being true. Every object in one is
//! reached by address, so the root structure ends ninety-six bytes into the
//! file and the other hundred megabytes are covered only by what `At` placed.
//! Asking what byte ten million is used to answer "outside the template",
//! which is wrong in the way that matters: the template knows exactly what is
//! there, and only the walk to it was missing.
//!
//! So this keeps an index of every stretch an `At` placed, and of the field
//! that placed it. `locate` asks the index when the bit it was given is
//! outside what the root covers, or when the walk down from the root ends in a
//! structure none of whose fields cover it, and the descent carries on from
//! there as it always did.
//!
//! Four things make it affordable.
//!
//! The walk is pruned by the template rather than by the file: a type holding
//! no `At`, directly or through anything it contains, cannot place anything,
//! and a whole branch is skipped without reading a byte of it. The same
//! question is asked of a structure's fields one by one, so a variable-length
//! element costs the one field that points somewhere and not the three that
//! do not.
//!
//! A list is judged by what its first element turns out to be rather than by
//! what its element type could be. That type is a switch over every datatype
//! the format has and one of those cases does place something, so the type
//! alone always says yes; the element says no, and thirteen million numbers
//! are skipped in one step.
//!
//! A stretch already in the index is not walked into again. A column of a
//! hundred thousand strings points every element at a handful of heap
//! collections, and the second element to name one has nothing to add.
//!
//! The walk is resumable. It keeps its own stack rather than the call stack,
//! does a bounded number of steps per go, and stops with that stack where it
//! was, so a file with a hundred thousand chunks is indexed over several
//! questions rather than freezing the first one. A bit covered by nothing
//! indexed yet reads as a gap, which is what every byte outside the root read
//! as before any of this existed, and becomes a field as the walk reaches it.
//! The index goes when the memo goes, since a placement is where a resolved
//! node turned out to be.
//!
//! A decoded or joined stream has an index of its own, built by a walk of its
//! own that starts at the stream's root the first time a tab over the stream
//! asks about a bit. The walk over the file goes into a stream only for an
//! offset counted from the start of the file, which is how an RNTuple anchor
//! inside a compressed record names its envelopes. A FlatBuffers schema
//! decoded from the base64 in a Parquet footer reaches almost every table in
//! it through an offset counted inside the schema, and those are found by the
//! schema's own walk, not by the file's.

use super::*;

/// A stretch of the file that a field placed there, and the field.
#[derive(Debug, Clone)]
pub(super) struct Placement {
    pub start: u64,
    pub end: u64,
    pub path: Vec<usize>,
}

/// One node of the walk that has been opened and not finished with.
#[derive(Debug, Clone)]
pub(super) struct Frame {
    path: Vec<usize>,
    /// How many children it has, and which of them is next.
    count: u64,
    next: u64,
    /// Which of a structure's fields could place anything. None for a list,
    /// whose elements are all the same.
    fields: Option<Vec<usize>>,
    /// How many of its elements in a row have added nothing to the index.
    stale: usize,
    /// How much was in the index when the element being walked now was handed
    /// out, where one has been. Whether it added anything cannot be known
    /// until the walk comes back out of it, because what a list element places
    /// is hardly ever placed by the element itself: a column chunk points at
    /// its pages from four levels inside it.
    pending: Option<usize>,
    /// True for a list whose elements are themselves the placements: a
    /// chain's, or a gather's. Those are never given up on for adding nothing
    /// in a row, since an element that adds nothing is one that covers no
    /// bytes, and a table whose first sixty-four cells are empty still has
    /// arrays in the sixty-fifth.
    scattered: bool,
}

/// How many nodes one go of the walk may open. Enough that a file of a few
/// hundred megabytes is indexed in one go, and few enough that a larger one
/// comes back rather than holding the frame.
const STEP: usize = 60_000;

/// How many nodes one walk may open in all. What is not reached reads as a
/// gap; the alternative is a walk with no end on a file with no end of chunks.
pub(super) const BUDGET: usize = 2_000_000;

/// How many elements of one list may point at nothing new before the rest of
/// it is left alone. A column of strings fills one heap collection before it
/// starts the next, so a run this long saying nothing new means the collection
/// it names was indexed a while ago.
const SAME_ANSWER: usize = 64;

/// Which placements a walk is looking for where it is, which decides what is
/// worth going into. See [`Evaluator::may_place`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    /// The walk over the file, in the file's own space: every `At`, chain and
    /// gather places something in the file.
    File = 0,
    /// The walk over the file, inside a decoded or joined stream: only an
    /// offset counted from the start of the file places anything the file's
    /// index wants.
    BackToFile = 1,
    /// A stream's own walk, inside that stream: an offset counted anywhere but
    /// from the start of the file places something in the stream.
    Own = 2,
}

/// One walk over one space, and the stretches of that space it has found.
#[derive(Default)]
pub(super) struct Walk {
    /// The space whose stretches this walk indexes: 0 for the file.
    pub(super) space: SpaceId,
    /// Where the walk starts: the file's root, or the root of a stream.
    pub(super) root: Vec<usize>,
    /// What has been found, sorted by where it starts.
    pub(super) stretches: Vec<Placement>,
    /// The stretches already in it and what each was read as, so the same one
    /// reached from a hundred thousand places is walked into once.
    pub(super) ranges: rustc_hash::FxHashSet<(u64, u64, String)>,
    /// Whether it is everything there is, or as far as the walk got.
    pub(super) done: bool,
    /// The walk's own stack, so it can stop after a bounded number of nodes
    /// and carry on from where it was when the next question comes.
    pub(super) frontier: Vec<Frame>,
    /// How many nodes that walk has opened, over all its goes.
    pub(super) opened: usize,
}

/// The stretches that fields placed away from where they were declared, and
/// how far the walks that find them have got.
///
/// One thing rather than loose fields, so that throwing it away cannot throw
/// away part of it: `forget` puts back every part of it at once, and `done`
/// can never be left saying a walk finished over a frontier that was cleared
/// under it.
#[derive(Default)]
pub(super) struct Index {
    /// The walk over the file. What every question about a bit of the file
    /// reads.
    pub(super) file: Walk,
    /// A walk for each decoded or joined stream a tab has asked about, by the
    /// stream's space. Each one indexes only that stream's own bytes, so the
    /// same offsets in two streams stay apart.
    pub(super) streams: rustc_hash::FxHashMap<SpaceId, Walk>,
}

/// How much of a space's placed fields the index has. A bit the index has no
/// field for is known to have none only once the walk has been everywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacedWalk {
    /// The walk goes on with the next question, and can still find fields.
    Going,
    /// The walk has been through the template.
    Whole,
    /// The walk stopped at `BUDGET` with fields left to look at.
    Stopped,
}

impl Walk {
    fn state(&self) -> PlacedWalk {
        match (self.done, self.frontier.is_empty()) {
            (false, _) => PlacedWalk::Going,
            (true, true) => PlacedWalk::Whole,
            (true, false) => PlacedWalk::Stopped,
        }
    }
}

impl Index {
    /// Start again from nothing. Called when what the index was built from has
    /// been dropped, which is any change to the document or the template.
    pub(super) fn forget(&mut self) {
        *self = Index::default();
    }

    /// The stretches found in space `space`: the file's for 0, and nothing for
    /// a stream no walk has been started over.
    pub(super) fn of(&self, space: SpaceId) -> &[Placement] {
        match self.walk(space) {
            Some(w) => &w.stretches,
            None => &[],
        }
    }

    /// Whether the walk over space `space` has finished, or there is none.
    pub(super) fn done(&self, space: SpaceId) -> bool {
        self.walk(space).is_none_or(|w| w.done)
    }

    fn walk(&self, space: SpaceId) -> Option<&Walk> {
        if space == 0 { Some(&self.file) } else { self.streams.get(&space) }
    }
}

impl Evaluator {
    /// How far the walk that finds the file's placed fields has got. Any
    /// question about a bit can take it further, so a gap is certain when this
    /// was `Whole` before the question.
    pub fn placed_walk(&self) -> PlacedWalk {
        self.placed.file.state()
    }

    /// The same for the fields under `root`: the walk over a stream's own bytes
    /// for a root inside a stream. A stream that can place nothing in itself
    /// has no walk, and every gap in it is certain.
    pub(super) fn placed_walk_under<S: Source>(&mut self, doc: &Document<S>, root: &[usize]) -> R<PlacedWalk> {
        Ok(match self.placed_space(doc, root)? {
            Some(space) => self.placed.walk(space).map_or(PlacedWalk::Whole, Walk::state),
            None if self.memo[root].space == 0 => self.placed_walk(),
            None => PlacedWalk::Whole,
        })
    }

    /// Every placed stretch covering `bit`, narrowest first, with how wide it
    /// is and the field that placed it. Narrowest first because placements
    /// nest: a link's name sits inside the heap's data segment, and both were
    /// placed by an `At`. The rest are there for when the narrowest has no
    /// field at the bit; see `locate`.
    ///
    /// `bit` is a bit of space `space`: 0 for the file, and a decoded stream's
    /// own space for a stream opened as a tab.
    pub(super) fn placements_at<S: Source>(&mut self, doc: &Document<S>, space: SpaceId, bit: u64) -> R<Vec<(u64, Vec<usize>)>> {
        self.index_placements(doc, space)?;
        // Sorted by where they start, so none past the bit need looking at.
        let stretches = self.placed.of(space);
        let past = stretches.partition_point(|p| p.start <= bit);
        let mut covering: Vec<(u64, Vec<usize>)> = stretches[..past]
            .iter()
            .filter(|p| bit < p.end)
            .map(|p| (p.end - p.start, p.path.clone()))
            .collect();
        // Stable, so of two the same width the one that starts first is tried
        // first, and of two over the same stretch the one the walk found first.
        covering.sort_by_key(|(width, _)| *width);
        Ok(covering)
    }

    /// Which space's stretches answer for the fields under `root`: the file's
    /// for the file's root, and a stream's own for a root inside a stream,
    /// whose walk is started here the first time it is asked for. None for
    /// any other root of the file, whose placed stretches may be anywhere in
    /// it, and for a stream whose contents can place nothing in it.
    pub(super) fn placed_space<S: Source>(&mut self, doc: &Document<S>, root: &[usize]) -> R<Option<SpaceId>> {
        if root.is_empty() {
            return Ok(Some(0));
        }
        self.resolve(doc, root)?;
        let space = self.memo[root].space;
        if space == 0 {
            return Ok(None);
        }
        if self.placed.streams.contains_key(&space) {
            return Ok(Some(space));
        }
        // The walk starts at the top of the stream, whatever node inside it
        // asked: the shortest part of the path that is in the stream's space.
        let Some(k) = (1..=root.len()).find(|&k| self.memo.get(&root[..k]).is_some_and(|r| r.space == space)) else {
            return Ok(None);
        };
        let top = root[..k].to_vec();
        if !self.may_place(&self.memo[&top].ty.clone(), Reach::Own) {
            return Ok(None);
        }
        self.placed.streams.insert(space, Walk { space, root: top, ..Walk::default() });
        Ok(Some(space))
    }

    /// Where the next placed stretch after `bit` begins, which is how far a
    /// stretch nothing covers runs. See [`Evaluator::placed_space`] for which
    /// stretches count under `root`.
    pub(super) fn placement_after<S: Source>(&mut self, doc: &Document<S>, root: &[usize], bit: u64) -> R<Option<u64>> {
        let Some(space) = self.placed_space(doc, root)? else { return Ok(None) };
        self.index_placements(doc, space)?;
        Ok(self.placed.of(space).iter().map(|p| p.start).filter(|&s| s > bit).min())
    }

    /// Where the last placed stretch ending at or before `bit` ends, which is
    /// where a stretch nothing covers began. None when nothing placed ends
    /// before it. See [`Evaluator::placed_space`] for which stretches count
    /// under `root`.
    pub(super) fn placement_end_before<S: Source>(&mut self, doc: &Document<S>, root: &[usize], bit: u64) -> R<Option<u64>> {
        let Some(space) = self.placed_space(doc, root)? else { return Ok(None) };
        self.index_placements(doc, space)?;
        Ok(self.placed.of(space).iter().map(|p| p.end).filter(|&e| e <= bit).max())
    }

    /// The walk over space `space` carried to its end: how many nodes it
    /// opened, how many stretches it found, and whether it stopped at
    /// [`BUDGET`] rather than at the end. For the tests that measure it.
    #[cfg(test)]
    pub(crate) fn placement_walk_cost<S: Source>(&mut self, doc: &Document<S>, space: SpaceId) -> R<(usize, usize, bool)> {
        while !self.placed.done(space) {
            self.index_placements(doc, space)?;
        }
        let Some(walk) = self.placed.walk(space) else { return Ok((0, 0, false)) };
        Ok((walk.opened, walk.stretches.len(), walk.opened >= BUDGET))
    }

    /// Carry the walk over space `space` on for one go. Nothing for a stream
    /// no walk has been started over; see [`Evaluator::placed_space`].
    pub(super) fn index_placements<S: Source>(&mut self, doc: &Document<S>, space: SpaceId) -> R<()> {
        // Taken out of the index while it runs, since every step of it asks
        // the evaluator to resolve nodes, and put back however the go ends.
        let walk = if space == 0 {
            if self.placed.file.done {
                return Ok(());
            }
            std::mem::take(&mut self.placed.file)
        } else {
            match self.placed.streams.get_mut(&space) {
                Some(w) if !w.done => std::mem::take(w),
                _ => return Ok(()),
            }
        };
        let mut walk = walk;
        let got = self.walk_placements(doc, &mut walk);
        if space == 0 {
            self.placed.file = walk;
        } else {
            self.placed.streams.insert(space, walk);
        }
        got
    }

    fn walk_placements<S: Source>(&mut self, doc: &Document<S>, walk: &mut Walk) -> R<()> {
        if walk.frontier.is_empty() && walk.opened == 0 {
            match self.frame(doc, walk, walk.root.clone())? {
                Some(frame) => walk.frontier.push(frame),
                None => {
                    walk.done = true;
                    return Ok(());
                }
            }
        }
        let stop = walk.opened + STEP;
        while walk.opened < stop {
            if walk.opened >= BUDGET {
                walk.done = true;
                break;
            }
            let found = walk.stretches.len();
            let Some(top) = walk.frontier.last_mut() else {
                walk.done = true;
                break;
            };
            // The walk is back out of the element handed out last, so now it
            // can be said whether that element was worth walking.
            if let Some(before) = top.pending.take() {
                top.stale = if found > before { 0 } else { top.stale + 1 };
            }
            if top.next >= top.count || top.stale >= SAME_ANSWER {
                walk.frontier.pop();
                continue;
            }
            let i = top.next;
            top.next += 1;
            let listy = top.fields.is_none() && !top.scattered;
            let depth = top.path.len();
            if top.fields.as_ref().is_some_and(|keep| !keep.contains(&(i as usize))) {
                continue;
            }
            let mut child = top.path.clone();
            child.push(i as usize);
            walk.opened += 1;
            let before = walk.stretches.len();
            // Charged against this go's allowance like any other element, so
            // a caller drawing frames gets `Busy` and its screen back rather
            // than a walk that holds the thread. The stack below is what makes
            // coming back cheap.
            let charge = self.spend(0).and_then(|()| self.open(doc, walk, child));
            match charge {
                Ok(Some(frame)) => walk.frontier.push(frame),
                Ok(None) => {}
                Err(e) if e.interrupted() => {
                    // Not read yet, or this go is over. Put the child back, so
                    // the next go opens it rather than stepping over it.
                    if let Some(f) = walk.frontier.iter_mut().rev().find(|f| f.path.len() == depth) {
                        f.next -= 1;
                        f.pending = None;
                    }
                    walk.stretches.sort_by_key(|p| (p.start, p.end));
                    return Err(e);
                }
                // A branch that will not parse says nothing about the rest of
                // the file, and an index missing one stretch beats none.
                Err(_) => {}
            }
            if listy {
                if let Some(f) = walk.frontier.iter_mut().rev().find(|f| f.path.len() == depth) {
                    f.pending = Some(before);
                }
            }
        }
        walk.stretches.sort_by_key(|p| (p.start, p.end));
        Ok(())
    }

    /// Look at one node: record what it places, and say whether the walk
    /// should carry on into it.
    fn open<S: Source>(&mut self, doc: &Document<S>, walk: &mut Walk, path: Vec<usize>) -> R<Option<Frame>> {
        self.resolve(doc, &path)?;
        // A chain's elements are placed away from where the list is declared,
        // the same as an `At`'s child, and the list itself covers no bytes. So
        // each element is a stretch of its own here: without them a chain of
        // two hundred records would be two hundred stretches of file the
        // cursor could not name.
        // A gather's children are the same, wherever its records were.
        if path.len() > 1
            && matches!(self.memo.get(&path[..path.len() - 1]).map(|r| &r.ty), Some(Ty::Chain { .. } | Ty::Gather { .. }))
        {
            return self.record(doc, walk, path.clone(), path);
        }
        let ty = self.memo[&path].ty.clone();
        if !matches!(ty, Ty::At { .. }) {
            return self.frame(doc, walk, path);
        }
        let mut inner = path.clone();
        inner.push(0);
        self.record(doc, walk, inner, path)
    }

    /// Note that the node at `stretch` covers a stretch of the walk's space
    /// that `path` put there, and carry on into it. Nothing to add when it is
    /// empty, or when that stretch is already in the index.
    fn record<S: Source>(&mut self, doc: &Document<S>, walk: &mut Walk, stretch: Vec<usize>, path: Vec<usize>) -> R<Option<Frame>> {
        self.resolve(doc, &stretch)?;
        let start = self.memo[&stretch].offset;
        let size = self.size_of(doc, &stretch)?;
        if size == 0 {
            return Ok(None);
        }
        // An offset counted inside a stream names bytes of the stream and none
        // of the file. The walk over the file goes on into it, for the offset
        // further in that names the file again, and keeps none of its
        // stretches: among the file's, one would have the cursor land on a
        // field nowhere near the bit it asked about. A stream's own walk keeps
        // only that stream's.
        let space = self.memo[&stretch].space;
        if space != walk.space {
            return if walk.space == 0 { self.frame(doc, walk, stretch) } else { Ok(None) };
        }
        // The same stretch read as the same thing is walked once. Read as
        // something else it is another placement: an Impulse Tracker module
        // points its instrument list, its sample list and its pattern list
        // all at the whole file, and only the second has samples in it.
        let key = (start, start + size, self.memo[&stretch].ty.display_name());
        if !walk.ranges.insert(key) {
            return Ok(None);
        }
        walk.stretches.push(Placement { start, end: start + size, path });
        self.frame(doc, walk, stretch)
    }

    /// What a walk is looking for at a node of space `space`, or None where it
    /// is looking for nothing: a stream's walk stays in its stream.
    fn reach_in(walk: &Walk, space: SpaceId) -> Option<Reach> {
        match (walk.space, space) {
            (0, 0) => Some(Reach::File),
            (0, _) => Some(Reach::BackToFile),
            (own, here) if own == here => Some(Reach::Own),
            _ => None,
        }
    }

    /// A node to carry on into, where there is anything inside it worth
    /// carrying on into.
    fn frame<S: Source>(&mut self, doc: &Document<S>, walk: &Walk, path: Vec<usize>) -> R<Option<Frame>> {
        self.resolve(doc, &path)?;
        let ty = self.memo[&path].ty.clone();
        let Some(reach) = Self::reach_in(walk, self.memo[&path].space) else { return Ok(None) };
        if !self.may_place(&ty, reach) {
            return Ok(None);
        }
        let count = self.child_count(doc, &path)?;
        if count == 0 {
            return Ok(None);
        }
        let fields = match ty.base() {
            Ty::Struct(def) => Some((0..def.fields.len()).filter(|&i| self.may_place(&def.fields[i].ty, reach)).collect()),
            _ => None,
        };
        // What one element of a list turns out to be settles the whole run.
        // Not for a chain: its elements are the placements, so what they hold
        // says nothing about whether they are worth walking.
        let scattered = matches!(ty, Ty::At { .. } | Ty::Chain { .. } | Ty::Gather { .. });
        if fields.is_none() && !scattered {
            let mut first = path.clone();
            first.push(0);
            self.resolve(doc, &first)?;
            let settled = self.memo[&first].ty.clone();
            let Some(reach) = Self::reach_in(walk, self.memo[&first].space) else { return Ok(None) };
            if !self.may_place(&settled, reach) {
                return Ok(None);
            }
        }
        Ok(Some(Frame { path, count, next: 0, fields, stale: 0, pending: None, scattered }))
    }

    /// Whether anything inside this type places its contents where a walk
    /// with this reach is looking. False prunes the whole branch without
    /// reading a byte of it.
    pub(super) fn may_place(&self, ty: &Ty, reach: Reach) -> bool {
        // Schema-generated types share a large, recursive graph. Walking all
        // branches again for each field is exponential even for a tiny footer.
        // Compute the least fixed point once: a recursive cycle places nothing
        // until one of its members reaches an actual pointer. Caching DFS
        // negatives instead would incorrectly prune cycles with an exit. Once
        // for each reach, and all three together, since a stream read from the
        // file is asked about with one reach and its contents with another.
        let named = self.placing_types.get_or_init(|| {
            let mut named: [rustc_hash::FxHashSet<String>; 3] = Default::default();
            loop {
                let mut grew = false;
                for reach in [Reach::File, Reach::BackToFile, Reach::Own] {
                    for (name, definition) in &self.template.types {
                        if !named[reach as usize].contains(name) && Self::places(definition, &named, reach) {
                            named[reach as usize].insert(name.clone());
                            grew = true;
                        }
                    }
                }
                if !grew {
                    return named;
                }
            }
        });
        Self::places(ty, named, reach)
    }

    fn places(ty: &Ty, named: &[rustc_hash::FxHashSet<String>; 3], reach: Reach) -> bool {
        let places = |t: &Ty| Self::places(t, named, reach);
        match ty {
            // The types that put something somewhere other than where it was
            // declared. A chain's elements are all elsewhere, and so are a
            // gather's. Which of them counts depends on where the walk is: in a
            // stream, the file's walk wants an offset counted from the start
            // of the file and nothing else, and a stream's own walk wants
            // every offset but those.
            Ty::At { anchor, inner, .. } => match reach {
                Reach::File => true,
                Reach::BackToFile => *anchor == Anchor::File || places(inner),
                Reach::Own => *anchor != Anchor::File,
            },
            Ty::Gather { anchor, elem, .. } => match reach {
                Reach::File => true,
                Reach::BackToFile => *anchor == Anchor::File || places(elem),
                Reach::Own => *anchor != Anchor::File,
            },
            // A chain's elements stay in the space the chain is read in.
            Ty::Chain { elem, .. } => match reach {
                Reach::File | Reach::Own => true,
                Reach::BackToFile => places(elem),
            },
            // A pointer list's elements are placed too, though they are not
            // stretches of their own here. Counted from the start of the file
            // inside a stream, they are back in the file.
            Ty::PointerList { anchor, elem, .. } => match reach {
                Reach::BackToFile if *anchor == Anchor::File => Self::places(elem, named, Reach::File),
                Reach::Own if *anchor == Anchor::File => false,
                _ => places(elem),
            },
            Ty::Named(name) => named[reach as usize].contains(&**name),
            Ty::Struct(s) => s.fields.iter().any(|f| places(&f.ty)),
            Ty::Array { elem, .. } | Ty::Repeat { elem, .. } => places(elem),
            Ty::Raster { pixel, .. } => places(pixel),
            Ty::Sized { inner, .. } | Ty::SizedBits { inner, .. } | Ty::Origin { inner } | Ty::When { inner, .. } => {
                places(inner)
            }
            // A stream is walked into from the file only when something inside
            // it points back at the file, which is exactly the RNTuple case:
            // the anchor is compressed and the envelopes it names are at file
            // offsets. A stream's own walk does not go into a stream inside
            // it, which is a space of its own with its own walk.
            Ty::Decoded { inner, .. } | Ty::Stitched { inner, .. } => match reach {
                Reach::Own => false,
                Reach::File | Reach::BackToFile => Self::places(inner, named, Reach::BackToFile),
            },
            Ty::Switch { cases, default, .. } => {
                cases.iter().any(|(_, t)| places(t)) || places(default)
            }
            // The same for a choice made by text. A ROOT key picks what its
            // offset leads to by the class name written in it, and every
            // RNTuple envelope and page is behind that choice: without this
            // arm the whole key list was pruned as placing nothing.
            Ty::Match { cases, default, .. } => {
                cases.iter().any(|(_, t)| places(t)) || places(default)
            }
            Ty::Enum { inner, .. } | Ty::Flags { inner, .. } | Ty::Nullable { inner, .. } => places(inner),
            // Everything that holds no other type, named one by one rather
            // than caught by a wildcard. A wildcard is how `Match` came to be
            // answered "places nothing" when it was added, and a new type that
            // holds others should stop the build here until someone says
            // whether it can place anything.
            Ty::UInt { .. }
            | Ty::Int { .. }
            | Ty::SignMagnitude { .. }
            | Ty::UIntExpr { .. }
            | Ty::F16(_)
            | Ty::BF16(_)
            | Ty::F32(_)
            | Ty::F64(_)
            | Ty::F80(_)
            | Ty::F8 { .. }
            | Ty::IbmF32(_)
            | Ty::Computed(_)
            | Ty::ComputedText(_)
            | Ty::ComputedReal(_)
            | Ty::Leb128 { .. }
            | Ty::Zigzag
            | Ty::EbmlVint { .. }
            | Ty::Vlq
            | Ty::Fixed { .. }
            | Ty::Magic(_)
            | Ty::Bytes(_)
            | Ty::Str { .. }
            | Ty::TextInt { .. }
            | Ty::SqliteVarint
            | Ty::SevenZipNumber
            | Ty::Json(..)
            | Ty::Pickle(..)
            | Ty::Insn { .. }
            | Ty::Traced { .. }
            | Ty::CodeBits { .. } => false,
            // A built type may place things, and is followed where it is read
            // in the file's own space: a BP5 record's pointers are offsets in
            // the file. Not inside a stream, where every ROOT object sits:
            // indexing those would unpack every object in the file to answer
            // one byte.
            Ty::Schema { .. } => reach == Reach::File,
        }
    }
}

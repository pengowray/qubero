//! Template IR: a description of the structure a file is expected to have.
//!
//! Nothing here is a static layout. Lengths, counts and choices are expressions
//! over earlier fields, so a template can say "an array of u32 whose count is
//! the field named `n`" or "bytes whose length is `size`, parsed as the section
//! type selected by `id`". Evaluation lives in `eval.rs`.

use std::collections::HashMap;
use std::sync::Arc;

use crate::json;
pub use crate::checksum::Checksum;
/// What a node of a recognised pickle holds. Defined with the recogniser that
/// hands the tree back, the way [`json::Shape`] is defined with the parser.
pub use crate::formats::pickle::familiar::Shape as PickleShape;

/// Which end of the field the low bits come from.
///
/// For a field of whole bytes on a byte boundary this is byte order and
/// nothing else, which is all it used to mean. A field narrower than a byte,
/// or one that starts partway through a byte, has no bytes to order, and the
/// same question there is which end of the byte its bits are taken from. So
/// `Big` is MSB-first, the packing this IR always had, and `Little` is
/// LSB-first: the field sits at the bottom of the byte and the fields after it
/// stack upwards. A DEFLATE block header and a Zig packed struct are written
/// that way, and before this `endian` on such a field was read and ignored.
///
/// The two answers are the same answer at whole-byte widths, since taking a
/// number's bits from the bottom of each byte in turn is little-endian. A
/// `Little` field that is not whole bytes on a byte boundary is placed at the
/// count of bits before it, with each byte's bits numbered from the bottom, so
/// it may run on into the next byte from that byte's lowest bit: see
/// [`crate::decode::low_bit_first`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Endian {
    Little,
    Big,
}

/// What a [`Expr::Deduced`] asks the container.
///
/// Each is a question about the field the expression sits on, answered by
/// running the format rather than by reading a neighbouring field. They are
/// listed rather than left open because every one of them costs a match arm
/// in the evaluator, and a format that needs a new question is a format that
/// should have to say so here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Deduce {
    /// Which of `formats::npy::dtypes()` the bytes under this field hold, as
    /// an index into that table, or -1 where the pickle does not describe them
    /// as an array at all.
    PayloadShape,
    /// How many values of that dtype the bytes hold.
    PayloadCount,
    /// What the opcode this field belongs to does, in words: the callable a
    /// `REDUCE` calls, the object a memo reference points at, the class a
    /// `STACK_GLOBAL` names. Empty where there is nothing to say.
    Builds,
}

/// The format's own answer to the questions in [`Deduce`].
///
/// Two traits rather than one, because a run is two things: something a format
/// knows how to do, which lives on the template and is the same for every file,
/// and what one file's run came to, which is worked out once and kept. The
/// evaluator holds the first and hands out the second without ever knowing
/// which format either belongs to.
///
/// `Debug` because a [`Template`] is, `Send + Sync` because a reading is held
/// in an `Arc` beside the memo and a reading nothing can share is a reading
/// every thread runs again.
pub trait Deducer: std::fmt::Debug + Send + Sync {
    /// Run the whole file, and hand back what the run said.
    ///
    /// Once per document: this is handed every byte, and a caller that asked
    /// twice would run the whole file twice.
    fn run(&self, bytes: &[u8]) -> Arc<dyn Deduced>;
}

/// What one file's run came to, asked about one field at a time.
///
/// `at` is where the asking field's bytes start, as a byte offset in the file.
/// An offset rather than a path, because that is what a run and a listing
/// agree on: a run knows what it built by where it was, and a node knows where
/// it is. What the field's own offset means relative to the thing it is asking
/// about is the format's business and is worked out here.
///
/// `None` is the nothing case, which every question has and which the
/// evaluator turns into the reading a field gets when the file did not say.
pub trait Deduced: Send + Sync {
    /// A number this run answers about the field at `at`.
    fn int(&self, what: Deduce, at: u64) -> Option<i128>;
    /// A word this run answers about the field at `at`.
    fn text(&self, what: Deduce, at: u64) -> Option<String>;
}

/// An integer-valued expression. `Ref` names a field that appears earlier in the
/// same struct, or in an enclosing struct before the current field.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Lit(i128),
    /// Names are shared rather than copied: a type is cloned every time an
    /// element of a list is placed, and a list may have a million elements.
    Ref(Arc<str>),
    /// Bytes from here to the end of the enclosing container: what a field that
    /// runs to the end is worth. An MP4 box of size 0 means exactly this.
    Remaining,
    /// Size in bytes of an earlier field. Needed when a field runs to the end
    /// of a container and what came before it was variable length.
    SizeOf(Arc<str>),
    /// Size in bits of an earlier field, which is not the same question once a
    /// format stops counting in bytes. A JPEG XR image plane header is a run
    /// of fields a bit and three bits and four bits wide, some of them there
    /// only because an earlier one said so, and it ends by rounding up to the
    /// next byte so that what follows starts on one. Nothing can say how wide
    /// that rounding is without knowing how many bits the run came to, and
    /// `SizeOf` rounds the answer off before it can be asked.
    BitsOf(Arc<str>),
    /// Where the field an expression names begins, in bytes, counted the way
    /// an address in this format is counted: from the nearest
    /// [`Ty::Origin`] around the field asking, and from the front of the file
    /// where there is none. So it pairs with [`Anchor::Origin`] and can be
    /// handed straight to [`Ty::at_origin`], which is the only thing it is
    /// for.
    ///
    /// Every other expression asks what a field *says*. This asks where it
    /// *is*, which is the one thing a template could not say about an element
    /// of a list whose elements vary in size. An HDF5 variable-length string
    /// is somewhere in a global heap collection, and which object it is, is
    /// written in the note that points at it; the object is found by searching
    /// the collection for that index, and then the bytes wanted are the ones
    /// the object was found at. Without this, a search can read a number out
    /// of the object it found and cannot cover the object's own bytes.
    ///
    /// The expression inside has to be one that lands on a field: a name, a
    /// path, an element of a list, or a search. Arithmetic names no field and
    /// so has no place to be the start of.
    StartOf(Box<Expr>),
    /// How many bytes the field an expression names holds, and 0 when there is
    /// no such field or it cannot be read.
    ///
    /// [`Expr::SizeOf`] fails for a field that is not there, which is right
    /// for a layout that cannot go on without it. This is for a layout that
    /// can: a Proxmark3 dump whose block 0 is missing says how long the card's
    /// UID is in `Card.UID`, and some tools write no `Card`. For a JSON string
    /// read as hex digits it is the bytes they stand for, so it is 0 for text
    /// that is not hex.
    ///
    /// The expression inside lands on a field the way [`Expr::StartOf`]'s
    /// does. Bytes that have not arrived say so rather than counting as 0.
    BytesIn(Box<Expr>),
    /// This element's index in the nearest list it sits in. Zero outside one.
    Idx,
    /// The value of the field the constraint sits on.
    ///
    /// Only inside a [`Valid`], which is worked out at the end of the
    /// structure the field sits in, where the field's own name would reach it
    /// but an element of a list has no name to be reached by and a converter
    /// lowering `_` or `assert` has no name to write. Anywhere else there is
    /// no field this could mean and it fails, the way [`Expr::Placer`] does
    /// outside a gathered element.
    ///
    /// Read as the value the field holds rather than as a whole number, so a
    /// bound on a float compares floats: the three readings of an expression
    /// each take it the way they take [`Expr::Ref`].
    This,
    /// How many bytes into its window this field starts.
    ///
    /// The window is the nearest [`Ty::Sized`] (or [`Ty::SizedBits`]) around
    /// the field, and where there is none it is the whole space the field is
    /// read in: the file at the top level, and the bytes a compressed run came
    /// to for anything inside one. That is the same stretch a Kaitai `_io`
    /// names, so `_io.pos` is this.
    ///
    /// In bytes, as [`Expr::Remaining`] and [`Expr::SizeOf`] are, and rounded
    /// down: a field that starts partway through a byte is in that byte, and
    /// this says which byte. [`Expr::BitsOf`] is the one that counts in bits,
    /// for a field whose width no count of bytes can say; there is no
    /// bit-counting form of this and none of the formats asking wants one.
    Pos,
    /// How many bytes the window holds: the size the nearest [`Ty::Sized`]
    /// set, or the length of the whole space where there is none. A Kaitai
    /// `_io.size` is this. In bytes and rounded down, for the reason
    /// [`Expr::Pos`] is.
    WindowSize,
    /// How many bytes into the whole space this field starts: the file at the
    /// top level, and the bytes a compressed run came to for anything inside
    /// one. Whatever windows lie in between are passed straight through.
    ///
    /// [`Expr::Pos`] is the same question asked of the nearest window, which is
    /// what a format keeping offsets inside a page or a table needs. This is
    /// what a format whose addresses are addresses needs: an ImHex pattern's
    /// `$` is this, and so is a Kaitai `_root._io.pos`, and inside a `Sized`
    /// the two answer different numbers. Reading a field at a written-down
    /// address is what it is for, and it pairs with [`Anchor::Space`] the way
    /// [`Expr::Pos`] pairs with [`Anchor::Window`].
    ///
    /// In bytes and rounded down, for the reason [`Expr::Pos`] is.
    SpacePos,
    /// How many bytes the whole space holds, ignoring any window around the
    /// field asking. An ImHex `std::mem::size()` is this, and at the top level
    /// it is the length of the file.
    ///
    /// [`Expr::WindowSize`] is the nearest window's size, which is the right
    /// answer for a field measuring the record it sits in and the wrong one
    /// for a field measuring the file.
    SpaceSize,
    /// `bits` bits read at `at` bits from the start of the space, without
    /// consuming anything.
    ///
    /// [`Expr::PeekAt`] looks a distance on from where the field is, which is
    /// what a record deciding its own shape needs, and it cannot be handed an
    /// address: a negative skip there already means something else, counting
    /// back from the end of the container, so `at - SpacePos` reads from the
    /// wrong end for every address behind the field asking. A format whose
    /// pattern says "the four bytes at 0x3c" means the file's 0x3c however far
    /// into the file the asking is done, and this says that.
    ///
    /// Counted from the front of the space, the same stretch [`Expr::SpacePos`]
    /// counts from and [`Anchor::Space`] anchors to, so the three agree: `at`
    /// is an address of the file at the top level and of the unpacked bytes
    /// inside a decoded run. In bits, as [`Expr::PeekAt`]'s skip is.
    ///
    /// Reading past the end of the space fails, as a peek past the end of a
    /// container does, rather than answering with a number nothing wrote.
    PeekIn { at: Box<Expr>, bits: u32, endian: Endian },
    /// Whether the `len` bytes `at` bytes from the start of the space can be
    /// read: 1 when they are all inside the space and none is in a hole, else
    /// 0. A hole is a stretch of bytes nothing gives, such as a block missing
    /// from a dump of a tag, and reading one fails.
    ///
    /// For a question about bytes that may not be there: asked first, it lets
    /// the template choose what to do without them, where a peek at them would
    /// fail the field asking and often the fields after it.
    ///
    /// In a joined stream, a part that is bytes as they sit is looked for in
    /// the space those bytes are in, however many joins that takes. A part
    /// that has to be unpacked is not unpacked to answer: one that will not
    /// unpack, or comes to another length than its place says, is 1 here and
    /// fails when it is read.
    ///
    /// In bytes, so that [`Expr::SpacePos`] is the field's own address. It
    /// never fails for what `at` and `len` come to: a negative one is 0, as is
    /// a stretch past the end.
    Readable { at: Box<Expr>, len: Box<Expr> },
    /// How many elements the earlier list field `name` holds.
    ///
    /// [`Expr::SizeOf`] measures a field in bytes, which for a list of records
    /// says how much room they took and not how many there are, and the two
    /// are the same number only for a list of single bytes. A format that
    /// sizes one run by the length of another needs the count: a table with
    /// one row per entry of a list read earlier is as long as that list.
    ///
    /// Only a list has an element count. A field that is not one fails rather
    /// than answering with its byte length, which would be a different number
    /// wearing the same name.
    LenOf(Arc<str>),
    /// The value of one element of an earlier array, by index. `Ref` names a
    /// field; this reaches inside one, which is what a list of pointers or a
    /// list of column types needs. When the elements are structures, `field`
    /// walks named fields down to the number: `tensors[i].offset` is
    /// `Elem { array: "tensors", field: ["offset"] }`. Empty when the elements
    /// are the numbers themselves.
    Elem { array: Arc<str>, index: Box<Expr>, field: Arc<[String]> },
    /// The same, for a list that is not a sibling of the field asking but sits
    /// inside one.
    ///
    /// `Elem` names a list by a single name, which reaches only a field
    /// declared beside this one. A format that keeps its description of itself
    /// in a header keeps the list in there: an NPY writes its structured dtype
    /// as a list of `('name', 'format')` inside its header dict, and the
    /// numbers that are typed by it are the header's sibling, not the list's.
    /// So `path` is a path down into an earlier field, the way [`Expr::Within`]
    /// is, and then `index` and `field` go on from the list it lands on.
    ///
    /// A field whose contents are somewhere else in the file is stepped
    /// through on the way, the same as a bare name is: an NPY's record view is
    /// declared as reading the header's own bytes over again, and naming it
    /// means the list, not the nothing standing in its place.
    ElemWithin { path: Arc<[String]>, index: Box<Expr>, field: Arc<[String]> },
    /// The same, for a JSON object whose keys are numbers: the member whose
    /// key is `key` written in decimal, then `field` inside it. `ElemWithin`
    /// counts members by their place in the file, which is what a
    /// safetensors header wants and what a Proxmark3 dump does not, since a
    /// tool that sorts keys as text writes `"10"` before `"2"`. A key is a
    /// number when it is decimal digits and nothing else, so `"01"` is member
    /// 1, as the join that places blocks by key reads it. The first such
    /// member in the file is the one found.
    JsonMember { path: Arc<[String]>, key: Box<Expr>, field: Arc<[String]> },
    /// The key of the JSON object member the field asking is inside, read as
    /// a whole number: 0 is the nearest such member, 1 the one around that.
    /// An element of a JSON array is its index. Fails when the key is not
    /// decimal digits.
    ///
    /// What a join that places a dump's blocks by their keys works out where
    /// each block goes from: `blocks."12"` goes at 12 times the block size.
    JsonKey(u32),
    /// Where the data of the archive entry named `name` begins, in bytes,
    /// counted from the front of the space the field asking is read in.
    ///
    /// `records` is a path down into an earlier field, the way
    /// [`Expr::Within`]'s is, and it lands on the list of the archive's
    /// records. `name` is an expression that lands on a field holding the
    /// entry's name, the way [`Expr::StartOf`]'s inner expression lands on a
    /// field.
    ///
    /// What a format whose fields are in one entry and whose numbers are in
    /// another needs. A torch checkpoint is a ZIP: the pickle is `data.pkl`
    /// and a tensor's numbers are in `data/<key>`, where `<key>` is a string
    /// the pickle holds. No other expression reaches those bytes: the entry is
    /// found by its name rather than by where it sits, and the name is not
    /// written anywhere near the record that holds it.
    ///
    /// **Two places hold the answer and both are read.** The local record of
    /// an entry says where its data begins, which is its own header's end, and
    /// the placed records are walked for it first. An archive written as a
    /// stream leaves the sizes out of the local header and puts them in a
    /// descriptor after the data, so a walk from the front cannot always reach
    /// the record wanted; torch writes every entry that way. The central
    /// directory at the end of the archive has them all, and is read when the
    /// walk did not find the name. Bytes that have not arrived say `Pending`
    /// rather than answering out of a run of noughts.
    ///
    /// In bytes and counted from the front of the space, as [`Expr::SpacePos`]
    /// is, so it pairs with [`Anchor::Space`] and can be handed to
    /// [`Ty::at_space`].
    EntryOf { records: Arc<[String]>, name: Box<Expr> },
    /// The value at `field` in the first element of the earlier list `array`
    /// whose `key` holds `tag`. `Elem` reaches an element by where it is,
    /// which is no use when what an element is, is written in it: a ZIP local
    /// header keeps an entry's real 64-bit size in an extra field tagged 1,
    /// in a list the writer may order as it likes, put its own records in,
    /// and leave out entirely.
    ///
    /// Zero when nothing in the list is tagged that way, or when the element
    /// found has no such field, so `Or` can name what to do without one.
    ///
    /// The label is a number or a run of bytes, since a format that keeps its
    /// records in text labels them in text: a FITS card is found by the
    /// keyword written in its first eight bytes. See [`Tag`].
    ///
    /// The label may also be worked out rather than written down, and the list
    /// may be the one this field's own element sits in. See [`TaggedRef`].
    ///
    /// Held behind a pointer because of what it costs the rest: a tag is a
    /// 128-bit number or a vector, either of which would make every expression
    /// in every template as wide and as strictly aligned as this one variant.
    /// Two formats in ninety use it.
    Tagged(Arc<TaggedRef>),
    /// This expression, worked out in the record that placed the element it
    /// is asked from, rather than where it is asked.
    ///
    /// Every other expression looks backwards from the field asking, and the
    /// child of a [`Ty::Gather`] has nothing behind it that knows about it: a
    /// FITS heap array sits in the heap, and its count is in a descriptor in a
    /// row of the table before the heap, one of three hundred. The gather
    /// already walked to that descriptor to place the array, so this asks it
    /// again: `placer(count)` is the count in the descriptor this array's
    /// offset came from.
    ///
    /// Worked out as if it were that record's last field, the same frame the
    /// offset was worked out in, so anything the offset could name, this can.
    /// Asked from the nearest gathered element around the field; anywhere
    /// else there is no such record, and it fails.
    Placer(Box<Expr>),
    /// The numbers of one earlier array multiplied together: what a shape
    /// describes. A GGUF tensor says it is 2560 by 5120 and never says it is
    /// 13,107,200 numbers, and the room between one tensor and the next is not
    /// the answer either, since a small tensor is followed by padding.
    /// Reached the same way as `Elem`, but landing on an array rather than on
    /// a number: `tensors[i].dims` is
    /// `Product { array: "tensors", index: Idx, field: ["dims"] }`.
    Product { array: Arc<str>, index: Box<Expr>, field: Arc<[String]> },
    /// The numbers of an earlier array field, multiplied together. `Product`
    /// reaches into one element of a list of records; this one names an array
    /// that is a sibling of the field asking, which is how an older ggml file
    /// writes a tensor's shape: the record holds `ne` itself rather than a
    /// table of records to look in.
    ProductOf(Arc<str>),
    /// The numbers of an earlier array field, added up. `ProductOf` is what a
    /// shape needs; this is what a table of counts needs. A JPEG Huffman
    /// segment writes how many codes there are of each of the sixteen
    /// lengths, and then that many symbols, without ever writing the total.
    SumOf(Arc<str>),
    /// The largest number in an earlier array. Tracker modules keep their
    /// pattern count implicitly as the greatest entry in the order table.
    MaxOf(Arc<str>),
    /// How many bits are set in the bytes of an earlier field.
    ///
    /// A bit vector is how a format says which of a list of things has
    /// something, one bit each, and what comes after it is a table with one
    /// row per bit that was set. So the length of that table is a count of set
    /// bits and is written down nowhere: 7z says which of its files are empty
    /// in a bit vector and then writes an entry for each of them, and the same
    /// shape decides how many of its digests are present.
    ///
    /// Unlike [`Expr::SumOf`], which adds up an array's children, this reads
    /// the field's own bytes. A bit vector has no children to add: it is a run
    /// of bytes whose bits are the values, and nothing else in the IR can look
    /// at them.
    ///
    /// Counted over the field's own bits, so a vector of five items in one
    /// byte counts five and not eight, and the padding a format leaves at the
    /// end of the last byte cannot inflate the answer.
    PopCount(Arc<str>),
    /// Whether the field the inner expression lands on holds exactly these
    /// bytes, length and all: 1 when it does and 0 when it does not.
    ///
    /// A field of up to sixteen bytes already reads as one big-endian number,
    /// and comparing it with a number says the same thing. Past sixteen there
    /// is no number to compare. A DICOM file says which transfer syntax the
    /// rest of it is in by writing `1.2.840.10008.1.2.1` and a nought, twenty
    /// bytes, and how every element after it is read turns on those bytes
    /// being that.
    ///
    /// A field the file did not write holds none of these bytes, so the answer
    /// there is 0 rather than a failure: a DICOM element with its value left
    /// out is not the one naming the transfer syntax.
    ///
    /// The inner expression lands on a field the way [`Expr::StartOf`]'s does:
    /// a name, a path, an element of a list, or a search.
    BytesEq { field: Box<Expr>, bytes: Vec<u8> },
    /// An answer worked out by running the container, for the one shape no
    /// other expression here reaches: a field whose type is decided by
    /// something the format only says by being executed.
    ///
    /// A pickle is the case that needed it. The bytes of a numpy array sit in
    /// a `BINBYTES` like any other byte string, and what says they are 24
    /// little-endian floats is that the opcode before them pushed a shape, the
    /// one before that pushed a dtype, and a `BUILD` several opcodes later
    /// hands all of it to `numpy._core.multiarray._reconstruct`. Those are
    /// stack relationships. No path, no index and no tag reaches them, because
    /// the thing that relates them is a machine and not a layout.
    ///
    /// So the container is run, once, and the answers kept beside the memo the
    /// way a parsed JSON header is. See [`Deduce`] for what may be asked and
    /// `formats::pickle::machine` for who answers.
    Deduced(Deduce),
    /// The next `bits` bits, read without consuming them. A field can then
    /// exist only when the byte at its own start says it does.
    ///
    /// A peek says which way round it reads, the same as a field does, and
    /// with `Little` on a peek narrower than a byte meaning the same thing it
    /// means on a field: the bits at the bottom of the byte rather than the
    /// top. See [`Endian`].
    Peek { bits: u32, endian: Endian },
    /// `bits` bits read `skip` bits further on, without consuming anything.
    /// `Peek` looks at the field's own first byte, which is no use when what
    /// decides the shape of a record is written after the fields it decides:
    /// an LHA header says at offset 20 which of three layouts the twenty
    /// bytes before it were written in. Looking past the end of the container
    /// is an error, the same as `Peek`, so a record too short to hold the
    /// byte says so rather than guessing at it.
    ///
    /// How far to look is itself an expression, and a negative distance counts
    /// back from the end of the container rather than forward from here. That
    /// is what reaches a signature written at the end of a file: a TGA 2.0 is
    /// told from a TGA by the last eight bytes of one, wherever in the file the
    /// asking is done.
    PeekAt { skip: Box<Expr>, bits: u32, endian: Endian },
    /// How far it is from here to the next occurrence of `lead` that is not
    /// followed by one of `unless`, in bytes, or to the end of the container
    /// when there is none.
    ///
    /// This is what a stream of compressed data with no length on it needs.
    /// A JPEG writes its entropy-coded bits with no count anywhere: they run
    /// until the next marker, and a marker is 0xff and a byte that is not
    /// zero. Zero is how the encoder writes an 0xff that is data rather than a
    /// marker, so the escape and the terminator are the same byte and only the
    /// one after it tells them apart. `unless` is that set.
    ///
    /// `lead` is a sequence rather than a byte, because the thing that ends a
    /// stream is not always one. An H.264 Annex B start code is `00 00 01`,
    /// and the byte after it is the NAL header rather than an escape, so such
    /// a marker leaves `unless` empty. An empty `unless` is also what says
    /// that nothing has to follow the lead for it to count: with a set to
    /// check against, a lead at the very end of the container is a lead
    /// nothing has told apart from an escape and so is not a marker, and
    /// without one there is nothing to tell apart.
    ///
    /// The distance stops before the lead, so the marker belongs to whatever
    /// is declared next rather than to the stream. A container that ends
    /// without one, which is a file cut off in the middle, measures to its end
    /// rather than failing: the bytes are still there to look at, and refusing
    /// to place them would hide the very thing that went wrong.
    ToMarker { lead: Vec<u8>, unless: Vec<u8> },
    /// How far it is from here to where `needle` is written next, in bytes, or
    /// to the end of the container when it is not written again. With `last`,
    /// to the last place it is written rather than the first.
    ///
    /// `ToMarker` measures to a single byte, which is what a stream ending at
    /// a marker needs. A format that writes its structure in words needs more
    /// than one byte to look for: a PDF object ends at `endobj`, and the
    /// pointer to the table that places every one of them is written after the
    /// word `startxref`, at the end of a file that may have several of them
    /// and means the last.
    ///
    /// The distance stops before the needle, so the word belongs to whatever
    /// is declared next rather than to the run before it.
    Find { needle: Vec<u8>, last: bool },
    /// How far it is from here to where a needle made partly of the file's
    /// own text is written next, in bytes, or to the end of the container
    /// when it is not written again: the bytes `before`, then the text `text`
    /// reaches, then the bytes `after`. See [`FindText`].
    ///
    /// `Find` looks for a word the template fixes. A format that names its
    /// own terminator in the file needs to look for a word the file fixes. A
    /// MIME message says in its `Content-Type` header what line separates its
    /// parts, `boundary="b1_9f3c"`, and the parts end where `--b1_9f3c` is
    /// written next at the start of a line. No template can name those bytes,
    /// since each message picks its own.
    ///
    /// The text is read the way text is read anywhere else (see
    /// [`Expr::StartOf`] for what it may land on), and turned into the bytes
    /// searched for as UTF-8. A text that reaches nothing, or reaches an
    /// empty field, is a needle nobody wrote, and the search measures to the
    /// end of its container as a search that found nothing does.
    ///
    /// Behind a pointer for the reason [`Expr::Tagged`] is: two runs of bytes
    /// and an expression held in place would widen every expression there is.
    FindText(Arc<FindText>),
    /// How far the run of bytes starting here goes, in bytes: while each byte
    /// is one of `chars`, or with `negate`, while each byte is not one of
    /// them. Zero when the first byte already fails the test, and the whole
    /// of the container when none of them does.
    ///
    /// `ToMarker` and `Find` measure to a thing that is written; this
    /// measures a class of bytes, which is what every format that writes its
    /// structure as text needs. An RTF control word is a run of letters and
    /// ends at the first byte that is not one, and what that byte is the
    /// format never says: a digit, a space, a backslash, a brace or the text
    /// itself. Naming the terminator is naming a set of a hundred, and naming
    /// the letters is naming twenty-six.
    ///
    /// The run stops before the byte that ends it, so that byte belongs to
    /// whatever is declared next rather than to the run.
    Run { chars: Vec<u8>, negate: bool },
    /// The bytes from here to where a stream packed with `codec` ends, as the
    /// decoder finds it: a deflate stream's last block says it is the last,
    /// and nothing short of decoding the stream says which block that is.
    ///
    /// What sizes a compressed run the format wrote no length for and did not
    /// put last: a gzip of several members is one stream and trailer after
    /// another, and the second member starts where the first stream stopped.
    /// Only a codec whose streams end themselves can answer; see
    /// [`crate::codec::stream_len`]. Zero when the stream will not decode, or
    /// comes to more than a stream may, so that `.or(...)` can say what the
    /// run measures as then, the way a length that is not written down is
    /// given a fallback everywhere else.
    ///
    /// Costs a decode of the stream, whose output is thrown away; a run that
    /// is then opened is decoded again. Measured from where the expression
    /// stands to the end of its container, so it belongs in the size of a
    /// `Sized` wrapped round the run and nowhere else.
    StreamLen(crate::codec::Codec),
    /// The value of field `name` in the element before this one, in the nearest
    /// enclosing list. Zero for the first element, and for anything not in a
    /// list. This is what a format carrying state between elements needs.
    Prev(Arc<str>),
    /// The value at `field` in the nearest earlier element that has one,
    /// searching backwards through the enclosing list and then outwards
    /// through the lists that one sits in. `Prev` asks only the element just
    /// before, which is no use when what a chunk means was settled by a chunk
    /// further back: a WAVE `data` chunk is samples of whatever width `fmt `
    /// declared, however many chunks sit in between, and one sample is two
    /// lists further in again. Zero when nothing earlier has it, so `Or` can
    /// name what to do without one.
    ///
    /// A list whose elements have a [`StructDef::continued_at`] is searched
    /// whole, later elements and the blocks it goes on in included, and the
    /// search ends there.
    Sibling(Arc<[String]>),
    /// The value at `field`, a path that starts at a field declared before
    /// this one in the same structure (or in one it sits inside) and then goes
    /// down into it. `Ref` names a field beside this one and stops there,
    /// which is no use when what has to be read is one level in: an HDF5
    /// attribute writes its own datatype inside itself, and how wide one of
    /// its elements is, is a field of that.
    Within(Arc<[String]>),
    /// The first of the two that is not zero. Pairs with `Prev` to say "this
    /// one, or the last one that had one".
    Or(Box<Expr>, Box<Expr>),
    Add(Box<Expr>, Box<Expr>),
    Sub(Box<Expr>, Box<Expr>),
    Mul(Box<Expr>, Box<Expr>),
    Div(Box<Expr>, Box<Expr>),
    /// What is left over after dividing, taking the sign of the *divisor*:
    /// `-5 % 3` is 1, not -2.
    ///
    /// Which of the two rules this is decides answers, so it is written down
    /// rather than left to whatever the machine does. This is Python's and
    /// Ruby's rule, and Kaitai Struct's, which says outright that its `%` is
    /// a modulo and not a remainder. C's `%` and Rust's are the other rule,
    /// and the two disagree for every negative dividend.
    ///
    /// Dividing by zero fails, as [`Expr::Div`] does.
    ///
    /// The same answer can be written as the quotient multiplied back out and
    /// taken away, which is how three templates here say it. That reads as
    /// arithmetic nobody meant, and a panel showing the working shows the
    /// idiom rather than the question.
    Mod(Box<Expr>, Box<Expr>),
    /// One when the first is less than the second, and zero otherwise.
    ///
    /// There is no `if` here and this is not one. It is a number like any
    /// other, and what makes it useful is `Or`, which takes its right side
    /// only when its left side is zero: `a.less_than(b).or(c)` answers `c`
    /// while `a` is the larger, and stops at 1 once `a` is smaller. That is
    /// how a template asks a question it cannot afford to ask twice, such as
    /// looking ahead twenty bytes when fewer than twenty are left.
    ///
    /// Check which way round it is written. A guard of that shape says "if
    /// there is not room, the answer is 1 and do not ask `c`", and swapping
    /// the two sides makes it say the opposite without failing: `c` is then
    /// read in exactly the cases it was put there to avoid, and what comes
    /// back is whatever was at an offset nothing checked.
    Less(Box<Expr>, Box<Expr>),
    /// One when the two are the same number, and zero otherwise. The four
    /// below are the rest of the set: not equal, at most, greater than, at
    /// least.
    ///
    /// Each answers one or zero, as [`Expr::Less`] does, so a comparison is a
    /// number like any other and can be multiplied by, added to or switched
    /// on. [`Expr::equals`] says the same thing as a pair of `Less`
    /// comparisons and six terms, which is how a template asked before these
    /// existed; it stays as it is, so that the templates using it keep the
    /// working they already show.
    Eq(Box<Expr>, Box<Expr>),
    Ne(Box<Expr>, Box<Expr>),
    Le(Box<Expr>, Box<Expr>),
    Gt(Box<Expr>, Box<Expr>),
    Ge(Box<Expr>, Box<Expr>),
    /// One when both sides are nonzero, and zero otherwise. Nonzero is true
    /// and zero is false, which is what the comparisons above answer.
    ///
    /// The right side is not worked out at all when the left is zero, so a
    /// guard may stand in front of the thing it guards: `4 <= remaining and
    /// header.flags == 3` is what a record with an optional trailer needs,
    /// and reading past the end to find out is exactly what the guard was
    /// written to stop.
    Both(Box<Expr>, Box<Expr>),
    /// One when either side is nonzero, and zero otherwise. The right side is
    /// left alone when the left is nonzero, for the reason [`Expr::Both`]'s
    /// is.
    ///
    /// Not the same operator as [`Expr::Or`], and both are here because a
    /// template has to be able to say which it meant. `Or` answers a *value*:
    /// the left side, or the right side when the left comes to zero, which is
    /// how a format says "this length, or the last record that had one". This
    /// answers a *truth*: one or zero, whatever the sides hold. For
    /// `flags or 4` with `flags` at 12, one of them is 12 and the other is 1.
    Either(Box<Expr>, Box<Expr>),
    /// One when what is under it is zero, and zero when it is nonzero. The
    /// other half of the boolean set.
    Not(Box<Expr>),
    /// `then` when `when` is nonzero, `otherwise` when it is zero.
    ///
    /// Only the branch taken is worked out, so the other may be something
    /// that cannot be read here at all: a field of a record that is only
    /// present in the other case, an element of a list that may be empty. A
    /// question that fails in the branch nobody took is not a failure, and
    /// that is the point rather than a convenience.
    ///
    /// [`Expr::Less`] and [`Expr::Or`] together nearly say this and get one
    /// case wrong: `Or` takes its right side whenever the left comes to zero,
    /// so a `then` that is legitimately zero falls through to the answer for
    /// the other branch.
    Cond { when: Box<Expr>, then: Box<Expr>, otherwise: Box<Expr> },
    /// This shifted left by that many bits.
    ///
    /// A format that stores a shift count rather than a size needs it: a
    /// 16-bit Windows executable writes where a segment starts in units of
    /// however many bytes the header's alignment count says, so the offset in
    /// the table is only an offset once it has been shifted.
    Shl(Box<Expr>, Box<Expr>),
    /// This shifted right by that many bits, with no sign extension: the bits
    /// shifted off the bottom are gone and nothing is brought in at the top.
    ///
    /// The other half of reaching a field packed inside a number. `Bit` reads
    /// one bit and `Shl` puts it back where it belongs, which is how a run of
    /// packed differences was written before this existed: a five-bit field
    /// cost five `Bit`s, five `Shl`s and four `Add`s, and the expression a
    /// reader was shown was thirty terms long for a fact as simple as "bits 24
    /// to 20". Shifting the whole number down and masking it says that in one
    /// line. See [`Expr::bit_field`].
    Shr(Box<Expr>, Box<Expr>),
    /// The two numbers' bits, anded together. What a mask is.
    ///
    /// Negative numbers are anded as the two's complement they are, so a mask
    /// of -1 leaves a number alone. Nothing in the IR writes one, but a field
    /// read as signed can hold one, and quietly answering something else would
    /// be worse than answering the arithmetic.
    And(Box<Expr>, Box<Expr>),
    /// The two numbers' bits, ored together: what setting a flag is.
    ///
    /// Not [`Expr::Or`], which answers a *value* (the left side, or the right
    /// when the left comes to zero), and not [`Expr::Either`], which answers a
    /// *truth*. All three are here because a template has to be able to say
    /// which of the three it meant, and for `flags` at 12 and a right side of
    /// 4 the three answer 12, 12 and 1. The name says which this is.
    BitOr(Box<Expr>, Box<Expr>),
    /// The bits set in one of the two and not in both. What a format that
    /// scrambles a word against a key does, and what a parity word over a run
    /// of records is.
    BitXor(Box<Expr>, Box<Expr>),
    /// Every bit of a number flipped.
    ///
    /// Counted over the whole 128-bit number, as the arithmetic here is, and
    /// not over the width of whatever field the number was read from: `~0` is
    /// -1 and `~1` is -2. A format that means the complement within a 32-bit
    /// word says so by masking, `~x & 0xffffffff`, and a template that leaves
    /// the mask off is asking for the number this answers. The alternative was
    /// to carry a width on the operator, which would be a width no file wrote
    /// and one more thing for every reader of the expression to check.
    BitNot(Box<Expr>),
    /// The smaller of the two, and the larger of the two.
    ///
    /// What a length that must not run past the end of the file needs.
    /// `Min(claimed, Remaining)` is the file cut off mid-transmission: the
    /// last space packet of a capture says how long it is and the recording
    /// stopped eight bytes short, and an MS-DOS header counts pages a library
    /// never wrote. Reading what is there is the answer in both cases, and
    /// refusing to place it would hide the very thing that went wrong.
    ///
    /// Written by hand this is a comparison multiplied by each side and added
    /// back together, which three templates did before this existed. `Max`
    /// is the other end of the same clamp: a program's entry point is inside
    /// the program or the program is not what it said it was.
    Min(Box<Expr>, Box<Expr>),
    Max(Box<Expr>, Box<Expr>),
    /// How many bytes of padding follow a run of `n` bytes, to bring what
    /// comes after it back onto a boundary of `align`.
    ///
    /// Every format that aligns anything needs this, and there is no
    /// remainder operator to write it with: a device tree pads a node's name
    /// to four bytes, a cpio archive pads its names and its files to four,
    /// and a systemd journal pads every object to eight. Written by hand it
    /// is `n` less the whole fours in it, four less that, and the same
    /// subtraction again to take back off the four that a run already ending
    /// on a boundary would otherwise be padded by. Three formats wrote that
    /// out before it became this.
    PadTo { n: Box<Expr>, align: u32 },
    /// The first divided by the second, rounded up rather than down.
    ///
    /// How many pieces of a fixed size it takes to cover a length: an HDF5
    /// dataset of 10 rows in chunks of 4 has 3 chunks along that dimension,
    /// and `(a + b - 1) / b` says the same thing in a form a reader has to
    /// decode. Both sides are expected to be positive; a negative one rounds
    /// towards positive infinity, the same as the arithmetic does.
    DivCeil(Box<Expr>, Box<Expr>),
    /// The base-2 logarithm of a positive number, rounded down: the position
    /// of its highest set bit.
    ///
    /// A format that doubles something as it grows writes the size it starts
    /// at and the size it stops at, and how many doublings lie between is
    /// this. An HDF5 fractal heap's rows of direct blocks and an extensible
    /// array's data blocks are both counted that way, and the count is never
    /// written in the file.
    ///
    /// Zero or a negative number has no logarithm and fails rather than
    /// answering with something a file did not say.
    Log2(Box<Expr>),
    /// A number with a fraction, as the template writes it: `0.5`.
    ///
    /// Every other expression here is a whole number, and that is the right
    /// answer for nearly everything a template asks: a length, a count, an
    /// address, which case a switch takes. It is the wrong answer for what a
    /// stored number is worth. A NIfTI voxel is `scl_slope * stored +
    /// scl_inter` with a slope of 0.0754, a FITS column is `TZEROn + TSCALn *
    /// stored` with a scale of 2.5, and a GRIB value is a float plus an
    /// integer times a power of two, over a power of ten.
    ///
    /// So a real is worked out only where a field says its value is one: in a
    /// [`Ty::ComputedReal`], which reads its expression as reals from the top.
    /// Anywhere a whole number is wanted it fails, with a sentence saying so,
    /// rather than being rounded quietly into a size nobody wrote; a real
    /// reaches a whole number through [`Expr::Trunc`] and nowhere else.
    Real(f64),
    /// The real number a run of text spells, `2.0E+01` and Fortran's `1.0D-3`
    /// included, which is how a FITS card writes a scale.
    ///
    /// The expression inside has to land on a field, the way text is found
    /// anywhere else (see [`Expr::StartOf`]). Nothing found reads as 0, the way
    /// a search for a label answers when no record carries it, so `Or` can say
    /// what to do without one: a column with no `TSCALn` card is scaled by
    /// one. Text that is there and is not a number fails.
    ///
    /// Explicit rather than a second reading every text field gets, because a
    /// short text field already has one: its bytes as a big-endian number,
    /// which is what lets a switch key on `IHDR`.
    RealText(Box<Expr>),
    /// A number written into words, as text: `page {}` with the number where
    /// `{}` is. What a list says its elements are called when the file
    /// numbers them differently from the list: SQLite's page run starts at
    /// page 2, so element 15 is `page 17`, and the element is labelled
    /// `[15] page 17`. See [`Field::elem_name_from`].
    ///
    /// The number is written the way a record's line writes one into its
    /// word pattern: grouped, with the unit made singular for one, when
    /// words follow `{}` (`{} channels` reads `1 channel`), and as bare
    /// digits when nothing does, since `page 1234` names a page rather than
    /// counting anything. A pattern with no `{}` puts the number after it.
    ///
    /// Explicit because arithmetic has no text: a sum read where text is
    /// wanted fails, and this is the one way a template says it means the
    /// digits. Asked for as a number it fails too, the way
    /// [`Expr::RealText`] does, rather than answering with the number
    /// inside: that number is `value`, and a template wanting it should ask
    /// for it there instead of for the words around it.
    Words { pattern: Arc<str>, value: Box<Expr> },
    /// The text the expression inside reaches, in lower case and with the
    /// blanks at either end taken off: what a word is compared as where case
    /// does not matter.
    ///
    /// A [`Ty::Match`] compares text exactly, which is right for a format
    /// that spells its words one way. MIME spells none of them one way: a
    /// header says `multipart/mixed`, `Multipart/Mixed` or `MULTIPART/MIXED`,
    /// and `Content-Transfer-Encoding: base64` is sometimes written with a
    /// space after the word. Matching `lower(...)` against cases written in
    /// lower case takes all of them.
    ///
    /// ASCII letters only, since every word a format compares this way is
    /// ASCII. Text in the only sense: asked for as a number it fails, as
    /// [`Expr::Words`] does.
    Lower(Box<Expr>),
    /// The text the expression inside reaches, with `prefix` in front of it.
    /// Empty when that text is empty. Text only; asked for as a number it
    /// fails.
    ///
    /// For a record whose label contains another field's text. A Parquet
    /// catalog from the Rubin Observatory gives the shape of the arrays in the
    /// column `cov` in the key-value pair `lsst::arrow::shape::cov`, and the
    /// column's name is a field of its own.
    Prefixed { prefix: Arc<str>, text: Box<Expr> },
    /// The text of one field of each element of a list, joined with `sep`
    /// between them: `visit.id` from a list holding `visit` and `id`. Text
    /// only; asked for as a number it fails.
    ///
    /// A Parquet column chunk names its column only as the column's path in
    /// the schema, a list of names from the top-level column down, and a
    /// chunk named by the first of them alone reads as `[0] visit` for every
    /// column under `visit`. Elements whose field reads as no text are left
    /// out, and at most [`Expr::JOIN_MAX`] elements are read.
    Join { list: Box<Expr>, field: Arc<[String]>, sep: Arc<str> },
    /// Two to an integer power, which is as often negative as not: a GRIB
    /// value's binary scale factor is -5 as readily as 5. A real, and not a
    /// shift, since two to the minus five is a fraction. In a whole number it
    /// is the shift it would be, and fails for a power that is negative or
    /// past what 128 bits hold.
    Pow2(Box<Expr>),
    /// Ten to an integer power, for a decimal scale factor. Exact up to ten
    /// to the twenty-second, which is as far as a double holds every power of
    /// ten; past that the answer is the nearest double to it.
    Pow10(Box<Expr>),
    /// The whole part of a real, rounded towards nought: the one way a real
    /// enters a size, a count or an address.
    ///
    /// A NIfTI-1 header says where its voxels start in a float, because the
    /// Analyze header it grew from had a float there, and `trunc(vox_offset)`
    /// is the byte they start at. Not a number, infinity, and anything past
    /// what 128 bits hold fail rather than answering with a place nobody
    /// wrote.
    Trunc(Box<Expr>),
    /// One bit of a number, as one or zero.
    ///
    /// What a switch needs to key on a flag. A section of a program says it
    /// holds code by setting one bit of a word whose other bits say whether
    /// it can be written to and how it is aligned, and matching the whole word
    /// would mean listing every combination a linker happens to write.
    Bit(Box<Expr>, u32),
}

/// Which element of a labelled list to read, and what to read from it. The
/// body of [`Expr::Tagged`], kept out of the enum so that its 128-bit tag does
/// not set the width of every expression there is.
#[derive(Debug, Clone, PartialEq)]
pub struct TaggedRef {
    /// The list to look in, by the name of an earlier field. `None` means the
    /// list this field's own element sits in, and only the elements before it.
    ///
    /// A named list is the ordinary case: a ZIP entry's extra fields are a
    /// list declared beside the field asking. `None` is for the format that
    /// writes its records and the records that describe them in one run: a GWF
    /// file is a stream of structures, and what kind each one is, is written in
    /// an `FrSH` structure earlier in the same stream. There is no field to
    /// name there, because the list is the one the asking element is in, and a
    /// name reaches only fields declared *before* the field asking.
    ///
    /// Earlier elements only, and that is not a limitation to work around: a
    /// search over later ones would have to place them, and placing them is
    /// what is asking. Every format that writes a table of definitions writes
    /// it before what it defines, for the same reason.
    pub array: Option<Expr>,
    /// The path to the field of an element that holds its label.
    pub key: Arc<[String]>,
    /// The label to look for.
    pub tag: Tag,
    /// The path to the field to read, in the element that has it.
    pub field: Arc<[String]>,
}

/// What an element of a labelled list is labelled with. Most formats number
/// their records, and a number is what `Tag::Int` matches. A format that keeps
/// its records in text does not: a FITS header is eighty-column lines whose
/// first eight bytes are the keyword, and `NAXIS1` is a label written out
/// rather than a value counted up to. Reading those eight bytes as a number
/// would answer with 0x4e41584953312020, which is a number no file wrote and
/// nobody could check the template against.
#[derive(Debug, Clone, PartialEq)]
pub enum Tag {
    Int(i128),
    /// The raw bytes of the key field, compared as they are written. A key of
    /// a fixed width is padded, and the padding is part of what is compared,
    /// the same as it is for [`Until::FieldBytes`].
    Bytes(Vec<u8>),
    /// A label worked out where the question is asked, rather than one written
    /// into the template. `Int` finds the record a format fixed the number of;
    /// this finds the record *this* record points at, which is what a format
    /// that numbers its own types needs: a GWF structure carries a class byte,
    /// and which class that is, is written in an earlier structure whose class
    /// number is that byte.
    ///
    /// Worked out once, before the search, and compared as a number. A key
    /// written in text is matched by [`Tag::ComputedText`].
    Computed(Arc<Expr>),
    /// The same, for a list labelled in text: the label is whatever text the
    /// expression reaches, rather than bytes written into the template.
    ///
    /// A format that keeps its records in text and points at them from
    /// elsewhere in text needs it. `Bytes` finds the card a template names;
    /// this finds the card *this* record names, which is what a header saying
    /// `EXTNAME = 'SCI'` and a table elsewhere saying which extension it
    /// belongs to is doing.
    ///
    /// Compared as text and not as bytes, which is the difference that makes
    /// it work at all: a key field of a fixed width is padded, and the padding
    /// is part of what `Bytes` compares but no part of what the field reads
    /// as. So both sides are read through the same text primitive and the
    /// answers compared, and a template does not have to know how wide the key
    /// field of the format it is searching happens to be.
    ComputedText(Arc<Expr>),
    /// Text the template fixed, compared the way [`Tag::ComputedText`] is: as
    /// the text the key field reads as, with the blanks at its end taken off.
    /// Also what a computed text label becomes once it is worked out, at the
    /// start of a search. See `tag_now`.
    ///
    /// `Bytes` cannot find a key that is not written at a fixed width. A FITS
    /// `HIERARCH` card writes its keyword after that word and up to an `=`
    /// wherever the writer put it, so `ARCHIVE_ID_PSF` is followed by one
    /// blank in one card and by none in the next. See [`Expr::tagged_text`].
    Text(String),
    /// Text the template fixed, compared as [`Tag::Text`] is but without
    /// regard to the case of ASCII letters: written here in lower case.
    ///
    /// What a format whose names are case-insensitive needs. RFC 5322 says a
    /// header field's name is, and `Content-type:` is as common in mail as
    /// `Content-Type:`; a MIME parameter's name is too, so `Boundary=` is the
    /// same parameter as `boundary=`.
    ///
    /// Read from the front of the list every time rather than through the
    /// index a search by exact text keeps, so the two never answer from each
    /// other's notes. The lists that are searched this way are a message's
    /// header and its parameters, a few dozen elements at most.
    TextAnyCase(String),
}

/// The needle of [`Expr::FindText`]: bytes the template fixes on either side
/// of text the file holds.
#[derive(Debug, Clone, PartialEq)]
pub struct FindText {
    /// Written before the text: `\n--` in front of a MIME boundary, which is
    /// what says the boundary starts a line.
    pub before: Vec<u8>,
    /// What reaches the text, the way an expression reaches text anywhere.
    pub text: Expr,
    /// Written after it: the `--` that makes a boundary line the last one.
    pub after: Vec<u8>,
}

impl Expr {
    pub fn lit(v: impl Into<i128>) -> Expr {
        Expr::Lit(v.into())
    }
    pub fn field(name: &str) -> Expr {
        Expr::Ref(name.into())
    }
    /// The byte size of an earlier field.
    pub fn size_of(name: &str) -> Expr {
        Expr::SizeOf(name.into())
    }
    /// The bit size of an earlier field, for a format that packs them tighter
    /// than a byte.
    pub fn bits_of(name: &str) -> Expr {
        Expr::BitsOf(name.into())
    }
    /// Where the field this expression names begins, counted from the nearest
    /// origin around the field asking, so that it reads as an address of this
    /// format. See [`Expr::StartOf`].
    pub fn start_of(e: Expr) -> Expr {
        Expr::StartOf(Box::new(e))
    }
    /// How many bytes the field this expression names holds, or 0 when it is
    /// not there to read. See [`Expr::BytesIn`].
    pub fn bytes_in(e: Expr) -> Expr {
        Expr::BytesIn(Box::new(e))
    }
    /// This element's index in the nearest enclosing list.
    pub fn idx() -> Expr {
        Expr::Idx
    }
    /// Element `index` of the earlier array field `array`.
    pub fn elem(array: &str, index: Expr) -> Expr {
        Expr::Elem { array: array.into(), index: Box::new(index), field: Arc::from(Vec::new()) }
    }
    /// Field `field` of element `index` of the earlier array `array`, for an
    /// array whose elements are structures rather than numbers.
    pub fn elem_field(array: &str, index: Expr, field: &[&str]) -> Expr {
        Expr::Elem {
            array: array.into(),
            index: Box::new(index),
            field: field.iter().map(|s| s.to_string()).collect(),
        }
    }
    /// Where the data of the archive entry named by `name` begins, in the
    /// list of records at `records`. See [`Expr::EntryOf`].
    pub fn entry_of(records: &[&str], name: Expr) -> Expr {
        Expr::EntryOf { records: records.iter().map(|s| s.to_string()).collect(), name: Box::new(name) }
    }
    /// Element `index` of a list reached by a path down into an earlier field,
    /// and `field` inside that element. See [`Expr::ElemWithin`].
    pub fn elem_within(path: &[&str], index: Expr, field: &[&str]) -> Expr {
        Expr::ElemWithin {
            path: path.iter().map(|s| s.to_string()).collect(),
            index: Box::new(index),
            field: field.iter().map(|s| s.to_string()).collect(),
        }
    }
    /// `path[key]`, where `path` lands on a JSON object keyed by numbers, and
    /// `field` inside that member. See [`Expr::JsonMember`].
    pub fn json_member(path: &[&str], key: Expr, field: &[&str]) -> Expr {
        Expr::JsonMember {
            path: path.iter().map(|s| s.to_string()).collect::<Vec<_>>().into(),
            key: Box::new(key),
            field: field.iter().map(|s| s.to_string()).collect::<Vec<_>>().into(),
        }
    }
    /// Field `field` of the first element of `array` whose `key` holds `tag`.
    pub fn tagged(array: &str, key: &[&str], tag: i128, field: &[&str]) -> Expr {
        Expr::tagged_by(Some(array), key, Tag::Int(tag), field)
    }
    /// Search a collection reached by another field reference, including a
    /// tagged lookup. Thrift structs nest unordered lists of numbered fields;
    /// the list to search need not itself have a fixed field name.
    pub fn tagged_in(array: Expr, key: &[&str], tag: i128, field: &[&str]) -> Expr {
        Expr::Tagged(Arc::new(TaggedRef {
            array: Some(array),
            key: key.iter().map(|s| s.to_string()).collect(),
            tag: Tag::Int(tag),
            field: field.iter().map(|s| s.to_string()).collect(),
        }))
    }
    /// The same, for a label this record works out rather than one the format
    /// fixed, over a list reached by an expression rather than by a name.
    ///
    /// What an HDF5 variable-length element needs. The note it leaves behind
    /// says which global heap collection holds its bytes and which object of
    /// that collection they are, and both are numbers in the note: the list to
    /// search is reached through the address, and the label to look for is the
    /// index written beside it. Neither is a name the template could fix.
    pub fn tagged_in_by(array: Expr, key: &[&str], tag: Expr, field: &[&str]) -> Expr {
        Expr::Tagged(Arc::new(TaggedRef {
            array: Some(array),
            key: key.iter().map(|s| s.to_string()).collect(),
            tag: Tag::Computed(Arc::new(tag)),
            field: field.iter().map(|s| s.to_string()).collect(),
        }))
    }
    /// The same, for a list whose elements are labelled in text: `field` of the
    /// first element of `array` whose `key` holds exactly these bytes.
    pub fn tagged_bytes(array: &str, key: &[&str], tag: &[u8], field: &[&str]) -> Expr {
        Expr::tagged_by(Some(array), key, Tag::Bytes(tag.to_vec()), field)
    }
    /// The same, comparing the text `key` reads as rather than the bytes it
    /// is written in: `field` of the first element of `array` whose `key`
    /// reads as `tag`, blanks at the end aside. See [`Tag::Text`].
    pub fn tagged_text(array: &str, key: &[&str], tag: &str, field: &[&str]) -> Expr {
        Expr::tagged_by(Some(array), key, Tag::Text(tag.to_string()), field)
    }
    /// The same, with the list reached by an expression: `field` of the first
    /// element of the list `array` lands on whose `key` reads as `tag`.
    pub fn tagged_text_in(array: Expr, key: &[&str], tag: &str, field: &[&str]) -> Expr {
        Expr::tagged_from(array, key, Tag::Text(tag.to_string()), field)
    }
    /// The same, with the list reached by an expression and the label
    /// compared without regard to case: `field` of the first element of the
    /// list `array` lands on whose `key` reads as `tag` in any case. See
    /// [`Tag::TextAnyCase`].
    pub fn tagged_text_any_case(array: Expr, key: &[&str], tag: &str, field: &[&str]) -> Expr {
        Expr::Tagged(Arc::new(TaggedRef {
            array: Some(array),
            key: key.iter().map(|s| s.to_string()).collect(),
            tag: Tag::TextAnyCase(tag.to_ascii_lowercase()),
            field: field.iter().map(|s| s.to_string()).collect(),
        }))
    }
    /// The same, for a label this record works out rather than one the format
    /// fixed: `field` of the first element of `array` whose `key` holds
    /// whatever `tag` comes to here. See [`Tag::Computed`].
    pub fn tagged_by_expr(array: &str, key: &[&str], tag: Expr, field: &[&str]) -> Expr {
        Expr::tagged_by(Some(array), key, Tag::Computed(Arc::new(tag)), field)
    }
    /// The same again, searching the list this element is in rather than a
    /// list named beside it, and only the elements before this one: `field` of
    /// the nearest earlier element whose `key` holds whatever `tag` comes to.
    ///
    /// This is the one that reaches a sibling inside the same `Repeat`, which
    /// no name can: a name reaches fields declared before the field asking,
    /// and the elements of a list are not fields. A GWF structure finds the
    /// `FrSH` that named its class this way. See [`TaggedRef::array`].
    pub fn sibling_tagged(key: &[&str], tag: Expr, field: &[&str]) -> Expr {
        Expr::tagged_by(None, key, Tag::Computed(Arc::new(tag)), field)
    }
    /// The same for a list labelled in text, where the label is text found
    /// somewhere else in the file rather than bytes the template fixed:
    /// `field` of the first element of `array` whose `key` reads as whatever
    /// text `tag` reaches. See [`Tag::ComputedText`].
    pub fn tagged_by_text(array: &str, key: &[&str], tag: Expr, field: &[&str]) -> Expr {
        Expr::tagged_by(Some(array), key, Tag::ComputedText(Arc::new(tag)), field)
    }
    /// The same, with the list reached by an expression as well as the text.
    pub fn tagged_by_text_in(array: Expr, key: &[&str], tag: Expr, field: &[&str]) -> Expr {
        Expr::tagged_from(array, key, Tag::ComputedText(Arc::new(tag)), field)
    }
    /// The same again over the elements before this one, for a stream that
    /// labels its own records in text.
    pub fn sibling_tagged_text(key: &[&str], tag: Expr, field: &[&str]) -> Expr {
        Expr::tagged_by(None, key, Tag::ComputedText(Arc::new(tag)), field)
    }
    fn tagged_from(array: Expr, key: &[&str], tag: Tag, field: &[&str]) -> Expr {
        Expr::Tagged(Arc::new(TaggedRef {
            array: Some(array),
            key: key.iter().map(|s| s.to_string()).collect(),
            tag,
            field: field.iter().map(|s| s.to_string()).collect(),
        }))
    }
    fn tagged_by(array: Option<&str>, key: &[&str], tag: Tag, field: &[&str]) -> Expr {
        Expr::Tagged(Arc::new(TaggedRef {
            array: array.map(Expr::field),
            key: key.iter().map(|s| s.to_string()).collect(),
            tag,
            field: field.iter().map(|s| s.to_string()).collect(),
        }))
    }
    /// `e`, worked out in the record whose offset placed this element of a
    /// gather. See [`Expr::Placer`].
    pub fn placer(e: Expr) -> Expr {
        Expr::Placer(Box::new(e))
    }
    /// The numbers of the array at `field` inside `array[index]`, multiplied
    /// together.
    pub fn product(array: &str, index: Expr, field: &[&str]) -> Expr {
        Expr::Product {
            array: array.into(),
            index: Box::new(index),
            field: field.iter().map(|s| s.to_string()).collect(),
        }
    }
    /// The numbers of the earlier array field `name`, multiplied together.
    pub fn product_of(name: &str) -> Expr {
        Expr::ProductOf(name.into())
    }
    /// The numbers of the earlier array field `name`, added up.
    pub fn sum_of(name: &str) -> Expr {
        Expr::SumOf(name.into())
    }
    /// The largest number in the earlier array field `name`, or zero when it
    /// is empty.
    pub fn max_of(name: &str) -> Expr {
        Expr::MaxOf(name.into())
    }
    /// How many bits are set in the earlier field `name`. See
    /// [`Expr::PopCount`].
    pub fn pop_count(name: &str) -> Expr {
        Expr::PopCount(name.into())
    }
    /// Whether the field `field` lands on holds exactly `bytes`. See
    /// [`Expr::BytesEq`].
    pub fn bytes_eq(field: Expr, bytes: &[u8]) -> Expr {
        Expr::BytesEq { field: Box::new(field), bytes: bytes.to_vec() }
    }
    /// How many elements the earlier list field `name` holds. See
    /// [`Expr::LenOf`].
    pub fn len_of(name: &str) -> Expr {
        Expr::LenOf(name.into())
    }
    /// The next `bits` bits without consuming them, read the given way round.
    pub fn deduced(what: Deduce) -> Expr {
        Expr::Deduced(what)
    }

    pub fn peek(bits: u32, endian: Endian) -> Expr {
        Expr::Peek { bits, endian }
    }
    /// `bits` bits, `skip` bits further on, without consuming them. A negative
    /// `skip` counts back from the end of the container.
    pub fn peek_at(skip: Expr, bits: u32, endian: Endian) -> Expr {
        Expr::PeekAt { skip: Box::new(skip), bits, endian }
    }
    /// Whether the `len` bytes at `at` in the space can be read. See
    /// [`Expr::Readable`].
    pub fn readable(at: Expr, len: Expr) -> Expr {
        Expr::Readable { at: Box::new(at), len: Box::new(len) }
    }
    /// The bytes from here to the next `lead` byte not followed by one of
    /// `unless`, or to the end of the container if there is none.
    pub fn to_marker(lead: u8, unless: &[u8]) -> Expr {
        Expr::ToMarker { lead: vec![lead], unless: unless.to_vec() }
    }
    /// The same, for a marker that is more than one byte: an H.264 Annex B
    /// start code is `00 00 01`. See [`Expr::ToMarker`].
    pub fn to_marker_seq(lead: &[u8], unless: &[u8]) -> Expr {
        Expr::ToMarker { lead: lead.to_vec(), unless: unless.to_vec() }
    }
    /// How far the run of bytes from here that are all in `chars` goes. See
    /// [`Expr::Run`].
    pub fn run(chars: &[u8]) -> Expr {
        Expr::Run { chars: chars.to_vec(), negate: false }
    }
    /// The same, for a run of bytes that are none of `chars`: what a text run
    /// ending at the next byte the format has a meaning for measures as.
    pub fn run_except(chars: &[u8]) -> Expr {
        Expr::Run { chars: chars.to_vec(), negate: true }
    }
    /// The bytes from here to where a stream packed with `codec` ends, or
    /// zero when it will not decode. See [`Expr::StreamLen`].
    pub fn stream_len(codec: crate::codec::Codec) -> Expr {
        Expr::StreamLen(codec)
    }
    /// The bytes from here to the next place `needle` is written, or to the
    /// end of the container when there is none.
    pub fn to_bytes(needle: &[u8]) -> Expr {
        Expr::Find { needle: needle.to_vec(), last: false }
    }
    /// The same, to the last place it is written rather than the first.
    pub fn to_last_bytes(needle: &[u8]) -> Expr {
        Expr::Find { needle: needle.to_vec(), last: true }
    }
    /// The bytes from here to the next place `before`, the text `text`
    /// reaches and `after` are written one after another, or to the end of
    /// the container when they are not. See [`Expr::FindText`].
    pub fn to_text(before: &[u8], text: Expr, after: &[u8]) -> Expr {
        Expr::FindText(Arc::new(FindText { before: before.to_vec(), text, after: after.to_vec() }))
    }
    /// The text `text` reaches with `prefix` in front. See [`Expr::Prefixed`].
    pub fn prefixed(prefix: &str, text: Expr) -> Expr {
        Expr::Prefixed { prefix: prefix.into(), text: Box::new(text) }
    }
    /// The text `e` reaches, in lower case and trimmed. See [`Expr::Lower`].
    pub fn lower(e: Expr) -> Expr {
        Expr::Lower(Box::new(e))
    }
    /// The text of `field` in each element of `list`, joined with `sep`. See
    /// [`Expr::Join`].
    pub fn join(list: Expr, field: &[&str], sep: &str) -> Expr {
        Expr::Join { list: Box::new(list), field: field.iter().map(|s| s.to_string()).collect(), sep: sep.into() }
    }
    /// The most elements an [`Expr::Join`] reads. A name longer than this is
    /// not one a reader takes in on a row.
    pub const JOIN_MAX: u64 = 64;
    /// Field `name` of the previous element of the enclosing list.
    pub fn prev(name: &str) -> Expr {
        Expr::Prev(name.into())
    }
    /// The value at `field` in the nearest earlier element of the enclosing
    /// list that has one, e.g. `sibling(&["body", "bits_per_sample"])`.
    pub fn sibling(field: &[&str]) -> Expr {
        Expr::Sibling(field.iter().map(|s| s.to_string()).collect())
    }
    /// A field declared before this one, and a path down into it, e.g.
    /// `within(&["datatype", "size"])`.
    pub fn within(field: &[&str]) -> Expr {
        Expr::Within(field.iter().map(|s| s.to_string()).collect())
    }
    /// This, or `rhs` when this is zero.
    pub fn or(self, rhs: Expr) -> Expr {
        Expr::Or(Box::new(self), Box::new(rhs))
    }
    pub fn add(self, rhs: Expr) -> Expr {
        Expr::Add(Box::new(self), Box::new(rhs))
    }
    pub fn sub(self, rhs: Expr) -> Expr {
        Expr::Sub(Box::new(self), Box::new(rhs))
    }
    pub fn mul(self, rhs: Expr) -> Expr {
        Expr::Mul(Box::new(self), Box::new(rhs))
    }
    pub fn div(self, rhs: Expr) -> Expr {
        Expr::Div(Box::new(self), Box::new(rhs))
    }
    /// This divided by `rhs`, rounded up.
    pub fn div_ceil(self, rhs: Expr) -> Expr {
        Expr::DivCeil(Box::new(self), Box::new(rhs))
    }
    /// What is left of this after taking out whole `rhs`es, with the sign of
    /// `rhs`. See [`Expr::Mod`].
    pub fn modulo(self, rhs: Expr) -> Expr {
        Expr::Mod(Box::new(self), Box::new(rhs))
    }
    /// One when the two are the same number, and zero otherwise. See
    /// [`Expr::Eq`], and [`Expr::equals`] for the older spelling this does not
    /// replace.
    pub fn equal_to(self, rhs: Expr) -> Expr {
        Expr::Eq(Box::new(self), Box::new(rhs))
    }
    /// One when the two are different numbers, and zero otherwise.
    pub fn not_equal(self, rhs: Expr) -> Expr {
        Expr::Ne(Box::new(self), Box::new(rhs))
    }
    /// One when this is `rhs` or less, and zero otherwise. Not
    /// [`Expr::at_most`], which answers one of the two numbers rather than
    /// whether it is the smaller.
    pub fn less_or_equal(self, rhs: Expr) -> Expr {
        Expr::Le(Box::new(self), Box::new(rhs))
    }
    /// One when this is more than `rhs`, and zero otherwise.
    pub fn greater_than(self, rhs: Expr) -> Expr {
        Expr::Gt(Box::new(self), Box::new(rhs))
    }
    /// One when this is `rhs` or more, and zero otherwise. Not
    /// [`Expr::at_least`], which answers one of the two numbers.
    pub fn greater_or_equal(self, rhs: Expr) -> Expr {
        Expr::Ge(Box::new(self), Box::new(rhs))
    }
    /// One when both this and `rhs` are nonzero. `rhs` is left alone when this
    /// is zero. See [`Expr::Both`].
    pub fn both(self, rhs: Expr) -> Expr {
        Expr::Both(Box::new(self), Box::new(rhs))
    }
    /// One when either this or `rhs` is nonzero. `rhs` is left alone when this
    /// is nonzero. Not [`Expr::or`], which answers a value; see
    /// [`Expr::Either`].
    pub fn either(self, rhs: Expr) -> Expr {
        Expr::Either(Box::new(self), Box::new(rhs))
    }
    /// One when this is zero, and zero when it is not.
    pub fn negate(self) -> Expr {
        Expr::Not(Box::new(self))
    }
    /// `then` when `when` is nonzero, `otherwise` when it is zero, and only
    /// the one taken is worked out. See [`Expr::Cond`].
    pub fn cond(when: Expr, then: Expr, otherwise: Expr) -> Expr {
        Expr::Cond { when: Box::new(when), then: Box::new(then), otherwise: Box::new(otherwise) }
    }
    /// The base-2 logarithm of this, rounded down.
    pub fn log2(self) -> Expr {
        Expr::Log2(Box::new(self))
    }
    /// A number with a fraction. See [`Expr::Real`].
    pub fn real(v: f64) -> Expr {
        Expr::Real(v)
    }
    /// The real number the text `e` lands on spells. See [`Expr::RealText`].
    pub fn real_text(e: Expr) -> Expr {
        Expr::RealText(Box::new(e))
    }
    /// The number `value` written into `pattern` at `{}`, as text:
    /// `words("page {}", idx().add(lit(2)))`. See [`Expr::Words`].
    pub fn words(pattern: &str, value: Expr) -> Expr {
        Expr::Words { pattern: pattern.into(), value: Box::new(value) }
    }
    /// Two to the power `e`. See [`Expr::Pow2`].
    pub fn pow2(e: Expr) -> Expr {
        Expr::Pow2(Box::new(e))
    }
    /// Ten to the power `e`. See [`Expr::Pow10`].
    pub fn pow10(e: Expr) -> Expr {
        Expr::Pow10(Box::new(e))
    }
    /// The whole part of the real `e`. See [`Expr::Trunc`].
    pub fn trunc(e: Expr) -> Expr {
        Expr::Trunc(Box::new(e))
    }
    /// One when this is less than `rhs`, and zero otherwise.
    /// This shifted left by `rhs` bits.
    pub fn shl(self, rhs: Expr) -> Expr {
        Expr::Shl(Box::new(self), Box::new(rhs))
    }
    /// This shifted right by `rhs` bits, bringing in nothing at the top.
    pub fn shr(self, rhs: Expr) -> Expr {
        Expr::Shr(Box::new(self), Box::new(rhs))
    }
    /// This and `rhs`, bit by bit.
    pub fn and(self, rhs: Expr) -> Expr {
        Expr::And(Box::new(self), Box::new(rhs))
    }
    /// This or `rhs`, bit by bit. Not [`Expr::or`], which answers a value, nor
    /// [`Expr::either`], which answers a truth. See [`Expr::BitOr`].
    pub fn bit_or(self, rhs: Expr) -> Expr {
        Expr::BitOr(Box::new(self), Box::new(rhs))
    }
    /// The bits set in one of the two and not in both.
    pub fn bit_xor(self, rhs: Expr) -> Expr {
        Expr::BitXor(Box::new(self), Box::new(rhs))
    }
    /// Every bit of this one flipped. See [`Expr::BitNot`] for how wide that
    /// is, which is not the width of the field it came from.
    pub fn bit_not(self) -> Expr {
        Expr::BitNot(Box::new(self))
    }
    /// A run of `width` bits of `src`, the topmost of them bit `top_bit`,
    /// counting from the least significant, read as an unsigned number.
    ///
    /// This is how a format that packs several numbers into one word is read.
    /// A Steim2 word holds five six-bit differences, and the second of them is
    /// `bit_field(word, 23, 6)`: shift the run down to the bottom and keep the
    /// bits of it. `top_bit` rather than a bottom bit, because that is the end
    /// the specifications count from and the end a reader checks against the
    /// hex.
    ///
    /// A width of zero is no bits and comes to nothing.
    pub fn bit_field(src: Expr, top_bit: u32, width: u32) -> Expr {
        if width == 0 {
            return Expr::lit(0);
        }
        let low = i128::from(top_bit) - i128::from(width) + 1;
        let mask = (1i128 << width) - 1;
        src.shr(Expr::Lit(low.max(0))).and(Expr::Lit(mask))
    }
    /// The same run of bits read as two's complement: the unsigned value less
    /// twice the weight of its top bit, which is what a sign bit is worth.
    pub fn signed_bit_field(src: Expr, top_bit: u32, width: u32) -> Expr {
        if width == 0 {
            return Expr::lit(0);
        }
        let sign = Expr::bit_field(src.clone(), top_bit, 1).shl(Expr::lit(i128::from(width)));
        Expr::bit_field(src, top_bit, width).sub(sign)
    }
    /// Bit `n` of this, counting from the least significant.
    pub fn bit(self, n: u32) -> Expr {
        Expr::Bit(Box::new(self), n)
    }
    pub fn less_than(self, rhs: Expr) -> Expr {
        Expr::Less(Box::new(self), Box::new(rhs))
    }
    /// One when the two are the same number, zero otherwise.
    ///
    /// There is no equality in [`Expr`] and this does not add one: it is the
    /// pair of comparisons that says the same thing, neither below nor above,
    /// which is how a template asks the question today with six terms written
    /// by hand. What wanted it in one term is [`Check::when`], where a guard
    /// naming a compression method is the difference between a check that means
    /// something and one that calls every valid file broken.
    pub fn equals(self, rhs: Expr) -> Expr {
        Expr::lit(1).sub(self.clone().less_than(rhs.clone())).sub(rhs.less_than(self))
    }
    /// This, or `rhs` when `rhs` is the smaller: what a length that must not
    /// run past the end of its container is written as.
    pub fn at_most(self, rhs: Expr) -> Expr {
        Expr::Min(Box::new(self), Box::new(rhs))
    }
    /// This, or `rhs` when `rhs` is the larger.
    pub fn at_least(self, rhs: Expr) -> Expr {
        Expr::Max(Box::new(self), Box::new(rhs))
    }
    /// The padding after a run of `self` bytes, to the next multiple of
    /// `align`. Nothing at all when the run already ended on one.
    pub fn pad_to(self, align: u32) -> Expr {
        Expr::PadTo { n: Box::new(self), align }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Until {
    /// Repeat until the enclosing size limit (or end of file) is reached.
    End,
    /// Repeat until an element whose field `field` has the given raw bytes
    /// (that element is included).
    FieldBytes { field: String, bytes: Vec<u8> },
    /// Repeat until an element whose field `field` reads as `value` (that
    /// element is included).
    ///
    /// `FieldBytes` compares what is written, which is what a format ending
    /// its list with a known byte string needs and what a field of no bytes
    /// cannot answer. A zstd block says it is the last one in the low bit of a
    /// three-byte header packed from that bit up, so the flag is worked out
    /// from the header rather than read, and there are no bytes of its own to
    /// compare.
    FieldValue { field: String, value: i128 },
    /// Repeat until an element for which this expression comes to something
    /// other than zero (that element is included).
    ///
    /// The two above compare one field against one fixed thing, which is what
    /// most formats end a run with. The rest do not: a run may end at the
    /// element whose length is zero, at the one whose index reaches a count
    /// held elsewhere, or at the last one that fits in what is left. None of
    /// those is a field against a literal.
    ///
    /// Worked out inside the element, as if it were that element's last field:
    /// [`Expr::Ref`] names the element's own fields (and, climbing out, the
    /// structures the list sits in, as a name anywhere else does),
    /// [`Expr::Idx`] is this element's index in the run, and
    /// [`Expr::Remaining`] is what is left of the *list's* container once this
    /// element has been read, which is what "stop at the last one that fits"
    /// asks about.
    ///
    /// Stops at the end of the container as well, exactly as [`Until::End`]
    /// does. A file cut off before the element that would have ended the run
    /// still has the elements it wrote, and refusing to place them would hide
    /// the very thing that went wrong.
    Cond(Expr),
    /// Carry on while this expression comes to something other than zero,
    /// asked *before* each element rather than after it. The element it
    /// answers zero for is not read at all, so a run may hold nothing.
    ///
    /// [`Until::Cond`] is the other way round: it reads an element and then
    /// asks the element whether the run is over, so the element that ends the
    /// run is part of it. Both shapes exist in the formats. A list of records
    /// each carrying an end marker is the first; a list that stops when the
    /// bytes ahead of it stop looking like a record is this one, and reading
    /// the element to find out would be reading whatever came after the list.
    ///
    /// Asked in the *list's* own scope, as if it were a field standing where
    /// the next element would start: [`Expr::Ref`] names the list's siblings
    /// and climbs out through the structures the list sits in, the same as a
    /// name anywhere else does, and reaches nothing inside the element, which
    /// has not been read. [`Expr::Idx`] is the index of the element about to
    /// be read, so a run of `n` stops at `Idx < n`. [`Expr::Pos`],
    /// [`Expr::SpacePos`] and [`Expr::Remaining`] are measured where that
    /// element would begin, which is what "while there is still room for one"
    /// asks about.
    ///
    /// Stops at the end of the container as well, exactly as [`Until::End`]
    /// does.
    While(Expr),
}

/// What a format knows about the values inside a JSON field, laid over the
/// text once it is parsed.
///
/// JSON has no fixed layout, so a template cannot declare its fields the way
/// it declares a structure: the keys are whatever the file wrote. What a
/// template can say is what a key it recognises means, and that is this. Each
/// schema covers one value, names the type it should be shown as, and says
/// what the values inside it are.
///
/// A key nobody named is still read, still placed, and still shown; it just
/// keeps the generic type its shape gives it, unless `rest` says otherwise.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct JsonSchema {
    /// What the type column says for this value, in place of the generic
    /// `string` or `object` its shape would give it.
    pub type_name: Option<String>,
    /// What the members named here are, by key.
    pub members: Vec<(String, Arc<JsonSchema>)>,
    /// What a member not named above is. This is how a table whose keys the
    /// file chooses is described: a theme's `overrides` holds colours whatever
    /// the tokens it names are called.
    pub rest: Option<Arc<JsonSchema>>,
    /// What the characters of a string are read as, when the string is a
    /// format of its own. A Proxmark3 dump writes each block of a card's memory
    /// as a string of hex digits, and the bytes those digits spell are what the
    /// block holds. The string keeps its row and stays text that can be edited;
    /// the reading is its one child, laid over the characters between the
    /// quotes. Nothing for a value that is not a string.
    pub reading: Option<Ty>,
    /// Whether the text may have `//` and `/* */` comments in it, which JSON
    /// does not allow. Looked at on the schema of the whole text only. The
    /// text is parsed as JSON first, and again with comments allowed when that
    /// fails. A comment has no node: its bytes are in the member it comes
    /// after.
    pub comments: bool,
}

impl JsonSchema {
    /// A schema that only renames the type: a leaf, such as one colour.
    pub fn named(type_name: &str) -> JsonSchema {
        JsonSchema { type_name: Some(type_name.to_string()), ..JsonSchema::default() }
    }
    /// A schema for an object: what it is called, and what its members are.
    pub fn object(type_name: Option<&str>, members: Vec<(&str, JsonSchema)>) -> JsonSchema {
        JsonSchema {
            type_name: type_name.map(str::to_string),
            members: members.into_iter().map(|(k, s)| (k.to_string(), Arc::new(s))).collect(),
            rest: None,
            reading: None,
            comments: false,
        }
    }
    /// The same, with every member the file wrote for itself reading as `rest`.
    pub fn table(type_name: &str, rest: JsonSchema) -> JsonSchema {
        JsonSchema {
            type_name: Some(type_name.to_string()),
            members: Vec::new(),
            rest: Some(Arc::new(rest)),
            reading: None,
            comments: false,
        }
    }
    /// A string of hex digits, two to a byte, read as `inner`: what a
    /// Proxmark3 dump writes a card's bytes as.
    pub fn hex(type_name: &str, inner: Ty) -> JsonSchema {
        JsonSchema::named(type_name).read_as(Ty::decoded(Expr::Remaining, crate::codec::Codec::Hex, inner))
    }
    /// [`JsonSchema::hex`], with `-` allowed in place of a digit that is not
    /// known: a block of a tag's memory that was read in part.
    pub fn hex_or_dash(type_name: &str, inner: Ty) -> JsonSchema {
        JsonSchema::named(type_name).read_as(Ty::decoded(Expr::Remaining, crate::codec::Codec::HexOrDash, inner))
    }
    /// The same schema, with its string read as `reading`. `reading` is placed
    /// over the characters between the quotes, so `Expr::Remaining` in it is
    /// how many of them there are.
    pub fn read_as(self, reading: Ty) -> JsonSchema {
        JsonSchema { reading: Some(reading), ..self }
    }
    /// The same schema, for a text that may have comments in it. See
    /// [`JsonSchema::comments`].
    pub fn with_comments(self) -> JsonSchema {
        JsonSchema { comments: true, ..self }
    }
    /// What a JSON node of this shape is read as: the schema's reading, for a
    /// string, and nothing for every other shape.
    pub fn reading_of(shape: json::Shape, schema: &Option<Arc<JsonSchema>>) -> Option<&Ty> {
        match shape {
            json::Shape::Text => schema.as_ref()?.reading.as_ref(),
            _ => None,
        }
    }
    /// Whether a JSON node of this shape holds nodes of its own. An object
    /// and an array hold their members; a string holds its reading when the
    /// template gives it one, and is a leaf otherwise. Asked everywhere a
    /// JSON node's children are counted, placed or walked, so that a string
    /// with a reading opens like the stream it is.
    pub fn holds(shape: json::Shape, schema: &Option<Arc<JsonSchema>>) -> bool {
        shape.composite() || JsonSchema::reading_of(shape, schema).is_some()
    }
    /// What the value called `key` inside this one is, if anything says.
    pub fn member(&self, key: &str) -> Option<Arc<JsonSchema>> {
        self.members
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, s)| s.clone())
            .or_else(|| self.rest.clone())
    }
}

/// Names for the individual bits of an integer field: a PE's `characteristics`
/// is eight independent answers packed into sixteen bits, and reading it as the
/// number 550 asks the reader to do the unpacking. Bits with no name still
/// exist and are still shown, because a set bit nobody named is exactly the
/// kind of thing worth noticing.
#[derive(Debug, PartialEq)]
pub struct FlagsDef {
    pub name: String,
    /// Bit number, counting from the least significant, and what it means.
    pub bits: Vec<(u32, String)>,
}

impl FlagsDef {
    pub fn label(&self, bit: u32) -> Option<&str> {
        self.bits.iter().find(|(b, _)| *b == bit).map(|(_, n)| n.as_str())
    }
}

/// Names for the values an integer field is expected to take: `color_type` 6
/// reads as "rgba". The underlying integer is untouched, so expressions and
/// switches still see the number, and a value with no name is still shown.
#[derive(Debug, Clone, PartialEq)]
pub struct EnumDef {
    pub name: String,
    pub cases: Vec<(i128, String)>,
    /// What one of the named values means, beyond its name, by value.
    ///
    /// Beside `cases` rather than a third element of it, so that every
    /// template that writes a list of (number, name) pairs goes on doing so
    /// and only the ones with prose to add say anything here. Values with no
    /// entry have no prose, which is nearly all of them; a value named in a
    /// span rather than in `cases` cannot have one, since there is no one
    /// value to hang it on.
    pub docs: Vec<(i128, Arc<str>)>,
    /// Names for whole runs of values, where a format stops naming them one at
    /// a time and starts counting. Tried after `cases`, in order.
    pub spans: Vec<EnumSpan>,
    /// Show the number in hex. True for sets people read in hex, such as wasm
    /// opcodes and value types.
    pub hex: bool,
}

/// A run of values that mean the same thing and differ only by a number: every
/// even value from 12 up is a SQLite blob, and how far up it is says how many
/// bytes long. `label` is written with `{n}` where that number goes.
#[derive(Debug, Clone, PartialEq)]
pub struct EnumSpan {
    pub from: i128,
    /// How far apart the values of the run are. One for a solid run, two for
    /// every other value, which is how a format fits two runs in one range.
    pub step: i128,
    pub label: String,
}

impl EnumSpan {
    /// How far into the run `v` is, or nothing if it is not in it.
    pub fn count(&self, v: i128) -> Option<i128> {
        if v < self.from || self.step <= 0 { return None; }
        let d = v - self.from;
        (d % self.step == 0).then_some(d / self.step)
    }
    pub fn label(&self, v: i128) -> Option<String> {
        self.count(v).map(|n| self.label.replace("{n}", &n.to_string()))
    }
}

impl EnumDef {
    pub fn label(&self, v: i128) -> Option<&str> {
        self.cases.iter().find(|(k, _)| *k == v).map(|(_, n)| n.as_str())
    }
    /// The name a value goes by, whether it is one of the named ones or one of
    /// a counted run.
    /// True for an enum that names no values and only says how its number
    /// is shown. See [`Ty::hex_number`].
    pub fn names_nothing(&self) -> bool {
        self.cases.is_empty() && self.spans.is_empty()
    }
    /// True for a [`Ty::hex_number`]: names nothing and is shown in hex.
    pub fn is_hex_number(&self) -> bool {
        self.hex && self.names_nothing()
    }
    pub fn name_of(&self, v: i128) -> Option<String> {
        self.label(v)
            .map(str::to_string)
            .or_else(|| self.spans.iter().find_map(|s| s.label(v)))
    }
    /// What the format says about the value `v`, beyond its name. Nothing for
    /// a value nobody wrote prose for. See [`EnumDef::docs`].
    pub fn doc_of(&self, v: i128) -> Option<&str> {
        self.docs.iter().find(|(k, _)| *k == v).map(|(_, d)| &**d)
    }
    pub fn value_of(&self, name: &str) -> Option<i128> {
        self.cases.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)).map(|(k, _)| *k)
    }
}

/// What the bytes of a text field mean. The last two are for formats that do
/// not say outright: one where the bytes announce themselves, one where nobody
/// knows and a guess is the honest answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Encoding {
    Utf8,
    Ascii,
    /// ISO 8859-1, where every byte is a character.
    Latin1,
    /// The DOS code page, which fills the high half with box drawing and accents.
    Cp437,
    /// The same page as a DOS screen drew it, where the bytes below 0x20 have
    /// a face, a note or an arrow instead of an effect. What a screen captured
    /// straight into a file is in, which is what Doom's sign-off lump is.
    /// @see crate::text::CodePage::Cp437Screen
    Cp437Screen,
    Utf16(Endian),
    /// A byte-order mark at the front decides; without one, `fallback`.
    Bom { fallback: Box<Encoding> },
    /// The format does not say. Read as UTF-8 if the bytes are valid UTF-8,
    /// otherwise Latin-1, and say which was used.
    Unknown,
    /// P8SCII, the character set a PICO-8 cart's text is written in. ASCII in
    /// the middle, and above 0x7f the glyphs a cart draws with and the two
    /// Japanese syllabaries. See [`crate::text::CodePage::P8scii`].
    P8scii,
    /// EBCDIC code page 037, where `C` is 0xC3 and a space is 0x40. What a
    /// SEG-Y file's textual headers are in when they are not ASCII. See
    /// [`crate::text::CodePage::Ebcdic037`].
    Ebcdic,
}

impl Encoding {
    /// Short name for the type column.
    pub fn short(&self) -> String {
        match self {
            Encoding::Utf8 => "utf8".into(),
            Encoding::Ascii => "ascii".into(),
            Encoding::Latin1 => "latin1".into(),
            Encoding::Cp437 => "cp437".into(),
            Encoding::Utf16(Endian::Little) => "utf16le".into(),
            Encoding::Utf16(Endian::Big) => "utf16be".into(),
            Encoding::Bom { .. } => "text bom".into(),
            Encoding::Unknown => "text?".into(),
            Encoding::P8scii => "p8scii".into(),
            Encoding::Cp437Screen => "cp437 screen".into(),
            Encoding::Ebcdic => "ebcdic".into(),
        }
    }
}

/// How far a text field runs. Formats disagree, so the template says which:
/// a fixed run of bytes, a fixed run whose tail is padding, or a run that ends
/// at a terminator byte.
#[derive(Debug, Clone, PartialEq)]
pub enum StrLen {
    /// Exactly this many bytes, all of them part of the value.
    Fixed(Expr),
    /// This many bytes, of which the value is everything before the first `pad`
    /// byte. Writing a shorter value pads the rest, so the field keeps its size.
    Padded { size: Expr, pad: u8 },
    /// Skips any leading bytes in `skip`, then runs to the first byte in
    /// `ends`, which belongs to the field. What a format separating its
    /// fields by whitespace needs, where `Terminated` can name only one byte
    /// and cannot be told to step over the run before the value: a netpbm
    /// header writes its numbers with a space, a tab or a newline between
    /// them, and any run of those, in whatever mixture.
    ///
    /// With `comment`, a run from the first byte to the second is stepped over
    /// too, wherever one appears among the separators. That is a comment in
    /// every format that writes its numbers as text: `#` to the end of the
    /// line in a netpbm file. Only in the run before the value, which is where
    /// anything that writes them puts them.
    ///
    /// The skipped bytes and the terminator are the format's business, not
    /// the value's, so neither is part of what the field reads as. Writing one
    /// would have to decide how much whitespace to put back, so these are
    /// read-only, as terminated fields are.
    Scan { skip: Vec<u8>, ends: Vec<u8>, comment: Option<(u8, u8)> },
    /// Runs to the first `end` byte, which belongs to the field. A C string.
    /// With `or_end`, a field with no terminator in it runs to the end of its
    /// container instead of failing, which is what a last line without a
    /// newline needs. Such a field is read-only: writing one would have to add
    /// the terminator, and that would change the size.
    Terminated { end: u8, or_end: bool },
}

impl StrLen {
    /// A token: any run of `skip` before it is stepped over, and the first
    /// `ends` byte after it belongs to the field. What every format that
    /// writes its values with white space between them needs.
    pub fn token(skip: &[u8], ends: &[u8]) -> StrLen {
        StrLen::Scan { skip: skip.to_vec(), ends: ends.to_vec(), comment: None }
    }
    /// The same, where a run from the first byte of `comment` to the second
    /// counts as separator too.
    pub fn token_past_comments(skip: &[u8], ends: &[u8], comment: (u8, u8)) -> StrLen {
        StrLen::Scan { skip: skip.to_vec(), ends: ends.to_vec(), comment: Some(comment) }
    }
}

/// How many elements of a [`Ty::Chain`] are followed before the walk gives up,
/// and how many children a [`Ty::Gather`] places.
///
/// Far past any real chain: the largest thing anyone keeps in one is a CDF's
/// variable records, and a file with a million of those is a file nobody wrote.
/// A chain longer than this is a file whose pointers are wrong in a way that
/// happens not to close a ring, and answering with the million elements that
/// were read beats not answering.
pub const CHAIN_CAP: usize = 1_000_000;

/// Where the offsets in a `PointerList` count from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    /// The start of the nearest `Sized` window around the list, which is the
    /// unit a format that keeps offsets inside itself counts from: a page of a
    /// database, a table of a font. Without one, the start of the file.
    Window,
    /// The start of the file.
    File,
    /// The start of the nearest [`Ty::Origin`] around the field, and the start
    /// of the file when there is none.
    ///
    /// What a format whose offsets count from the front of its own copy needs
    /// when that copy has windows inside it. `Window` asks the same question
    /// and answers it with the nearest `Sized`, which is right for a page of a
    /// database and wrong for an HDF5 file: a message body is sized, and an
    /// address written inside one still counts from the front of the file, not
    /// from the front of the message. Two meanings had been folded into one
    /// marker, and this is the other one.
    Origin,
    /// The start of the space the field is read in: the file for a field of
    /// the file, and the front of what a stream holds for a field inside one.
    ///
    /// `File` means the file wherever it is asked, which is what an RNTuple
    /// anchor inside a compressed record needs. Several files unpacked and
    /// joined into one stream need the other thing: a BP5 dataset read from a
    /// ZIP that compressed its files places each file at an offset in the
    /// joined stream, and a pointer from `md.0` into `data.0` is an offset in
    /// that stream too. No window or origin marks where the stream starts from
    /// inside a record that has its own, so this names it.
    Space,
    /// The list's own start, rounded up to a multiple of this many bytes.
    /// GGUF's tensor data starts at the end of the tensor table aligned to
    /// `general.alignment`, which is almost always 32; a file that sets it to
    /// something else places its tensors quietly wrong here, since nothing
    /// generic can read a metadata value by key.
    SelfAligned(u32),
}

/// One step of the walk a [`Ty::Gather`] takes to the records that place its
/// children.
///
/// A path in the IR elsewhere is a list of names, because it lands on one
/// field. This one lands on every record of a kind, wherever the template put
/// them, and the records a format keeps its offsets in are rarely one list
/// deep: a FITS table's heap arrays are named by descriptors inside the columns
/// inside every row, and a Parquet file's pages by column chunks inside the
/// row groups inside a list the footer tags with a number. So a step either
/// goes down one way or fans out, and the walk is every way through.
///
/// The first step is a [`Step::Field`], found the way [`Expr::Within`] finds
/// its first name: a field declared before the gather, in its own structure or
/// one it sits inside. Or it is a [`Step::Placer`], for a gather inside an
/// element another gather placed. Every step after it starts from wherever the
/// one before it landed.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Into the field of this name, stepping through an `At` the way a path
    /// does everywhere else: naming a field whose contents are elsewhere means
    /// the contents.
    Field(Arc<str>),
    /// The record that placed the gathered element this walk is inside, as
    /// [`Expr::Placer`] reads it. Only a first step.
    ///
    /// What a gather inside a gathered element needs. A Parquet row group is
    /// placed from its entry in the footer, and its column chunks are placed
    /// from the column chunk entries inside that same entry. Nothing declared
    /// in the row group's region leads back to the footer, and a walk from the
    /// footer's first field would reach every row group's column chunks, not
    /// this one's. The outer gather already knows which entry placed this
    /// element, so the walk starts there.
    Placer,
    /// The first element of the list here whose `key` holds `tag`, the same
    /// search [`Expr::Tagged`] makes. `shown` is what the step is called in a
    /// label, since `fields[id = 4]` is a question and `row_groups` is the
    /// answer a reader can find in the listing.
    Tagged { key: Arc<[String]>, tag: Tag, shown: Arc<str> },
    /// Every element of the list here, in order. Nothing when what is here is
    /// not a list, and nothing when its elements are plain numbers or bytes:
    /// a record is something with fields in it, and a column of a thousand
    /// floats has no field to read an offset from, so walking into it would be
    /// a thousand failures to find one.
    Each,
    /// These elements of the list here, by index, in this order, which need not
    /// be the list's own. An index past the end is passed over.
    ///
    /// What a template built from the file itself needs, when what it read
    /// says which records a walk goes to. A BP5 dataset in a ZIP is the files
    /// `md.idx`, `mmd.0`, `md.0` and `data.0`, wherever in the archive the writer
    /// put them, and a stream joined from those four is joined in that order
    /// whatever the archive's is. A template written by hand has no way to know
    /// the indices, so only a builder writes this.
    Elements(Arc<[usize]>),
    /// Every field of the structure here whose name is one of these, in the
    /// order the structure declares them. What a format that numbers its
    /// columns in their names needs: FITS calls them `col1` to `col32`, and
    /// any of them may hold descriptors.
    Fields(Arc<[String]>),
    /// Into the stream under the node here: the first compressed run or
    /// joined stream found by going down through its structures and the
    /// fields that point elsewhere, never into a list, landing on the run.
    ///
    /// A name will not do, because the formats a container borrows put their
    /// run at different names and depths: a zlib stream holds it as
    /// `compressed`, a zstd or xz stream as the one thing its `decoded` field
    /// points at, and ROOT's own lz4 block as `block`. A ROOT record is
    /// whichever of the four its block header names, so the walk to what came
    /// out of it has to say "the stream in here" and let the file answer.
    ///
    /// A [`Step::Field`] taken from a stream goes to what the stream holds
    /// first, the way a name always goes through a field that points
    /// elsewhere.
    Stream,
    /// Every field of this name anywhere under the node here, in the order a
    /// walk down through it meets them: into structures, into the elements of
    /// lists of records, through fields that point elsewhere and into what a
    /// stream holds, and never into a field it has landed on.
    ///
    /// What a structure that nests itself to a depth the file chooses needs. A
    /// ROOT tree's branches hold branches, as deep as the tree was split, and
    /// a `TBranchElement` holds its `TBranch` as a base class of its own, so the
    /// baskets of a split tree are at no one depth and under no one run of
    /// names. Every branch lists them in a field of the same name, and that is
    /// what this finds.
    ///
    /// A list of plain numbers is not walked into, and neither is a list whose
    /// children are placed elsewhere, since those are placed from records a
    /// walk like this one found.
    Deep(Arc<str>),
}

impl Step {
    pub fn field(name: &str) -> Step {
        Step::Field(name.into())
    }
    /// Start at the record that placed the gathered element around the walk.
    pub fn placer() -> Step {
        Step::Placer
    }
    /// The first element of the list here whose `key` holds the number `tag`,
    /// called `shown` in a label.
    pub fn tagged(key: &[&str], tag: i128, shown: &str) -> Step {
        Step::Tagged { key: key.iter().map(|s| s.to_string()).collect(), tag: Tag::Int(tag), shown: shown.into() }
    }
    pub fn each() -> Step {
        Step::Each
    }
    /// The elements at these indices, in this order. See [`Step::Elements`].
    pub fn elements(indices: &[usize]) -> Step {
        Step::Elements(indices.into())
    }
    pub fn fields(names: &[&str]) -> Step {
        Step::Fields(names.iter().map(|s| s.to_string()).collect())
    }
    /// The run under the node here. See [`Step::Stream`].
    pub fn stream() -> Step {
        Step::Stream
    }
    /// Every field called `name` at any depth under the node here. See
    /// [`Step::Deep`].
    pub fn deep(name: &str) -> Step {
        Step::Deep(name.into())
    }
}

/// One part of what a [`Ty::Schema`] is looked up by, worked out in the frame
/// the node is read in.
///
/// Parts rather than one expression, because what a format keys its
/// descriptions by is rarely one thing: a ROOT class is a name and a version,
/// and the name is text while the version is a number. A literal is here for
/// the key a builder already knows when it writes a type holding another: the
/// members of a `TBranch` are that class whatever the bytes say, and reading
/// the word out of the file again to find that out would be a read for
/// nothing.
#[derive(Debug, Clone, PartialEq)]
pub enum KeyPart {
    /// A number the expression comes to.
    Int(Expr),
    /// The text of the field the expression names, the way a
    /// [`Ty::Match`] reads its word.
    Text(Expr),
    /// Text the template fixed.
    TextLit(Arc<str>),
}

/// A key part once worked out. What a builder is handed and what a built type
/// is kept under.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum KeyValue {
    Int(i128),
    Text(Arc<str>),
}

impl KeyValue {
    pub fn as_int(&self) -> Option<i128> {
        match self {
            KeyValue::Int(v) => Some(*v),
            KeyValue::Text(_) => None,
        }
    }
    pub fn as_text(&self) -> Option<&str> {
        match self {
            KeyValue::Text(s) => Some(s),
            KeyValue::Int(_) => None,
        }
    }
}

/// What a [`SchemaBuilder`] made of one key: the type, and where in the file
/// the description it came from is.
///
/// The paths are what makes a built type something a reader can question. A
/// row typed `TBranch` because the file said so should be able to say which
/// record of the file said so, and each member should be able to say which
/// description of a member it was laid out from: `fBasketSeek` is eight bytes
/// a pointer because element 19 of `TBranch`'s description says `Long64_t*`.
#[derive(Debug, Clone, PartialEq)]
pub struct Built {
    pub ty: Ty,
    /// The description record the type was built from. `None` for a type the
    /// builder knows by heart and did not read from the file.
    pub from: Option<Vec<usize>>,
    /// For a structure, the description each field was laid out from, by the
    /// field's index. Shorter than the fields, or `None` in a slot, where a
    /// field is the builder's own rather than something a description wrote.
    pub members_from: Vec<Option<Vec<usize>>>,
}

impl Built {
    /// A type with nothing in the file behind it.
    pub fn by_heart(ty: Ty) -> Built {
        Built { ty, from: None, members_from: Vec::new() }
    }
}

/// The format's own Rust for a [`Ty::Schema`]: how a description read out of
/// the file becomes a type.
///
/// The builder reads nodes, not bytes. What a description says is already a
/// structure the template placed, with names and values, and reading it again
/// from bytes would be a second reading that could disagree with the first.
/// So the builder is handed the descriptions through [`crate::eval::Descriptions`],
/// which asks the evaluator, and the walk to them is taken only when the
/// builder first asks: a key the builder answers from what it knows by heart
/// costs nothing.
///
/// `Err` from the builder is a sentence the node fails with; `Pending` and
/// `Busy` from reading a description are passed up as they are anywhere else,
/// and the build is asked again.
pub trait SchemaBuilder: std::fmt::Debug + Send + Sync {
    fn build(&self, key: &[KeyValue], table: &mut dyn crate::eval::Descriptions) -> crate::eval::R<Built>;

    /// The key as a reader would say it, for the relations panel and for the
    /// refusal a description read with itself gets: `TTree v19` rather than
    /// `"TTree", 19`. The parts joined by commas when the format has no word.
    fn key_text(&self, key: &[KeyValue]) -> String {
        key.iter()
            .map(|k| match k {
                KeyValue::Int(v) => v.to_string(),
                KeyValue::Text(s) => s.to_string(),
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: Arc<str>,
    pub ty: Ty,
    /// What this field is, in the words of whoever wrote the format down.
    ///
    /// A name is all a template says about a field, and a name is four
    /// characters: `ihdr`, `e_shoff`, `bits_per_value`. The prose that goes
    /// with it lives in a specification the reader does not have open, and a
    /// format description that carries it is throwing it away at the point
    /// where a reader is looking straight at the field.
    ///
    /// Whatever the source says, unchanged and not reworded, so nothing here
    /// invents a meaning the format did not claim. A URL belongs on a line of
    /// its own at the end, which is where a Kaitai `doc-ref` goes.
    ///
    /// `Arc<str>` for the reason [`Expr::Ref`] is one: a type is cloned every
    /// time an element of a list is placed, and a paragraph per field copied
    /// per element is a copy per element of a paragraph nobody changed.
    pub doc: Option<Arc<str>>,
    /// Where this field's *displayed* name is written in the file, when the
    /// format writes it somewhere rather than fixing it.
    ///
    /// A structure's field names are settled when the template is built, and a
    /// format that names its own fields does not work that way: a FITS table's
    /// third column is called whatever the `TTYPE3` card says, and a template
    /// can only call it `col3`. [`StructDef::named_by`] answers the same
    /// question for a whole structure, by naming a field of it; this answers
    /// it for one field, by an expression that reaches text anywhere the file
    /// keeps it, which for FITS is a card found by keyword.
    ///
    /// The declared name stays the name: every expression, every path and
    /// every write still says `col3`, because a name read out of the file can
    /// change when the file is edited and a path that moves is no path at all.
    /// This decides one thing, what the row is labelled, and the label is the
    /// declared name and then the text: `col3 flux`.
    ///
    /// Nothing when the text cannot be read or comes to nothing, which leaves
    /// the field with the name it had.
    pub name_from: Option<Expr>,
    /// The same, for each *element* of this field, when the field is a list
    /// whose elements the file names.
    ///
    /// A list has no `Field` per element to hang [`Field::name_from`] on, and
    /// the formats that need this write one name per element somewhere else:
    /// an NPY with a structured dtype lists `('name', 'format')` pairs in its
    /// header and then writes each record as one value per pair, and a MATLAB
    /// structure writes its field names as a run of fixed-width text and then
    /// one element per field, in the same order. So the expression is worked
    /// out once per element, from that element, and [`Expr::Idx`] is where
    /// the element sits in this list: `[1]` reads its name from entry 1 of
    /// the header's list and is labelled `[1] y`.
    ///
    /// Kept apart from `name_from` rather than folded into it, for the reason
    /// [`Field::elem_check`] is: a list is a field too, and "what this field
    /// is called" and "what each of its elements is called" are two claims a
    /// template may want to make about one declaration.
    ///
    /// The same rules as `name_from`. The index stays the name, so a path, an
    /// expression and an edit all still say `[1]`; the label is the index and
    /// then the text; and an element whose text cannot be read, or reads as
    /// nothing, keeps the bare index.
    pub elem_name_from: Option<Expr>,
    /// What the file this field holds is called, when the field holds a whole
    /// file: a ZIP entry's data, what a gzip unpacks to. See [`HeldName`].
    ///
    /// Not [`Field::name_from`], which names the row. The row stays `data`;
    /// this names what is in it, the way a file manager would, so the stream
    /// can be recognised by its extension when its bytes alone do not say, and
    /// its tab can be called what the file is called.
    pub holds: Option<Arc<HeldName>>,
    /// True when this field is a second reading of bytes another field already
    /// describes, rather than bytes of its own.
    ///
    /// An ELF section header holds no name, only an offset into the section
    /// that holds every section's name, and it reads its own name from there
    /// with `at`. Those bytes belong to that section: they are counted there,
    /// they are drawn there, and a reader looking at them is looking at the
    /// name table. Counted here as well, one stretch of the file would be two
    /// stretches as far as any total is concerned, and "how much of this file
    /// is text" would answer more than the file is long.
    ///
    /// So a field marked this way is drawn and read like any other and
    /// accounted for nowhere: it is a view of somewhere else, and the somewhere
    /// else is where its bytes are counted. Use it only where the bytes are
    /// genuinely described twice; a field that reaches bytes nothing else
    /// covers is the only thing describing them and has to be counted.
    pub aside: bool,
    /// True when this field is a list that the Fields column shows field by
    /// field, however many small records it has.
    ///
    /// The column draws a long list of small records as one entry over all of
    /// their bytes. Some templates read the contents of those records again
    /// elsewhere, such as each HDF5 file in a ZIP, and one entry over the
    /// whole list would hide the fields of every one of them.
    pub unfolded: bool,
    /// What this field checks, when it is a checksum rather than a number the
    /// format uses for something. See [`Check`].
    ///
    /// A list because one field can hold whichever sum the file said it would.
    /// An xz block ends with a CRC-32, a CRC-64, a SHA-256 or nothing at all,
    /// and which of them is four bits in the stream header twelve bytes from
    /// the front of the file. The alternative was to say it in the type, by
    /// switching the field onto a structure per algorithm and hanging a check
    /// off each; that puts an algorithm nobody asked about into the field's
    /// name and a row in the listing where the file has a number.
    ///
    /// The first whose [`Check::when`] holds is the one taken, and one with no
    /// guard always holds, so a field with several writes a guard on each.
    /// They are alternatives, not a list of sums to take together: a field is
    /// one number, and it is compared against one algorithm's answer.
    pub checks: Vec<Check>,
    /// What the value in this field has to be, when the format's own
    /// description says. See [`Valid`].
    ///
    /// Declared on a list, it is the *elements* the constraint is about, not
    /// the list, for the reason [`Field::time`] is: a run of a million float
    /// samples has no `Field` per sample to hang it on, and "these samples are
    /// real numbers" is a claim about each of them.
    ///
    /// Behind an [`Arc`] for the reason [`Field::doc`] is: a type is cloned
    /// every time an element of a list is placed, and a set of six bounds
    /// copied per element is a copy per element of something nobody changed.
    pub valid: Option<Arc<Valid>>,
    /// Another field that repeats this one's bytes, when the format writes the
    /// same thing twice. See [`SameAs`].
    ///
    /// Not a constraint: a file where the two differ breaks no rule, and the
    /// field that differs is not marked as wrong. See `eval/copies.rs`.
    pub same_as: Option<Arc<SameAs>>,
    /// The moment this field holds, when the number in it is a time rather than
    /// a number the format counts with. See [`Time`].
    ///
    /// Declared on a list, it is the *elements* that hold moments, not the
    /// list: a region file's `timestamps` is an array of a thousand and
    /// twenty-four of them, and an array has no `Field` of its own to hang
    /// this on. So a declaration on a field whose type is a list applies to
    /// each element, and the list itself denotes nothing.
    pub time: Option<Time>,
    /// What each *element* of this field checks, when the field is a list of
    /// sums rather than one.
    ///
    /// Kept apart from [`Field::check`] rather than folded into it: a field
    /// holding a digest is itself a run of bytes, so "the check on this field"
    /// and "the check on each of this field's elements" are two different
    /// claims about the same declaration, and a template has to be able to
    /// make either. A 7z `kCRC` is the second: a sum per stream, and the one
    /// at index *i* is about the stream at index *i*.
    pub elem_check: Option<Check>,
    /// How this field reads as a table, when the format knows: how many of its
    /// elements make one row, what the columns are called, and what one row
    /// is. See [`TableShape`].
    ///
    /// `Arc` for the reason [`Field::doc`] is one: a type is cloned every time
    /// an element of a list is placed, and the shape is a handful of vectors
    /// nobody changes once the template is built.
    pub table: Option<Arc<TableShape>>,
}

/// The field another field's bytes are repeated in. See [`Field::same_as`].
#[derive(Debug, Clone, PartialEq)]
pub struct SameAs {
    /// The other field, by name: an [`Expr::Ref`], an [`Expr::Within`] or an
    /// [`Expr::JsonMember`]. Seen from the end of the structure this field is
    /// in, so it may be written after this one. When it is a JSON string the
    /// template reads as hex digits, its bytes are the ones the digits stand
    /// for. A file that does not have it has nothing to compare.
    pub field: Expr,
    /// Which of the other field's bytes are this field's, when they are not all
    /// of them. A MIFARE Ultralight keeps its 7-byte UID in two pieces with a
    /// check byte between, and the dump writes it as one value.
    pub part: Option<CopyPart>,
    /// Bits that this field usually has set where the other has them clear.
    pub usually_set: Option<UsuallySet>,
    /// Another field without which the other field's value is not the card's,
    /// the file's or whatever else this one describes.
    pub unless_empty: Option<UnlessEmpty>,
}

/// Bits that the field declaring a copy often has set when the other field has
/// them clear, in files with nothing wrong in them. A MIFARE Classic's SAK is
/// often written in its memory with the top bit set, and answered without it.
///
/// A difference in these bits alone, in that direction, is not marked. A view
/// of the field still shows it, with `why`.
#[derive(Debug, Clone, PartialEq)]
pub struct UsuallySet {
    /// As many bytes as the field has.
    pub bits: Vec<u8>,
    /// A sentence that says the difference is usual.
    pub why: Arc<str>,
}

/// A field that is empty when the writer had nothing to put in the other
/// field, and wrote a stand-in there. The two are then not compared.
#[derive(Debug, Clone, PartialEq)]
pub struct UnlessEmpty {
    /// Named the way [`SameAs::field`] is. One that is not in the file is not
    /// empty.
    pub field: Expr,
    /// A sentence that says why the two were not compared.
    pub why: Arc<str>,
}

/// Where in a longer value a field's bytes are repeated: from byte `at`, for as
/// many bytes as the field has, in a value that should have `of`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopyPart {
    pub at: u64,
    pub of: u64,
}

impl SameAs {
    /// The whole of the field that `field` names.
    pub fn whole(field: Expr) -> SameAs {
        SameAs { field, part: None, usually_set: None, unless_empty: None }
    }

    /// The bytes from `at` on of the field that `field` names, which should
    /// have `of` bytes.
    pub fn part(field: Expr, at: u64, of: u64) -> SameAs {
        SameAs { part: Some(CopyPart { at, of }), ..SameAs::whole(field) }
    }

    /// Take a difference in `bits` alone as usual. See [`UsuallySet`].
    pub fn usually_set(self, bits: &[u8], why: &str) -> SameAs {
        SameAs { usually_set: Some(UsuallySet { bits: bits.to_vec(), why: why.into() }), ..self }
    }

    /// Do not compare the two when `field` is empty. See [`UnlessEmpty`].
    pub fn unless_empty(self, field: Expr, why: &str) -> SameAs {
        SameAs { unless_empty: Some(UnlessEmpty { field, why: why.into() }), ..self }
    }
}

/// Where the name of a file held inside another file comes from. See
/// [`Field::holds`].
///
/// A Rubin alert from the alert archive is `<id>.avro.gz`, written by a gzip
/// that records no name, and the Avro inside is recognised only by its
/// extension: its first bytes are a zero and a schema number. Read as nameless
/// bytes it opens as text. The archive formats write the name down, gzip
/// sometimes and ZIP and tar always, and the rest of the time the outer file's
/// own name says it, less the compressor's suffix.
#[derive(Debug, Clone, PartialEq)]
pub struct HeldName {
    /// The text the file gives the contents: a gzip header's name, a ZIP
    /// entry's. Only the part after the last `/` or `\` is kept, since a path
    /// in an archive is where the file was, not what it is called.
    pub from: Option<Expr>,
    /// When `from` is read, if not always: a number, read as true when it is
    /// not zero, the way a [`Check::when`] is. When it is zero the name is
    /// made as if there were no `from`.
    ///
    /// A tar names every entry, but only a regular file's data is a file: a
    /// directory, a link or a pax header holds no file called what the entry
    /// is called. A gzip names what it packed in its first member's header,
    /// and when there are several members that name is often the first piece
    /// of a split file rather than the whole of what they unpack to.
    pub when: Option<Expr>,
    /// What to do when `from` reads as nothing, or there is no `from`: take
    /// the name of the document being read and replace the first of these
    /// suffixes it ends with, `.gz` with nothing, `.tgz` with `.tar`. Compared
    /// without regard to case. Used only for a stream that is the whole
    /// document's contents, since the document's name says what the document
    /// holds and nothing about a stream somewhere inside it.
    pub outer_minus: Arc<[(Arc<str>, Arc<str>)]>,
}

impl HeldName {
    /// A name read from the file, with no fallback.
    pub fn from(e: Expr) -> HeldName {
        HeldName { from: Some(e), when: None, outer_minus: Arc::from([]) }
    }

    /// A name read from the file, or else the document's name less one of
    /// `suffixes`.
    pub fn from_or_outer(e: Expr, suffixes: &[(&str, &str)]) -> HeldName {
        HeldName { from: Some(e), ..HeldName::outer(suffixes) }
    }

    /// The document's name less one of `suffixes`, for a format that writes
    /// no name of its own.
    pub fn outer(suffixes: &[(&str, &str)]) -> HeldName {
        HeldName { from: None, when: None, outer_minus: suffixes.iter().map(|&(s, w)| (Arc::from(s), Arc::from(w))).collect() }
    }

    /// The same, with `from` read only when `cond` is not zero. See
    /// [`HeldName::when`].
    pub fn when(self, cond: Expr) -> HeldName {
        HeldName { when: Some(cond), ..self }
    }
}

/// How a run of values reads as a table of rows and columns.
///
/// A list of samples is a run of numbers to the reader of bytes and a table to
/// anyone who wants to know what the file holds: two channels of sound, forty
/// four thousand rows a second. Nothing in the bytes says which, and no
/// heuristic can find it either, because a WAV's channel count is in a
/// different chunk and its rate is a field beside that one. The template knows
/// both, so the template says so, here, beside the field it is about.
///
/// Declared on the field holding the run rather than on the structure around
/// it, so that a format whose chunk bodies all share one type can still say
/// this about the one body that holds samples. See `formats::wav`.
///
/// Nothing here is a fact about the file until it is evaluated:
/// [`Evaluator::table_shape`](crate::eval::Evaluator::table_shape) reads the
/// expressions in the file being looked at and answers with numbers, and with
/// nothing where an expression names a field this file has not got.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableShape {
    /// Elements per row. None: one element is one row.
    pub columns: Option<Expr>,
    /// Column names, used when there are exactly this many columns.
    pub names: Vec<Arc<str>>,
    /// Units per column, parallel to `names`, as UCUM codes ("s", "Hz", "dB",
    /// "" for none). Shown in the header as `name (unit)`. A crate like `uom`
    /// could validate these later; for now they are strings the view shows.
    pub units: Vec<Arc<str>>,
    /// What to call a column when `names` does not fit: "channel" gives
    /// "channel 0", "channel 1", ..., numbered from 0 by the web app.
    pub column_word: Option<Arc<str>>,
    /// What each of `names` means, for a reader who does not know the
    /// format's shorthand: `pol 0 real` is "Polarisation [0] (of 2), real part".
    /// Parallel to `names`, or empty.
    pub titles: Vec<Arc<str>>,
    /// Columns that come in runs of equal length, one run per group: a
    /// filterbank with two IFs has every channel of the first IF and then
    /// every channel of the second. None: one run.
    pub groups: Option<ColumnGroups>,
    /// What one row is: "sample", "record".
    pub row_word: Option<Arc<str>>,
    /// Rows per second, when rows are spaced in time. Gives the time column.
    pub rate: Option<Expr>,
    /// Fields that describe the table, shown above it with links to where they
    /// are stored: sample rate, channels, bits per sample.
    pub facts: Vec<TableFact>,
    /// Where a row's cells are, when a row is not a run of values. None: the
    /// rows are `columns` values each, which is every table declared by a
    /// template.
    pub cells: Option<Cells>,
}

/// The groups a table's columns come in: how many, and what one is called.
/// With more than one, a column numbered by `column_word` is named by its
/// group as well: "IF 1 channel 4", both numbered from 0.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnGroups {
    pub count: Expr,
    /// The format's own word for a group, as short as the header needs it:
    /// "IF", "pol".
    pub word: Arc<str>,
    /// The same word written out, for the column's hover: "Intermediate
    /// frequency (IF)", "Polarisation".
    pub spelled: Arc<str>,
    /// Where the file names its groups, when it does. None: the groups are
    /// numbered, "pol 1".
    pub names: Option<GroupNames>,
}

/// A text in the file that names a table's column groups, and the names each
/// value of it gives. PSRFITS `POL_TYPE = 'AABBCRCI'` is the four
/// polarisation products `AA`, `BB`, `CR` and `CI`, so a column is
/// "CR channel 4" rather than "pol 2 channel 4".
///
/// Only the values listed are understood. A text that is not one of them, or
/// whose names are not as many as the groups, leaves the groups numbered: a
/// name guessed from the letters would be wrong for some writer.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupNames {
    /// The text, compared with each value after blanks at either end are
    /// taken off.
    pub text: Expr,
    /// Each value the text may hold, and the group names it gives, in the
    /// order the groups come in.
    pub known: Vec<(Arc<str>, Vec<Arc<str>>)>,
}

impl ColumnGroups {
    /// Groups numbered from 0 and called `word`, or `spelled` on hover.
    pub fn new(count: Expr, word: &str, spelled: &str) -> Self {
        ColumnGroups { count, word: word.into(), spelled: spelled.into(), names: None }
    }
    /// The same groups, named from `text` when it holds one of the values in
    /// `known`. See [`GroupNames`].
    pub fn named_by(mut self, text: Expr, known: &[(&str, &[&str])]) -> Self {
        let known = known.iter().map(|(value, names)| ((*value).into(), names.iter().map(|&n| n.into()).collect())).collect();
        self.names = Some(GroupNames { text, known });
        self
    }
}

/// One field that describes a table: where its value is, and, where the
/// field's own path is not what a reader calls it, the name to show and the
/// unit the value is in.
///
/// A FITS card is `cards[12].body.value` by its path and `TBIN` to anyone who
/// reads the format, and its unit is written in the card's comment. A WAV
/// sample rate is in hertz because the format says so.
#[derive(Debug, Clone, PartialEq)]
pub struct TableFact {
    pub value: Expr,
    /// The name to show instead of the field's path. None: the path.
    pub label: Option<Arc<str>>,
    pub unit: Option<FactUnit>,
    /// A few words shown after the value when it is this number, for a value
    /// whose meaning does not match what the table shows: a GUPPI `NPOL` of
    /// 4 is two polarisations of complex samples. None: no note.
    pub note: Option<(i128, Arc<str>)>,
    /// Text to show when the field `value` points at has an empty brief
    /// value. A FITS card whose value is a quoted string is such a field:
    /// `POL_TYPE = 'AABBCRCI'`, or `SIGNINT = '0'` in a Parkes 1-bit file.
    /// None: the fact's value is empty for such a field.
    pub text: Option<Expr>,
}

/// Where a fact's unit comes from.
#[derive(Debug, Clone, PartialEq)]
pub enum FactUnit {
    /// A unit the format fixes, as a UCUM code: `Hz`, `s`, `MHz`.
    Fixed(Arc<str>),
    /// The unit written in square brackets at the front of the text this
    /// expression reaches, which is where the FITS standard (section 4.3.2)
    /// recommends a card's comment put it: `[s] Time per bin or sample`. No
    /// unit when the text does not open with one.
    Bracketed(Expr),
}

impl From<Expr> for TableFact {
    fn from(value: Expr) -> Self {
        TableFact { value, label: None, unit: None, note: None, text: None }
    }
}

impl TableFact {
    /// A fact shown by `label` rather than by the field's path.
    pub fn named(label: &str, value: Expr) -> Self {
        TableFact { value, label: Some(label.into()), unit: None, note: None, text: None }
    }
    /// The same fact, with `note` shown after it when its value is `when`.
    pub fn noted_when(mut self, when: i128, note: &str) -> Self {
        self.note = Some((when, note.into()));
        self
    }
    /// The same fact, in a unit the format fixes.
    pub fn in_unit(mut self, unit: &str) -> Self {
        self.unit = Some(FactUnit::Fixed(unit.into()));
        self
    }
    /// The same fact, in the unit the text `comment` reaches writes in
    /// brackets at its front. See [`FactUnit::Bracketed`].
    pub fn unit_from(mut self, comment: Expr) -> Self {
        self.unit = Some(FactUnit::Bracketed(comment));
        self
    }
    /// The same fact, showing the text at `text` when the value's field has
    /// an empty brief value. See [`TableFact::text`].
    pub fn or_text(mut self, text: Expr) -> Self {
        self.text = Some(text);
        self
    }
}

/// The unit a text writes in square brackets at its front, after any blanks
/// and the `/` a FITS comment opens with: `/ [MHz] Channel width` is `MHz`.
/// None when the text opens with anything else, or the brackets hold nothing.
pub fn bracketed_unit(text: &str) -> Option<&str> {
    let text = text.trim_start();
    let rest = text.strip_prefix('/').unwrap_or(text).trim_start();
    let inside = rest.strip_prefix('[')?;
    let unit = inside[..inside.find(']')?].trim();
    (!unit.is_empty()).then_some(unit)
}

/// How a table's cells are found, for a table whose rows are nodes rather than
/// a run of values of one type.
///
/// A run of numbers needs nothing here: `columns` values make a row, and every
/// cell is at an offset a reader can work out. A pickled list of records is
/// different. Each row is a dictionary, each cell is an entry of it named by
/// its key, the keys are written in the file beside the values, and a row need
/// not have every key. Nothing about that can be said with a count, so a shape
/// says it here instead.
///
/// This is the declarative half `web/src/records.ts` was waiting for a second
/// example of. The first is the pickled list of records; the second is the
/// pandas frame, whose cells are not in the tree at all.
#[derive(Debug, Clone, PartialEq)]
pub enum Cells {
    /// Each row is a node under the field, and each cell is a node inside that
    /// row named by the column it belongs to. `row` and `cell` are the types
    /// those nodes have, so that the instructions between them, which are
    /// nodes too, are not read as rows or as cells. `value` is the field
    /// inside a cell holding what it is worth, for a cell that is a name and a
    /// value rather than a value.
    Named {
        row: Arc<str>,
        cell: Arc<str>,
        value: Option<Arc<str>>,
    },
    /// Every cell worked out by the core, a window of rows at a time, through
    /// [`Evaluator::pickle_cells`](crate::eval::Evaluator::pickle_cells).
    ///
    /// A pandas frame keeps its values in blocks, each written the other way
    /// up from the frame; a categorical column is codes into another array
    /// again; and a `RangeIndex` is a start, a stop and a step rather than
    /// anything written down. None of that is a run a reader can index into,
    /// so the core reads a cell and the view asks for the rows it is showing.
    /// `names` and `units` hold the columns and what one value of each is.
    Computed { rows: u64 },
}

/// A field holds a moment in time, and this says how to read the number in it.
///
/// Declared where the field is, for the reason [`Check`] is: the template
/// already knows that a gzip header's `mtime` counts seconds from 1970 and that
/// a cabinet's `date` is packed the way MS-DOS packed one, and nothing but the
/// template can say so. Written out here, every reader gets the same answer.
/// Left to the interface, only whichever view has the hand-written case for
/// that format gets it, which is what this replaces: the panel used to hold
/// about eight of them, keyed on the template's name and the field's, and every
/// other timestamp in every other format showed as a bare integer.
///
/// Nothing here formats anything. [`Evaluator::time_of`](crate::eval::Evaluator::time_of)
/// resolves the number to an instant; the words a reader sees are the
/// interface's, as [`Verdict`](crate::eval::Verdict)'s two strings are.
#[derive(Debug, Clone, PartialEq)]
pub struct Time {
    pub epoch: Epoch,
    pub zone: Zone,
    /// The values the format writes when it has no time to record, if it has
    /// any.
    ///
    /// A gzip `mtime` of zero means the compressor had no time to put there,
    /// not the first instant of 1970, and a reader shown `1970-01-01 00:00:00`
    /// has been told something the file does not say. Per field rather than per
    /// epoch: a Unix `mtime` of zero is a sentinel in gzip and a real answer in
    /// a `tar` written by a build that sets it, so only the formats that mean
    /// it declare it.
    ///
    /// A list, because a format can have two. A CDF time has a fill value, which
    /// is what a writer puts where a measurement is missing, and a pad value,
    /// which is what the library writes into a record nobody wrote at all; both
    /// mean no time, and read as a count both come out as confident dates,
    /// 1707 for a TT2000. Integer or float, compared exactly and only against a
    /// count of the same kind: a CDF_EPOCH's fill value is -1.0E31, which is
    /// not an integer any `i128` holds, and a float field holding 0.0 is not the
    /// integer 0 a gzip means.
    pub unset: Vec<Unset>,
}

/// Where a count of time starts, and what it counts in.
///
/// One general form and two packed ones. The general form carries where zero is
/// and how long a step is, rather than a variant per format, because that is
/// all the difference between Unix seconds, a systemd journal's microseconds
/// and a Windows FILETIME amounts to: three pairs of numbers. The named
/// constructors on [`Time`] are how a template writes one, so a template still
/// reads as `Time::filetime()` rather than as two magic numbers.
#[derive(Debug, Clone, PartialEq)]
pub enum Epoch {
    /// A count of fixed steps from a fixed instant.
    Counted(Counted),
    /// A count of fixed steps on a clock that counts leap seconds, turned into
    /// UTC through the table of them. See [`Atomic`].
    Atomic(Atomic),
    /// MS-DOS's packed date and time, both halves in one thirty-two bit field:
    /// the date in the top sixteen bits, the time in the bottom sixteen. A RAR
    /// 4 file block and an LHA level 0 or 1 header write one this way.
    Dos,
    /// The same pair written as two sixteen-bit fields, which is what a ZIP
    /// entry and a cabinet's file entry do, and the awkward case this IR was
    /// worth designing for.
    ///
    /// Neither half means much alone: a packed date is a day with no time of
    /// day in it, and a packed time is a time of day belonging to no day. So
    /// the pairing is in the IR rather than in the interface, and both names
    /// are written on *both* fields, so that either one answers the whole
    /// moment and neither has to know which half it is. The alternative was to
    /// leave it a special case in the panel, which is exactly the arrangement
    /// this work exists to remove: the panel's `dosDateText` knew that a ZIP
    /// calls them `modified_date` and `modified_time` and a cabinet calls them
    /// `date` and `time`, so a third format that packed a date this way would
    /// have needed a ninth case written in the interface. Named rather than
    /// positional because the two formats disagree about the order: a ZIP
    /// writes the time first and a cabinet the date.
    ///
    /// Resolved outwards, the way [`Named::Here`] is, and validated by
    /// `times_declared` in the tests, so a name no structure has fails when the
    /// tests run rather than by a panel quietly showing nothing.
    DosHalves { date: Arc<str>, time: Arc<str> },
}

/// A count of fixed steps from a fixed instant.
///
/// The count is whatever number the field holds, integer or float. A float
/// field is a count with a fraction in it, and nothing here needs saying so: a
/// CDF_EPOCH is a double counting milliseconds from the year 0, so
/// `63745142399123.5` is half a millisecond past one and the step is still a
/// millisecond. The whole part is taken exactly and only the fraction is
/// rounded, to the nearest nanosecond, because a millisecond count in 2020
/// multiplied out to nanoseconds is past where a double holds every integer,
/// and doing that multiplication in floating point would move a whole second
/// by a few thousand nanoseconds and print the wrong millisecond.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counted {
    /// Where the count's zero is, as seconds from 1970-01-01T00:00:00Z.
    /// Negative for every epoch older than Unix's, which is most of them.
    pub zero: i64,
    /// How long one step of the count is, in nanoseconds. A second is a
    /// thousand million; a FILETIME tick is a hundred.
    ///
    /// It is also exactly the precision the field can express, which is what an
    /// interface needs in order to print `12:30:45` for a field counting
    /// seconds and `12:30:45.123456` for one counting microseconds, without
    /// either inventing digits the file does not have or dropping ones it does.
    pub step_nanos: u64,
}

/// A count of fixed steps from a fixed instant, on a clock that does not stop
/// for leap seconds.
///
/// A [`Counted`] epoch is UTC's own count, in which every day is 86,400 seconds
/// long: a Unix time simply has no number for `23:59:60`, and neither does
/// anything else this reads that counts from 1970 or 1601. A clock that counts
/// every SI second as it passes is a different thing, and the difference is 37
/// seconds by now: TAI, and every clock defined as a fixed distance from it.
/// Laying such a count on the UTC line as if it were one gives a date that
/// many seconds late, which is a confident wrong answer, so the count goes
/// through the table of leap seconds instead. See `eval/time/leap_seconds.rs`
/// for the table, where its rows came from, and what is said about a moment
/// after the last day it vouches for.
///
/// The zero is given as nanoseconds on TAI's own reading, which is the one
/// place the different clocks meet, rather than as a clock and a date on it.
/// CDF's TT2000 counts from noon on 2000-01-01 in Terrestrial Time, which runs
/// 32.184 seconds ahead of TAI, so its zero is 11:59:27.816 on TAI and not a
/// whole second; GPS time counts from midnight on 1980-01-06 and runs 19
/// seconds behind TAI. Each is one number here, and the constructors on
/// [`Time`] say which.
///
/// GWF frames are the other format here that could say this: a frame's
/// `GTimeS` counts GPS seconds, and the frame writes its own `ULeapS` beside
/// it. `Time::gps_seconds` is the declaration it would take, not yet written
/// into `gwf.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Atomic {
    /// Where the count's zero is, as nanoseconds from 1970-01-01T00:00:00 on
    /// TAI's reading: a TAI clock's date and time of day turned into a count
    /// the way a Unix time is, every day 86,400 seconds, which is exact for TAI
    /// since TAI has no other kind of day.
    pub zero_tai_nanos: i128,
    /// How long one step is, in nanoseconds, and so how precise the field is,
    /// as for [`Counted::step_nanos`].
    pub step_nanos: u64,
}

/// J2000, noon on 2000-01-01 in Terrestrial Time, as [`Atomic::zero_tai_nanos`]:
/// 2000-01-01T11:59:27.816 on TAI, since TT is TAI plus 32.184 seconds.
pub const J2000_TAI_NANOS: i128 = 946_727_967_816_000_000;

/// The GPS epoch, midnight at the start of 1980-01-06 in UTC, as
/// [`Atomic::zero_tai_nanos`]: 19 seconds later on TAI, which was ahead of UTC
/// by that much then and is ahead of GPS time by that much for ever.
pub const GPS_TAI_NANOS: i128 = 315_964_819_000_000_000;

/// What a format says about the zone its times are in.
///
/// Three answers, and the difference between the last two is worth keeping. A
/// format that counts seconds from a fixed instant has named a moment and the
/// zone question does not arise; that is [`Zone::Utc`]. A format that writes
/// wall-clock digits has not: a ZIP's MS-DOS time is whatever the clock on the
/// machine that wrote it said, and which zone that machine was in is recorded
/// nowhere in the file. Saying `UTC` there would be a lie, and converting it
/// into the reader's own zone would be a lie built on a guess.
///
/// So for [`Zone::Local`] and [`Zone::Unknown`] the instant
/// [`Evaluator::time_of`](crate::eval::Evaluator::time_of) answers with is the
/// reading laid on the UTC line, which is to say: the digits, unchanged. An
/// interface prints them and says which of these three it was. It must not
/// shift them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    /// The format fixes the moment: a count from an instant everybody agrees
    /// on.
    Utc,
    /// Wall-clock digits in the zone of whoever wrote the file, which the file
    /// does not record. MS-DOS packed times, and the dates a classic Mac wrote,
    /// which came off an HFS volume that kept local time.
    Local,
    /// The format does not say, and neither will this.
    Unknown,
}

/// 0000-01-01T00:00:00 in the proleptic Gregorian calendar, as seconds from
/// 1970-01-01T00:00:00Z: 719,528 days of 86,400 seconds before it. Where a
/// NASA CDF_EPOCH counts from.
pub const YEAR_ZERO: i64 = -62_167_219_200;

impl Time {
    /// Seconds from 1970-01-01T00:00:00Z, which is what most of these are.
    pub fn unix() -> Time {
        Time::counted(0, 1_000_000_000)
    }
    /// The same count in milliseconds.
    pub fn unix_millis() -> Time {
        Time::counted(0, 1_000_000)
    }
    /// The same count in microseconds, which is what a systemd journal writes
    /// its wall-clock times in.
    pub fn unix_micros() -> Time {
        Time::counted(0, 1_000)
    }
    /// The same count in nanoseconds.
    pub fn unix_nanos() -> Time {
        Time::counted(0, 1)
    }
    /// Seconds from 1904-01-01T00:00:00Z: QuickTime, ISO base media, and every
    /// date a classic Mac wrote.
    pub fn mac() -> Time {
        Time::counted(-2_082_844_800, 1_000_000_000)
    }
    /// Hundred-nanosecond ticks from 1601-01-01T00:00:00Z: a Windows FILETIME.
    pub fn filetime() -> Time {
        Time::counted(-11_644_473_600, 100)
    }
    /// Milliseconds from 0000-01-01T00:00:00, in a double, with every day
    /// 86,400 seconds long: a NASA CDF_EPOCH.
    ///
    /// Both of CDF's values for no time are declared. -1.0E31 is the fill value
    /// a writer puts where a measurement is missing, and 0.0 is the pad value
    /// the library writes into a record nobody gave a value; `cdflib` reads
    /// both as no time. The year 0 is outside the years this names anyway, so
    /// a count a few milliseconds past the pad value is not a date either.
    pub fn cdf_epoch() -> Time {
        Time::counted(YEAR_ZERO, 1_000_000).unset_float(-1.0e31).unset_float(0.0)
    }
    /// Whole seconds from the same instant, in a double: the first of the two
    /// doubles a CDF_EPOCH16 is, with the same two values for no time.
    ///
    /// The second double, picoseconds within that second, is not folded in. A
    /// moment is a count of nanoseconds, so the last three digits would go
    /// whichever way this was done, and a count here is one field; the
    /// picoseconds are on their own row beside it.
    pub fn cdf_epoch16_seconds() -> Time {
        Time::counted(YEAR_ZERO, 1_000_000_000).unset_float(-1.0e31).unset_float(0.0)
    }
    /// Nanoseconds from J2000 in Terrestrial Time, leap seconds and all: a NASA
    /// CDF_TIME_TT2000. See [`Atomic`].
    ///
    /// Both of CDF's values for no time are declared, and here they matter
    /// more than anywhere: the fill value is the most negative `int8` and the
    /// pad value the one after it, and read as counts both are dates in
    /// September 1707, inside the years this names. The CDF library prints
    /// the first as the last nanosecond of 9999 and the second as the first of
    /// the year 0, which is to say as no time, and `cdflib` reads both so.
    pub fn tt2000() -> Time {
        Time::atomic(J2000_TAI_NANOS, 1).unset(i64::MIN as i128).unset(i64::MIN as i128 + 1)
    }
    /// Whole seconds from the GPS epoch, which is how a GWF frame writes its
    /// start. See [`Atomic`].
    pub fn gps_seconds() -> Time {
        Time::atomic(GPS_TAI_NANOS, 1_000_000_000)
    }
    /// A count of `step_nanos`-long steps from `zero_tai_nanos` on TAI's own
    /// reading, turned into UTC through the table of leap seconds. For a clock
    /// none of the constructors above names.
    pub fn atomic(zero_tai_nanos: i128, step_nanos: u64) -> Time {
        Time { epoch: Epoch::Atomic(Atomic { zero_tai_nanos, step_nanos }), zone: Zone::Utc, unset: Vec::new() }
    }
    /// MS-DOS's packed date and time in one thirty-two bit field. Local, since
    /// that is what MS-DOS had. See [`Epoch::Dos`].
    pub fn dos() -> Time {
        Time { epoch: Epoch::Dos, zone: Zone::Local, unset: Vec::new() }
    }
    /// The same pair split across the two named fields. See
    /// [`Epoch::DosHalves`].
    pub fn dos_halves(date: &str, time: &str) -> Time {
        Time { epoch: Epoch::DosHalves { date: date.into(), time: time.into() }, zone: Zone::Local, unset: Vec::new() }
    }
    /// A count of `step_nanos`-long steps from `zero` seconds after the Unix
    /// epoch. For an epoch none of the constructors above names.
    pub fn counted(zero: i64, step_nanos: u64) -> Time {
        Time { epoch: Epoch::Counted(Counted { zero, step_nanos }), zone: Zone::Utc, unset: Vec::new() }
    }
    /// Wall-clock digits whose zone the file does not record. See
    /// [`Zone::Local`].
    pub fn local(self) -> Time {
        Time { zone: Zone::Local, ..self }
    }
    /// The format does not say which zone this is in. See [`Zone::Unknown`].
    pub fn zone_unknown(self) -> Time {
        Time { zone: Zone::Unknown, ..self }
    }
    /// A value this format writes when it has no time to record. See
    /// [`Time::unset`]. Said once per value, for a format that has more than
    /// one.
    pub fn unset(mut self, value: i128) -> Time {
        self.unset.push(Unset::Int(value));
        self
    }
    /// The same for a float field. See [`Time::unset`].
    pub fn unset_float(mut self, value: f64) -> Time {
        self.unset.push(Unset::Float(value));
        self
    }
}

/// What a field's value has to be, when the format's own description says.
///
/// A checksum says a field agrees with other bytes; this says a field agrees
/// with the specification, which is the far commoner claim and the one no
/// template could make until now. A PNG colour type is one of six numbers, a
/// Kaitai `valid:` is a range or a set, an ImHex `std::assert` is a condition,
/// and a WAV float sample is a real number rather than a NaN. Every one of
/// those was written down by whoever wrote the format down, and a reader
/// looking at the value is the reader who wants to know.
///
/// Reading is not affected. The field is read as declared, the value is what
/// the bytes say, and the verdict is a second fact about it, the way a magic
/// number's `ok` is: a switch keyed on a value the format rules out still
/// takes the case for the number that is there. See
/// [`Evaluator::valid_of`](crate::eval::Evaluator::valid_of), which says
/// whether it holds and in what words.
///
/// Every expression here is worked out where a [`Check`]'s expressions are: as
/// though it stood at the end of the structure the field sits in, so a bound
/// may name a field written after it. [`Expr::This`] is the field's own value.
#[derive(Debug, Clone, PartialEq)]
pub enum Valid {
    /// Equal to this.
    Eq(Expr),
    /// At least this.
    Min(Expr),
    /// At most this.
    Max(Expr),
    /// Between these, inclusive.
    Range { min: Expr, max: Expr },
    /// One of these.
    AnyOf(Vec<Expr>),
    /// Named in the field's enum, which promotes a value the enum does not
    /// list from something Qubero has no name for to something the format
    /// rules out. Says nothing about a field that is not an enum.
    InEnum,
    /// This expression comes to something other than zero. [`Expr::Less`] and
    /// [`Expr::Eq`] exist, so any comparison is writable, and [`Expr::This`]
    /// is the field's own value.
    ///
    /// `msg` is what to say when it does not hold, for a source that wrote one
    /// down: an ImHex `std::assert(cond, "message")` carries the sentence its
    /// author meant a reader to see, and the expression rendered back is a
    /// poor second. Nothing when the source had none, and then the expression
    /// is what the reader is shown.
    Expr { expr: Expr, msg: Option<Arc<str>> },
    /// A float that is neither NaN nor an infinity. Says nothing about a field
    /// that holds a whole number: a format declaring this over an integer is a
    /// template bug, caught in a debug build and passed as valid in a release
    /// one, since refusing to read would be a worse answer than not checking.
    Finite,
}

/// A field is a sum over some other bytes, and this says which sum and which
/// bytes.
///
/// Declared where the field is, because that is where the answer is known: a
/// template already writes down that a ZIP entry's data is deflate and how long
/// it is, and the thing nothing but the template can say is that the `crc32`
/// four fields above it is a sum of what that data unpacks to. Written out
/// there, every reader gets the same answer: the panel, the listing, a total
/// over a whole archive. Left to the interface, only whichever view has the
/// hand-written case for that format gets it, which is what this replaces.
///
/// Nothing here reads bytes. [`Evaluator::check_of`](crate::eval::Evaluator::check_of)
/// says what a field checks and how much of the file that is; taking the sum is
/// [`Evaluator::run_check`](crate::eval::Evaluator::run_check), and it is asked
/// for rather than done on the way past.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub algorithm: Checksum,
    pub over: Covers,
    /// The check is only made when this comes to something other than zero.
    ///
    /// Not a nicety. An LHA entry's `crc` is a sum of the file, and the bytes
    /// after the header are the file only when the method is `-lh0-`; run over
    /// a compressed member it reports every valid archive as broken. There is
    /// no equality in [`Expr`], so a guard is written with [`Expr::equals`].
    ///
    /// Evaluated where the rest of a check's expressions are: see [`Covers`].
    pub when: Option<Expr>,
    /// The byte the check field's own bytes are read as while the sum is
    /// taken, for a format that seals a record the checksum sits inside.
    ///
    /// A tar header is five hundred and twelve bytes summed with its own
    /// `checksum` read as eight spaces, because the writer could not know the
    /// number until it had finished adding up the field that was going to
    /// hold it. Ogg and a PE header do the same with zeros.
    ///
    /// Only for a sum over bytes as they are stored, in the file or in a
    /// stream, and only when the check field lies wholly inside the run: a blank that cannot be placed is a check
    /// that is not made, rather than one made over the bytes as they are.
    pub blank: Option<u8>,
}

impl Check {
    /// A sum with nothing unusual about it: taken on every file that has the
    /// field, over the bytes as they sit there.
    ///
    /// The two things that are unusual are added on top, so that a check reads
    /// as what it is plus what is odd about it, and so that the next oddity
    /// some format needs costs nothing at the twenty sites that do not have it.
    pub fn of(algorithm: Checksum, over: Covers) -> Check {
        Check { algorithm, over, when: None, blank: None }
    }
    /// Only take the sum when this comes to something other than zero. See
    /// [`Check::when`].
    pub fn only_when(self, when: Expr) -> Check {
        Check { when: Some(when), ..self }
    }
    /// Read the check field's own bytes as `byte` while summing. See
    /// [`Check::blank`].
    pub fn blanking(self, byte: u8) -> Check {
        Check { blank: Some(byte), ..self }
    }
}

/// Which bytes a check is over.
///
/// Every expression in here, and in [`Check::when`], is worked out as though it
/// stood at the end of the structure the check field sits in, so it may name a
/// field written *after* the checksum. That is the one place a template looks
/// forward, and it has to: a RAR block's checksum is its first field and the
/// size it covers is its fourth, and a format that could not say so would have
/// no way to describe a header that seals itself. [`Expr::Remaining`] has
/// nothing to measure from there and is not available.
///
/// Offsets are counted from the start of the structure the check field sits in,
/// not from the start of the file, so the same declaration works for the
/// thousandth chunk as for the first.
#[derive(Debug, Clone, PartialEq)]
pub enum Covers {
    /// The bytes of a field, wherever [`Named`] says to look for it.
    Field { name: Named },
    /// What that field's compressed run unpacks to, rather than its own bytes:
    /// a ZIP entry's CRC-32 is of the file, not of the deflate stream. The
    /// field has to be a [`Ty::Decoded`], and a template whose switch leaves it
    /// plain bytes for a method nothing here unpacks is saying, correctly, that
    /// the check cannot be made.
    ///
    /// `len` is what the file says the unpacked run comes to, where it says it
    /// anywhere: it is only there so an interface can decide whether to run the
    /// check without being asked, and nothing is decided by it. The sum is over
    /// what the decoder actually produced.
    ///
    /// A run stored rather than compressed is answered as [`Covers::Field`]
    /// would answer it, since those bytes are in the file and a reader can be
    /// sent to them.
    Unpacked { name: Named, len: Option<Expr> },
    /// One member's share of what that field's compressed run unpacks to,
    /// rather than the whole of it: the bytes *this* block produced, which is
    /// what an xz block's integrity check covers.
    ///
    /// [`Covers::Unpacked`] cannot say this and no arithmetic over fields can
    /// either. Where the member's bytes begin is the running sum of every
    /// earlier member's uncompressed size, and a format writes those sizes in
    /// an index at the far end of the file, one variable-length integer each;
    /// there is no field holding the offset and no expression that could add
    /// up a list of them. So the offset is asked of the decoder, which walked
    /// the members to produce the bytes and wrote down where each one landed.
    /// See [`Member`](crate::codec::Member).
    ///
    /// `packed` names this member's own compressed bytes, and it is what says
    /// *which* member: the one the decoder read from exactly there. Not an
    /// index, on purpose. Counting would mean trusting that the template's
    /// list of blocks and the decoder's list of members are the same list, and
    /// an xz template cannot promise that. A block header carries the size of
    /// its data only when the encoder wrote it, and without it a block reads
    /// to the end of the block region, so a multi-block stream from `xz -T1`
    /// is one block as far as the template is concerned and three as far as
    /// the decoder is. The third block's stored sum against the first block's
    /// bytes is a mismatch reported on a file that is fine, which is the one
    /// answer this must never give. Matched on where the bytes are, the same
    /// stream says the check cannot be made, and says it without anybody
    /// having to notice the problem first.
    ///
    /// So the member is the one whose packed bytes begin where `packed`
    /// begins, and it counts only if `packed` holds the whole of it and does
    /// not reach into the member after it. A template that read the blocks
    /// wrongly fails that test rather than passing it with the wrong bytes.
    ///
    /// `packed` also answers the cheap question cheaply. What
    /// [`check_of`](crate::eval::Evaluator::check_of) has to say is where to
    /// send a reader and roughly how much work the sum is, and it must say it
    /// without decoding anything: the panel asks on every move of the cursor.
    /// The member's own extent is not known until the stream has been
    /// unpacked, and a template with nothing to point at would have to answer
    /// with the whole stream's, which for a file of twenty blocks is nineteen
    /// blocks too many.
    ///
    /// A member the decoder did not record is a check that cannot be made, and
    /// that is the ordinary answer rather than a failure. A stream whose
    /// filter chain nothing here can run is decoded by a crate that says
    /// nothing about where its blocks were; a stream that would not lay out at
    /// all has no members either. Neither is a file reporting itself broken.
    UnpackedMember { name: Named, packed: Named },
    /// A run of the enclosing structure: where it starts, and how long it is.
    Run { at: Expr, len: Expr },
    /// From the start of the structure the check field sits in to the first
    /// byte of the check field itself. Git's index hash and gzip's header CRC
    /// are this. For git that is everything in the file before the hash; a
    /// gzip's second member starts partway through the file, and its header
    /// CRC starts with it.
    UpToHere,
}

/// Where a check goes looking for the field it covers.
///
/// Two directions, and a format needs one or the other. Nearly every checksum
/// is written in front of, or inside, the thing it seals, so the field is here
/// or one level out. ZIP's data descriptor is the exception that made this an
/// enum: the record holding the sum is written *after* the record holding the
/// bytes, because the writer was streaming and did not know the number until
/// the data had gone past.
#[derive(Debug, Clone, PartialEq)]
pub enum Named {
    /// A field of the structure the check sits in, or of a structure that one
    /// sits inside. Resolved outwards, which is how a RAR 5 file header's
    /// `data_crc32` reaches the data area declared one level out.
    Here(Arc<str>),
    /// A path into the nearest *earlier* element of the enclosing list that
    /// has one, searched exactly the way [`Expr::Sibling`] searches: backwards
    /// through the list this record is in, then outwards through the lists
    /// that one sits in.
    ///
    /// A path rather than a name, because the field is a level or two inside
    /// the element: a ZIP data descriptor covers `body.data` of the local
    /// entry before it, and the elements of that list are records whose `body`
    /// is whichever kind of record the signature said.
    Earlier(Arc<[String]>),
    /// One element of an array reached by a path, chosen by an index.
    ///
    /// What a format that writes its sums as a list parallel to the things
    /// they are about needs. A 7z `kCRC` block is one sum per stream in the
    /// order the streams come, so the sum at index *i* is about the stream at
    /// index *i*, and the two lists are in different parts of the header
    /// entirely. [`Named::Here`] and [`Named::Earlier`] name a field and stop
    /// there; neither can say "the one at my own index".
    ///
    /// The path starts at a field declared before the check's own structure,
    /// or in one it sits inside, and then goes down into it, the way
    /// [`Expr::Within`] does. The index is worked out where the check field
    /// stands, so [`Expr::Idx`] means the position that field has in the list
    /// it sits in, which is the whole point.
    Elem { array: Arc<[String]>, index: Expr },
}

impl Named {
    pub fn here(name: &str) -> Named {
        Named::Here(name.into())
    }
    pub fn earlier(path: &[&str]) -> Named {
        Named::Earlier(path.iter().map(|s| s.to_string()).collect())
    }
    /// The element of `array` at `index`. Pass [`Expr::Idx`] for "the one at
    /// my own index", which is what a parallel list of sums means.
    pub fn elem(array: &[&str], index: Expr) -> Named {
        Named::Elem { array: array.iter().map(|s| s.to_string()).collect(), index }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ty {
    UInt { bits: u32, endian: Endian },
    Int { bits: u32, endian: Endian },
    /// Sign and magnitude: the top bit says which way the number goes, and the
    /// bits below it are how far, read as an ordinary unsigned number. Not
    /// two's complement, where -1 is every bit set; here -1 is the top bit and
    /// a one.
    ///
    /// A GRIB message writes its latitudes, its scale factors and its grid
    /// increments this way, which is what most formats older than the hardware
    /// that settled on two's complement do. Reading one as an `Int` turns a
    /// southern latitude into a number near the bottom of the range, which is
    /// a plausible-looking answer and wrong by the whole width of the field.
    ///
    /// The sign bit set with a magnitude of zero is negative zero, which the
    /// value reads as 0: it is the same number, and a format that writes it
    /// means the same number. `bits` counts the sign bit, so an eight-bit
    /// field holds -127 to 127.
    SignMagnitude { bits: u32, endian: Endian },
    /// An unsigned integer as wide as an earlier field says, rather than as
    /// wide as the template says.
    ///
    /// What a format that packs its numbers to fit needs. A GRIB section 7 is
    /// the values of a grid at whatever width section 5 said would hold them,
    /// which is 11 bits or 16 or 12 and is a property of the message, not of
    /// the format. Written as a `Switch` over every width it could be, that is
    /// sixty-four cases of the same type; written as bytes, the grid is one
    /// long run with no values in it at all.
    ///
    /// The width is in bits and is read where the field is placed, so it may
    /// name any field an expression can reach. Zero is allowed and is a field
    /// of no bits: a GRIB whose values are all the same writes a width of
    /// zero and no data. A run of them is still counted and sized by
    /// arithmetic when the width does not depend on the element (see
    /// `eval::size::uniform`), so a grid of a million values is placed without
    /// walking it.
    ///
    /// `Little` reads the number low bit first, the way [`Endian`] says for a
    /// field narrower than a byte or off a byte boundary, at any width: a
    /// JPEG XL extension is skipped as a run of bits as wide as the header
    /// before it says. At whole bytes on a byte boundary that is the ordinary
    /// little-endian number.
    UIntExpr { bits: Box<Expr>, endian: Endian },
    /// A number with a value that means "nobody filled this in".
    ///
    /// Every slot of a SAC header exists in every file, and one nothing was
    /// written into holds -12345, or -12345.0 for a float. Shown as the number
    /// it is, that is a magnitude of twelve thousand kilometres and a time in
    /// 1962, and the reader has to know the convention to know it is neither.
    ///
    /// The type column still says what the field is, because the field is
    /// still an `i32`: this only decides how the value reads. Expressions see
    /// the number underneath, so a count that is unset still clamps and
    /// compares as the number the file holds rather than becoming an absence
    /// halfway through the arithmetic.
    ///
    /// `name` is the format's own word for the value, such as HDF5's
    /// "undefined", and the value reads as that word. Without one it reads as
    /// "unset".
    Nullable { inner: Box<Ty>, unset: Unset, name: Option<Arc<str>> },
    F16(Endian),
    /// Brain float: the top half of an f32, so it reaches as far as a float
    /// does and holds three digits rather than seven. Not an f16, which trades
    /// the other way: same sixteen bits, five of exponent and ten of fraction.
    BF16(Endian),
    F32(Endian),
    F64(Endian),
    /// Eighty bits: a sign, fifteen of exponent and sixty-four of significand
    /// with its leading one written out rather than assumed. The long double
    /// of the 68881 and the x87, and what an AIFF writes its sample rate as.
    /// Read into an f64, which keeps 53 of those 64 bits, so a value using all
    /// of them rounds; the numbers formats actually store this way, sample
    /// rates among them, are exact.
    F80(Endian),
    /// An eight-bit float, which is how the weights of a quantised model are
    /// written now. `e4m3` spends four bits on the exponent and three on the
    /// fraction and reaches 448; it has no infinities, and only an exponent
    /// and a fraction of all ones is not a number. The other, `e5m2`, spends
    /// five and two, reaches 57344, and does have them.
    F8 { e4m3: bool },
    /// IBM System/360 hexadecimal floating point, thirty-two bits: a sign,
    /// seven bits of exponent counting powers of sixteen from 64, and a
    /// twenty-four bit fraction below the point, so the value is
    /// `fraction / 2^24 * 16^(exponent - 64)` with nothing assumed in front.
    ///
    /// A type rather than a computed field beside a `u32`, which is how GRIB's
    /// sign and magnitude could have gone and did not: the answer is a float,
    /// and an expression here is an integer. What writes these is seismic
    /// processing that began on IBM mainframes, and format code 1 of a SEG-Y
    /// file is a trace of them.
    ///
    /// Read into an f64, which holds every one exactly. There is no infinity
    /// and no not-a-number: every bit pattern is a number, and the same number
    /// can be written several ways, since a fraction whose top nibble is zero
    /// is only a different exponent away from one whose top nibble is not.
    IbmF32(Endian),
    /// A field of no bits whose value is worked out rather than read. What it
    /// takes to say "the same as the last one" without inventing a byte.
    Computed(Expr),
    /// The same, for a value that is text: a field of no bits whose value is
    /// text found somewhere else in the file.
    ///
    /// `Computed` covers everything the arithmetic can answer, and a name is
    /// not one of those. A GWF structure carries a class number and what that
    /// class is called is written in an `FrSH` structure further back; the
    /// number is in the file and the word is in the file, and before this the
    /// reader was shown only the number and left to go and look the word up.
    /// A row beside it saying `trce` is the whole of what they were after.
    ///
    /// Zero bits, so it covers none of the file and moves nothing along. It is
    /// a reading of what is already there, not a claim that a byte exists.
    ComputedText(Expr),
    /// The same, for a value that is a real number: a field of no bits whose
    /// expression is worked out as reals rather than as whole numbers, and
    /// whose value is a float.
    ///
    /// What a stored number is worth, when the format says so with a fraction.
    /// A NIfTI voxel of 11980 with a slope of 0.0754 and an intercept of
    /// 3100.76 is worth 4004.052, and before this the voxel read as 11980 with
    /// the two floats left in the header for the reader to apply.
    ///
    /// Only the value is real. Whatever inside it decides something, which
    /// branch a condition takes or what power of two to scale by, is still a
    /// whole number, and a field named in it may be a float or an integer.
    /// See [`Expr::Real`].
    ComputedReal(Expr),
    /// Unsigned LEB128 (as used by wasm). Signed variant reads sign-extended.
    Leb128 { signed: bool },
    /// LEB128 groups holding a zigzagged number: the sign is in the bottom bit
    /// and the magnitude above it, so -1 is 1, 1 is 2, -2 is 3.
    ///
    /// The same bytes as an unsigned LEB128 and a different number in them.
    /// `Leb128 { signed: true }` sign-extends instead, which is a third
    /// answer again: the three read 0x01 as 1, -1 and 1, and 0x03 as 3, 3 and
    /// -2. Nothing but the type says which a file meant, so a format that
    /// zigzags has to say so.
    ///
    /// What Thrift's compact protocol writes every i16, i32 and i64 as, and
    /// what protobuf calls `sint32` and `sint64`. Both do it for the same
    /// reason: LEB128 spends a byte per seven bits of magnitude, and a small
    /// negative number sign-extended is every bit set, which is ten bytes to
    /// say -1.
    Zigzag,
    /// EBML's big-endian variable-size integer. The first set bit says how
    /// many bytes the field occupies. Element IDs keep that marker as part of
    /// their value; element sizes remove it.
    EbmlVint { strip_marker: bool },
    /// MIDI's variable-length quantity: seven bits per byte, most significant
    /// group first, high bit set on every byte but the last. LEB128 packs the
    /// same seven bits the other way round, so it cannot stand in for this.
    Vlq,
    /// Fixed-point: `bits` wide with `frac` fraction bits, so MP4's 16.16 rate
    /// of 0x00010000 reads as 1.
    Fixed { bits: u32, frac: u32, endian: Endian, signed: bool },
    /// Fixed bytes that must match.
    Magic(Vec<u8>),
    /// Raw bytes of computed length (in bytes).
    Bytes(Expr),
    /// Text. `StrLen` says how far it runs, `enc` says what the bytes mean.
    Str { len: StrLen, enc: Encoding },
    /// A number written as digits: the text is the value. `StrLen` says how
    /// far it runs, the same as text does, and `radix` says what the digits
    /// are worth.
    ///
    /// Reading it as text and letting an expression have the bytes would not
    /// do. A field used as a number is its bytes as one, so `408` would come
    /// out as 0x343038, which is 3,355,192 and points nowhere near the table
    /// a PDF asked for. The parse has to happen where the field is read, so
    /// that what a pointer list is handed is the number the file wrote.
    ///
    /// Leading zeros are how a format keeps such a field a fixed width, so
    /// they are read and not complained about. A run of digits with anything
    /// else in it is an error, since a number half read is worse than none.
    TextInt { len: StrLen, radix: u32 },
    Struct(Arc<StructDef>),
    Array { elem: Box<Ty>, count: Expr },
    Repeat { elem: Box<Ty>, until: Until },
    /// Children placed at offsets read from an earlier array of numbers,
    /// rather than one after another. Element `i` starts at
    /// `anchor + adjust + offsets[i]`, so the children can be in any order and
    /// need not fill the space. The list itself runs from where it is declared
    /// to the end of its container, which is the region those offsets point
    /// into; declare it last. Anything no child covers reads as a gap.
    /// `field` reaches into `offsets` when its elements are structures: a GGUF
    /// tensor table holds each offset inside a record, not as a bare number.
    /// With `to_next`, a child runs to the start of the next child above it
    /// (or the end of the list), for formats that store no per-child size.
    /// With `skip_zero`, an offset of zero points at nothing too, which is
    /// what a format writes in a fixed-size table of pointers for the entries
    /// it has nothing for: a Minecraft region keeps room for 1024 chunks and
    /// writes zero for every one the world has not reached yet.
    /// With `skip_missing`, an entry of `offsets` with no such field points at
    /// nothing rather than making the list unreadable: it keeps its place
    /// among the children and covers no bytes. A safetensors header holds the
    /// file's own metadata among the tensors, and no weights belong to it.
    PointerList {
        offsets: Arc<str>,
        field: Arc<[String]>,
        anchor: Anchor,
        adjust: Expr,
        elem: Box<Ty>,
        to_next: bool,
        skip_missing: bool,
        skip_zero: bool,
    },
    /// A flat list of elements found by following pointers, one to the next.
    ///
    /// `PointerList` places its children at offsets read from a table written
    /// before them, which is what a format with a directory does. A format
    /// with no directory writes the offset of the next record inside the
    /// record before it, and there is no table anywhere: a CDF's attributes
    /// are a chain, its variables are a chain, and each attribute's entries are
    /// a chain of their own. Written as nesting, the only shape that could hold
    /// it before, a file with two hundred attributes is a tree two hundred
    /// deep, and the two hundredth is behind two hundred rows a reader has to
    /// open one at a time. It is a list, and this is what says so.
    ///
    /// `first` is where the first element is, in bytes from `anchor`; `next`
    /// is the path to the field of an element that holds where the one after
    /// it is, in the same terms. Each element is placed at its own offset, the
    /// way an `At` is, so the children are scattered and need not be in order.
    ///
    /// A path rather than a name, for the same reason [`Expr::Elem`] takes
    /// one: a format that wraps every record in a size and a type keeps the
    /// forward pointer inside the wrapper, and a CDF's is `body.adr_next`.
    ///
    /// **Where it stops.** A chain is written by a program that could crash
    /// halfway, and a file that has been truncated or corrupted must not take
    /// the reader with it. So the walk ends at whichever of these comes first:
    ///
    /// - an offset of zero, which is how every format that has one of these
    ///   says "no more". A chain whose first element is genuinely at byte zero
    ///   of the file cannot be written down here, and no format writes one:
    ///   byte zero is where the magic is.
    /// - an offset of all ones, for the width of the `next` field. That is the
    ///   other way a format says it, and a `u32` of 0xffffffff is not an
    ///   offset four gigabytes into a file that is not four gigabytes long.
    /// - an offset already visited, which is a ring. Following one is not slow
    ///   but endless.
    /// - an offset at or past the end of the file.
    /// - [`CHAIN_CAP`] elements, so a file that is neither a ring nor finished
    ///   still answers.
    ///
    /// The list itself covers no bytes where it is declared, like an `At`: what
    /// covers bytes is its elements, wherever they turned out to be.
    ///
    /// `adjust` is added to every offset, the first and each `next` alike, the
    /// same way a [`Ty::PointerList`] and a [`Ty::Gather`] adjust theirs. It is
    /// nought for a chain read where the format wrote it, and what a chain read
    /// somewhere else needs: a compressed CDF holds everything after its
    /// eight-byte signature and nothing else, so the whole of one unpacks into
    /// a run whose first byte is the file's ninth, while every offset inside it
    /// still counts from the file's first. Without this the chains in such a
    /// run land eight bytes late, which is the middle of the record before.
    ///
    /// The tests for whether the walk is over are made on the offset as it was
    /// written: nought still means "no more" and all ones still means it, so a
    /// chain that ends does not come alive because an adjustment moved it.
    Chain { first: Expr, next: Arc<[String]>, elem: Box<Ty>, anchor: Anchor, adjust: Expr },
    /// A flat list of elements placed at offsets read from records the
    /// template walks to, wherever those records are.
    ///
    /// `PointerList` reads its offsets from one list declared beside it, and
    /// `Chain` from the element before. Neither reaches a format whose offsets
    /// are spread through a structure several lists deep. A FITS binary table
    /// keeps a variable-length array in a heap after its rows, and what places
    /// one is a descriptor, a count and an offset, in a column, in a row: every
    /// row has one per such column, and all of them point into the one heap.
    /// Parquet places its pages the same way from inside the footer, from a
    /// column chunk inside a row group inside a list. An `At` under every
    /// descriptor puts each array somewhere, but under the descriptor, four
    /// levels into a row, where the heap as a region has no children and every
    /// byte of it reads as a gap. The heap is a list, and this is what says so.
    ///
    /// `from` is the walk to the records, one [`Step`] at a time. Child `i`
    /// starts `anchor + adjust + offset` bytes in, with `offset` worked out in
    /// record `i` as if it were that record's last field, so it may name any
    /// field of the record and anything the record could name. Children are
    /// numbered in the order the walk found their records, and placed like an
    /// `At`'s child, so they need not be in order in the file and need not
    /// fill it. Anything between them is a gap.
    ///
    /// What a child is read as may ask its own record too, with
    /// [`Expr::Placer`]: a heap array is as long as its descriptor's count
    /// says, and nothing in the heap says it.
    ///
    /// A record whose offset does not read, or reads as somewhere outside the
    /// room the list has, is passed over rather than taking the list with it:
    /// a table cell with no descriptor in it is a cell, not a broken file. With
    /// `skip_zero`, an offset of zero is passed over too, which is how a format
    /// writes an optional pointer it has nothing for.
    ///
    /// The list covers no bytes where it is declared, as a `Chain` does, unless
    /// a `Sized` round it gives it a region: a FITS heap is `PCOUNT` bytes
    /// whether or not every one of them belongs to an array. The walk stops at
    /// [`CHAIN_CAP`] children and carries on across goes, the way a chain's
    /// does.
    Gather { from: Arc<[Step]>, offset: Expr, anchor: Anchor, adjust: Expr, elem: Box<Ty>, skip_zero: bool },
    /// SQLite's variable-length integer: seven bits per byte, most significant
    /// group first, up to nine bytes, where a ninth byte contributes all eight
    /// of its bits. `Vlq` stops at four bytes and never does that, so it
    /// cannot stand in.
    SqliteVarint,
    /// 7z's NUMBER: the first byte says in its top bits how many bytes follow,
    /// those bytes are the bottom of the value written low byte first, and
    /// whatever is left of the first byte is the top of it.
    ///
    /// The count is unary from the top: a first byte of `0xxxxxxx` has no
    /// bytes after it and seven bits of value, `10xxxxxx` has one after it and
    /// six bits above that one, and `11111111` has eight after it and none of
    /// its own. So the same number may be written more than one way and the
    /// short form is the one an archiver picks.
    ///
    /// None of the four varints already here reads it. LEB128 and MIDI's VLQ
    /// spend a bit a byte on the count and put the groups in an order this
    /// does not use; EBML counts in leading zeros and is big-endian
    /// throughout; SQLite's is seven bits a byte, most significant first. Read
    /// as any of them, `81 9f` is a different number from 415, which is the
    /// kind of wrong that places a field somewhere plausible and empty.
    SevenZipNumber,
    /// A field of no bits whose contents are read somewhere else: `inner`,
    /// placed at `at` bytes from `anchor`, with nothing of it where the field
    /// itself is declared.
    ///
    /// This is what a header pointing at a table needs. A `PointerList` places
    /// children at offsets read from an earlier field, so the offsets have to
    /// be read before the bytes they point at; a WAD keeps its directory at
    /// the end of the file and says in the header where it is. Reading the
    /// directory here, at no cost in bytes, puts the offsets in hand while the
    /// cursor is still at the front, and the list of lumps can then be
    /// declared over the region they sit in.
    ///
    /// `anchor` is what the offset is counted from, the same three choices a
    /// `PointerList` has. A WAD counts from the start of the file and means
    /// it. A TIFF counts from the start of the TIFF, which is the same place
    /// until the TIFF is inside something else: the EXIF block of a JPEG is a
    /// whole TIFF file written into a segment partway through, and every
    /// offset in it counts from where that copy begins. `Anchor::Window` is
    /// the nearest `Sized` around the field, and falls back to the start of
    /// the file when there is none, so the one layout serves both.
    ///
    /// The field advances nothing, so what follows it is placed as if it were
    /// not there. Its one child is the only thing that covers bytes.
    ///
    /// A structure is still as long as its last field ends, and what this
    /// points at may be past that. The cursor lands in it anyway: every
    /// stretch an `At` puts somewhere is indexed as it is walked, and `locate`
    /// asks that index for a bit outside what the root covers. Without it an
    /// HDF5 file would answer for its first ninety-six bytes and for nothing
    /// else, since every object in one is reached by address. See
    /// `eval::placed`.
    At { anchor: Anchor, at: Expr, inner: Box<Ty> },
    /// Occupies exactly `size` bytes; `inner` is parsed within that window.
    Sized { size: Expr, inner: Box<Ty> },
    /// Where the offsets under it count from, and nothing else: it takes no
    /// bytes, bounds nothing and reads as whatever is inside it. An
    /// [`Anchor::Origin`] anywhere below counts from here.
    ///
    /// A format written into the middle of another file is the whole reason
    /// for it. An HDF5 file may sit behind a user block — that is what a
    /// MATLAB 7.3 file is, 512 bytes of MAT header and then the superblock —
    /// and every address in it counts from where the superblock begins. On its
    /// own the file starts at nought and this changes nothing.
    Origin { inner: Box<Ty> },
    /// The same, in bits.
    ///
    /// For a field whose width the format states in bits and which no integer
    /// type describes: a deflate block's `bfinal` is one bit and its value is
    /// not read out of that bit but out of the trace. See [`Ty::Traced`].
    SizedBits { bits: Expr, inner: Box<Ty> },
    /// Pick a type by the value of `on`; falls back to `default`. The cases
    /// are shared rather than owned: resolving a field clones its type, and
    /// a switch with thirteen cases is cloned once per element of a list
    /// that may run to millions.
    Switch { on: Expr, cases: Arc<[(i128, Ty)]>, default: Arc<Ty> },
    /// A field that is there only while `cond` comes to something other than
    /// zero, and is not there at all when it comes to zero.
    ///
    /// Not there means not there: no bytes, no children, no value, and a row
    /// that says the field is absent rather than one that says it is empty.
    /// Nothing after it moves, because a field of no bytes moves nothing.
    ///
    /// A [`Ty::Switch`] on the same expression with one case and a default of
    /// no bytes reads the same bytes and says something else. It puts a switch
    /// in the type column where the format says "if", it leaves an empty run
    /// of bytes where the format has nothing at all, and a reader counting the
    /// fields of a record gets a row for every field that is not in it. That
    /// is the idiom this replaces.
    ///
    /// `cond` is worked out where the field was declared and in the frame the
    /// field would have been read in, the same as a switch's expression is: it
    /// may name any earlier sibling, look at the bytes about to be read, and
    /// ask what room is left.
    ///
    /// Room is not part of the question. [`Ty::if_room`] and
    /// [`Ty::present_if`] are the ones that ask whether a container still has
    /// space, which is a different thing a format does and still theirs.
    When { cond: Expr, inner: Box<Ty> },
    /// An integer type whose values have names.
    Enum { inner: Box<Ty>, def: Arc<EnumDef> },
    /// An integer type whose bits have names.
    Flags { inner: Box<Ty>, def: Arc<FlagsDef> },
    /// Text read as the JSON it holds, so that every value inside it is a
    /// node of its own at the bytes it is written at. A safetensors file is a
    /// JSON header and then the weights that header describes, and reading the
    /// header as one long string would leave the file's whole structure inside
    /// a single row.
    ///
    /// A template writes `Ty::json()`, which is the whole text; the shapes
    /// below that are what the values found inside it are given.
    /// The schema is what the format knows about the values it will find:
    /// a Claude Code theme's `overrides` holds colours, and saying so is the
    /// difference between a row typed `colour` and a row typed `string`.
    /// Nothing about the parse changes; only the name the type column shows.
    Json(json::Shape, Option<Arc<JsonSchema>>),
    /// The object a pickle builds, read out of the file by a Familiar Pickle
    /// Form rather than by running the stack machine, so that every value in
    /// it is a node of its own at the bytes it was written at.
    ///
    /// The same idea as [`Ty::Json`] and for the same reason: a parser in Rust
    /// hands back a tree with a place for every value, and the evaluator
    /// places the tree's nodes instead of walking a declaration. A template
    /// writes [`Ty::pickle`], which is the whole file; the shapes below that
    /// are what the nodes found inside it are given, and a leaf is given the
    /// ordinary type its bytes are so that it reads, edits and displays like
    /// any other field. See [`crate::formats::pickle::familiar`].
    Pickle(PickleShape),
    /// Pick a type by the text of an earlier field, for a format that names
    /// its types in words rather than in numbers: a safetensors tensor says
    /// `"dtype": "F8_E4M3"`. `on` names the field, the way `Switch` does with
    /// a number.
    Match { on: Expr, cases: Arc<[(String, Ty)]>, default: Arc<Ty> },
    /// One machine instruction, as long as the machine says it is. What that
    /// length is, is only known by decoding: on x86 it is anywhere from one
    /// byte to fifteen, and even on a machine whose instructions are all four
    /// bytes it takes the decoder to say whether these four are one at all.
    /// See [`crate::code`].
    Insn { isa: crate::code::Isa },
    /// A type from the template's table, by name. This is what makes a format
    /// whose boxes contain boxes expressible: the type refers to itself.
    Named(Arc<str>),
    /// A compressed run, read as what it holds. The field keeps the bytes it
    /// has in the file and the length it has in the file; `inner` is read over
    /// the bytes that come out of it, in an address space of its own that
    /// starts at zero.
    ///
    /// Wrap it in a [`Ty::Sized`] to say how long the compressed run is: this
    /// has no length of its own, because a compressed stream's length is never
    /// something the stream says.
    ///
    /// Nothing inside is editable, there is no mapping from a decoded byte
    /// back to the file, and a stream too large or too broken to open reads as
    /// the bytes it is with a note saying why. See [`crate::codec`].
    Decoded { codec: Packing, inner: Box<Ty> },
    /// One stream the file keeps in several runs, read as what it holds.
    ///
    /// A PDB stream is a list of block numbers, and the blocks are wherever
    /// the writer found room: its bytes are in the file, in order, and are no
    /// run of the file. A BAM is one stream of records written through BGZF,
    /// cut every 64 KB whether or not a record ends there, so a record can
    /// start in one gzip member and finish three members on. Neither is a
    /// `Decoded` over one run, and neither reads as anything until the pieces
    /// are joined. This joins them.
    ///
    /// Zero bits where it is declared, like a [`Ty::Gather`]. `from` walks to
    /// the runs the same way a gather walks to its records, and each place the
    /// walk lands is one part, in the order the walk found it. A part that
    /// lands on a `Decoded` field is what that field unpacks to; a part that
    /// lands on anything else is that field's own bytes. The one child,
    /// `inner`, is read in a space of its own made of the parts end to end,
    /// starting at zero, the way a stream's contents are.
    ///
    /// `part_len` is how many bytes a part comes to, worked out one past the
    /// last field of the structure the run is a field of, which is the frame
    /// a gather's offset is worked out in. A BGZF member writes that number in
    /// its trailer, so a stream of sixteen thousand members is measured
    /// without inflating any of them. Leave it out and a stored part is as
    /// long as it is, and a packed one is unpacked to find out.
    ///
    /// `len` is the stream's total where the format writes one down, worked
    /// out where the node is declared; the last part is cut there. A PDB
    /// stream fills whole blocks and says how much of the last one is stream.
    ///
    /// Nothing is unpacked until it is read, and what is unpacked is kept in a
    /// cache of a few megabytes that forgets the part read longest ago. The
    /// total has to be known before anything inside is placed, since a run
    /// to the end of its room needs to know where the end is, so opening one
    /// walks to every part, which for a packed stream is every member's
    /// header and trailer and none of its deflate.
    ///
    /// A field inside that lies wholly in one stored run of the file writes to
    /// that run; nothing else inside is editable. See `eval/stitch.rs`.
    ///
    /// `at` places each part by a number the file gives it rather than after
    /// the part before. A Proxmark3 dump keys its blocks by block number, may
    /// write them in any order, and may leave some out; joined end to end, a
    /// missing block would move every block after it down. With `at`, the
    /// part goes at the byte `at` comes to, worked out with the run the walk
    /// landed on as the frame, so [`Expr::JsonKey`] there is the block's key.
    /// `part_len` is then the slot each part may fill, worked out in the same
    /// frame: a longer part is cut to it, and a shorter one leaves the rest of
    /// its slot unread when a part comes after it. Bytes no part gives are
    /// holes, which read as missing rather than as zeroes, and so is the slot
    /// of a part whose run will not decode. Two parts claiming the same bytes
    /// keep the first in file order. A part whose `at` will not work out, such
    /// as a key that is not a number, places nothing. The stream is as long
    /// as `len` or the end of the furthest part, whichever is more.
    Stitched { from: Arc<[Step]>, part_len: Option<Expr>, len: Option<Expr>, inner: Box<Ty>, at: Option<Expr> },
    /// A type whose shape is not in the template but in the file: looked up
    /// when the node is read, from descriptions the file carries of its own
    /// records.
    ///
    /// A ROOT `TTree` is the case that needs it. What the object's bytes are
    /// is the order `TTree::Streamer` wrote them in, and that order is written
    /// down in the same file, in the `StreamerInfo` record, as a list of
    /// member descriptions per class and version. A template built in Rust
    /// cannot say it, since the layout of a `TTree` of version 19 and one of
    /// version 20 differ and the file says which it has. Everything a template
    /// can do with a switch stops at the cases someone wrote out; this is a
    /// switch whose cases are in the file.
    ///
    /// `kind` names the [`SchemaBuilder`] the format registered with
    /// [`Template::with_schema`], which is the Rust that knows how a
    /// description reads as a type. `table` is the walk to the description
    /// records, the same walk a [`Ty::Gather`] takes to its records, and is
    /// taken only if the builder asks for them: a kind whose own descriptions
    /// are written in types it knows by heart answers those without touching
    /// the file. `key` is which description this node is, worked out in the
    /// frame the node is read in, the way a switch's expression is.
    ///
    /// What the builder makes is kept per kind and key, and per field the
    /// walk starts from, so a thousand branches of one class are one build
    /// and two files read in one evaluator are two. The key need not say
    /// where the node is. A type it makes may hold more of these,
    /// which is how an object holding objects is read: each is built when its
    /// own node is read, never all at once. A description that is being read
    /// with itself is refused by name rather than followed.
    ///
    /// No bits of its own: it reads as whatever it was built as.
    Schema { kind: Arc<str>, table: Arc<[Step]>, key: Arc<[KeyPart]> },
    /// Fields laid out from what the decoder read, rather than from what a
    /// template says.
    ///
    /// The one type in the IR whose children are not written down anywhere.
    /// A deflate stream's structure cannot be: how many blocks there are, how
    /// long each one's tables are, and how many symbols follow depend on what
    /// the Huffman codes turn out to say, and nothing short of decoding it
    /// finds out. So the decoder writes down what it read (see
    /// [`crate::codec::Trace`]) and this reads the fields back off that.
    ///
    /// It appears as the second child of a [`Ty::Decoded`] node, over the same
    /// bits as the run, and only when the codec's trace has blocks in it. The
    /// first child is still what came out of the stream: payload first,
    /// machinery second.
    ///
    /// Nothing here is editable and nothing is read from the file twice: every
    /// value shown is the value the decoder used.
    Traced { part: TracedPart },
    /// One entropy-coded symbol, read as the bits it is written in: a string
    /// of noughts and ones, as wide as the [`Ty::SizedBits`] around it.
    ///
    /// What a deflate literal *is*, in the file, is a Huffman code and nothing
    /// else. The byte it stands for is not written anywhere near it; it is
    /// what the block's code table says those bits mean. So the byte belongs
    /// in the node's name, where a reading belongs, and the value column holds
    /// the one thing that is actually in the file at that offset. Before this
    /// the node was a record with a `kind` and a `value` in it, both no bits
    /// wide, which put two inferences in the column a reader checks against
    /// the bytes.
    ///
    /// `name` because the node is not always one code. A deflate match spans a
    /// length code, that code's extra bits, a distance code and *its* extra
    /// bits, with no boundary between them that a template could name, and
    /// calling that one Huffman code would be false. See
    /// [`crate::eval::traced`].
    ///
    /// `width` is where the number of bits came from, which the wrapper cannot
    /// work out: a literal is nine bits either because RFC 1951 fixed the
    /// widths of a fixed block or because this block's own code-length table
    /// chose nine, and those are different answers to the reader's question.
    ///
    /// Not editable. One code cannot be rewritten on its own: the bits mean
    /// what the block's table says, and a different code is a different width,
    /// which moves every code after it.
    CodeBits { name: Arc<str>, width: crate::eval::Sizing },
    /// A picture's pixels, each one a field at the bits it is stored in and
    /// numbered by where it is in the picture: child `i` is the pixel in
    /// column `i % width` of row `i / width`, whatever order the run keeps
    /// them in.
    ///
    /// A picture stored a row at a time is an array of rows and needs none of
    /// this. An interlaced one is not in picture order at all. Adam7 writes a
    /// PNG as seven smaller pictures one after the other, the first holding
    /// every eighth pixel of every eighth row and the last every odd row, so
    /// the pixel at column 13 of row 9 is in the sixth of them, and nothing
    /// that places children one after another reaches it. Putting the pixels
    /// back is a permutation rather than a decoding: every bit comes out as it
    /// went in, only somewhere else. So it is not a codec, whose trace runs
    /// through its output in order, but a list whose children are placed by
    /// arithmetic, the way a [`Ty::Gather`] places its records by offsets.
    ///
    /// `order` is how the run keeps them: [`RasterOrder::Rows`], top row first
    /// and each row left to right, or [`RasterOrder::Adam7`], pass by pass and
    /// each pass the same way. Every row starts on a whole byte, and in Adam7
    /// every row of every pass does, which is how PNG writes pixels narrower
    /// than a byte; the bits that pad a row out belong to no pixel.
    ///
    /// `bits_per_pixel` is how far apart the pixels are, and is its own number
    /// rather than the size of `pixel` because the size of a type is not
    /// always known before one is read: a PNG pixel is a switch on the colour
    /// type over samples as wide as the bit depth, and the placing has to be
    /// done first. A `pixel` wider than this is refused where it is read.
    ///
    /// The raster covers every byte its rows take from where it is declared,
    /// padding and all, so it reads as one region like any other list. The
    /// three expressions are worked out where it is declared. See
    /// [`crate::codec::scanlines::Geometry`], which does the arithmetic here
    /// and for the codec that unfilters the same rows.
    Raster { width: Expr, height: Expr, bits_per_pixel: Expr, order: RasterOrder, pixel: Box<Ty> },
}

/// How a run was packed: the codec, and where the numbers it needs are.
///
/// Nearly every codec is the same arithmetic wherever it appears, so naming it
/// is the whole of what a template has to say, and [`Packing::Fixed`] is what
/// thirty of the thirty-one declarations in here are. LZMA1 is the exception
/// that made this an enum: a 7z coder writes the literal-context bits, the
/// dictionary size and the unpacked size *into the header*, so the numbers are
/// fields of the file and two archives from the same archiver can differ. A
/// codec fixed when the template was built cannot carry them, which is why 7z
/// stopped at the description of its own compressed header and never reached
/// the names inside it.
///
/// The expressions are worked out where the `Decoded` node stands, the way a
/// size or a count is, so they may name a field declared before it or one it
/// sits inside. That is not [`Check`]'s rule, which looks one past the last
/// field of the structure: a check is nearly always written in front of what
/// it seals, and a packed run is placed by what came before it.
#[derive(Debug, Clone, PartialEq)]
pub enum Packing {
    /// A codec whose settings are a property of the format rather than of the
    /// file: deflate is deflate, and a template naming it has said everything.
    Fixed(crate::codec::Codec),
    /// Raw LZMA1, with the three numbers it does not carry named as fields.
    ///
    /// `unpacked` is how much comes out where the container states it. Leave
    /// it out only for a stream that ends at a marker; a 7z one does not, and
    /// a decoder told the size is unknown reads on into whatever follows.
    Lzma1 { props: Expr, dict_size: Expr, unpacked: Option<Expr> },
    /// One RAR 5 entry, with the two numbers its stream does not carry.
    ///
    /// `dictionary` is the four-bit code the file header writes, counting
    /// powers of two up from 128K, and is how far back a match may reach.
    /// `unpacked` is what the entry comes to, and RAR needs telling: there is
    /// no end-of-stream marker anywhere in the format, so a decoder not given
    /// this cannot tell a file that finished from one that was cut off.
    Rar5 { dictionary: Expr, unpacked: Expr },
    /// A PNG image's scanlines, with the five numbers from its header that say
    /// how long each row is and what order the rows come in.
    ///
    /// Not a codec's settings so much as the image's shape. A row is as many
    /// bytes as the width times the bits a pixel takes, rounded up, and the
    /// bits a pixel takes are the depth times the samples its colour type has:
    /// three for RGB, one for a palette index. An interlaced image is seven
    /// passes of different widths. So the same stream reads as rows of 97
    /// bytes in one file and 4,097 in the next, and only the header says
    /// which. [`crate::codec::Codec::PngUnfilter`] fixes one row length when
    /// the template is built, which is right for a cartridge and for nothing
    /// else.
    ///
    /// A depth the colour type does not allow, or a colour type or interlace
    /// method the specification does not define, leaves the run as bytes and
    /// says the settings could not be worked out: a decoder that guessed would
    /// be reading pixels out of the wrong places.
    ///
    /// Behind a pointer because five expressions held in place would make
    /// every `Ty` half as large again, and a `Ty` is on the stack in every
    /// frame a nested field recurses through.
    PngScanlines(Arc<PngHeader>),
    /// One scan of a baseline JPEG, decoded with the segments the image wrote
    /// before it. See [`crate::codec::Codec::JpegBaseline`].
    ///
    /// `segments` is where the image's segments start, as a byte of the space
    /// the run is read in: the one after the start-of-image marker. Everything
    /// from there to the run is handed to the decoder as the bytes it is,
    /// which is every earlier segment and the scan's own header, and the
    /// decoder reads its frame, its Huffman tables, its restart interval and
    /// which tables the scan names by id out of them.
    ///
    /// Bytes and not expressions, for three reasons. What the decoder needs is
    /// tables, and an expression here comes to one number: a Huffman table is
    /// sixteen counts and up to 256 symbols, and a scan names up to eight of
    /// them. Which table a scan means is a lookup by class and id among every
    /// table defined before it, the latest winning, across segments of a list
    /// the scan sits inside, and no expression reaches back through the list
    /// it is in to search it. And the segments are already the settings,
    /// written in T.81's own layout; the template reads the same bytes by the
    /// same layout to show them, and the decoder reading them again is one
    /// reading of a table in two places, not two readings that could differ.
    /// Where a table in the listing and a table the decoder used are the
    /// same bytes, a reader can be sent from one to the other.
    ///
    /// An offset rather than a name, because a JPEG's segments are a list the
    /// scan is an element of, and a name looked up from inside that list finds
    /// nothing declared before it. A JPEG read at the top of a file or of a
    /// stream starts at byte 0 of its space, so the template says 2.
    JpegScan { segments: Expr },
}

/// Where a PNG's header keeps the five numbers its scanlines are shaped by.
/// See [`Packing::PngScanlines`].
#[derive(Debug, Clone, PartialEq)]
pub struct PngHeader {
    pub width: Expr,
    pub height: Expr,
    pub bit_depth: Expr,
    pub color_type: Expr,
    pub interlace: Expr,
}

impl Packing {
    /// What to call it, without reading a byte. The name is a fact about the
    /// packing and not about the numbers, so this answers for a run whose
    /// settings have not been worked out and for one that will not open.
    pub fn as_str(&self) -> &'static str {
        match self {
            Packing::Fixed(c) => c.as_str(),
            Packing::Lzma1 { .. } => "lzma",
            Packing::Rar5 { .. } => "rar5",
            Packing::PngScanlines(_) => "png scanlines",
            // What the run is, whichever kind of scan it turns out to be: a
            // progressive one is refused by name, and calling it baseline in
            // the type column beside that would say two things at once.
            Packing::JpegScan { .. } => "jpeg scan",
        }
    }
    /// What the codec does to the bytes, without reading a byte. The packings
    /// with settings read from the file are the codecs of the same names. See
    /// [`crate::codec::Codec::kind`].
    pub fn kind(&self) -> crate::codec::CodecKind {
        use crate::codec::CodecKind;
        match self {
            Packing::Fixed(c) => c.kind(),
            Packing::Lzma1 { .. } | Packing::Rar5 { .. } | Packing::JpegScan { .. } => CodecKind::Compression,
            Packing::PngScanlines(_) => CodecKind::Filter,
        }
    }
    /// Whether the bytes come out as they went in, so a reader can be sent to
    /// them where they sit rather than to a stream standing in for them.
    pub fn is_stored(&self) -> bool {
        matches!(self, Packing::Fixed(crate::codec::Codec::Stored))
    }
}

/// The order a [`Ty::Raster`] keeps its pixels in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RasterOrder {
    /// A row at a time from the top, each row left to right and starting on
    /// a whole byte.
    Rows,
    /// Adam7's seven passes, one after the other, each a smaller picture kept
    /// a row at a time. See [`crate::codec::scanlines::ADAM7`].
    Adam7,
}

impl RasterOrder {
    pub fn as_str(self) -> &'static str {
        match self {
            RasterOrder::Rows => "rows",
            RasterOrder::Adam7 => "adam7",
        }
    }
}

/// Which level of a trace a [`Ty::Traced`] node stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TracedPart {
    /// Every block the decoder found, one child each.
    Blocks,
    /// One block: its header and its tables, and then its symbols.
    Block(u32),
    /// The symbols of one block, one child each. Kept apart from the block so
    /// a run of a hundred thousand literals is one row that opens rather than
    /// a hundred thousand rows in the way of the tables above them.
    Symbols(u32),
    /// One of a block's own pieces, and its codes, one child each: one 8×8
    /// block of a JPEG MCU. A block whose trace has these lists them instead
    /// of a run of codes, with whatever steps come before the first and after
    /// the last beside them. See [`crate::codec::Unit`].
    Unit(u32),
}

/// The value a format writes to mean a slot nobody filled in. See
/// [`Ty::Nullable`].
#[derive(Debug, Clone, PartialEq)]
pub enum Unset {
    Int(i128),
    /// Compared exactly, which is what a sentinel needs and what makes it a
    /// sentinel: -12345.0 is a number a float holds exactly, and a file either
    /// wrote those thirty-two bits or wrote a measurement.
    Float(f64),
}

impl Unset {
    /// Whether this is the value that means nothing was filled in.
    pub fn matches(&self, v: &crate::eval::Value) -> bool {
        match self {
            Unset::Int(want) => v.as_int() == Some(*want),
            Unset::Float(want) => matches!(v, crate::eval::Value::Float(f) if f == want),
        }
    }
}

/// One part of the line a record reads as where a whole record has to fit on
/// one: which field it reads, and how much has to be said about it.
///
/// A cell in a table of records is a sentence about the record, twenty-odd
/// characters wide, with a screenful of its neighbours under it. So the line
/// holds what varies from one record to the next and leaves the rest to the
/// field tree: a space packet reads as `0xb3 · seq 4903 · 231 bytes`, and
/// that it is version 0, telemetry, and carries a secondary header is true of
/// nearly every packet in the capture and is one hover away.
#[derive(Debug, Clone, PartialEq)]
pub struct LinePart {
    /// The field this part reads. A field the shapes left out of a particular
    /// record is skipped rather than refused.
    pub field: Arc<str>,
    /// How the reading is worded, where the value alone would not say what it
    /// is. A word on its own goes in front: `seq` gives `seq 4903`. A pattern
    /// holding `{}` puts the reading where the braces are, which is what a
    /// unit needs: `{} MCUs` gives `240 MCUs`. Empty for a value that says
    /// what it is.
    pub word: Arc<str>,
    /// The one reading this field has that says nothing, left off the line
    /// when the field says it. Nearly every space packet is `unsegmented`,
    /// and a column of that word says only that the format has the field;
    /// the few that say `continuation segment` are the ones worth reading.
    /// Empty where every reading is worth having.
    pub quiet: Arc<str>,
    /// Another field of the record whose value the line shows for this part,
    /// where `field` holds a coded form of it: a VDIF header stores the frame
    /// length in units of 8 bytes, and the line shows the length in bytes from
    /// a computed field. The part still stands for the bits of `field`, so
    /// selecting it selects them. None: the line shows `field` itself.
    pub shows: Option<Arc<str>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructDef {
    pub name: String,
    pub fields: Vec<Field>,
    /// What this structure is, in the words of whoever wrote the format down.
    /// The same slot [`Field::doc`] is, one level up: a Kaitai type's `doc`
    /// describes the record, and a field's describes one thing in it.
    pub doc: Option<Arc<str>>,
    /// Which of this structure's fields names it. A RIFF chunk is identified
    /// by its `id`, not by the name of the field holding its contents, and
    /// nothing generic can work out which sibling that is: guessing at the
    /// first primitive child works for RIFF and fails on PNG, where the length
    /// comes before the type.
    ///
    /// A path rather than a name when the name is further in: `body.name`
    /// goes into the field called `body` and reads `name` there, through
    /// whatever `body` turned out to be, and `items.0` is the first element
    /// of a list. What names an RTF item is the word inside its control word,
    /// and what names a group is its first item, and neither is a field of
    /// the item itself.
    ///
    /// Where the path lands on a structure with a `named_by` of its own, that
    /// is followed too, so `body` alone names an item by whatever names the
    /// body. Where it lands on a structure that is only its `contents`, the
    /// contents are read, which is how a name a format wraps in a length is
    /// still the name. A path that reaches nothing, or reads as nothing,
    /// leaves the structure with the name it had.
    ///
    /// Several paths with `|` between them are tried in that order, and the
    /// first that reads as something is the name. A ZIP record is
    /// `body.name | signature`: the file name where the record holds a file,
    /// and what the signature says the record is where it does not.
    pub named_by: Option<String>,
    /// Which field is merely this structure's contents. Its name says nothing
    /// the structure has not already said, so the linear views leave it out of
    /// the trail: `sections[9] code` beats `sections[9] code, body`. The field
    /// tree keeps it, because there it is a row the reader opens.
    pub contents: Option<String>,
    /// What one of these is called when they are counted: a run of quantised
    /// weights is `97,280 blocks`, not `97,280 items`. Only the format knows
    /// the word, so only the format sets it; without one, a list counts its
    /// children as items.
    pub unit: Option<Arc<str>>,
    /// Read this structure as one thing rather than as its fields. A wasm
    /// instruction is an opcode and its immediate, and splitting those across
    /// two rows says less than one row saying `local.get 0`. Only the linear
    /// views honour it: `locate` still walks inside, so the cursor keeps its
    /// bit precision and the field tree still opens the structure up.
    pub inline: bool,
    /// Every field starts where the structure does, and the structure is as
    /// long as its longest field. What a C `union` is.
    ///
    /// Ordinarily a field starts where the one before it ended, and that is
    /// nearly always what a format means. A union means the other thing: one
    /// stretch of bytes with several readings laid over it, which is how a
    /// record whose shape depends on a tag elsewhere is written down when the
    /// writer did not want a `Switch`, and how a file describes the same four
    /// bytes as a colour and as a word.
    ///
    /// Only the *first* field's bytes are counted towards any total. The
    /// others are second readings of bytes the first already describes, the
    /// same as [`Field::aside`] marks one by hand, and counting them all would
    /// say a sixteen-byte union is sixty-four bytes of file. The first field
    /// rather than the longest, so that which reading is the accounted one is
    /// a fact about the declaration and not about the file; a union whose
    /// first field is the shorter one leaves the bytes past it uncounted,
    /// which is a smaller wrong than counting the same bytes four times.
    pub overlap: bool,
    /// Names a packing whose contents only the format can take apart, where
    /// the fields say where the packed bytes are but not what they hold. A
    /// ggml `q4_k` block is 256 weights in 144 bytes, packed in an order no
    /// template can describe; this is the hook the format's own unpacker is
    /// found by.
    pub packed: Option<Arc<str>>,
    /// What this holds is a cut through something longer, and reads as the
    /// bytes it is rather than as whatever those bytes look like the front of.
    ///
    /// A stream that says only "bytes" is opened as what the bytes turn out to
    /// be, so a gzip of a tar opens as a tar. One member of a gzip that has
    /// several is a piece of that tar, and its first thousand bytes are a
    /// tar header as much as the whole file's are; opened as a tar, it reads
    /// off the end of the piece. The piece is bytes, and the stream the
    /// pieces are joined into is the tar.
    pub cut: bool,
    /// Fields that are this structure's own machinery, whatever the shapes
    /// say. What a field decides is worked out from the template itself (see
    /// [`crate::machinery`]), and a field nothing reads still ends up here
    /// when it is plumbing all the same: a fragment counter, a free-block
    /// chain, a reserved word.
    pub machinery: Vec<Arc<str>>,
    /// Where the list this structure is an element of goes on, as a path from
    /// the element, for a list written in several blocks. An HDF5 object
    /// header too long for its first block has a continuation message, whose
    /// `body.messages` is the rest of the object's messages.
    ///
    /// [`Expr::Sibling`] then takes all the blocks as one list in no order.
    /// The HDF5 library puts a message wherever there is room, so a dataset's
    /// layout can be in the second block and its datatype in either, before or
    /// after the continuation message.
    pub continued_at: Option<Arc<[String]>>,
    /// Fields a listing shows shut when it first draws them: one row, its
    /// children a press away. A MIFARE Classic trailer's access bits read as
    /// four conditions, and the six nibbles they come from are shut under
    /// them. Every other field arrives as the listing's own rules say.
    pub shut: Vec<Arc<str>>,
    /// Fields a view offers to open wherever the cursor is in the file: a
    /// joined stream that takes up no bytes of the file, such as a Proxmark3
    /// dump's `memory`, so that the cursor can never land on it. Only the
    /// root's fields are looked at.
    pub open_anywhere: Vec<Arc<str>>,
    /// Fields that are the point, whatever the shapes say. A bitmap's width
    /// settles the stride of every row and is also the first thing a reader
    /// wants to know, and folding it behind the pixels would hide it.
    pub payload: Vec<Arc<str>>,
    /// Fields that hold a position in the file, though nothing in the template
    /// reads them as one. An ELF program header's `offset` is where its
    /// segment starts, and the template reads the sections rather than the
    /// segments. A view writes these in the base the addresses are in, the
    /// same as the positions [`crate::machinery::Positions`] works out.
    pub positions: Vec<Arc<str>>,
    /// What one of these reads as where a whole record has to fit on one line.
    /// Empty for a structure with no line of its own, which reads as its name.
    pub line: Vec<LinePart>,
    /// Whether this structure is only how an encoding writes something down,
    /// so that a path through it can be named without it. None for nearly
    /// every structure, which is a thing the format itself names. See
    /// [`EncodingStep`].
    pub encoding: Option<EncodingStep>,
    /// Whether this structure's `At` fields are reached through offsets that
    /// belong to its encoding, rather than through addresses a reader looks
    /// up. A FlatBuffers table reaches each of its fields through an
    /// offset in its vtable, and every string and nested table through an
    /// offset of its own: a one-line reading that said each address would be
    /// a row of addresses with the values between them, `name @+0x80 · string
    /// @+0x90 · f32`. With this set, a line says what is at the far end of
    /// each address and not where it is. The tree still shows every address.
    pub encoding_offsets: bool,
    /// What colour this structure is, when its fields are the samples of one.
    /// None for every structure that is not a colour. See [`Colour`].
    pub colour: Option<Colour>,
    /// Names for long paths that more than one field's expression goes
    /// through, for the template's text to write once and use. A reading aid
    /// and nothing more: the expressions still contain the path. See
    /// [`Ty::path_called`].
    pub paths: Vec<(Arc<str>, Expr)>,
}

/// A structure whose fields are the samples of one colour: which fields they
/// are, and how large a sample can be.
///
/// A palette entry, a pixel and a background colour are each three numbers in
/// a row, and three numbers are not a colour a reader can see. The template
/// knows which of its fields are red, green and blue, and nothing else does:
/// a view guessing from the names would paint every `r`, `g` and `b` in the
/// world. So the template says so, and every view that shows the structure
/// shows the colour beside it (see [`crate::eval::NodeInfo::colour`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Colour {
    /// The fields holding the colour: one for grey, or red, green and blue in
    /// that order.
    pub channels: Vec<Arc<str>>,
    /// The field holding how opaque the colour is, where it has one.
    pub alpha: Option<Arc<str>>,
    /// How many bits a sample's range is, where that is not the width of the
    /// field holding it. A PNG background colour is written in sixteen bits
    /// whatever the image's depth, and a grey of 3 in a four-bit image is
    /// light grey rather than nearly black. None: each sample's own width.
    pub depth: Option<Expr>,
}

impl Colour {
    /// Red, green and blue, in fields of those names.
    pub fn rgb() -> Colour {
        Colour::of(&["red", "green", "blue"])
    }

    /// One grey level, in a field called `grey`.
    pub fn grey() -> Colour {
        Colour::of(&["grey"])
    }

    /// The colour in the fields named, one for grey or three for red, green
    /// and blue.
    pub fn of(channels: &[&str]) -> Colour {
        debug_assert!(channels.len() == 1 || channels.len() == 3, "a colour is one grey or three channels");
        Colour { channels: channels.iter().map(|c| Arc::from(*c)).collect(), alpha: None, depth: None }
    }

    /// With how opaque it is, in the field named.
    pub fn alpha(self, field: &str) -> Colour {
        Colour { alpha: Some(field.into()), ..self }
    }

    /// With every sample ranging over `bits` bits rather than its field's own
    /// width.
    pub fn depth(self, bits: Expr) -> Colour {
        Colour { depth: Some(bits), ..self }
    }
}

/// A structure a path can be named through without naming it, because it is
/// how an encoding writes something down rather than something the format's
/// own specification has a name for.
///
/// Thrift's compact protocol writes a struct as a list of (id, value) entries,
/// so the field Parquet calls `meta_data.data_page_offset` is stored at
/// `fields[1].value.fields[7].value`. Both are true, and they answer different
/// questions: the first is the one in the specification, the second is how
/// the bytes hold it. A label names the field the first way and keeps the
/// second beside it (see `Origin::short` in `eval/origin.rs`).
///
/// The fields a mark names are usually the structure's `contents` and
/// `named_by`, and the mark is its own thing all the same, because those two
/// mean less. A RIFF chunk is named by its `id`, and a chunk called `LIST` is
/// not a field called `LIST` of the list it is in; a wasm section's `body` is
/// its contents, and `sections[9].body` without that step is `sections[9]`,
/// which is the section. And a structure can stop saying what its contents
/// are while the step is still only the encoding's: Parquet's `ColumnChunk`
/// adds a field beside its Thrift `fields`, so the list of fields is no longer
/// the whole of it, and is still how its members are stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodingStep {
    /// Stands for the field `through`: a Thrift struct for its list of fields,
    /// a Thrift list for its elements, a FlatBuffers offset for what it points
    /// at. The step into that field is left out, so an index into a list sits
    /// on the name of whatever holds the list.
    Wrapper { through: Arc<str> },
    /// One member of a record an encoding writes as a list of tagged entries:
    /// a Thrift field, a bencode dictionary entry. It is named by what its
    /// field `tag` reads as, in place of its index in the list, and the step
    /// into its field `through` is left out. A member whose tag reads as no
    /// name, such as a field id the schema does not know, keeps its stored
    /// steps.
    Member { tag: Arc<str>, through: Arc<str> },
}

impl EncodingStep {
    /// The field a label steps through without naming.
    pub fn through(&self) -> &str {
        match self {
            EncodingStep::Wrapper { through } | EncodingStep::Member { through, .. } => through,
        }
    }
}

/// Stops a debug build at a builder given the name of a field that the
/// structure does not have, with the structure and the name. The panic is
/// placed at the line of the format that called the builder.
///
/// Templates made from a Kaitai description, an ImHex pattern or a schema in a
/// file must never get here: whatever makes one checks the name first, with
/// [`StructDef::has_field`] or by taking it from the fields themselves.
#[cold]
#[inline(never)]
#[track_caller]
fn no_such_field(builder: &str, s: &StructDef, field: &str) {
    debug_assert!(false, "{builder}: the structure `{}` has no field called `{field}`", s.name);
}

/// The same for a builder called on a type that has no fields at all.
#[cold]
#[inline(never)]
#[track_caller]
fn not_a_structure(builder: &str, ty: &Ty) {
    debug_assert!(false, "{builder}: `{}` is not a structure, so it has no fields", ty.display_name());
}

/// The field each way of naming a structure starts at: `body` and `signature`
/// for `body.name | signature`. See [`StructDef::named_by`].
fn first_steps(path: &str) -> Vec<&str> {
    path.split('|').filter_map(|one| one.trim().split('.').next()).collect()
}

impl StructDef {
    /// Whether one of this structure's own fields is called `name`.
    pub fn has_field(&self, name: &str) -> bool {
        self.fields.iter().any(|f| &*f.name == name)
    }
}

impl Ty {
    /// One byte, which has no byte order. It is declared `Big` all the same,
    /// because a byte-wide field partway through a byte does have a bit order
    /// and MSB-first is the one every format that writes one of these means.
    /// See [`Endian`].
    pub fn u8() -> Ty {
        Ty::UInt { bits: 8, endian: Endian::Big }
    }
    pub fn u16(e: Endian) -> Ty {
        Ty::UInt { bits: 16, endian: e }
    }
    pub fn u32(e: Endian) -> Ty {
        Ty::UInt { bits: 32, endian: e }
    }
    pub fn u64(e: Endian) -> Ty {
        Ty::UInt { bits: 64, endian: e }
    }
    pub fn i32(e: Endian) -> Ty {
        Ty::Int { bits: 32, endian: e }
    }
    /// A number whose top bit is its sign. See [`Ty::SignMagnitude`].
    pub fn sign_magnitude(bits: u32, e: Endian) -> Ty {
        Ty::SignMagnitude { bits, endian: e }
    }
    /// An unsigned integer as many bits wide as `bits` comes to when the field
    /// is read. See [`Ty::UIntExpr`].
    pub fn uint_expr(bits: Expr, e: Endian) -> Ty {
        Ty::UIntExpr { bits: Box::new(bits), endian: e }
    }
    /// `inner`, reading as unset when it holds `sentinel`. See
    /// [`Ty::Nullable`].
    pub fn unset_int(inner: Ty, sentinel: i128) -> Ty {
        Ty::Nullable { inner: Box::new(inner), unset: Unset::Int(sentinel), name: None }
    }
    /// The same for a float slot, compared exactly.
    pub fn unset_float(inner: Ty, sentinel: f64) -> Ty {
        Ty::Nullable { inner: Box::new(inner), unset: Unset::Float(sentinel), name: None }
    }
    /// `inner`, reading as `name` when it holds `sentinel`: the word the
    /// format uses for that value, such as HDF5's "undefined".
    pub fn unset_int_named(inner: Ty, sentinel: i128, name: &str) -> Ty {
        Ty::Nullable { inner: Box::new(inner), unset: Unset::Int(sentinel), name: Some(Arc::from(name)) }
    }
    /// The same for a float slot, compared exactly.
    pub fn unset_float_named(inner: Ty, sentinel: f64, name: &str) -> Ty {
        Ty::Nullable { inner: Box::new(inner), unset: Unset::Float(sentinel), name: Some(Arc::from(name)) }
    }
    /// Unsigned fixed-point, e.g. `fixed(32, 16, Big)` for MP4's 16.16.
    pub fn fixed(bits: u32, frac: u32, endian: Endian) -> Ty {
        Ty::Fixed { bits, frac, endian, signed: false }
    }
    /// An eight-bit float. See [`Ty::F8`].
    pub fn f8(e4m3: bool) -> Ty {
        Ty::F8 { e4m3 }
    }
    pub fn leb_u() -> Ty {
        Ty::Leb128 { signed: false }
    }
    /// A zigzagged LEB128. See [`Ty::Zigzag`].
    pub fn zigzag() -> Ty {
        Ty::Zigzag
    }
    pub fn ebml_id() -> Ty {
        Ty::EbmlVint { strip_marker: false }
    }
    pub fn ebml_size() -> Ty {
        Ty::EbmlVint { strip_marker: true }
    }
    /// A field of no bits whose value is an expression.
    pub fn computed(e: Expr) -> Ty {
        Ty::Computed(e)
    }
    /// A field of no bits whose value is text found elsewhere in the file.
    /// See [`Ty::ComputedText`].
    pub fn computed_text(e: Expr) -> Ty {
        Ty::ComputedText(e)
    }
    /// A field of no bits whose value is a real number worked out from
    /// others. See [`Ty::ComputedReal`].
    pub fn computed_real(e: Expr) -> Ty {
        Ty::ComputedReal(e)
    }
    pub fn vlq() -> Ty {
        Ty::Vlq
    }
    pub fn bytes(len: Expr) -> Ty {
        Ty::Bytes(len)
    }
    pub fn utf8(len: Expr) -> Ty {
        Ty::text(StrLen::Fixed(len), Encoding::Utf8)
    }
    /// Text in a field of `size` bytes, ending at the first `pad` byte.
    pub fn utf8_padded(size: Expr, pad: u8) -> Ty {
        Ty::text(StrLen::Padded { size, pad }, Encoding::Utf8)
    }
    /// UTF-8 that ends at a NUL, which is part of the field.
    pub fn cstr() -> Ty {
        Ty::text(StrLen::Terminated { end: 0, or_end: false }, Encoding::Utf8)
    }
    pub fn text(len: StrLen, enc: Encoding) -> Ty {
        Ty::Str { len, enc }
    }
    /// A number written as decimal digits. See [`Ty::TextInt`].
    pub fn decimal(len: StrLen) -> Ty {
        Ty::TextInt { len, radix: 10 }
    }
    /// A number written as hexadecimal digits, which is how a cpio archive
    /// writes every number in its header. See [`Ty::TextInt`].
    pub fn hex_digits(len: StrLen) -> Ty {
        Ty::TextInt { len, radix: 16 }
    }
    /// A number written as octal digits, which is how an `ar` header writes a
    /// file's mode: a Unix mode is three digits of three bits and is read in no
    /// other base. See [`Ty::TextInt`].
    pub fn octal(len: StrLen) -> Ty {
        Ty::TextInt { len, radix: 8 }
    }
    /// The text in this field, read as the JSON it holds.
    pub fn json() -> Ty {
        Ty::Json(json::Shape::Doc, None)
    }
    /// The same, with what the format knows about the values inside it.
    pub fn json_as(schema: JsonSchema) -> Ty {
        Ty::Json(json::Shape::Doc, Some(Arc::new(schema)))
    }
    /// The whole file, read as the object a Familiar Pickle Form says it is.
    pub fn pickle() -> Ty {
        Ty::Pickle(PickleShape::Doc)
    }
    /// Pick a type by the text of the field `on` names.
    pub fn matches(on: Expr, cases: Vec<(&str, Ty)>, default: Ty) -> Ty {
        Ty::Match {
            on,
            cases: cases.into_iter().map(|(k, t)| (k.to_string(), t)).collect(),
            default: Arc::new(default),
        }
    }
    pub fn magic(b: &[u8]) -> Ty {
        Ty::Magic(b.to_vec())
    }
    pub fn structure(name: &str, fields: Vec<(&str, Ty)>) -> Ty {
        Ty::Struct(Arc::new(StructDef {
            name: name.to_string(),
            fields: fields
                .into_iter()
                .map(|(n, ty)| Field {
                    name: n.into(),
                    ty,
                    doc: None,
                    name_from: None,
                    elem_name_from: None,
                    holds: None,
                    aside: false,
                    unfolded: false,
                    checks: Vec::new(),
                    elem_check: None,
                    valid: None,
                    same_as: None,
                    time: None,
                    table: None,
                })
                .collect(),
            doc: None,
            named_by: None,
            contents: None,
            unit: None,
            inline: false,
            overlap: false,
            packed: None,
            cut: false,
            machinery: Vec::new(),
            continued_at: None,
            shut: Vec::new(),
            open_anywhere: Vec::new(),
            payload: Vec::new(),
            positions: Vec::new(),
            line: Vec::new(),
            encoding: None,
            encoding_offsets: false,
            colour: None,
            paths: Vec::new(),
        }))
    }
    /// This structure with `change` made to its field called `field`. What
    /// the builders below that say one thing about one field are made of.
    ///
    /// A name that no field here has is a mistake in the template: a
    /// misspelling, or a field of a structure inside this one. What was said
    /// about the field would be lost and nothing would show it, so a debug
    /// build stops there (see [`no_such_field`]). A release build leaves the
    /// type as it was.
    #[track_caller]
    fn with_field(self, builder: &str, field: &str, change: impl FnOnce(&mut Field)) -> Ty {
        let Ty::Struct(s) = self else {
            not_a_structure(builder, &self);
            return self;
        };
        let mut s = Arc::unwrap_or_clone(s);
        match s.fields.iter_mut().find(|f| &*f.name == field) {
            Some(f) => change(f),
            None => no_such_field(builder, &s, field),
        }
        Ty::Struct(Arc::new(s))
    }

    /// This structure after `change`, which is given `names`, each of them one
    /// of its fields. As strict about the names as [`Ty::with_field`].
    #[track_caller]
    fn with_names(self, builder: &str, names: &[&str], change: impl FnOnce(&mut StructDef, Vec<Arc<str>>)) -> Ty {
        let Ty::Struct(s) = self else {
            not_a_structure(builder, &self);
            return self;
        };
        let mut s = Arc::unwrap_or_clone(s);
        for name in names.iter().filter(|name| !s.has_field(name)) {
            no_such_field(builder, &s, name);
        }
        change(&mut s, names.iter().map(|name| Arc::from(*name)).collect());
        Ty::Struct(Arc::new(s))
    }

    /// A structure that one of its own fields names, and one field that is
    /// only its contents. Either may be empty. See [`StructDef::named_by`] and
    /// [`StructDef::contents`].
    #[track_caller]
    pub fn structure_named(name: &str, named_by: &str, contents: &str, fields: Vec<(&str, Ty)>) -> Ty {
        let mut ty = Ty::structure(name, fields);
        if !named_by.is_empty() {
            ty = ty.named_by(named_by);
        }
        if !contents.is_empty() {
            ty = ty.contents(contents);
        }
        ty
    }
    /// Say where in the file the field called `field` gets its displayed name
    /// from. The declared name is unchanged and stays the path name; the row
    /// reads as both. See [`Field::name_from`].
    #[track_caller]
    pub fn field_named_from(self, field: &str, from: Expr) -> Ty {
        self.with_field("field_named_from", field, |f| f.name_from = Some(from))
    }
    /// Say where the name of the file the field called `field` holds comes
    /// from. See [`Field::holds`].
    #[track_caller]
    pub fn field_holds(self, field: &str, held: HeldName) -> Ty {
        self.with_field("field_holds", field, |f| f.holds = Some(Arc::new(held)))
    }
    /// Say how the run called `field` reads as a table: how many elements make
    /// one row, what the columns and the rows are called, and which fields
    /// describe it. See [`TableShape`].
    #[track_caller]
    pub fn field_table(self, field: &str, shape: TableShape) -> Ty {
        self.with_field("field_table", field, |f| f.table = Some(Arc::new(shape)))
    }
    /// Say where each element of the list called `field` gets its displayed
    /// name from, with [`Expr::Idx`] standing for that element's index. The
    /// index stays the path name. See [`Field::elem_name_from`].
    #[track_caller]
    pub fn field_elem_named_from(self, field: &str, from: Expr) -> Ty {
        self.with_field("field_elem_named_from", field, |f| f.elem_name_from = Some(from))
    }

    /// Say what the field called `field` is, in the words of the format's own
    /// description. See [`Field::doc`].
    ///
    /// A builder rather than an argument to [`Ty::structure`], so that the
    /// hundred templates that have no prose to add go on reading as a list of
    /// names and types. `field` has to be one of this structure's own fields,
    /// as it has to be for the builders below: see [`Ty::with_field`].
    #[track_caller]
    pub fn field_doc(self, field: &str, text: &str) -> Ty {
        self.with_field("field_doc", field, |f| f.doc = Some(text.into()))
    }

    /// Say what this structure is, in the words of the format's own
    /// description. See [`StructDef::doc`].
    ///
    /// Only a structure has a slot for prose of its own: a number or a run of
    /// bytes carries its prose on the [`Field`] holding it, which is
    /// [`Ty::field_doc`] on the structure around it. Calling this on anything
    /// else used to drop the text without a word, and did so in dBase's
    /// template for a week; now it says so in a debug build.
    pub fn doc(self, text: &str) -> Ty {
        match self {
            Ty::Struct(s) => Ty::Struct(Arc::new(StructDef { doc: Some(text.into()), ..(*s).clone() })),
            other => {
                debug_assert!(false, "Ty::doc on a {other:?}: this text would be lost; put it on the field with field_doc: {text}");
                other
            }
        }
    }

    /// Say what the enum value `value` means, beyond the name it goes by. See
    /// [`EnumDef::docs`].
    ///
    /// Applies to the enumeration this type is, so it is written straight
    /// after [`Ty::enumeration`] and before anything wraps the result.
    pub fn enum_doc(self, value: i128, text: &str) -> Ty {
        match self {
            Ty::Enum { inner, def } => {
                let mut def = (*def).clone();
                def.docs.retain(|(v, _)| *v != value);
                def.docs.push((value, text.into()));
                Ty::Enum { inner, def: Arc::new(def) }
            }
            other => other,
        }
    }

    /// Say that `field` is a second reading of bytes something else describes,
    /// so that nothing counts them twice. See [`Field::aside`].
    #[track_caller]
    pub fn field_aside(self, field: &str) -> Ty {
        self.with_field("field_aside", field, |f| f.aside = true)
    }

    /// Say that the list in `field` is shown field by field however long it
    /// is. See [`Field::unfolded`].
    #[track_caller]
    pub fn field_unfolded(self, field: &str) -> Ty {
        self.with_field("field_unfolded", field, |f| f.unfolded = true)
    }

    /// Say what the value in `field` has to be, in the words of the format's
    /// own description. See [`Valid`].
    ///
    /// One per field: a second call replaces the first, because a field has
    /// one answer to "what is allowed here" and a template saying two would
    /// leave a reader with two verdicts about one number. Several bounds at
    /// once are one [`Valid::Expr`] with the conditions joined.
    ///
    /// `field` has to be one of this structure's own fields: see
    /// [`Ty::with_field`].
    #[track_caller]
    pub fn field_valid(self, field: &str, valid: Valid) -> Ty {
        self.with_field("field_valid", field, |f| f.valid = Some(Arc::new(valid)))
    }

    /// Say that another field repeats the bytes in `field`. See [`SameAs`].
    ///
    /// Does nothing to anything but a structure, and to a name no field of it
    /// has, as the builders above do; a debug build stops on either.
    #[track_caller]
    pub fn field_same_as(self, field: &str, same: SameAs) -> Ty {
        self.with_field("field_same_as", field, |f| f.same_as = Some(Arc::new(same)))
    }

    /// Say that `field` is a checksum, and over what. See [`Check`].
    ///
    /// Called again for the same field it adds another way that field can be
    /// checked rather than replacing the first, which is what a format that
    /// picks its algorithm out of a header needs. The guards are what choose
    /// between them, so every call after the first should carry one. See
    /// [`Field::checks`].
    ///
    /// `field` has to be one of this structure's own fields: see
    /// [`Ty::with_field`].
    #[track_caller]
    pub fn field_check(self, field: &str, check: Check) -> Ty {
        self.with_field("field_check", field, |f| f.checks.push(check))
    }

    /// Say that each element of `field` is a checksum, and over what. See
    /// [`Field::elem_check`].
    ///
    /// For a list of sums beside the list of things they are about, which is
    /// what [`Named::Elem`] exists to name. `field` has to be one of this
    /// structure's own fields: see [`Ty::with_field`].
    #[track_caller]
    pub fn field_elem_check(self, field: &str, check: Check) -> Ty {
        self.with_field("field_elem_check", field, |f| f.elem_check = Some(check))
    }

    /// Say that `field` holds a moment in time, and how to read it. See
    /// [`Time`].
    ///
    /// `field` has to be one of this structure's own fields: see
    /// [`Ty::with_field`].
    #[track_caller]
    pub fn field_time(self, field: &str, time: Time) -> Ty {
        self.with_field("field_time", field, |f| f.time = Some(time))
    }

    /// The same moment declared on several fields of one structure, which is
    /// the usual shape: a header with a created, an accessed and a modified
    /// time in it writes all three the same way.
    #[track_caller]
    pub fn field_times(self, fields: &[&str], time: Time) -> Ty {
        let mut ty = self;
        for field in fields {
            ty = ty.field_time(field, time.clone());
        }
        ty
    }

    /// What one of these is called when a list of them is counted, e.g.
    /// `block`, so the row reads `97,280 blocks`. See [`StructDef::unit`].
    ///
    /// Through a size: a FITS table's rows are each a window of `NAXIS1`
    /// bytes, and calling the window a row is calling the structure in it
    /// one. Before this the word was dropped there, and the rows counted as
    /// items.
    pub fn counted_as(self, unit: &str) -> Ty {
        match self {
            Ty::Struct(s) => Ty::Struct(Arc::new(StructDef { unit: Some(unit.into()), ..(*s).clone() })),
            Ty::Sized { size, inner } => Ty::Sized { size, inner: Box::new(inner.counted_as(unit)) },
            Ty::SizedBits { bits, inner } => Ty::SizedBits { bits, inner: Box::new(inner.counted_as(unit)) },
            other => other,
        }
    }

    /// A structure that is one piece of something longer, never to be opened
    /// as what its front looks like. See [`StructDef::cut`].
    pub fn as_cut(self) -> Ty {
        match self {
            Ty::Struct(s) => Ty::Struct(Arc::new(StructDef { cut: true, ..(*s).clone() })),
            other => other,
        }
    }

    /// A structure whose contents are packed in a way only the format can take
    /// apart, named so that the format's unpacker can be found again. See
    /// [`StructDef::packed`].
    pub fn packed_as(self, packing: &str) -> Ty {
        match self {
            Ty::Struct(s) => Ty::Struct(Arc::new(StructDef { packed: Some(packing.into()), ..(*s).clone() })),
            other => other,
        }
    }

    /// Names fields that are this structure's machinery however its shapes
    /// read. See [`StructDef::machinery`].
    #[track_caller]
    pub fn machinery(self, names: &[&str]) -> Ty {
        self.with_names("machinery", names, |s, names| s.machinery = names)
    }

    /// Says where the list this structure is an element of goes on. See
    /// [`StructDef::continued_at`].
    pub fn continued_at(self, path: &[&str]) -> Ty {
        match self {
            Ty::Struct(s) => Ty::Struct(Arc::new(StructDef { continued_at: Some(path.iter().map(|s| s.to_string()).collect()), ..(*s).clone() })),
            other => other,
        }
    }

    /// Names fields a listing shows shut when it first draws them. See
    /// [`StructDef::shut`].
    #[track_caller]
    pub fn shut(self, names: &[&str]) -> Ty {
        self.with_names("shut", names, |s, names| s.shut = names)
    }

    /// Names fields a view offers to open wherever the cursor is. See
    /// [`StructDef::open_anywhere`].
    #[track_caller]
    pub fn open_anywhere(self, names: &[&str]) -> Ty {
        self.with_names("open_anywhere", names, |s, names| s.open_anywhere = names)
    }

    /// Names fields the machinery rules must leave at full strength. See
    /// [`StructDef::payload`].
    #[track_caller]
    pub fn payload(self, names: &[&str]) -> Ty {
        self.with_names("payload", names, |s, names| s.payload = names)
    }

    /// Names fields that hold a position in the file though nothing in the
    /// template reads them as one. See [`StructDef::positions`].
    #[track_caller]
    pub fn positions(self, names: &[&str]) -> Ty {
        self.with_names("positions", names, |s, names| s.positions = names)
    }

    /// What one of these reads as where a whole record has to fit on one line,
    /// as `(field, word, quiet)` triples. See [`LinePart`].
    ///
    /// A `field` may be a path down from a field, `fields.0.id`. In a record
    /// that an encoding writes as tagged members, a Thrift struct for one, it
    /// may also be the name of a member. Which members there are is only in the
    /// file, so a name there is not checked against the fields.
    #[track_caller]
    pub fn reads_as(self, parts: &[(&str, &str, &str)]) -> Ty {
        let tagged = matches!(&self, Ty::Struct(s) if matches!(s.encoding, Some(EncodingStep::Wrapper { .. })));
        let own: Vec<&str> = parts.iter().filter(|_| !tagged).map(|(field, _, _)| field.split('.').next().unwrap_or(field)).collect();
        self.with_names("reads_as", &own, |s, _| {
            s.line = parts.iter().map(|(field, word, quiet)| LinePart { field: (*field).into(), word: (*word).into(), quiet: (*quiet).into(), shows: None }).collect();
        })
    }

    /// Says that where the one-line reading names `field`, it shows the value
    /// of the field `shows`, which works out what `field` means. Comes after
    /// [`Ty::reads_as`]. See [`LinePart::shows`].
    #[track_caller]
    pub fn line_shows(self, field: &str, shows: &str) -> Ty {
        self.with_names("line_shows", &[field, shows], |s, names| {
            let part = s.line.iter_mut().find(|p| p.field == names[0]);
            debug_assert!(part.is_some(), "line_shows: the one-line reading of {} has no part for {field}", s.name);
            if let Some(part) = part {
                part.shows = Some(names[1].clone());
            }
        })
    }

    /// Names a path that the expressions of this structure's fields go through,
    /// so the template's text has it once, `where custom_metadata = ...`, and
    /// the name wherever a field's expression contains exactly `path`. The name
    /// is only for that text: no expression can refer to it, so it must not be
    /// a field's name.
    #[track_caller]
    pub fn path_called(self, name: &str, path: Expr) -> Ty {
        self.with_names("path_called", &[], |s, _| {
            debug_assert!(s.fields.iter().all(|f| &*f.name != name), "path_called: {} has a field called {name}", s.name);
            s.paths.push((name.into(), path));
        })
    }

    /// Says this structure's fields are reached through offsets that belong to
    /// its encoding. See [`StructDef::encoding_offsets`].
    pub fn encoding_offsets(self) -> Ty {
        match self {
            Ty::Struct(s) => Ty::Struct(Arc::new(StructDef { encoding_offsets: true, ..(*s).clone() })),
            other => other,
        }
    }

    /// Says this structure stands for its field `through` wherever a path is
    /// named. See [`EncodingStep::Wrapper`].
    #[track_caller]
    pub fn encoding_wrapper(self, through: &str) -> Ty {
        self.with_names("encoding_wrapper", &[through], |s, _| s.encoding = Some(EncodingStep::Wrapper { through: through.into() }))
    }

    /// Says this structure is one tagged member of a record, named by its field
    /// `tag` and standing for its field `through`. See
    /// [`EncodingStep::Member`].
    #[track_caller]
    pub fn encoding_member(self, tag: &str, through: &str) -> Ty {
        self.with_names("encoding_member", &[tag, through], |s, _| s.encoding = Some(EncodingStep::Member { tag: tag.into(), through: through.into() }))
    }

    /// Says this structure's fields are the samples of one colour. See
    /// [`Colour`].
    #[track_caller]
    pub fn colour(self, colour: Colour) -> Ty {
        let names: Vec<Arc<str>> = colour.channels.iter().chain(&colour.alpha).cloned().collect();
        let names: Vec<&str> = names.iter().map(|name| &**name).collect();
        self.with_names("colour", &names, |s, _| s.colour = Some(colour))
    }

    /// A structure the linear views show on one row, rather than one row per
    /// field. See [`StructDef::inline`].
    pub fn inline_structure(name: &str, fields: Vec<(&str, Ty)>) -> Ty {
        match Ty::structure(name, fields) {
            Ty::Struct(s) => Ty::Struct(Arc::new(StructDef { inline: true, ..(*s).clone() })),
            other => other,
        }
    }
    /// Say what names this structure, after the fact: a path, or several
    /// with `|` between them. See [`StructDef::named_by`]. For a structure
    /// built by a helper that has no say in its naming, which is most of the
    /// records a format's list holds.
    #[track_caller]
    pub fn named_by(self, path: &str) -> Ty {
        self.with_names("named_by", &first_steps(path), |s, _| s.named_by = Some(path.to_string()))
    }
    /// Say which field is merely this structure's contents, after the fact.
    /// See [`StructDef::contents`].
    #[track_caller]
    pub fn contents(self, field: &str) -> Ty {
        self.with_names("contents", &[field], |s, _| s.contents = Some(field.to_string()))
    }

    /// A structure whose fields all start where it does, as long as its
    /// longest: what a C `union` is. See [`StructDef::overlap`].
    pub fn union_structure(name: &str, fields: Vec<(&str, Ty)>) -> Ty {
        match Ty::structure(name, fields) {
            Ty::Struct(s) => Ty::Struct(Arc::new(StructDef { overlap: true, ..(*s).clone() })),
            other => other,
        }
    }
    pub fn array(elem: Ty, count: Expr) -> Ty {
        Ty::Array { elem: Box::new(elem), count }
    }
    pub fn repeat(elem: Ty, until: Until) -> Ty {
        Ty::Repeat { elem: Box::new(elem), until }
    }
    /// Elements at the offsets held in an earlier array field.
    pub fn pointer_list(offsets: &str, anchor: Anchor, adjust: Expr, elem: Ty) -> Ty {
        Ty::PointerList {
            offsets: offsets.into(),
            field: Arc::from(Vec::new()),
            anchor,
            adjust,
            elem: Box::new(elem),
            to_next: false,
            skip_missing: false,
            skip_zero: false,
        }
    }
    /// A pointer list whose offsets sit inside the records of `offsets`, in
    /// field `field`, and whose children run to the next child's start.
    pub fn pointer_list_records(offsets: &str, field: &[&str], anchor: Anchor, adjust: Expr, elem: Ty) -> Ty {
        Ty::PointerList {
            offsets: offsets.into(),
            field: field.iter().map(|s| s.to_string()).collect(),
            anchor,
            adjust,
            elem: Box::new(elem),
            to_next: true,
            skip_missing: false,
            skip_zero: false,
        }
    }
    /// A pointer list whose children have a size of their own, and where an
    /// entry that names no offset points at nothing. See
    /// [`Ty::PointerList::skip_missing`].
    pub fn pointer_list_sized(offsets: &str, field: &[&str], anchor: Anchor, adjust: Expr, elem: Ty) -> Ty {
        Ty::PointerList {
            offsets: offsets.into(),
            field: field.iter().map(|s| s.to_string()).collect(),
            anchor,
            adjust,
            elem: Box::new(elem),
            to_next: false,
            skip_missing: true,
            skip_zero: false,
        }
    }
    /// A list found by following pointers: the first element is `first` bytes
    /// from `anchor`, and each element's field `next` says where the one after
    /// it is. See [`Ty::Chain`] for where the walk stops.
    pub fn chain(first: Expr, next: &[&str], anchor: Anchor, elem: Ty) -> Ty {
        Ty::Chain {
            first,
            next: next.iter().map(|s| s.to_string()).collect(),
            elem: Box::new(elem),
            anchor,
            adjust: Expr::Lit(0),
        }
    }
    /// The same, with `adjust` added to every offset the walk reads. See
    /// [`Ty::Chain::adjust`], which is what a chain followed inside a run that
    /// does not start where the format counts from needs.
    pub fn chain_adjusted(first: Expr, next: &[&str], anchor: Anchor, adjust: Expr, elem: Ty) -> Ty {
        Ty::Chain {
            first,
            next: next.iter().map(|s| s.to_string()).collect(),
            elem: Box::new(elem),
            anchor,
            adjust,
        }
    }
    /// A list whose children are placed from records the template walks to:
    /// child `i` is `offset` bytes, worked out in record `i`, past `adjust`
    /// bytes from `anchor`. See [`Ty::Gather`].
    pub fn gather(from: Vec<Step>, offset: Expr, anchor: Anchor, adjust: Expr, elem: Ty) -> Ty {
        Ty::Gather { from: from.into(), offset, anchor, adjust, elem: Box::new(elem), skip_zero: false }
    }
    /// A pointer list, or a gather, where an offset of zero points at nothing
    /// rather than at the anchor. See [`Ty::PointerList::skip_zero`].
    pub fn skipping_zero(self) -> Ty {
        match self {
            Ty::PointerList { offsets, field, anchor, adjust, elem, to_next, skip_missing, .. } => {
                Ty::PointerList { offsets, field, anchor, adjust, elem, to_next, skip_missing, skip_zero: true }
            }
            Ty::Gather { from, offset, anchor, adjust, elem, .. } => {
                Ty::Gather { from, offset, anchor, adjust, elem, skip_zero: true }
            }
            other => other,
        }
    }
    /// One instruction of `isa`, at wherever the field is placed.
    pub fn insn(isa: crate::code::Isa) -> Ty {
        Ty::Insn { isa }
    }
    pub fn sqlite_varint() -> Ty {
        Ty::SqliteVarint
    }
    /// 7z's own variable-length number. See [`Ty::SevenZipNumber`].
    pub fn sevenzip_number() -> Ty {
        Ty::SevenZipNumber
    }
    /// One entropy-coded symbol, shown as its own bits. `name` is what the
    /// type column calls it and `width` is where its length came from. See
    /// [`Ty::CodeBits`].
    pub fn code_bits(name: &str, width: crate::eval::Sizing) -> Ty {
        Ty::CodeBits { name: name.into(), width }
    }
    /// `inner`, read at `at` bytes from the start of the file, in a field that
    /// takes up no room where it is declared. See [`Ty::At`].
    pub fn at(at: Expr, inner: Ty) -> Ty {
        Ty::At { anchor: Anchor::File, at, inner: Box::new(inner) }
    }
    /// The same, counted from the nearest `Sized` around the field rather than
    /// from the start of the file. What a format keeps working through when a
    /// copy of it is embedded in something else.
    pub fn at_in_window(at: Expr, inner: Ty) -> Ty {
        Ty::At { anchor: Anchor::Window, at, inner: Box::new(inner) }
    }
    /// Say that the offsets inside `inner` count from where it begins. See
    /// [`Ty::Origin`].
    pub fn origin(inner: Ty) -> Ty {
        Ty::Origin { inner: Box::new(inner) }
    }
    /// What `at` points at, counted from the nearest [`Ty::Origin`] around it.
    pub fn at_origin(at: Expr, inner: Ty) -> Ty {
        Ty::At { anchor: Anchor::Origin, at, inner: Box::new(inner) }
    }
    /// What `at` points at, counted from the start of the space the field is
    /// read in. See [`Anchor::Space`].
    pub fn at_space(at: Expr, inner: Ty) -> Ty {
        Ty::At { anchor: Anchor::Space, at, inner: Box::new(inner) }
    }
    pub fn sized(size: Expr, inner: Ty) -> Ty {
        Ty::Sized { size, inner: Box::new(inner) }
    }
    /// `size` bytes of compressed run, holding `inner` once opened. See
    /// [`Ty::Decoded`].
    pub fn decoded(size: Expr, codec: crate::codec::Codec, inner: Ty) -> Ty {
        Ty::decoded_as(size, Packing::Fixed(codec), inner)
    }
    /// The same, for a codec whose settings are read out of the file. See
    /// [`Packing`].
    pub fn decoded_as(size: Expr, codec: Packing, inner: Ty) -> Ty {
        Ty::Sized { size, inner: Box::new(Ty::Decoded { codec, inner: Box::new(inner) }) }
    }
    /// One stream kept in the runs `from` walks to, joined in walk order and
    /// read as `inner`. See [`Ty::Stitched`].
    pub fn stitched(from: Vec<Step>, part_len: Option<Expr>, len: Option<Expr>, inner: Ty) -> Ty {
        Ty::Stitched { from: from.into(), part_len, len, inner: Box::new(inner), at: None }
    }
    /// One stream made of the runs `from` walks to, each placed at the byte
    /// `at` comes to in a slot `slot` bytes long, and read as `inner`. See
    /// [`Ty::Stitched`].
    pub fn stitched_at(from: Vec<Step>, at: Expr, slot: Option<Expr>, len: Option<Expr>, inner: Ty) -> Ty {
        Ty::Stitched { from: from.into(), part_len: slot, len, inner: Box::new(inner), at: Some(at) }
    }
    /// A type the builder registered as `kind` makes of the description `key`
    /// names, found by walking `table`. See [`Ty::Schema`].
    pub fn schema(kind: &str, table: Vec<Step>, key: Vec<KeyPart>) -> Ty {
        Ty::Schema { kind: kind.into(), table: table.into(), key: key.into() }
    }
    /// A picture's pixels, placed from `order` and numbered in picture order.
    /// See [`Ty::Raster`].
    pub fn raster(width: Expr, height: Expr, bits_per_pixel: Expr, order: RasterOrder, pixel: Ty) -> Ty {
        Ty::Raster { width, height, bits_per_pixel, order, pixel: Box::new(pixel) }
    }
    pub fn switch(on: Expr, cases: Vec<(i128, Ty)>, default: Ty) -> Ty {
        Ty::Switch { on, cases: cases.into(), default: Arc::new(default) }
    }
    /// A field that is there only when `cond` comes to something other than
    /// zero, and absent when it does not. See [`Ty::When`].
    pub fn when(cond: Expr, inner: Ty) -> Ty {
        Ty::When { cond, inner: Box::new(inner) }
    }
    /// A field that is there only while its container still has room for it.
    ///
    /// What a format that grew a field at a time needs. A systemd journal
    /// header is as long as it says it is, and which fields are in it depends
    /// on which release wrote it: a file from 2012 stops where the fields it
    /// knew about stopped. Reading one that is not there takes the bytes of
    /// whatever follows the header instead, and every field after it as well.
    ///
    /// How much room it needs is the type's own size, so nothing has to say
    /// it twice. A type whose size depends on the bytes cannot be measured
    /// before it is read, and asks only that the container is not already
    /// finished.
    pub fn if_room(ty: Ty) -> Ty {
        Ty::present_if(Expr::lit(1), ty)
    }
    /// The same, and only where `when` says so as well: a ZIP64 record in a
    /// central directory holds only the fields whose 32-bit counterparts were
    /// left as placeholders, so each of them asks both questions. `when` is a
    /// number that is one or zero, which is what a comparison answers.
    pub fn present_if(when: Expr, ty: Ty) -> Ty {
        let bytes = crate::decode::fixed_bits(&ty).map_or(1, |b| (b + 7) / 8) as i128;
        let room = Expr::lit(bytes - 1).less_than(Expr::Remaining);
        Ty::switch(when.mul(room), vec![(1, ty)], Ty::bytes(Expr::lit(0)))
    }
    pub fn enumeration(name: &str, inner: Ty, cases: &[(i128, &str)]) -> Ty {
        Ty::enum_with(name, inner, cases, &[], false)
    }
    /// A number shown in hex, as many digits as its bytes make: `0x0004`
    /// for a u16 holding 4. An enum that names no values, so every value is
    /// as good as any other and none of them is unrecognised. For bytes that
    /// people who work with the format write in hex, such as a card's SAK
    /// or a block check character. Only over an unsigned number: a signed
    /// one would need its negatives spelled as two's complement.
    pub fn hex_number(inner: Ty) -> Ty {
        assert!(matches!(inner, Ty::UInt { .. }), "Ty::hex_number is for unsigned numbers, not {}", inner.display_name());
        Ty::enum_with("hex", inner, &[], &[], true)
    }
    /// An enum whose numbers are shown in hex.
    pub fn enumeration_hex(name: &str, inner: Ty, cases: &[(i128, &str)]) -> Ty {
        Ty::enum_with(name, inner, cases, &[], true)
    }
    /// An enum that names some values outright and counts the rest: `spans` is
    /// read as (first value, how far apart, name with `{n}` for the count).
    pub fn enum_ranged(name: &str, inner: Ty, cases: &[(i128, &str)], spans: &[(i128, i128, &str)]) -> Ty {
        Ty::enum_with(name, inner, cases, spans, false)
    }
    fn enum_with(name: &str, inner: Ty, cases: &[(i128, &str)], spans: &[(i128, i128, &str)], hex: bool) -> Ty {
        Ty::Enum {
            inner: Box::new(inner),
            def: Arc::new(EnumDef {
                name: name.to_string(),
                cases: cases.iter().map(|(v, n)| (*v, n.to_string())).collect(),
                docs: Vec::new(),
                spans: spans
                    .iter()
                    .map(|(from, step, label)| EnumSpan { from: *from, step: *step, label: label.to_string() })
                    .collect(),
                hex,
            }),
        }
    }

    /// The integer type under an enum, or the type itself.
    /// An integer whose bits are named. `bits` counts from the least
    /// significant, which is how every format that has them numbers them.
    pub fn flags(name: &str, inner: Ty, bits: &[(u32, &str)]) -> Ty {
        Ty::Flags {
            inner: Box::new(inner),
            def: Arc::new(FlagsDef {
                name: name.to_string(),
                bits: bits.iter().map(|(b, n)| (*b, n.to_string())).collect(),
            }),
        }
    }

    pub fn base(&self) -> &Ty {
        match self {
            // A sentinel is a reading of the number, not a type of its own, so
            // everything that asks what a field really is looks through it.
            Ty::Enum { inner, .. } | Ty::Nullable { inner, .. } => inner.base(),
            other => other,
        }
    }

    /// The type under a sentinel, or the type itself. A sentinel says how one
    /// value reads and nothing else, so everything asking what the field is
    /// shaped like looks straight through it. See [`Ty::Nullable`].
    pub fn without_sentinel(&self) -> &Ty {
        match self {
            Ty::Nullable { inner, .. } => inner.without_sentinel(),
            other => other,
        }
    }

    /// What a switch is, when every branch that covers bytes says the same
    /// thing; `None` when they disagree. Disagreeing is the ordinary case: a
    /// switch over a chunk's tag stands for a dozen unrelated shapes and no
    /// one name is true of all of them, so the type column keeps saying
    /// `switch` there.
    ///
    /// A branch that covers no bytes gets no vote. That is what
    /// [`Ty::present_if`] writes for the case where the field is not there,
    /// and "not there" is not a name the field could go by: an array of
    /// optional filters is an array of filters, some of which happen to be
    /// missing. Nothing here singles the default out, because the two ways of
    /// writing an optional field disagree about which side it goes on:
    /// `present_if` puts the empty branch in the default and bencode puts it
    /// in a case. Looking at every branch reads both the same way.
    ///
    /// Branches are compared by the name they display rather than by shape,
    /// since a `Ty` has no equality and the name is the whole question here:
    /// two branches that print alike are alike as far as the column is
    /// concerned.
    pub fn agreed_case(&self) -> Option<&Ty> {
        fn agree<'a>(arms: impl Iterator<Item = &'a Ty>) -> Option<&'a Ty> {
            let mut agreed: Option<(&Ty, String)> = None;
            for arm in arms {
                // The zero-length filler, and only that: a branch reading
                // `bytes(Remaining)` covers the rest of the container and is a
                // real reading of it, so it argues for its own name like any
                // other.
                if matches!(arm, Ty::Bytes(Expr::Lit(0))) {
                    continue;
                }
                let name = arm.display_name();
                match &agreed {
                    Some((_, seen)) if *seen != name => return None,
                    Some(_) => {}
                    None => agreed = Some((arm, name)),
                }
            }
            agreed.map(|(ty, _)| ty)
        }
        match self {
            Ty::Switch { cases, default, .. } => agree(cases.iter().map(|(_, t)| t).chain(std::iter::once(&**default))),
            Ty::Match { cases, default, .. } => agree(cases.iter().map(|(_, t)| t).chain(std::iter::once(&**default))),
            _ => None,
        }
    }

    /// Short human-readable type name for the type table.
    pub fn display_name(&self) -> String {
        fn e(en: Endian) -> &'static str {
            match en {
                Endian::Little => "le",
                Endian::Big => "be",
            }
        }
        fn b(en: Endian) -> &'static str {
            match en {
                Endian::Little => " lsb",
                Endian::Big => "",
            }
        }
        match self {
            // Below a byte there is no byte order to name, so `endian` there
            // is the bit order and only the one that is not the default is
            // worth saying. See [`Endian`].
            Ty::UInt { bits, endian } if *bits % 8 != 0 => format!("u{bits}{}", b(*endian)),
            Ty::UInt { bits, endian } if *bits == 8 => format!("u{bits}"),
            Ty::UInt { bits, endian } => format!("u{bits} {}", e(*endian)),
            Ty::Int { bits, endian } if *bits % 8 != 0 => format!("i{bits}{}", b(*endian)),
            Ty::Int { bits, endian } if *bits == 8 => format!("i{bits}"),
            Ty::Int { bits, endian } => format!("i{bits} {}", e(*endian)),
            // Not `i{bits}`: the whole point is that it is not two's
            // complement, and a reader checking the bytes against the value
            // needs the type column to say so.
            Ty::SignMagnitude { bits, endian } if *bits % 8 != 0 => format!("sm{bits}{}", b(*endian)),
            Ty::SignMagnitude { bits, endian: _ } if *bits == 8 => format!("sm{bits}"),
            Ty::SignMagnitude { bits, endian } => format!("sm{bits} {}", e(*endian)),
            // The width names the field it is read from, so the column says
            // `u bits_per_value be` rather than a width nothing in the file
            // has. An expression with no reading leaves a question mark,
            // which is honest: the width is decided somewhere this cannot
            // write down.
            Ty::UIntExpr { bits, endian } => {
                format!("u{} {}", crate::eval::write_expr(bits).map_or("?".to_string(), |s| format!(" {s}")), e(*endian))
            }
            // A sentinel says how the number reads, not what the field is.
            Ty::Nullable { inner, .. } => inner.display_name(),
            Ty::F16(en) => format!("f16 {}", e(*en)),
            Ty::BF16(en) => format!("bf16 {}", e(*en)),
            Ty::F8 { e4m3: true } => "f8 e4m3".into(),
            Ty::F8 { e4m3: false } => "f8 e5m2".into(),
            Ty::F32(en) => format!("f32 {}", e(*en)),
            Ty::F64(en) => format!("f64 {}", e(*en)),
            Ty::F80(en) => format!("f80 {}", e(*en)),
            Ty::IbmF32(en) => format!("ibm32 {}", e(*en)),
            Ty::Fixed { bits, frac, endian, signed } => {
                format!("{}{}.{frac} {}", if *signed { "i" } else { "u" }, bits - frac, e(*endian))
            }
            Ty::Vlq => "vlq".into(),
            Ty::EbmlVint { strip_marker: false } => "EBML ID".into(),
            Ty::EbmlVint { strip_marker: true } => "EBML size".into(),
            Ty::Computed(_) => "computed".into(),
            // Told apart from `computed` because the value column will hold a
            // word rather than a number, and a reader checking a row against
            // the bytes needs to know there are none to check against.
            Ty::ComputedText(_) => "computed text".into(),
            // Told apart from `computed` for the same reason: the value column
            // holds a number with a fraction worked out from others, and a
            // reader needs to know it is not an integer the file wrote.
            Ty::ComputedReal(_) => "computed real".into(),
            Ty::SqliteVarint => "varint".into(),
            // Not `varint`: four of those are already in here and they read
            // the same bytes as different numbers, so the column has to say
            // which one this is.
            Ty::SevenZipNumber => "7z number".into(),
            Ty::Leb128 { signed: false } => "leb128".into(),
            Ty::Leb128 { signed: true } => "sleb128".into(),
            Ty::Zigzag => "zigzag".into(),
            Ty::Insn { isa } => isa.name().to_string(),
            Ty::Magic(b) => format!("magic[{}]", b.len()),
            Ty::Bytes(_) => "bytes[]".into(),
            Ty::Str { len, enc } => {
                let e = enc.short();
                match len {
                    StrLen::Fixed(_) => format!("{e}[]"),
                    StrLen::Padded { pad: 0, .. } => format!("{e} nul-pad"),
                    StrLen::Padded { pad, .. } => format!("{e} pad 0x{pad:02x}"),
                    StrLen::Terminated { end: 0, .. } if matches!(enc, Encoding::Utf8) => "cstr".into(),
                    StrLen::Terminated { end: 0, .. } => format!("{e} cstr"),
                    StrLen::Terminated { end, .. } => format!("{e} to 0x{end:02x}"),
                    StrLen::Scan { .. } => format!("{e} token"),
                }
            }
            Ty::TextInt { radix: 10, .. } => "decimal".into(),
            Ty::TextInt { radix, .. } => format!("base-{radix} digits"),
            Ty::Struct(s) => s.name.clone(),
            Ty::Array { elem, .. } => format!("{}[]", elem.display_name()),
            Ty::Repeat { elem, .. } => format!("{}[]", elem.display_name()),
            // Not `{elem}[]`: that promises children laid out end to end,
            // and these are placed one per offset, in any order.
            Ty::PointerList { elem, .. } => format!("offsets \u{2192} {}", elem.display_name()),
            // Not `offsets → x`: those come from a table read before the
            // children, and these come one from each child.
            Ty::Chain { elem, .. } => format!("chain \u{2192} {}", elem.display_name()),
            // Not `offsets → x` either: there is no one table beside the list,
            // and each child is placed by a record of its own, wherever the
            // template found it. "Descriptor" is the word for such a record in
            // the formats that have one, a FITS heap array's among them, and
            // the same word the panel and the formula rows use for it.
            Ty::Gather { elem, .. } => format!("descriptors \u{2192} {}", elem.display_name()),
            Ty::At { inner, .. } => format!("at \u{2192} {}", inner.display_name()),
            // Not `pixel[]`: the pixels are numbered in picture order and may
            // be kept in another, and which one is what a reader checking the
            // bytes needs to know.
            Ty::Raster { order: RasterOrder::Rows, .. } => "raster, row order".into(),
            Ty::Raster { order: RasterOrder::Adam7, .. } => "raster, Adam7 order".into(),
            Ty::Sized { inner, .. } | Ty::SizedBits { inner, .. } | Ty::Origin { inner } => inner.display_name(),
            // A resolved field never reaches here: `eval` picks the branch the
            // file took and remembers that, so the column already shows the
            // real type. What is left is the type of a list's element, which
            // nothing resolves because no one element is it. See
            // [`Ty::agreed_case`].
            Ty::Switch { .. } | Ty::Match { .. } => match self.agreed_case() {
                Some(ty) => ty.display_name(),
                None => "switch".into(),
            },
            // The word first, then what it would have been: a reader looking
            // at the column wants to know the field may not be here before
            // they want to know what it would have held. A node that resolved
            // to this is one the file left out, since a field that is there
            // resolves to the type inside.
            Ty::When { inner, .. } => format!("optional {}", inner.display_name()),
            Ty::Json(shape, schema) => match schema.as_ref().and_then(|s| s.type_name.clone()) {
                Some(name) => name,
                None => shape.name().to_string(),
            },
            Ty::Pickle(shape) => shape.name().to_string(),
            // A number only shown in hex keeps its width: `u16le hex`.
            Ty::Enum { inner, def } if def.is_hex_number() => format!("{} hex", inner.display_name()),
            Ty::Enum { def, .. } => def.name.clone(),
            Ty::Flags { def, .. } => def.name.clone(),
            Ty::Named(n) => n.to_string(),
            // The codec first: what a reader wants from this column is which
            // of the five it is, and what comes out is a row of its own below.
            Ty::Decoded { codec, .. } => codec.as_str().to_string(),
            // Not `inner` alone: the field itself is no bytes, and what it
            // reads is joined from parts that are elsewhere. A choice made by
            // what the joined bytes turn out to hold has no name until it is
            // made, and `joined → switch` names the mechanism rather than the
            // contents, so that says only how the contents were reached.
            Ty::Stitched { inner, .. } => match inner.display_name().as_str() {
                "switch" => "joined".into(),
                name => format!("joined \u{2192} {name}"),
            },
            // What the declaration says before the file has been read, which
            // is only that the file will say. A node that has been read shows
            // the type it was built as, the way a switch shows its case.
            Ty::Schema { .. } => "schema".into(),
            Ty::Traced { part } => match part {
                TracedPart::Blocks => "blocks".into(),
                TracedPart::Block(_) => "block".into(),
                // RFC 1951's word for what a block's payload is a run of. The
                // symbol is what a code stands for, and one row of the run is
                // a code, so calling the run "symbols" named the meaning where
                // the column is for the thing.
                TracedPart::Symbols(_) => "codes".into(),
                TracedPart::Unit(_) => "block".into(),
            },
            // Written where the node is made, because what one of these covers
            // is not always one code. See [`Ty::CodeBits`].
            Ty::CodeBits { name, .. } => name.to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Template {
    pub name: String,
    pub root: Ty,
    /// Types a `Ty::Named` can refer to, including the root's own type when a
    /// format nests inside itself.
    pub types: HashMap<String, Ty>,
    /// Who answers an [`Expr::Deduced`], for the formats that have anything
    /// to answer it with. `None` for nearly all of them: a format that writes
    /// what a field is beside the field never has to ask.
    pub deducer: Option<Arc<dyn Deducer>>,
    /// Who builds each kind of [`Ty::Schema`] this template holds, by the
    /// kind's name. Empty for every format whose layout is its own.
    pub schemas: HashMap<String, Arc<dyn SchemaBuilder>>,
}

impl Template {
    pub fn new(name: &str, root: Ty) -> Template {
        Template { name: name.to_string(), root, types: HashMap::new(), deducer: None, schemas: HashMap::new() }
    }
    /// Say what builds the schema kind `kind`, for a template holding a
    /// [`Ty::Schema`] of that kind. A node of a kind nothing builds fails
    /// saying so.
    pub fn with_schema(mut self, kind: &str, builder: Arc<dyn SchemaBuilder>) -> Template {
        self.schemas.insert(kind.to_string(), builder);
        self
    }
    /// Say what runs this format, for a template holding an
    /// [`Expr::Deduced`]. A template that has one of those and no deducer has
    /// asked a question nothing can answer, and the field asking it fails.
    pub fn deduced_by(mut self, by: impl Deducer + 'static) -> Template {
        self.deducer = Some(Arc::new(by));
        self
    }
    pub fn with_type(mut self, name: &str, ty: Ty) -> Template {
        self.types.insert(name.to_string(), ty);
        self
    }
    /// Take in a borrowed format's vocabulary. `part.root` is the type that
    /// reads it; this is everything that type refers to by name.
    pub fn with_part(mut self, part: &Part) -> Template {
        for (name, ty) in &part.types {
            self.types.insert(name.clone(), ty.clone());
        }
        self
    }
}

/// A format that reads on its own and also inside another one: the type that
/// reads it, and the named types that type refers to.
///
/// A type that refers to itself is the whole reason this exists. Named types
/// live on the template, so a bare `Ty` handed to a borrower cannot carry the
/// names it needs, and a directory whose entries point at directories is
/// nothing but names. Handing over both together is what stops a borrower
/// placing the type and leaving the vocabulary behind.
///
/// Names are prefixed with the format they belong to, `tiff.Ifd`, because the
/// table they land in is shared: two borrowed formats should not fall out over
/// a word as ordinary as `Header`.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub root: Ty,
    pub types: Vec<(String, Ty)>,
}

impl Part {
    pub fn new(root: Ty) -> Part {
        Part { root, types: Vec::new() }
    }
    pub fn with_type(mut self, name: &str, ty: Ty) -> Part {
        self.types.push((name.to_string(), ty));
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> Ty {
        Ty::structure("Pair", vec![("left", Ty::u8()), ("inner", Ty::structure("Inner", vec![("deep", Ty::u8())]))])
    }

    #[test]
    fn a_builder_keeps_what_it_says_of_a_field() {
        let Ty::Struct(s) = pair().field_doc("left", "The left one.").machinery(&["left"]) else { unreachable!() };
        assert_eq!(s.fields[0].doc.as_deref(), Some("The left one."));
        assert_eq!(s.machinery.iter().map(|n| &**n).collect::<Vec<_>>(), ["left"]);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "field_doc: the structure `Pair` has no field called `lefft`")]
    fn a_misspelled_field_stops_a_debug_build() {
        let _ = pair().field_doc("lefft", "The left one.");
    }

    /// `deep` is a field of the structure inside, which has to be told itself.
    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "machinery: the structure `Pair` has no field called `deep`")]
    fn a_field_of_an_inner_structure_stops_a_debug_build() {
        let _ = pair().machinery(&["left", "deep"]);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "is not a structure")]
    fn a_type_with_no_fields_stops_a_debug_build() {
        let _ = Ty::u8().field_aside("left");
    }

    /// A name may be a path into a field, or a choice of fields.
    #[test]
    fn a_structure_is_named_by_a_path_into_its_own_field() {
        let Ty::Struct(s) = pair().named_by("inner.deep | left") else { unreachable!() };
        assert_eq!(s.named_by.as_deref(), Some("inner.deep | left"));
    }

    /// Builds each format there is, which in a debug build stops at a name
    /// that its structure has no field for.
    #[test]
    fn every_format_names_fields_it_has() {
        for name in crate::formats::builtin_names() {
            assert!(crate::formats::builtin(name).is_some(), "{name}");
        }
        for name in crate::formats::kaitai_names().into_iter().chain(crate::formats::hexpat_names()) {
            let _ = crate::formats::template(&name);
        }
    }
}

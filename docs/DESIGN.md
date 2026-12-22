# Qubero design notes

A web hex editor that behaves a bit like a spreadsheet: opens files of any size,
edits bits and bytes nondestructively, and overlays typed, computed structure on
the raw data. Rust core compiled to wasm; TypeScript glue; works on mobile.

## Fixed decisions

### The original file is never loaded into memory
wasm32 linear memory tops out at 4 GiB and phones fall over long before that. The
core reads the original through `Source` (`crates/core/src/source.rs`), currently a
`ChunkStore` of 64 KiB chunks with an LRU cap fed by JS from `Blob.slice()`. A read
that touches an unloaded chunk returns zeros plus a list of missing chunks; the host
fetches them and re-renders. A future backend can use a Worker with OPFS
`FileSystemSyncAccessHandle` for synchronous reads behind the same trait.

### Offsets are bits, everywhere in the core
The piece table (`piece.rs`) stores `(source, bit_off, bit_len)`. Bit 0 of the
document is the MSB of byte 0. Byte-aligned operations take a fast path in
`bits::copy_bits`. Deleting a single bit in the middle of a 4 GiB file is one piece
split, not a rewrite. Retrofitting bit granularity onto a byte rope later would have
been a rewrite, so it is there from day one.

Pieces are a `Vec` with cached prefix offsets (O(log n) lookup, O(n) edit). Swap for
a red-black piece tree when edit counts make that matter; the API does not change.

### Undo is a snapshot of the piece list
The add buffer is append-only and shared by all snapshots, so a snapshot is just the
(small) piece vector. `amend_*` variants fold a write into the previous step, used
when one user action (typing the second hex digit) is two writes.

### Virtual scrolling is custom
Browsers cap element heights around 33M px; a 4 GiB file at 16 bytes per row is
billions of px. So the hex view (`web/src/hexview.ts`) keeps a `topRow`, renders only
the rows that fit, and owns its scrollbar (row <-> offset). This is the documented
exception to "use a library for UI primitives": no virtual-list library survives this.

A row element stands for an address, not for a place on screen: `HexRows.place` in
`web/src/hexrows.ts` hands each row the element that already held it and writes only
the rows arriving at an edge, so a one-notch scroll costs a notch rather than a
screenful. Which row is drawn where is a flex `order`, so nothing moves in the
document and a finger keeps the element it is resting on. That integer is 32-bit and
a row number is not, for the reason above, so the order is counted from a mark that
follows the view.

### Workspace
- `crates/core`: pure Rust, no wasm deps, `cargo test` natively. All logic lives here.
- `crates/wasm`: wasm-bindgen surface only. Offsets cross as `f64` (exact to 2^53).
- `web`: Vite + TS. `npm run wasm` rebuilds the package into `web/src/pkg`.
- `?synthetic=5G` opens a deterministic fake file for large-file testing.

### Templates are expressions, not a static layout
`crates/core/src/template.rs` is the IR: ints/floats of any bit width and endianness,
LEB128, EBML VINT, magic, bytes/utf8 with computed length, struct, array with computed count,
repeat-until (end of container, or an element whose field matches bytes), `Sized`
(parse inside an N-byte window) and `Switch` (choose a type by an earlier field).
Expressions are integer arithmetic over earlier fields; a short text or byte field
used in an expression is its bytes as a big-endian number, so a switch can key on
`"IHDR"`.

`eval.rs` evaluates lazily by path with memoised offsets and sizes. Results are a
strict tri-state: value, pending (unloaded chunks, which the host fetches before
re-asking), or error. Zero-filled reads never reach the parser. Invalidation is
coarse (whole memo on any edit), so on a large templated file every keystroke
re-walks the root repeat from offset 0: O(file) per edit. A dependency tracker that
invalidates only the fields that read the edited bytes is the upgrade when that bites.

Built-in templates live in `crates/core/src/formats/` (including PNG, wasm, MP4,
Matroska, raw DV, ISO 9660, COFF, OMF, ID3, WAV, W4V, MIDI, SQLite, PE, MS-DOS,
PDF, HDF5, and the complete current Assimp importer set), one file per substantial
format plus shared family modules such as `assimp.rs` and `wasm_opcodes.rs` for the
instruction table. WAV carries the metadata chunks bat recorders write: GUANO (`guan`) as
UTF-8 lines,
and `wamd` as a stream of tagged items whose tag numbers were read out of files
rather than a specification. W4V is the same RIFF container with a format tag of
0x5741, its `data` chunk a run of 392-byte blocks: a predictor, a scale, five
undocumented bytes, and 512 six-bit codes packed MSB first. That layout follows
the reverse-engineered decoder in the batchi project and covers only the six-bit
flavour; wider ones would need the code width read from a sibling chunk, which a
field cannot do.

The Assimp family module is deliberately a breadth layer over the importer
registry rather than fifty claims of equal parsing depth. GLB, 3DS, B3D, IFF-based
LWO/LXO, ZIP packages, Assbin, FBX, IQM, MD2/MD3, DirectX X and USDC expose their
container or header fields. JSON models use the JSON reader, XML honours byte-order
marks, and line-oriented interchange formats expose their source records. Mixed or
proprietary formats whose representation cannot be selected honestly from a shared
header keep their payload as bytes. Automatic detection is narrower still: only a
signature or a cross-checked size is allowed to claim a dropped file.

SQLite reads down to the rows. The header and the page grid are ordinary: the
fields are flat in the root struct so the page size is in scope where the pages
are sized, a page size of 1 (which means 65536, since the field is two bytes) is
a `Switch` because there is no conditional expression, and the run of pages ends
at the end of the file rather than trusting the header's page count, which
legacy files leave stale. Only a b-tree page has a type byte, so the byte is
peeked rather than read: a page that is not one keeps all of its bytes, and the
byte a page number happens to start with is not shown as a type nobody defined.
What that page is, the page never says. The header can still settle it in the
usual case: with an empty freelist and no auto-vacuum there are no freelist
pages and no pointer maps, so what is left is the continuation of a payload and
reads as the next page in that chain and the bytes it carries. With either of
those in play the honest answer is the bytes.

The cells are what the format cost the IR, and they are in the list below:
`PointerList` places them, `SqliteVarint` measures them, and `Expr::Elem` with
`Expr::Idx` types their columns. A payload too big for its page spills onto an overflow
page, and how much stays behind is SQLite's own formula, with a modulo and two
comparisons in it. Neither is an operator here and neither needs to be: a
modulo is the quotient multiplied back out and taken away, and "P fits in X" is
"P divided by X plus one is nothing", which a `Switch` asks in one case. So the
cell reads the bytes that stayed and the number of the page the rest went to.
It stops there. The record itself is not parsed across the break, because the
header saying what the columns are can be cut in half by it, and the bytes it
continues into are on another page entirely.

One thing a database does is still out of reach: page numbers, in an interior
cell or at the end of a spilled one, are read as numbers and not followed: a
b-tree that pointed at its own pages would stop being a tree, and the template
would describe a graph rather than a file.

HDF5 is the first format read here that is a graph rather than a run of bytes.
Nothing in it follows anything: the superblock holds the address of the root
group's object header, that header holds a message naming a b-tree and a local
heap, the tree's leaves name symbol table nodes, and each entry in one names
the address of another object header. Every step is `At`, so the field tree the
app shows is the file's own group hierarchy, walked one click at a time because
evaluation is lazy by path. SQLite deliberately stops short of this and says
so; HDF5 leaves no choice, since an address is all a header holds. The cycle a
pair of hard links could make is caught by the ring check `At` already had.

Two things had to give. A field placed elsewhere is no longer bounded by the
structure it was declared in: an object header message is sixteen bytes long
and the heap it names is half a kilobyte further on, so an `At` counted from
the start of the file is bounded by the file. And a group's b-tree is placed
*under* its local heap rather than beside it, because a name in that tree is a
byte offset into the heap's data segment, and an expression sees the fields of
the structures it sits inside.

A dataset's bytes read as its elements. What an element is lives in the
datatype message and where the bytes are lives in the layout message, so the
one asks the other with `Expr::Sibling`, exactly as a WAVE `data` chunk asks
`fmt ` for its sample width. The width is then kept in a field of no bytes,
since a list only gets a stride when its element size is an expression that
cannot vary per element, and a column of ten million strings measured one at a
time is not a column anyone can scroll.

An attribute's value reads as elements as well, and that is what `Expr::Within`
was added for: the datatype describing an attribute's value is written *inside*
the attribute, and `Expr::Ref` names a field beside this one and stops there.
`Within` names a field and then a path down into it. A variable-length element
is not the string but a note saying how long it is, which global heap
collection holds it and which object of that collection it is, and the note
carries the string: the collection is searched for the object with that index,
and `Expr::StartOf` turns where that object was found into an address to place
a field at. The objects have no fixed size, so the search is a walk, and what
one walk learned is kept by the stretch of bytes it covered rather than by the
path that asked: a column of two thousand strings is two thousand paths to one
collection, and reading it once per path is quadratic. The bytes are counted in
the collection and not in the column, since several notes can point at one
object and an object nothing points at is still part of the heap.

What is read: superblock versions 0 and 1, object headers of version 1 and 2,
the messages a dataset is made of (dataspace, datatype, layout, filters,
attributes, links, symbol tables and continuations), version 1 b-trees for both
groups and chunks, local heaps, symbol table nodes and global heap collections.
A group with more links than fit as messages keeps them in a fractal heap, and
that is read too: the header, the table of blocks whose rows double in size,
and the links written one after another inside those blocks, which is where the
names are. Where the links stop inside a block is written nowhere, so a run of
zeros or a stretch too short to hold one ends the run, and a block whose free
space still holds an older link reads it again. The version 2 b-tree indexing
those links is read to its root node with its records left as bytes: a record
is a hash and an offset into that heap rather than anything in the file, and
the links are already in hand.

What is not: a heap grown past the largest direct block size, whose later rows
hold indirect blocks and which needs a base two logarithm to tell apart; huge
and tiny heap objects; free-space managers; and data layout messages of version
4 and later.

A filtered chunk is the one thing in such a file whose contents are not in the
file: what is written there is the output of a pipeline of filters, so the
template leaves it as bytes and `hdf5_chunk.rs` says what it holds, the way
`pdf_objstm` and `ggml_quant` already do for packed contents. It undoes deflate
and shuffle, takes a checksum off, and stops at a filter it does not know,
naming it. Every step is reported with what went in and what came out, since a
chunk that arrived at 129 bytes and left at 400 has said something about
itself. The panel then reads the first elements with the datatype beside the
chunk, so what a reader sees is the numbers rather than the compression.

A text format for templates,
and importers for C structs and bitfields, ASN.1, protobuf, Zig packed structs,
Python pickle and C# StructLayout, are next. Further target formats: rkyv and
virtual-disk containers (VDI, VHD and VHDX).
Text encodings live in `text.rs`: UTF-8, ASCII, Latin-1, CP437, UTF-16 either
way, plus two that the bytes settle. Hand-rolled rather than pulled in, against
the usual preference for libraries: `encoding_rs` carries the whole WHATWG set
into a wasm bundle and still lacks CP437, which DOS-era formats are full of.
The CP437 table is generated from Python's codec rather than typed out. JIS is
still to come.

Later additions to the IR, each paying for itself in a format:
* `Enum` names the values of an integer field without changing it, so a switch
  keyed on that field still sees the number. PNG colour types, wasm section ids
  and opcodes, H.264 NAL unit types. Values with no name show the number and are
  flagged. Editing takes the name or any number: a file is allowed to hold a
  value its format never defined.
* `Fixed` is fixed-point, so MP4's 16.16 track width reads 64 rather than
  4194304. Typing a value rounds to the nearest representable step.
* `StrLen` says how a text field ends: a fixed run of bytes, a run whose tail is
  padding (the value stops at the first pad byte, and writing pads back out to
  the field's size, so a name can be shortened without moving the file), or a run
  that ends at a terminator which belongs to the field (a C string, whose length
  cannot change without shifting everything after it; with `or_end`, a field with
  no terminator in it reads to the end of its container and is read-only, which
  is what a last GUANO line without a newline needs). A padded field whose tail
  is not all padding is not editable, since writing what is shown would drop what
  is not. MP4's `hdlr` name and `compressor_name`, PNG's `tEXt` keyword.
* `Encoding` sits beside `StrLen` on a text field. Two of its cases are vague on
  purpose: `Bom` lets a byte-order mark decide (and falls back when there is
  none), `Unknown` reads as UTF-8 when the bytes are valid UTF-8 and Latin-1
  otherwise. Either way the node says what it settled on, so a guess is never
  passed off as fact. A format that names its own encoding in a byte, as ID3
  does, needs nothing new: `Switch` picks the text type from that field.
  Scanning, padding and terminators step in whole code units, so UTF-16 text
  does not stop at the first zero byte of "H"; a mark belongs to the field but
  not to the value, which is why `NodeInfo` carries where the value starts as
  well as how long it is. Text is written back in the encoding it was read in,
  mark included, and a character the encoding cannot hold is refused.
* `Expr::SizeOf` measures an earlier field, which is how a field that runs to the
  end of its container knows where the variable-length one before it stopped.
  `Expr::Remaining` measures the other way, from a field to the end of its
  container: an MP4 box of size 0, an ID3 frame body whichever way its version
  counts, the tail of a RIFF chunk. There is no modulo, so RIFF's pad byte is
  `size - (size / 2) * 2`.
* `Named` looks a type up in `Template::types`, which is what lets an MP4 box
  contain more boxes. Resolution has a 64-hop limit, so an alias that resolves
  to itself errors instead of spinning.
* `PointerList` places its children at offsets held in an earlier array,
  rather than one after another: a b-tree page keeps its cells that way. The
  offsets count from the nearest enclosing `Sized` window, which is the page,
  with an `adjust` for the one page whose offsets count from somewhere else
  (SQLite's page 1 starts 100 bytes into the file but counts from 0). The
  children can be in any order, need not fill the space, and one whose offset
  or contents make no sense is an error on its own rather than one that takes
  the page with it. What no child covers is a gap, which is what free space
  inside a page is. This is the first type whose children are not in file
  order, so `locate` looks at all of them instead of stopping at the first that
  starts too late, and a gap inside one ends where the next child begins rather
  than at the end of the parent.
* `Expr::Elem` reads one element of an earlier array and `Expr::Idx` is the
  index of the element the expression sits in. Together they say "my type is
  the one this list gives for my position", which is how a database row's
  columns are typed: a header of serial types, one per column, read just before
  the columns themselves. The serial types from 12 up are lengths rather than
  names, even for a blob and odd for text; there is no remainder operator, so
  the parity is `s - (s / 2) * 2`, as with RIFF's pad byte.
* `SqliteVarint` is seven bits per byte, most significant group first, up to
  nine bytes, where a ninth byte contributes all eight of its bits. `Vlq` stops
  at four and never does that, so it could not stand in. The value is 64-bit
  two's complement, so a negative row id reads as one, and writing keeps the
  field's size by padding at the front with empty groups.
* `Vlq` is MIDI's variable-length quantity: seven bits per byte, most
  significant group first. LEB128 packs the same seven bits the other way
  round, so it could not stand in. Writing one keeps the field's size by
  padding at the front with 0x80, a group of zero bits that says "more
  follows": redundant, legal, and what stops a delta time moving the track.
* `Zigzag` is LEB128 groups holding a number whose sign is in the bottom bit
  and whose magnitude is above it, so -1 is 1 and 1 is 2. Thrift's compact
  protocol writes every integer wider than a byte this way, and protobuf calls
  it `sint32`. Neither LEB128 spelling can stand in: the three read 0x03 as 3,
  3 and -2. See "A structure whose fields are numbered rather than placed".
* `Time` says that the number in a field is a moment, and which epoch it counts
  from. It sits beside `Check` on a field and for the same reason: the template
  is the only thing that knows a gzip `mtime` counts seconds from 1970 while an
  LHA header three functions away counts them from 1980 in a packed pair, and
  `Evaluator::time_of` answers one question for every format instead of the
  eight cases the inspector used to hand-write. The epoch is a pair of numbers,
  where zero is and how long a step is, so Unix seconds, a journal's
  microseconds and a Windows FILETIME are one type with three constructors
  rather than three variants. What is not a count is MS-DOS's packed pair, and
  it is the case worth having designed for: a ZIP and a cabinet each write a
  date in one field and a time in another, in opposite orders, and neither half
  means anything alone, so the pairing is in the IR, both halves naming each
  other, and either one answers the whole moment.

  The rule the query is built on is the checksum file's: a fact the core cannot
  establish is nothing rather than a guess. A number whose instant falls outside
  years 1 to 9999 is refused rather than rendered, since a 64-bit tick count
  reaches the year sixty thousand and a date library would print that as
  confidently as any other; a packed field holding a thirteenth month or a
  thirtieth of February is refused too, which is why the day is checked against
  the length of its own month and not against 31. A format that writes a
  particular value to mean "no time here" declares it, so gzip's zero says so
  instead of reading as the first instant of 1970. And a zone is only claimed
  where the format fixes one: a ZIP's MS-DOS time and the dates a classic Mac
  wrote are wall-clock digits from a machine whose zone is recorded nowhere, so
  they are shown unshifted and said to be local, because converting them would
  be inventing the zone. The stored integer never goes away; the date is an
  addition under it.

A wasm function body reads as a list of instructions: the opcode is an `Enum`
over the byte and its immediate is a `Switch` on that byte. The 0xFD (SIMD) and
0xFE (thread) prefixes read their sub-opcode but not its immediates, so a body
using them desyncs from that point; the enclosing `Sized` window keeps it inside
one function.

### Editing a typed field writes only that field
`crates/core/src/encode.rs` is the inverse of the readers in `eval.rs`: text in,
MSB-first packed bits out, exactly the field's current size. `Evaluator::prepare_write`
resolves the field, encodes, and hands back the bits and offset; it reports `Pending`
like a read, because working out where a field starts can touch unloaded chunks. The
host applies the write and invalidates the memo.

Keeping the size fixed is the point: a shorter or longer value would shift the rest of
the file. So LEB128 pads out with redundant continuation bytes (legal, and what wasm
tools do), and text and byte fields must be typed at their exact length. Growing a
field is a structural edit and waits for the redundant-editing work below.

The inspector edits values in place with this (the type table that once did the
same, `web/src/typetable.ts`, is gone with the bottom panel; what follows is what
its editing had to get right and the inspector still does). It rebuilds
its rows from scratch on every document change, so the open input is re-created each
render with its text and caret restored; a committed edit can restructure the tree
(change a count, flip a switch) and the edited row may simply not exist afterwards.
`Open visible sections` expands one visible level at a time with bounded previews,
so an overview does not accidentally draw a million-element list. Expanded
composites also show undefined gaps with the same offset and length as Listing.
The inspector's per-type lenses are the same idea in TS, but they cannot serve the
table: they are byte-aligned and `DataView`-sized, while a template field can be three
bits at an odd offset. Core owns encoding; the inspector's lenses stay where they are
until the redundant-editing work gives both sides one model.

### Three surfaces, one position
The window is a contents rail on the left, one main view in the middle, and
the inspector on the right. Each has one job. The rail navigates: what is in
the file, how big each part is, and where the main view is in it. The main
view reads: the same bytes as a listing, as a hex grid, or as text, one at a
time in the same place. The inspector details and edits: what is at the
cursor, what it depends on, and its value. There is no bottom panel. The one
there was repeated the listing's tree in a vocabulary of its own and took
38% of the height from whichever view was showing; its tree is the rail's
Contents, its logical mode is the rail's Logical tab, and its editing was the
inspector's already (both wrote through `doc.writeNode`).

The parts of the file have one source: the listing's headings.
`ListingReport.outline()` (`web/src/outline.ts`) lists them with their section
index, path, extent and colour, and `onOutline` fires whenever the tree has
been walked again. The rail lists them, the hex view draws them as heading
lines before the row each starts in, and every file map's segments are the
top-level ones. `sectionBreaks` in `flatten.ts` is the one heuristic for what
counts as a part; a surface that disagreed with it would be a bug in that
surface. So the listing walks the tree even while hidden: once, 300 ms after
the file's last change, rather than once per chunk of a file being streamed.

Each main view reports what it shows (`onViewport`, a bit range) after every
draw, and `main.ts` passes the showing view's report to the rail, which marks
the part of the file it falls in and unfolds that part's sub-headings. Only
the showing view drives it; a hidden view's idea of its own place is stale.

Colour is three palettes at three scales, and they never mix
(`web/src/fieldstyle.ts`). Section colour tells the top-level parts apart:
rail swatches, the layout strip, listing and hex headings, the hex view's
lanes, lit file-map segments, and the bars of the parts in "Position in the
file". It goes by the number of the section, except in an archive, where it
goes by archived file: a ZIP's local file record, its data descriptor and its
directory entry have one colour, and a record that belongs to no one file is
grey. `PartColors` (`web/src/partcolors.ts`) works the colour out for every
one of these views, and only for the records a view shows: the listing names
the first two hundred, and "Position in the file" leaves bars under a pixel
wide grey when there are more than two hundred. The report's groups are
coloured by group, since a group there is every record of one type. Field
family says what bytes mean (number, text, marker, category, structure,
binary): grid tints, chips, record cells. Strip hue says which field is which
inside one open byte strip, and appears in exactly its bytes, its bracket and
its chip. The byte-class map (zeros, repeated, text, data,
entropy) is a fourth vocabulary and appears only on that map and its legend.

What a field holds is worded once as well. A chip in the hex view has a field's
meaning first and the raw value after it (`local file (0x4034b50)`), and a row
in the listing or in a structure shown as one row per field says the same
(`rowValue` in `web/src/rowvalue.ts`). A structure that reads on one line has
that line in its row, where the chip may draw each field of it as a segment to
click. A structure whose format declares which fields its line is made of
(`reads_as`) has the line in its row even where the hex view gives each field a
chip of its own; any other structure with a chip per field says how many fields
it has. Where the bytes of a signature are read a second time, as each ZIP
directory entry reads its file's header again, the row has the value of the
field the hex view names those bytes by. A chip has less room than a row, so it
drops the raw value when both do not fit, cuts text at 32 characters, and gives
the length of raw bytes, which are already on screen beside it.

### One position, four views
The hex cursor is a bit position, and it is what the views agree on.
`Evaluator::locate` walks the template down to the deepest field covering a bit,
so moving the cursor selects that field in the table and marks its bits in the
hex view; picking a field in the table or in the inspector's trail moves the
cursor to its first bit. `web/src/main.ts` owns that loop and holds a `picking`
flag so it does not chase its own tail.

A field that reads its contents somewhere else used to break that agreement.
`At` costs no bytes where it is declared, so a structure ends where its last
real field ends and what the pointer named sits outside it: the cursor could
not land there. For a WAD that never showed, since the lumps cover the stretch
the directory sits in. For HDF5 it is the whole file: the root structure ends
ninety-six bytes in and everything else is reached by address, so the hex view
had nothing to say about a hundred megabytes the field tree could describe in
full. `crates/core/src/eval/placed.rs` indexes every stretch an `At` placed and
the field that placed it; `locate` asks that index for a bit outside the root
and carries on from there, and a bit covered by nothing is a gap rather than an
error. The walk is pruned by the template (a type holding no `At` is skipped
whole), judged by what a list's first element turns out to be rather than by
what its type could be, deduplicated by stretch, and resumable: it keeps its own
stack, does a bounded number of nodes per go and charges them against the same
allowance every other walk uses, so a five-gigabyte file is indexed across
several questions instead of freezing the first one. Until the walk reaches a
stretch, the bytes there read as a gap, which is what they read as before any of
this existed.

Four holes in that were found on 2026-09-14 by setting what the annotation
column names against what a walk of the whole tree covers, file by file
(`crates/core/examples/cover_probe.rs`). The pruning did not know `Ty::Match`,
so a ROOT key list, which picks what each key leads to by class name, was
skipped whole: `spans` named 768 of an RNTuple file's 25,318 bytes. It was the
pruning and not the order of the file, even though the key list is written
after everything it leads to, since the walk runs to its end before any bit is
answered from it. `places` now names every type rather than ending in a
wildcard, so a type added later stops the build there until someone says
whether it can place anything. The index was asked only outside the root, and a
field nested below the structure the walk down stops in can place bytes inside
the root that none of its ancestors cover: an AppleDouble attribute's value, a
COFF section's relocations, a netCDF record variable's later records. `locate`
now asks the index whenever the walk down ends in a structure none of whose
fields cover the bit, and takes a stretch only if it is narrower than that
structure. This adds no walk, since a gap already asked the same index where the
stretches around it begin and end. Several stretches can cover one bit, and the
narrowest need not have a field there: an Impulse Tracker module places its
instrument, sample and pattern lists each over the whole file. So the stretches
are tried narrowest first, eight at most, and the deduplication is by stretch and
the type it was read as, not by stretch alone, which had kept the empty
instrument list and dropped the other two. A gap ends at the next element of any
list of scattered elements placed over it, not only at the next placed stretch.
And `child_at` stopped at the first child starting past the bit unless the
structure declared an `At` directly, which a switch round an `At` is not: a COFF
symbol table placed past the section data declared after it hid every section.

The inspector reads from the cursor's bit, not its byte, so its integer and float
rows show what an unaligned read would give. Its first mode ("Field") shows what
the template says is there instead: the trail of enclosing structures, the value
(editable, sub-byte fields included), and the type, offset and size.

The panel reads a long value from the document rather than from the node, whose
`Value::Bytes` carries only a 16-byte preview. That is why the core's text and
byte edit limit is 4 KiB (`encode::EDIT_LIMIT_BYTES`) while a row's value column
keeps a 16-byte one: the listing's value column shows a preview, and writing back
a preview would replace the part it elided. A text field is decoded strictly, so
invalid bytes are shown as hex and not editable there; a lossy decode would let
one replacement character be written back over three valid-length bad bytes.

`locate` walks a repeat to find an element, so on a large templated file it costs
what displaying it costs. The memo makes the next call cheap until the next edit,
which is the same coarse-invalidation limit described above.

### The listing
The hex view answers "what is at this address" and the field tree answers "how
is this file put together". Neither reads a file straight through, which is what
a listing is for: one row per field, in file order, with its offset, its own
bytes, and what those bytes say. It takes the main pane rather than sitting
beside the hex rows, since it carries its own bytes column and two of those
would say the same thing twice.

The listing is a flat list of items (`web/src/flatten.ts`) drawn a screenful
at a time (`web/src/listingreport.ts`, the drawing in `web/src/listingdraw.ts`).
Only what is open is walked, so the list's length follows what is open rather
than how big the file is, and a list scrolls by index. Every
item's height is fixed by its kind, and a byte strip, a record table or the
content card, whose height depends on its contents, is measured once it is
in the document and laid out again; the tops are a running total, so a row
drawn taller than it was measured at would slide out from under its place.

#### Which columns show

A row's name and its value are what the listing is read for. The address, the
size and the type of a plain number say how the value is stored, not what it
is, so they are hidden until the row is hovered or selected. A type that is a
structure's name or a list's element type stays, since it says what the row
holds. The setting "Address, size and number type" (`qubero.listing.columns`)
has "Selected row" (the default) and "Every row"; "Every row" puts the class
`rp-all` on the listing and the three columns show throughout.

The value column is never given up for another column. Under 700 px the type
and size columns are not drawn at all, in either setting, and the address sits
after the name.

A sparkline is drawn for a list of numbers and nothing else
(`web/src/viz/sparkline.ts`): a list with three or more elements, every one a
number. It is not drawn for the bytes inside one integer, for text, or for a
list of structures.

#### What arrives open
The listing exists to show the file, so it arrives showing it. A reader who
has to click through folds to reach the bytes will not, and the view is a
table of contents rather than a listing. The rules, with their constants in
`web/src/flatten.ts`:

- Every structure arrives open, at any depth, except an element of a list
  longer than `LIST_OPEN_MAX` (64). Four program headers and ten sections are
  the file and arrive open; a hundred thousand tensors are a list, and each
  arrives as one row that opens on a click. Long lists are still paged at
  `PAGE` elements.
- Past `OPEN_BUDGET` (50,000) items, a structure arrives closed. A tree is
  short lists nested deep, and no list length catches it: an HDF5 chunk index
  is nodes of thirty-six entries each pointing at the next node down, and
  opened whole it is 350,000 rows read from all over a 480 MiB file. That
  outgrew the 32 MiB chunk cache, so the walk never finished: every chunk that
  landed evicted one the walk needed, and the listing re-walked for as long as
  the file was open. The budget counts from the top of the list, so while a
  file is still loading, a fold far down it can arrive open on one walk and
  closed on the next as the rows above it fill in.
- Bytes nothing describes arrive as bytes. A gap longer than `DUMP_MIN_BYTES`
  (16) arrives with a scrolling dump under it: sixteen bytes a line, only the
  lines on screen read, so a four-hundred-megabyte payload costs the same as a
  twenty-byte pad. A gap of sixteen bytes or fewer shows its hex on its own
  row, the way a `reserved` field does. The verdict (`verified zeros`, and so
  on) stays beside the longer ones.
- An opaque field arrives the same way: a `bytes` or `unread` leaf longer than
  the value column's sixteen-byte preview gets the dump under its row. A
  number, a string or a magic reads from its value and gets nothing extra.
- Byte strips of chips, the map of which field is where in a stretch, still
  wait to be asked for: the rows already say that.

What the reader does wins over all of this, and lasts. `ListingState.closed`
holds every fold and every dump the reader shut, `open` every fold the reader
opened that arrives closed, and `bytes` every strip asked for. A key in
`closed` stays closed through every re-flatten, and going to a field inside a
shut fold reopens it. Nothing else reads the raw sets to decide what is open:
the item says, and the report reads the item.

Do not undo this by defaulting things closed again when something gets slow.
The cost of arriving open is one `children` read per open composite per walk,
and the walk runs on change, not on scroll; the levers are `LIST_OPEN_MAX`
for a long list and `OPEN_BUDGET` for a deep one. Past the budget, opening or
shutting a fold walks the whole tree rather than the one fold, since what
arrives open below it depends on how many items are above.

The hierarchy has two heading sizes and then rows. A top-level part gets the
most space above it, a title a size larger than anything under it, its swatch,
its address range, its size and share of the file, and the file map; the
space above is what groups its rows with it, so there is no rule or bar above
it doing that job. A named part inside one is a heading too, smaller, with
space of its own. Everything below that is a row of one fixed height. Under a
heading, each open fold steps its rows' names in by 12px, counted from the
heading rather than from the file, and a faint line runs down under the fold's
marker for as long as the fold lasts; an open fold's name is bold. Only the
name column steps in: addresses, values, types and sizes stay in straight
columns at every depth. Past eight folds a step is 4px, past sixteen there is
none, and the name column widens by up to six steps for a file that nests.
(This replaced a cap of three steps with dimmed names past it, on 2026-09-13:
an open fold and its first child sat at the same x, and a reader could not
tell from anything but the marker's shape whether a fold was open.) A part that is an element of a list carries the
list's name in its title (`pages[1]`, not `[1]`), since the title is what the
rail and the hex view name the part by too.

An image file opens with what it is a picture of. `web/src/contentcard.ts`
reads the whole file the way every view reads bytes, hands it to the browser
to decode, and the listing's first section, "Image", shows the picture scaled
to fit with its size in pixels and the identification sentence beside it; a
picture a few pixels across is magnified by whole pixels, and a click shows
any picture at its actual size. Files over 64 MiB are not decoded and the
card says so. The card is not a part of the file: it covers no bytes, is in no
section, and is neither in the outline nor on the file map, and nothing in it
points at bytes, because there is no mapping from a pixel to the bytes that
made it yet. The decode starts when the listing is on screen, not when a
hidden listing walks the tree for the other views. An edit decodes the picture
again, after the edits have quietened.

A JPEG's tables are drawn as the shapes they are used as rather than as their
fields. `web/src/jpegcards.ts` recognises the four segments worth a card the
way `records.ts` recognises a table, and the listing draws one card in place of
the segment's fields: a quantisation table as the 8 by 8 square it divides by,
put back into that order from the diagonals the file writes it along and tinted
by value; a Huffman table as sixteen bars, one per code length, with the codes
themselves, which are written nowhere in the file, worked out from the counts
behind a control; a frame header as the picture's size, precision, subsampling
and coding, with the channels under it; and a scan as one line saying how many
channels are in it, how much entropy-coded data it holds and how many restart
markers are in that data, with the header behind a control and the bits never
decoded. The reordering is in `web/src/jpegtables.ts`, which has no document
and no DOM in it. Every number on a card is the field it was read from and
goes there when clicked, exactly as a record table's cells do, and every row
of a card's table opens its own bytes underneath. A card is not a heading, so
like the content card it is out of the outline and off the file map; unlike
the content card it covers the bytes of the segment it stands for.

A PNG's PLTE chunk has a card of the same kind (`web/src/pngcards.ts`): the
palette as a grid of its colours, sixteen to a row, with the alphas the tRNS
chunk gives the first entries laid over a checkerboard, and the chunk's length
and CRC on the card's line, marked as the listing marks a wrong one. Which
formats have cards, and which nodes they are for, is `web/src/formatcards.ts`,
a registry by template that the listing, its report and the drawing all ask;
the pieces a card is built from (finding fields while their bytes are on the
way, facts and tables whose every cell is a way to its field) are
`web/src/cardparts.ts`.

A structure the template says is a colour (see "A picture's pixels, from the
bytes to the grid") gets a square of that colour wherever it is shown: its
listing row, which arrives shut since `#dccd80` is what the three samples
under it are for; the inspector, under the value box and beside each child;
its chip in the hex view; and the number of its row in a table. A colour with
an alpha is drawn over a checkerboard. `web/src/colour.ts` draws all of them,
and draws nothing for a structure the template did not call a colour,
whatever its fields are called.

The bytes are shown as text as well, but only where they read as text: three
bytes or more, and mostly printable. A one-byte count of 65 beside an `A`
invites reading a number as a letter.

### The overview
A rail down the left of the hex grid, the listing and the text view,
describing the file before any of them is read and saying where in it the
reader is: its size, what the identification made of it, a map of the whole
file, the parts a template divides it into, and a sentence for anything that
stands out. The aim is that what a reader would find by paging through the
whole file (the last half being zeros, a compressed middle) is on screen
before they page anywhere. It belongs to no one view because "what is in this
file" is the same question from all of them, and it starts folded away
because filling it in reads the whole file. It is the one surface whose job is
navigation; the main view reads and the inspector edits, and the bottom
Structure panel that used to repeat the listing's tree is gone.

The map divides the file into equal buckets, each a power of two of bytes so a
cell stands for a round number, and classifies each bucket's bytes: all zero,
one repeated byte, mostly printable, ordinary data, or high entropy. The scan
behind it lives in `core/src/overview.rs` and runs the way a search does, a
bounded window per step answering with the chunks it needs, because it reads
the whole file and the file may not be here yet. The classes cross to the UI
as one digit per bucket; runs, percentages and sentences are worked out there.
Because the map answers from the bytes alone, it is the one part of the app
that says something about a file no template covers.

An edit throws the scan away and the next step starts it over; one pass over
the file is what the feature costs, so it only runs while the sidebar is
unfolded. The stepping loop does as many steps as a frame allows rather than
one per timeout, because a background tab's chained timeouts are throttled to
a crawl.

A cell of either map is a stretch of the file rather than a place in it, so
picking one selects those bytes as well as moving the cursor to their front.
The panel at the cursor then reads the selection as a number, which is most of
what picking a few bytes out of a map is for.

A bucket is judged as a whole, so a cell says nothing about what is inside it:
the first cell of a model file reads as high entropy although it is the header
and its strings, because the weights that follow fill most of it. Picking a
cell scans that block on its own, at a resolution the block's own size allows,
and reports the block's entropy against the most a block that long could
reach, how many byte values appear, and the commonest of them. That pair is
the honest form: 7.9 out of 8 means dense, 7.9 out of 7.9 means only that
there are few bytes here.

Below that, the block view lists the stretches of the block no field
describes, which is where the byte classes still have something to say about a
file a template already covers. The stretches come from `spans`, whose gaps
are exact, and that is affordable over one block where it would not be over a
whole file; picking one measures it on its own rather than quoting the block's
numbers for it.

The Contents are the listing's headings, taken from `ListingReport.outline()`
rather than worked out again: one source for what the parts of the file are,
so the rail, the listing and the hex view's heading lines never disagree about
their names, extents or colours. A level-0 heading is a row with its colour,
name, size and share of the file; the level-1 headings inside it are
listed under it only while the main view is in it, so a file of a hundred
thousand pages does not carry a hundred thousand lists of cells. The first two
hundred parts are listed and the rest counted, except the part the view is in,
which is always listed wherever it falls. Under the class map sits a layout
strip, the same `fileMap` the headings carry drawn at the rail's width with
every part lit in its own colour: the class map says what the bytes are like
and the strip says which part they belong to, and side by side they let the
reader see that the zeros are the unused half of a page. The listing fires
`onOutline` on every walk of the tree, and a streamed file walks once per batch
of chunks, so the rail compares the new headings with the old and redraws
nothing when they are the same.

The mark follows the main view, not the cursor: whichever view is showing
reports the stretch of the file it has on screen (`onViewport`), and the part
whose bytes hold the top of that stretch is marked and scrolled into view in
the rail, the way a document's outline follows its scroll. `main.ts` passes on
only the showing view's reports, since a hidden listing still walks the file
and paints. Hovering a part lights its bytes on the class map and the strip;
picking one moves the cursor to its first bit, which brings the hex view to
that row and the listing to that heading.

Beside Contents, a Logical tab for the formats `logicaloutline.ts` has an
adapter for (HDF5, GGUF, zip, SQLite, ELF, ISO 9660, WAV, PNG): the file as its own
objects, tables and entries rather than as the stretches they are stored in,
drawn as a tree because that is what it is. It is the tree the bottom panel's
Logical mode drew, moved here with its fold state; picking an object goes to
the field it is stored in, and Ctrl+click on one whose field holds an offset
goes where the offset points. The tree is drawn only while it is on screen and
once per timeout however many changes asked, since reading it walks the file.

A PNG's (`web/src/pngoutline.ts`) is the picture in a line, then its chunks
grouped by the question each answers rather than in the encoder's order:
palette, colour space, text (named by keyword), animation, the compressed
pixels, and the rest, with pHYs in dots per inch and tIME as a date. A run of
IDAT or fdAT chunks one after another is one row, so a picture cut into four
thousand chunks is not four thousand identical rows, and each animation frame
keeps its own.

### The field column
The hex view's right-hand column shows either the bytes as text or, with a
template, what each byte is: every field tinted where it sits, and its name and
value on a chip beside the row it starts on. Clicking a chip selects the field
in all three views. The point is to read a file's structure without clicking
through it field by field, so a template being selected now shows the field
column by default; the text column leads when no template is set, and each of
those two states remembers what the user last chose for it.

A click in the field column never moves the view. Clicking a chip selects its
field and puts the cursor on the bytes the chip is drawn beside
(`chipCursorBit`). For most chips that is the field's first bit. A chip carried
in from above the view puts it on the first byte on screen instead. The chip
for what is left of a structure after its last child, which `spans` answers
under the structure's own path, puts it on the first bit of that rest: in a PNG
the padding and checksum after the last deflate block are a chip named `data`,
and a click there stays there rather than going to `data`'s first byte eight
thousand bytes up. A value cell puts the cursor
on its own first bit. The row the cursor lands in is not pulled wholly on screen
either, as every other cursor move does, because a row cut by the top or bottom
edge would still nudge the view. The reason is the double click: a chip whose
bytes are a document of their own (the corner arrow, `hv-chip-opens`) opens
them in a tab on a double click, and while the first click scrolled to the
field's start, the second landed on some other chip. The keys stay on the chip's
path and also carry where its span starts, since two chips for one path can
stand for different bytes. A heading is the exception: it names where a part
starts, and pressing it goes there, bringing that row on screen.

Below the headings, a chip still says which part of a list it belongs to.
Each span carries the innermost list element whose own bytes hold it
(`Span::element`). The first field of an element is preceded by the element's
name as a plain muted label (`[1] orientation`, a `hv-chip-lead`), and the
bytes of every other element get a faint neutral wash (`hv-band`), so where one
TIFF entry ends and the next begins shows on the bytes. An element the view
already heads, a PNG chunk or a JPEG segment, gets neither. Something a
pointer placed names what placed it on its first field, `← [0] image
description` (`Span::placed_by`, a `hv-chip-from`), and pressing that label
goes to the offset. A stored number that a field of no bits works out from it
alone says both, `red_x 35400 → 0.708` (`Span::worth`).

`Evaluator::spans` feeds it: one call per screenful rather than one per field.
It walks `locate` forwards from the first bit on screen, and does two things
that are not one field each. Slack inside a structure comes back as a gap,
since `locate` answers with the enclosing composite when no child covers a bit,
and reporting that composite would mislabel everything before it. And a long
run of plain numbers comes back as the run: W4V's 512 six-bit codes would
otherwise be 512 entries saying `[0]`, `[1]`, `[2]`, which is less information
than one saying `codes  512 values`. Text repeats are not collapsed, because
GUANO lines are each worth reading.

Colour describes the field's data family, not its arbitrary path, so
numbers, text, markers, named categories, structures and opaque bytes keep the
same small colour vocabulary in every view. The hex grid colours digits and a
hairline rather than filling the byte: neutral fill remains selection, accent
fill plus underline remains the active field, and an outline remains the
cursor. A short vertical hairline marks field boundaries.

How many chips fit is worked out from the text before any are drawn, from the
column width measured on the previous frame. Chips that do not fit on the first
line continue on further lines of the same row, up to three, and only what is
left past the third line is counted on a `+N` chip. Rows therefore vary in
height: the view creates rows by their minimum height and clips the overflow,
row heights are known before layout (chip lines from `chipLayout`, heading
heights from CSS custom properties), and the cursor is kept in view by measuring
its cell against the viewport rather than by row index. The 600-field limit on
one screenful still says so on the last row.

Heading lines for the parts of the file come from the listing's `outline()`,
passed in by `setSections`, and are drawn above the row holding a part's first
byte. They are not rows: they take no cursor and do not shift the row-to-offset
mapping. A run of `[i]` elements of one list on a row folds to one chip,
`name  N values`, so an array of u16 is one chip and not a jumble.

A folded run is one chip on the row it starts on, and the rows under that chip
would otherwise say nothing at all: the reader can see the bytes of 72,000
samples and not one of the numbers they are. So beside every row a run covers,
the column also draws a value table, one cell per element whose bits fall on
that row, in the order of the bytes. `Evaluator::run_cells` answers what the
elements are, one call per run per screenful, the way `spans` answers what the
fields are. The table takes one of two layouts, chosen per run from measured
text the way `chipfit.ts` chooses how many chips fit — measured from what the
element's type can hold rather than from the values that happen to be on
screen, since a window of four-digit samples and the next window holding a
five-digit one must not be laid out differently. Aligned is a grid of the row's
bits, sized so a byte of it has the pitch of
a hex cell, with each cell over the bits its value is stored in; an element the
row edge cuts says its value on whichever of its two pieces is wider, ties to
the piece it starts on, and the other piece is a tinted cell with no text that
says in its tooltip which way the value lies. The wider piece is where the
reader looks for a value, and a 24-bit sample whose first byte is the last byte
of a row would otherwise hang its number off the end of the table over nothing.
The piece with the text is still narrower than the value needs, so the text is
let out of its cell rather than cut short. Uniform is equal cells as wide as the
widest value the type holds, wrapped over as
many lines as the row needs, and is what a run gets when its values do not fit
the bits they are stored in — six-bit codes — or when the core
says an element is not one contiguous run of bits. Flow is the third, for a run
of a decoder's symbols: each cell as wide as its own text, wrapped in the order
of the bytes, so a row of a deflate block reads as the bytes the block produces
with the matches inline as the wider cells they are. That is why a cell carries
a `label` as well as a `text`: `literal 'Q'` on every cell of a screenful is ten
lines of the same two words, where `Q` is one line of the file being unpacked,
and the words are still there in the tooltip. A match and the end of a block
take the marker colour, since where the copying happens is what there is to see
in a block of symbols. Numbers are read from the
right and everything else from the left. The cells are lighter than a chip and
divided by a hairline, since a hundred of them are read as a table rather than
picked out one at a time; clicking one selects that element in all three views
and puts the cursor on its first bit, and the cell the cursor is in takes the
same accent its byte does. The cursor as well as the selection, because a path
does not always name one value: see the packed blocks below. Both layouts
report their height before the row is laid out, like the chips, and both are
written into pooled elements that a scroll never takes out from under a finger.
Only the runs the core folded get a table. The runs the view folds, where a
handful of a list's elements sit together on a row and become one chip, would
cost nothing to draw and are left alone anyway: whether they fold depends on
what the top row carries in from above, so the same row would be one height at
the top of the screen and another below it.

A quantised tensor is the hardest case the table has, and the one it was worth
building for: a GGUF `Q4_0` tensor is a run of eighteen-byte blocks, and one
cell a block would put the word `Q4_0` beside every eighteen bytes of a
gigabyte and say nothing anyone wanted. So `quant_cells` sends the inside of
the block instead — the scale where the scale is, then one cell per weight over
the bits of its nibble — and the table draws what a block really holds. The
order is the order of the bytes and not the order of the tensor's row, which
are different orders: weight 16 of a `q4_0` is the top half of the byte weight 0
is the bottom half of, so it comes first, and the reader is looking at bytes.
Weights never fit the bits they are stored in, four bits being eleven pixels
and `-8` nineteen, so a tensor is always the uniform layout; a five-bit type
keeps a weight's top bit sixteen bytes away and says so with `contiguous`,
which lands in the same place. The scale is the one exception to equal cells:
it is a float, `0.004108`, four times the width of the nibbles around it, and
measuring the table against it would give every weight four times the room it
needs and turn a sixteen-byte row into five lines. So a scale takes its own
width and the weights share theirs. It is also tinted as a marker rather than a
number, which is what the reader wants from it: not the value so much as where
one block stops and the next starts. Every weight of a block shares the block's
index, so the path a cell picks names the block and not the weight — which is
why clicking a cell moves the cursor as well: the inspector's block panel marks
the weight whose bits the cursor is in, and the cursor is the only thing that
can say which of thirty-two was pressed. How many cells one screenful is worth
is worked out rather than fixed, since `q2_k` packs four weights into a byte
where a run of samples is one value to two.

A packed block is a structure marked to read on one row, and `spans` used to
answer it as that row, so a screenful of a quantised tensor came back as one
entry per block and nothing asked `run_cells` for the weights. `spans` now asks
`collapsible` first for an inline structure, as it does for a plain value, so a
tensor of thousands of blocks is the one run its samples would be.

Four files, in the order a value passes through them. `valuefetch.ts` asks the
core for the fields and the elements on screen and holds the last answer while
the next is on its way; `valuelayout.ts` says which of the three layouts a run
gets and how wide the pieces of it are; `valuetable.ts` places one row's cells
in that layout and says what the row comes to; `valuecells.ts` writes them into
pooled elements. Only the last touches the document, and only the first talks to
the core, so the two in the middle are tested without either.

Every heading has space above it, so a part is divided from the one before
rather than butted up against it, and level 0 gets more of it than level 1. The
space is top padding inside the fixed heights the view reads back, and the
heading for the part that starts at offset 0 keeps the old smaller height, since
there is nothing above it to be divided from. That is keyed on where the part is
in the file and never on where the row falls on screen: a row's height must be
the same wherever it is drawn.

The right panel folds to a narrow vertical tab that still names it. The bottom
Structure panel is gone; its tree is the rail's Contents and its Logical mode is
the rail's Logical tab.

#### Fields another field decided

A chip whose field was placed, sized, counted or typed by another field has a
small corner mark (`hv-chip-derived`), and its tooltip lists each such field:
`Position from section_headers[1].offset = 0x120, at @0x114078`. The answer
comes from `doc.origins(path)` and costs a call into the core per field, so
the hex view asks for the chips on screen 60 ms after a draw, 6 ms at a time
(`learnOrigins` in `web/src/hexview.ts`), and writes the mark onto the chips
directly: a row whose chips say the same thing is not filled again.

Resting the mouse on a marked chip for 160 ms draws the Dependencies arrows
for that one field (`HexLinks.setPreview`), whether or not the Dependencies
button is on. Moving off the chip takes them away.

### Sub-byte fields in the hex view
A field of three bits that straddles two bytes is normal in these formats, so the
byte-granular highlight was not enough. A fully covered byte keeps the block
highlight; a partly covered one gets a bar under exactly the bits in the field
(bit 0 leftmost, matching the reading order the core uses). The text column
cannot show part of a byte, so it is tinted more faintly there instead of lying.

Binary mode (`web/src/hexview.ts`) renders each byte as its eight bits, the
cursor addresses one of them, `0`/`1` overwrites or inserts a bit, and Delete and
Backspace remove one. Bytes are split into per-bit spans only where the cursor or
a partial highlight needs it. Selecting binary drops the row width to 8 bytes,
since eight digits per byte is wide.

### Selecting bytes, and which caret says what
A selection is an anchor and a focus, both absolute bits, so it composes with
everything else here that counts in bits. Dragging, shift-clicking and the
shifted movement keys all move the focus; a plain click clears it. Both ends
move as a drag crosses its anchor, so the byte pressed on and the byte under
the pointer are both always in, which is what a hex editor does and not what a
text editor does. Drawing is clipped per visible byte, so selecting a whole
file costs what one row costs.

The selection is deliberately not the field highlight. That one is
accent-coloured and comes from the template; this one is a neutral wash and
comes from the reader, and a byte that is both keeps the field's underline
over the wash. The pane the cursor is in draws it strongly and the other draws
it weakly, so both say what is selected and only one claims the focus.

Shift+Home and shift+End used to mean the start and end of the file. They now
extend within the row, because shift means extend everywhere else, and the
file ends moved to Ctrl+Home and Ctrl+End.

The panel at the cursor reads whatever is selected as one number: unsigned,
signed as two's complement over its own width, and hex, with the bytes also
reversed where the selection is whole bytes lying together and a format could
have stored it the other way round. It is a `bigint`, so a sixteen-byte
selection reads exactly rather than through a float. Bits are taken in file
order, MSB first inside each byte, which makes a selection that does not fill
whole bytes read as a number too: four bits of a header are four bits.

The reading takes a list of runs rather than one, because a value a format
does not keep in one piece is several runs of bits, and putting those back
together is exactly what a reader needs a number for. Nothing in the interface
makes a selection of more than one run yet: the hex grid has one anchor and
one focus. The reading is where that gap will close.

Each reading keeps to one line and is cut short rather than wrapped, since a
sixteen-byte selection is thirty-nine digits and five readings of it would
otherwise fill the panel. Under the pointer, or under the keyboard, two buttons
appear over the tail of the number: Copy takes the whole of it, which is the
answer to a number too long to read, and Edit opens it for typing. They sit
over the number rather than beside it so that it does not get shorter when the
pointer arrives.

Every reading is two-way. Typing a number into one writes it back over the
selected bits: signed accepts a negative and stores two's complement, hex takes
digits with or without `0x`, and the reversed readings write the bytes the
other way round. A value that does not fit says what the range is instead of
being clamped or truncated. Writing is one undo step even where the selection
is several runs, because the runs are one value.

Past 1,024 bytes the number rows are simply absent, leaving the length. Nobody
selects a thousand bytes meaning to read them as one integer, so there is
nothing to explain, and the same limit is what stops selecting half a file from
locking the page up.

Insert mode draws a two-pixel bar on the leading edge of the cursor cell
instead of the overwrite block, in both panes and in binary mode. Which of the
two modes a keystroke is about to do is worth seeing without reading the
status bar, and a block over a byte is the usual way of saying it will be
replaced.

### Saving
`save.rs` turns the piece list into runs. The host composes a `Blob` from lazy slices
of the original plus add-buffer bytes; only bit-unaligned stretches are read through
the core. Written to a new file via `showSaveFilePicker` where available, otherwise a
download. Note: a bit-level insert or delete shifts everything after it, so the rest
of the file is rewritten on save. That is inherent; the UI should show progress.

### Opening a file
Dropping a file anywhere on the page opens it, and an overlay says so while the
drag is over the window: `Drop to open`, and what letting go costs, which is
that the open file closes. Not "replaces", which during a drag reads as
overwriting that file on disk, and nothing here ever writes to the original.
The overlay appears only when the drag carries files, so dragging text across
the page is left alone, and it counts dragenter against dragleave, since
crossing into a child element counts as leaving its parent.

Edits live only in the tab: `Save as` writes a copy, so nothing on disk holds
them. Opening a second file therefore asks before discarding them, whether it
arrives by drop or by the Open button.

### Steps from bytes to value
The At cursor panel lists how a field's value comes out of its bytes, one
conversion to a row: the stored bytes, the bits the field takes, the number, the
sign, the enum name, the formula of a computed value, the codes of a deflate step,
the checksum and its result. `valuesteps.ts` answers with the steps as data and
`stepsview.ts` draws them. A figure that draws one of the steps registers with
`step` in `viz/inspectorsections.ts` and is placed under that row.

The section is directly under the value. For a code of a compressed block and for
a checksum, the steps have the meaning or the result a reader looks at first.

A step is listed only where the core states it. The core does not state the byte
order of an enum or flags type, the base of a pointer, or what a decoder adds to a
stored number such as HLIT, so those are left out rather than guessed from a name.
A field whose only step is reading a plain number has no section.

### The decoded pane
Phase 4 of the hex view plan (2026-12-22). On a wide window the hex view has a
second pane to its right that shows what the bytes at the cursor decode to. The
code is `web/src/decodedpane.ts` (the pane), `web/src/decodedchoice.ts` (what
it shows), `web/src/decodeddock.ts` (its place, its width, the band and
following the cursor) and `web/src/spacemap.ts` (which stored bits made which
decoded bytes). `main.ts` wires them to the hex view.

**Layout.** The workspace is, left to right: the rail, the stored bytes, the At
cursor panel, the decoded pane. The At cursor panel stays where it is in the
document and the pane is added after it, so the panel sits between the two
sides whenever the pane is open. A gutter of 24 px is left on each side of the
panel while the pane is open. The band is drawn in the gutters, and the gutter
before the pane is also the handle that changes the pane's width.

| Window | Rail folded, At cursor open | What the hex view keeps |
|---|---|---|
| 1100 px | No room for the pane. Its folded bar is at the right, disabled, and its tooltip says why. With At cursor folded the pane fits at 300 px. | 16 bytes a row, field chips under the rows |
| 1370 px | The narrowest window the pane fits in, at 300 px | 16 bytes a row, field chips under the rows |
| 1440 px | Pane about 385 px | 16 bytes a row, field chips under the rows |
| 1920 px | Pane 40% of the room the two sides share, about 615 px | 16 bytes a row, field chips beside the rows |

The hex view is never made narrower than a row of 16 bytes with its text
column needs (`HexView.widthFor`). The pane is at least 300 px. Where both do
not fit, the pane is not shown and its folded bar is disabled. Under 1000 px
the bar is not shown either: a later phase covers phones. The pane is only
shown with the Hex view, and only for a file that has a template. The tab of an
unpacked stream has no pane, and neither has the embedded editor.

**Open, close, width.** The pane folds to a bar with its name at the right edge
of the window, as the Overview and At cursor panels do, and opens from it, in
one press each way. It was first a toolbar button, which put Save as on a second
line at 1440 px. Opening leaves the keyboard where it was. Closing puts it in
the stored bytes. The pane is open by default where it fits. The width is 40%
of the room by default
and is changed by dragging the gutter or with the arrow keys on it. Both
choices are kept in `localStorage` (`qubero.decoded.open`,
`qubero.decoded.width`).

**What fills it.** `chooseDecoded` walks from the field at the cursor up to
the root and takes the first of these:

1. A compressed, encoded, scrambled or stored run that holds the cursor: its
   unpacked bytes.
2. A structure that holds the cursor and has exactly one such run among its
   fields: that run. This keeps a ZIP entry's text in the pane while the cursor
   is in the entry's header. A run that is the only item of a list counts as
   the field itself: bzip2, xz and zstd keep what the file unpacks to that way.
3. A record list that a format names the columns of (`isRecordList`: SQLite
   cells, GGUF, pickle): the table. Lists whose columns are only guessed, such
   as a ZIP's records or a PNG's chunks, are left out, because the hex view's
   headings already list them.
4. At the root, a file the browser can draw: the picture.

Unpacked bytes are drawn as a picture when the stream's own template is one
the browser draws, as text when their first 4 KiB are valid UTF-8 or UTF-16
without control characters, and as hex rows otherwise. The views are the
existing ones (`TextView`, `HexView`, `TableView`, `drawCard`), each a new
instance over the stream's own document. The main views are not reused, so
their handlers, which write file offsets, never see a decoded offset.

When nothing applies the pane stays and says "No table, picture or unpacked
data at the cursor."
It does not close, because closing it would change the hex view's width as
the cursor moves, and that changes row heights under the reader. A file
without a template has no pane.

A JPEG's scan is a compressed run too, but its unpacked bytes are the lengths
and values of its codes, so rule 1 leaves it out and the picture stays.

The content is kept by kind and path. A cursor move inside one structure
finds the same key and changes nothing but the mark.

`DecodedPane.isCurrent` is the only thing that says whether the content is of
the file as it is now. It compares two counts of the document with the ones
the content was read at: `Doc.editCount`, which an undo and a redo raise too,
and `Doc.templateCount`, which every template given to the file raises, also
one with the same name. The counts are recorded when the content has been read
and is on screen, never when reading it begins or when a choice of what to show
has to wait for bytes. While `isCurrent` is false, nothing is marked and no pick
is taken from the pane, since the offsets on screen are of the bytes before the
change.

After an edit or an undo the stream's document is read again (`Doc.catchUp`)
without building the view again, unless the stream is now of another kind. A
stream over 4 MiB is read again once the typing has stopped for 400 ms. The old
content stays up meanwhile, and is drawn at half strength when that takes more
than a second. A text view that is resized in that time draws itself again and
comes out empty until the stream has been read: the first edit can do that, by
putting Save as on a second line of the toolbar. After another template the content is built from the start,
because the same path can name another field.

A pick in the pane never changes what the pane shows. The pick moves the file's
cursor, which can land in another structure, so the pane keeps its content
until the cursor or the selection is next moved in the stored bytes. That holds
through edits and undos, and when the pane changes width. A click on a picture
is taken by the pane (`PickRoute`) and does not go through the file's tab.

**Two address spaces.** `spacemap.ts` has two branded number types,
`FileBit` and `DecodedByte`, and is the only place that turns one into the
other. Everything the pane's views report is a `DecodedByte`, and it reaches
the hex view only as `FileBit` ranges that `toStored` returned. One code can
give several bytes, one byte can come from several codes, and a joined stream
is stored in several runs, so both directions return lists of ranges. A PNG
pixel is three spaces away from the file (unfiltered rows, inflated data, the
joined IDAT data), and the map goes through each. A run
whose codec keeps no record of its steps is linked as a whole, with one
exception: a run its archive stored as it is (the core's type for it is
`stored`) is linked byte for byte. Equal lengths alone do not make a run a
copy, since a cipher or a byte swap keeps the length as well. bzip2 has one
step for the whole file, and zstd one for each block or for several, so a byte
of those is linked to that much. The core answers `map_in`
only for a run that is in the file, so for an inner space the step is found by
bisecting `map_out_any` over the output bytes.

Deflate and LZW read the low bit of each byte first and their steps count bits
that way, while the hex view, its cursor and `Doc.locate` count from the high
bit. `spacemap.ts` turns the bits round in both directions (`fieldBits`), so a
`FileBit` is always counted as the hex view counts. The `blocks` field of a run
says which order its codec uses (`lsb_first`). While that field is still loading
a pick marks the whole run, and the codes themselves once it is there.

A range of more than 2,048 steps is not read step by step. Each run it covers
is marked from its first step in the range to its last, so what the file keeps
between the runs is left out. That is done for 512 more runs, and what is left
after those is marked as one stretch.

A PNG's pixels are placed by `pixelPlaces` in both directions. Each row starts
on a whole byte, and the seven passes of an interlaced picture follow one
another.

**Linking.** There is one position, the hex cursor in the file. The link has
an origin, the side that was last clicked or moved by key.

- The cursor or selection moves in the stored bytes: the pane marks the
  decoded bytes they produced (or the table row or the pixel) and scrolls to
  show the mark. The pane's own caret does not move the file cursor back.
- With nothing selected, the pane goes by the one bit the cursor is on
  (`cursorState.bitOffset`), in every mode. On a byte that is its first bit,
  counted from the high end. At cursor and the mark on the value chips go by
  the same bit, so the three name the same code where a byte holds parts of
  several. A press on a chip or Alt+↓ goes to the other codes of the byte. A
  selection marks everything its bits made.
- A pick in the pane: the file cursor goes to the first bit the codec read for
  the picked bytes, the stored bits are marked, and the hex view scrolls to
  them. The pane does not scroll. A click on a character picks every byte of
  it. Escape takes a selection in the hex rows back to one byte, and the link
  with it.
- The side that was clicked never scrolls because of the click.
- Keys go to the side that has the focus, which has the accent outline. The
  pane is read-only: its documents are streams, which refuse edits and say so
  in the status line, and a table or picture takes no typing. Undo, redo, cut
  and paste are refused there too. While the pane has the keyboard the status
  bar says so in place of Overwrite and Hex, and the hex view's cursor is a thin
  grey box. Escape does not move the keyboard to the stored bytes, since the
  next key typed there would be an edit.
- A picture inside a stream, such as a PNG in a ZIP, has no link by the pixel.

**The band.** Drawn for the linked selection only, in the two gutters: from
the rows of the stored mark to the value block of the At cursor panel, and
from there to the decoded mark. Nothing is drawn over the hex view's text and
field columns, over the panel or over the pane. It is left out when the stored
mark or the decoded mark is off screen.

**States.** Closed. Not offered (no room, or no template). Open and: nothing
decoded; loading the bytes at the cursor, before it is known what they are; loading the stream's bytes; unpacking a large stream, with how far it
has got; a stream that would not unpack, with the core's reason; text; bytes;
table; picture.

**The Overview.** The pane's views are not wired to the rail, so only the
hex view moves the rail's mark while the pane is open.

### What a type permits
An enum knows the values it names, a magic field knows the bytes it wanted, and
a `Flags` field knows what each of its bits means. None of that is in the value,
so `Evaluator::explain` returns it separately and the At cursor panel shows it
under the editor: one section, three renderings, absent for a type whose value
already says everything. For the two editable kinds it is also the input, since
clicking a named value or a named bit beats retyping a number.

`Ty::Flags` names bits from the least significant up, which is how every format
that has them numbers them. A bit with no name is still listed: a set bit the
format does not describe is the kind of thing worth noticing, not hiding.
Writing a flags field writes the number underneath, because typing a name would
mean deciding whether it replaced the other bits or joined them.

Some formats name a few values and then stop naming and start counting. A
SQLite serial type names ten of them, and from twelve up every even number is a
blob and every odd one is text, with how far up the number is saying how long
the value is. Listing those one at a time is not possible and reading them as
unknown is not true, so an enum carries runs beside its cases: a first value,
how far apart the values of the run are, and a name written with `{n}` where the
count goes. Two runs at a step of two is how one range holds both. The number
underneath is untouched, so a switch still sees it, and the panel says what the
value is called rather than that nobody named it. Nothing reverses: writing by
name still only finds the values named one at a time, because "text, 2 bytes"
is a description of the bytes elsewhere rather than a value to choose.

### Search
A search is a series of bounded steps rather than one scan. The file may be
larger than memory and its bytes arrive a chunk at a time, so a call that ran
to the end would either block for minutes or read bytes that are not there. One
step reads a window and answers with a match, with the chunks it needs, or with
where to carry on; the browser drives that loop on a frame budget, so a scan
over gigabytes still repaints and still takes a click to stop.

Windows overlap, or a match lying across a join would vanish. A literal
overlaps by one byte less than itself. A pattern has no length to go on and
overlaps by four kilobytes, which is the one limit here: a regex match longer
than that and lying across a join is missed, and that is written down rather
than hidden.

Offsets are bytes. Everything else in the core is bits and this is the
deliberate exception: a needle that could start at any bit would match noise in
most files.

`^` and `$` are refused with a reason and a way round. A window is not a line
and not the file, so they would match wherever the search happened to stop
reading, and quietly finding the wrong thing is worse than saying no.

Case folding is ASCII. Matching E-acute to e-acute means knowing the encoding,
and a hex editor does not know what encoding a stretch of a file is in.

Replacing every match is one thing the user did, so `Document::begin_batch`
folds the edits into one undo step. A batch that changes nothing leaves no step
behind, since the snapshot is taken at the first edit rather than when the
batch opens.

regex-automata is what the search is built on, and it costs 537 KB of the
module. The Unicode tables are left out, which is most of a regex engine's
weight and no loss over bytes. It was the core's only dependency when this was
written and is not any more: the decoders brought miniz_oxide, ruzstd,
lzma-rs, bzip2-rs and lz4_flex with them, and `THIRD-PARTY-NOTICES.md`, which
is generated, is the list that stays right. The signature database is already a module of
its own fetched on first use, and doing the same for the regex engine is the
obvious next move: the main module would hand it windows rather than owning the
search.

### A field that says "the same as the last one"
MIDI running status is what this is for. A message may leave its status byte
out and mean the same status as the message before it, which most files written
by a sequencer do, so it is the normal case and not a corner one: the three
files Windows ships have 24,420 events between them that leave it out.

Three additions carry it, and none of them is about MIDI. `Expr::Peek(bits)`
reads where a field starts without taking the bits, so a field can exist only
when the byte says it does: `Peek(8) / 128` is 1 for a status byte and 0 for a
data byte, and the switch already there does the rest. `Expr::Prev(name)` is
field `name` of the element before this one in the nearest enclosing list, and
zero outside one. `Expr::Or(a, b)` is the first of the two that is not zero.
`Ty::Computed(expr)` is a field of no bits whose value is worked out, so
`Or(status, Prev(effective_status))` is a field and not a special case. It is
not editable, because there is nothing in the file to write.

Element `n` asks element `n - 1`, so a computed value is kept on the resolved
node. Without that a track of ten thousand events is ten thousand frames deep,
which is a stack overflow rather than a slow answer. The elements of a list are
already resolved in order, so every one of those lookups is a memo hit.

The spec says a system message cancels running status; this carries it through
one instead, which is what lenient sequencers accept. It can only misread a
file that is already invalid, where the alternative was to stop reading valid
ones.

### A chain of fields read from its far end
Read in order, element `n` finds element `n - 1` answered. Read first, with
nothing asked before it, it asks its way back through every element in front
of it, and each of those questions is still open while the next is asked. An
Arrow record batch does this with its nodes, each working out which column it
is from the node before, and so does a switch keyed on the element before, a
length taken from it, or a search back by label. In wasm the stack is two
megabytes, twice what rust-lld gives a module unless told otherwise
(`crates/wasm/build.rs`), and running out of it takes the whole module down,
so three guards stand in the way (`eval/go.rs`). They are measured against
640 KiB, which fits in the one megabyte with room over; the second megabyte is
margin, not more for a read to spend.

- `DEEPEST_PATH`, 128 components, for the nesting of the file.
- `DEEPEST_QUESTION`, 110 expressions open inside one another, for chains like
  the one above. It is counted per expression, so arithmetic between fields
  counts too.
- `STACK_BUDGET`, 640 KiB of stack measured while a size is worked out, a
  backstop for a shape that costs more per step than anything measured.

**A refused read is asked again.** The outermost expression of a read that
comes back refused for depth asks the same question a second time, and this
time every sixteenth expression on the way down is kept: where it was asked,
what it was and which reading it wanted. When the refusal comes, the kept ones
are asked again from the deepest up (`eval/again.rs`). Each reads down to the
one kept below it, which by then has its answer remembered on its node, so no
stretch is more than sixteen deep, and the original question at the top reads
through. What stays refused is what no order helps: a question refused twice,
or one that leaves nothing deeper to ask, which is an expression nested past
the limit in itself. Nothing is kept on a read that is not refused, because
keeping would cost every expression; the count check on the way in is all an
ordinary read pays, about 150 bytes of stack per expression.

**A refusal is written out at the top.** A refused read says which field and
expression it stopped at, but where it stopped is the deepest the stack gets,
and writing an expression out costs a frame for every level of it. Written
there, the rest of an expression two hundred sums deep took more than a
megabyte of stack in a debug build. So the refusal names only the field where
it stops and keeps a copy of the expression, and the outermost expression
writes it in once the read has come back up.

**An expression reads a value, not a node.** A field an expression names goes
through `value_of`, which places the field, measures it and reads its value.
The whole `NodeInfo` also works out a name, a type name, a unit, prose,
editability and how the text reads, all thrown away there, and its frame stays
open while the rest of the chain is read beneath it. Measured by painting the
stack in a release build, the dearest shape went from about 8 KiB an
expression to 5.1 KiB: 88 of them took 453 KiB, where at 8 KiB they came to
about 690 KiB, more than the budget. 640 KiB would carry 124 at the new rate,
but a thread of 640 KiB gives a read only 608 to 613 KiB of it, and a chain
read to a limit of 120 ran out there. The limit is 110, where the dearest
shape takes 573 KiB. In wasm only one reading has been measured, while the
limit was 88: the last Arrow node above read first, 88 deep and asked again,
which wrote over 94 KiB of the wasm stack run in Node against 178 KiB of a
native one.

**A list of a named type has a stride.** An element written as the name of a
type is placed and measured as the type it stands for, so a run of them is
placed by multiplying rather than walking (`stride` looks through the name).
The kind totals ask more than a stride: they walk element 0 and multiply its
breakdown by the count, which is only honest when every element has the same
fields of the same types. A fixed number of bits does not promise that. A
field pointing elsewhere costs no bits, and a minidump's directory is a run of
twelve-byte entries each pointing at a stream of its own; a window of fixed
size can hold a type chosen as it is read, which is how Arrow keeps its nodes
sixteen bytes. Multiplying either counts element 0's answer for every element,
so `same_shape` leaves out pointers and choices. For every file in the sample
collection that a template reads, the totals now equal what walking every
element gives, which they did not for eleven of them before, Arrow's among
them. The Diagram view's count multiplies element 0 the same way and asks the
same `same_shape` (in `eval/size.rs`); see "Exact or labelled" below.

**Tests keep the stack honest.** The tests run on the stack
`.cargo/config.toml` gives them, which is far more than any reading has where
it ships. `deep_questions` and the Arrow nodes read first in `arrow_real` read
on threads of 640 KiB in a release build and 4 MiB in a debug one, whose
frames are six to ten times as large. Those threads give a read 608 to 613 KiB
and 3.93 to 3.98 MiB. The dearest shape there, read to the limit, takes 571
KiB and 3.5 MiB, so a read whose stack per expression grows by about a
fifteenth overflows `deep_questions` in a release build, and by about an
eighth in a debug one. The Arrow read takes 216 KiB and 2.5 MiB, and
overflows a debug build when its stack grows by about three fifths.

### A structure that says which field names it
A RIFF chunk is identified by its `id`, a PNG chunk by its `type`, a wasm
section by its `id`. Nothing generic can work that out: guessing at the first
primitive child works for RIFF and fails on PNG, where the length comes before
the type. So a structure declares it. `named_by` is the field whose value names
the structure, and `contents` is the field that is merely what it holds.

`named_by` is a path when the name is further in: an RTF item is named by
`body`, and what names the body is the body's own `named_by`, so a control
word names the item by its word and a text run by its text. A group is named
by `items.0`, its first item, which is the control word that says what the
group is. Where the path lands on a structure with a `named_by` of its own,
that is followed; where it lands on one that is only its `contents`, the
contents are read; a path that reaches nothing leaves the row bare. The path
goes down only, so the recursion is bounded the way the file is. Landed
2026-09-18; before it `named_by` named one field and stopped, and a row whose
name sat one structure further in had to be rescued with `contents`, which
says something else.

A node is then labelled `[9] code` rather than `[9]`: the index says which of
thirteen, and the name says which one it is, and both are worth having when two
of the thirteen are custom sections. `contents` drops a step from the trail the
linear views build their headings from, since `sections[9] code, body` says
nothing `sections[9] code` did not.

The label is worked out where a node is read rather than where it is resolved,
because it means reading a sibling and resolving has to stay cheap. A naming
field that has not streamed in yet leaves the node with the name it had.

### Names through an encoding's own steps
A label for a field another field was read from is a path. Most are already in
the format's terms, `tensors[3].offset`. A format whose metadata is written in
a self-describing encoding is not: Thrift's compact protocol keeps a struct as
a list of (id, value) entries, so the field Parquet's specification calls
`meta_data.dictionary_page_offset` was labelled
`fields[id = 3].value.fields[8].value`, and a column chunk's descriptor
`footer.fields.row_groups.value.elems[0].fields.columns.value.elems[0]`. True,
and most of it is the encoding talking.

`StructDef::encoding` (2026-09-15) marks a structure that is only an encoding's.
`EncodingStep::Wrapper { through }` stands for one of its fields: a Thrift
struct for `fields`, a Thrift list for `elems`, a FlatBuffers offset for what it
points at, a bencode or CBOR item for its body. `EncodingStep::Member { tag, through }`
is one entry of a tagged list: a Thrift field, named by its `id`, or a bencode
or CBOR map entry, named by its key. `eval/shortpath.rs` names a path through
them without them: the step into a wrapper's field is left out, a member is
named by what its tag reads as in place of its index, and an index sits on
whatever holds the list. So the two labels above read
`meta_data.dictionary_page_offset` and `footer.row_groups[0].columns[0]`, an
Arrow record batch `footer.recordBatches[0]` rather than
`footer.root.table.recordBatches.vector.elements[0]`, and a torrent's
`info["piece length"]`, quoted because the key is not a name. A member whose
tag reads as no name, a Thrift field id the schema does not know, keeps its
stored steps, `meta_data.fields[17]`, since `meta_data[17]` would read as an
element of a list called `meta_data`.

It is its own mark rather than read off `named_by` and `contents`, which mean
less. A RIFF chunk is named by its `id`, and a chunk called `LIST` is not a
field called `LIST`; a wasm section's `body` is its contents, and
`sections[9].body` without that step is `sections[9]`, the section. And a
structure can stop naming its contents while the step is still the encoding's:
Parquet's `ColumnChunk` adds `data` beside its Thrift `fields`.

The path the file stores is not thrown away. `Origin::label` is the short name
and `Origin::stored` the stored path where they differ; a joined stream's part
has the same pair, and `Relation::written` names its fields the short way with
`Relation::template` keeping the expression exactly as the template writes it,
so a formula and the row above it name one field one way. Both are worked out
only for labels written as a path from where they were worked out (a gather's
record, a chain's link, a pointer, a tagged search, an element of a list), and
only for a collector that shows values, so the graph pays nothing. The panel
shows the short names everywhere. A `Paths as stored` switch on the Properties
heading, offered only where some name on the panel is stored another way and
remembered across files, adds a muted `stored as` line under each such name,
and `in the template` under a formula. A clause gets the line only when its
row has no working, since otherwise the working's own row names the same field.

### A structure that reads on one row
`StructDef::inline` says that a structure is one thing rather than several. A
wasm instruction is an opcode and its immediate, and an `op` row followed by an
`imm` row says less than one row saying `local.get 0`.

Only the linear views honour it. `Evaluator::spans` trims a located path up to
the outermost inline ancestor and joins the fields' values into `Span::line`;
`locate` is untouched, so the cursor still lands on the bit it is on, and the
field tree still opens the structure up. That split is the point: the flag is
about reading, not about what the bytes are, and the two places that need the
bytes exactly are the two that ignore it.

Values on a shared row are written shorter than the same values on rows of their
own, because a row that holds several of them has less room for each: a named
number gives its name and drops the number behind it. A field of no bits
contributes nothing rather than an empty string, which is what the switch for an
opcode with no immediate selects.

### PE
The DOS header, the PE header, the optional header and the section table.
Three things in it are worth knowing, because each is a thing the IR had to be
able to say. The stub between the DOS header and the real one has a length of
`pe_header_offset - 64`, and since a length expression can only name a field
beside it or above it, never one inside a sibling, the stub belongs to the DOS
header rather than sitting next to it. The optional header comes in a 32-bit
and a 64-bit shape told apart by its own first two bytes, so `Switch` picks
between them from a field inside the struct being switched. And a data
directory entry is an address and a length with nothing saying which directory
it is: position decides, so `Switch` on `Expr::idx()` gives entry three the
type name `exception`.

Sniffing it needs more than a magic number. A DOS executable and a Windows one
both start `MZ`; only a `PE\0\0` at the offset held at 0x3c separates them, so
`sniff` is given 1 KiB rather than 64 bytes. A file whose header sits past that
is left unclaimed, since reading a Windows program as a DOS one would describe
the stub that exists to say it needs Windows.

Not yet described: the section contents, so imports, exports, resources and
relocations are all gaps. The characteristics fields are numbers, and want the
named-bit type the IR does not have.

### MS-DOS executables
The same fourteen words, and then a different file. `dos.rs` owns them and
`pe.rs` extends them, so the header a DOS program shares with every Windows one
is written once.

What follows those words is where the format earns a template. The relocation
table is at the offset the header gives rather than where it falls, so a gap of
`relocation_table - 28` precedes it; a file with no relocations points nowhere,
and `Switch` on the count is how the IR says that the field means nothing then.
The header ends at `header_paragraphs * 16`, which is what `SizeOf` on the
relocation area is for: what ends the header is the count in it, not the sum of
what has been read. The program is whole pages less the unused tail of the last
one, with a count of zero bytes meaning a full page, and since there is no
conditional expression the full page is its own `Switch` case rather than a
subtraction that would have to know it is zero. What is left is the overlay:
bytes DOS never loaded, which is where a self-extracting archive keeps its
payload. Across 162 DOS executables in hand, every one of these adds up with no
field in error.

The fields are flat in the root struct, as SQLite's are and for the same
reason: `pages` and `header_paragraphs` have to be in scope where the program
after them is sized.

Which `MZ` files it claims turns on `relocation_table` at 0x18. A DOS program's
relocations start before 0x40, which is where the pointer to a later header
would have to be, so such a file is a DOS program and nothing else. A file that
leaves room for one is claimed only once the bytes it points at have been seen
and are none of `PE`, `NE`, `LE` or `LX`: a Windows 3.x program is left to the
rule database, which can name it, rather than to a template that would describe
its stub.

### The signature database
A third source is the weakest and the widest: one database of about twelve
thousand formats that a file's first bytes are checked against directly,
without a magic engine.

Two lists go into it. Wikidata's "file format identification pattern" property
(P4152) carries around 9,400 patterns on as many items, most of them imported
from TrID and PRONOM, and it knows formats neither `file(1)` nor a template
does: Parquet, UF2, Godot resources. The other list is the `file(1)` magic
rules themselves, the 2,400 top-level ones that pin a run of bytes at a fixed
offset. The compiled database in the wasm module reads the same rules but
answers with only its single strongest match; here every rule that matches is a
row, so a file the strongest rule called a ZIP still shows what else it could
be. Between them the two lists overlap heavily, which is the point: two
independent lists saying the same four bytes mean PNG is worth more than one
list saying it twice.

Both know hundreds of formats that are ZIP or XML underneath, whose pattern is
the container's, and 140 whose whole pattern is a `<`. So a match is ranked by
the bytes it pinned down, with the file's extension worth a few more when the
format lists it, and names the file only when nothing else could and the best
match stands alone with either the extension behind it or eight bytes of its
own. The dialog shows them all, best first, with a crowd that matched the same
bytes folded into one line, says which list each came from, and links a
Wikidata row to its item and, where there is one, its English Wikipedia
article. A `file(1)` row's name is the sentence the rule prints, cut at the
first value the rule would have filled in from the file, with an ellipsis when
something was cut.

That rule about standing alone was written when there was one list, and the
second one showed its edge: where both lists know a format and pin the same
bytes, the two rows tied and neither named the file; Parquet, RAR 5 and HDF5
went unnamed that way, forty of the 396 sample files. So a tie between one
`file(1)` rule and Wikidata items on the same bytes is not a tie between
formats, and goes to the rule's label, which is what the `file(1)` module
would have written. A tie within one list is two formats that cannot be told
apart, and still names nothing.

A signature is stored once however many formats claim it, and the file holds
one array a column rather than one object a format. The two together fit both
lists into less space than the Wikidata half alone used to take.
`tools/wikidata/fetch.mjs` asks the query service and `build.mjs` writes
`tools/wikidata/formats.json` plus a report of every value it had to read some
other way than as written, or could not read; `tools/signatures.mjs` merges
that with the magic rules into the file the page reads.

Matching probes an index rather than running every pattern. A pattern that is
one run of literal bytes at a fixed offset from the start, which nearly all of
them are, is filed by offset, then length, then those bytes; a probe is one
slice of the file and one map lookup. What is left, the patterns with a gap,
alternatives or a byte range and the fourteen measured back from the end of the
file, is still run one at a time.

### Which answer names the file
Four sources answer, at different times: the template as soon as the first
bytes are read, the `file(1)` rules once their module has loaded, the tool
signatures and the format signatures after their fetches. `identity.ts`
decides in one place, from whatever has answered so far, and `filetype.ts`
redraws the toolbar, the overview and the dialog from that decision every time
an answer lands, so nothing on screen depends on which answer came last.

A template that read the file outranks the rules that matched its bytes,
unless the two agree about the format, in which case the rules' sentence is
the name because it says more: the template calls a PNG a PNG, the rule says
it is 1280 by 720. Agreement is a shared extension or media type first, and
the words of the sentence only as a last resort, with the words that are in
every sentence (data, file, archive, image) left out. A weak template, one
that infers rather than matches (zlib's two bytes that agree with each other,
a pickle that parses to the end), yields to the rules either way. With no
template the rules name the file; failing them, the tool that built it;
failing that, a signature the extension vouches for or one long enough to
vouch for itself. The dialog lists every answer under the chosen one, each
with what it rests on, and marks the ones that name a different format.

The case that forced this was a Parquet file called "PARity archive data":
not a ranking problem in the end but a parsing one, the engine dropping the
NUL from the end of `PAR\0` so that the rule matched `PAR1` (fixed in the
copy of `pure-magic` under `crates/vendor`, and 333 rules end that way). The
ranking is the safety net for the next one.

### What made a file
A second database answers a different question. Where `file(1)` says what
format a file is, the Detect It Easy signature rules say what tool produced it:
which packer, which compiler, which protector. That is what someone opens a DOS
executable to find out.

A rule is a small JavaScript program. `diescript.rs` reads the ones that say
everything in their own text, which is a test on a byte pattern and some
assignments, and counts the rest by reason. Of the 1,435 rules shipped, 683
are read; every one of them recognises bytes built to its own pattern. The DOS
rules read far better than the Windows ones (490 of 596 against 193 of 839),
because a PE rule usually asks about imports or .NET metadata rather than about
a run of bytes.

A branch's test is a tree, not one comparison: rules join tests with `&&` and
`||`, negate them, and break them over lines. What they may not do is nest.
A rule whose branch body holds another `if` is refining its answer rather than
offering an alternative, and reading the inner test as a branch of its own would
have it match every file the inner test happens to be true of. Such a rule is
skipped. The
pattern language is implemented from its definition in the engine's `xbinary.h`
rather than from the shapes these rules happen to use, because the same engine
is a shared submodule across the author's other detectors.

Two anchors. A `.COM` is loaded flat, so its rules test from the first byte; an
`MZ` executable's test from the instruction the loader jumps to, worked out from
the header. An entry point outside the file, or a packer's negative code
segment, means the rule is skipped rather than tested somewhere wrong.

Three anchors, then. A `.COM` is loaded flat, so its rules test from the first
byte. An `MZ` executable's test from the instruction the loader jumps to, worked
out from the header. A Windows executable's do too, except that its header gives
the entry point as an address in memory, so the section table has to turn it
back into a place in the file; an address in the part of a section that only
exists once loaded has no bytes behind it and the rule is skipped.

Which bundle to fetch comes from the file. Anything starting `MZ` gets `pe.sig`
or `msdos.sig` depending on whether a PE header sits where the DOS header
points, the same question the built-in sniffer asks. A small file nothing else
could name gets `com.sig`, since a `.COM` has no header to declare itself and
the format's own 64 KiB limit is the only constraint there is.

Nothing is converted. `tools/die.mjs` fetches a pinned commit and concatenates
the rule files byte for byte, author credits included, with a marker line before
each. Updating is bumping the hash and running it again, which is the whole
point: a database that had been rewritten into another format would need its
changes merged by hand every time upstream moved.

### Which BASIC runtime a DOS program wants
One answer is the editor's own, because no rule can give it. Microsoft's 1980s
BASIC compilers produced two kinds of program: one linked against
`BCOM<version>.LIB`, carrying its runtime inside it, and one linked against
`BRUN<version>.EXE`, which stays a separate file and has to be on the disk or
the program prints `Cannot find BRUN20G.EXE` and quits. Which of the two a file
is, and which runtime it names, is the first thing anybody opening one wants to
know, and it is the reason such a program will not run today.

A signature rule cannot say it. The entry point of one of these is a far call
into the loader stub the linker put at the end of the program, and the segment
it calls is different in every program, so an entry-point pattern has nothing
fixed to match. What is fixed is the stub itself: it ends the load module and
its last string is the file name it asks DOS to load. `dosbasic.rs` reads it
from the last 8 KiB of the load module, and from the load module rather than
the file, so a self-extracting archive carrying `BRUN20G.EXE` as its payload is
not mistaken for a program that needs one. Over 188 DOS executables in hand it
answers for 8 and stays silent on the rest, including the runtime itself.

The name is reported as the file writes it, and nothing is made of it: mapping
`BRUN20G` to a product version would be a guess about a naming scheme nobody
documented. A detection of the editor's own is marked `source: "qubero"`, so
the dialog credits it to reading the file rather than to a database that never
made it.

Rules test the first 64 KiB, but a DOS executable is read to 1 MiB, since the
stub is at the end of the program and so is the entry point of anything but a
small one.

### Naming a file
Every file is identified using the rule database of the `file` command, through
the `pure-magic` crate, and the rule's own sentence goes in the toolbar beside
the file's name. A format with a template gets one too: `PNG image data, 8 x 4,
8-bit/color RGBA, non-interlaced` says things the template does not. Only a file
without a template is kept waiting for it, so a templated file says nothing
until it knows rather than flashing a progress message over a file it can
already lay out.

The rules and the engine that runs them come to 1.7 MB of wasm, more than five
times the editor itself, so they are their own module (`crates/magic`, built to
`web/src/pkg-magic`) rather than part of the editor's. `doc.ts` imports it on
two occasions: when `formats::sniff` has come up empty and a file needs naming
now, and speculatively once a file is open and the browser is idle, since the
next file dropped may be one no template covers. The speculative fetch stops on
a connection that would rather not have it, meaning Save Data or anything the
browser rates below 4G; those sessions fetch on demand instead, and the toolbar
says `Identifying file type...` while they wait. Identifying against a database
already in memory takes tens of milliseconds, under the 300 ms that message
waits for, so a prefetched session never shows it.

Rules count offsets from the start of a file, so `identify` hands them the
first 64 KiB and nothing else. Rules that search rather than test a fixed
offset see only that far, and the handful that measure from the end of a file
cannot be answered at all. The database's own last-resort answers (`data`,
`ASCII text`) are dropped: they say less than the hex view already shows.

The rule that named the format also says where the format's signature is, and
that much is expressible: `magicrule.rs` reads the rule file and turns a
level-0 test of fixed bytes at a fixed offset into a one-field template. The
Fields table then has a row, the hex view tints those bytes, and the select
says `Template: zip (signature only)` so nobody mistakes it for a real one.
Everything after the signature is left undescribed rather than covered by a
catch-all, because the rule says nothing about it and the annotation column
already shows what no field covers.

Of the 349 rule files shipped, 2,980 level-0 rules pin fixed bytes at a fixed
place and 2,590 come back exactly right. A file matching two rules gets no
template at all: a template that contradicts the name is worse than none.

The parser is in core, not in the magic module, because the two wasm modules
have separate heaps and a `Template` built in one cannot be handed to the
other. The rule text crosses the boundary instead: the magic module names the
rule file, `doc.ts` fetches it from `web/public/magdir` (generated by
`tools/magdir.mjs` from the same crate the compiled database came from), and
core turns it into a template.

Licences travel with the code, so `tools/notices.mjs` regenerates
`THIRD-PARTY-NOTICES.md` from `cargo metadata`; run it after changing
dependencies. It lists only the licence arm actually taken, since reproducing
the GPL under a crate taken under BSD terms would claim otherwise.

### A format written inside another one
The EXIF block of a JPEG is a whole TIFF file, header and directory and all,
written into a segment partway through. Reading it twice, once as TIFF and
once as EXIF, would be two descriptions of one format that could disagree.

What stopped the one description serving both was that `Ty::At` counted from
the start of the file, and an embedded TIFF counts from its own first byte.
So `At` carries an anchor now, the same three choices `PointerList` already
had. `Anchor::Window` is the nearest `Sized` around the field and falls back
to the start of the file when there is none, so the TIFF sits in a window of
its own and the one layout is a file when it is a file and a copy inside
something else when it is not.

Borrowing the description needed one more thing. Named types live on the
`Template`, so a bare `Ty` handed to a borrower cannot carry the names it
refers to, and a directory whose entries point at directories is nothing but
names. A `Part` is the type and its vocabulary together: `tiff_part()` hands
over both, `Template::with_part` takes them in, and there is no way to place
the description and leave the names behind. Names are prefixed by the format
they came from, `tiff.Ifd.le`, because the table they land in is shared. A
scoped lookup would have been the tidier answer and is the wrong one: three
places in the evaluator resolve a name, two of them without a path to scope
by, and forgetting to scope a fourth would fail quietly, where forgetting to
register fails loudly.

An offset that names a place can name a place already open, and that is a
ring. Every other way of placing a child moves forward, so a type referring to
itself is bounded by whatever contains it and must end; an `At` is the one that
is not, and a ring is not slow but endless, since the cursor asking what covers
a byte would go round it forever. Placing an `At` child now asks the line of
ancestors whether any of them is the same type in the same place, which is what
makes two nodes one node, and refuses the step that would close the loop. Only
ancestors: two entries pointing at the same string are two entries pointing at
the same string. A count of the pointers above comes with it, so a chain that
is not a ring but is a million long is stopped as well. What a type is called
is settled before comparing: the pointer says `tiff.Ifd.le` and the node
already open there remembers the structure that name stands for, and comparing
the two as written would have the guard quietly never fire on the one shape it
was built for.

That guard is what makes the three pointing tags safe to follow. `exif ifd`,
`gps ifd` and `sub ifd` hold the place another directory begins rather than a
value, and what the first two point at is read against another set of tag
names: tag 1 is `subfile type` in a TIFF directory and `latitude ref` in a GPS
one. Splitting the tag spaces also bounds the recursion, since nothing in the
camera's names points back.

The same anchor settled the other half of a TIFF entry. Four bytes hold the
value when it fits and where to find it when it does not, and nothing in the
entry says which: it is the size of the type times the count. That is a field
of no bits, and the switch is on whether the answer is over four. A value that
does not fit is read at its offset from the window, so a camera's make and
model and exposure are strings and fractions rather than three numbers that
happen to be small.

### A stream read as the fields inside it
A ROOT record is a nine-byte block header and then a zlib stream, and
everything the record is *for* is on the other side of it. Read as
`bytes[3824]` that is honest and useless. The same is true of an RNTuple
anchor, and there it is worse than useless: the anchor holds the offsets of the
two envelopes that describe the whole ntuple, the anchor is normally
compressed, and so a file whose entire shape is written down plainly reads as
one grey run.

So a template may say what a run is compressed with, and the reading opens it.
`Ty::Decoded { codec, inner }` is applied to a run of bytes and changes nothing
about the run: the field is at the offset it is at, it is as long as the file
makes it, and its bytes are the compressed bytes. What it gains is one child,
`inner`, read over the bytes the run comes to. Sixteen codecs so far, besides
the one that copies: zlib, raw deflate, a gzip member, zstd, one LZ4 block, one
FastLZ block, xz, an lzip member, a bzip2 stream, `compress`'s LZW, undoing a
PNG's per-row filters, reading the low bits of ARGB pixels and of RGBA 1-1
pixels, PICO-8's pxa packing and the older code packing before it, and
Picotron's `pxu`. A compressed stream never says how long it is, so one with
no length of its own is written inside a `Sized` that does.

**Spaces.** The file is space 0 and every offset in the IR is a bit of it.
Each `Decoded` node opens another, numbered as it is opened, and a field read
inside one counts from the front of the decoded bytes: the ROOT object is at
`+0x0` of its record's stream and at no address in the file at all. Every node
carries the space its offset belongs to, and every read in the evaluator goes
through one place that dispatches on it, which is what keeps the two from
leaking into one another.

The exception is what makes an RNTuple anchor work. An offset counted from the
start of the file means the file, whatever space the field naming it was read
in, so `At { anchor: File }` and a pointer list anchored the same way go back
to space 0. The anchor's `seek_header` is a number that exists only inside the
stream, and the envelope it names is 282 bytes into the file; both of those are
true at once, and this is the rule that says so.

**Cost.** A decoded buffer is kept per node path, capped at 64 MiB. A run past
the cap, a run the decoder will not read, and a run that does not start on a
byte all read as the bytes they are, with the node saying which of the three it
was: a kind, not a sentence, so the interface does the wording. A broken block
must never take the listing down with it. The buffers go when the memo goes,
and an edit drops them even when it is an edit the memo would otherwise have
kept: everything inside a stream is at offset 0 of its own space and so looks,
to a `forget_after`, like it ended before any edit anywhere.

**What the views do.** `locate` never returns a node in a decoded space: no bit
of the file is a field of what came out of a stream, so the cursor stops above
those. It does not stop at the run. What the decoder *read* is bits of the
file, and the second child of a `Decoded` node is exactly that, laid down from
the trace (see "What the decoder read, as fields"), so a bit of a deflate run
is a bit of a block header, or of a Huffman table, or of one literal, and the
cursor says which. Bits a wrapper put in the run and no block covers, zlib's
two header bytes and its Adler-32, still answer with the run itself. The
listing nests the children under the stream through the
ordinary `children` call, and writes their addresses with a leading `+`,
`+0x1c`, because `0x1c` of a stream and `0x1c` of the file are different bytes
and a reader comparing the listing against the hex view has to be able to tell.
Their headings are a level under the stream, never a top-level part of the
file. The inspector already had the stream in its trail, since the trail is the
line of ancestors, and now says beside the address which space it is in.
Nothing decoded is editable: a decoded byte is a function of every compressed
byte before it, and there is nowhere in the file to put a change. A stream
opened as a tab asks the same questions from the stream's contents down, in
bits of the tab: see "A tab over a stream" below.

**A tab over a stream.** A stream opened as a document of its own reads as the
template the stream declared, with the file's named types beside it. That
template names what is outside the stream as freely as anything else in the
file does: a PDB stream is as long as an entry in the directory says and holds
what its number in the list says it holds, an HDF4 dataset's values are laid
out by the dimension record beside the run, and a ROOT basket's entries are
counted by its key. A reading of the stream's bytes on their own has none of
that above its root, and that is what a tab used to be. The `tab_probe` example
opens every stream the listing offers across the sample collection: read that
way, 295 of 549 failed at the root: 118 Parquet pages' values, 102 ROOT
baskets, 13 ROOT objects, 48 Arrow buffers, 9 PDB streams in pieces, 3 HDF4
datasets' values and the two below that still do. A deeper walk of the Parquet
and CDF samples found 12 more Parquet pages and 2 CDF variables' data that
failed the same way, and all of those read now.

So a space whose template the stream declared keeps no reading of its own.
`Space::view` says where its fields are, which is under the stream's node in
the reading it was declared in, and that reading already reads them. `Tab`
lends it for one question and hands the answer back as the tab's: a path in is
put under the stream's contents and a path out has them taken off, the
stream's space is the tab's space 0 and the file takes the number the stream
had, and the tab's own root is neither joined nor a stream to open. A field
outside the stream that settled something inside it keeps its name among the
origins and has no path, since the tab has no row to send the reader to.
`locate`, `spans`, the census and the kind totals take the root to start from,
and a tab does without the index of placed stretches, which is of the file.
Nothing is read twice and no second reading is kept. Read that way, the two
tabs of the 549 that fail are streams whose bytes were recognised, and they
fail on their own bytes.

Two other ways were weighed. The tab's reading could have been handed a way to
ask the file's, but every walk upwards would have had to learn it: a name, an
index into a list, a descriptor's frame, a schema's table of descriptions. The
names a stream's type uses outside the stream could have been found and bound
as constants, but that gets an index wrong without a word: an index asked for
in a reading with no list around it is 0, so a switch on which element of the
list the stream is picks element 0's type, and a PDB type stream reads as the
plain bytes stream 0 is.

A space whose template came from looking at its bytes, a gzip of a tar, is read
by a template that needs nothing outside them, and keeps a reading of its own
over its own bytes.

The editor answers a declared stream's tab from its home sheet
(`Editor::tab`): the sheet whose reading opened the stream, which is the file's
or a recognised stream's, since those are the two kinds with a reading of
their own. A stream opened from a tab is opened by the tab's space and a path
of the tab (`Editor::open_space`). From a tab over a declared stream that path
is put under the tab's root and opened in the tab's home, so it is the same
stream, with the same space, as the one the file's own tab opens at the longer
path; from a tab with a reading of its own it is opened in that reading, with
that tab as its home. The web had passed a tab's path to an editor that read it
as a path of the file, so a stream inside a tab opened whatever the file had at
that path, or nothing. The cursor link and the decoder's line in the status bar
mark bits of the file, so a stream whose run is bits of another stream has
neither: one whose home is a recognised stream, or one declared inside a stream
the file declares, whose run is not in the file's space (`SingleRun::run_space`,
or each part's `JoinedRun::run_space`). An edit to the file or a change of template drops the spaces
with the rest of the reading, and every tab over a stream, whichever way it is
read, is only marked stale (`Editor::forget_spaces`). The stream is opened
again in its home's reading as it is now the next time anything of the tab is
asked about, its bytes as much as its fields (`Editor::ensure_open`), homes
before the streams opened from them, and a stream that is no longer there
leaves the tab empty rather than reading whatever the new reading has at the
old path. Opening it then rather than at the edit is what lets the reopen see
the edit, since every edit lets go of the spaces before it is made, and costs
one unpacking per tab however many edits came before it. Opening it again can
want bytes of the file, and so can a field of a declared stream's tab, for the
fields outside the stream or for a joined stream's stored runs, so a tab's
document fetches chunks too, and they are always the file's: a byte read of a
tab whose reopen waits on chunks answers with the chunks it waits on. Paths in
the file's reading are longer by the stream's own depth, which counts toward
`DEEPEST_PATH`.

**What the decoder read, as fields.** A decoder that only hands back bytes
throws away the one thing a hex editor wants, which is where. So the decoders
in `codec` keep a **trace**: for every block header, every Huffman code length,
every literal and every match, which bits of the run it read and which bytes of
the output it produced. The trace tiles both, exactly, which is asserted rather
than assumed. Deflate and LZ4 are read by our own decoders for this reason and
checked byte for byte against `miniz_oxide` and `lz4_flex`; zstd and xz keep
their crates and are traced at the block, zstd by stepping the decoder one
block at a time and xz out of the index at the end of the stream.

`Ty::Traced` reads the fields back off the trace, and is the one type in the IR
whose children are not written down anywhere. That is the point: how many
blocks a deflate stream holds, how long each one's tables are and how many
symbols follow are answers nothing short of decoding it can give. It appears as
the second child of a `Decoded` node, over the same bits as the run, and only
where the codec's trace has blocks in it. Every node is one step of the trace
and is as wide as the bits that step read; every value shown is the number the
decoder used rather than one read back out of the bits and possibly
differently. `Ty::SizedBits` exists for the same reason, since `bfinal` is one
bit and a byte count cannot describe it.

One caveat, and it cannot be fixed: deflate reads bits from the low end of a
byte upwards and Qubero addresses bits from the high end downwards. A step's
*byte* extent is the same either way, so nothing wider than a byte moves, and a
step narrower than one is highlighted at the other end of its byte from where
deflate read it. Byte-aligned codecs have no such question.

**Which file byte a decoded byte came from.** The trace answers this too, and
in both directions: `Space::map_out(byte)` gives the step that produced a byte
of a decoded space, `Space::map_in(bit)` the step that read a bit of the run.
This is a correspondence deflate does have -- a literal is one bit range and
one byte, a match is one bit range and the bytes it copied -- and saying it
step by step is not the same as claiming a byte-for-byte mapping, which deflate
does not have and this does not offer.

A decoder counts bits from the front of what it was handed, which is the run
and not the file. The run is wherever the stream's field is: 18 bytes into a
gzip with a name, after the header, or inside a PNG's IDAT. So a space
unpacked from one run keeps where that run is (`Space::run`, a `SingleRun`
with the space the run is a field of, its offset and its length), as a joined
stream keeps each part's. `map_out` gives the step with its bits counted from
the run's start, and the wasm reply carries the run's offset on every step
(`run_offset_bits`), for a single run and for a joined stream's part alike,
so the web adds the two before it marks the file tab or writes the status
bar's decoder line. `map_in` takes a bit of the space the run is a field of,
the file's for every stream the file's reading opened from a field of its own,
and takes the run's offset off before it asks the trace; a bit before the run
or past its end maps to nothing. `decode_step` still counts in the run, which
is what the trace counts in. The offset used to be carried only for joined
streams, so byte 0 of a gzip's tab marked bits 3 to 11 of the file, inside the
magic, and bit 147 of the file was looked up as bit 147 of the deflate. A run
whose space is not the file's, a stream declared inside another stream, maps
to no mark: its bits are that stream's and are nowhere in the file.

### A stream that says nowhere how long it is
JPEG is a list of segments, and all but one kind of them carry a length. The
one that does not is the whole point of the format: after the marker that
starts a scan, the compressed bits run until the next marker, and nothing
anywhere says how far that is.

Reading it needs one addition, and it is a distance rather than a type.
`Expr::ToMarker { lead, unless }` is how far it is from here to the next
`lead` byte that is not followed by one of `unless`, so the scan is
`T::bytes(E::to_marker(0xff, ESCAPES))` and everything else about it is
ordinary. A distance composes where a type would not: it can be subtracted
from, windowed, switched on.

`unless` is there because the terminator and the escape are the same byte. An
0xff that is data is written with a zero after it, and the eight restart
markers belong inside a scan rather than ending one, so only the byte after
the 0xff tells a marker from the stream it sits in.

Two answers had to be decided rather than discovered. A container with no such
byte in it measures to its end, because a file cut off mid-scan is exactly the
file worth looking at and refusing to place the bytes would hide what went
wrong. And a lone `lead` as the last byte of a container is not a marker,
because nothing has said what it is.

The other addition is smaller. `Expr::SumOf(name)` adds up the numbers of an
earlier array, which `ProductOf` already did the other way. A Huffman segment
writes how many codes there are of each of sixteen lengths and then that many
symbols, and never writes the total.

### A JPEG scan read code by code
The scan is 89% of a typical JPEG and used to read as one `bytes[]` field. It
is now a `Decoded` run, `codec::Codec::JpegBaseline`, read by our own decoder
in `codec/jpeg.rs` with a trace of every code, so every Huffman code, 8×8 block
and MCU has a path in the listing and a bit range in the file, and the
coefficients are a space of their own.

**Settings from other segments.** Deflate carries its tables inside the
stream; a scan carries none. `Packing::JpegScan { segments }` says where the
image's segments start (byte 2, after SOI), and the evaluator hands the decoder
every byte from there to the run: each earlier segment and the scan's own
header. The decoder reads SOFn, DHT, DQT, DRI, APP0 and APP14 out of them in
T.81's layouts, steps over earlier scans' data the way `ToMarker` does, and
looks up the tables the scan names by class and id, the latest definition
winning. Bytes rather than expressions, because an expression comes to one
number and a table is up to 272 bytes, and because no expression can search
back through the list the scan is itself an element of. The template reads the
same bytes by the same layout to show them. `codec::decode_traced_with` is the
entry that takes the settings; `decode_traced` handed a bare
`Codec::JpegBaseline` refuses with `settings`, since `Codec` stays `Copy`.

**What comes out.** 64 little-endian `i16` per 8×8 block in natural (row)
order, blocks in coding order, so a 4:2:0 file gives four Y blocks, a Cb and a
Cr per MCU. The template reads the space as a list of 8 rows of 8. Dequantizing
and the inverse DCT are not a further stage: they need the quantization tables
from space 0 inside a decoded space, which is the gap the IR notes call S4, and
the samples are what the browser already shows. The web can do both from the
coefficients and the DQT fields, as the hand-written report does.

**The trace.** A trace block is one MCU (`BlockKind::Mcu { x, y }`), and a new
level, `Trace::units`, holds its 8×8 blocks (`Unit { steps, channel, x, y }`).
`TracedPart::Unit` lists a block's codes; an MCU lists its blocks and then the
padding and restart marker that end an interval. Steps are `Dc { code, size,
diff, dc }`, `Ac { code, run, size, k, value }`, `Zrl { k }`, `Eob { k }`,
`Header(Restart, n)` and `Header(Padding)`, with `code` the Huffman code's
length so the code bits and the value bits can be told apart. A scan of one
channel codes that channel's own block grid, one block per MCU, and its restart
interval counts blocks.

Bit positions are the file's, stuffed bytes included. The decoder takes the
`00` out of every `ff 00` before it reads a bit, maps positions back, and gives
each `00` to the step that read the last bit of the `ff` before it, so a code
can straddle one and the steps still tile the run exactly; `check_tiles` holds
unchanged, and also checks the units and `Trace::stuffed`, the list of the
bytes read past. A code node over a stuffed byte is as wide as the bits it
covers and its value leaves the `00` out.

A code's output is empty, and the step that finishes a block (its EOB, or the
coefficient at zigzag position 63) carries the block's 128 bytes. The
coefficients are written in zigzag order and laid out in rows, so what one
code set is scattered over its block and cannot be one output range. `map_out`
over the coefficients therefore lands on the step that closed the block, not
on the code that set the coefficient.

**For figures.** `Evaluator::jpeg_scan` reads a scan's costs off the trace in
one pass, without placing a node: bits per MCU and per block, each block's
channel and place, the bits by kind (DC and AC codes and value bits, EOB, ZRL,
padding, stuffed bytes, markers), and each channel's quantization steps read
where the decoder says the table in force was defined. `Evaluator::jpeg_block`
gives one block's codes with their bits and meanings, and its coefficients.
The wasm calls of the same names back the report view's JPEG section
(`web/src/report/jpeg.ts`): the picture beside a map of bits per MCU, tables
of bits by channel and by kind, and one block from its codes through zigzag
order, rows, the quantization steps and the inverse DCT to its samples. The
dequantizing and the IDCT are done there, from the coefficients, as a figure
and not as a decoded space. A code in the listing names the Huffman table it
was read with as its origin (`origin.rs`, `jpeg_table`), found from where the
decoder says that table was defined.

**Refused.** Progressive, arithmetic, lossless, hierarchical and 12-bit frames
refuse with `Refusal::Unsupported`, whose word says which. SOF1 at 8 bits is
read, since it differs from baseline only in allowing more tables. A scan that
names a table nothing defined refuses with `settings`: an abbreviated stream
whose tables are elsewhere, or a Motion JPEG frame relying on the tables in
Annex K.

**Checked.** `tools/jpeg_reference.py` is a second decoder written apart from
this one, which also holds its IDCT against Pillow within one level.
`tests/jpeg_scan_real.rs` pins its coefficients and its bit accounting (codes,
value bits, padding, stuffed bytes and markers adding up to the run's length)
for the four baseline files in `jpeg/`, 26 JPEGs inside other samples (12
camera raw previews, ten Motion JPEG frames, two Photoshop thumbnails, one in a
StuffIt archive and a PowerPoint thumbnail), and three
fixtures from `tools/jpeg_fixtures.py` for 4:2:2, restart markers and three
scans of one channel each. A 4K photograph comes to 50 MB of coefficients,
under the 64 MiB cap; a 24-megapixel 4:2:0 photograph would not, and stays
bytes.

### A file that writes its numbers as digits
PDF is the first format here that is mostly text. The header is a line, the
cross-reference table is lines, the trailer is a dictionary typed out in full,
and the offset that finds the table is written as decimal digits under the
word `startxref`. Reading it needed two things the IR could not say, and both
of them are about words and digits rather than about PDF.

The first is `Ty::TextInt`. A text field used in an expression is its bytes as
a number, which is what lets a switch key on `IHDR`; on `408` it gives
0x343038, a number three million past the end of a four hundred byte file. A
pointer list handed that places its children nowhere. The parse has to happen
where the field is read, so the type reads like text, measures like text, and
values like an integer. It takes the same `StrLen` as text does, so a run of
digits can be a fixed width, or scanned with the white space around it stepped
over, and leading zeros are read rather than complained about since padding a
number to ten columns is how the format keeps its table lined up.

The second is `Expr::Find { needle, last }`, which is `ToMarker` for a word
instead of a byte. Where the pointer at the end of a PDF is cannot be worked
out by counting: the offset under `startxref` is as wide as it is, and the
end marker after it is followed by whichever of three line endings the writer
preferred, so the word itself has to be looked for. `last` is there because a
file that has been saved twice keeps both its tables and means the second, and
because the same search run forwards is what ends an object: `endobj` closes
one, and nothing says how long the body was.

What the two together buy is the shape the format is actually in. A field of
no bits reads the offset under the word, another reads the table where that
offset points, and the objects are a pointer list over its entries, exactly as
a WAD's lumps are a pointer list over its directory. Every byte of the tail is
named by a field that costs nothing where it is declared, so the objects can
still be the list that covers the whole body.

The numbers on the line between `xref` and the entries are read one at a time
rather than as a line, and that is what `SizeOf` is for: a decimal is as wide
as it was written, so where the count starts is only known once the number
before it has been read. It is also why the fields are flat rather than nested
in a structure of their own, since a name reaches fields beside it and fields
around it but not fields inside something else.

One thing the table says had to be looked ahead for. An entry's last column
says whether the object is there, and it is written after the two numbers whose
meaning it settles: a free entry's ten digits are the number of the next free
object, not an offset, and reading them as one is how a reader ends up parsing
whatever sits twelve bytes into the file. The entry is picked by a peek at that
column, and the free case gives its offset as a computed zero, which the list
already reads as pointing at nothing.

The peek is the one place a run of entries starting late is felt. The spec
fixes an entry at twenty bytes and the line above it at whatever the writer
liked, and a scanned field takes one byte of that line ending, so the entries
can begin a byte or two after the arithmetic says. They step over what is left
and read the same; a fixed look-ahead does not. So it looks at all three
places the letter could be, by subtracting it from each and multiplying: a
product is zero when any of its parts is, and nothing else that far into an
entry is a letter.

What is left out is the part of PDF that stopped being text. A cross-reference
stream keeps the same table compressed inside an object, which is a template
that needs the object read and inflated first, and the `/Prev` chain that an
incrementally saved file leaves behind is a walk backwards through every
revision. Neither is here, so a file written that way reads its header and its
end marker and says the table did not. Nor is a table written as several runs
of object numbers: the entries of the first run are read, and the heading of
the second is whatever the trailer after them turns out to hold.

### A size written somewhere else
A ZIP entry is measured by the `compressed_size` in its local header, and for
thirty years that was the whole story. It is not any more. An entry too big for
32 bits writes 0xFFFFFFFF there and its real size in an extra field tagged 1,
and the advice a writer is now given, in OME-NGFF's RFC-9 among others, is to do
that for every entry whatever its size, so that a store written a chunk at a
time never has to decide. Read as a number, the placeholder measures the entry
as four gigabytes and takes every record after it with it.

The extra fields were a run of bytes here, so the size was not reachable even
though it was sitting fifty bytes back. They are now what they are: tagged
records, each an id, a length, and a body, read as a list. Which is worth
having on its own, since an archive keeps its timestamps, its Unix ownership
and its alignment padding there and none of it was named before.

Reaching into that list is the one addition. `Expr::Tagged { array, key, tag,
field }` is the value at `field` in the first element of `array` whose `key`
holds `tag`, and zero when nothing does, so `Or` can name what to do without
one. `Elem` reaches an element by where it is, which is no use here: the writer
may put the record anywhere in the list, put its own records around it, and
leave it out entirely. So the length of an entry's data is the header's size
when the header wrote one, then the tagged record, then the scan for a data
descriptor that a streamed entry already needed. A streamed ZIP64 entry asks
all three, and correctly: its extra field is there and holds zeros, because the
writer did not know the sizes when it wrote either of them.

The same tag means something else in the central directory. There, only the
fields whose 32-bit counterparts hold the placeholder are written, in a fixed
order, so an entry that sits past four gigabytes in a small archive carries an
offset and no sizes at all. The record is read by asking, field by field, what
the header around it said, which an expression can do because a name inside a
record reaches outward through the structures it sits in.

One thing is decided rather than read. Nothing in a data descriptor says
whether its two sizes are four bytes each or eight; the answer is whether the
entry was a ZIP64 one, and the descriptor is a record of its own with no way
back to the header it belongs to except the search `Expr::Sibling` already does
for a WAVE `data` chunk asking what `fmt ` declared. It looks back for the
nearest local header's `compressed_size` and takes a placeholder there as the
answer. A writer that streams a ZIP64 entry while leaving those sizes at zero
is read as the narrower one, and the eight bytes left over read as a record
nobody defined, which the walk passes over as bytes to the next `PK`. Wrong
shape, right place.

### A header that says how much of itself there is
Five formats a Linux system leaves lying about went in together, and none of
them needed anything new. That is the point of adding them: the IR is tested by
what it cannot say, and this time it could say all of it. A flattened device
tree is a stream of tokens and three blocks at offsets the header gives, a GRUB
environment block is text padded with `#` to exactly 1024 bytes, `wtmp` is one
struct repeated with nothing in front of it, an initramfs is a cpio archive
whose numbers are written as hexadecimal digits, and a systemd journal is an
arena of tagged objects.

What they have in common is worth naming, because two of them do the same
thing and so does the ZIP64 work above it. A journal header is as long as
`header_size` says, and which fields are in it depends on which systemd wrote
it: `n_data` arrived in 187, the chain depths in 246, the tail entry array in
252. A ZIP64 record in a central directory holds only the fields whose 32-bit
counterparts were left as placeholders. Both are read the same way: the whole
run is a `Sized` window, and every field that might not be there is a `Switch`
on whether there is still room for it, which is `Expr::Remaining` compared
against the field's own width. A file from an older writer stops where it
stopped, and what follows it is not read as the fields it does not have. Since
both wrote that out, it is `Ty::if_room(ty)`, and `Ty::present_if(when, ty)`
where the format has something else to say about whether the field is there.
How much room is the type's own size, so nothing declares its width twice.

The other shared answer is about padding. Three of these formats align
something to a boundary: a device tree pads a node's name to four bytes, a cpio
archive pads its name and its file data to four, and a journal pads every
object to eight. There is no remainder operator, so each wrote out the same
subtraction: `n` less the whole fours in it is the overhang, four less that is
the padding, and the same subtraction again takes it back off in the case where
the run already ended on a boundary and the answer came to four rather than
none. Three copies of an arithmetic whose only interesting case is the one it
keeps getting wrong is an argument, so it is `Expr::PadTo { n, align }` now.
Four older templates were writing it too, in a form that only worked for two:
IFF, AIFF and the two Corel containers pad an odd chunk to an even boundary,
and an AppleDouble attribute name pads to four.

`Ty::TextInt` grew a base. PDF needed decimal digits read as a number; cpio
writes every number in its header as eight hexadecimal digits, which is the
same field with a different radix, and the length of a file being text is what
the padding arithmetic then has to work from.

Two things are deliberately not read. A compressed stream inside any of them
stays a run of bytes named by its magic: the second half of an initramfs, and a
journal payload whose object flags say XZ, LZ4 or ZSTD. Showing what is in
those means decompressing them, which is the same open question the gzip
template already stands in front of.

### A file with no front
A stream of CCSDS Space Packets has no magic number, no start-of-packet
marker, and no checksum. A packet is six octets of header and then its data
field, and the header's last two octets hold a count one fewer than the length
of that field. The only way to find the second packet is to have read the
first.

That makes the template trivial and the recognition the whole problem. The
answer is the same shape as the one a Zarr store in a ZIP needed: read the
lengths and see whether they chain. Eight packets in a row, each beginning
with the three zero bits that say this is version 1 of the standard, is the
evidence; a file of zeros chains perfectly well as seven-octet packets of
nothing, so a stream in which no header says anything at all is refused. It
sits at the end of the careful tests, after the table of signatures, because
a file that says what it is should get to say so first.

A real capture is a recording that was stopped, and the one this was written
against ends eight bytes into a packet that says it is 231 long. Reading what
is there is the answer, so the data field is `Min(claimed, Remaining)`. Three
templates had already written that clamp out as a comparison multiplied by
each side and added back together, which is `Expr::Min` and `Expr::Max` now:
an MS-DOS header that counts pages a library never wrote wants the same thing.

What the packets hold is not here and cannot be. The standard says the data
field may begin with a secondary header, that its format is registered with
the mission rather than with CCSDS, and that a packet whose APID is all ones
is an idle packet sent to keep a downlink busy. A capture is mostly those: of
the 242,725 packets in the one this was tested against, 229,231 are idle.

### A disc read sector by sector
A `.bin` beside a `.cue` is what a CD reader handed back: 2352 bytes for every
sector on the disc, of which a filesystem sees 2048. The other 304 are twelve
bytes of sync, a three-byte address, a mode byte, and then the error detection
and correction a drive uses to get those 2048 back off a scratched disc. An
image of the same disc written the other way round, 2048 bytes a sector with
none of the rest, is an ISO and has a template already.

Nothing in the file says which it is. `.bin` is whatever the dumper called it,
and the filesystem's own `CD001` sits at logical sector 16, which in a raw
image is 37,656 bytes in and past the window a sniffer is given. So the shape
of the sectors is the whole of the evidence, and it is enough. The sync pattern
is ten `ff` bytes in a row, which a data sector cannot otherwise contain
because everything after it is scrambled on the way to the disc. It is asked of
four sectors rather than one: a single sync is a run of `ff` bytes, which
erased flash has by the thousand, but four of them 2352 bytes apart, each
carrying the next address in minutes, seconds and frames, is a disc. Measured
against four pressed PlayStation discs, every `.bin` in a folder of DOS games,
a firmware image and a telemetry capture: four claimed, none of the rest.

The sector is `sized` rather than left to add itself up, so that the sector
after this one is found by multiplying rather than by reading. A disc is a
third of a million of them and the evaluator turns a run of same-sized
elements into a division.

A row is named by the sector's address, not by its mode. Naming by mode gave a
column of sectors all called `data`, which is true of every sector on a Mode 1
disc and no help in finding one; the address is what tells them apart and is
what a cue sheet, a drive and a bug report all name a sector by. The mode names
are `mode 1` and `mode 2` for the same reason `data` was wrong as a row name:
`data` is also a submode flag and a field, so one sector could have shown the
word three times meaning three things.

Mode 1 gives the 2048 bytes to the filesystem and keeps a four-byte EDC and 276
bytes of Reed-Solomon parity. Mode 2 puts an eight-byte CD-XA subheader first,
written twice so a reader can tell which copy is wrong, and bit five of its
submode byte picks the form: Form 1 is the same 2048 bytes and the same checks,
Form 2 gives the correction bytes back to the data and keeps none, which is
what streamed audio and video want. A switch on that bit is the whole of the
difference.

Four things this does not do. An audio track has no sync and no header, being
nothing but PCM, so a `.bin` of one is unrecognisable from its bytes alone and
the `.cue` is the only thing that would say; the cue sheet is a sibling file
and Qubero opens one file. A dump that kept the 96 bytes of subchannel data
after each sector is 2448 bytes a sector rather than 2352, and is declined
rather than misread, since its length is not a whole number of 2352-byte
sectors. The checks are shown, not verified, so a row says where the EDC is and
what it holds but not whether it is right. And the address is packed decimal,
two digits to a byte, which is not a number this IR can read: as a `u8` the
frame `0x74` would say 116, and every frame from ten up would be wrong, so the
three bytes are shown as bytes, which is how the digits read. A packed-decimal
type is what that really wants.

The cue sheet gets a template of its own, since it is the file that says what
the image is. It is read a line at a time and not split further: the arguments
differ per command, a quoted filename may hold spaces, and the indentation is
not structure, so a line of text with its offset and its length is the more
useful answer. Two of its commands have to be present before a file is claimed
as one, because `TRACK` alone is a playlist and `FILE` alone is half the
configuration files ever written.

Not built: the filesystem inside a raw image. The ISO 9660 walker addresses a
sector as `lba * 2048`, which in a raw image is `lba * 2352 + 16` for Mode 1
and `+ 24` for Mode 2 Form 1, so showing the file tree in the logical outline
means a sector geometry passed through it rather than a constant.

### Four ways to write a package
A Debian package, an RPM, a Windows cabinet and a macOS installer hold the same
thing and agree on nothing about how to write it. They went in together, and
between them they cost the IR one constructor.

A `.deb` is an `ar` archive, which is the oldest archive format Unix still
uses: a magic line and then members, each with sixty bytes of header written as
text. A static library is the same file with object files in it, so one
template reads both and the only thing that makes a package a package is the
name of the first member, `debian-binary`. Every number in the header is
digits, left aligned in a field padded with spaces, and the mode is octal
because a Unix mode is read in no other base, which is `Ty::octal` and the
third radix `TextInt` has grown. The awkward part is that GNU `ar` leaves the
timestamp, owner and mode of its long-name table blank. An empty field is not a
number and reading it as one would report an error where the archive did
nothing wrong, so each of those fields is a `Switch` on `Expr::Peek` of its own
first byte: a space at the front of a left-aligned field means there is nothing
in it, and the field reads as the spaces it holds.

An RPM is a lead nobody reads any more, two headers of the same shape, and the
payload. A header is a run of sixteen-byte index entries and a store of bytes
those entries point into, so the values are in no order and the space between
them is alignment padding: a run of four-byte numbers starts on a four-byte
boundary. Reading the store in order would mean guessing at that padding, so
the store is a `PointerList` and every value is at the offset its own entry
gives, which leaves what no entry claims as a gap. The list sits in a
structure inside the store's `Sized` window rather than being the window: an
anchor of `Anchor::Window` looks outside the field asking, so a list that is
its own window would count from the file. The two headers keep separate tag
vocabularies, because the numbers overlap and mean different things: 1000 in
the signature header is how many bytes follow it, and 1000 in the header is the
package's name. One asymmetry has a test of its own, since a file read a byte
late is unreadable from there on: the signature section is padded to a multiple
of eight bytes and the header after it is not.

A cabinet is Microsoft's, and it is the only one of the four that lays its own
files out rather than wrapping an archive someone else wrote. Folders say where
a run of compressed blocks starts, files say where in a folder's decompressed
stream they begin, and the blocks are that stream cut into pieces of at most 32
KiB. So a file's bytes are in no one place, and the offset in an entry counts in
a stream this template does not produce. The header is the interesting part:
three of its fields are written only when a flag says so, and everything below
measures its reserved space against them. A field that is not there is not a
field holding zero, but the format says the reserve is empty when the flag is
clear, so those three are a `Switch` whose other case is `Ty::computed(0)`: no
bytes, and a number the folders and the blocks can still be sized against.
`Ty::present_if` would have left them as no bytes at all, which is right for the
two strings beside them and wrong for a size.

A macOS `.pkg` is a xar, and it is the one that gets away. Its table of contents
is XML and it is compressed, so which files are in the package, what they are
called and where in the heap each one sits are all behind an inflate. What is
readable is the header, and it earns its place twice over: it measures the table
both ways round, which is what makes the heap findable without inflating
anything, and it says how long it is itself, so a longer header from a newer
writer moves the table rather than breaking it.

They stop in the same place. A `.deb` carries two tar archives, an RPM carries a
cpio archive, a cabinet carries MSZIP, LZX or Quantum, and a xar carries a
deflated table. Naming what wrote a compressed run from its first bytes is as
far as this goes, which is where the initramfs stopped as well.

### A file that is a dump of another file
A hex dump is the oldest view of a file there is, and a capture of one is the
file written out in digits. People send them in bug reports, paste them into
issues, print them in manuals, and take them off machines that have no other
way to get a file out. What arrives is text that describes a binary, and the
binary is what the reader wanted. `crates/core/src/hexdump/` reads it back.

Nothing in a dump says how to read it. `xxd` writes an eight-digit hex address,
a colon, eight groups of two bytes and a text column; `od` writes six digits,
no colon, sixteen groups of one and a text column inside angle brackets;
`certutil` indents, splits the digits in half and writes no text column;
PowerShell writes sixteen digits, a label naming the file and a column heading;
and every one of them writes something else if it is asked to. A reader that
knows one of them knows one of them.

So the layout is read off the lines. The one thing a dump cannot lie about is
arithmetic: the address of a line plus the bytes on it is the address of the
next. Every hypothesis about which token is the address and what base it is
written in is checked against that sum, and how many bytes are on a line is
taken from the difference of two addresses rather than from counting digits.
That last point is what makes it work at all, because counting digits is what
goes wrong: a line reading `3031 3233 3435 3637  01234567` has a text column
that is itself eight hex digits, and its addresses say the line holds eight
bytes rather than twelve.

Two things are settled the same way, by being checked rather than assumed. An
octal address is not a hex one because subtracting two of them gives sixteen
one way and thirty-two the other. And a dump with no address column at all
survives nothing, which is how `certutil -encodehex` is told apart from a dump
whose bytes happen to climb evenly: `00 01 .. 0f` over `10 11 .. 1f` gives a
first token that steps by eight in octal, and the hypothesis that believes it
has left half a line of digits sitting where the characters should be. A
hypothesis that does that on more lines than it explains is the wrong one.

The names (`xxd`, `od -Ax -tx1z`, `Format-Hex`) are attached afterwards, to a
layout already settled. They are a label on the answer and never a route to it,
so a tool nobody here has heard of reads the same as one that ships with every
system.

**The two columns check each other.** Most dumps write the bytes twice, once as
digits and once as characters, and that is redundancy sitting unused in nearly
every dump ever pasted anywhere. Read both and a mistyped digit, a line wrapped
by a mail client, or a group written backwards stops being invisible. The
answer per byte has three cases rather than two, because a full stop stands for
so many bytes that most of the column can only ever confirm: agreed, not
checkable, or in conflict. Which encoding the characters are in is decided by
which one the digits contradict least, so `Format-Hex` is read as Latin-1 and a
DOS tool's column as CP437, and when the column holds nothing but printable
ASCII, which every encoding agrees on, the layout says it assumed.

That check is what reads `xxd -e`. It writes each group as a little-endian
number, so the digits run backwards inside the group, and nothing on the line
says so except the text column, which still reads in file order. Both orders
are tried and the one the characters agree with wins. With no text column the
digits are taken at their word and the layout says that too.

**What is missing is not filled in.** A dump of part of a file is ordinary, and
so is a terminal transcript holding two runs of `xxd` over different stretches
with a shell prompt and the output of `ls` between them. The result says which
addresses it covers and leaves the rest as a hole. A run of identical lines
collapsed to a `*` is the same problem from the other end: the length of the
run is written nowhere, and is the difference between the address before the
marker and the address after it.

**The file says things about itself.** `Format-Hex` writes the path it dumped,
`od` and `certutil` write the length, and a transcript keeps the command with
its arguments on the line above. That is metadata a hex parser throws away and
a reader wants, since it is how a dump of a stretch in the middle of a file
knows that is what it is. Only the few shapes that actually carry something are
read; anything looser reads a sentence out of a shell prompt.

`hexdump/write.rs` is the other direction, and it is the plain text view: a
file, or a stretch of one, written out as a dump in a layout. It is here
because the dump is sometimes the deliverable, and because it is how the reader
is tested. Seven of the captures in the sample collection come back character
for character after being read and written again, squeezed runs and ragged last
lines included, and anything the reader failed to notice about a layout turns
up as a column in the wrong place.

The samples are in `qubero-samples/hexdump/`: one small file made for the
purpose and a dozen captures of it, from `xxd` with five sets of options
(including one that keeps the ANSI colour and one that reverses its groups),
`od` with three address bases, `certutil` two ways, `Format-Hex` in UTF-8 and
UTF-16, and a bash transcript. A dump reproduces the file it dumps, so nothing
that is not redistributable can be dumped into that collection.

A hex viewer that draws on a screen instead of writing to a pipe does not need
a stand-in at all, and that turned out to be a second rule rather than a second
encoding. The hardware has a glyph for all 256 values, so XTree Gold with its
mask off shows a smiling face for 0x01 and a musical note for 0x0D, and the
character column then says something about every byte rather than about the
printable ninety-five. `hexdump/glyphs.rs` holds both rules and the column is
read as whichever it contradicts least: CP437 the encoding has nothing to say
about 0x01, and CP437 the screen says it is U+263A.

Such a capture then arrives one of two ways, and the file does not say which. A
DOS screen is CP437, so it can be taken as the bytes it was drawn in or as the
Unicode a modern clipboard turns those into: the rule under XTree's header is a
run of 0xC4 in one and U+2500 in the other. Both are read and the one whose two
columns agree better is kept, which is the same rule as everywhere else here
rather than a new one.

**There are two ways through, and the dump picks.** Almost everything anyone
opens is a machine's output, unedited: the same layout on every line, every
line the same length, every address one line's worth past the one above.
`hexdump/strict.rs` checks exactly that, once, and keeps the answer as a
handful of runs. Where line `n` starts is `at + n * stride`, which line an
address is on is a division, and the line is read when it is asked for and not
before, so a dump of a gigabyte costs an index and a screenful. Everything else
falls to the path that reads a line at a time and keeps every one, which is
what a shell prompt between two dumps, a column heading, a line wrapped by a
mail client, a screen of box drawing, or a `*` standing for a run of identical
lines needs.

That is the same division a browser makes between a parser for well-formed
markup and a parser for what people write, and for the same reason: the strict
one is fast because it is allowed to refuse. What it refuses is written down:
a byte-order mark, an escape sequence, any byte outside ASCII, a `*`, an
address that does not follow the one above it, lines of differing length in the
middle, and more than a few lines of heading or footing around the outside.

It is a verifier and not a second grammar. Deciding how to read a line is
`parse_row`, the one the slow path uses, so there is one place where the format
is understood; the fast path only decides *where* the lines are. What keeps
them honest is `read_irregular`, which reads a dump the slow way whether or not
it deserves it, and a test that reads every capture in the collection both ways
and compares the layout, the stretches covered, the notes, the column conflicts
and the bytes. Seven of the nineteen take the fast path, which is the seven
that are nothing but a tool's output.

Two things are settled from a bounded sample of rows rather than from all of
them, on both paths so that both answer alike: which way round a group reads,
and how the characters were written. A dump is still read in one go, up to
`hexdump::LIMIT`, because the text arrives as bytes; reading it through a
`Source` instead is what the run index was built for. A dump laid out regularly needs
nothing of the sort, since the line holding an address is arithmetic on the
line length, and that is the upgrade when a dump arrives too big to hold. Nor
is the recovered binary a document yet: it is a `Dump` that answers reads by
address, which is the shape a `Source` needs. Where it goes is decided: a
document of its own beside the text, rather than a view the text file swaps
into. The two cannot share a cursor, since an offset in the dump and an
address in what it describes are different numbers, and a document with its
own four views is what makes the recovered bytes an ordinary file with a
template, a listing and an overview. What keeps the pair connected is
provenance: every byte knows the digits that wrote it, so a byte in one can
still point at a place in the other.

Editing through it is further off still, and it is the first real client of
the redundant-editing work below: changing a byte in the binary has to
rewrite a pair of digits and a character, and the two have to keep agreeing.

XTree Gold is in the collection now, four ways: masked and not, as CP437 bytes
and as Unicode. Its hex view is a screen rather than a stream, which is a
different thing to read. Nineteen lines fit, so a capture covers the first 0x130
bytes and the rest of the file is simply not there; the header across the top
names the file and the mode rather than being anything a hex parser would look
at; and one of the four is damaged on purpose, because unmasked the glyphs for
0x0A and 0x0D went through a clipboard as a real line ending and split a line of
the dump in two.

Getting it needs DOSBox-X, and the way through is worth writing down since none
of it is obvious. The program files are inside ZIPs on the floppy images, so
7-Zip unpacks them and no installer runs. Keystrokes have to be injected as
scancodes rather than as virtual keys, which is what SDL reads; DOSBox-X's own
`AUTOTYPE` does the same job for anything typed before the program starts.
Ctrl+F5 is "Copy all text on the DOS screen", which is the text screenshot, and
`COPY CLIP$ FILE.TXT` inside the guest writes what the clipboard holds back
through the guest's own code page, which is how the same screen is captured
both ways. The steps are in the sample folder's own README.

### A structure whose fields are numbered rather than placed
Every format above writes its fields in an order the template knows. Thrift's
compact protocol does not: a struct is a run of fields ending at a zero byte,
each opening with one byte that says how far its id is from the id of the field
before it and what kind of value follows. Which fields are there, and in what
order, is the writer's business. That is why a Parquet file written this year
still reads in a program from 2016, and it is what `crates/core/src/formats/
thrift.rs` describes.

The shape comes off the wire and the names come off a schema, and keeping those
two apart is the whole design. The type nibble decides what to read: a
zigzagged varint, eight bytes of double, a length and its bytes, a nested
struct, a list with its own count and element type. The schema only says which
id is called what, which ids hold a struct and which one, and which integers
have named values. A field the schema has never heard of is read exactly as
correctly as one it has and shown by its number, which is the forward
compatibility the format was built for, kept rather than thrown away.

Two things carry it and neither is new. `Expr::Prev` is the running id: field
`n`'s id is field `n - 1`'s id plus this delta, which is what running status
needed for MIDI. A nested struct is a list of its own, so the counter resets
when one opens and picks up again when it closes, matching Thrift's per-struct
stack without anything saying so. And `Enum` over the id is what names the
field, with `named_by` putting that name on the row: `[3] num_rows` rather than
`[3]`.

One type is new, because it cannot be worked around. `Ty::Zigzag` is LEB128
groups holding a number whose sign is in the bottom bit. The same bytes read as
an unsigned LEB128 come out doubled, and as a sign-extended one come out
doubled with half of them negative: 0x03 is 3, 3 and -2 under the three
readings. Nothing but the type says which a file meant.

Parquet is the format that asked for it. The footer is a `FileMetaData` and
reads as one: the schema, every row group, every column chunk, the statistics
and the encodings. The stop byte reads as `stop` rather than inheriting the
name of the field before it, since a row saying a field is here where the
fields end is worse than a row saying nothing. What is not done is placing the
pages: the offsets that place them are in the footer, and reaching a numbered
field from outside is `Expr::Tagged`, which is already built. A sequential walk
of the region instead would be wrong, because a column index, an offset index
and a bloom filter may sit in it and none of those is a page.

A file whose footer is encrypted says `PARE` at both ends, and the magic at the
front picks the shape. Everything in it is ciphertext but one structure: the
`FileCryptoMetaData` before the footer names the algorithm and the key, and it
reads.

### The file as the text it is
The hex grid answers "what is at this address" and the listing answers "how is
this file put together". Neither reads a file the way it was written to be
read, and plenty of files were: a log, a manifest, a terminal captured to disk,
a hex dump somebody pasted. `crates/core/src/textview.rs` is the model and
`web/src/textview.ts` is the third main view.

Nothing can say how many lines a file has without reading all of it, which the
listing has run into as well. The answer here is not to avoid the question but
to answer it in the background: `crates/core/src/textview.rs` will walk a
stretch of the file for its line starts without decoding a character of it, and
`web/src/lineindex.ts` keeps what that walk found. The index grows from the
front of the file in four-megabyte passes in the browser's idle time, and a
hundred megabytes of it takes about half a second of scanning once the bytes
are in hand; the file is still not loaded, since the pass reads through the
same chunks every other view reads through and lets them fall out of the cache
behind it.

Where the index has reached, everything is exact: a scrollbar position is a
line number, a line number is a byte, and the gutter carries a line number as
well as an offset. Past it, a position is an estimate from the average line so
far, and the estimate is replaced as the index arrives rather than nudged. A
jump to somewhere the index has not reached walks back to a line start, puts a
detached segment of index down around it and carries on; such a segment is
provisional, because where a line is cut for being too long depends on where
the line before it started, so when the scan from the front catches up it wins
and a segment that does not line up with it is dropped rather than believed.

The canvas under the scrollbar is one row per line, capped where a browser
stops honouring an element's height and scaled down past that. There is no
drift to take out any more, and the settling that used to do it is gone: the
only thing that moves the scrollbar without the reader is the index learning
that the file has a different number of lines than was estimated, and that
moves the block of drawn rows by the same pixels so nothing moves on screen.

The lines themselves are kept too, in a cache keyed by the byte each starts at
and filled a few hundred at a time ahead of and behind the screen. Decoded
readahead is not painted readahead: the browser can only scroll rows already in
the DOM, so the drawn window is seventeen viewports tall, with eight complete
viewports on either side. Adjacent characters of the same appearance are one
text run rather than one element each, making that larger runway substantially
cheaper than the old five-view window. It is recentered only after half that
runway is used.
A half-page or page movement therefore needs neither a file read nor a DOM
update, and a refill begins with a viewport still available in its direction.
Scrolling back over text already read asks the core for nothing. An edit gives
back the line it landed on and everything after it; a typed letter, which
cannot have made or unmade an ending, moves the lines after it along instead of
forgetting them.

Which line ending the file uses is a fact about the file, so it is counted over
the index and not over the screen, and it no longer changes as the reader
scrolls. The toolbar names it, and names the mix where there is one; in the
text, only the lines that differ from it are marked.

The drawn rows sit inside the scrolled canvas rather than being moved to meet a
scroll that has already happened. A touch scroll runs on the compositor and a
transform driven by scroll events runs on the main thread, and the two are
never in step; positioned in the canvas the rows are carried by the same thread
that carries everything else. The main thread does not replace them line by
line; it recentres the painted window only when the remaining runway reaches
four viewports. A canvas scaled down for a giant file cannot use native wheel
pixels: one gesture would stand for thousands of lines and outrun any finite
window. There the wheel advances full-height text rows, preserving its
sub-row remainder, while the thumb keeps its global mapping for deliberate
jumps. The placement transform compensates for those compressed scrollbar
pixels.

A file at most 256 MiB is indexed to its end in the background. A larger file
is sampled through its first 64 MiB instead: enough to measure its usual line
length, without opening the text tab becoming a sequential read of a 7 GiB
image. A jump beyond that head puts down the same local index segment as any
other unindexed jump, so finding the following and preceding lines remains
exact around the place being read.

Four things a text file does not write down are each answered rather than
assumed, and all four turned up in the dump reader first. Which encoding: a
byte-order mark settles it, and where there is none the bytes decide and the
view says it was a guess, with a chooser beside it because nothing in a capture
of a DOS screen says it is CP437. Which line ending: per line, since a file may
use all of them, and a line whose ending is not the one the rest of the file
used is marked. Where a line stops when it never does: a minified file is one
line of two gigabytes, so a line is cut at 4 KiB and says it was cut. And where
the escape sequences are: a capture of a coloured terminal is full of them, and
they are neither dropped nor shown as gibberish. Each line says which stretches
of it are escapes; the view dims them and shows control characters as their
Unicode pictures, so nothing moves the text around and nothing is hidden.

A document is now a `Source`, so what the view reads is what the document says
rather than what the file on disk says. That is what makes the view editable:
typing writes through the piece table and the next window read comes back
changed.

The caret is the cursor rather than a second position, which is the same rule
the other three views follow. It sits between bytes and is drawn as a line
before the character it is in front of, while the character the cursor is
inside keeps its highlight; the two say different things and after an insert
they are next to each other. Typing inserts at the cursor, and every other view
follows it as it already did.

What is typed goes back through `text::encode_settled` in whichever encoding
the file is being read in, so a box-drawing character typed into a CP437
capture is one byte and an accent typed into a file read as ASCII is refused.
The refusal names the character and the encoding, because the encoding may have
been a guess and this is where a wrong one is found out. Backspace takes a
character rather than a byte, so an accent in UTF-8 goes in one press and both
of its bytes go with it, and a character above the basic plane in UTF-16 takes
four. Enter writes whichever ending the rest of the file uses, since a file
that has settled on one should not be given the other. One keystroke is one
undo step.

There is one selection, the way there is one cursor. It lives in the hex view,
which is where it always lived; the text view renders what that says and writes
back through `selectRange`, so the two cannot drift apart. Shift with a
movement key extends one, a drag pulls one out, typing or backspace replaces
it, and Ctrl+C copies what it says rather than the hex pairs the grid copies,
which is the difference between the two views in one keystroke.

Two details that only showed up once it was built. `selectRange` grew a third
argument for where the cursor goes, because a selection dragged out in the text
has its caret at the end being dragged and putting it back at the front
collapsed the selection on the next keypress. And every text edit is wrapped in
a batch: a replacement that changes length is a delete and an insert
underneath, so without one a keystroke over a selection took two presses of
undo to put back, leaving the file in a state nobody typed.

Editing a document opened out of a dump changes those bytes and not the digits
in the dump that spell them. Making the two agree is the redundant-editing work
below, and this is the first real client of it.

### The text inside a file that is not a text file
The text view reads a file that was written to be read. The other kind is an
executable, a game archive, a firmware image, a save file: mostly not text, and
the text it does hold is the part a reader can recognise with no template at
all. `crates/core/src/stringscan/` is the model and `web/src/stringsview.ts`
is the fourth main view. The scanner is a file per thing it does: `text.rs`
says what a character is and whether a stretch of them is text, `runs.rs`
walks the buffer and asks it where a run starts and stops, `pairs.rs`
settles which way round a stretch of UTF-16 was written, `tables.rs` tells a
table of numbers from a run of text, and `prefix.rs` reads the number in front
of a string. `mod.rs` keeps the window, the public shape and what a hit says.

`strings(1)` answers that question with printable ASCII and a minimum length.
Three things it does not say are the three things worth knowing about a string
in a binary, and they are what this adds.

**Which encoding.** A Windows binary's user-visible text is UTF-16 LE and its
internal names are ASCII, often in the same section. UTF-16 is scanned at both
byte parities, because nothing aligns a string in a binary. A lone surrogate
does not end a run: that is WTF-16, which a Windows filename or a V8 heap dump
is full of, and a scanner that refused it would drop exactly the strings worth
finding. The run says it held one, and the character reads as U+FFFD.

**Where the string ends, and who says so.** A C string ends at a zero byte. A
Pascal, Java, .NET or protobuf string is counted by a number in front of it.
Both are recorded, and the number is checked against the run every way it could
have been meant: u8, u16 and u32 at either endianness, and LEB128 at every
length its bytes allow, each read as bytes, code units or characters, with and
without the terminator counted in. Every reading that comes to the run's length
is reported, because `00 00 00 05` is a 32-bit five, a 16-bit five and an
8-bit five at once and all three are true of those bytes. The row carries the
bytes the number was read from and what it came to, so the arithmetic is there
to be disagreed with. Nothing is scored: this is the same discipline as
"Showing the IR of the connections between fields", one level down.

**Where one string stops and the next starts.** Two counted strings laid end to
end are usually two runs, because the number between them is a control byte and
a control byte is not text. They are one run when the numbers are large enough
to be printable, which is what a table of strings of a few dozen bytes each
looks like, and reading that as one string is wrong. So a run that a chain of
counted strings tiles exactly, in at least two pieces each long enough to have
been reported alone, is split into the strings it is. A run that only nearly
tiles is left as the one string it looked like: half an explanation is worse
than none.

Scanning is windowed like the search and the text view, and the list is built
like `lineindex`, for the same reason both have: nothing can say how many
strings a file holds without reading all of it. The scan walks forward from the
front in the browser's idle time and the list grows behind it; what has been
found is exact and the status line says how far that reaches. A run longer than
four kilobytes is cut and says where it carries on, since a base64 blob on one
line is not a string.

#### A number in front is usually the boundary read twice
A run of text is the longest stretch of printable characters there, so whatever
sits immediately in front of it is by definition a value that could not have
been part of it, and the values that could not be are the small ones. Those are
also exactly what a short string's length looks like. So when the single byte
in front of a six-character run reads as six, the likeliest reading is the run's
own edge, called a length. Across the sample collection sixteen thousand rows
carry a length-prefix reading and only five thousand seven hundred of them have
one that is more than this; at roughly one run in a hundred and sixty over one
and a half million runs, chance accounts for nearly all the rest.

A reading is worth believing when it costs the file something the boundary did
not. Two things do:

* **The number is wider than one character of the string.** A `u16` or `u32` in
  front of ASCII text, or a `u32` in front of UTF-16, has to carry bytes the
  edge never needed.
* **The same kind of number counts a good share of the strings in the window,
  and takes a different value as it goes.** A Python pickle, a Thrift structure
  and a MATLAB file all look like that, their strings scattered through
  metadata rather than packed together, so an adjacency test misses them and a
  tally does not. Both halves are needed: without the share, six coincidences
  in a thousand runs would speak for the file; without the variation, a
  delimiter would, since a run of format strings separated by newlines has
  `0a` in front of every one of them, and `Access: %x`, `Modify: %y` and
  `Change: %z` are all ten bytes long.

Measured, that separates the files that count their strings from the files that
do not: a pickle has four hundred and ninety-four of its five hundred and
fourteen byte-wide readings believed, a Parquet file a hundred and thirteen of
two hundred and thirty-nine, while `busybox` keeps two of a hundred and ten and
`shell32.dll` three of five hundred and ninety-five.

Nothing is hidden either way. A reading the file does not vouch for is still on
the row, still with the bytes it was read from, and it says "possible" rather
than "length prefix". What this cannot do is speak for a table of five counted
strings sitting in a megabyte of code, because five matches in a window of five
hundred runs is what chance looks like as well.

#### Telling text from bytes that look like it
Almost every sixteen-bit number is some printable character, so the hard part
is not finding wide text but refusing everything else. A first pass over a real
binary reported a page of gibberish beside the strings worth reading, and a
three-hundred-kilobyte recording of a bat produced thirty eight-bit strings and
four thousand nine hundred wide ones, not one of which was a string.

`crates/core/examples/strings.rs` is how each rule below was measured rather
than guessed at: it runs the scanner over a directory and counts what came out,
and every number in this section came from pointing it at the sample collection,
at a Windows `notepad.exe` and `shell32.dll` for files rich in real UTF-16, and
at that recording for a file with none.

**A wide run has to say why it is one.** This is the rule that does most of the
work, and it is about evidence rather than about characters. Four printable
ASCII bytes in a row are four bytes of a file agreeing. Four printable UTF-16 LE
characters of Latin text are four bytes agreeing and four bytes that only have
to be zero, and quiet audio, a depth buffer and a table of small integers all
supply those zeroes for nothing. So a wide run is reported only when something
around it says it was written as one, and three things can:

* A zero code unit after it. Two bytes that had to be anything, and are zero.
* A number in front of it wider than one code unit. A number exactly one unit
  wide is worth nothing here: a run is maximal, so the unit in front of it is
  one that is not a printable character, and the values that are not printable
  characters are the small ones, which is also what a short string's length
  looks like. Such a match is the run's own boundary read a second time. A
  `u32` in front of a wide run has to carry two more zero bytes than the
  boundary needed, and that it does is worth knowing. Numbers of eight bytes
  are read as well, since GGUF counts every key and every string value by one:
  before they were read, a scan of a model file listed a hundred and fifty
  thousand strings and found four numbers in front of them.
* A neighbour counted the same way. A resource section is a table of counted
  strings laid end to end, where the numbers are one unit wide and there are no
  terminators at all. One such number says nothing; a kind that counts three
  runs, an eighth of the window's runs, and takes three different values, is a
  table. This is what carries a Windows STRINGTABLE: `shell32.dll.mui` holds
  fifteen hundred strings with no terminator between them, and every one is
  reported with the `u16` that counts it. The tally is per window rather than
  per file, so a kind can be hedged in one window and vouched for in the next,
  which a reader scrolling a large pickle may notice; a file-level tally is the
  upgrade, and it would settle chain splits too.

The eight-bit pass is deliberately not held to any of this. Four printable bytes
in a row is what `strings(1)` reports and what a reader of this view expects,
noise and all.

**A wide run's characters must be from one part of Unicode**, with one stray
allowed for every eight characters, which is none at all at the shortest length
reported. Real text does not wander: a run of it is Latin, or Greek, or
Cyrillic, and the high byte of its characters says which. A MIPS instruction
word is three characters of one page and one of another, and that is what the
allowance is scaled to refuse. Half of a surrogate pair never counts as a stray,
so an emoji in a line of Latin text costs the line nothing.

Two kinds of stray are not allowed at all, however few. One whose low half is a
control byte is not a character but a boundary read as one: a .NET user string
heap stores a length, the characters, then a flag byte, and that flag byte read
together with the next line's length is a stray, so three hundred lines of the
heap read as a single run of ten thousand characters and the last line's
terminator spoke for all of them. And one from a part of Unicode nobody writes
in is refused for the reason the next rule gives, which applies to a stray as
much as to the page a run is mostly from: a Windows dialog template begins
`ff ff` and a class number, which reads as two fullwidth characters in front of
the string and makes that reading two characters longer than the right one.
Removing that exemption took `shell32.dll.mui` from two hundred and forty-one
big-endian readings to thirteen without losing a string.

**That part of Unicode must be one text is written in.** Everything above the
surrogates is private use, compatibility forms, halfwidth and fullwidth forms
and specials. Nobody writes a string in those, and all of them are where
sixteen-bit numbers land: eight-bit audio at low amplitude has a high byte of
`ff`, and read two bytes at a time that is a run of fullwidth punctuation,
coherent and printable and not a string. This one rule took the bat recording
from five hundred and eighty-eight strings to thirty-one.

**A wide run must say more than one thing.** No character may take more than two
thirds of it, and it needs three different characters. A stretch of `90 90 90
90` is x86 padding and reads as one character over and over; `01 00 00 01`
repeated reads as two taking turns. Both are perfectly coherent and neither is a
word. Nor may a character be one Unicode guarantees will never be assigned: a
firmware image padded with `ff` reads as U+FFFF over and over.

**A wide run may not be a column of numbers.** A table of offsets into
something is a run of sixteen-bit numbers, and read two bytes at a time that is
a run of characters that passes every other rule here: `00 a0 08 a0 10 a0 18 a0`
is four Yi syllables and is a jump table in a Godot executable. Five things give
one away, and each of them had to be added because the one before it left a
shape behind:

* Every entry is aligned, so every character is a multiple of eight. A letter is
  a multiple of eight about one time in eight, so five in a row is a table.
* Every entry is the same distance above the last. A step of one is left alone
  while a run is short, since "abcdef" is a word a file might hold, but twelve
  characters each one above the last is a sorted list.
* Every character is above the last, or every one below it, over eight or more.
  That is a sorted list of code points without the fixed step, which is what a
  font's coverage table and a C library's collation table are. Strictly, so
  that a field padded with spaces before its letters is not caught by it.
* Every character is written twice. Sixteen-bit stereo is a run of doubled
  samples, and eighty-five of them in one recording read as Odia.
* It says the same short thing over and over: `$H$H$H$H` for sixty characters
  is one number written twice, and the leading character that is not part of
  the cycle is what carried it past the rule about saying more than one thing.

A stretch judged a table is taken out of the reckoning for every reading of it,
not just the one that gave it away. This matters more than any of the tests: a
table read at the other endianness is the same table with its bytes paired up
differently, so refusing one reading hands the bytes to the other, and the step
test on its own removed forty-two rows from a Godot executable and put back
seventy-four.

**A wide run long enough speaks for itself**, at sixteen characters. The rule
above about a wide run having to say why it is one exists because four wide
characters are cheap. They stop being cheap quickly: every character after the
first has to keep to the same page and be printable, about one arrangement of
two bytes in seven, so sixteen in a row is one stretch in `7^15`. Without this
a UTF-16 text file yields nothing at all, since nothing terminates its lines and
no number counts them, and neither does a Windows shortcut: the one that made
the rule holds `.shell:::{3080F90D-D7AD-11D9-BD98-0000947B0257}` with a `93`
after it rather than a zero. It found thirteen hundred more real strings in
`shell32.dll.mui`, whose resource strings mostly have neither a terminator nor a
length, and it is why the tests above about tables were needed: sixteen
characters is also within reach of a column of numbers, and a font went from
twenty-eight wide rows to two hundred and seventeen before they were written.

**A wide run may not be mostly unpaired surrogates.** One is WTF-16 and is the
reason the scan keeps them at all; half of them is compressed bytes. A Godot
resource pack is full of runs that read as two unpaired halves and two Hangul
syllables, and every other test here passes them.

**A wide run's characters must be characters**, not a column of small numbers
under a constant high byte. A Thrift field header, a table of flags and a run of
enum values all read as wide text with one page throughout and a low byte that
never leaves the control range: `15 10 15 04 15 06 15 08` is four perfectly good
Canadian Syllabics characters and is a Parquet record. In a script the letters
are spread across the block, so a word of four cannot have all four sitting in
its first thirty-two places.

**A wide run's high byte must not be printable ASCII**, in half its units.
Without this every English sentence in the file is also a run of perfectly good
CJK, because "Hello world" taken two bytes at a time is one.

**Both ends of a run are cut back before any of this is asked**, because a run
is maximal and what lies either side of a string in a binary is whatever the
compiler put there. Two bytes of that are usually some character, so the run
reaches over the pointer in front of the string and the one behind it, and those
few characters are why an otherwise coherent run stops looking coherent. The
units cut are the ones that are eight-bit text read wide, and then the ones that
are not from the part of Unicode the rest of the run is from. A surrogate is
never cut: half a pair at the end of a run is the character the reader came for.

**A run is offered in pieces as well as whole**, cut wherever the page changes.
Trimming works from the ends, so one character of the string's own page sitting
among the rubbish in front of it pins the cut in place: before "providerOptions"
in a .NET assembly are three Han characters with a `z` between each of them, and
the cut stopped at the first `z`, sending a run of four pages to the page test
to lose. Cutting at every change of page offers the string on its own and offers
the rubbish separately, where it fails on its own account. The whole run outranks
its pieces and takes the bytes wherever it still stands, so a run that holds
together is unaffected; where it cannot say it is a string, the pieces are there
to be taken instead. If the run held together its pieces come from what the trim
left, and if it did not they come from the raw run, since trimming assumes a run
is a string with rubbish at its ends and a failed run may be rubbish with strings
in it. One run of thirteen thousand bytes was cut back to a point before the
first of the strings inside it.

**A run may not begin with a combining mark or a format character**, and where
two readings cover the same bytes the one that needs less explaining wins:
length first, then the reading whose characters are all in the first Unicode
page, then the one that starts on an even address, since UTF-16 in a file is
nearly always laid on two-byte boundaries. That last tie-break is what stops
`01 02 03` in front of a UTF-16 LE string being read as two wide characters and
the rest of it big-endian.

The eight-bit pass has one rule of its own. A run earns its place on a stretch
of plain ASCII long enough on its own, or on holding as many wide characters as
the minimum asks for. Two bytes of x86 are a valid UTF-8 character often enough
that taking one at its word turns half a code section into strings: `c6 8b` is a
perfectly good character, and it welds `)` and `D$P` into a five-character
string that neither half was.

#### The same bytes read the other way round
UTF-16 whose characters sit in one page of 256 reads the same at the other
endianness one byte over, less its first character. `70 00 72 00` is "pr"
little-endian and "r" big-endian starting a byte later, and since a page of 256
is what the rules above insist on, every ASCII string in a UTF-16 file is like
that. Both readings are always found. One of them has to go, and the shifted one
is always the later of the two, because what it loses is the first character.

Which is shifted cannot be settled by which is better. The shifted reading can
be the one holding all the evidence: a .NET user string heap puts a flag byte
after each string, and that byte with the next string's length reads as a
terminator to the shifted run and as nothing at all to the real one. `System.dll`
listed three and a half thousand strings missing their first letter, every one
of them with a terminator to show for it, while the readings that were right had
nothing to say for themselves and were dropped before the two could compete.

What settles it is the byte the later reading starts on, which is the second
byte of the earlier reading's first character. Little-endian puts the character
first and the zero second, so that byte is a zero and the byte in front of it is
a letter: the later reading has begun halfway through a character and is the
shifted one. Big-endian puts the zero first, so the byte in front is a zero and
nothing is settled, which is right, because for big-endian text the later
reading is shifted for exactly the same reason and there is nothing to choose it
by. Then evidence decides, then length, then the even address.

Whichever survives keeps what either reading found, since a terminator or a
length belongs to the text and not to one way of reading it. Deciding the pair
before the readings compete for the bytes is the whole of the fix: `System.dll`
went from nine hundred and thirty-seven little-endian strings and three thousand
seven hundred and fifty-nine big-endian to seven thousand eight hundred and
eighteen and twenty, and `shell32.dll` from five thousand and ninety-four
big-endian readings to three. A TrueType font, whose name table really is
big-endian, still reads as big-endian.

Together these took the sample collection from nine thousand three hundred and
seventy wide strings to two hundred and sixty-five, while `notepad.exe` and
`shell32.dll` kept five thousand two hundred and twenty-eight, and what survives
in the samples is largely real: a Cyrillic alphabet out of a font table, a Thai
one, `MACADDRESS`, `*.tar`, `Great Scott Gadgets PortaPack Mayhem`. A small
Parquet file now reads as nothing but its column names and its values, each
with the Thrift or plain length that counts it.

What this costs, said plainly: wide text that is nothing but CJK or kana is not
found, because those code units are also pairs of printable ASCII bytes and
nothing in the bytes says which reading was meant. Nor is text written entirely
in fullwidth forms, nor a run whose characters come from several scripts at
once, nor a short wide string with no zero after it and no number in front of
it. Every one of those reads in the text view with UTF-16 chosen by hand. A
string can also gain a character it never had, where the field in front of it is
a small number: a Windows menu item stores its id as two bytes and then the
label, and an id of 80 reads as `P`, so "&Properties" is listed as
"P&roperties". That is the boundary read twice again, seen from the other side,
and nothing in the bytes distinguishes a small number from a character. And a
chain split can be wrong: a long run of ordinary text whose bytes happen to tile
under some prefix reading is split where nobody split it. The bytes and the
arithmetic are on the row, which is the answer this project gives to every
reading it cannot prove.

The view holds two hundred thousand strings and stops there, which on a
six-hundred-megabyte game executable read at the `strings(1)` minimum of four
characters is reached after twenty-five megabytes. The status line says so
outright and names the two controls that help, and raising the minimum to ten
gets the same file scanned end to end in about three minutes. The better answer
is to keep every string's offset, length and prefix and decode the text only
for the rows on screen, since the text is nearly all of what a hit costs; that
is the upgrade when the cap bites.

Not built either: a prefix kind that is used throughout a file is far better
evidence than the same kind matching one run by luck, and nothing here counts
across runs. A whole-file tally of which prefix readings recur is the second
upgrade, and it would also settle the chain splits.

### What a selection says
The panel beside the cursor reads a selection as a number. It now reads it as
text as well, which is the question a hex editor's reader asks about a stretch
of bytes at least as often.

Six encodings and six rows would be five rows of the same sentence: most runs
are printable and every encoding here agrees on that range. So `text::readings`
gathers the encodings that agree and the panel shows one row per distinct
reading, with the encodings that produced it as the row's label. That the four
of them agree is worth knowing on its own: bytes that read the same whatever
you assume are bytes nobody can misread. Which encoding is named first is
whichever the text view is reading the file in.

An encoding the bytes do not fit is named rather than shown, since what it
produces is a row of replacement characters that says nothing, and leaving it
out silently would read as the panel having forgotten it. A reading's control
characters get the pictures the text view gives them, because a selected line
feed drawn as a line feed is a row that looks empty. One byte is enough to
read: that is a character, unlike the byte-reversed number rows, which want two
before reversing means anything. A selection made over the bits is not
characters at all and says nothing here, which is the same rule those rows
already follow.

### A file that describes another file, opened as one
`hexdump/source.rs` makes a dump's bytes readable like any other file, and the
app offers them. A text file that turns out to be a dump says so in a row above
the views, with what was found and the two things that would mislead someone
opening it blind: gaps nobody wrote down, which read as zeros, and bytes the
hex column and the character column disagree about. Opening it makes a document
of its own with all four views, named after the file the dump named where it
named one, which is what `Format-Hex`'s label and XTree's header line carry.

Nothing new was needed to hold it: opening bytes lifted out of a document as a
tab of their own is what a zip entry already does. What is new is that the
bytes were never in the file, only written out in digits.

### Bits from the bottom of the byte
Bit order used to be MSB-first everywhere. Bit 0 of a byte was its top bit, a
field narrower than a byte was packed big-endian whatever it said, and `endian`
on such a field was read and thrown away. DEFLATE and a Zig packed struct fill
a byte from the other end, and neither could be described.

The addition is not a new field on the type. It is the meaning of the one that
was already there and being ignored. `endian` says which end of the field the
low bits come from, and for a field of whole bytes on a byte boundary that is
byte order and nothing else, which is all it used to mean. A field narrower
than a byte, or one starting partway through a byte, has no bytes to order, and
the same question there is which end of the *byte* its bits are taken from. So
`Big` is the MSB-first packing this IR always had, and `Little` is LSB-first:
the field sits at the bottom of the byte and the fields declared after it stack
upwards. The two answers agree at whole-byte widths already, since taking a
number's bits from the bottom of each byte in turn is little-endian, so nothing
that was being read correctly changed.

What that cost, and how it was settled. A field's offset is a count of the
bits laid down before it, and for an MSB-first field that count is also an
address. At first an LSB-first field was turned round inside its byte, so that
its count became an address numbered from the top like every other field's.
That works only for a field that fits in one byte, and a field crossing a byte
boundary was refused. JPEG XL's headers cross bytes from their third field on,
and so do about forty ImHex bitfields and Kaitai's `bit-endian: le`, so the
refusal had to go.

Every field read low bit first is now placed at the count, and its offset is
read as an address whose bits are numbered from the bottom of each byte. In
that numbering every such field is one run, however many bytes it touches:
twelve bits from the bottom of one byte are bits 0 to 11, which is the whole of
that byte and the low nibble of the next. `Resolved` keeps one number again,
`offset`, and a flag, `lsb`, that says which way it is numbered.
`NodeInfo::lsb_first` and `Span::lsb_first` carry the flag out to the app.
Whole bytes are the same in both numberings, so the flag matters only in the
bytes a field covers part of.

Each place that deals in single bits uses the flag:

* **Reading.** `decode::gather_lsb` takes the bits from the bottom of each byte
  up and lays them out the way the type's own decoder reads a number, so
  integers, signed ones, floats and fixed point all go through the code they
  always did. `decode::low_bit_first` decides which fields are read this way:
  a `Little` integer or float that is not whole bytes on a byte boundary, and
  every `Little` `UIntExpr`, which can now be placed before its width is known.
  JPEG XL needs both, for its f16 fields and for skipping its extensions.
* **The cursor.** The hex view numbers a byte's bits from the top, and
  `decode::mirror_in_byte` turns a bit asked from there round before it is
  compared with a node numbered from the bottom. A structure holding such
  fields is numbered from the bottom too wherever its ends are not on byte
  boundaries (`decode::packs_low_bit_first`), and the list walk and the lookup
  for same-sized elements ask the same question.
* **Writing.** A field that fits in a byte is turned round with
  `decode::lsb_offset` and written as before. One that crosses a byte is read
  and shown but not written: `editable` is false and `prepare_write` refuses
  it. Writing one would mean writing two runs of bits, and nothing asks for
  that yet.
* **The hex view.** `fieldBits` in `hexcell.ts` turns a node numbered from the
  bottom into the runs of bits the view draws, one for each byte it covers
  part of, so a field crossing a byte has a bar under the high bits of the
  byte it starts in and the low bits of the byte it ends in. The listing and
  the inspector give its position as `fieldStart`, its first bit in the view's
  own numbering, and the inspector's shift-and-mask formula is the
  low-bit-first one (`bitFormulaLow`).

A deflate trace was already placed this way, with `Trace::lsb_first` saying
so. Its codes carry the flag now, so their bars are drawn where their bits are
rather than mirrored in the bytes they cover part of.

A structure that packs bits from the bottom is still searched as scattered by
`child_at`, as it was when its fields were out of order inside a byte. They are
in order now; the search was left as it was so that this change does not
depend on a second one.

`Expr::Peek` answers the same way for the same reason, since a peek of three
bits is a field of three bits that takes no space. `Ty::u8()` moved from
`Little` to `Big`, which changes nothing for a byte on a byte boundary and
keeps the MSB-first packing for the byte-wide fields that sit partway through
one — JPEG XR has them. The inspector writes ` lsb` after a sub-byte field's
width and nothing after an MSB-first one, since only the order that is not the
default is worth the space.

### A stream that ends at something longer than a byte
`Expr::ToMarker` measured to the next occurrence of one byte not followed by
one of a set, which is exactly a JPEG scan: 0xff and a byte that is not zero,
where zero is how an 0xff that is data gets written and so the escape and the
terminator are the same byte. An H.264 Annex B start code is `00 00 01`, and
one byte was not enough to say that.

`lead` is now a sequence. A single-byte lead is a sequence of one and behaves
as it did, which is what keeps the JPEG scan working; `E::to_marker` still
takes a byte and `E::to_marker_seq` takes the sequence.

The second half of it is what `unless` means when it is empty. A start code is
followed by the NAL header, not by an escape, so there is nothing to tell the
marker apart from — and with nothing to tell it apart from, a lead at the very
end of the container is a marker rather than a lead nobody confirmed. So an
empty `unless` also drops the requirement that a byte follow the lead, and the
blocks the search reads in overlap by one byte less: a marker and its
successor have to be whole in one block, and where there is no successor only
the marker does.

### A signature that is wrong, read beside the one it should have been
`Value::Magic` carried the bytes that are there and a yes or no, so a file with
the wrong signature read `"\x89PNh\r\n\x1a\n" does not match` and left the
reader to go and find out what it should have said. The bytes it should have
said were in the template all along; the value now carries them too, and the
line reads `... does not match "\x89PNG\r\n\x1a\n"`.

How that line is written is `eval::magic_reading`, in core, and both the
listing and the wasm value table call it, because two places writing the same
sentence about the same bytes is two places for them to drift apart. The type
panel already showed the two rows of bytes side by side, from `Explain::Magic`;
what was missing was the one-line reading, which is what the listing, the type
table and the field row all show and what a reader sees first.

Deliberately not built, and this is the reason rather than the omission: a
mismatched field does not offer to write the bytes the format wanted.
`encode::editable` refuses to write a magic field at all, and one narrow
exception to that is a decision to take on purpose. This half is read-side.

### A run that stops short says why, and a room that was counted wrong is stretched
A run read until the end of its room (`Repeat`, `Until::End`) used to fail
whole when any element of it could not be read: a bat recording whose RIFF
size left out the GUANO chunk the recorder wrote after the samples showed as
one unmapped file with the chunk's complaint over it, and none of the header,
the format or the samples were on screen. Two rules in `eval/walk.rs` replace
that.

The run ends before the element that cannot be read. The elements before it
stand, and what is left of the room is a gap that carries the reason
(`ListState::repeat_trouble`, put on the gap's span by `gap_inside`, so the
hex chip's tooltip reads `Could not be read: size 160 runs past the end of its
container`). The first element failing is still the run failing: a run with
nothing in it is not a short run.

Before giving up, the walk tries the room outside. A run whose declared room
ends part-way through an element that would fit the room around it has a size
that was wrong, not an element that was: the room is stretched to the end of
that one element and no further, the element is read, and the sizes above it
are worked out again. A size that was right about where the run ends, with
something else after it, is left as it was, because the element fails again
with the wider room and the gap says so. Bytes after the room that no element
starts inside were never touched by either rule; they are still nobody's.

### A list whose offsets are scattered through the records that hold them
`PointerList` reads its offsets from one array declared beside it, and
`Chain` reads each from the element before. A FITS binary table keeps its
variable-length arrays in a heap after the rows, and what places one is a
descriptor in a cell: a count and an offset, in a column, in a row, one per
such column in every row, all pointing into the one heap. Parquet's pages
are placed the same way from inside its footer, by an offset in a column
chunk in a row group in a list. Neither list has a name to give a
`PointerList`, since a Thrift struct writes its fields in whatever order it
likes and a row has thirty-two cells any of which may hold a descriptor.

An `At` under every descriptor was the first answer, and it is what Parquet
did (`912947b`). It puts each array somewhere, but it puts it under the
descriptor, four levels into a row, and the heap as a region has no children
of its own: every byte of it reads as a gap, the cursor cannot find an array
from its bytes because `locate` asks the placed index only outside the root
and a FITS root is the whole file, and the placed index gives up on a list
after 64 children that add nothing, which 64 empty cells in a row are. The
heap is a list, and `Ty::Gather` (2026-09-13, `2153c96`) is what says so.

A gather is declared where the region is and walks to its records from
there: `from` is a run of `Step`s, into a named field (through an `At`, as a
path does everywhere), into the first element of a list whose key holds a
tag (the search `Expr::Tagged` makes, with a name for the label, since
`fields[id = 4]` is a question and `row_groups` is an answer), into every
element of a list, or into every field of a structure with one of a set of
names. Each record reached places one child at `offset` worked out in that
record as if it were its last field, so it may name anything the record
could name. A record whose offset does not read is passed over: a cell with
no descriptor is a cell, not a broken file. The walk is kept the way a
chain's is, in `eval/gather.rs`, and carries on across goes; only reaching a
record is charged, which is the lesson `walk.rs` learned the same week (B1 in
`HANDOVER-science-formats.md`: a walk that charges for what the last go
already found spends every go going back over it).

What a child is read as may ask its record too. Every other expression looks
backwards from the field asking, and a heap array has nothing behind it that
knows about it: its count is in one descriptor out of three hundred, in the
rows before the heap. The gather already walked to that descriptor, so
`Expr::Placer(e)` asks it again, in the same frame the offset was worked out
in. `placer(count * width)` sizes the array and `placer(kind)` picks its type
from the letter after the `P` in `TFORMn`. The panel names the connection
the way it names a pointer table's: the type column reads `descriptors →
u8[]`, the position row reads `where descriptor rows[3].col1[0] points`, and
a formula reads `descriptor.count`.

**A gather inside a gathered element.** Parquet (2026-09-14) places its pages
with two gathers, one inside the other, and the row groups have a node each.
`row_groups`, declared after the footer, walks to every row group's `columns`
field in the footer and places a region for that row group, from where its
column chunks start to where they end. Inside the region a second gather walks
to that row group's column chunk entries and places each column chunk where
its pages start, sized by its `total_compressed_size`. The inner walk cannot
start at a field declared before it: nothing in the region leads back to the
footer, and a walk from the footer reaches every row group's column chunks,
not this one's. So a walk may also start with `Step::Placer`, the record that
placed the element the walk is inside, which the outer gather already holds.
Its label starts from that record's own, so a column chunk says `where
descriptor footer.row_groups[0].columns[3] points`, and
`footer.fields.row_groups.value.elems[0].fields.columns.value.elems[3]` is
how Thrift stores it (see "Names through an encoding's own steps").

Both are regions: a `Sized` round the inner gather, and a sized structure for
the row group. So nothing about gaps changed. The placement index records each
row group and each column chunk as it records a FITS heap array, and a gap
inside a row group ends at the next column chunk. An earlier attempt kept the
row group without a region and taught a structure's gap accounting to see the
children of a gather inside it that covers nothing (branch
`wip-parquet-gather-region`). This arrangement does not need that, and the
placement index already ends such a gap at the gather's elements, which
`a_gather_covering_nothing_inside_a_structure_ends_the_gaps_around_its_elements`
pins. A page asks the entry that placed its column chunk for the codec and the
physical type with `Expr::Placer`. The offset index, column index and bloom
filter stay `At`s under that entry, since no row group's region holds them.

What it does not do yet. Neither the placed index nor `kinds` counts a
gathered child twice, but a gather over records that two paths reach would.

**What an overwrite keeps.** The memo forgets forwards (`forget_after`): a
node that ended before the edit stays, with the nodes above it, because what
placed it was read before it. A gathered child is placed from its record, and
a chain's element from the link in the element before, and either can be
anywhere: an Arrow footer is after every batch it places. So the walk writes
down how far it had read when it found each element (2026-09-14): the end of
the record or link, the start of every node on the way down to it, and, since
which element is which depends on the ones before, the furthest of those over
every element so far. A gather also counts the records it passed over and
whatever told a step it had nothing more, such as where a run of records
ended. An overwrite at or past that point leaves the element where it was.
One before it drops the element, what is under it, and the elements after it.
A chain keeps the starts it found before that point and walks on from there.
A gather's walk is a stack of steps and cannot be cut back to a child, so it
stands only when it is over and nothing it read reaches the edit, which is an
edit in a FITS heap after its rows; otherwise it walks again, and finds the
children it kept where they are. A step into a stream's contents, or a search
at any depth, says nothing about how far it read, so a ROOT walk to its
baskets starts again after any edit, and so does the walk a schema's build
leaves part way. An expression that names an earlier field whose contents an
`At` placed after the edit is still taken as read before it: nothing writes
down how far an expression read.

### One stream kept in several runs
A PDB keeps each stream in fixed-size blocks, listed by number in the order
the stream's bytes go and placed wherever the writer found room. A BAM is one
stream of records written through BGZF, cut into gzip members every 64 KB
whether or not a record ends there. In both, the stream is in the file and is
no run of the file, and neither reads as anything until its pieces are joined.
A `Decoded` field opens one buffer over one run, which covers neither.

`Ty::Stitched { from, part_len, len, inner }` (2026-09-14) is the join. It is
zero bits where it is declared, like a gather, and walks to its runs the same
way: `from` is a run of `Step`s, and the walk is the gather's own, factored
out of `eval/gather.rs` with a rule for what it may stop on (a gather wants a
record with fields; a join wants any run, through an `At`). Each landing is a
part. A part that lands on a `Decoded` field is what that field unpacks to;
anything else is its own bytes. `inner` is read in a space of its own made of
the parts end to end, so a record cut across seventeen BGZF members is one
field at one offset.

**The total comes first.** What is inside a space needs to know where the
space ends before it is placed: a repeat to the end of its room and
`Remaining` both ask. So opening one walks to every part. A stored part costs
its size. A packed part would cost an inflate, so `part_len` lets the format
say how long each comes to, worked out one past the last field of the
structure the run is in: a BGZF member's `original_size` is in its trailer,
and a BAM of sixteen thousand members is measured without inflating one. `len`
is the stream's own total where the format writes one, which a PDB stream does,
and the last part is cut there. Only reaching a part is charged against a go,
the gather's rule, so a walk that runs out carries on from the part it stood
on. Writing the test for that found a gather bug the factoring had inherited:
a go that ran out on a record reached by a named field skipped that record on
the next go, because the frame held the field's index and the step asked only
whether anything had been taken.

**Reads unpack, and only reads.** `Spaces` keeps a backing per space: the
buffer a `Decoded` field unpacked, or a stitched space's part table. A read in
a stitched space halves the table for its first byte and copies across as
many parts as it covers. A stored part reads from the space its run is in, so
a page of the file can answer `Pending` like any other read. A packed part
comes from the member's own stream if something opened it, else from a cache
of the parts read most recently, capped at 16 MiB and dropping the part read
longest ago, else it is unpacked there and then. Reading the last of 12,000
records across 300 members with the cap at four members held four members'
bytes at most. A part that will not unpack, or unpacks to another length than
its trailer said, fails the read that reached it with the part named, and a
run of records inside stops there with that as its reason.

A run a format declares as a stream whose codec copies, which is how a ZIP, a
RAR and an LHA archive declare a stored entry, is a stored part and read where
it sits (2026-09-15). Copying it into the cache first held a large stored file
twice, and refused one past the 64 MiB a stream may unpack to. The cache keeps
one part larger than its cap beside the parts within it, and puts that part
back only for another as large. The case is a BP5 dataset joined from a ZIP
(see "A folder opened as one file"): a block's counts are read from `md.0` and
its values from `data.0` by turns, and with the old rule every read of `md.0`
put back a deflated `data.0` of 60 MB that the next value unpacked again.

**Parts named by index, and offsets from the stream's front.** Both came with
the BP5 dataset, whose builder knows from the archive's records which entries
the files are. `Step::Elements(indices)` lands on those elements of the list,
in that order, passing over an index past the end; its frame counts through the
indices rather than the list, and its label is the element's, `records[3]`. The
IR text writes the step `[3, 0, 5]`. `Anchor::Space` counts an `At` from the
front of the space the field is read in: the file for a field of the file, and
the front of the stream for a field inside one. `File` means the file wherever
it is asked, which an RNTuple anchor needs, and neither `Window` nor `Origin`
reaches the stream's front from inside a record that has its own window or
origin, which every FFS record has. Its room is the whole space. The IR text
writes it `stream`.

**Mapping back.** `Evaluator::part_of(space, byte)` answers which part a byte
of a joined stream came from and where in it, from the part table alone: the
run's path and its label (`blocks[3].compressed`, `pages[10]`, written the way
a gathered element names its descriptor), the byte's place inside what the run
gives, and for a BGZF member the virtual offset an index names the byte by.
That is the member's own start shifted up sixteen bits, not the start of the
deflate run eighteen bytes in. The panel's Position row says `Starts in @+0x6
in unpacked blocks[3].compressed`, adds the file address for a stored run, and
adds the virtual offset for a BGZF one. Addresses inside say `joined` on their
`+` rather than `unpacked`, since a PDB page was never packed.

**What the formats do with it.** `formats/pdb.rs` keeps its check that a
stream's blocks are one ascending run, and a stream that passes is read where
it lies and stays editable; one that fails is its pages, each where it is, and
the stream joined from them. `formats/bam.rs` reads every block as the gzip
member it is and joins their runs into `stream`, which opens as a BAM, a CSI or
text by its first four bytes. The first-block-only reading, its `Idx == 0`
sniff and the records cut short at the end of a block are gone.
`formats/bam_records.rs`, which walks the stream from the front with no
template, stays as the reading the template is checked against, record by
record, in `tests/bam_real.rs`.

A Godot `RSCC` written across more than one block is the third: `resource`
after its blocks joins what each unpacks to, each claimed at `block_size` and
the last cut by the total.

**Edits.** A field of a joined stream that lies wholly in one run stored as it
sits in the file is a stretch of the file under another address, so it is
editable, and `prepare_write` moves the write to the run's place. A field that
runs from one run into the next is refused naming both (`split across
pages[0] and pages[1]`), since the two are apart in the file and a write is one
stretch. A field in an unpacked run gets the refusal any unpacked field does.

HDF4 linked blocks are the fourth, and the only one whose step from one link
table to the next is not an offset. A link table is a descriptor like the
blocks it lists, and names the next table by reference number, so the tables
are a chain whose `next` is a field of no bits, `next_at`, that looks the
reference number up in the index and comes to nought when it is zero. The
chain already read its `next` through the value rather than the bytes and
skipped the all-ones test for a field of no width, so nothing in the evaluator
changed. `values` joins every table's blocks and cuts them at the header's
`length`. HDF4's `linkinfo_t` does carry a `first_length`, but the file does
not: `HLIstaccess` reads the 16-byte header as length, block length, block
count and link ref, and takes the first block's length from that block's own
descriptor, which is what the template does for every block.

A scientific dataset reads its values through this when the group's tag 702
has no descriptor and its special twin does. Joining the blocks found a second
thing wrong: a dataset that grew along its unlimited dimension keeps the
dimension record it was made with, so two of `tdata.hdf`'s three datasets say
four records and hold five. pyhdf reads five. A dataset in linked blocks is
counted along its first dimension by what the joined values have room for,
and every value of all three matches pyhdf.

**A document of its own.** A joined stream no longer than an unpacked run may
be (`CAP_BYTES`, 64 MiB) opens in a tab the way one does. `open_space` holds it
whole: every stored part read, every packed part unpacked again with its trace,
since the cache the listing reads through keeps bytes and not traces. The
tab's fields are not read over those bytes: like any stream read by the
template it declared, it is read where it was declared, a part at a time, and
the bytes are what the hex view shows (see "A tab over a stream"). The
traces are laid end to end, one member a part. A trace's steps go forward and
a joined stream's runs are anywhere, so the steps count bits along an axis of
the trace's own, each part's run after the one before, and `Space::runs` says
where each run really is. Past the cap the tab is refused as `TooLarge`, as an
unpacked run's is, but the stream still reads a part at a time where it is
declared, so the refusal is not put on its node: `Evaluator::open_refusal`
says it. The listing offers "Open joined stream" on a joined stream's root when
it is short enough, and the inspector offers it on the root and on the node
that joined it, or says the stream is too large where the button would be. A
part that will not read is found only when the join is tried, so the core's
refusal comes back from `open_space` and the status bar says it. Typing in
the tab is refused, and when every run is stored the refusal sends the reader
to the file's own tab, where a field lying in one run is editable.

A byte of that tab maps back through its part. `map_out` finds the step in the
joined trace and gives it back with its bits counted from the start of its
part's run, and `Space::run_at` says where the run is, so a byte of what BGZF
block 3 unpacks to names bits of block 3's deflate and the web adds the run's
place (`run_offset_bits` on the step) before it marks the file tab, the same
as it does for a stream unpacked from one run. `map_in`
goes the other way from a bit of the space the stream was declared in: the
part whose run holds the bit, then its step. The run is found by the bit and
not by the step's output, since the end of a deflate block reads bits and
makes nothing, and its output is where the next block's starts. A run that is
not in the file, which no format here has, maps to no mark.

The tab's panel says where a byte is kept the way the file's does, from the
same part table: `Editor::part_at` takes a byte of the tab to the node the
stream holds in the file's reading, whose space is the stitched one, and asks
`part_of` there. It is the byte under the cursor rather than the field's first,
since a tab over a stream of plain bytes is one field that starts in the first
run wherever the cursor is, and the heading says so (`Byte under the cursor is
at`) where the file's says `Starts in`. The decoder's line follows under
`Unpacked from` for a run that was unpacked, and not for a stored one, whose
single step would only say again where the run is.

**What measured it.** The panel about the one thing a joined stream holds says
what its length came from, the same two the diagram draws as the stream's
lengths. The total that cut it is worked out where the stream is declared, so
a PDB stream's is its entry in `stream_sizes` and an HDF4 run's is its header's
`length`. What a part
comes to is worked out in the structure its run is a field of, and the first
part stands for the rest: a BAM stream's Length row names
`blocks[0].original_size`, with the block in front, since a bare
`original_size` beside sixteen thousand blocks names none of them. Godot's
`block_size` is one field beside the stream for every block, and is named as
it is.

### A picture's pixels, from the bytes to the grid
A PNG's `png` template read four chunks and stopped: IDAT's data was
`bytes[4107]`, and everything between those bytes and the picture was outside
it. What is between them is four steps, and each is a field now (2026-09-24).

**The IDAT data is one stream.** `image`, after the chunks, is a `Stitched`
over every IDAT chunk's data in order, since an encoder may cut its zlib stream
into as many chunks as it likes and anywhere, even inside a deflate code. The
walk is `chunks[].data.image_data`: IDAT's data is a structure whose one field
is `image_data`, which no other chunk has, so the walk passes over every other
chunk without a step that filters. What the join holds is the `zlib` template's
own part, so the two header bytes and the Adler-32 are fields and the deflate
between them is a `Decoded` with its trace. A file of one IDAT is a join of one
part, which keeps one shape for every PNG; the cost is that its deflate codes
are bits of the joined stream rather than of the file, and `part_of` is the
way back.

**Scanlines, with the header's own geometry.** `Codec::PngUnfilter` takes one
row length when the template is built, which is right for a cartridge and
wrong for every other PNG, and refuses an interlaced one whole, correctly,
since Adam7 is seven images of different widths one after the other.
`Packing::PngScanlines { width, height, bit_depth, color_type, interlace }`
takes the five from the header where the `Decoded` stands, the way
`Packing::Lzma1` takes a 7z coder's properties, and becomes
`Codec::PngScanlines`. A depth the colour type does not allow, or a colour
type or interlace method the specification does not define, is
`Refusal::Settings`: no decoder was asked. The decoder, `codec/scanlines.rs`,
works out each pass's columns, rows and row length once (`Geometry`), and
unfilters pass by pass, each pass's first row against a row of zeroes. The
stream has to be exactly the rows the header describes, filter bytes and all:
fewer is an image cut off, more is bytes no decoder would show, and both are
refused rather than read as far as they go. What comes out is the unfiltered
rows in the order they were stored, so an interlaced image comes out pass by
pass.

The trace is one `BlockKind::Scanline` block a row. In it are the pass and the
row within the pass, both steps of no width (`StepField::Pass` and
`StepField::Row`, the idiom `LzmaProps` uses for a number the decoder was told
rather than read), the filter byte, and the row as one `StepKind::Filtered`
step, one step and not one per byte for the reason the old unfilter gave: a
filtered byte is a function of its neighbours, and a step per byte would claim
more than that. So every filtered byte has a path, `blocks[44]` is
`pass 7, row 0, filter sub`, and its children say the same as fields. The
cartridges' unfilter writes the same blocks with a row number and no pass.

**Pixels where they go.** Putting the passes back is a permutation, not a
decoding: every bit comes out as it went in, only somewhere else, and a trace
has to run through its output in order. So it is a type.
`Ty::Raster { width, height, bits_per_pixel, order, pixel }` is a list of
`width × height` pixels numbered in picture order, child `i` being column
`i % width` of row `i / width`, each placed by arithmetic at the bits `order`
keeps it in: `RasterOrder::Rows` a row at a time, or `RasterOrder::Adam7` pass
by pass. Every row starts on a byte, which is how PNG writes pixels narrower
than one, and the padding bits belong to no pixel. `bits_per_pixel` is its own
number rather than the size of `pixel`, since a PNG pixel is a switch on the
colour type over samples as wide as the depth and the placing comes first. The
raster covers every byte of its rows from where it is declared, so it is one
region like any other list, and the cursor finds the pixel under a bit by the
same arithmetic run backwards (`Geometry::pixel_at`) without placing any other.
The geometry is worked out once per raster and kept with the list. It is the
same `Geometry` the decoder uses, so the two cannot disagree about where a row
is.

In the template the pixel is a structure of samples, `red`, `green`, `blue`,
`alpha`, `grey` or a palette `index`, each a `u1` to `u16` as the depth says.
The path to a pixel is `image.compressed.scanlines.pixels[297]`, and each step
up has a trace: the pixel's bytes to the scanline that unfiltered them, and that
scanline's bytes to the deflate codes that wrote them.

**The other chunks** are named as far as the IR reaches: PLTE's entries,
tRNS and bKGD and sBIT laid out by the colour type (found by searching the
chunks before them for IHDR, the idiom GWF uses for its own records), gAMA
and cHRM as the number stored and what it is worth at a hundred-thousandth,
sRGB's rendering intent, pHYs, tIME, hIST, sPLT, iCCP's profile and zTXt's and
iTXt's text as zlib streams, and APNG's acTL, fcTL and fdAT. The inflated
iCCP stream is read by the ICC profile template (`formats/icc.rs`, versions 2
and 4, borrowed as `icc_part()`), and eXIf by the TIFF template as a JPEG's
Exif block is. The third edition's cICP, mDCV and cLLI and the registered
extension chunks (oFFs, pCAL, sCAL, sTER, gIFg, gIFx, gIFt, dSIG) read their
fields. fdAT pieces stay unjoined: no `Step` selects the chunks between one
fcTL and the next.

**Colours.** A structure can say its fields are the samples of a colour
(`StructDef::colour`, `crate::template::Colour`): which field is grey, or red,
green and blue, which is alpha, and how many bits a sample ranges over where
that is not its field's width. The core scales each sample to eight bits and
hands the colour back as CSS writes one (`NodeInfo::colour`, `#dccd80` or
`#dccd8080`), and makes it the structure's one-line reading, so a chip, a cell
and the inspector's child row say the colour rather than three numbers. A
sample past its range gives no colour at all rather than the nearest one.
PNG says it of palette entries, every pixel but a palette index, sPLT
entries, and bKGD and tRNS, whose sixteen-bit samples range over the image's
bit depth: a background of 15 in a four-bit image is white. GIF, BMP, ILBM,
PCX, WAD and Aseprite palettes say it too. A palette index is a colour only
by way of PLTE, which a declaration on the pixel cannot reach, so it is left
a number. pHYs reads in dots per inch beside the pixels a metre it stores,
fcTL gives a frame's delay in seconds, and a pixel list counts pixels, since
a switch whose cases all count themselves by one word now takes that word.

**What is still missing.** An fdAT frame's data is not joined into anything: a
frame is every fdAT between one fcTL and the next, and no walk can say which
fcTL came before a chunk. The Adler-32 of the joined stream has no verdict in
the listing, because `check.rs` takes a check only of a field of the file,
and this one is a field of the join; the tests work it out. The
unfilter trace does not say which neighbour a byte was predicted from, which is
what tracing one pixel all the way to its bits would need for the unfilter hop.
A pixel is named by its index; a name of `x 13, y 9` would need an expression
that builds text from numbers. `tests/png_real.rs` reads every PNG in the
sample collection to its pixels and checks them against a Python reading
(`struct`, `zlib`, its own unfilter and Adam7, and Pillow), and reads images of
every depth and colour type the collection lacks, made by an encoder in the
test, across several IDAT chunks.

### A type the file describes
A ROOT `TTree` is a run of numbers in the order `TTree::Streamer` wrote them,
and that order is not a fact about the format. It is written down in the same
file, in the `StreamerInfo` record, as a description per class and version:
each member's name, a type code, a width, and for a counted array the member
that counts it. A `TTree` of version 19 and one of version 20 lay out
differently, and the file says which it has. A template built in Rust can only
switch between cases someone wrote out, so the baskets that are 97 per cent of
a ROOT file were listed by a side reader (`root_tree.rs`) and read as gaps by
the template.

`Ty::Schema { kind, table, key }` (2026-09-14) is a switch whose cases are in
the file. `kind` names a `SchemaBuilder` the format registers with
`Template::with_schema`: the Rust that knows how one of its descriptions reads
as a type. `table` is a walk of `Step`s to the description records, the
gather's own walk. `key` is a list of `KeyPart`s worked out in the node's frame
the way a switch's expression is: a number, the text of a field, or text the
template fixed. `effective` meets the node, works out the key, and continues
with whatever the builder made, as it continues with a switch's case, so the
resolved node is the built structure and nothing downstream knows the
difference.

**The builder reads nodes, and asks for them.** A description is already a
structure the template placed, so the builder is handed `Descriptions`, which
reads nodes and walks to the records, rather than bytes. The handover had the
builder generic over the source; a generic method cannot go through the
`Arc<dyn SchemaBuilder>` the template holds, so the trait object is the
reading instead. The walk is taken only when the builder first asks for a
record, and that is not an economy. ROOT's descriptions are streamed objects
typed by schema nodes of the same kind, and a walk taken before every build
would walk to the descriptions from inside them. A builder answers the classes
descriptions are written in by heart and never asks.

**Kept per kind and key.** A thousand branches of one class are one build.
Only builds that came out are kept: the same key read from inside the
descriptions and from outside can see different tables, since `find_field`
sees only fields declared before the asker, and a failure where the table is
out of sight says nothing about a node that can see it. A key read again while
it is being built is refused by name (`layout 1's description depends on
itself`). With the walk lazy and names looked up only
backwards, that takes a contrived template to reach, and it is there so that a
builder that reads a description typed by itself fails rather than recursing.

**Edits.** A built type is a claim about the bytes of a description that may
be anywhere: ROOT keeps its descriptions at the end of the file and everything
before them is typed by them, which `forget_after`'s rule that expressions look
backwards cannot see. Each kept build records how far into the file what it
read reaches, and the largest bit there is when it read inside a stream. An
overwrite before that reach throws the whole memo away, since which nodes a
build typed is not written down anywhere; an edit past every description keeps
everything the old rules keep.

**A stream under a field.** A ROOT record's contents are in whichever of four
codecs its block header names, and each borrowed format keeps its run at a
different name and depth. `Step::Stream` goes down through structures and
pointing fields, never into a list, to the first `Decoded` or `Stitched` node,
and a `Step::Field` taken from a stream means a field of what the stream holds.
The IR text writes it `.(stream)`, bracketed so it cannot read as a field
called `stream`, which ROOT's block has.

**What a reader is told.** The declared type reads `schema`, and the node reads
as what it was built as. The relations panel writes the key the way it writes a
switch's expression, with the builder's own words for the result
(`fClassName.text, version` = `"TTree", 19`, `TTree v19`). The origins name
the record a type was built from and, for a member of a built structure, the
description that member was laid out from, so a row typed a pointer can say
which element of which class description made it one.

**A build that fails inside a window.** A ROOT object's members are in the
window its byte count gives them, and a class the file does not describe (the
`TObjString`s of `listOfRules` inside `StreamerInfo` itself) would fail the
members node and so the size of everything holding it. The side reader steps
over such an object by its count. So a failed build whose node a `Sized` has
already measured reads as that window's bytes, in a structure named by the key
with the reason as its doc, and is not kept.

**ROOT.** `formats/root/schema.rs` is the builder. `[class]` is an object
written in place: `TObject`, `TString` and the `TArray`s as their hand-written
streamers write them, anything else a byte count, a version and a members node
keyed `[class, version]`. Members come from what `root_streamer` reads by hand
(`TNamed`, `TObjArray`, `TList`), then the file's descriptions, matched the way
`Schema::find` matches, then its bootstrap table. Elements become fields by
`read_element`'s codes; a base class is a field named by the class, holding its
own object, so a count named by a member of a base is reached as
`TNamed.members.fName`. A pointer is its tag and a class name, spelled once and
then placed back at the first spelling from an origin at the object's start, as
the handover worked out. The header declares `streamer_info` before `directory`
now, since the walk to the descriptions only sees fields declared before the
object asking. Every record's `object` is a `Stitched` over what its blocks
unpack to, each measured by its block header, so an object across blocks is
one object. A `TTree` key points at a `TreeRecord`, whose `baskets` gathers one
basket per `BasketRef`, a zero-size record the builder appends to `TBranch`'s
members out of `fBasketSeek`, `fBasketBytes` and `fBasketEntry`.

**A field at any depth.** The handover's walk to the baskets named each level,
and `uproot-nesteddirs.root` has a tree split into `TBranchElement`s two levels
deep, each keeping its baskets in its `TBranch` base. `Step::Deep(name)` lands
on every field of that name under the node, depth first, through structures,
lists of records, pointing fields and what a stream holds; it keeps the place it
last landed on its frame and carries on from there, so a thousand branches are
one search. Its order puts a split branch's sub-branches before its own
baskets, which a split branch never has. The IR text writes it `..basket_refs`,
the name the builder gives the list so it does not read as ROOT's own
`fBaskets` beside it.

**A basket's values.** A basket's `entries` is its blocks joined, like a
record's object, holding `values` up to `fLast` and then, where the branch's
entries vary in length, the table of where each starts. The values are typed by
asking the branch that placed the basket, through `Expr::Placer`: the branch's
class, its one leaf's class, `fLen`, `fLenType` and `fIsUnsigned`, each asked
only once the one before held, since a question of a second leaf fails on a
branch that has one. The cases are exactly the side reader's `how_to_read`,
and everything else stays bytes.

What the side reader and the template now agree on, over every sample: the
class descriptions, member for member (`tests/root_real.rs`), every basket
at the offset and length the branches list, and every basket's values (310
read as numbers, 245 left as bytes) and entry offsets (233 tables). A tree walk of
`uproot-Zmumu-lz4.root` names 212,776 of its 212,813 bytes where it named 6,321
without the baskets, counting a compressed run as the field that names its
bytes.

A basket is found from a byte of it as well as by a walk. The placed index
reaches it through the key that picks a tree's record by class name, which is a
match on a word; the index had followed a switch on a number and not a match,
so until it did, nothing a ROOT directory lists could be found by `locate`.

**FFS.** ADIOS2's BP5 metadata is the second format this reads, and the one
that shows the IR is not shaped round ROOT. An FFS record is a C structure laid
out as the writer's compiler laid it out, and a format in `mmd.0` says how: a
list of subformats, each with a name, a record length, a byte order and a
pointer size, and fields, each a name, a type written as text, a size and an
offset. A record's `data` is a schema node keyed by its twelve-byte format ID,
read as one 96-bit number, whose table is every block of `mmd.0`
(`formats/adios/ffs_schema.rs`). The builder lays each field at its offset, with
padding between, to the record length. A type is a base and dimensions:
`integer`, `unsigned integer`, `float` and `char` are numbers of the field's
size in the subformat's byte order, another subformat's name is that structure
written in place (eight deep at most), and any dimension that names a field
makes the field a pointer. A pointer reads as its offset and, where the offset
is not nought, what it points at, counted from the start of the record (the
node is inside a `Ty::Origin`), as many elements as the named fields multiply
to. A `string` is a pointer to text. The count has to be a field the structure
has read by then, which every format BP5 writes keeps to; a pointer whose count
comes later reads as its offset alone.

BP5 names its fields by what they hold. `BPG_8_10_temperature` is a global
array of eight-byte values of `adios2::DataType` 10, double, called
`temperature`; `BPg_step_count` is a global value; a derived variable carries
its expression in base64 between dashes. So a field named that way gains its
name's parts as fields placed over the name's own bytes in `mmd.0` (the shape
letter, the size and type digits, the name), marked as second readings, and a
list of blocks built from its subformat: each block's counts and starts out of
`Count` and `Offset`, its bounds typed as the variable out of `MinMax`, and its
location. The type number is `adios2::DataType`, not BP3 and BP4's
`DataTypes`, which numbers the same types differently. An attribute's name
starts with a character that is its type, `'0'` plus the type and 18 more for
an array, and its values are typed by it. What the blocks' values need, the data
file and where the step's data starts in it, is in two other files: see "A
folder opened as one file".

A record with no `mmd.0` in reach, or whose ID is not among the formats, is its
bytes with the reason on it (`mmd.0 not opened: it holds the format this record
is written in`, `no format 02000249dc36d3558aa04d5d in mmd.0`): the record's
`data_length` has already sized the node. Checked against adios2 2.12.1's
`FileReader` over every variable, block, bound and value of the sample dataset,
and against records of every kind of field built byte by byte in both byte
orders.

**Where a built type is followed.** The placed index follows a schema node
read in the file's own space, and still not one inside a stream: every ROOT
object is inside a stream, and indexing those would open every object in the
file for nothing, while a BP5 record's pointers and its blocks' values are
offsets in the file that `locate` has to find. `places` answers for a schema
node by where it is read, and a stream answers for its contents as read in a
stream, so the two fixed points over named types are kept apart. A key is not
keyed by where its table is, because one document has one table per kind in
both formats that need this.

### A folder opened as one file
Some formats are folders. An ADIOS2 BP5 dataset is `md.idx`, `md.0`, `mmd.0`
and `data.0`: `md.0`'s records are written in formats `mmd.0` holds, and each
block of values is in `data.0` at an offset `md.0` gives, counted from where
`md.idx` says that step's data starts. A Zarr store is a tree of chunks, and a
BP3 file keeps its data in a folder beside it. Qubero reads one file.

**Two ways to read several files, and the one taken.** The first is companion
documents: `md.0` opens as its tab, and the reading holds `mmd.0` and `data.0`
beside it, each with its own evaluator, for the schema builder to read from.
Offsets stay each file's own, and Save as writes `md.0`. But every path, origin,
relation, placement and edit reach in the evaluator is a path in one memo and a
bit of one document: a member's `members_from`, the origins panel, `Kept.reach`
and `forget_after`, the placed index and `locate` would all need a document
beside every path. The values in `data.0` would be nodes of `md.0`'s tree whose
bytes are in another document, which is a second mechanism again; the host would
need a chunk feed per file.

The second is one file: the folder written into a ZIP. Every file is then a run
of bytes at a known place in one space, so a pointer from one file into another
is an offset like any other, and none of the above changes. That is the one
taken. What it costs: the hex view's addresses are the archive's, Save as writes
the archive (which ADIOS2 reads once it is unzipped), and the archive is made
before anything can be read. An archive that compressed its files keeps the one
space by another route, below.

**Opening a folder** (2026-09-15). A picked folder, a dropped one, or several
dropped items, open by what they hold, told from the names of the files before
any byte is read (`datasetIn`). A folder with a BP5 index or format list, or
Zarr metadata, anywhere in it, is a dataset: it is written into the archive
below and opens as the dataset, its tab named after the folder and not the
archive. Any other folder is only files, and opens none of them: its list takes
the place of the start screen (`folderview.ts`), a folder of one file opens that
file, and each file opens from the list as a file opened on its own would, in
place of what is open. A bar above the views names the folder, lays the same
list over the views, and steps to the files either side. A dataset's list leads
with the whole dataset, so its files can each be opened as plain files and the
dataset opened again. The ZIP is the reader's business only in Save as, which
for anything from a folder asks first: this file or the whole folder as one
stored ZIP (a dataset has only the ZIP). The ZIP always has its CRC-32s. The
whole folder's ZIP takes the open file with its edits. Earlier, every folder
opened as the ZIP, which asked a reader of a folder of photos to think about an
archive nobody had made.

**The archive.** The web app makes it from a folder holding a dataset, and Save
as makes one of any folder (`folderzip.ts`). Nothing is copied: it is a `Blob` of
the headers written here and the files themselves, read when the editor asks,
the same as a file opened alone. Entries keep the folder's name in front,
`steps.bp5/md.idx`, so unzipping gives the folder back. Each file is stored as it
is. The files a format is recognised by go first (`md.idx`, `mmd.0`, `md.0`, and
Zarr's metadata, shallowest first so a store's root leads), because recognition
reads the front of a file, then the rest in path order with `data.N` last. ZIP64
records are written where a size or an offset does not fit in 32 bits. A Zarr
store opens as a Zarr ZipStore, which an OME-Zarr image read from its folder is
too.

**Its sums.** Each entry carries a CRC-32, and taking them reads every byte of
the folder. A folder of up to `CRC_AT_OPEN_MAX_BYTES` (50 MiB) is read for them
before it opens, with a count of how far it has got and a way to stop, which
for that size is over before the count shows. A larger one opens at once with
nought in every CRC-32 field (2026-09-15). `sumjob.ts` takes the sums after the
page settles, in a worker, or a slice per idle moment where there is none, and
Save as always writes them. The dialog used to have a box to leave them out,
which wrote nought in every field and gave unzip tools a checksum error per
file; saving a wrong archive to skip a wait was not worth a choice, and it
went (2026-09-15). `BuiltZip.withSums` is the same archive with the headers
copied and filled in, and `Doc.buildOutput` takes it in place of the file the
document was opened from, so an unchanged stretch is read from the summed
archive and an edit still wins. Opening the dialog starts any sums not yet
started and shows how far they are beside a spinner (`spinner.ts`, the
welcome screen's crystal at the height of a line of text). Save as asks for the
file first, while the click still counts, then waits for the rest.

The open document keeps its noughts until the reader writes a sum in. The
inspector shows the state on either field, in the checksum step for the local
header's and under the value for the central directory's, and runs no check
against a nought: `Computed on save.` with `Calculate now` before the job has
started, the spinner while it runs, and once the sum is known `Placeholder
checksum (0).` with `Update to: 0x…`, which writes it as an ordinary undoable
edit. A written field is no longer a placeholder and is checked like any other,
and so is a field holding anything but nought, so a wrong sum still reads as a
mismatch. The job sums the files on disk, so once an entry's bytes are edited
(`Doc.sourceRangeIntact`) its sum is `Outdated` and not offered; the local
header's `Calculate now` then sums the bytes as they are. The panel re-renders
when the job starts, fails or finishes a file, not on every read. Save as
still writes the on-disk sum for an edited entry that was not updated. A 64 MiB
folder opened in 144 ms, its sums done in the worker 600 ms later.

**The dataset.** A ZIP is `adioszip` (`formats/adios/dataset.rs`) when its front
holds a BP5 index or format list, stored or deflated, or when its central
directory names `md.idx`, `mmd.0` and `md.0` in one directory. The front is
asked first, by `sniff`; `sniff_ends` asks the last bytes of a file the front
calls a ZIP, which the web reads only then, and finds a BP5 dataset or a Zarr
store whose files sit behind a large data file. Names alone there, where the
front checks each file's bytes: reading every entry's front from the end would
be a read of the archive per entry, and an archive taken for a dataset that is
not one still reads as an archive. It reads the archive's records as any ZIP's,
and after them `dataset`, a schema node whose builder walks the records, matches
entries by the last part of their names, and places the files of the first
dataset it finds: `md_idx`, `mmd_0`, then `data_0_at` (where `data.0` starts,
all the metadata needs of it) and `md_0` last, since a field finds only the
fields declared before it. Each row says which entry it is. A step of `md_0`
finds the index record whose metadata offset is where the step starts, and
reads the step's data offset from it; a block's values are at `data_0_at` plus
that plus the block's location, counted from the front of the space the files
are in (`Anchor::Space`). Missing files cost what they cost and no more: without
`data.0` the blocks have no values and their location says why, and without
`mmd.0` the records are bytes saying so. The walk reads every record to the end
record, so any edit to the archive builds the dataset again, and with it every
type it placed.

**Stored, or joined.** When the archive stores every file of the dataset, each
is placed at its entry's bytes in the archive. When it compressed any, as
Python's `zipfile` with `ZIP_DEFLATED` and `zip -r` both do, the files are
joined into one stream instead (2026-09-15): `dataset` is a `Stitched` whose
walk is `records[i, j, k, l].body.data`, the entries' indices in the order
`md.idx`, `mmd.0`, `md.0`, `data.0`, so how long the data file is moves no other
file. A deflated part is unpacked when a read reaches it and a stored part is
read where it sits. Each part is as long as its header's unpacked size, which
the builder places the files by and the stream measures its parts by, one past
the last field of the entry's header; an entry written as a stream says nought
there, and is measured by unpacking it. The files are then in one space again,
so a pointer from `md.0` into `data.0` is still one offset, and an FFS name's
parts are placed over its bytes in `mmd.0` from the front of that space as
well. What the join costs is the link from a byte of the archive to the field
it is read as, since an unpacked byte is at no place in the archive; a stored
`data.0` beside a deflated `md.0` is joined too, and loses it the same way. A
file packed with a method nothing here unpacks (deflate64, LZMA, PPMd), or
encrypted, stays bytes at its entry in the archive with a note saying so. A
deflated data file is unpacked whole, so one that comes to more than 64 MiB
reads its blocks' counts and bounds and not their values.

**Which reading a byte is.** Each entry's data is read twice: as the archive's
stored bytes, and as the dataset's file. The archive's reading is marked as the
second (`Field::aside`), so the dataset's is counted. `locate` honours that: a
walk from the root that ends on or under a second reading tries the placed
stretches narrower than the structure holding it, and takes one that reaches a
field. So a byte of `md.0` is a field of its record and a byte of `data.0` is a
value of the block placed there. That had always been what `aside` said a
second reading was.

**An HDF5 file and its external files** (2026-12-22). An HDF5 dataset with
external storage has its values in other files, which have no header; a LOFAR
beamformed observation is one, a `.h5` file and a `.raw` file. A folder with
such a pair is written into the same archive and read as `hdf5zip`
(`formats/hdf5_folder.rs`). The template reads the archive's records, then
places each HDF5 file at its entry with an origin of its own, since HDF5
addresses count from the start of the HDF5 file. The HDF5 template is the one a
`.h5` file opened alone has, with one named type replaced: `ExternalStorage`,
which has only the files' names when the file is alone and the values as well
here. It finds an external file by its path from the HDF5 file's folder, then by
the last part of its name in that folder. The dataset is the bytes of its slots
one after another. Reading stops at the first byte that a file does not have, so
no zero that HDF5 would fill in is shown as a value. The rows are one run of
elements with a table shape, not a node per row, and opening a 48 GB external
file reads less than 1 MiB of it.

The names of the folder's files do not say that one is external to another, so
the web app reads the first 16 MiB of each HDF5 file (64 MiB in all) and looks
for the name of a neighbouring file in a local heap (`names_external_files`).
It then sets the template itself. A `.zip` made elsewhere is recognised from its
first 36 KiB or its last bytes, so one whose HDF5 file has the names further in
opens as a ZIP, and the template menu reads it as `hdf5zip`. HDF5 files go
before the other files in the archive, so that a large external file does not
put them outside those first bytes.

**One file of a dataset opened alone** says so above the views: what it lacks
the other files for, and a button to pick the folder, which then opens in its
place. A file lifted out of an archive already open says it reads there.

What it does not do. Only the first dataset in an archive is read, and a
folder holding a dataset anywhere in it is written whole into the archive, so a
dataset in a subfolder beside other files is not yet a row of the list that
opens it alone. A step
written by more than one writer, and data files past `data.0`, stay bytes.
Addresses are the archive's, not each file's; the position of the cursor inside
the file it is in is not said. A folder of millions of files is read into a list
before anything opens. A central directory longer than the last megabyte of the
file is not read for names, so an archive of tens of thousands of entries whose
dataset is not at the front opens as a ZIP; the template menu reads it as a
dataset. A sum the background job has worked out is not written into the open
document, so the listing and the hex view show nought until the saved file is
opened.

### The Diagram view: this file's counts, and what a click does
The Diagram view draws a format's types as boxes, and lays the open file's
counts over them: a badge on each box and row saying how many of it this file
holds, a faded box for a type it has none of, and a double click to the first
one. The counts come from `crates/core/src/eval/census.rs`; what the view says
about them is decided in `web/src/diagramcounts.ts`.

**A count is a walk kept between goes.** `CensusWalk` is held on the sheet
beside the kind walk and thrown away with it on an edit or a new template.
`Evaluator::census_step` carries it on until the go's allowance runs out
(`Working`), the next node's bytes have not arrived (`Waiting`, with the
chunks in `wanted`), the walk has counted as many nodes as the caller allowed
(`Capped`), or it has counted every node (`Done`). Only `Done` counts are
totals. The first version started from the root on every call, walked a
breadth-first queue capped at 20,000, and called all of those "stopped short"
in one flag answered as `ok`; a view that only asked again after a reply that
was not `ok` never asked again. A 6 KB JPEG then said "Counts cover the first
269 fields read" over a count that had finished: the flag was also set by the
sampling below, and by a run of two tables that had been asked for 32.

**Depth-first, giving nodes back behind it,** the way the kind totals walk:
children of a short node go back when it closes, a long list's elements one
behind the walk, and each node's size is asked as the walk leaves it, while its
children are still there to answer, so that placing its sibling does not read
them back into the memo. Asked on arrival instead, sizing a list walks all of it
before its first element is counted. A count of
the whole of `uproot-Zmumu-lz4.root` (183,000 fields) holds at most 12,700
nodes where the breadth-first one held 184,000. What a limit keeps is the
first part of the file in order, which is what the toolbar's "Counted the
first 200,000 fields" says.

**Exact or labelled.** A run whose element type is the same shape in every
element, settled by the template (numbers and fixed text, structures of them,
lists of them with a written length, a window of a written size round any of
those; not a switch, a condition, a length read from the file, or a pointer),
is counted by walking element 0 with a weight of the run's length, rows
included. Every other run is walked element by element, its length the
listing's own (`child_count`). Sampling 32 elements of any run had badged a
systemd journal's `JournalObject` box `×32`. The rule is `same_shape`, the one
the kind totals multiply by. The count had a stricter copy of its own that
walked every window of a written size, even one round a fixed record; the two
became one on 2026-09-15, and `examples/census_exact.rs`, which counts each
file both ways, gave the same answer for 659 of the 660 samples it could
finish walking element by element, before the change and after it, to the
field. The one it did not was a run whose length the file gives and whose room
does not hold it: an icon group of 31 bytes in `wzoom-win16.exe` says it holds
21,641 entries, the walk stops where they stop fitting, and multiplying had
counted all of them. So a same-shaped run is multiplied only when its last
element places as well, and walked otherwise, and then all 663 agreed (the
660 and three FITS samples added in between).

**When the web counts.** `AUTO_COUNT` in `diagramcounts.ts`: a file under 50
MiB is counted to the end; a larger one to 200,000 fields, then the toolbar
offers Keep counting, which lifts the limit and carries on from the same walk.
`main.ts` steps the count for up to `COUNT_TURN_MS` a turn, books the next turn
itself after `working`, and leaves `waiting` to the document's change event
when the chunks land. The drawing is laid out again at most once a second while
a count runs (`redrawIn`), and not at all for the first second, so a small
file's count finishes before anything is drawn.

Measured natively in release on 2026-09-14 (`examples/census_probe.rs`, goes of
5,000 elements):

| File | Fields | Time | Longest go | Nodes held at most |
|---|---|---|---|---|
| libjpeg-turbo testorig.jpg, 6 KB | 117 | 4 ms | 4 ms | 61 |
| beats-binary-message.journal, 8 MB | 2,874 | 15 ms | 15 ms | 4 |
| freedm.wad, 22 MB | 19,297 | 152 ms | 85 ms | 15,429 |
| uproot-Zmumu-lz4.root, 213 KB | 182,846 | 2.1 s | 114 ms | 12,725 |
| llama2c stories15m q4_0.gguf, 19 MB | 160,859 | 1.1 s | 36 ms | 558 |
| the-bird-book.epub, 48 MB | 275,093 | 1.3 s | 243 ms | 61,289 |

In the browser the same count of the ROOT file is 1.4 s of work over 15 goes,
the longest 116 ms, and the EPUB 0.35 s over 70 goes, 54 of them waiting on
bytes. A 189 MiB GGUF (`Kokoro_no_espeak_Q4.gguf`) stops at 200,000 fields
about three seconds after it is opened, and Keep counting finishes the other
5.8 million fields in 23 s of work over 1,163 goes, none longer than 99 ms.

**What the badges say.** While a count is unfinished every box badge is a
floor, `×12+`, including `×0+` and `×1+`, and nothing is faded, since a type
not found yet is not a type the file lacks; the hover says "at least" and
"Still counting" or how many fields were counted. A row is badged only where
its count differs from its box's: a field that is there once per structure
says nothing the box has not, and the badges left are the optional fields and
the cases taken by some. A row whose badge is dropped keeps its count on
hover. The toggle is "Hide types not found in this file", which stays true
while a count runs, and its hover says types not found yet are hidden too.

**Clicks.** Going to the hex view switches the reader's view, so it is a double
click: on a box title or row the count found, the first one; on a row of the first box the open file has, the field itself. One
handler and one title per row (`offerGo`), whichever reasons apply. A single
click marks the row and does nothing else; Escape or a click on the empty
drawing lets go. The graph view goes on a double tap for the same reason. The
treemap's single click marks a box and moves the cursor without switching the
view, and its double click opens the box, so it is left as it is.

**Folds.** A box, a strip, a strip's case list and the inspector's child list
show everything when folding would hide no more than `FOLD_SLACK` (3) rows
(`web/src/fold.ts`): the fold row takes a row's room, so hiding one row behind
it saved nothing and read "… 1 more fields". The listing's "Show more" rows are
a window being paged, not a fold, and the treemap pools rectangles by area, so
neither follows this rule.

### Addresses in hex or decimal

One setting, "Addresses and offsets as" (`qubero.addresses`, hex by default),
decides how every address is written: the hex view's address column and column
header, every `@` address, the status bar, the Go to box and the report's
dumps. `web/src/format.ts` holds the base. Decimal addresses in a column are
padded with spaces, since `00000064` reads as hex. In the Go to box a leading
`0x` always means hex and bare digits are read in the chosen base.

A field's value follows the setting when the field holds a position. The core
marks those fields (`locates` on a node and on a span), worked out once per
template in `crates/core/src/machinery/positions.rs`:

- a field a later sibling is placed by (`At`, a pointer list's offsets, a
  chain's first, a gather's adjust);
- the field a pointer list reads inside each element of a table, and each
  element of an offsets array;
- a chain's `next` and a gather's per-record offset;
- a field the structure declares, for an offset nothing in the template reads
  through: `Ty::positions(&["file_offset"])`, written `positions file_offset`
  in the template text.

In a sum only the terms added into the position count, so in
`offset + index * entry_size` only `offset` is marked. Sizes, counts, memory
addresses, and offsets counted in sectors, blocks or samples are not marked.
Neither is an offset into another file or into unpacked data.

`positionValue` in `format.ts` writes a marked whole number of zero or more as
`0x...` when addresses are hex. An enum-typed field is rewritten only when its
value has no name.

### The template as text

`crates/core/src/template_text.rs` writes a whole template as text, and the
right sidebar's Template tab shows it (`web/src/templatepanel.ts`), read-only,
with the line that declares the field under the cursor marked
(`web/src/templateindex.ts`). The grammar is in the comment at the top of
`template_text.rs`. Its rule is that a line has one reading.

A template is not written twice where it says the same thing twice:

- An arm of a `switch` or `match` that repeats an earlier arm is one line,
  `2 => same as case 1`, and arms pointing at the same arm share a line:
  `30, 38, 41 => same as case 29`.
- An arm that is an earlier arm with every number wider than a byte in the
  other byte order is `2 => same as case 1, but big-endian`. The comparison
  is on the IR, never on the text.
- Named types pair the same way: `type tiff.Ifd.be = same as type tiff.Ifd.le,
  but big-endian`. Each named type the line's type uses is replaced by its own
  counterpart. Of a pair, the one the root reaches first is written in full.
- A structure several formats carry is a named type in the format source. The
  ICC profile is `icc.Profile`, written once and referenced from PNG, JPEG,
  WebP, TIFF and FLAC.

A field read through a `but ...-endian` line is marked on the written-out
line, which names the other byte order. The marked line then carries a note
straight after the number type: `magic: u32be read as little-endian`. The note
is drawn from a `data-note` attribute, so a selection does not copy it.

After the named types, the text has one `decoder` section for each decoder
family that some `decoded(...)` in the template reaches, printed once however
many fields use it. A section lists the kinds of node that family's trace lays
down (`codec::tracekind`), as rows over the kinds their children can be:

```text
decoder deflate {
  blocks: traced blocks {
    block: repeat(any number) traced block {
      bfinal: width(fixed) computed enum DeflateFinal {
        0 = more blocks follow, 1 = the last block
      }
      ...
      codes: traced symbols {
        literal: repeat(any number) codebits Huffman code (fixed or table)
```

A field's `decoded(deflate)` is matched to `decoder deflate` by that word. A
family reached through other codec words names them after `for`:
`decoder lzma for xz` in ZIP, `decoder jpegscan for jpeg baseline`. A kind with
more than one form writes them joined by `or`, and forms that differ only in
how their width was settled share one type: `(fixed or table)`. The kinds'
descriptions are not in the text; the `trace_kinds` wasm export has them.

A record a decoder lays down, such as deflate's stored data, is a `Symbol`
whose `kind` is the same for every node of that kind. The record's line names
the value and its case, and only the enum's name:
`kind: computed 3 (stored) enum SymbolKind`. The enum's cases are written once,
as a top-level `enum SymbolKind { ... }` block between the named types and the
first `decoder` section, and only when a section has such a record.

The core says which line each kind is on (`template_text::kind_lines`, the
wasm `template_kind_lines`), so the web does not parse the sections. With the
cursor on a decoded node, the Template tab marks its kind's line, under the
row of its parent's kind when the kind is listed under two rows. The web's
index of the text leaves the sections out, and the shared enum block above
them, so a decoder line is never taken for a field: it cannot be clicked.

Snapshots of the text for several formats are in
`crates/core/tests/snapshots/template_text/`; regenerate them with
`UPDATE_SNAPSHOTS=1 cargo test -p qubero-core --test template_text`.

## Roadmap (not yet built)

### Resilient redundant editing
Two fields derived from the same bytes, or two bytes ranges that must agree
(seconds vs minutes, a length field and the array it describes). Model as pairs of
invertible expressions (bidirectional lenses): each typed field has `decode(bytes)`
and `encode(value) -> bytes`; `eval.rs` and `encode.rs` are those two halves already,
and the inspector rows have the same shape. Editing either side writes through its `encode`; dependent fields re-evaluate. When an edit
would make a constraint unsatisfiable, say so rather than silently picking a side.

### Known gaps
MP4: sample tables past `stsd` are bytes. An SPS or PPS is exp-golomb coded,
which the IR cannot describe, so a NAL unit stops at its header bits. What is
left for an H.264 Annex B stream is a template for one; the measure it needs is
built, and see "A stream that ends at something longer than a byte".

A program database's stream directory, when its blocks are not one run, is
still its blocks and nothing more; its streams are joined (see "One stream kept
in several runs"). An HDF4 link table with a zero slot before a slot in use
stands for bytes never written, and joining has nothing to put there, so the
values after it read early.

W4V covers the six-bit flavour only, and `.wac` is not read at all.

A field the panel will not let you edit says why only when you try to: the box
is simply disabled until then, because the reasons live in the write path.

A signature is written as C would write a string (`text::c_string`), which puts
two bases in one line: Matroska reads `"\032E\xdf\xa3"`, and `\032` is the same
byte the gutter calls `0x1a`. C is the reason, since `\x` there swallows every
hex digit that follows and `\x1aE` would be one number. Rust and Python stop
after two digits and have no such problem. Which rules to write for should be a
setting, with C the default because a string that is wrong in C is wrong
silently. The same setting is where a plain `1a 45 df a3` belongs, for readers
who want no escapes at all.

Save shows no progress while rewriting bit-shifted stretches. Text fields in the
listing are displayed through `from_utf8_lossy`, so invalid bytes show as U+FFFD
there; the inspector decodes strictly instead and refuses to edit what it cannot
decode.

### Later
A magic field that does not match could offer to write the bytes the format
wanted. Deliberately not built: `encode::editable` refuses to write a magic
field at all, and one narrow exception to that is a decision worth taking on
purpose rather than in passing.

Showing the IR of the connections between fields has started. `Evaluator::
relations` in `crates/core/src/eval/relate.rs` writes the `Expr` behind a
length, a count, a switch or a computed value out twice: as the template holds
it, and with every field's value in its place, plus what it comes to. It
reaches the panel's "Depends on" section, under the fields `origins` names, so
`header_size - sizeof(header_size)` sits above `6 - 1 = 5` and the number can
be checked rather than taken. `Relation` is another of the small
relationship-describing structs `ggml_quant::Offset` began; the UI renders them
and infers nothing of its own from a field's name.

What is left of it: an expression with no reading in that notation produces
nothing rather than half a formula, so `Find`, `ToMarker`, `Peek` and `PeekAt`
show no relationship at all. A pointer list's placement arithmetic is named by
`origins` as a Position but is not written out. And the listing shows none of
this: it is in the field panel only.

Search (bytes, text, regex) streaming over chunks. Selection ranges, copy/paste.
Bit-level cursor mode in the UI. Column/width presets. Worker-side core so the main
thread never blocks on reads.

### Compressed streams and archives
Ten formats whose bytes are mostly not readable: zlib, bzip2, xz, zstd, lz4,
lzip, compress, tar, 7z and RAR 5. When these were written none of them
decompressed anything, and that was the point of writing them down; seven of
them do now, and the paragraphs below are still the reason the frame is worth
reading whether or not anything opens the run. See "A stream read as the
fields inside it" for what opening one means. What a compressed file has to say about
itself, it says in the frame around the compressed part, and the frame is where
the questions a reader actually has are answered: how large was this before,
what checksum should it come out with, how much window does a decoder need, how
many blocks are there, where does the next member start.

So each of these reads the header, the per-block or per-entry structure where
there is one, and the trailer, and leaves the compressed run as one field of
bytes, the way a gzip member already did. The variations are in how that run is
measured, and there are four answers: a length in the header, which an lz4 block
and a 7z packed stream have; a length at the end, which is lzip and gzip; a
length in a separate index, which is xz; and no length at all, which is where a
stream simply runs to whatever the file has left.

Three of them make the frame worth more than that. The xz footer says how long
the index is, so the index can be placed from the end of the file without
reading anything in between, and the index holds every block's compressed and
uncompressed size: the shape of the whole file, with no decoder anywhere near
it. A tar entry's octal size field places the entry after it, so the archive
reads as the list of files it is. A RAR 5 archive is a chain of blocks whose
every number is a variable-length integer, and the size in each header is what
steps over a block a reader does not understand, which is what this does with
every kind of block.

What is left out, beyond decompression itself:

* bzip2 past the first block. Only the stream header is byte-aligned. Every
  block after the first begins at whatever bit the one before it ended on, and
  so does the end-of-stream marker. Searching the bytes for the block magic
  would find it in the one file in eight where it happens to land on a
  boundary, and a split that is right sometimes is worse than no split.
* A 7z header. It sits at the offset the front of the file gives, and it is
  normally an LZMA stream that unpacks into the names, sizes, times and folder
  structure, which is everything a 7z knows about itself.
* An xz block's filter chain, a RAR 5 block's own fields, and the deflate,
  LZMA and entropy-coded bits all of these hold.
* Second and later members. lzip, xz and gzip files may hold several streams
  one after another, and each of these reads the first. The trailer says where
  the next one starts, so what is missing is a repeat rather than a measurement.
* What a tar entry's type letter means when it is not a file. A pax header, a
  GNU long name and a sparse map each describe the entry after them, and acting
  on one would mean the template rewriting what it had already said. They are
  measured and shown like any other entry.

Recognising them is signatures, except twice. A tar writes ustar 257
bytes in and nothing at all before that, so it is a probe rather than a prefix.
A zlib stream has no signature whatsoever: two header bytes, of which the low
nibble of the first is the method, the top nibble is the window, and five bits
of the second are chosen to make the pair a multiple of 31. That is the weakest
evidence in the sniffer, so it is asked last, after every format that announces
itself has spoken.

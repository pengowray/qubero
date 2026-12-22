//! The template IR written out as text, for a reader rather than for a parser.
//!
//! [`render`] takes a [`Template`] and writes every part of it: the root, every
//! named type, every field and everything hanging off a field. Nothing is
//! summarised and nothing is left out, so what a format's template says can be
//! read in one place instead of assembled from Rust constructors. It is
//! read-only: there is no parser for this notation yet, and a value here is
//! written once, not round-tripped.
//!
//! The one rule the notation is built on: a line has one reading. Where two IR
//! ideas would collide on a word, they get different words.
//!
//! # Grammar
//!
//! ```text
//! file        := "template" NAME
//!                ["deducer: in code"]
//!                "root" ty
//!                {type}                            in alphabetical order
//!                {shared}                          see Decoders
//!                {decoder}                         in alphabetical order
//! type        := "type" struct                     a structure filed under its own name
//!              | "type" NAME "=" ty                anything else, under the name a
//!                                                  `Named` reaches it by
//!              | "type" NAME "=" "same as type" NAME
//!                                                  the type of that name, written out
//!                                                  in full above or below this line
//!              | "type" NAME "=" "same as type" NAME ", but big-endian"
//!              | "type" NAME "=" "same as type" NAME ", but little-endian"
//!                                                  that type set to that byte order, as
//!                                                  an arm's `but big-endian` is; this
//!                                                  type is that one's big-endian, or
//!                                                  little-endian, counterpart
//!
//! ty          := struct | wrapper ty | ty annotation | choice | leaf
//! struct      := NAME ["(" attr {"," attr} ")"] "{" {field} "}"
//! field       := NAME ":" ty {extra}
//!
//! choice      := "switch" expr "{" {arm} "}"        read as the arm whose key is the
//!                                                   expression's value
//!              | "match" expr "{" {arm} "}"         the same, for an expression that is
//!                                                   text: the keys are in double quotes
//! arm         := key "=>" ty                        one arm on each line, or all on one
//!                                                   line with commas between them
//!              | "_ =>" ty                          any other value; always the last arm
//!              | key {"," key} "=>" same            every arm whose key is listed
//!              | "_ =>" same
//! same        := "same as case" key                 the arm above whose line starts with
//!                                                   that key is this arm's type too
//!              | "same as case" key ", but big-endian"
//!              | "same as case" key ", but little-endian"
//!                                                   that arm with every `le` or `be` on
//!                                                   something wider than a byte read as
//!                                                   `be`, or as `le`
//!
//! A `same as` line points only at an arm written out in full, never at
//! another `same as` line, and only at an arm that takes more than one line.
//! Arms that would each be the same `same as` line are one line, with their
//! keys in the order of the arms, where the first of them would be. When a
//! choice has a key twice, only arms next to each other share a line, since
//! the first arm with the key is the one read.
//! In an arm `but big-endian` points at, every `le` and `be` on something one
//! byte wide or narrower is as that arm writes it, since that narrow it says
//! which end of the byte a field is taken from rather than byte order. Every
//! named type that arm uses is replaced by its big-endian counterpart, the
//! type whose line says `same as type` that one `, but big-endian`, and a
//! named type with no such line stays as it is. `but little-endian` is the
//! same with little-endian counterparts. A `same as type` line with a byte
//! order reads the same way for the named types the type it names uses. Such
//! an arm or type never holds a type reached by `schema`, or a `u(expr)`,
//! because the line could not speak for the numbers in those.
//!
//! Of two named types that are the same, the one the root reaches first is
//! written out in full, and so is a type whose counterpart is a `same as type`
//! line, so a line may name a type written below it.
//!
//! wrapper     := "sized(" expr ")"                  parsed inside an N-byte window
//!              | "sizedbits(" expr ")"              the same, counted in bits
//!              | "optional(when" expr ")"           absent when the expression is zero
//!              | "optional(when not empty)"         a computed text, absent when the
//!                                                   text is empty
//!              | "at(" expr "from" anchor ")"       placed there, not here
//!              | "origin"                           offsets inside count from here
//!              | "decoded(" codec ")"               unpacked, and read from that
//!              | "repeat(" until ")"                one after another
//!              | "pointers(at" path "from" anchor {"," option} ")"
//!                                                   placed at offsets read earlier
//!              | "chain(" ... ")"                   each element points at the next
//!              | "gather(" ... {"," option} ")"     placed at offsets found by a walk
//!              | "stitched(" ... ")"                one stream joined from runs a walk finds
//!              | "raster(" ... ")"                  pixels placed from rows or Adam7 passes
//! annotation  := "[" expr "]"                       a list of that many elements
//!              | "enum" NAME "{" {int "=" NAME} "}"
//!              | "hex"                              a number shown in hex, two digits
//!                                                   a byte, with no names
//!              | "flags" NAME "{" {"bit" int "=" NAME} "}"
//!              | "unset" number [text]              that value means "nothing here"; the
//!                                                   text in quotes is the format's word
//!                                                   for it, and the value reads as that
//!                                                   word rather than as "unset"
//! option      := "to the next"                      each element runs to where the next
//!                                                   one starts
//!              | "skip missing"                     an entry of the offsets list that
//!                                                   has no such field places nothing,
//!                                                   and the list still reads
//!              | "skip zero"                        an offset of 0 places nothing
//! anchor      := "file" | "window" | "origin" | "own start aligned to" int
//! until       := "until end" | "until element." NAME ("is" bytes | "==" int)
//!              | "until" expr                       asked inside each element
//!              | "while" expr                       asked before each element,
//!                                                   beside the list itself
//!
//! A count binds to the word in front of it, so an element written in more
//! than one word is bracketed first: `(text[4] utf8)[3]` is three of them,
//! where `text[4] utf8[3]` would read as an index into the encoding. An
//! element that closes with a brace has already said where it ends and keeps
//! no brackets.
//!
//! extra       := "check" sum "over" covers ["when" expr] ["blanking" byte]
//!              | "element check" ...                the check is on each element
//!              | "time" epoch zone ["unset" int]
//!              | "name from" expr                   the row's label is read here
//!              | "element name from" expr           each element's label is
//!              | "embedded file, filename =" held   the field holds a whole file, and
//!                                                   held is that file's name; see
//!                                                   below
//!              | "aside"                            a second reading of bytes another
//!                                                   field describes; they are counted
//!                                                   there, not here
//!              | "shown field by field"             a list the Fields column never
//!                                                   draws as one entry, however many
//!                                                   records it has
//!              | "valid" expr                       the value has to equal expr
//!              | "valid" expr ["saying" text]       expr has to come to something
//!                                                   other than 0; `this` in it is the
//!                                                   value. Written the same way as
//!                                                   the line above when there is no
//!                                                   `saying`, which is two readings
//!              | "valid min" expr ["max" expr] | "valid max" expr
//!              | "valid one of" expr {"," expr}     equal to one of these
//!              | "valid in enum"                    one of the values the enum names
//!              | "valid finite"                     a float that is neither NaN nor
//!                                                   an infinity
//!              | "same as" ["bytes from" int "of" int "in"] expr
//!                ["usually with" bytes "set"] ["unless" expr "is empty"]
//!                                                   another field that repeats this
//!                                                   one's bytes: all of it, or that
//!                                                   part of it. A file where they
//!                                                   differ breaks no rule. The bits
//!                                                   are ones this field often has set
//!                                                   and the other does not
//! held        := "basename of" expr
//!              | "basename of" expr "if" expr ", else none"
//!              | "basename of" expr "if" [expr "and"] expr '!= ""' ", else" outer
//!              | outer
//! outer       := "the" NAME "file's" ["own"] "name with" change {"or" change}
//!                ", or none for any other name"
//! change      := suffix {"/" suffix} "removed"
//!              | suffix {"/" suffix} "changed to" suffix
//!
//! An `embedded file` extra marks a field whose bytes are a whole file, such
//! as a ZIP entry's data or what a gzip file unpacks to, and gives that
//! file's name. The name is the title of the file's tab, and its extension
//! picks a template when the bytes alone do not show the format.
//!
//! `basename of x` is the text of field `x` after its last `/` or `\`, so
//! `alerts/2025/x.avro` gives `x.avro`, and `dir/` gives an empty name.
//! `if c, else` chooses a value: field `x` is read only when `c` is not 0.
//! When `c` is 0 or cannot be worked out, or `basename of x` is empty or
//! cannot be read, the filename is the outer name, or none when the line has
//! no outer name. A line with an outer name shows the empty case as
//! `x != ""` in its condition.
//!
//! The outer name is the name of the file being read, with one suffix
//! removed or changed: the first suffix in the list that the name ends with,
//! compared ignoring case. `x.avro.gz` gives `x.avro`, and `site.TGZ` gives
//! `site.tar`. A name that ends with none of the suffixes, or is only a
//! suffix, gives none. NAME is the format the template reads, or `.Z` for
//! Unix compress, and `own` is there when the line also reads a stored name.
//! The outer name is used only for a field of the root structure, since the
//! name of the file being read says nothing about a file further inside it.
//!
//! covers      := named                              that field's own bytes
//!              | "unpacked" named ["of" expr "bytes"]
//!              | "unpacked" named "member packed at" named
//!              | expr "bytes at" expr                offsets from this structure
//!              | "the bytes of this structure before this field"
//! named       := NAME | "earlier(" path ")" | path "[" expr "]"
//!
//! attr        := "named by" path {"|" path}         which field names one of these,
//!                                                   or a path down to it; the first
//!                                                   that reads wins
//!              | "contents" NAME                    which field is merely the body
//!              | "unit" NAME                        what one is called when counted
//!              | "inline"                           one row, not one row per field
//!              | "overlap"                           every field starts where the
//!                                                   structure does, as a union does
//!              | "packed" NAME                      contents only the format unpacks
//!              | "machinery" NAME {NAME}            fields that are this structure's
//!                                                   own plumbing, whatever they decide
//!              | "payload" NAME {NAME}              fields that are the point
//!              | "list continued at" path          where the list one is an element of
//!                                                   goes on, when it is in blocks
//!              | "shut" NAME {NAME}                 fields a listing shows shut at first
//!              | "open anywhere" NAME {NAME}        joined streams offered to open
//!                                                   wherever the cursor is
//!              | "positions" NAME {NAME}            fields that hold a position in the
//!                                                   file nothing here reads as one
//!              | "line" part {"then" part}          how one reads on a single line
//!              | "colour" NAME {NAME} ["alpha" NAME] ["depth" expr]
//!                                                   its fields are the samples of a
//!                                                   colour: grey, or red green blue
//!              | "encoding wrapper of" NAME         a path through one is named
//!                                                   without it or that field
//!              | "encoding member tagged" NAME "of" NAME
//!                                                   a path names it by the first
//!                                                   field, without the second
//!              | "encoding offsets"                 its fields are reached through
//!                                                   offsets that belong to the
//!                                                   encoding, such as a FlatBuffers
//!                                                   vtable; a line shows the values
//!                                                   and leaves the offsets out
//!              | "where" NAME "=" expr              a name for a long path that the
//!                                                   fields' expressions go through;
//!                                                   NAME stands for it in them
//! part        := NAME ["shown as" NAME] ["worded" text] ["except" text]
//!                                                   "shown as": the line gives that
//!                                                   field's value for this one
//! ```
//!
//! ## Leaf types
//!
//! `u16be` `i32le` `signmag8be` are width in bits and then which end the low
//! bits come from, always both, for every width: at eight bits and wider `be`
//! is byte order, and narrower than a byte it is which end of the byte the
//! field is taken from (`be` is MSB-first). `u(expr)be` is a width the file
//! states. Floats are `f16be` `bf16le` `f32be` `f64le` `f80le` `f8e4m3`
//! `f8e5m2`. `fixed 16.16be` is whole bits and then fraction bits, `ufixed`
//! for the unsigned one. Then `leb128` `sleb128` `zigzag` `vlq`
//! `sqlite varint` `7z number` `ebml vint` (`ebml vint with marker` keeps the
//! marker bit), `magic` and a byte literal, `bytes[expr]`, `json object` and
//! the shape of the value (then `with comments` when the text may have `//` and
//! `/* */` comments in it, then what a template knows of it: a type name,
//! `as` and the type a string is read as, and its members in braces, with `_`
//! for every member not named), `text[expr]` and its encoding, `computed expr`,
//! `computed text expr` and `computed real expr` for a value with no bytes of
//! its own. A `computed real` works its expression out as reals.
//! `schema(kind from walk, key expr, expr)` is a type the file describes: the
//! builder registered as `kind` makes it from the description the key names,
//! among the records the walk reaches. A key part in double quotes is text the
//! template fixed; any other is read where the field is.
//!
//! A walk is written as a path: `.name` into a field, `[]` into every element,
//! `.{a, b}` into each of those fields, `.shown[key = tag]` into the one element
//! labelled that way, `.(stream)` into the compressed run or joined stream
//! under the node, wherever the format that wrote it put it, and `..name` into
//! every field of that name at any depth under it. The brackets are what keep
//! the stream step from reading as a field called `stream`.
//!
//! Text says how it ends and what it is in: `text[expr]`,
//! `text[expr] padded with 0x20`, `text until 0x00` (`or end` where a missing
//! terminator is allowed), `text token skipping 20 09 ending at 0A`. The
//! encoding follows: `utf8` `ascii` `latin1` `cp437` `cp437 screen` `utf16le`
//! `utf16be` `p8scii` `bom(latin1)` `encoding unknown`. `text[4] base 16 as
//! number` is a number written out in text.
//!
//! ## Placeholders
//!
//! Four type words stand for a reader written in code rather than for a layout
//! the IR describes. They are written as the words below and nothing else,
//! because there is nothing else to write:
//!
//! * `instruction riscv64` -- one instruction of that machine.
//! * `traced blocks`, `traced block 3`, `traced symbols 2` -- what a decoder
//!   walked, laid over the packed bytes.
//! * `codebits name (expression)` -- one entropy-coded symbol, and where its
//!   width came from.
//! * `deduced(payload shape)` in an expression -- an answer that comes from
//!   running the file. `deducer: in code` at the head says the template has
//!   something to run.
//!
//! ## Decoders
//!
//! What a decoder's trace lays down under `traced blocks` is written once per
//! decoder family, after the named types, for each family some `decoded(...)`
//! in the template reaches. It comes from the family's table in
//! `codec::tracekind`, not from the template.
//!
//! ```text
//! shared      := "enum" NAME "{" {int "=" NAME} "}"  an enum the records of the
//!                                                   sections below use, written once,
//!                                                   and only when some record uses it
//! decoder     := "decoder" FAMILY ["for" CODEC {"," CODEC}] "{" row "}"
//!                                                   FAMILY is the word every kind of
//!                                                   the family starts with: `deflate`
//!                                                   for `deflate.literal`. Each CODEC is
//!                                                   the word a `decoded(...)` that
//!                                                   reaches it starts with, in
//!                                                   alphabetical order; the list is left
//!                                                   out when it is FAMILY alone
//! row         := NAME ":" [many] "traced" rowpart "{" {kind} "}"
//!                                                   a node over other nodes; the lines
//!                                                   inside are the kinds its children
//!                                                   can be, in the order a reader meets
//!                                                   them. Which ones a node has is the
//!                                                   decoder's: a stored deflate block
//!                                                   has no `hlit`
//! kind        := row
//!              | NAME ":" [many] form {"or" form}   one of these forms, whichever the
//!                                                   node took
//! many        := "repeat(any number)"               any number of these, none included;
//!                                                   without it, at most one
//! rowpart     := "blocks" | "block" | "symbols" | "unit"
//! form        := ["width(" sizing {"or" sizing} ")"] ty
//!              | "codebits" NAME "(" sizing {"or" sizing} ")"
//! sizing      := "fixed" | "table" | "encoded" | "trace" | "nothing"
//! recordkind  := "kind:" "computed" int "(" NAME ")" "enum" NAME
//!                                                   a record's `kind`: its value, the
//!                                                   name of that case, and the `shared`
//!                                                   enum the case is from
//! ```
//!
//! NAME is the kind without its family: `literal` is `deflate.literal`. The
//! same kind is written under each row that lists it. A form is the type a
//! node of the kind reads as, with what differs from node to node left out:
//! `computed` and `bytes` with no expression after them are a number and
//! bytes the decoder read, and a `Symbol` record's `kind` is written with its
//! value because that is the same for every node of the kind. The `kind` line
//! is a `recordkind`: `kind: computed 3 (stored) enum SymbolKind`. The cases
//! of `SymbolKind` are in the `shared` block above the first section, not on
//! each record, while an enum on any other line, such as deflate's `bfinal`,
//! keeps its cases on that line. `width(...)`
//! says how the node's width was settled: `fixed` by the format, `table` by
//! a code-length table in the file, `encoded` by its own bits, `trace` as far
//! as the decoder read, `nothing` for no width at all. A form with no
//! `width(...)` is `trace`. A code says its width in its own brackets, as it
//! does in the rest of the text. Two forms that differ only in width are
//! written once, with both widths: `codebits Huffman code (fixed or table)`.
//! A form written over several lines, a record, comes last.
//!
//! ## Expressions
//!
//! Infix, bracketed only where the brackets change the reading. Binding from
//! loosest to tightest:
//!
//! ```text
//!   c ? a : b               a when c is nonzero, else b
//!   or else                 the left side, or the right when the left is zero
//!   or                      boolean or
//!   and                     boolean and
//!   not                     boolean not
//!   < == != <= > >=         comparison
//!   in (...)  not in (...)  comparison with the cases of an enumeration, as
//!                           tight as the line above
//!   |                       bitwise or
//!   ^                       bitwise exclusive or
//!   &                       mask
//!   << >>                   shifts
//!   + -
//!   * / %
//!   name  literal  call()   everything else
//! ```
//!
//! `f in (a, b)` is a test of a field that is an enumeration: it is 1 when
//! `f` holds a value that case `a` or case `b` names, and 0 otherwise.
//! `f not in (a, b)` is the opposite. A test of such a field against numbers
//! is written this way when its numbers are every value those cases name, so
//! `typeflag == 48 or typeflag == 0 or typeflag == 55` is
//! `typeflag in (file, contiguous file)`. A test of an enumeration whose only
//! cases are `0 = false` and `1 = true` keeps its number: `all_default == 0`.
//!
//! `~x` flips every bit of a number, over the whole 128 bits the arithmetic
//! here is in, so `~0` is -1 and a complement within a word is written with
//! the mask that says so: `~x & 0xffffffff`. It binds as tightly as a call.
//!
//! Four places take a bracket whatever the table says, because the reading
//! without one is not the only reading: what `not` negates, what `~` flips,
//! what `start of` and `bytes in` name, and a ternary inside a ternary on either side of
//! the colon.
//!
//! A name is a field declared earlier, in this structure or in one it sits
//! inside. `a.b` is a path down into an earlier field. `index` is this
//! element's place in the list it sits in. `remaining` is from here to the end
//! of the container, `pos` is from the start of the window to here, `size of
//! window` is the window; `pos in space` and `size of space` are the same two
//! measured from the front of the whole file, or of what a compressed run
//! unpacked to, whatever windows lie in between; all in bytes. `count of f` is
//! how many elements an earlier list has and `start of x` where an element
//! found by expression begins; `bytes in x` is how many bytes the field x
//! names holds, and 0 when there is no such field to read. Then the calls: `sizeof(f)` `bitsof(f)` `sum(f)`
//! `product(f)` `largest(f)` `setbits(f)` `min(a, b)` `max(a, b)`
//! `ceil(a / b)` `log2(a)` `bit(x, 3)` `padding(n, 4)` (the padding *after* n
//! bytes, to the next multiple of 4), `peek(u8be)` and
//! `peek(u16le at expr bits)` and `peek(u32be at expr bits in space)` (read
//! without consuming: here, a distance on from here, or an address in the
//! file), `readable(expr bytes at expr)` (1 when those bytes, at an address
//! in the file, are there and none is missing, else 0),
//! `tomarker(FF unless 00)`, `find("endobj")`, `run(not 7B 7D 5C)` and
//! `findlast("startxref")` (how far it is to
//! there), `previous(f)` (the element before this one), `earlier(a.b)` and
//! `earlier[key = tag].f` (the nearest earlier element that has one),
//! `array[i].f`, `descriptor.f` (the record that placed this element).
//! And the four a real is made with: `real(f)` (the number the text of a field
//! spells, `2.0E+01` included), `pow2(e)` and `pow10(e)` (two or ten to a whole
//! power, a fraction when the power is negative) and `trunc(x)` (the whole part
//! of a real, which is the only way one becomes a size).
//! And four that make text: `words("page {}", index + 2)` (the number written
//! where `{}` is, for a label), `lower(f)` (the text in lower case, trimmed),
//! `prefixed("shape::", f)` (the text with more in front of it, or nothing when
//! it is empty) and `join(path[].f, ".")` (the text of `f` in each element of
//! the list, with the separator between them).
//!
//! Numbers are decimal, with three exceptions. A number whose bytes spell
//! printable ASCII with letters in it is written as those bytes in single
//! quotes wherever it appears: `'IHDR'` is 1,229,472,850 read big-endian,
//! which is what a switch on a four-letter tag is keyed on. A mask of ten or
//! more -- the right side of `&` -- is hex, so a run of bits reads as bits. And
//! a constant the format fixed rather than counts with, which is a case of a
//! `switch`, the label on a record, the value a `repeat` stops at, or a value
//! of an enumeration declared in hex, is written in hex from 256 up, to an even
//! number of digits: `0x04034b50`. A real is written with a point, `1.0`, so
//! that it is never read as the whole number beside it. Byte strings are `"SQLite format 3\0"` when
//! they are mostly letters, with the escapes a string uses for the rest, and
//! `89 50 4E 47 0D 0A 1A 0A` otherwise. Text is in double quotes.
//!
//! Every line is folded at [`WIDTH`] columns, carrying on four spaces further
//! in than the line it continues, and folded as shallow in its brackets as it
//! can be.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

use crate::codec::tracekind::{self, Family, Form, KindEntry, Reads, Role};
use crate::eval::Sizing;
use crate::template::*;

/// How wide a line is allowed to get before it is broken.
const WIDTH: usize = 96;

/// A space that [`wrap_line`] never folds at, written out as a plain space.
/// A test of an enumeration uses it between the field, `in` and `(`, and
/// inside a case name, so `frame_type in (regular, skip progressive)` can
/// only be folded after the comma between two cases.
const KEEP: char = '\u{a0}';

/// The whole template as text: the root, then every named type in alphabetical
/// order, then a section for each decoder family the template reaches, in
/// alphabetical order. Two renders of one template are the same string.
pub fn render(t: &Template) -> String {
    render_parts(t).0
}

/// Where a decoder kind's line is in [`render`]'s text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KindLine {
    /// The kind, such as `deflate.literal`.
    pub kind: &'static str,
    /// The kind of the row the line is inside, such as `deflate.codes`, or
    /// `None` for a family's blocks row. A kind listed under two rows, as
    /// LZ4's token is, has a line under each.
    pub parent: Option<&'static str>,
    /// The line, counted from 0.
    pub line: usize,
}

/// The line of every kind in the decoder sections of [`render`]'s text, in
/// the order they are written.
pub fn kind_lines(t: &Template) -> Vec<KindLine> {
    render_parts(t).1
}

fn render_parts(t: &Template) -> (String, Vec<KindLine>) {
    let mut out: Vec<String> = Vec::new();
    out.push(format!("template {}", t.name));
    if t.deducer.is_some() {
        // Nothing generic can be said about what the run answers, only that
        // there is one. See `Template::deducer`.
        out.push("deducer: in code".to_string());
    }
    out.push(String::new());
    let _rendering = UsingRendering::start(t);
    let _pairing = UsingPairing::start(Pairing::of(t));
    let lines = PAIRING.with(|p| p.borrow().as_ref().map(|p| p.lines.clone())).unwrap_or_default();
    write_ty(&mut out, 0, "root ", &t.root, "");
    let mut names: Vec<&String> = t.types.keys().collect();
    names.sort();
    for name in names {
        let ty = &t.types[name];
        out.push(String::new());
        if let Some(line) = lines.get(name.as_str()) {
            out.push(format!("type {name} = {line}"));
            continue;
        }
        // The key is the name a `Named` reaches this type by. A structure
        // carries a name of its own as well, and the two are nearly always the
        // same word; where they are not, both are written.
        let head = match ty {
            Ty::Struct(d) if &d.name == name => "type ".to_string(),
            _ => format!("type {name} = "),
        };
        write_ty(&mut out, 0, &head, ty, "");
    }
    // The decoder sections are written apart first, because the enums their
    // records share are written once above them, and which those are is only
    // known once the sections are written.
    let mut sections: Vec<String> = Vec::new();
    let mut marks: Vec<(usize, &'static str, Option<&'static str>)> = Vec::new();
    let mut shared: Vec<tracekind::EnumDef> = Vec::new();
    for (family, words) in decoders(t).into_values() {
        sections.push(String::new());
        write_decoder(&mut sections, &mut marks, &mut shared, family, &words.into_iter().collect::<Vec<_>>());
    }
    for def in &shared {
        out.push(String::new());
        write_shared_enum(&mut out, def);
    }
    for m in &mut marks {
        m.0 += out.len();
    }
    out.extend(sections);
    let mut wrapped = Vec::with_capacity(out.len());
    // Where each line of `out` starts once folded.
    let mut starts = Vec::with_capacity(out.len());
    for line in &out {
        starts.push(wrapped.len());
        wrap_line(line, &mut wrapped);
    }
    let kinds = marks.into_iter().map(|(at, kind, parent)| KindLine { kind, parent, line: starts[at] }).collect();
    let mut s = wrapped.join("\n");
    s.push('\n');
    (s, kinds)
}

/// Every decoder family some `decoded(...)` in the template reaches, by the
/// family's word, with the word each of those `decoded(...)` starts with.
fn decoders(t: &Template) -> std::collections::BTreeMap<&'static str, (Family, std::collections::BTreeSet<&'static str>)> {
    let mut found = std::collections::BTreeMap::new();
    let mut seen = |p: &Packing| {
        if let Some(f) = packing_family(p) {
            found.entry(f.as_str()).or_insert_with(|| (f, std::collections::BTreeSet::new())).1.insert(packing_word(p));
        }
    };
    reach_decoders(&t.root, &mut seen);
    for ty in t.types.values() {
        reach_decoders(ty, &mut seen);
    }
    found
}

/// The family whose kinds a run decoded this way has.
fn packing_family(p: &Packing) -> Option<Family> {
    match p {
        Packing::Fixed(c) => Family::of(*c),
        Packing::Lzma1 { .. } => Some(Family::Lzma),
        Packing::Rar5 { .. } => Some(Family::Rar5),
        Packing::PngScanlines(_) => Some(Family::PngScanlines),
        Packing::JpegScan { .. } => Some(Family::JpegScan),
    }
}

/// The words [`packing`] starts with, without the numbers after them:
/// `lzma` for `lzma props 93 dict 65536`, `jpeg baseline` for `jpeg baseline
/// segments 2`.
fn packing_word(p: &Packing) -> &'static str {
    match p {
        Packing::Fixed(c) => c.as_str(),
        Packing::Lzma1 { .. } => "lzma",
        Packing::Rar5 { .. } => "rar5",
        Packing::PngScanlines(_) => "png scanlines",
        Packing::JpegScan { .. } => "jpeg baseline",
    }
}

/// Hands `seen` every packing a `Decoded` inside `ty` uses. Named types are
/// not followed: [`decoders`] walks each of them itself.
fn reach_decoders(ty: &Ty, seen: &mut dyn FnMut(&Packing)) {
    match ty {
        Ty::Decoded { codec, inner } => {
            seen(codec);
            reach_decoders(inner, seen);
        }
        Ty::Struct(def) => {
            for f in &def.fields {
                reach_decoders(&f.ty, seen);
            }
        }
        Ty::Switch { cases, default, .. } => {
            for (_, t) in cases.iter() {
                reach_decoders(t, seen);
            }
            reach_decoders(default, seen);
        }
        Ty::Match { cases, default, .. } => {
            for (_, t) in cases.iter() {
                reach_decoders(t, seen);
            }
            reach_decoders(default, seen);
        }
        // What a JSON string is read as is often a decoded run.
        Ty::Json(_, Some(s)) => json_readings(s, &mut |t| reach_decoders(t, seen)),
        Ty::Nullable { inner, .. }
        | Ty::Origin { inner }
        | Ty::Enum { inner, .. }
        | Ty::Flags { inner, .. }
        | Ty::At { inner, .. }
        | Ty::Sized { inner, .. }
        | Ty::SizedBits { inner, .. }
        | Ty::When { inner, .. }
        | Ty::Stitched { inner, .. } => reach_decoders(inner, seen),
        Ty::Array { elem, .. }
        | Ty::Repeat { elem, .. }
        | Ty::PointerList { elem, .. }
        | Ty::Chain { elem, .. }
        | Ty::Gather { elem, .. } => reach_decoders(elem, seen),
        Ty::Raster { pixel, .. } => reach_decoders(pixel, seen),
        Ty::UInt { .. }
        | Ty::Int { .. }
        | Ty::SignMagnitude { .. }
        | Ty::UIntExpr { .. }
        | Ty::F16(_)
        | Ty::BF16(_)
        | Ty::F32(_)
        | Ty::F64(_)
        | Ty::F80(_)
        | Ty::IbmF32(_)
        | Ty::F8 { .. }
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
        | Ty::Schema { .. }
        | Ty::SqliteVarint
        | Ty::SevenZipNumber
        | Ty::Json(..)
        | Ty::Pickle(_)
        | Ty::Insn { .. }
        | Ty::Named(_)
        | Ty::Traced { .. }
        | Ty::CodeBits { .. } => {}
    }
}

/// One decoder family's section: its blocks row and, under every row, the
/// kinds its children can be. `words` are the `decoded(...)` words that reach
/// it, written after `for` unless the family's own word is the only one.
/// Each kind's line goes into `marks` as its place in `out`, its kind and
/// the kind of the row it is under.
fn write_decoder(
    out: &mut Vec<String>,
    marks: &mut Vec<(usize, &'static str, Option<&'static str>)>,
    shared: &mut Vec<tracekind::EnumDef>,
    family: Family,
    words: &[&str],
) {
    let name = family.as_str();
    match words {
        [only] if *only == name => out.push(format!("decoder {name} {{")),
        _ => out.push(format!("decoder {name} for {} {{", words.join(", "))),
    }
    if let Some(blocks) = family.entry(Role::Blocks) {
        write_kind(out, marks, shared, 1, family, blocks, None, false);
    }
    out.push("}".to_string());
}

/// One kind's line, or for a row over other nodes, its block of lines with
/// a line for each kind its children can be.
fn write_kind(
    out: &mut Vec<String>,
    marks: &mut Vec<(usize, &'static str, Option<&'static str>)>,
    shared: &mut Vec<tracekind::EnumDef>,
    ind: usize,
    family: Family,
    e: &'static KindEntry,
    parent: Option<&'static KindEntry>,
    repeated: bool,
) {
    let short = e.kind.split_once('.').map_or(e.kind, |(_, s)| s);
    let head = format!("{short}: {}", if repeated { "repeat(any number) " } else { "" });
    marks.push((out.len(), e.kind, parent.map(|p| p.kind)));
    if !e.children.is_empty() {
        out.push(format!("{}{head}traced {} {{", pad(ind), traced_word(e.role)));
        for &c in e.children {
            // A row listing itself, or a row above it, would never end; no
            // table does, and `tracekind`'s tests would say so first.
            let Some(child) = family.entry(c) else { continue };
            if child.role == e.role || parent.is_some_and(|p| p.role == child.role) {
                continue;
            }
            write_kind(out, marks, shared, ind + 1, family, child, Some(e), tracekind::repeats(family, e.role, c));
        }
        out.push(format!("{}}}", pad(ind)));
        return;
    }
    let forms = kind_forms(e.forms, shared);
    let Some((last, before)) = forms.split_last() else { return };
    let mut head = head;
    for f in before {
        head.push_str(&format!("{}{} or ", f.0, inline(&f.1).unwrap_or_default()));
    }
    head.push_str(&last.0);
    write_ty(out, ind, &head, &last.1, "");
}

/// The word `traced` is followed by for a row in `role`, the one the IR's
/// `Ty::Traced` is written with.
fn traced_word(role: Role) -> &'static str {
    match role {
        Role::Blocks => "blocks",
        Role::Codes => "symbols",
        Role::Unit => "unit",
        _ => "block",
    }
}

/// A kind's forms, each as the width written in front of it and the type it
/// reads as. Forms that differ only in width are one, with the widths
/// joined by `or`. A form that cannot be written on one line, a record, goes
/// last, since the forms before it are written on its first line. A record's
/// `kind` names its enum without the cases, and the enum goes into `shared`
/// to be written once at the top level.
fn kind_forms(forms: &[Form], shared: &mut Vec<tracekind::EnumDef>) -> Vec<(String, Ty)> {
    let mut grouped: Vec<(Reads, Vec<Sizing>)> = Vec::new();
    for f in forms {
        match grouped.iter_mut().find(|g| g.0 == f.reads) {
            Some(g) if !g.1.contains(&f.sized) => g.1.push(f.sized),
            Some(_) => {}
            None => grouped.push((f.reads, vec![f.sized])),
        }
    }
    let widths = |w: &[Sizing]| w.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" or ");
    let mut out: Vec<(String, Ty)> = grouped
        .iter()
        .map(|(reads, sized)| {
            let width = match sized.as_slice() {
                [Sizing::Trace] => String::new(),
                w => format!("width({}) ", widths(w)),
            };
            match reads {
                // A code's name says its width itself, in its own brackets.
                Reads::CodeBits(name) => (String::new(), Ty::Named(Arc::from(format!("codebits {name} ({})", widths(sized)).as_str()))),
                Reads::Computed => (width, varying("computed")),
                Reads::Enum(def) => (width, Ty::enumeration(def.name, varying("computed"), def.cases)),
                Reads::Bytes => (width, varying("bytes")),
                Reads::Traced(name) => (width, varying(&format!("traced {name}"))),
                Reads::Struct { kind, fields } => {
                    let def = tracekind::SYMBOL_KIND;
                    if !shared.contains(&def) {
                        shared.push(def);
                    }
                    let case = def.cases.iter().find(|c| c.0 == *kind).map_or("not a case", |c| c.1);
                    let mut tys = vec![(fields[0], varying(&format!("computed {kind} ({case}) enum {}", def.name)))];
                    tys.extend(fields[1..].iter().map(|f| (*f, varying("computed"))));
                    (width, Ty::structure(tracekind::RECORD_NAME, tys))
                }
            }
        })
        .collect();
    out.sort_by_key(|f| inline(&f.1).is_none());
    out
}

/// An enum the records of the decoder sections share, written once at the
/// top level: `enum SymbolKind {`, its cases, `}`.
fn write_shared_enum(out: &mut Vec<String>, def: &tracekind::EnumDef) {
    let cases: Vec<String> = def.cases.iter().map(|(v, n)| format!("{v} = {n}")).collect();
    write_body(out, 0, &format!("enum {} ", def.name), &cases, "");
}

/// A type written as a bare word, `computed` or `bytes`, for a value that
/// differs from node to node and so has no expression to write.
fn varying(word: &str) -> Ty {
    Ty::Named(Arc::from(word))
}

/// One line, folded onto as many as it takes to stay inside [`WIDTH`].
///
/// Every line is folded the same way, whatever it holds, so there is one rule
/// to know rather than one per construct: what does not fit carries on four
/// spaces past the line's own indentation, which is deeper than a field of the
/// structure could be and so never reads as one.
fn wrap_line(line: &str, out: &mut Vec<String>) {
    if line.chars().count() <= WIDTH {
        out.push(line.replace(KEEP, " "));
        return;
    }
    let indent = line.len() - line.trim_start_matches(' ').len();
    // Splitting on a single space keeps the empty pieces a double space leaves
    // behind, so the gap between a field and what is said about it survives the
    // fold.
    let words: Vec<&str> = line.trim_start_matches(' ').split(' ').collect();
    // How deep in brackets each word starts. A fold is taken as shallow as it
    // can be, so a long expression breaks between its own terms rather than in
    // the middle of one.
    let mut depth = vec![0i32; words.len()];
    let mut d = 0;
    for (i, w) in words.iter().enumerate() {
        depth[i] = d;
        for c in w.chars() {
            match c {
                '(' | '[' | '{' => d += 1,
                ')' | ']' | '}' => d -= 1,
                _ => {}
            }
        }
    }
    let mut start = 0;
    let mut first = true;
    while start < words.len() {
        let lead = if first { indent } else { indent + 4 };
        let mut end = start + 1;
        let mut len = lead + words[start].chars().count();
        while end < words.len() && len + 1 + words[end].chars().count() <= WIDTH {
            len += 1 + words[end].chars().count();
            end += 1;
        }
        if end < words.len() {
            let (mut best, mut shallowest) = (end, i32::MAX);
            for i in start + 1..=end {
                if !words[i].is_empty() && depth[i] <= shallowest {
                    shallowest = depth[i];
                    best = i;
                }
            }
            // A shallow fold is worth having only while it still fills the
            // line. The one place it does not is a field whose whole type is
            // one bracketed term: folding at the only shallow point there
            // would leave a line holding nothing but the field's name.
            let kept: usize = lead + words[start..best].iter().map(|w| w.chars().count() + 1).sum::<usize>();
            if kept * 2 >= WIDTH {
                end = best;
            }
        }
        let mut s = " ".repeat(lead);
        s.push_str(&words[start..end].join(" ").replace(KEEP, " "));
        out.push(s.trim_end().to_string());
        start = end;
        first = false;
        while start < words.len() && words[start].is_empty() {
            start += 1;
        }
    }
}

fn pad(ind: usize) -> String {
    "  ".repeat(ind)
}

/// One type on its own, written the way [`render`] writes it inside a template.
///
/// The diagram tells two type definitions apart by what they say rather than by
/// where they are, and this is what they say: two structures that print
/// identically are one type drawn once, and an ELF's little-endian and
/// big-endian section headers print differently (`u32 le` against `u32 be`) and
/// stay two. Reusing the renderer rather than writing a second one is the whole
/// point: a distinction the IR text draws is a distinction the diagram draws,
/// and neither can drift from the other.
///
/// Unwrapped and unfolded: no line is broken to a width, since nothing reads
/// this and a fold would only make two spellings of one type.
///
/// One part is written differently: an enumeration is its name and a hash of
/// its values, not the values themselves (see [`enum_cases`]). Two
/// enumerations that [`render`] writes differently get different hashes,
/// barring a 64-bit collision, so the key still tells apart every two types
/// the template text tells apart. The i.MX RT template names about 800
/// registers in one enumeration. Writing them all out put 40 KB into the key
/// of every structure that holds a DCD address, and made the diagram three
/// times slower to build.
pub(crate) fn ty_text(ty: &Ty) -> String {
    let _keyed = WritingKey::start();
    let mut out = Vec::new();
    write_ty(&mut out, 0, "", ty, "");
    out.join("\n").replace(KEEP, " ")
}

thread_local! {
    /// True while [`ty_text`] is writing a key, so that [`enum_cases`] writes a
    /// hash instead of every value. A flag, not an argument: `enum_cases` is
    /// the only function that reads it, and an argument would have to pass
    /// through every writer in this file to reach it.
    static WRITING_KEY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Sets [`WRITING_KEY`] for as long as it lives, and puts back what was there
/// when it is dropped, a panic included.
struct WritingKey(bool);

impl WritingKey {
    fn start() -> WritingKey {
        WritingKey(WRITING_KEY.with(|k| k.replace(true)))
    }
}

impl Drop for WritingKey {
    fn drop(&mut self) {
        WRITING_KEY.with(|k| k.set(self.0));
    }
}

/// Write `ty` starting with `head` on its first line and ending with `tail` on
/// its last, at `ind` levels of indentation.
///
/// Wrappers push their word onto `head` and recurse, so `sized(length) switch
/// type {` is one line rather than three, and a structure several wrappers deep
/// still opens its brace at the end of the field's own line.
fn write_ty(out: &mut Vec<String>, ind: usize, head: &str, ty: &Ty, tail: &str) {
    if let Some(head) = wrapper(head, ty) {
        return write_ty(out, ind, &head.0, head.1, tail);
    }
    match ty {
        // Postfix: a list is its element type and how many of them.
        Ty::Array { elem, count } => {
            // An element of more than one word is bracketed first, so that the
            // count cannot read as an index into the last of them. See
            // [`brackets`].
            let (open, close) = brackets(elem);
            let head = format!("{head}{open}");
            return write_ty(out, ind, &head, elem, &format!("{close}[{}]{tail}", expr(count)));
        }
        Ty::Nullable { inner, unset, name } => {
            return write_ty(out, ind, head, inner, &format!(" unset {}{tail}", unset_text(unset, name)))
        }
        _ => {}
    }
    if let Some(one) = inline(ty) {
        let line = format!("{}{head}{one}{tail}", pad(ind));
        if line.chars().count() <= WIDTH {
            out.push(line);
            return;
        }
    }
    match ty {
        Ty::Struct(def) => write_struct(out, ind, head, def, tail),
        Ty::Switch { on, cases, default } => {
            let cases: Vec<(String, &Ty)> = cases.iter().map(|(k, t)| (tag_lit(*k), t)).collect();
            write_choice(out, ind, head, &format!("switch {}", expr(on)), &cases, default, tail);
        }
        Ty::Match { on, cases, default } => {
            let cases: Vec<(String, &Ty)> = cases.iter().map(|(k, t)| (format!("{k:?}"), t)).collect();
            write_choice(out, ind, head, &format!("match {}", expr(on)), &cases, default, tail);
        }
        // An enumeration over a structure is nothing any format writes, and
        // naming the values of one would say nothing. It is still written out
        // whole rather than summarised: the structure opens its own block and
        // the names follow it.
        Ty::Enum { inner, def } if def.is_hex_number() => match inline(inner) {
            Some(one) => out.push(format!("{}{head}{one} hex{tail}", pad(ind))),
            None => write_ty(out, ind, head, inner, &format!(" hex{tail}")),
        },
        Ty::Enum { inner, def } => {
            let cases = enum_cases(def);
            match inline(inner) {
                Some(one) => write_body(out, ind, &format!("{head}{one} enum {} ", def.name), &cases, tail),
                None => write_ty(out, ind, head, inner, &format!(" enum {} {{{}}}{tail}", def.name, cases.join(", "))),
            }
        }
        Ty::Flags { inner, def } => {
            let cases: Vec<String> = def.bits.iter().map(|(b, n)| format!("bit {b} = {n}")).collect();
            match inline(inner) {
                Some(one) => write_body(out, ind, &format!("{head}{one} flags {} ", def.name), &cases, tail),
                None => write_ty(out, ind, head, inner, &format!(" flags {} {{{}}}{tail}", def.name, cases.join(", "))),
            }
        }
        Ty::Json(shape, Some(s)) => write_json_schema(out, ind, &format!("{head}{} ", json_head(*shape, s)), s, tail),
        // Everything else has an inline form and no way to break it, so it goes
        // out over width rather than mangled.
        other => out.push(format!("{}{head}{}{tail}", pad(ind), inline(other).unwrap_or_default())),
    }
}

/// The wrappers: a word in front, and the type they contain.
///
/// Separate from [`write_ty`] so that the recursion reads as what it is, and so
/// that a new wrapper is one arm here.
fn wrapper<'a>(head: &str, ty: &'a Ty) -> Option<(String, &'a Ty)> {
    let with = |word: String, inner: &'a Ty| Some((format!("{head}{word} "), inner));
    match ty {
        Ty::Sized { size, inner } => with(format!("sized({})", expr(size)), inner),
        Ty::When { cond, inner } => with(optional(cond, inner), inner),
        Ty::SizedBits { bits, inner } => with(format!("sizedbits({})", expr(bits)), inner),
        Ty::At { anchor, at, inner } => with(format!("at({} from {})", expr(at), anchor_text(*anchor)), inner),
        Ty::Origin { inner } => with("origin".to_string(), inner),
        Ty::Decoded { codec, inner } => with(format!("decoded({})", packing(codec)), inner),
        Ty::Repeat { elem, until } => with(format!("repeat({})", until_text(until)), elem),
        Ty::PointerList { offsets, field, anchor, adjust, elem, to_next, skip_missing, skip_zero } => {
            let mut s = format!("pointers(at {} from {}", path_of(offsets, field), anchor_text(*anchor));
            adjustment(&mut s, adjust);
            if *to_next {
                s.push_str(", to the next");
            }
            if *skip_missing {
                s.push_str(", skip missing");
            }
            if *skip_zero {
                s.push_str(", skip zero");
            }
            s.push(')');
            with(s, elem)
        }
        Ty::Chain { first, next, elem, anchor, adjust } => {
            let mut s = format!("chain(first {}, next .{}, from {}", expr(first), next.join("."), anchor_text(*anchor));
            adjustment(&mut s, adjust);
            s.push(')');
            with(s, elem)
        }
        Ty::Gather { from, offset, anchor, adjust, elem, skip_zero } => {
            let walk: String = from.iter().map(step_text).collect::<Vec<_>>().join("");
            let walk = walk.strip_prefix('.').unwrap_or(&walk).to_string();
            let mut s = format!("gather(from {walk}, at {} from {}", expr(offset), anchor_text(*anchor));
            adjustment(&mut s, adjust);
            if *skip_zero {
                s.push_str(", skip zero");
            }
            s.push(')');
            with(s, elem)
        }
        // The walk to the parts, written the way a gather's is, and the two
        // lengths only where the template gives them.
        Ty::Stitched { from, part_len, len, inner, at } => {
            let walk: String = from.iter().map(step_text).collect::<Vec<_>>().join("");
            let walk = walk.strip_prefix('.').unwrap_or(&walk).to_string();
            let mut s = format!("stitched(from {walk}");
            // These two are asked of each part the walk reaches, so the names
            // in them are that part's fields.
            if let Some(e) = at {
                s.push_str(&format!(", at {}", out_of_scope(|| expr(e))));
            }
            if let Some(e) = part_len {
                s.push_str(&format!(", each {}", out_of_scope(|| expr(e))));
            }
            if let Some(e) = len {
                s.push_str(&format!(", total {}", expr(e)));
            }
            s.push(')');
            with(s, inner)
        }
        Ty::Raster { width, height, bits_per_pixel, order, pixel } => with(
            format!("raster({} by {}, {} bits a pixel, {})", expr(width), expr(height), expr(bits_per_pixel), order.as_str()),
            pixel,
        ),
        _ => None,
    }
}

/// When an optional field is there. A computed text that is there whenever it
/// is not empty says `when not empty`, since the condition is its own
/// expression a second time.
fn optional(cond: &Expr, inner: &Ty) -> String {
    match (cond, inner) {
        (Expr::BytesIn(of), Ty::ComputedText(text)) if **of == *text => "optional(when not empty)".to_string(),
        _ => format!("optional(when {})", expr(cond)),
    }
}

/// `field` of `array`'s elements, or the array alone when there is no path.
fn path_of(array: &str, field: &[String]) -> String {
    if field.is_empty() {
        format!("{array}[]")
    } else {
        format!("{array}[].{}", field.join("."))
    }
}

/// How far the offsets are shifted, left off entirely when they are not, and
/// written as a subtraction when it shifts them back.
fn adjustment(s: &mut String, adjust: &Expr) {
    match adjust {
        Expr::Lit(0) => {}
        Expr::Lit(v) if *v < 0 => {
            let _ = write!(s, " - {}", v.unsigned_abs());
        }
        other => {
            let _ = write!(s, " + {}", expr(other));
        }
    }
}

fn write_struct(out: &mut Vec<String>, ind: usize, head: &str, def: &StructDef, tail: &str) {
    // The attributes speak about the whole structure, so every field is in
    // scope for them; a field sees only the fields before it.
    let scope = Scope::enter(def);
    let mut attrs = struct_attrs(def);
    // Last, and one at a time, since a path can go through one named before it.
    for (name, path) in &def.paths {
        attrs.push(format!("where {name} = {}", expr(path)));
        scope.name_path(name, path);
    }
    let open = if attrs.is_empty() {
        format!("{head}{} ", def.name)
    } else {
        format!("{head}{} ({}) ", def.name, attrs.join(", "))
    };
    if def.fields.is_empty() {
        out.push(format!("{}{open}{{}}{tail}", pad(ind)));
        return;
    }
    out.push(format!("{}{open}{{", pad(ind)));
    write_doc(out, ind + 1, def.doc.as_deref());
    for (i, f) in def.fields.iter().enumerate() {
        scope.writing(i);
        write_doc(out, ind + 1, f.doc.as_deref());
        write_field(out, ind + 1, f);
    }
    out.push(format!("{}}}{tail}", pad(ind)));
}

/// Prose about whatever comes next, as a comment line above it.
///
/// Not a clause on the field's own line: a sentence and a notation on one row
/// would be two readings of the same row. A doc written across several lines
/// keeps its lines.
fn write_doc(out: &mut Vec<String>, ind: usize, doc: Option<&str>) {
    let Some(doc) = doc else { return };
    for line in doc.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            out.push(format!("{}//", pad(ind)));
        } else {
            out.push(format!("{}// {line}", pad(ind)));
        }
    }
}

fn struct_attrs(def: &StructDef) -> Vec<String> {
    let mut a = Vec::new();
    if let Some(n) = &def.named_by {
        a.push(format!("named by {n}"));
    }
    if let Some(n) = &def.contents {
        a.push(format!("contents {n}"));
    }
    if let Some(u) = &def.unit {
        a.push(format!("unit {u}"));
    }
    if def.inline {
        a.push("inline".to_string());
    }
    if def.overlap {
        a.push("overlap".to_string());
    }
    if let Some(p) = &def.packed {
        a.push(format!("packed {p}"));
    }
    if !def.machinery.is_empty() {
        a.push(format!("machinery {}", join_names(&def.machinery)));
    }
    if let Some(path) = &def.continued_at {
        a.push(format!("list continued at {}", path.join(".")));
    }
    if !def.shut.is_empty() {
        a.push(format!("shut {}", join_names(&def.shut)));
    }
    if !def.open_anywhere.is_empty() {
        a.push(format!("open anywhere {}", join_names(&def.open_anywhere)));
    }
    if !def.payload.is_empty() {
        a.push(format!("payload {}", join_names(&def.payload)));
    }
    if !def.positions.is_empty() {
        a.push(format!("positions {}", join_names(&def.positions)));
    }
    if !def.line.is_empty() {
        let parts: Vec<String> = def.line.iter().map(line_part).collect();
        a.push(format!("line {}", parts.join(" then ")));
    }
    if let Some(c) = &def.colour {
        let mut said = format!("colour {}", join_names(&c.channels));
        if let Some(alpha) = &c.alpha {
            let _ = write!(said, " alpha {alpha}");
        }
        if let Some(depth) = &c.depth {
            let _ = write!(said, " depth {}", expr(depth));
        }
        a.push(said);
    }
    match &def.encoding {
        Some(EncodingStep::Wrapper { through }) => a.push(format!("encoding wrapper of {through}")),
        Some(EncodingStep::Member { tag, through }) => a.push(format!("encoding member tagged {tag} of {through}")),
        None => {}
    }
    if def.encoding_offsets {
        a.push("encoding offsets".to_string());
    }
    a
}

fn join_names(names: &[Arc<str>]) -> String {
    names.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(" ")
}

/// One field of a structure's one-line reading: which field, how it is worded,
/// and the reading that says nothing and is left off.
fn line_part(p: &LinePart) -> String {
    let mut s = p.field.to_string();
    if let Some(shows) = &p.shows {
        let _ = write!(s, " shown as {shows}");
    }
    if !p.word.is_empty() {
        let _ = write!(s, " worded {:?}", p.word);
    }
    if !p.quiet.is_empty() {
        let _ = write!(s, " except {:?}", p.quiet);
    }
    s
}

/// A choice of types: the cases, then the default under `_`.
///
/// An arm whose type is the same as an arm written out in full above it is
/// written as one line that names that arm by its key: `2 => same as case 1`.
/// So is an arm that is that type with every number wider than a byte set to
/// one byte order, `2 => same as case 1, but big-endian` (see [`in_order`]).
/// Only an arm that takes more than one line is ever pointed at, since a line
/// saying `same as` is no shorter than `2 => u16be`, and an arm is only ever
/// pointed at when it is written out, never when it is itself a `same as`
/// line.
///
/// A diagram key ([`ty_text`]) writes every arm out, so the keys stay what
/// they were.
///
/// Arms that are the same `same as` line are written as one, with their keys
/// in the order the arms are in, where the first of them is:
/// `30, 38, 41 => same as case 29`. Both `switch` and `match` take the first
/// arm whose key is the value, so the order of the arms matters only when a
/// key is there twice. In such a choice only arms next to each other are put
/// on one line. The `_` arm is always last and on its own.
fn write_choice(out: &mut Vec<String>, ind: usize, head: &str, on: &str, cases: &[(String, &Ty)], default: &Ty, tail: &str) {
    out.push(format!("{}{head}{on} {{", pad(ind)));
    let keyed = WRITING_KEY.with(|k| k.get());
    let mut written: Vec<Written> = Vec::new();
    // Each arm's key, and either the lines it is written as or the `same as`
    // it is.
    let mut arms: Vec<(&str, Result<Vec<String>, String>)> = Vec::new();
    for (key, ty) in cases.iter().map(|(k, t)| (k.as_str(), *t)).chain(std::iter::once(("_", default))) {
        if !keyed {
            if let Some(same) = same_as(&mut written, ty) {
                arms.push((key, Err(same)));
                continue;
            }
        }
        let mut lines = Vec::new();
        write_ty(&mut lines, ind + 1, &format!("{key} => "), ty, "");
        if lines.len() > 1 {
            written.push(Written { key: key.to_string(), ty, big: None, little: None });
        }
        arms.push((key, Ok(lines)));
    }
    let unique = {
        let mut keys: Vec<&str> = cases.iter().map(|(k, _)| k.as_str()).collect();
        keys.sort_unstable();
        keys.windows(2).all(|w| w[0] != w[1])
    };
    // The `_` arm is the last one and is never put with others.
    let cases_end = arms.len() - 1;
    let mut done = vec![false; arms.len()];
    for i in 0..arms.len() {
        if done[i] {
            continue;
        }
        match &arms[i].1 {
            Ok(lines) => out.extend(lines.iter().cloned()),
            Err(same) => {
                let mut keys = vec![arms[i].0];
                if i < cases_end {
                    for j in i + 1..cases_end {
                        if done[j] {
                            continue;
                        }
                        if arms[j].1.as_ref().err() == Some(same) {
                            keys.push(arms[j].0);
                            done[j] = true;
                        } else if !unique {
                            break;
                        }
                    }
                }
                write_keys(out, ind + 1, &keys, &format!(" => {same}"));
            }
        }
    }
    out.push(format!("{}}}{tail}", pad(ind)));
}

/// Keys with commas between them and then `tail`, folded between keys the way
/// [`wrap_line`] folds any line, four spaces further in. `tail` stays whole on
/// the last line, so `=> same as case 128` is never broken.
fn write_keys(out: &mut Vec<String>, ind: usize, keys: &[&str], tail: &str) {
    let mut line = pad(ind);
    let mut empty = true;
    for (n, key) in keys.iter().enumerate() {
        let piece = if n + 1 == keys.len() { format!("{key}{tail}") } else { format!("{key},") };
        if !empty && line.chars().count() + 1 + piece.chars().count() > WIDTH {
            out.push(std::mem::replace(&mut line, format!("{}    ", pad(ind))));
            empty = true;
        }
        if !empty {
            line.push(' ');
        }
        line.push_str(&piece);
        empty = false;
    }
    out.push(line);
}

/// An arm of a choice that was written out in full, and its [`Shape`] as it is
/// and in each byte order, worked out the first time a later arm is compared
/// with it. The outer `None` is not worked out yet; the inner one is a type
/// whose byte order cannot be set.
struct Written<'a> {
    key: String,
    ty: &'a Ty,
    big: Option<Option<Shape>>,
    little: Option<Option<Shape>>,
}

/// What a later arm is written as when it repeats an arm in `written`: the
/// same type first, then the same type in the other byte order.
fn same_as(written: &mut [Written], ty: &Ty) -> Option<String> {
    if let Some(w) = written.iter().find(|w| w.ty == ty) {
        return Some(format!("same as case {}", w.key));
    }
    let this = shape(ty, None)?;
    PAIRING.with(|p| {
        let p = p.borrow();
        let empty = Pairing::default();
        let p = p.as_deref().unwrap_or(&empty);
        for w in written.iter_mut() {
            let big = w.big.get_or_insert_with(|| shape(w.ty, Some(Endian::Big)));
            if big.as_ref().is_some_and(|s| p.same(s, &this, Endian::Big)) {
                return Some(format!("same as case {}, but big-endian", w.key));
            }
            let little = w.little.get_or_insert_with(|| shape(w.ty, Some(Endian::Little)));
            if little.as_ref().is_some_and(|s| p.same(s, &this, Endian::Little)) {
                return Some(format!("same as case {}, but little-endian", w.key));
            }
        }
        None
    })
}

/// A type with every number wider than a byte set to one byte order, or left
/// as it is, and with every named type it uses taken out and listed in the
/// order they are met. Two shapes whose `ty` is equal are the same type apart
/// from the names in their lists.
///
/// "A number" is every place the notation writes `le` or `be` on something
/// wider than a byte: a field's integer, float or fixed-point type, `utf16`,
/// and a `peek` in any expression. One byte or less is left as it is, and two
/// arms that differ there are not the same: `le` and `be` on a field that
/// narrow say which end of the byte it is taken from, which is not byte
/// order.
///
/// Compared with `==`, which is the IR's own structure: no text is compared.
struct Shape {
    ty: Ty,
    names: Vec<Arc<str>>,
}

/// `ty` as a [`Shape`], in byte order `e` or as it is. None when `ty` holds a
/// number that `but big-endian` could not speak for: a type the file
/// describes, or an integer as wide as an expression says, which may be a
/// byte or less.
fn shape(ty: &Ty, e: Option<Endian>) -> Option<Shape> {
    let mut out = ty.clone();
    let mut names = Vec::new();
    order_ty(&mut out, e, &mut names).then_some(Shape { ty: out, names })
}

/// The named types that are byte-order counterparts of each other, and what
/// each named type that repeats another is written as. Worked out once for a
/// whole template by [`Pairing::of`].
#[derive(Default)]
struct Pairing {
    /// A named type's counterpart in big-endian, and in little-endian.
    big: HashMap<Arc<str>, Arc<str>>,
    little: HashMap<Arc<str>, Arc<str>>,
    /// The types written as one `same as type` line, and the line after `=`.
    lines: HashMap<Arc<str>, String>,
}

thread_local! {
    /// The pairing of the template [`render`] is writing, so that a choice
    /// deep inside it can tell which named types are counterparts. A
    /// thread-local for the same reason as [`WRITING_KEY`].
    static PAIRING: std::cell::RefCell<Option<std::rc::Rc<Pairing>>> = const { std::cell::RefCell::new(None) };
}

/// Sets [`PAIRING`] for as long as it lives, and puts back what was there.
struct UsingPairing(Option<std::rc::Rc<Pairing>>);

impl UsingPairing {
    fn start(p: Pairing) -> UsingPairing {
        UsingPairing(PAIRING.with(|cell| cell.replace(Some(std::rc::Rc::new(p)))))
    }
}

impl Drop for UsingPairing {
    fn drop(&mut self) {
        PAIRING.with(|cell| *cell.borrow_mut() = self.0.take());
    }
}

/// What [`render`] knows about the template it is writing that a line deep
/// inside it needs: the template's name, for the clause of a field that holds
/// a whole file (see [`held_text`]), and which named types are enumerations,
/// for a comparison on a field of one of them (see [`enum_test`]).
struct Rendering {
    template: String,
    enums: HashMap<String, Arc<EnumDef>>,
}

impl Rendering {
    fn of(t: &Template) -> Rendering {
        // A named type that is another name for a named enumeration is that
        // enumeration too. The steps are bounded, so a loop of names ends.
        fn enum_named<'a>(types: &'a HashMap<String, Ty>, mut name: &'a str) -> Option<Arc<EnumDef>> {
            for _ in 0..8 {
                match types.get(name)? {
                    Ty::Enum { def, .. } => return Some(def.clone()),
                    Ty::Named(next) => name = next,
                    _ => return None,
                }
            }
            None
        }
        let enums = t.types.keys().filter_map(|n| Some((n.clone(), enum_named(&t.types, n)?))).collect();
        Rendering { template: t.name.clone(), enums }
    }
}

/// The fields of one structure being written, each with the enumeration its
/// type is, if it is one, and how many of them a field reference can reach.
struct Frame {
    fields: Vec<(Arc<str>, Option<Arc<EnumDef>>)>,
    upto: usize,
    /// The structure's names for long paths. See [`path_name`].
    paths: Vec<(Arc<str>, Expr)>,
}

thread_local! {
    /// The template [`render`] is writing. A thread-local for the same reason
    /// as [`WRITING_KEY`].
    static RENDERING: std::cell::RefCell<Option<std::rc::Rc<Rendering>>> = const { std::cell::RefCell::new(None) };
    /// The structures whose fields are being written, outermost first, so
    /// that an expression can find the field a name refers to.
    static SCOPE: std::cell::RefCell<Vec<Frame>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Sets [`RENDERING`] and starts [`SCOPE`] empty for as long as it lives, and
/// puts back both when it is dropped.
struct UsingRendering(Option<std::rc::Rc<Rendering>>, Vec<Frame>);

impl UsingRendering {
    fn start(t: &Template) -> UsingRendering {
        let was = RENDERING.with(|cell| cell.replace(Some(std::rc::Rc::new(Rendering::of(t)))));
        UsingRendering(was, SCOPE.with(|s| std::mem::take(&mut *s.borrow_mut())))
    }
}

impl Drop for UsingRendering {
    fn drop(&mut self) {
        RENDERING.with(|cell| *cell.borrow_mut() = self.0.take());
        SCOPE.with(|s| *s.borrow_mut() = std::mem::take(&mut self.1));
    }
}

/// One structure on [`SCOPE`] for as long as it lives.
struct Scope;

impl Scope {
    fn enter(def: &StructDef) -> Scope {
        let fields = def.fields.iter().map(|f| (f.name.clone(), enum_of(&f.ty))).collect();
        SCOPE.with(|s| s.borrow_mut().push(Frame { fields, upto: def.fields.len(), paths: Vec::new() }));
        Scope
    }

    /// What is written from here on has `name` wherever it goes through `path`.
    fn name_path(&self, name: &Arc<str>, path: &Expr) {
        SCOPE.with(|s| {
            if let Some(top) = s.borrow_mut().last_mut() {
                top.paths.push((name.clone(), path.clone()));
            }
        });
    }

    /// Field `i` is being written, so the fields before it are the ones its
    /// expressions can name.
    fn writing(&self, i: usize) {
        SCOPE.with(|s| {
            if let Some(top) = s.borrow_mut().last_mut() {
                top.upto = i;
            }
        });
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        SCOPE.with(|s| s.borrow_mut().pop());
    }
}

/// The name the structure being written gives the path `e`, if it gives it one.
/// Only the innermost structure's names, since the same path written in another
/// structure can start from another field.
#[inline(never)]
fn path_name(e: &Expr) -> Option<String> {
    SCOPE.with(|s| s.borrow().last()?.paths.iter().find(|(_, path)| path == e).map(|(name, _)| name.to_string()))
}

/// `f` with nothing in [`SCOPE`], for an expression that is asked somewhere
/// other than where it is written.
fn out_of_scope<T>(f: impl FnOnce() -> T) -> T {
    let was = SCOPE.with(|s| std::mem::take(&mut *s.borrow_mut()));
    let out = f();
    SCOPE.with(|s| *s.borrow_mut() = was);
    out
}

/// The enumeration a field of type `ty` is, written inline or named, and
/// whether or not the field is optional or has a value that means unset.
fn enum_of(ty: &Ty) -> Option<Arc<EnumDef>> {
    match ty {
        Ty::Enum { def, .. } => Some(def.clone()),
        Ty::Named(n) => RENDERING.with(|r| r.borrow().as_ref()?.enums.get(&**n).cloned()),
        Ty::When { inner, .. } | Ty::Nullable { inner, .. } => enum_of(inner),
        _ => None,
    }
}

/// The enumeration the field called `name` is, looked up the way the
/// evaluator finds a field: among the fields before the one being written in
/// the innermost structure that has one of that name, and then outwards.
/// Nothing when that field is not an enumeration, or no structure in scope
/// has it.
fn scoped_enum(name: &str) -> Option<Arc<EnumDef>> {
    SCOPE.with(|s| {
        let s = s.borrow();
        let (_, def) = s.iter().rev().find_map(|f| f.fields[..f.upto].iter().find(|(n, _)| &**n == name))?;
        def.clone()
    })
}

fn order_word(e: Endian) -> &'static str {
    match e {
        Endian::Big => "big",
        Endian::Little => "little",
    }
}

impl Pairing {
    fn map(&self, e: Endian) -> &HashMap<Arc<str>, Arc<str>> {
        match e {
            Endian::Big => &self.big,
            Endian::Little => &self.little,
        }
    }

    /// Whether `b` is `a` in byte order `e`: `a` is already a shape in that
    /// order, so what is left is the names. Each name `a` uses is replaced by
    /// its counterpart in `e` when it has one and is kept when it has none,
    /// and the names that come out have to be `b`'s, one to one.
    fn same(&self, a: &Shape, b: &Shape, e: Endian) -> bool {
        a.ty == b.ty && names_pair(&a.names, &b.names, self.map(e))
    }

    /// Every named type that is the same as another, and every named type
    /// that is another in one byte order: that one's counterpart in that
    /// order.
    ///
    /// Of two types that are the same, the one the root reaches first is
    /// written out in full and the other is one line naming it. Of a type and
    /// its counterpart, the type is written out and the counterpart is the
    /// line, the one the root reaches first being the type when either could
    /// be. A type that uses named types has a counterpart only when each named
    /// type it uses goes to its own counterpart, or stays as it is when it has
    /// none. Every pair is taken to hold while that is checked, and a pair that
    /// fails is taken out until none fails, so a type that uses itself can
    /// have a counterpart. A type in two pairs is in none, and a type that
    /// fits on one line is written out, since a `same as type` line would be
    /// no shorter.
    fn of(t: &Template) -> Pairing {
        let types: Vec<(Arc<str>, &Ty)> = reach_order(t).into_iter().map(|n| (n.clone(), &t.types[&*n])).collect();
        let short = |name: &str, ty: &Ty| inline(ty).is_some_and(|one| format!("type {name} = {one}").chars().count() <= WIDTH);
        let mut lines: HashMap<Arc<str>, String> = HashMap::new();
        // Copies first: a type equal to one the root reaches before it.
        let mut full: Vec<usize> = Vec::new();
        for (i, (name, ty)) in types.iter().enumerate() {
            match full.iter().find(|&&f| types[f].1 == *ty) {
                Some(&f) if !short(name, ty) => {
                    lines.insert(name.clone(), format!("same as type {}", types[f].0));
                }
                _ => full.push(i),
            }
        }
        // A type something else copies stays out of pairs, so that a `same
        // as` line never names another `same as` line.
        let copied: Vec<&str> = lines.values().map(|l| l.trim_start_matches("same as type ")).collect();
        let free: Vec<usize> = full.into_iter().filter(|&i| !short(&types[i].0, types[i].1) && !copied.contains(&&*types[i].0)).collect();
        let shapes: HashMap<usize, [Option<Shape>; 3]> = free
            .iter()
            .map(|&i| (i, [shape(types[i].1, None), shape(types[i].1, Some(Endian::Big)), shape(types[i].1, Some(Endian::Little))]))
            .collect();
        let of = |i: usize, e: Option<Endian>| -> Option<&Shape> {
            let k = match e {
                None => 0,
                Some(Endian::Big) => 1,
                Some(Endian::Little) => 2,
            };
            shapes[&i][k].as_ref()
        };
        // Pairs `(a, b, e)`: b is a in byte order e, so b is the line and a
        // is written out. The one reached first is written out where that
        // reads, and the other one where only that reads.
        let mut pairs: Vec<(usize, usize, Endian)> = Vec::new();
        let same_shape = |a: usize, b: usize, e: Endian| of(a, Some(e)).zip(of(b, None)).is_some_and(|(s, n)| s.ty == n.ty);
        for (x, &a) in free.iter().enumerate() {
            for &b in &free[x + 1..] {
                let found = [(a, b), (b, a)]
                    .into_iter()
                    .flat_map(|(a, b)| [Endian::Big, Endian::Little].map(|e| (a, b, e)))
                    .find(|&(a, b, e)| same_shape(a, b, e));
                pairs.extend(found);
            }
        }
        // Take out pairs that do not hold until none is taken out.
        let mut p = Pairing::default();
        loop {
            p.big.clear();
            p.little.clear();
            let mut count: HashMap<usize, usize> = HashMap::new();
            for &(a, b, _) in &pairs {
                *count.entry(a).or_default() += 1;
                *count.entry(b).or_default() += 1;
            }
            for &(a, b, e) in &pairs {
                let map = match e {
                    Endian::Big => &mut p.big,
                    Endian::Little => &mut p.little,
                };
                map.insert(types[a].0.clone(), types[b].0.clone());
            }
            let before = pairs.len();
            pairs.retain(|&(a, b, e)| {
                count[&a] == 1 && count[&b] == 1 && of(a, Some(e)).zip(of(b, None)).is_some_and(|(s, n)| names_pair(&s.names, &n.names, p.map(e)))
            });
            if pairs.len() == before {
                break;
            }
        }
        for &(a, b, e) in &pairs {
            lines.insert(types[b].0.clone(), format!("same as type {}, but {}-endian", types[a].0, order_word(e)));
        }
        p.lines = lines;
        p
    }
}

/// Whether the names `from` lists become the names `to` lists when each is
/// replaced by its counterpart in `counterpart`, or kept when it has none, and
/// whether that takes each name to one name and no two names to the same one.
fn names_pair(from: &[Arc<str>], to: &[Arc<str>], counterpart: &HashMap<Arc<str>, Arc<str>>) -> bool {
    if from.len() != to.len() {
        return false;
    }
    let mut forth: HashMap<&str, &str> = HashMap::new();
    let mut back: HashMap<&str, &str> = HashMap::new();
    for (a, b) in from.iter().zip(to) {
        if counterpart.get(a).unwrap_or(a) != b {
            return false;
        }
        if *forth.entry(&**a).or_insert(&**b) != &**b || *back.entry(&**b).or_insert(&**a) != &**a {
            return false;
        }
    }
    true
}

/// Every named type, in the order the root reaches them: the first name met
/// in the root, then the names that type uses, and so on, depth first. Types
/// nothing reaches come after, in alphabetical order.
fn reach_order(t: &Template) -> Vec<Arc<str>> {
    fn visit(t: &Template, ty: &Ty, seen: &mut Vec<Arc<str>>) {
        let mut names = Vec::new();
        order_ty(&mut ty.clone(), None, &mut names);
        for n in names {
            if !seen.contains(&n) {
                if let Some(next) = t.types.get(&*n) {
                    seen.push(n.clone());
                    visit(t, next, seen);
                }
            }
        }
    }
    let mut seen = Vec::new();
    visit(t, &t.root, &mut seen);
    let mut rest: Vec<&String> = t.types.keys().filter(|k| !seen.iter().any(|s| &**s == k.as_str())).collect();
    rest.sort();
    seen.extend(rest.into_iter().map(|k| Arc::from(k.as_str())));
    seen
}

/// Set a number wider than a byte to `e`, when there is an `e`.
fn set(endian: &mut Endian, e: Option<Endian>) {
    if let Some(e) = e {
        *endian = e;
    }
}

/// Set every number wider than a byte in `ty` to `e`, and take out every
/// named type, listing it in `names`. False when `ty` holds something
/// [`shape`] refuses.
///
/// Every arm is listed, with no catch-all, so that a type added to the IR has
/// to say here whether it carries a byte order.
fn order_ty(ty: &mut Ty, e: Option<Endian>, names: &mut Vec<Arc<str>>) -> bool {
    let wide = |bits: u32, endian: &mut Endian| {
        if bits > 8 {
            set(endian, e);
        }
    };
    match ty {
        Ty::UInt { bits, endian } | Ty::Int { bits, endian } | Ty::SignMagnitude { bits, endian } => wide(*bits, endian),
        Ty::Fixed { bits, endian, .. } => wide(*bits, endian),
        Ty::F16(endian) | Ty::BF16(endian) | Ty::F32(endian) | Ty::F64(endian) | Ty::F80(endian) | Ty::IbmF32(endian) => {
            set(endian, e)
        }
        Ty::UIntExpr { .. } | Ty::Schema { .. } => return false,
        Ty::Named(n) => names.push(std::mem::replace(n, Arc::from(""))),
        Ty::Nullable { inner, .. }
        | Ty::Origin { inner }
        | Ty::Enum { inner, .. }
        | Ty::Flags { inner, .. } => return order_ty(inner, e, names),
        // What a JSON string is read as has numbers in it like any field.
        Ty::Json(_, Some(s)) => return order_schema(Arc::make_mut(s), e, names),
        Ty::F8 { .. }
        | Ty::Leb128 { .. }
        | Ty::Zigzag
        | Ty::EbmlVint { .. }
        | Ty::Vlq
        | Ty::Magic(_)
        | Ty::SqliteVarint
        | Ty::SevenZipNumber
        | Ty::Json(..)
        | Ty::Pickle(_)
        | Ty::Insn { .. }
        | Ty::Traced { .. }
        | Ty::CodeBits { .. } => {}
        Ty::Computed(x) | Ty::ComputedText(x) | Ty::ComputedReal(x) | Ty::Bytes(x) => order_expr(x, e),
        Ty::Str { len, enc } => {
            order_strlen(len, e);
            order_encoding(enc, e);
        }
        Ty::TextInt { len, .. } => order_strlen(len, e),
        Ty::Struct(def) => {
            let def = Arc::make_mut(def);
            for (_, path) in &mut def.paths {
                order_expr(path, e);
            }
            if let Some(c) = &mut def.colour {
                if let Some(d) = &mut c.depth {
                    order_expr(d, e);
                }
            }
            // Every field is walked even after one is refused, so that the
            // names list is whole.
            let mut ok = true;
            for f in &mut def.fields {
                ok &= order_field(f, e, names);
            }
            return ok;
        }
        Ty::Array { elem, count } => {
            order_expr(count, e);
            return order_ty(elem, e, names);
        }
        Ty::Repeat { elem, until } => {
            match until {
                Until::Cond(x) | Until::While(x) => order_expr(x, e),
                Until::End | Until::FieldBytes { .. } | Until::FieldValue { .. } => {}
            }
            return order_ty(elem, e, names);
        }
        Ty::PointerList { adjust, elem, .. } => {
            order_expr(adjust, e);
            return order_ty(elem, e, names);
        }
        Ty::Chain { first, adjust, elem, .. } => {
            order_expr(first, e);
            order_expr(adjust, e);
            return order_ty(elem, e, names);
        }
        Ty::Gather { from, offset, adjust, elem, .. } => {
            order_steps(from, e);
            order_expr(offset, e);
            order_expr(adjust, e);
            return order_ty(elem, e, names);
        }
        Ty::Stitched { from, part_len, len, inner, at } => {
            order_steps(from, e);
            for x in [part_len, len, at].into_iter().flatten() {
                order_expr(x, e);
            }
            return order_ty(inner, e, names);
        }
        Ty::At { at: x, inner, .. }
        | Ty::Sized { size: x, inner }
        | Ty::SizedBits { bits: x, inner }
        | Ty::When { cond: x, inner } => {
            order_expr(x, e);
            return order_ty(inner, e, names);
        }
        Ty::Switch { on, cases, default } => {
            order_expr(on, e);
            let mut list = cases.to_vec();
            let mut ok = true;
            for (_, t) in &mut list {
                ok &= order_ty(t, e, names);
            }
            *cases = list.into();
            return order_ty(Arc::make_mut(default), e, names) && ok;
        }
        Ty::Match { on, cases, default } => {
            order_expr(on, e);
            let mut list = cases.to_vec();
            let mut ok = true;
            for (_, t) in &mut list {
                ok &= order_ty(t, e, names);
            }
            *cases = list.into();
            return order_ty(Arc::make_mut(default), e, names) && ok;
        }
        Ty::Decoded { codec, inner } => {
            match codec {
                Packing::Fixed(_) => {}
                Packing::Lzma1 { props, dict_size, unpacked } => {
                    order_expr(props, e);
                    order_expr(dict_size, e);
                    if let Some(u) = unpacked {
                        order_expr(u, e);
                    }
                }
                Packing::Rar5 { dictionary, unpacked } => {
                    order_expr(dictionary, e);
                    order_expr(unpacked, e);
                }
                Packing::PngScanlines(h) => {
                    let h = Arc::make_mut(h);
                    for x in [&mut h.width, &mut h.height, &mut h.bit_depth, &mut h.color_type, &mut h.interlace] {
                        order_expr(x, e);
                    }
                }
                Packing::JpegScan { segments } => order_expr(segments, e),
            }
            return order_ty(inner, e, names);
        }
        Ty::Raster { width, height, bits_per_pixel, pixel, .. } => {
            for x in [width, height, bits_per_pixel] {
                order_expr(x, e);
            }
            return order_ty(pixel, e, names);
        }
    }
    true
}

/// A field's type and every expression the template hangs off the field.
fn order_field(f: &mut Field, e: Option<Endian>, names: &mut Vec<Arc<str>>) -> bool {
    for x in [&mut f.name_from, &mut f.elem_name_from].into_iter().flatten() {
        order_expr(x, e);
    }
    if let Some(h) = f.holds.as_mut() {
        let h = Arc::make_mut(h);
        for x in [&mut h.from, &mut h.when].into_iter().flatten() {
            order_expr(x, e);
        }
    }
    for c in f.checks.iter_mut().chain(f.elem_check.as_mut()) {
        order_check(c, e);
    }
    if let Some(s) = &mut f.same_as {
        let s = Arc::make_mut(s);
        order_expr(&mut s.field, e);
        if let Some(u) = &mut s.unless_empty {
            order_expr(&mut u.field, e);
        }
    }
    if let Some(v) = &mut f.valid {
        match Arc::make_mut(v) {
            Valid::Eq(x) | Valid::Min(x) | Valid::Max(x) | Valid::Expr { expr: x, .. } => order_expr(x, e),
            Valid::Range { min, max } => {
                order_expr(min, e);
                order_expr(max, e);
            }
            Valid::AnyOf(items) => items.iter_mut().for_each(|x| order_expr(x, e)),
            Valid::InEnum | Valid::Finite => {}
        }
    }
    if let Some(t) = &mut f.table {
        let t = Arc::make_mut(t);
        for x in [&mut t.columns, &mut t.rate].into_iter().flatten() {
            order_expr(x, e);
        }
        if let Some(g) = &mut t.groups {
            order_expr(&mut g.count, e);
            if let Some(n) = &mut g.names {
                order_expr(&mut n.text, e);
            }
        }
        for fact in &mut t.facts {
            order_expr(&mut fact.value, e);
            if let Some(x) = &mut fact.text {
                order_expr(x, e);
            }
            if let Some(FactUnit::Bracketed(x)) = &mut fact.unit {
                order_expr(x, e);
            }
        }
    }
    order_ty(&mut f.ty, e, names)
}

fn order_check(c: &mut Check, e: Option<Endian>) {
    if let Some(w) = &mut c.when {
        order_expr(w, e);
    }
    let named = |n: &mut Named| {
        if let Named::Elem { index, .. } = n {
            order_expr(index, e);
        }
    };
    match &mut c.over {
        Covers::Field { name } => named(name),
        Covers::Unpacked { name, len } => {
            named(name);
            if let Some(l) = len {
                order_expr(l, e);
            }
        }
        Covers::UnpackedMember { name, packed } => {
            named(name);
            named(packed);
        }
        Covers::Run { at, len } => {
            order_expr(at, e);
            order_expr(len, e);
        }
        Covers::UpToHere => {}
    }
}

fn order_strlen(l: &mut StrLen, e: Option<Endian>) {
    match l {
        StrLen::Fixed(x) | StrLen::Padded { size: x, .. } => order_expr(x, e),
        StrLen::Scan { .. } | StrLen::Terminated { .. } => {}
    }
}

fn order_encoding(enc: &mut Encoding, e: Option<Endian>) {
    match enc {
        Encoding::Utf16(endian) => set(endian, e),
        Encoding::Bom { fallback } => order_encoding(fallback, e),
        Encoding::Utf8
        | Encoding::Ascii
        | Encoding::Latin1
        | Encoding::Cp437
        | Encoding::Cp437Screen
        | Encoding::Unknown
        | Encoding::P8scii
        | Encoding::Ebcdic => {}
    }
}

fn order_steps(steps: &mut Arc<[Step]>, e: Option<Endian>) {
    let mut list = steps.to_vec();
    for s in &mut list {
        if let Step::Tagged { tag, .. } = s {
            order_tag(tag, e);
        }
    }
    *steps = list.into();
}

fn order_tag(t: &mut Tag, e: Option<Endian>) {
    match t {
        Tag::Computed(x) | Tag::ComputedText(x) => order_expr(Arc::make_mut(x), e),
        Tag::Int(_) | Tag::Bytes(_) | Tag::Text(_) | Tag::TextAnyCase(_) => {}
    }
}

/// Every `peek` wider than a byte in `x` set to `e`. Every arm is listed, as
/// in [`order_ty`].
fn order_expr(x: &mut Expr, e: Option<Endian>) {
    match x {
        Expr::Peek { bits, endian } => {
            if *bits > 8 {
                set(endian, e);
            }
        }
        Expr::PeekAt { skip: a, bits, endian } | Expr::PeekIn { at: a, bits, endian } => {
            if *bits > 8 {
                set(endian, e);
            }
            order_expr(a, e);
        }
        Expr::Lit(_)
        | Expr::Ref(_)
        | Expr::JsonKey(_)
        | Expr::Remaining
        | Expr::SizeOf(_)
        | Expr::BitsOf(_)
        | Expr::Idx
        | Expr::This
        | Expr::Pos
        | Expr::WindowSize
        | Expr::SpacePos
        | Expr::SpaceSize
        | Expr::LenOf(_)
        | Expr::ProductOf(_)
        | Expr::SumOf(_)
        | Expr::MaxOf(_)
        | Expr::PopCount(_)
        | Expr::Deduced(_)
        | Expr::ToMarker { .. }
        | Expr::Find { .. }
        | Expr::Run { .. }
        | Expr::StreamLen(_)
        | Expr::Prev(_)
        | Expr::Sibling(_)
        | Expr::Within(_)
        | Expr::Real(_) => {}
        Expr::StartOf(a)
        | Expr::BytesIn(a)
        | Expr::Placer(a)
        | Expr::Not(a)
        | Expr::BitNot(a)
        | Expr::Log2(a)
        | Expr::RealText(a)
        | Expr::Lower(a)
        | Expr::Prefixed { text: a, .. }
        | Expr::Join { list: a, .. }
        | Expr::Pow2(a)
        | Expr::Pow10(a)
        | Expr::Trunc(a)
        | Expr::Bit(a, _)
        | Expr::PadTo { n: a, .. }
        | Expr::Words { value: a, .. }
        | Expr::BytesEq { field: a, .. }
        | Expr::Elem { index: a, .. }
        | Expr::ElemWithin { index: a, .. }
        | Expr::JsonMember { key: a, .. }
        | Expr::Product { index: a, .. }
        | Expr::EntryOf { name: a, .. } => order_expr(a, e),
        Expr::Tagged(t) => {
            let t = Arc::make_mut(t);
            if let Some(a) = &mut t.array {
                order_expr(a, e);
            }
            order_tag(&mut t.tag, e);
        }
        Expr::FindText(f) => order_expr(&mut Arc::make_mut(f).text, e),
        Expr::Readable { at: a, len: b }
        | Expr::Or(a, b)
        | Expr::Add(a, b)
        | Expr::Sub(a, b)
        | Expr::Mul(a, b)
        | Expr::Div(a, b)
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
        | Expr::Max(a, b)
        | Expr::DivCeil(a, b) => {
            order_expr(a, e);
            order_expr(b, e);
        }
        Expr::Cond { when, then, otherwise } => {
            order_expr(when, e);
            order_expr(then, e);
            order_expr(otherwise, e);
        }
    }
}

/// A braced body of short items, greedily filled across lines.
fn write_body(out: &mut Vec<String>, ind: usize, head: &str, items: &[String], tail: &str) {
    out.push(format!("{}{head}{{", pad(ind)));
    let inner = pad(ind + 1);
    let mut line = String::new();
    for (i, item) in items.iter().enumerate() {
        let last = i + 1 == items.len();
        let piece = if last { item.clone() } else { format!("{item}, ") };
        if !line.is_empty() && inner.len() + line.chars().count() + piece.chars().count() > WIDTH {
            out.push(format!("{inner}{}", line.trim_end()));
            line = String::new();
        }
        line.push_str(&piece);
    }
    if !line.is_empty() {
        out.push(format!("{inner}{}", line.trim_end()));
    }
    out.push(format!("{}}}{tail}", pad(ind)));
}

/// A field: its name, its type, and everything the template says about it on
/// top of its type. The extras fill out the field's own line and spill onto
/// continuation lines when there is no room.
///
/// An extra in several pieces is written whole where it fits. Where it does
/// not fit even on a line of its own, its lines are filled with whole pieces,
/// and each line after the first starts four spaces further in, so a long
/// clause breaks between its parts rather than wherever the width runs out.
fn write_field(out: &mut Vec<String>, ind: usize, f: &Field) {
    write_ty(out, ind, &format!("{}: ", f.name), &f.ty, "");
    let mut extras: Vec<Vec<String>> = field_extras(f).into_iter().map(|e| vec![e]).collect();
    if let Some(h) = &f.holds {
        extras.push(held_text(h));
    }
    if extras.is_empty() {
        return;
    }
    let cont = format!("{}    ", pad(ind));
    let mut line = out.pop().unwrap_or_default();
    for pieces in extras {
        let extra = pieces.join(" ");
        // Two spaces, so that what a field *is* and what is said about it do
        // not read as one clause.
        if line.chars().count() + 2 + extra.chars().count() <= WIDTH {
            line.push_str("  ");
            line.push_str(&extra);
            continue;
        }
        out.push(line);
        if cont.len() + extra.chars().count() <= WIDTH {
            line = format!("{cont}{extra}");
            continue;
        }
        line = format!("{cont}{}", pieces[0]);
        for piece in &pieces[1..] {
            if line.chars().count() + 1 + piece.chars().count() <= WIDTH {
                line.push(' ');
                line.push_str(piece);
            } else {
                out.push(line);
                line = format!("{cont}    {piece}");
            }
        }
    }
    out.push(line);
}

/// What a template says about a field on top of its type, in a fixed order.
///
/// The `doc` slot being added goes here too, but not as a clause: prose is a
/// `// text` line written above the field, since a sentence and a notation on
/// one line is two readings of the same row.
fn field_extras(f: &Field) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(e) = &f.name_from {
        out.push(format!("name from {}", expr(e)));
    }
    // The two element clauses are asked inside each element, so the names in
    // them are the element's fields.
    if let Some(e) = &f.elem_name_from {
        out.push(format!("element name from {}", out_of_scope(|| expr(e))));
    }
    if f.aside {
        out.push("aside".to_string());
    }
    if f.unfolded {
        out.push("shown field by field".to_string());
    }
    if let Some(t) = &f.time {
        out.push(time_text(t));
    }
    if let Some(v) = &f.valid {
        out.push(valid_text(v));
    }
    if let Some(s) = &f.same_as {
        let mut text = match s.part {
            None => format!("same as {}", expr(&s.field)),
            Some(p) => format!("same as bytes from {} of {} in {}", p.at, p.of, expr(&s.field)),
        };
        if let Some(u) = &s.usually_set {
            text.push_str(&format!(" usually with {} set", bytes_lit(&u.bits)));
        }
        if let Some(u) = &s.unless_empty {
            text.push_str(&format!(" unless {} is empty", expr(&u.field)));
        }
        out.push(text);
    }
    for c in &f.checks {
        out.push(format!("check {}", check_text(c)));
    }
    if let Some(c) = &f.elem_check {
        out.push(format!("element check {}", out_of_scope(|| check_text(c))));
    }
    if let Some(t) = &f.table {
        out.push(table_text(t));
    }
    // Then what the field's embedded file is called, which `write_field`
    // writes itself, since it comes in pieces.
    out
}

/// What a field holding a whole file says that file is called, as
/// `embedded file, filename = ...`. See [`crate::template::HeldName`].
///
/// The value is the name read from the file, the name made from the outer
/// file's name, or the first and then the second:
///
/// * `basename of name`
/// * `basename of name if typeflag in (file, contiguous file), else none`
/// * `the bzip2 file's name with .bz2 removed or .tbz2/.tbz changed to .tar,
///   or none for any other name`
/// * `basename of members[0].name if count of members == 1 and
///   members[0].name != "", else the gzip file's own name with ...`
///
/// `members[0].name != ""` is written here rather than read from the IR: an
/// empty name falling through to the outer file's name is built into the
/// evaluator. "own" is there only when the line also reads a stored name, to
/// tell the two names apart.
///
/// In pieces that start at `else`, `with` and `or none`, where
/// [`write_field`] breaks the clause when it is too long for one line.
fn held_text(h: &HeldName) -> Vec<String> {
    let spell = |e: &Expr, outer: u32| write_expr(e, outer, false, &mut |l| leaf_text(l, true)).expect("every leaf has a spelling");
    let head = "embedded file, filename =";
    let any = "or none for any other name".to_string();
    match (&h.from, outer_name_text(h)) {
        (Some(from), None) => {
            let name = format!("{head} basename of {}", spell(from, CALL));
            match &h.when {
                None => vec![name],
                Some(w) => vec![format!("{name} if {},", spell(w, 0)), "else none".to_string()],
            }
        }
        (Some(from), Some((whose, changes))) => {
            let from = spell(from, CALL);
            let named = format!("{from} != \"\"");
            // `and` binds at 25, so a guard looser than that is bracketed.
            let cond = match &h.when {
                None => named,
                Some(w) => format!("{} and {named}", spell(w, 25)),
            };
            vec![format!("{head} basename of {from} if {cond},"), format!("else {whose}"), changes, any]
        }
        (None, Some((whose, changes))) => vec![format!("{head} {whose}"), changes, any],
        (None, None) => vec![format!("{head} none")],
    }
}

/// The name made from the outer file's name, as [`held_text`] writes it, in
/// two pieces: `the gzip file's own name` and
/// `with .gz removed or .tgz/.taz changed to .tar,`, which
/// `or none for any other name` follows. Nothing when the field has no
/// suffixes.
///
/// The suffixes are grouped by what takes their place, so `.tar` is written
/// once however many of them become it. None of the suffixes ends another,
/// so the grouping does not change which one a name matches.
fn outer_name_text(h: &HeldName) -> Option<(String, String)> {
    if h.outer_minus.is_empty() {
        return None;
    }
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for (suffix, with) in h.outer_minus.iter() {
        match groups.iter_mut().find(|(w, _)| *w == &**with) {
            Some((_, list)) => list.push(suffix),
            None => groups.push((with, vec![suffix])),
        }
    }
    // The ones removed first, then the ones changed.
    groups.sort_by_key(|(with, _)| !with.is_empty());
    let parts: Vec<String> = groups
        .iter()
        .map(|(with, list)| match with.is_empty() {
            true => format!("{} removed", list.join("/")),
            false => format!("{} changed to {with}", list.join("/")),
        })
        .collect();
    // Named by the template's format, since the outer file's name is used
    // only for a field of the root structure, and that file is one the
    // template reads. "the compress file" reads as a verb, so Unix compress
    // is named by its suffix.
    let template = RENDERING.with(|r| r.borrow().as_ref().map(|r| r.template.clone()));
    let whose = match template.as_deref() {
        Some("compress") => "the .Z file's".to_string(),
        Some(t) => format!("the {t} file's"),
        None => "this file's".to_string(),
    };
    let own = if h.from.is_some() { "own " } else { "" };
    Some((format!("{whose} {own}name"), format!("with {},", parts.join(" or "))))
}

/// What a field's constraint reads as on the field's own line.
///
/// One clause per shape rather than one clause with an operator in it, so that
/// the common ones read as English and the general one reads as the expression
/// it is. A message the source wrote down is kept: it is the sentence a reader
/// of that pattern was meant to see.
fn valid_text(v: &Valid) -> String {
    match v {
        Valid::Eq(e) => format!("valid {}", expr(e)),
        Valid::Min(e) => format!("valid min {}", expr(e)),
        Valid::Max(e) => format!("valid max {}", expr(e)),
        Valid::Range { min, max } => format!("valid min {} max {}", expr(min), expr(max)),
        Valid::AnyOf(items) => {
            format!("valid one of {}", items.iter().map(expr).collect::<Vec<_>>().join(", "))
        }
        Valid::InEnum => "valid in enum".to_string(),
        Valid::Expr { expr: e, msg } => match msg {
            Some(m) => format!("valid {} saying {m:?}", expr(e)),
            None => format!("valid {}", expr(e)),
        },
        Valid::Finite => "valid finite".to_string(),
    }
}

/// What a field claims about reading as a table, in the order a reader asks:
/// how a row is made, how fast rows come, what a row and a column are called,
/// what the columns are, and which fields describe the whole thing.
///
/// The lists are bracketed rather than run on, because every part of this is
/// separated by commas already and `named left, right, describes ...` reads as
/// one list of four things.
fn table_text(t: &TableShape) -> String {
    let mut parts = Vec::new();
    if let Some(e) = &t.columns {
        parts.push(format!("columns {}", expr(e)));
    }
    if let Some(e) = &t.rate {
        parts.push(format!("rate {}", expr(e)));
    }
    if let Some(w) = &t.row_word {
        parts.push(format!("rows {w}"));
    }
    if let Some(w) = &t.column_word {
        parts.push(format!("column word {w}"));
    }
    if !t.names.is_empty() {
        parts.push(format!("named [{}]", t.names.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(", ")));
    }
    if t.units.iter().any(|u| !u.is_empty()) {
        parts.push(format!("units [{}]", t.units.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(", ")));
    }
    if !t.facts.is_empty() {
        parts.push(format!("describes [{}]", t.facts.iter().map(|f| expr(&f.value)).collect::<Vec<_>>().join(", ")));
    }
    format!("table {}", parts.join(", "))
}

fn check_text(c: &Check) -> String {
    let mut s = format!("{} over {}", c.algorithm.as_str(), covers_text(&c.over));
    if let Some(w) = &c.when {
        let _ = write!(s, " when {}", expr(w));
    }
    if let Some(b) = c.blank {
        let _ = write!(s, " blanking 0x{b:02x}");
    }
    s
}

fn covers_text(c: &Covers) -> String {
    match c {
        Covers::Field { name } => named_text(name),
        Covers::Unpacked { name, len } => match len {
            Some(l) => format!("unpacked {} of {} bytes", named_text(name), expr(l)),
            None => format!("unpacked {}", named_text(name)),
        },
        Covers::UnpackedMember { name, packed } => {
            format!("unpacked {} member packed at {}", named_text(name), named_text(packed))
        }
        Covers::Run { at, len } => format!("{} bytes at {}", expr(len), expr(at)),
        Covers::UpToHere => "the bytes of this structure before this field".to_string(),
    }
}

fn named_text(n: &Named) -> String {
    match n {
        Named::Here(name) => name.to_string(),
        Named::Earlier(path) => format!("earlier({})", path.join(".")),
        Named::Elem { array, index } => format!("{}[{}]", array.join("."), expr(index)),
    }
}

fn time_text(t: &Time) -> String {
    let epoch = match &t.epoch {
        Epoch::Counted(c) => match (c.zero, c.step_nanos) {
            (0, 1_000_000_000) => "unix".to_string(),
            (0, 1_000_000) => "unix millis".to_string(),
            (0, 1_000) => "unix micros".to_string(),
            (0, 1) => "unix nanos".to_string(),
            (-2_082_844_800, 1_000_000_000) => "mac".to_string(),
            (-11_644_473_600, 100) => "filetime".to_string(),
            (YEAR_ZERO, 1_000_000) => "year zero millis".to_string(),
            (YEAR_ZERO, 1_000_000_000) => "year zero".to_string(),
            (zero, step) => format!("counted from {zero} by {step}ns"),
        },
        Epoch::Atomic(a) => match (a.zero_tai_nanos, a.step_nanos) {
            (J2000_TAI_NANOS, 1) => "tt2000".to_string(),
            (GPS_TAI_NANOS, 1_000_000_000) => "gps seconds".to_string(),
            (zero, step) => format!("atomic from {zero}ns tai by {step}ns"),
        },
        Epoch::Dos => "dos".to_string(),
        Epoch::DosHalves { date, time } => format!("dos halves(date {date}, time {time})"),
    };
    let zone = match t.zone {
        Zone::Utc => "utc",
        Zone::Local => "local",
        Zone::Unknown => "zone unknown",
    };
    let mut s = format!("time {epoch} {zone}");
    for u in &t.unset {
        let _ = write!(s, " unset {}", unset_text(u, &None));
    }
    s
}

fn anchor_text(a: Anchor) -> String {
    match a {
        Anchor::Window => "window".to_string(),
        Anchor::File => "file".to_string(),
        Anchor::Origin => "origin".to_string(),
        Anchor::Space => "stream".to_string(),
        Anchor::SelfAligned(n) => format!("own start aligned to {n}"),
    }
}

fn until_text(u: &Until) -> String {
    match u {
        Until::End => "until end".to_string(),
        // `is` compares the bytes as they are written; `==` compares the value
        // the field reads as. Two questions, two words.
        Until::FieldBytes { field, bytes } => format!("until element.{field} is {}", bytes_lit(bytes)),
        Until::FieldValue { field, value } => format!("until element.{field} == {}", tag_lit(*value)),
        // Asked inside each element, so the names in it are the element's.
        Until::Cond(e) => format!("until {}", out_of_scope(|| expr(e))),
        Until::While(e) => format!("while {}", expr(e)),
    }
}

fn step_text(s: &Step) -> String {
    match s {
        Step::Field(n) => format!(".{n}"),
        // The word a formula uses for `Expr::Placer`, bracketed as `(stream)`
        // is, so it cannot read as a field called `descriptor`.
        Step::Placer => "(descriptor)".to_string(),
        Step::Tagged { key, tag, shown } => {
            format!(".{shown}[{} = {}]", key.join("."), tag_text(tag, true).unwrap_or_default())
        }
        Step::Each => "[]".to_string(),
        Step::Elements(indices) => format!("[{}]", indices.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ")),
        Step::Fields(names) => format!(".{{{}}}", names.join(", ")),
        Step::Stream => ".(stream)".to_string(),
        Step::Deep(n) => format!("..{n}"),
    }
}

/// A walk written as one path, without the dot in front of its first name.
fn walk_text(from: &[Step]) -> String {
    let walk: String = from.iter().map(step_text).collect::<Vec<_>>().join("");
    walk.strip_prefix('.').unwrap_or(&walk).to_string()
}

/// A schema node: which builder, the walk to its descriptions, and the key.
fn schema_text(kind: &str, table: &[Step], key: &[KeyPart]) -> String {
    let parts: Vec<String> = key
        .iter()
        .map(|k| match k {
            KeyPart::Int(e) | KeyPart::Text(e) => expr(e),
            KeyPart::TextLit(t) => format!("{t:?}"),
        })
        .collect();
    format!("schema({kind} from {}, key {})", walk_text(table), parts.join(", "))
}

/// The label a search looks for. `text` marks a key compared as text rather
/// than as a number, which is the whole difference between two searches that
/// would otherwise be written the same way.
///
/// None on the same terms as [`readable`]: a label worked out by reading bytes
/// is not something the reader can go and look at.
///
/// Public to the crate because the relations panel writes the same searches,
/// with the value the file gave in place of the expression that found it, and
/// the constants either side of that have to read the same way in both.
pub(crate) fn tag_text(t: &Tag, probes: bool) -> Option<String> {
    Some(match t {
        Tag::Int(v) => tag_lit(*v),
        Tag::Bytes(b) => bytes_lit(b),
        Tag::Computed(e) => spelled(e, probes)?,
        Tag::ComputedText(e) => format!("text {}", spelled(e, probes)?),
        Tag::Text(s) => format!("{s:?}"),
        // The case is the one thing the reader has to be told, since the
        // label is written in lower case whatever the file wrote.
        Tag::TextAnyCase(s) => format!("{s:?} in any case"),
    })
}

fn packing(p: &Packing) -> String {
    match p {
        Packing::Fixed(c) => codec(*c),
        Packing::Lzma1 { props, dict_size, unpacked } => {
            let mut s = format!("lzma props {} dict {}", expr(props), expr(dict_size));
            if let Some(u) = unpacked {
                let _ = write!(s, " unpacked {}", expr(u));
            }
            s
        }
        Packing::Rar5 { dictionary, unpacked } => {
            format!("rar5 dictionary {} unpacked {}", expr(dictionary), expr(unpacked))
        }
        Packing::PngScanlines(h) => format!(
            "png scanlines width {} height {} depth {} colour {} interlace {}",
            expr(&h.width),
            expr(&h.height),
            expr(&h.bit_depth),
            expr(&h.color_type),
            expr(&h.interlace)
        ),
        Packing::JpegScan { segments } => format!("jpeg baseline segments {}", expr(segments)),
    }
}

/// A codec, with the numbers that pick it apart where it has any: `lzhuf` is
/// not one decoder but thirteen, one per window size.
fn codec(c: crate::codec::Codec) -> String {
    use crate::codec::Codec;
    match c {
        Codec::Lzma1 { props, dict_size, unpacked } => match unpacked {
            Some(u) => format!("lzma props {props} dict {dict_size} unpacked {u}"),
            None => format!("lzma props {props} dict {dict_size}"),
        },
        Codec::Lha { window_bits } => format!("lzhuf window {window_bits}"),
        Codec::Rar5 { window_bits, unpacked } => format!("rar5 window {window_bits} unpacked {unpacked}"),
        Codec::PngUnfilter { stride, bpp } => format!("png unfilter stride {stride} bpp {bpp}"),
        Codec::PngScanlines { width, height, bits_per_pixel, interlace } => {
            format!("png scanlines {width}x{height} bits {bits_per_pixel}{}", if interlace { " adam7" } else { "" })
        }
        other => other.as_str().to_string(),
    }
}

/// The value that means "nothing here", and the format's word for it in
/// quotes when the template gives one: `unset 18446744073709551615 "undefined"`.
fn unset_text(u: &Unset, name: &Option<Arc<str>>) -> String {
    let value = match u {
        Unset::Int(v) => v.to_string(),
        Unset::Float(f) => format!("{f:?}"),
    };
    match name {
        Some(name) => format!("{value} {name:?}"),
        None => value,
    }
}

/// The values of an enumeration and their names, one item each, and then its
/// spans.
///
/// In a diagram key ([`ty_text`]) it is one item instead: how many values and
/// spans there are, and a hash of everything the full list is written from.
/// That is the numbers, the names, the spans and whether the numbers are in
/// hex. The prose in `docs` is left out, because the full list does not
/// write it either.
fn enum_cases(def: &EnumDef) -> Vec<String> {
    if WRITING_KEY.with(|k| k.get()) {
        return vec![enum_hash(def)];
    }
    let num = |v: i128| if def.hex { hex_lit(v) } else { v.to_string() };
    let mut out: Vec<String> = def.cases.iter().map(|(v, n)| format!("{} = {n}", num(*v))).collect();
    for s in &def.spans {
        out.push(format!("from {} by {} = {:?}", num(s.from), s.step, s.label));
    }
    out
}

/// What [`enum_cases`] writes for a diagram key: `802 values, 232 spans, hash
/// 0123456789abcdef`.
///
/// The hasher is `DefaultHasher::new()`, whose keys are fixed, so every key
/// written in one run of the program agrees with every other. The diagram and
/// the census are matched by key, so a hasher seeded afresh each time would
/// make them disagree.
fn enum_hash(def: &EnumDef) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    def.hex.hash(&mut h);
    h.write_usize(def.cases.len());
    for (v, n) in &def.cases {
        h.write_i128(*v);
        n.hash(&mut h);
    }
    for s in &def.spans {
        h.write_i128(s.from);
        h.write_i128(s.step);
        s.label.hash(&mut h);
    }
    format!("{} values, {} spans, hash {:016x}", def.cases.len(), def.spans.len(), h.finish())
}

/// A type on one line, or nothing for the types that cannot be written on one.
fn inline(ty: &Ty) -> Option<String> {
    let s = match ty {
        Ty::UInt { bits, endian } => format!("u{bits}{}", end(*endian)),
        Ty::Int { bits, endian } => format!("i{bits}{}", end(*endian)),
        Ty::SignMagnitude { bits, endian } => format!("signmag{bits}{}", end(*endian)),
        Ty::UIntExpr { bits, endian } => format!("u({}){}", expr(bits), end(*endian)),
        Ty::Nullable { inner, unset, name } => format!("{} unset {}", inline(inner)?, unset_text(unset, name)),
        Ty::F16(e) => format!("f16{}", end(*e)),
        Ty::BF16(e) => format!("bf16{}", end(*e)),
        Ty::F32(e) => format!("f32{}", end(*e)),
        Ty::F64(e) => format!("f64{}", end(*e)),
        Ty::F80(e) => format!("f80{}", end(*e)),
        Ty::IbmF32(e) => format!("ibm32{}", end(*e)),
        Ty::F8 { e4m3 } => if *e4m3 { "f8e4m3" } else { "f8e5m2" }.to_string(),
        Ty::Computed(e) => format!("computed {}", expr(e)),
        Ty::ComputedText(e) => format!("computed text {}", expr(e)),
        Ty::ComputedReal(e) => format!("computed real {}", expr(e)),
        Ty::Leb128 { signed } => if *signed { "sleb128" } else { "leb128" }.to_string(),
        Ty::Zigzag => "zigzag".to_string(),
        Ty::EbmlVint { strip_marker } => {
            if *strip_marker { "ebml vint" } else { "ebml vint with marker" }.to_string()
        }
        Ty::Vlq => "vlq".to_string(),
        Ty::Fixed { bits, frac, endian, signed } => {
            let word = if *signed { "fixed" } else { "ufixed" };
            format!("{word} {}.{frac}{}", bits.saturating_sub(*frac), end(*endian))
        }
        Ty::Magic(b) => format!("magic {}", bytes_lit(b)),
        Ty::Bytes(e) => format!("bytes[{}]", expr(e)),
        Ty::Str { len, enc } => format!("{} {}", strlen(len), encoding(enc)),
        Ty::TextInt { len, radix } => format!("{} base {radix} as number", strlen(len)),
        Ty::Struct(_) => return None,
        Ty::Array { elem, count } => {
            let (open, close) = brackets(elem);
            format!("{open}{}{close}[{}]", inline(elem)?, expr(count))
        }
        Ty::Repeat { elem, until } => format!("repeat({}) {}", until_text(until), inline(elem)?),
        Ty::PointerList { .. } | Ty::Chain { .. } | Ty::Gather { .. } => {
            let (head, inner) = wrapper("", ty)?;
            format!("{head}{}", inline(inner)?)
        }
        Ty::Stitched { .. } | Ty::Raster { .. } => {
            let (head, inner) = wrapper("", ty)?;
            format!("{head}{}", inline(inner)?)
        }
        Ty::Schema { kind, table, key } => schema_text(kind, table, key),
        Ty::SqliteVarint => "sqlite varint".to_string(),
        Ty::SevenZipNumber => "7z number".to_string(),
        Ty::At { anchor, at, inner } => format!("at({} from {}) {}", expr(at), anchor_text(*anchor), inline(inner)?),
        Ty::Sized { size, inner } => format!("sized({}) {}", expr(size), inline(inner)?),
        Ty::When { cond, inner } => format!("{} {}", optional(cond, inner), inline(inner)?),
        Ty::Origin { inner } => format!("origin {}", inline(inner)?),
        Ty::SizedBits { bits, inner } => format!("sizedbits({}) {}", expr(bits), inline(inner)?),
        Ty::Switch { on, cases, default } => {
            let mut parts = Vec::new();
            for (k, t) in cases.iter() {
                parts.push(format!("{} => {}", tag_lit(*k), inline(t)?));
            }
            parts.push(format!("_ => {}", inline(default)?));
            format!("switch {} {{{}}}", expr(on), parts.join(", "))
        }
        Ty::Enum { inner, def } if def.is_hex_number() => format!("{} hex", inline(inner)?),
        Ty::Enum { inner, def } => format!("{} enum {} {{{}}}", inline(inner)?, def.name, enum_cases(def).join(", ")),
        Ty::Flags { inner, def } => {
            let bits: Vec<String> = def.bits.iter().map(|(b, n)| format!("bit {b} = {n}")).collect();
            format!("{} flags {} {{{}}}", inline(inner)?, def.name, bits.join(", "))
        }
        Ty::Json(shape, Some(schema)) => match json_schema(schema)? {
            s if s.is_empty() => json_head(*shape, schema),
            s => format!("{} {s}", json_head(*shape, schema)),
        },
        Ty::Json(shape, None) => format!("json {}", shape.name()),
        Ty::Pickle(shape) => format!("pickle {}", shape.name()),
        Ty::Match { on, cases, default } => {
            let mut parts = Vec::new();
            for (k, t) in cases.iter() {
                parts.push(format!("{k:?} => {}", inline(t)?));
            }
            parts.push(format!("_ => {}", inline(default)?));
            format!("match {} {{{}}}", expr(on), parts.join(", "))
        }
        // The four placeholders. What these read is in a decoder, not in the
        // IR, so the word is the whole of what can be written.
        Ty::Insn { isa } => format!("instruction {}", isa.name()),
        Ty::Named(n) => n.to_string(),
        Ty::Decoded { codec, inner } => format!("decoded({}) {}", packing(codec), inline(inner)?),
        Ty::Traced { part } => match part {
            TracedPart::Blocks => "traced blocks".to_string(),
            TracedPart::Block(i) => format!("traced block {i}"),
            TracedPart::Symbols(i) => format!("traced symbols {i}"),
            TracedPart::Unit(i) => format!("traced unit {i}"),
        },
        Ty::CodeBits { name, width } => format!("codebits {name} ({})", sizing(*width)),
    };
    Some(s)
}

/// The brackets a type needs around it to be the element of a list.
///
/// A count binds to the word in front of it, so only a one-word type can take
/// one bare: `u8be[4]` is four numbers, but `text[4] utf8[3]` would read as an
/// index into the encoding and `sized(n) u8be[4]` as a window holding a list
/// rather than a list of windows. A type that closes with a brace has already
/// said where it ends and needs nothing.
fn brackets(elem: &Ty) -> (&'static str, &'static str) {
    match inline(elem) {
        Some(s) if !s.ends_with('}') && (s.contains(' ') || s.ends_with(']')) => ("(", ")"),
        _ => ("", ""),
    }
}

fn sizing(s: Sizing) -> &'static str {
    s.as_str()
}

/// The words a JSON type starts with: what kind of value it is, and that its
/// text may have comments in it when it may.
fn json_head(shape: crate::json::Shape, s: &JsonSchema) -> String {
    let comments = if s.comments { " with comments" } else { "" };
    format!("json {}{comments}", shape.name())
}

/// What a JSON schema says over the top of the text on one line: the type it
/// renames the value to, what a string is read as after `as`, and what its
/// members are. None when a reading has no one-line form, which is the case
/// for any reading that holds a structure.
fn json_schema(s: &JsonSchema) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for (k, v) in &s.members {
        parts.push(format!("{k}: {}", json_schema(v)?));
    }
    if let Some(rest) = &s.rest {
        parts.push(format!("_: {}", json_schema(rest)?));
    }
    let mut out = s.type_name.clone().unwrap_or_default();
    if let Some(reading) = &s.reading {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str("as ");
        out.push_str(&inline(reading)?);
    }
    if !parts.is_empty() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&format!("{{{}}}", parts.join(", ")));
    }
    Some(out)
}

/// The same over as many lines as it needs: a member per line, and a reading
/// written the way a field's type is, so a structure in it opens its own
/// block.
fn write_json_schema(out: &mut Vec<String>, ind: usize, head: &str, s: &JsonSchema, tail: &str) {
    if let Some(one) = json_schema(s) {
        let line = format!("{}{head}{one}{tail}", pad(ind));
        if line.chars().count() <= WIDTH {
            out.push(line.trim_end().to_string());
            return;
        }
    }
    let name = match &s.type_name {
        Some(n) => format!("{n} "),
        None => String::new(),
    };
    if s.members.is_empty() && s.rest.is_none() {
        match &s.reading {
            Some(reading) => write_ty(out, ind, &format!("{head}{name}as "), reading, tail),
            None => out.push(format!("{}{head}{}{tail}", pad(ind), name.trim_end())),
        }
        return;
    }
    out.push(format!("{}{head}{name}{{", pad(ind)));
    if let Some(reading) = &s.reading {
        write_ty(out, ind + 1, "as ", reading, "");
    }
    for (k, v) in &s.members {
        write_json_schema(out, ind + 1, &format!("{k}: "), v, "");
    }
    if let Some(rest) = &s.rest {
        write_json_schema(out, ind + 1, "_: ", rest, "");
    }
    out.push(format!("{}}}{tail}", pad(ind)));
}

/// [`order_ty`] over every reading in a JSON schema.
fn order_schema(s: &mut JsonSchema, e: Option<Endian>, names: &mut Vec<Arc<str>>) -> bool {
    let mut ok = true;
    if let Some(reading) = &mut s.reading {
        ok &= order_ty(reading, e, names);
    }
    for (_, v) in &mut s.members {
        ok &= order_schema(Arc::make_mut(v), e, names);
    }
    if let Some(rest) = &mut s.rest {
        ok &= order_schema(Arc::make_mut(rest), e, names);
    }
    ok
}

/// Every type a JSON schema reads a string as, members' included.
fn json_readings<'a>(s: &'a JsonSchema, seen: &mut dyn FnMut(&'a Ty)) {
    if let Some(reading) = &s.reading {
        seen(reading);
    }
    for (_, v) in &s.members {
        json_readings(v, seen);
    }
    if let Some(rest) = &s.rest {
        json_readings(rest, seen);
    }
}

fn end(e: Endian) -> &'static str {
    match e {
        Endian::Little => "le",
        Endian::Big => "be",
    }
}

fn strlen(l: &StrLen) -> String {
    match l {
        StrLen::Fixed(e) => format!("text[{}]", expr(e)),
        StrLen::Padded { size, pad } => format!("text[{}] padded with 0x{pad:02x}", expr(size)),
        StrLen::Scan { skip, ends, comment } => {
            let mut s = "text token".to_string();
            if !skip.is_empty() {
                let _ = write!(s, " skipping {}", bytes_hex(skip));
            }
            if !ends.is_empty() {
                let _ = write!(s, " ending at {}", bytes_hex(ends));
            }
            if let Some((a, b)) = comment {
                let _ = write!(s, " past 0x{a:02X} to 0x{b:02X}");
            }
            s
        }
        StrLen::Terminated { end, or_end } => {
            format!("text until 0x{end:02x}{}", if *or_end { " or end" } else { "" })
        }
    }
}

fn encoding(e: &Encoding) -> String {
    match e {
        Encoding::Utf8 => "utf8".to_string(),
        Encoding::Ascii => "ascii".to_string(),
        Encoding::Latin1 => "latin1".to_string(),
        Encoding::Cp437 => "cp437".to_string(),
        Encoding::Cp437Screen => "cp437 screen".to_string(),
        Encoding::Utf16(e) => format!("utf16{}", end(*e)),
        Encoding::Bom { fallback } => format!("bom({})", encoding(fallback)),
        Encoding::Unknown => "encoding unknown".to_string(),
        Encoding::P8scii => "p8scii".to_string(),
        Encoding::Ebcdic => "ebcdic".to_string(),
    }
}

/// A run of bytes: as text when it is text, and as hex otherwise. Both forms
/// say the same thing about the same bytes.
///
/// A signature is often a word with a byte or two of punctuation in it, and
/// `"SQLite format 3\0"` is the thing a reader is looking for while
/// `53 51 4C 69 ...` is sixteen numbers to decode. So the escapes a string
/// carries count as text, as long as most of the run is still letters; a
/// signature with a byte outside that, as PNG's is, stays hex rather than
/// reading as a line of escapes.
fn bytes_lit(b: &[u8]) -> String {
    let printable = |c: &u8| (0x20..0x7f).contains(c);
    let escaped = |c: &u8| matches!(c, 0x00 | 0x09 | 0x0a | 0x0d);
    let text = !b.is_empty()
        && b.iter().all(|c| printable(c) || escaped(c))
        && b.iter().filter(|c| printable(c)).count() * 2 >= b.len();
    if text {
        format!("{:?}", String::from_utf8_lossy(b))
    } else {
        bytes_hex(b)
    }
}

fn bytes_hex(b: &[u8]) -> String {
    b.iter().map(|c| format!("{c:02X}")).collect::<Vec<_>>().join(" ")
}

/// A number as the template means it. A four-letter tag read big-endian is
/// written as its letters, since that is the number a reader can check against
/// the file; anything else is decimal.
fn int_lit(v: i128) -> String {
    if let Some(text) = as_ascii(v) {
        return format!("'{text}'");
    }
    v.to_string()
}

/// The same, for the constants a format fixes rather than the numbers it
/// counts with: a case of a switch, a label on a record. A tag of 256 or more
/// is written in hex, which is the form a specification writes it in and the
/// form a reader checks against the bytes.
/// Public to the crate because the diagram prints the same constants: a switch
/// case is `'IHDR'` in the IR text and must be `'IHDR'` in the box beside it,
/// or the two readings of one template disagree in the one place a reader
/// checks them against each other.
pub(crate) fn tag_lit(v: i128) -> String {
    if let Some(text) = as_ascii(v) {
        return format!("'{text}'");
    }
    if v.unsigned_abs() >= 256 {
        return hex_lit(v);
    }
    v.to_string()
}

/// A number in hex, with a leading zero where it would otherwise be written to
/// an odd number of digits, so that a tag of four bytes looks like four bytes.
fn hex_lit(v: i128) -> String {
    let sign = if v < 0 { "-" } else { "" };
    let digits = format!("{:x}", v.unsigned_abs());
    let pad = if digits.len() % 2 == 1 { "0" } else { "" };
    format!("{sign}0x{pad}{digits}")
}

/// The bytes of `v` read big-endian, when they spell something a reader would
/// recognise: printable, at least two of them, and with letters in it, so that
/// an ordinary number is never dressed up as text.
fn as_ascii(v: i128) -> Option<String> {
    if v <= 0 {
        return None;
    }
    let mut bytes = Vec::new();
    let mut n = v;
    while n > 0 {
        bytes.push((n & 0xff) as u8);
        n >>= 8;
    }
    bytes.reverse();
    if bytes.len() < 2 || bytes.len() > 8 {
        return None;
    }
    if !bytes.iter().all(|c| (0x20..0x7f).contains(c)) {
        return None;
    }
    if bytes.iter().filter(|c| c.is_ascii_alphabetic()).count() < 2 {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).to_string())
}

/// How tightly an expression binds, loosest first. Brackets are written only
/// where a looser expression sits inside a tighter one.
///
/// Spaced out so that a new operator lands between two existing ones without
/// renumbering: `c ? a : b` goes at 5, the booleans at 20 and 30, the
/// comparisons beside `<` at 40, and `%` beside `*` at 80.
fn prec(e: &Expr) -> u32 {
    match e {
        Expr::Cond { .. } => 5,
        Expr::Or(..) => 10,
        Expr::Either(..) => 20,
        Expr::Both(..) => 25,
        Expr::Not(..) => 30,
        Expr::Less(..) | Expr::Eq(..) | Expr::Ne(..) | Expr::Le(..) | Expr::Gt(..) | Expr::Ge(..) => 40,
        Expr::BytesEq { .. } => 40,
        // The three bitwise operators in C's order among themselves, `|`
        // loosest and `&` tightest, all of them tighter than a comparison so
        // that a mask written beside one needs no brackets.
        Expr::BitOr(..) => 44,
        Expr::BitXor(..) => 47,
        Expr::And(..) => 50,
        Expr::Shl(..) | Expr::Shr(..) => 60,
        Expr::Add(..) | Expr::Sub(..) => 70,
        Expr::Mul(..) | Expr::Div(..) | Expr::Mod(..) => 80,
        _ => CALL,
    }
}

/// What a leaf and a call bind at, which is tighter than every operator: they
/// carry their own brackets or need none. Written at this, everything else is
/// bracketed, which is what `not` and `start of` write their operand at:
/// `not a == b` has two readings and only one of them is what it means.
const CALL: u32 = 100;

/// An expression as text.
pub fn expr(e: &Expr) -> String {
    spelled(e, true).expect("every leaf has a spelling when the probes are written")
}

/// The expression, when every leaf in it is something the reader can go and
/// look at. None when one of them reads bytes rather than naming a field: a
/// peek, a search, a shape the code deduced. One such leaf drops the whole of
/// it, since half a formula invites the reader to believe the half they can
/// see is all of it.
///
/// What the relations panel and the diagram write. The words, the operators
/// and the brackets are the ones [`render`] writes, with one difference: a
/// test of an enumeration keeps its numbers, `tag == 1 or tag == 14`, where the
/// template text writes the names of the cases, `tag in (needed, soname)`. The
/// panel writes the same expression again with each field's value in its place,
/// and a value there is a number. See [`crate::eval::write_expr`].
pub fn readable(e: &Expr) -> Option<String> {
    spelled(e, false)
}

/// The same expression with the leaves spelled by `leaf` instead of by the
/// template: what the relations panel writes to put each field's value in its
/// place. Everything between the leaves is written here: the operators, the
/// brackets, the words for `min` and `ceil`. So the two forms of one
/// relationship differ only where they are meant to. See
/// [`crate::eval::relate`].
///
/// None when `leaf` gives up on a leaf, which drops the expression whole.
pub fn with_leaves(e: &Expr, leaf: &mut dyn FnMut(&Expr) -> Option<String>) -> Option<String> {
    write_expr(e, 0, false, leaf)
}

/// The expression with every leaf as the template writes it. `probes` says
/// whether the leaves that read bytes are among them.
fn spelled(e: &Expr, probes: bool) -> Option<String> {
    write_expr(e, 0, false, &mut |l| leaf_text(l, probes))
}

/// How tightly `field in (...)` and `field not in (...)` bind: as a
/// comparison does, since each is one.
const IN: u32 = 40;

/// What [`enum_test`] makes of an expression.
enum EnumTest<'a> {
    /// Not a test of one field that is an enumeration.
    No,
    /// A test of such a field whose numbers cannot all be named. It is
    /// written with numbers throughout, so one test never mixes names with
    /// numbers.
    Numbers,
    /// The field, `in` or `not in`, and the names of the cases.
    Names(&'a Expr, &'static str, Vec<String>),
}

/// A test of a field that is an enumeration, written with the names of its
/// cases: `typeflag in (file, contiguous file)` for
/// `typeflag == 48 or typeflag == 0 or typeflag == 55`, and
/// `version not in (MPEG-1)` for `version != 3`.
///
/// Only while [`render`] is writing a structure the field is in, since the
/// field's type is what says the numbers are cases. Only for `==` against a
/// number, alone or joined by `or` with others on the same field, and for
/// `!=` against a number, alone or joined by `and` the same way. A name is
/// written once however many of the numbers it names, and only when the
/// test takes every number that name stands for: a `Kind` that calls 16, 17
/// and 18 all `Numbers` keeps `kind == 16` as it is, since
/// `kind in (Numbers)` would also take 17. A number with no case, or a case
/// whose name has a comma, a bracket, a `?` or `:` (which a ternary uses),
/// or one of the words `in`, `is`, `or`, `and` and `not` in it, keeps the
/// numbers too: a JPEG XL `ratio == 5` stays as it is, since case 5 is `16:9`.
///
/// The test itself against 0, or after `not`, is the opposite test: an MP3
/// frame's `layer == 1 == 0` is `layer not in (Layer III)`, since
/// `layer in (Layer III) == 0` could also be read as a comparison of
/// `(Layer III)` with 0.
///
/// `in (...)` even for one name, because `kind == Text` reads as a comparison
/// with a field called `Text`.
fn enum_test(e: &Expr) -> EnumTest<'_> {
    let is_test = |e: &Expr| matches!(e, Expr::Eq(..) | Expr::Ne(..) | Expr::Either(..) | Expr::Both(..));
    let opposite = match e {
        Expr::Eq(a, b) if matches!(**b, Expr::Lit(0)) && is_test(a) => Some(a),
        Expr::Not(a) if is_test(a) => Some(a),
        _ => None,
    };
    if let Some(a) = opposite {
        return match enum_test(a) {
            EnumTest::Names(field, "in", names) => EnumTest::Names(field, "not in", names),
            EnumTest::Names(field, _, names) => EnumTest::Names(field, "in", names),
            other => other,
        };
    }
    let (word, any) = match e {
        Expr::Eq(..) | Expr::Either(..) => ("in", true),
        Expr::Ne(..) | Expr::Both(..) => ("not in", false),
        _ => return EnumTest::No,
    };
    if NUMBERS.with(|n| n.get()) {
        return EnumTest::No;
    }
    // The terms of the `or`, or of the `and`.
    fn terms<'a>(e: &'a Expr, any: bool, out: &mut Vec<&'a Expr>) {
        match e {
            Expr::Either(a, b) if any => {
                terms(a, any, out);
                terms(b, any, out);
            }
            Expr::Both(a, b) if !any => {
                terms(a, any, out);
                terms(b, any, out);
            }
            other => out.push(other),
        }
    }
    let mut all = Vec::new();
    terms(e, any, &mut all);
    let mut field: Option<(&Expr, &str)> = None;
    let mut values = Vec::new();
    for t in all {
        let (Expr::Eq(a, b) | Expr::Ne(a, b)) = t else { return EnumTest::No };
        if matches!(t, Expr::Eq(..)) != any {
            return EnumTest::No;
        }
        let (Expr::Ref(name), Expr::Lit(v)) = (&**a, &**b) else { return EnumTest::No };
        match field {
            Some((_, first)) if first != &**name => return EnumTest::No,
            Some(_) => {}
            None => field = Some((a, name)),
        }
        values.push(*v);
    }
    let Some((field, name)) = field else { return EnumTest::No };
    let Some(def) = scoped_enum(name) else { return EnumTest::No };
    match case_names(&def, &values) {
        Some(names) => EnumTest::Names(field, word, names),
        None => EnumTest::Numbers,
    }
}

/// The names of the cases `values` are, each once, in the order the values
/// first come. Nothing unless every value has one name, every name can sit
/// in a list in brackets, and every value those names stand for is among
/// `values`.
///
/// Nothing for a flag either, an enumeration of `0 = false` and `1 = true`:
/// `all_default == 0` is as clear as `all_default in (false)` and shorter, and
/// a JPEG XL header has hundreds of them. And nothing where a name has no
/// letter in it, such as MP4's `5.1` for 6, which in a list reads as a number.
fn case_names(def: &EnumDef, values: &[i128]) -> Option<Vec<String>> {
    if def.cases.iter().all(|(c, n)| matches!((c, n.as_str()), (0, "false") | (1, "true"))) {
        return None;
    }
    let mut names: Vec<&str> = Vec::new();
    for v in values {
        let mut named = def.cases.iter().filter(|(c, _)| c == v).map(|(_, n)| n.as_str());
        let first = named.next()?;
        let operator = |w: &str| matches!(w, "in" | "is" | "or" | "and" | "not");
        if named.any(|n| n != first) || !first.contains(char::is_alphabetic) || first.contains([',', '(', ')', '?', ':']) || first.split(' ').any(operator) {
            return None;
        }
        if !names.contains(&first) {
            names.push(first);
        }
    }
    if def.cases.iter().any(|(c, n)| names.contains(&n.as_str()) && !values.contains(c)) {
        return None;
    }
    Some(names.into_iter().map(String::from).collect())
}

thread_local! {
    /// True while a test is written with numbers throughout. See
    /// [`EnumTest::Numbers`].
    static NUMBERS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `f` with every test of an enumeration written with numbers.
fn with_numbers<T>(f: impl FnOnce() -> T) -> T {
    let was = NUMBERS.with(|n| n.replace(true));
    let out = f();
    NUMBERS.with(|n| n.set(was));
    out
}

/// `e` written as a test of an enumeration, or nothing when it is not one, or
/// when no template is being rendered: the evaluator writes expressions into
/// its errors, and there nothing says which fields are enumerations.
///
/// Out of line, and the scope asked first, because [`write_expr`] is on the
/// stack once for every level of the expression. See `tests/deep_questions.rs`.
#[inline(never)]
fn write_enum_test(e: &Expr, outer: u32, mask: bool, leaf: &mut dyn FnMut(&Expr) -> Option<String>) -> Option<Option<String>> {
    if SCOPE.with(|s| s.borrow().is_empty()) {
        return None;
    }
    match enum_test(e) {
        EnumTest::Names(field, word, names) => {
            let keep = |s: &str| s.replace(' ', &KEEP.to_string());
            let names: Vec<String> = names.iter().map(|n| keep(n)).collect();
            let Some(field) = leaf(field) else { return Some(None) };
            let s = format!("{field}{KEEP}{}{KEEP}({})", keep(word), names.join(", "));
            Some(Some(if IN < outer { format!("({s})") } else { s }))
        }
        EnumTest::Numbers => Some(with_numbers(|| write_expr(e, outer, mask, leaf))),
        EnumTest::No => None,
    }
}

/// `prefixed("lsst::arrow::shape::", column)`. Out of line for the reason
/// [`write_enum_test`] is.
#[inline(never)]
fn write_prefixed(prefix: &str, text: &Expr, leaf: &mut dyn FnMut(&Expr) -> Option<String>) -> Option<String> {
    Some(format!("prefixed({prefix:?}, {})", write_expr(text, 0, false, leaf)?))
}

/// `mask` says the literal here is a mask rather than a count, and is written
/// in hex: `flags >> 3 & 0x3f` reads as a run of bits and `flags >> 3 & 63`
/// does not.
///
/// Adding a variant is one arm here and one in `prec`: an operator among the
/// arms below, and anything else in the one arm that hands the leaves to
/// `leaf`, which then has to spell it in `leaf_text`.
fn write_expr(e: &Expr, outer: u32, mask: bool, leaf: &mut dyn FnMut(&Expr) -> Option<String>) -> Option<String> {
    if let Some(test) = write_enum_test(e, outer, mask, leaf) {
        return test;
    }
    let here = prec(e);
    let wrap = |s: String| if here < outer { format!("({s})") } else { s };
    // The right side of a non-associating operator binds one step tighter, so
    // `a - (b + c)` keeps its brackets and `a - b - c` does not grow any.
    let two = |a: &Expr, b: &Expr, op: &str, leaf: &mut dyn FnMut(&Expr) -> Option<String>| {
        Some(wrap(format!("{} {op} {}", write_expr(a, here, false, leaf)?, write_expr(b, here + 1, false, leaf)?)))
    };
    Some(match e {
        // `Expr::Or` is written `or else` so that `or` is free for the boolean
        // `Either`.
        Expr::Lit(v) => {
            if mask && *v > 9 {
                hex_lit(*v)
            } else {
                int_lit(*v)
            }
        }
        Expr::Or(a, b) => two(a, b, "or else", leaf)?,
        Expr::Add(a, b) => two(a, b, "+", leaf)?,
        Expr::Sub(a, b) => two(a, b, "-", leaf)?,
        Expr::Mul(a, b) => two(a, b, "*", leaf)?,
        Expr::Div(a, b) => two(a, b, "/", leaf)?,
        Expr::Less(a, b) => two(a, b, "<", leaf)?,
        Expr::Shl(a, b) => two(a, b, "<<", leaf)?,
        Expr::Shr(a, b) => two(a, b, ">>", leaf)?,
        Expr::And(a, b) => {
            wrap(format!("{} & {}", write_expr(a, here, true, leaf)?, write_expr(b, here + 1, true, leaf)?))
        }
        // Masks like `&` is: the numbers in these are runs of bits, and a
        // reader who has to convert 0x3f back out of 63 to see that is being
        // shown the wrong thing.
        Expr::BitOr(a, b) => {
            wrap(format!("{} | {}", write_expr(a, here, true, leaf)?, write_expr(b, here + 1, true, leaf)?))
        }
        Expr::BitXor(a, b) => {
            wrap(format!("{} ^ {}", write_expr(a, here, true, leaf)?, write_expr(b, here + 1, true, leaf)?))
        }
        // Bracketed unless what it flips is a leaf or a call, as `not` is.
        Expr::BitNot(a) => wrap(format!("~{}", write_expr(a, CALL, true, leaf)?)),
        Expr::Min(a, b) => format!("min({}, {})", write_expr(a, 0, false, leaf)?, write_expr(b, 0, false, leaf)?),
        Expr::Max(a, b) => format!("max({}, {})", write_expr(a, 0, false, leaf)?, write_expr(b, 0, false, leaf)?),
        Expr::PadTo { n, align } => format!("padding({}, {align})", write_expr(n, 0, false, leaf)?),
        Expr::DivCeil(a, b) => {
            format!("ceil({} / {})", write_expr(a, 80, false, leaf)?, write_expr(b, 81, false, leaf)?)
        }
        Expr::Log2(a) => format!("log2({})", write_expr(a, 0, false, leaf)?),
        // A real is a literal like any other, written here rather than handed
        // to `leaf`: it reads nothing, and a leaf is what the relations panel
        // puts a value in place of.
        Expr::Real(v) => real_lit(*v),
        Expr::Pow2(a) => format!("pow2({})", write_expr(a, 0, false, leaf)?),
        Expr::Pow10(a) => format!("pow10({})", write_expr(a, 0, false, leaf)?),
        Expr::Trunc(a) => format!("trunc({})", write_expr(a, 0, false, leaf)?),
        // A call around the number rather than one leaf, so the fields the
        // number is worked out from stay where a reader can see them:
        // `words("page {}", index + 2)`.
        Expr::Words { pattern, value } => format!("words({pattern:?}, {})", write_expr(value, 0, false, leaf)?),
        // A call for the same reason: the field the word is read from stays
        // where a reader can see it.
        Expr::Lower(a) => format!("lower({})", write_expr(a, 0, false, leaf)?),
        Expr::Prefixed { prefix, text } => write_prefixed(prefix, text, leaf)?,
        // The list as a walk into every element and down to the field, the
        // way a walk is written elsewhere: `join(path[].bytes, ".")`.
        Expr::Join { list, field, sep } => {
            let field = if field.is_empty() { String::new() } else { format!(".{}", field.join(".")) };
            format!("join({}[]{field}, {sep:?})", write_expr(list, CALL, false, leaf)?)
        }
        Expr::Bit(a, i) => format!("bit({}, {i})", write_expr(a, 0, false, leaf)?),
        Expr::Mod(a, b) => two(a, b, "%", leaf)?,
        Expr::Eq(a, b) => two(a, b, "==", leaf)?,
        Expr::Ne(a, b) => two(a, b, "!=", leaf)?,
        Expr::Le(a, b) => two(a, b, "<=", leaf)?,
        Expr::Gt(a, b) => two(a, b, ">", leaf)?,
        Expr::Ge(a, b) => two(a, b, ">=", leaf)?,
        Expr::Either(a, b) => two(a, b, "or", leaf)?,
        Expr::Both(a, b) => two(a, b, "and", leaf)?,
        // Bracketed unless what it negates is a leaf or a call: `not a == b`
        // reads two ways and only one of them is what this means.
        Expr::Not(a) => wrap(format!("not {}", write_expr(a, CALL, false, leaf)?)),
        // Every part bracketed when it is itself a ternary, on the right as
        // well as the left: `a ? b : (c ? d : e)` leaves nothing to work out
        // about which colon belongs to which question.
        Expr::Cond { when, then, otherwise } => wrap(format!(
            "{} ? {} : {}",
            write_expr(when, here + 1, false, leaf)?,
            write_expr(then, here + 1, false, leaf)?,
            write_expr(otherwise, here + 1, false, leaf)?
        )),
        // Where a field is, so what it names keeps its brackets: `start of
        // (a + b)` is one place and `start of a + b` reads as two things
        // added.
        Expr::StartOf(a) => format!("start of {}", write_expr(a, CALL, false, leaf)?),
        Expr::BytesIn(a) => format!("bytes in {}", write_expr(a, CALL, false, leaf)?),
        // Written the way a `repeat until` on bytes is, `is` and the bytes,
        // since `==` beside a run of hex would read as a comparison with a
        // number.
        Expr::BytesEq { field, bytes } => {
            wrap(format!("{} is {}", write_expr(field, here, false, leaf)?, bytes_lit(bytes)))
        }
        // The leaves: everything that names a field or reads the file rather
        // than combining two other expressions.
        Expr::Ref(..)
        | Expr::Remaining
        | Expr::SizeOf(..)
        | Expr::BitsOf(..)
        | Expr::Idx
        | Expr::This
        | Expr::Pos
        | Expr::WindowSize
        | Expr::SpacePos
        | Expr::SpaceSize
        | Expr::PeekIn { .. }
        | Expr::Readable { .. }
        | Expr::LenOf(..)
        | Expr::Elem { .. }
        | Expr::ElemWithin { .. }
        | Expr::JsonMember { .. }
        | Expr::JsonKey(..)
        | Expr::Tagged(..)
        | Expr::EntryOf { .. }
        | Expr::Placer(..)
        | Expr::Product { .. }
        | Expr::ProductOf(..)
        | Expr::SumOf(..)
        | Expr::MaxOf(..)
        | Expr::PopCount(..)
        | Expr::Deduced(..)
        | Expr::Peek { .. }
        | Expr::PeekAt { .. }
        | Expr::ToMarker { .. }
        | Expr::Find { .. }
        | Expr::FindText(..)
        | Expr::Run { .. }
        | Expr::StreamLen(..)
        | Expr::Prev(..)
        | Expr::Sibling(..)
        | Expr::Within(..)
        // One leaf, the way `descriptor.(...)` is, rather than a call around
        // one: what a panel puts in its place is the number the text spelled,
        // not the text, and certainly not the search that found the card.
        | Expr::RealText(..) => leaf(e)?,
    })
}

/// A real as the template writes it: with a point, always, so that `1.0` is
/// never read as the whole number 1, and the shortest digits that read back as
/// the same double. An exponent is written where Rust writes one, `1e-7`,
/// which says it is a real as plainly as a point does.
pub(crate) fn real_lit(v: f64) -> String {
    let s = format!("{v:?}");
    if s.contains(['.', 'e', 'E']) || !v.is_finite() { s } else { format!("{s}.0") }
}

/// One leaf as the template writes it. `probes` says whether to write the ones
/// that read bytes rather than name a field; without them the expression they
/// are in has no reading at all, and nothing is written.
///
/// None for an operator, which never reaches here: `write_expr` writes those
/// itself.
fn leaf_text(e: &Expr, probes: bool) -> Option<String> {
    if let Some(name) = path_name(e) {
        return Some(name);
    }
    let path = |array: &str, index: &Expr, field: &[String]| -> Option<String> {
        let mut s = format!("{array}[{}]", spelled(index, probes)?);
        for f in field {
            s.push('.');
            s.push_str(f);
        }
        Some(s)
    };
    Some(match e {
        Expr::Ref(n) => n.to_string(),
        Expr::Remaining => "remaining".to_string(),
        Expr::SizeOf(n) => format!("sizeof({n})"),
        Expr::BitsOf(n) => format!("bitsof({n})"),
        Expr::Idx => "index".to_string(),
        // What the field the constraint sits on holds. Only ever inside a
        // `valid`, where the field has no name to write: it is the row the
        // clause is on.
        Expr::This => "this".to_string(),
        Expr::Pos => "pos".to_string(),
        Expr::WindowSize => "size of window".to_string(),
        // The same two measured from the front of the file, or of what a
        // compressed run unpacked to, rather than from the nearest window.
        Expr::SpacePos => "pos in space".to_string(),
        Expr::SpaceSize => "size of space".to_string(),
        // Not `sizeof(x)`, which is the same list measured in bytes. A reader
        // seeing both beside each other has to be able to tell them apart.
        Expr::LenOf(n) => format!("count of {n}"),
        Expr::Elem { array, index, field } => path(array, index, field)?,
        Expr::ElemWithin { path: into, index, field } => path(&into.join("."), index, field)?,
        // A member found by its key, written with the key in quotes'
        // place, the way a JSON path names it: `json.blocks[key 12]`.
        Expr::JsonMember { path: into, key, field } => {
            let mut s = format!("{}[key {}]", into.join("."), spelled(key, probes)?);
            for f in field.iter() {
                s.push('.');
                s.push_str(f);
            }
            s
        }
        // The key of the member the field is inside, `key` for the nearest
        // and `key of 1` for the one round that.
        Expr::JsonKey(0) => "key".to_string(),
        Expr::JsonKey(n) => format!("key of {n}"),
        // The list, the question asked of each element, and what is read from
        // the one that answers. A search over the elements before this one has
        // no field to name, so it is named for what it searches: `earlier`.
        Expr::Tagged(t) => {
            let array = match &t.array {
                Some(a) => spelled(a, probes)?,
                None => "earlier".to_string(),
            };
            let field = if t.field.is_empty() { String::new() } else { format!(".{}", t.field.join(".")) };
            format!("{array}[{} = {}]{field}", t.key.join("."), tag_text(&t.tag, probes)?)
        }
        // The archive entry a name points at, written the way a search over a
        // list is, with `data of` in front to say it is where the entry's
        // bytes begin rather than anything the entry holds.
        Expr::EntryOf { records, name } => format!("data of {}[name = {}]", records.join("."), spelled(name, probes)?),
        // A question for another record, so it says whose: the names inside
        // are that record's fields, and written bare they would read as fields
        // beside this one. A name or a path reads as a path into the
        // descriptor, `descriptor.count`; anything longer is bracketed whole,
        // since qualifying only its first name would claim the rest were
        // fields beside this one.
        Expr::Placer(e) => match &**e {
            Expr::Ref(n) => format!("descriptor.{n}"),
            Expr::Within(f) => format!("descriptor.{}", f.join(".")),
            // The names in it are the other record's, so the structures in
            // scope here say nothing about what they are.
            other => format!("descriptor.({})", out_of_scope(|| spelled(other, probes))?),
        },
        Expr::Product { array, index, field } => format!("product({})", path(array, index, field)?),
        Expr::ProductOf(n) => format!("product({n})"),
        Expr::SumOf(n) => format!("sum({n})"),
        Expr::MaxOf(n) => format!("largest({n})"),
        Expr::PopCount(n) => format!("setbits({n})"),
        Expr::Prev(n) => format!("previous({n})"),
        Expr::Sibling(f) => format!("earlier({})", f.join(".")),
        Expr::Within(f) => f.join("."),
        Expr::RealText(e) => format!("real({})", spelled(e, probes)?),
        // What the code worked out, and what it read to work it out. Nothing
        // to point at: a reader cannot go and look at where these came from,
        // so an expression holding one is written only where the whole
        // template is being written out.
        Expr::Deduced(d) if probes => format!(
            "deduced({})",
            match d {
                Deduce::PayloadShape => "payload shape",
                Deduce::PayloadCount => "payload count",
                Deduce::Builds => "builds",
            }
        ),
        Expr::Peek { bits, endian } if probes => format!("peek(u{bits}{})", end(*endian)),
        Expr::PeekAt { skip, bits, endian } if probes => {
            format!("peek(u{bits}{} at {} bits)", end(*endian), spelled(skip, probes)?)
        }
        // `in space` is the whole difference from the one above: that one
        // counts on from where the field is, and this one counts from the
        // front of the file.
        Expr::PeekIn { at, bits, endian } if probes => {
            format!("peek(u{bits}{} at {} bits in space)", end(*endian), spelled(at, probes)?)
        }
        // An address in the space, as the one above has, but in bytes.
        Expr::Readable { at, len } if probes => {
            format!("readable({} bytes at {})", spelled(len, probes)?, spelled(at, probes)?)
        }
        Expr::ToMarker { lead, unless } if probes => {
            if unless.is_empty() {
                format!("tomarker({})", bytes_hex(lead))
            } else {
                format!("tomarker({} unless {})", bytes_hex(lead), bytes_hex(unless))
            }
        }
        Expr::Find { needle, last } if probes => {
            let word = if *last { "findlast" } else { "find" };
            format!("{word}({})", bytes_lit(needle))
        }
        // The needle in its three pieces, the file's text between the
        // template's bytes, joined the way they are joined to search.
        Expr::FindText(f) if probes => {
            let mut pieces = Vec::new();
            if !f.before.is_empty() {
                pieces.push(bytes_lit(&f.before));
            }
            pieces.push(spelled(&f.text, probes)?);
            if !f.after.is_empty() {
                pieces.push(bytes_lit(&f.after));
            }
            format!("find({})", pieces.join(" + "))
        }
        Expr::Run { chars, negate } if probes => {
            format!("run({}{})", if *negate { "not " } else { "" }, bytes_hex(chars))
        }
        Expr::StreamLen(codec) if probes => format!("streamlen({})", codec.as_str()),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::Expr as E;

    #[test]
    fn brackets_appear_only_where_they_change_the_reading() {
        let sum = E::field("a").add(E::field("b"));
        assert_eq!(expr(&sum.clone().mul(E::lit(2))), "(a + b) * 2");
        assert_eq!(expr(&E::field("a").mul(E::lit(2)).add(E::field("b"))), "a * 2 + b");
        assert_eq!(expr(&E::field("a").sub(sum)), "a - (a + b)");
        // A mask binds tighter than a comparison and looser than a shift, so
        // the shape a bit field is written in needs no brackets at all.
        let field = E::field("w").shr(E::lit(3)).and(E::lit(0x3f));
        assert_eq!(expr(&field), "w >> 3 & 0x3f");
        assert_eq!(expr(&field.less_than(E::lit(4))), "w >> 3 & 0x3f < 4");
    }

    /// A real keeps its point, and the four that make and take apart a real
    /// are calls, so a scaled value reads as the formula a specification
    /// writes.
    /// A number only shown in hex is its width and the word hex, and the
    /// fields a structure says arrive shut or open anywhere are listed.
    #[test]
    fn a_hex_number_reads_as_its_width_and_hex() {
        let text = render(&crate::formats::template("proxmark-mfc").unwrap());
        assert!(text.contains("sak: u8be hex"), "{text}");
        assert!(text.contains("u16le hex"), "{text}");
        assert!(!text.contains("enum hex"), "{text}");
        assert!(text.contains("shut nibbles"), "{text}");
        assert!(text.contains("open anywhere memory"), "{text}");
    }

    #[test]
    fn real_expressions_read_as_written() {
        assert_eq!(expr(&E::real(1.0)), "1.0");
        assert_eq!(expr(&E::real(0.5)), "0.5");
        assert_eq!(expr(&E::real(-2.5)), "-2.5");
        assert_eq!(expr(&E::real(1e-7)), "1e-7");
        let worth = E::field("stored").mul(E::within(&["header", "scl_slope"])).add(E::within(&["header", "scl_inter"]));
        assert_eq!(expr(&worth), "stored * header.scl_slope + header.scl_inter");
        let grib = E::field("reference_value")
            .add(E::field("stored").mul(E::pow2(E::field("binary_scale_factor"))))
            .div(E::pow10(E::field("decimal_scale_factor")));
        assert_eq!(expr(&grib), "(reference_value + stored * pow2(binary_scale_factor)) / pow10(decimal_scale_factor)");
        let scale = E::real_text(E::within(&["card", "text"])).or(E::real(1.0));
        assert_eq!(expr(&scale), "real(card.text) or else 1.0");
        assert_eq!(expr(&E::trunc(E::field("vox_offset")).at_least(E::lit(0))), "max(trunc(vox_offset), 0)");
        assert_eq!(inline(&Ty::computed_real(E::field("a").mul(E::real(0.5)))).as_deref(), Some("computed real a * 0.5"));
        assert_eq!(Ty::computed_real(E::real(0.5)).display_name(), "computed real");
        // The panel and the IR text are one writer here too.
        for e in [worth, grib, scale] {
            assert_eq!(readable(&e), Some(expr(&e)));
        }
    }

    /// Text joined from a list's elements is written as a walk into every
    /// element and down to the field, with the separator after it.
    #[test]
    fn joined_text_reads_as_a_walk_into_every_element() {
        let path = E::join(E::tagged_in(E::field("fields"), &["id"], 3, &["value", "elems"]), &["bytes"], ".");
        assert_eq!(expr(&path), r#"join(fields[id = 3].value.elems[].bytes, ".")"#);
        assert_eq!(readable(&path), Some(expr(&path)));
        assert_eq!(expr(&E::join(E::field("names"), &[], "/")), r#"join(names[], "/")"#);
    }

    /// The archive entry a name points at: the records it is looked for
    /// among, and the expression that says which one. Written the way a search
    /// over a list is, with `data of` in front, so a reader can tell it from
    /// anything the entry holds.
    #[test]
    fn an_archive_entry_reads_as_the_records_and_the_name() {
        let held = E::entry_of(&["records"], E::field("key"));
        assert_eq!(expr(&held), "data of records[name = key]");
        // The name may be a path into an earlier field, and the whole is a
        // leaf, so arithmetic over it takes the brackets it needs.
        let deep = E::entry_of(&["archive", "records"], E::within(&["storage", "key"]));
        assert_eq!(expr(&deep), "data of archive.records[name = storage.key]");
        assert_eq!(expr(&deep.clone().add(E::lit(8))), "data of archive.records[name = storage.key] + 8");
        assert_eq!(expr(&E::lit(2).mul(deep.clone())), "2 * data of archive.records[name = storage.key]");
        // The panel and the IR text are one writer here as well.
        assert_eq!(readable(&deep), Some(expr(&deep)));
        // And it reads as a place to be at, which is what it is for.
        let run = Ty::at_space(deep, Ty::u8());
        assert_eq!(inline(&run).as_deref(), Some("at(data of archive.records[name = storage.key] from stream) u8be"));
    }

    #[test]
    fn a_four_letter_tag_reads_as_its_letters() {
        assert_eq!(int_lit(0x4948_4452), "'IHDR'");
        // Not a number that merely happens to be printable.
        assert_eq!(int_lit(0x3132), "12594");
        assert_eq!(int_lit(4), "4");
    }

    #[test]
    fn a_named_unset_value_writes_its_name_in_quotes() {
        let named = Ty::unset_int_named(Ty::u64(Endian::Little), u64::MAX as i128, "undefined");
        assert_eq!(inline(&named).as_deref(), Some("u64le unset 18446744073709551615 \"undefined\""));
        let float = Ty::unset_float_named(Ty::F32(Endian::Big), -12345.0, "missing");
        assert_eq!(inline(&float).as_deref(), Some("f32be unset -12345.0 \"missing\""));
        // Without a name the line is as it was.
        let plain = Ty::unset_int(Ty::u64(Endian::Little), 0);
        assert_eq!(inline(&plain).as_deref(), Some("u64le unset 0"));
        // Two arms that differ only in the name are not the same arm.
        assert_ne!(named, Ty::unset_int(Ty::u64(Endian::Little), u64::MAX as i128));
    }

    #[test]
    fn an_element_of_more_than_one_word_keeps_its_brackets() {
        let elem = Ty::Nullable { inner: Box::new(Ty::u32(Endian::Little)), unset: Unset::Int(0), name: None };
        let list = Ty::Array { elem: Box::new(elem), count: E::lit(4) };
        assert_eq!(inline(&list).as_deref(), Some("(u32le unset 0)[4]"));
        // One word takes the count bare.
        let plain = Ty::Array { elem: Box::new(Ty::u32(Endian::Big)), count: E::field("n") };
        assert_eq!(inline(&plain).as_deref(), Some("u32be[n]"));
    }

    #[test]
    fn a_template_renders_the_same_way_twice() {
        let t = Template::new("demo", Ty::u32(Endian::Big));
        assert_eq!(render(&t), render(&t));
        assert_eq!(render(&t), "template demo\n\nroot u32be\n");
    }

    /// The builder, the walk to the descriptions and the key, in that order.
    /// A key the template fixed is quoted, so it cannot read as a field of that
    /// name, and a walk into a stream is bracketed for the same reason.
    #[test]
    fn a_schema_reads_as_written() {
        let table = vec![
            Step::field("streamer_info"),
            Step::field("body"),
            Step::each(),
            Step::stream(),
            Step::field("members"),
            Step::field("elements"),
            Step::each(),
        ];
        let read = Ty::schema(
            "streamers",
            table.clone(),
            vec![KeyPart::Text(E::within(&["fClassName", "text"])), KeyPart::Int(E::field("version").and(E::lit(0x3fff)))],
        );
        assert_eq!(
            inline(&read).as_deref(),
            Some("schema(streamers from streamer_info.body[].(stream).members.elements[], key fClassName.text, version & 0x3fff)")
        );
        let fixed = Ty::schema("streamers", table, vec![KeyPart::TextLit("TList".into())]);
        assert!(inline(&fixed).expect("one line").ends_with("key \"TList\")"));
        // The declared type says only that the file will say.
        assert_eq!(read.display_name(), "schema");
    }

    /// A diagram key writes an enumeration as a hash, so a list of a thousand
    /// names does not go into every key that holds it. The key still tells
    /// two lists apart when one name differs, and the template text still
    /// writes every name.
    #[test]
    fn a_key_writes_an_enumeration_as_a_hash() {
        let colours = |third: &str| {
            Ty::structure("Pixel", vec![("colour", Ty::enumeration("Colour", Ty::u8(), &[(0, "red"), (1, "green"), (2, third)]))])
        };
        let (blue, black) = (ty_text(&colours("blue")), ty_text(&colours("black")));
        assert!(blue.contains("colour: u8be enum Colour {3 values, 0 spans, hash "), "{blue}");
        assert!(!blue.contains("green"), "{blue}");
        assert_ne!(blue, black);
        assert_eq!(blue, ty_text(&colours("blue")));
        let t = Template::new("pixel", colours("blue"));
        assert!(render(&t).contains("colour: u8be enum Colour {0 = red, 1 = green, 2 = blue}"), "{}", render(&t));
    }

    /// A header of one byte and two numbers, `wide` bits for the second.
    fn header(e: Endian, wide: u32) -> Ty {
        let b = Ty::UInt { bits: wide, endian: e };
        Ty::structure("Header", vec![("tag", Ty::u8()), ("count", Ty::u16(e)), ("offset", b)])
    }

    fn choice(arms: Vec<(i128, Ty)>) -> String {
        let root = Ty::structure("File", vec![("kind", Ty::u8()), ("header", Ty::switch(E::field("kind"), arms, Ty::Bytes(E::lit(0))))]);
        render(&Template::new("demo", root))
    }

    #[test]
    fn an_arm_the_same_as_an_earlier_one_is_one_line() {
        let text = choice(vec![(1, header(Endian::Little, 32)), (2, header(Endian::Little, 32))]);
        assert!(text.contains("\n    2 => same as case 1\n"), "{text}");
        assert_eq!(text.matches("Header {").count(), 1, "{text}");
        // A diagram key still writes both, so the keys do not change.
        let key = ty_text(&Ty::switch(E::field("k"), vec![(1, header(Endian::Little, 32)), (2, header(Endian::Little, 32))], Ty::u8()));
        assert_eq!(key.matches("Header {").count(), 2, "{key}");
    }

    #[test]
    fn an_arm_in_the_other_byte_order_says_which() {
        let text = choice(vec![(1, header(Endian::Little, 32)), (2, header(Endian::Big, 32))]);
        assert!(text.contains("\n    2 => same as case 1, but big-endian\n"), "{text}");
        assert_eq!(text.matches("Header {").count(), 1, "{text}");
        let text = choice(vec![(1, header(Endian::Big, 32)), (2, header(Endian::Little, 32))]);
        assert!(text.contains("\n    2 => same as case 1, but little-endian\n"), "{text}");
        // The default is an arm like any other.
        let root = Ty::switch(E::field("kind"), vec![(1, header(Endian::Big, 32))], header(Endian::Little, 32));
        let text = render(&Template::new("demo", Ty::structure("File", vec![("kind", Ty::u8()), ("header", root)])));
        assert!(text.contains("\n    _ => same as case 1, but little-endian\n"), "{text}");
    }

    #[test]
    fn arms_that_differ_in_anything_but_byte_order_are_both_written() {
        // One number wider.
        let text = choice(vec![(1, header(Endian::Little, 32)), (2, header(Endian::Big, 64))]);
        assert!(!text.contains("same as"), "{text}");
        assert_eq!(text.matches("Header {").count(), 2, "{text}");
        let text = choice(vec![(1, header(Endian::Little, 32)), (2, header(Endian::Little, 64))]);
        assert!(!text.contains("same as"), "{text}");
        // Every number flipped is not one byte order: case 1 made big-endian
        // would have `offset: u32be` as well.
        let mixed = |a: Endian, b: Endian| Ty::structure("Header", vec![("count", Ty::u16(a)), ("offset", Ty::u32(b))]);
        let text = choice(vec![(1, mixed(Endian::Little, Endian::Big)), (2, mixed(Endian::Big, Endian::Little))]);
        assert!(!text.contains("same as"), "{text}");
        // A byte or less is not byte order, so it has to match as it is.
        let nibble = |a: Endian, n: Endian| Ty::structure("Header", vec![("count", Ty::u16(a)), ("low", Ty::UInt { bits: 4, endian: n })]);
        let text = choice(vec![(1, nibble(Endian::Little, Endian::Little)), (2, nibble(Endian::Big, Endian::Big))]);
        assert!(!text.contains("same as"), "{text}");
        // A named type that has a big-endian counterpart has to be replaced by
        // it: keeping the little-endian one is not what the line says.
        let named = |a: Endian, rest: &str| Ty::structure("Header", vec![("count", Ty::u16(a)), ("rest", Ty::Named(rest.into()))]);
        let root = Ty::structure("File", vec![("kind", Ty::u8()), ("header", Ty::switch(E::field("kind"), vec![(1, named(Endian::Little, "Rest.le")), (2, named(Endian::Big, "Rest.le"))], Ty::Bytes(E::lit(0))))]);
        let text = render(&with_rest(Template::new("demo", root)));
        assert!(!text.contains("2 => same as"), "{text}");
    }

    /// `Rest.le` and its big-endian counterpart `Rest.be`, and `Other`, which
    /// is `Rest.be` with a field more.
    fn with_rest(t: Template) -> Template {
        let rest = |e: Endian| Ty::structure("Rest", vec![("a", Ty::u32(e)), ("b", Ty::u32(e))]);
        let other = vec![("a", Ty::u32(Endian::Big)), ("b", Ty::u32(Endian::Big)), ("c", Ty::u8())];
        t.with_type("Rest.le", rest(Endian::Little)).with_type("Rest.be", rest(Endian::Big)).with_type("Other", Ty::structure("Rest", other))
    }

    /// A named type with no counterpart stays as it is, so two arms that use
    /// it under one name are one in the other byte order.
    #[test]
    fn a_named_type_with_no_counterpart_stays_as_it_is() {
        let named = |a: Endian| Ty::structure("Header", vec![("count", Ty::u16(a)), ("rest", Ty::Named("Rest".into()))]);
        let text = choice(vec![(1, named(Endian::Little)), (2, named(Endian::Big))]);
        assert!(text.contains("\n    2 => same as case 1, but big-endian\n"), "{text}");
    }

    /// Two arms whose named types are counterparts are one, and so are the
    /// two types.
    #[test]
    fn named_types_in_two_byte_orders_are_written_once() {
        let named = |a: Endian, rest: &str| Ty::structure("Header", vec![("count", Ty::u16(a)), ("rest", Ty::Named(rest.into()))]);
        let arms = vec![(1, named(Endian::Little, "Rest.le")), (2, named(Endian::Big, "Rest.be"))];
        let root = Ty::structure("File", vec![("kind", Ty::u8()), ("header", Ty::switch(E::field("kind"), arms, Ty::Bytes(E::lit(0))))]);
        let text = render(&with_rest(Template::new("demo", root)));
        assert!(text.contains("\n    2 => same as case 1, but big-endian\n"), "{text}");
        // Rest.le is reached first, so it is the one written out, though it
        // comes after Rest.be in the list.
        assert!(text.contains("\ntype Rest.be = same as type Rest.le, but big-endian\n"), "{text}");
        assert!(text.contains("\ntype Rest.le = Rest {\n  a: u32le\n"), "{text}");
        // Other is not the counterpart of anything.
        assert!(text.contains("\ntype Other = Rest {\n"), "{text}");
    }

    /// A type that uses named types is the counterpart of another only when
    /// each named type it uses is the counterpart of the one in the same
    /// place, and a type that uses itself can be one.
    #[test]
    fn types_that_use_named_types_are_counterparts_through_them() {
        let node = |e: Endian, me: &str, rest: &str| {
            Ty::structure("Node", vec![("v", Ty::u16(e)), ("rest", Ty::Named(rest.into())), ("next", Ty::Named(me.into()))])
        };
        let root = Ty::structure("File", vec![("le", Ty::Named("Node.le".into())), ("be", Ty::Named("Node.be".into()))]);
        let t = with_rest(Template::new("demo", root))
            .with_type("Node.le", node(Endian::Little, "Node.le", "Rest.le"))
            .with_type("Node.be", node(Endian::Big, "Node.be", "Rest.be"));
        let text = render(&t);
        assert!(text.contains("\ntype Node.be = same as type Node.le, but big-endian\n"), "{text}");
        assert!(text.contains("\ntype Rest.be = same as type Rest.le, but big-endian\n"), "{text}");
        // One named type in the wrong place, and the two are both written out.
        let t = with_rest(Template::new("demo", root_of(&["Node.le", "Node.be"])))
            .with_type("Node.le", node(Endian::Little, "Node.le", "Rest.le"))
            .with_type("Node.be", node(Endian::Big, "Node.be", "Other"));
        let text = render(&t);
        assert!(!text.contains("type Node.be = same as"), "{text}");
        assert!(text.contains("\ntype Rest.be = same as type Rest.le, but big-endian\n"), "{text}");
        // A named type kept where its counterpart belongs is not the line's
        // reading either.
        let t = with_rest(Template::new("demo", root_of(&["Node.le", "Node.be"])))
            .with_type("Node.le", node(Endian::Little, "Node.le", "Rest.le"))
            .with_type("Node.be", node(Endian::Big, "Node.be", "Rest.le"));
        assert!(!render(&t).contains("type Node.be = same as"));
    }

    /// A structure with one field for each name, so the root reaches them in
    /// that order.
    fn root_of(names: &[&str]) -> Ty {
        Ty::structure("File", names.iter().enumerate().map(|(i, n)| (["a", "b", "c"][i], Ty::Named((*n).into()))).collect())
    }

    /// Every name a built-in template uses is one of its types, so a format
    /// that borrows another's part has taken the names with it.
    #[test]
    fn every_name_a_builtin_uses_is_one_of_its_types() {
        let mut missing = Vec::new();
        for name in crate::formats::builtin_names() {
            let Some(t) = crate::formats::builtin(name) else { continue };
            for ty in std::iter::once(&t.root).chain(t.types.values()) {
                let mut names = Vec::new();
                order_ty(&mut ty.clone(), None, &mut names);
                for n in names {
                    if !t.types.contains_key(&*n) {
                        missing.push(format!("{name} uses {n}"));
                    }
                }
            }
        }
        missing.dedup();
        assert!(missing.is_empty(), "{}", missing.join("\n"));
    }

    /// The ICC profile is one named type wherever a format carries one: a
    /// PNG reads it in iCCP, and in its EXIF thumbnail's APP2 segments and
    /// joined profile.
    #[test]
    fn an_icc_profile_is_written_once() {
        for name in ["png", "jpeg", "webp", "tiff", "flac"] {
            let text = render(&crate::formats::builtin(name).expect("a template"));
            assert_eq!(text.matches("\ntype icc.Profile = ").count(), 1, "{name}");
            assert_eq!(text.matches("ICCProfile {").count(), 1, "{name}");
        }
        let png = render(&crate::formats::builtin("png").expect("png"));
        assert_eq!(png.lines().filter(|l| l.ends_with(" icc.Profile")).count(), 3, "{png}");
    }

    /// A FlatBuffers table and offset say that the addresses their fields
    /// follow are the encoding's.
    #[test]
    fn a_flatbuffers_table_says_its_offsets_are_the_encodings() {
        let arrow = render(&crate::formats::builtin("arrow").expect("arrow"));
        let at = arrow.find("type arrow.Field").expect("arrow.Field is written");
        let field = &arrow[at..arrow[at + 1..].find("\ntype ").map_or(arrow.len(), |n| at + 1 + n)];
        assert!(field.contains("encoding offsets"), "{field}");
    }

    /// A type equal to one written out is one line, and a type that fits on
    /// one line is written out whatever it repeats.
    #[test]
    fn a_named_type_the_same_as_another_is_one_line() {
        let rest = || Ty::structure("Rest", vec![("a", Ty::u32(Endian::Little)), ("b", Ty::u32(Endian::Little))]);
        let t = Template::new("demo", root_of(&["B", "A", "C"]))
            .with_type("A", rest())
            .with_type("B", rest())
            .with_type("C", Ty::u32(Endian::Big))
            .with_type("D", Ty::u32(Endian::Big));
        let text = render(&t);
        assert!(text.contains("\ntype A = same as type B\n"), "{text}");
        assert!(text.contains("\ntype C = u32be\n") && text.contains("\ntype D = u32be\n"), "{text}");
    }

    /// What is already big-endian in case 1 stays so: a `peek` that reads a
    /// tag as big-endian in both arms is still what `but big-endian` says.
    #[test]
    fn a_number_already_in_that_byte_order_may_stay_as_it_is() {
        let probe = || Ty::computed(E::peek(32, Endian::Big));
        let arm = |e: Endian| Ty::structure("Header", vec![("count", Ty::u16(e)), ("tag", probe())]);
        let text = choice(vec![(1, arm(Endian::Little)), (2, arm(Endian::Big))]);
        assert!(text.contains("2 => same as case 1, but big-endian"), "{text}");
        // And the other way it is not: case 1 made little-endian would peek
        // little-endian.
        let text = choice(vec![(1, arm(Endian::Big)), (2, arm(Endian::Little))]);
        assert!(!text.contains("same as"), "{text}");
    }

    /// Arms that are the same `same as` line share one, in key order, where
    /// the first of them is, even with another arm between them.
    #[test]
    fn arms_the_same_as_one_arm_share_a_line() {
        let text = choice(vec![
            (1, header(Endian::Little, 32)),
            (2, header(Endian::Little, 32)),
            (3, header(Endian::Big, 32)),
            (4, header(Endian::Little, 32)),
            (5, header(Endian::Big, 32)),
        ]);
        assert!(text.contains("\n    2, 4 => same as case 1\n    3, 5 => same as case 1, but big-endian\n    _ => bytes[0]\n"), "{text}");
        // The `_` arm stays last and on its own line.
        let root = Ty::switch(E::field("kind"), vec![(1, header(Endian::Big, 32)), (2, header(Endian::Big, 32))], header(Endian::Big, 32));
        let text = render(&Template::new("demo", Ty::structure("File", vec![("kind", Ty::u8()), ("header", root)])));
        assert!(text.contains("\n    2 => same as case 1\n    _ => same as case 1\n"), "{text}");
    }

    /// A key that is there twice makes the order of the arms count, so only
    /// arms next to each other share a line.
    #[test]
    fn a_choice_with_a_key_twice_keeps_its_arms_in_order() {
        let text = choice(vec![
            (1, header(Endian::Little, 32)),
            (2, header(Endian::Little, 32)),
            (3, header(Endian::Little, 32)),
            (4, Ty::u8()),
            (2, header(Endian::Little, 32)),
        ]);
        assert!(text.contains("\n    2, 3 => same as case 1\n    4 => u8be\n    2 => same as case 1\n"), "{text}");
    }

    /// A list of keys too long for one line is folded the way any long line
    /// is, four spaces in, between keys, and never inside the `same as`.
    #[test]
    fn a_long_list_of_keys_is_folded() {
        let arms: Vec<(i128, Ty)> = (0..40).map(|k| (10 + k, header(Endian::Little, 32))).collect();
        let text = choice(arms);
        let at = text.find("    11, 12, 13").expect("one line of keys");
        let lines: Vec<&str> = text[at..].lines().take_while(|l| !l.trim_start().starts_with('_')).collect();
        assert!(lines.len() > 1, "{text}");
        assert!(lines.iter().all(|l| l.chars().count() <= WIDTH), "{text}");
        assert!(lines[1].starts_with("        "), "{text}");
        assert!(lines.last().is_some_and(|l| l.ends_with("49 => same as case 10")), "{text}");
    }

    #[test]
    fn a_repeat_inside_a_written_arm_is_shortened_too() {
        let inner = |wide: u32| {
            Ty::switch(E::field("data"), vec![(1, header(Endian::Little, wide)), (2, header(Endian::Big, wide))], Ty::Bytes(E::lit(0)))
        };
        let text = choice(vec![(1, inner(32)), (2, inner(64))]);
        assert_eq!(text.matches("      2 => same as case 1, but big-endian\n").count(), 2, "{text}");
        assert_eq!(text.matches("Header {").count(), 2, "{text}");
        // Two outer arms the same are one line, and what they hold is written once.
        let text = choice(vec![(1, inner(32)), (2, inner(32))]);
        assert!(text.contains("\n    2 => same as case 1\n"), "{text}");
        assert_eq!(text.matches("Header {").count(), 1, "{text}");
    }

    /// The section for one family on its own, as `render` writes it, with
    /// the kinds' lines counted from the section's first line.
    fn section(family: Family, words: &[&str]) -> (String, Vec<(usize, &'static str, Option<&'static str>)>) {
        let (mut out, mut marks) = (Vec::new(), Vec::new());
        write_decoder(&mut out, &mut marks, &mut Vec::new(), family, words);
        let mut wrapped = Vec::new();
        let mut starts = Vec::new();
        for l in &out {
            starts.push(wrapped.len());
            wrap_line(l, &mut wrapped);
        }
        for m in &mut marks {
            m.0 = starts[m.0];
        }
        (wrapped.join("\n"), marks)
    }

    /// A kind with two forms that differ only in width is one type with both
    /// widths, and one whose forms read differently is both, joined by `or`.
    #[test]
    fn a_kind_with_several_forms_is_one_line() {
        let (text, _) = section(Family::Deflate, &["deflate"]);
        assert!(text.starts_with("decoder deflate {\n  blocks: traced blocks {\n    block: repeat(any number) traced block {\n"), "{text}");
        assert!(text.contains("\n        literal: repeat(any number) codebits Huffman code (fixed or table)\n"), "{text}");
        assert!(text.contains("\n        end_of_block: codebits Huffman code (fixed or table)\n"), "{text}");
        assert!(text.contains("\n      bfinal: width(fixed) computed enum DeflateFinal {\n        0 = more blocks follow, 1 = the last block\n      }\n"), "{text}");
        assert!(text.contains("\n      code_length: repeat(any number) computed\n"), "{text}");
        let (text, _) = section(Family::Lzma, &["xz"]);
        assert!(text.starts_with("decoder lzma for xz {\n"), "{text}");
        assert!(text.contains("\n      properties: width(trace or nothing) computed\n"), "{text}");
        // A number or a record: the record is written out, after the number.
        let (text, _) = section(Family::Lz4, &["lz4 frame"]);
        assert!(text.contains("\n      token: computed or Symbol {\n        kind: computed 4 (not named) enum SymbolKind\n"), "{text}");
    }

    /// JPEG's blocks hold units, and a unit's codes are listed under it.
    #[test]
    fn a_jpeg_scan_lists_its_units_codes() {
        let (text, marks) = section(Family::JpegScan, &["jpeg baseline"]);
        assert!(
            text.starts_with("decoder jpegscan for jpeg baseline {\n  mcus: traced blocks {\n    mcu: repeat(any number) traced block {\n      unit: repeat(any number) traced unit {\n"),
            "{text}"
        );
        assert!(text.contains("\n        dc: codebits Huffman code (table) or codebits Huffman code and value bits (encoded)\n"), "{text}");
        assert!(text.contains("\n        ac: repeat(any number) codebits Huffman code and value bits (encoded)\n"), "{text}");
        assert!(text.contains("\n        eob: codebits Huffman code (table)\n"), "{text}");
        let lines: Vec<&str> = text.lines().collect();
        let dc = marks.iter().find(|m| m.1 == "jpegscan.dc").expect("a line for dc");
        assert_eq!(dc.2, Some("jpegscan.unit"));
        assert!(lines[dc.0].trim_start().starts_with("dc: "), "{}", lines[dc.0]);
    }

    /// Every kind of every family is reached from its blocks row and has a
    /// line that starts with its name, once under each row that lists it.
    #[test]
    fn every_kind_has_a_line_under_each_row_that_lists_it() {
        for &family in Family::ALL {
            let (text, marks) = section(family, &[family.as_str()]);
            let lines: Vec<&str> = text.lines().collect();
            for e in family.kinds() {
                let short = e.kind.split_once('.').unwrap().1;
                let parents: Vec<&str> = family.kinds().iter().filter(|p| p.children.contains(&e.role)).map(|p| p.kind).collect();
                let mine: Vec<_> = marks.iter().filter(|m| m.1 == e.kind).collect();
                assert!(!mine.is_empty(), "{} has no line\n{text}", e.kind);
                for m in &mine {
                    assert!(lines[m.0].trim_start().starts_with(&format!("{short}: ")), "{} is on {:?}", e.kind, lines[m.0]);
                }
                if e.role == Role::Blocks {
                    assert_eq!(mine.iter().map(|m| m.2).collect::<Vec<_>>(), vec![None], "{}", e.kind);
                } else {
                    let under: Vec<&str> = mine.iter().filter_map(|m| m.2).collect();
                    assert_eq!(under, parents, "{} under the wrong rows", e.kind);
                }
            }
            assert!(text.lines().all(|l| l.chars().count() <= WIDTH), "{text}");
        }
    }

    /// Two fields decoded by one family, and a third by another codec of it,
    /// make one section, which names both codecs.
    #[test]
    fn fields_on_one_family_print_one_section() {
        use crate::codec::Codec;
        let root = Ty::structure(
            "Two",
            vec![
                ("a", Ty::decoded(E::lit(4), Codec::Deflate, Ty::Bytes(E::lit(1)))),
                ("b", Ty::decoded(E::lit(4), Codec::Deflate, Ty::Bytes(E::lit(1)))),
                ("c", Ty::Named("Packed".into())),
            ],
        );
        let t = Template::new("two", root).with_type("Packed", Ty::decoded(E::lit(4), Codec::Zlib, Ty::Bytes(E::lit(1))));
        let text = render(&t);
        assert_eq!(text.matches("\ndecoder ").count(), 1, "{text}");
        assert!(text.contains("\n\ndecoder deflate for deflate, zlib {\n"), "{text}");
        // The records' enum is written once, between the named types and the
        // first section, and each record names only its own case.
        assert_eq!(text.matches("enum SymbolKind {").count(), 1, "{text}");
        assert!(text.contains("\n\nenum SymbolKind {\n  0 = literal, 1 = match, 2 = end of block,"), "{text}");
        assert!(text.find("enum SymbolKind {").unwrap() < text.find("\ndecoder ").unwrap(), "{text}");
        assert!(text.contains("\n        stored_data: Symbol {\n          kind: computed 3 (stored) enum SymbolKind\n"), "{text}");
        let kinds = kind_lines(&t);
        let lines: Vec<&str> = text.lines().collect();
        let literal = kinds.iter().find(|k| k.kind == "deflate.literal").unwrap();
        assert!(lines[literal.line].trim_start().starts_with("literal: "), "{}", lines[literal.line]);
        // A codec whose nodes have no kinds prints no section.
        let t = Template::new("one", Ty::decoded(E::lit(4), Codec::Zstd, Ty::Bytes(E::lit(1))));
        assert!(!render(&t).contains("decoder"), "{}", render(&t));
        assert!(!render(&t).contains("enum SymbolKind"), "{}", render(&t));
        assert!(kind_lines(&t).is_empty());
    }

    /// Every built-in's `decoded(...)` words that have a family are in exactly
    /// one section's head, and every kind's line starts with its name.
    #[test]
    fn every_decoded_word_is_in_one_section_head() {
        for name in crate::formats::builtin_names() {
            let Some(t) = crate::formats::builtin(name) else { continue };
            let text = render(&t);
            let heads: Vec<&str> = text.lines().filter(|l| l.starts_with("decoder ")).collect();
            let mut words = Vec::new();
            reach_decoders(&t.root, &mut |p| words.push((packing_family(p), packing_word(p), packing(p))));
            for ty in t.types.values() {
                reach_decoders(ty, &mut |p| words.push((packing_family(p), packing_word(p), packing(p))));
            }
            for (family, word, written) in words {
                assert!(written.starts_with(word), "{name}: {written} does not start with {word}");
                let Some(family) = family else { continue };
                let has = |h: &&&str| {
                    let rest = h.strip_prefix("decoder ").unwrap().strip_suffix(" {").unwrap();
                    match rest.split_once(" for ") {
                        Some((f, list)) => f == family.as_str() && list.split(", ").any(|w| w == word),
                        None => rest == family.as_str() && word == family.as_str(),
                    }
                };
                assert_eq!(heads.iter().filter(has).count(), 1, "{name}: decoded({word}) is not in one head of {heads:?}");
            }
            let lines: Vec<&str> = text.lines().collect();
            for k in kind_lines(&t) {
                let short = k.kind.split_once('.').unwrap().1;
                assert!(lines[k.line].trim_start().starts_with(&format!("{short}: ")), "{name}: {} is on {:?}", k.kind, lines[k.line]);
            }
        }
    }

    /// A template's text with every fold undone, so a clause can be found
    /// whole wherever the line broke.
    fn unfolded(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// The whole clause for every format that says what its embedded file is
    /// called. Only zip, tar and gzip are in the snapshots, and a
    /// `field_holds` on something that is not a structure would drop the
    /// clause without a word.
    #[test]
    fn every_embedded_file_clause_reads_as_chosen() {
        let any = ", or none for any other name";
        let cases = [
            ("zip", "basename of name".to_string()),
            ("tar", "basename of name if typeflag in (file, contiguous file), else none".to_string()),
            (
                "gzip",
                format!(
                    "basename of members[0].name if count of members == 1 and members[0].name != \"\", else the gzip \
                     file's own name with .gz removed or .tgz/.taz changed to .tar{any}"
                ),
            ),
            ("bzip2", format!("the bzip2 file's name with .bz2 removed or .tbz2/.tbz changed to .tar{any}")),
            ("xz", format!("the xz file's name with .xz removed or .txz changed to .tar{any}")),
            ("zstd", format!("the zstd file's name with .zst removed or .tzst changed to .tar{any}")),
            ("lzma", format!("the lzma file's name with .lzma removed or .tlz changed to .tar{any}")),
            ("compress", format!("the .Z file's name with .Z removed or .taz changed to .tar{any}")),
            ("zlib", format!("the zlib file's name with .zz removed{any}")),
        ];
        for (name, value) in cases {
            let text = unfolded(&render(&crate::formats::builtin(name).unwrap()));
            let clause = format!("embedded file, filename = {value}");
            assert!(text.contains(&clause), "{name} does not say: {clause}");
            assert_eq!(text.matches("embedded file, filename =").count(), 1, "{name}");
        }
    }

    /// In every format, a test of an enumeration that is compared with 0 or
    /// put after `not` is written as the opposite test, and a test of a
    /// true/false enumeration keeps its number. MP3 has the first, JPEG XL
    /// hundreds of the second.
    #[test]
    fn no_format_compares_a_named_test_with_zero() {
        let mut opposite = 0;
        for name in crate::formats::builtin_names() {
            let text = unfolded(&render(&crate::formats::builtin(name).unwrap()));
            opposite += text.matches(" not in (").count();
            for (at, _) in text.match_indices(" in (") {
                // A case name has no bracket in it, so the list ends at the
                // first one that closes.
                let test = &text[at..];
                let (list, after) = test.split_once(')').unwrap();
                assert!(!after.trim_start_matches(')').starts_with(" == 0"), "{name}: {list}) == 0");
                assert!(!matches!(list, " in (false" | " in (true"), "{name}: {list})");
                let before = &text[..at];
                let field = before.rfind([' ', '(']).map_or(0, |i| i + 1);
                // `not (a in (b) and c)` is the opposite of two tests, and stays.
                let alone = before[..field].ends_with("not (") && after.starts_with(')');
                assert!(!alone, "{name}: not ({}{list}))", &before[field..]);
            }
        }
        assert!(opposite > 0, "no format has one, so nothing here was tested");
    }

    /// A test of a field that is an enumeration is written with the names of
    /// its cases, when the numbers are every value those names stand for.
    #[test]
    fn a_test_of_an_enumeration_names_its_cases() {
        let kinds: &[(i128, &str)] =
            &[(0, "file"), (48, "file"), (49, "link"), (55, "contiguous file"), (16, "numbers"), (17, "numbers"), (3, "odd, name"), (5, "given in size"), (6, "5.1"), (7, "16:9")];
        let is = |v: i128| E::field("kind").equal_to(E::lit(v));
        let isnt = |v: i128| E::field("kind").not_equal(E::lit(v));
        let fields = vec![
            ("kind", Ty::Named(Arc::from("Kind"))),
            ("size", Ty::u8()),
            ("a", Ty::when(is(48).either(is(0)).either(is(55)), Ty::u8())),
            ("b", Ty::when(E::field("size").not_equal(E::lit(0)).both(is(49).either(is(48)).either(is(0))), Ty::u8())),
            ("c", Ty::when(is(16), Ty::u8())),
            ("d", Ty::when(is(48), Ty::u8())),
            ("e", Ty::when(is(3), Ty::u8())),
            ("f", Ty::when(is(9), Ty::u8())),
            ("g", Ty::when(is(49).negate(), Ty::u8())),
            ("h", Ty::when(E::field("size").equal_to(E::lit(1)), Ty::u8())),
            ("i", Ty::when(is(48).either(is(0)).either(is(9)), Ty::u8())),
            ("j", Ty::when(isnt(49).both(isnt(55)), Ty::u8())),
            ("k", Ty::when(is(5), Ty::u8())),
            ("l", Ty::when(is(7), Ty::u8())),
            ("opt", Ty::when(E::field("size").not_equal(E::lit(0)), Ty::Named(Arc::from("Kind")))),
            ("m", Ty::when(E::field("opt").equal_to(E::lit(49)), Ty::u8())),
            ("n", Ty::when(is(49).equal_to(E::lit(0)), Ty::u8())),
            ("o", Ty::when(isnt(49).both(isnt(55)).equal_to(E::lit(0)), Ty::u8())),
            ("q", Ty::when(is(16).equal_to(E::lit(0)), Ty::u8())),
            ("r", Ty::when(is(6), Ty::u8())),
            ("flag", Ty::enumeration("bool", Ty::u8(), &[(0, "false"), (1, "true")])),
            ("s", Ty::when(E::field("flag").equal_to(E::lit(0)), Ty::u8())),
            // Asked inside each entry, where `kind` is the entry's own number.
            ("entries", Ty::repeat(Ty::structure("Entry", vec![("kind", Ty::u8())]), Until::Cond(is(49)))),
        ];
        // Fields whose names grow a letter at a time, so that the fold of
        // their lines falls at every point of the test in turn.
        let long: Vec<String> = (0..24).map(|n| format!("p{}", "x".repeat(n))).collect();
        let size = |v: i128| E::field("size").not_equal(E::lit(v));
        let when = size(1).both(size(1)).both(size(1)).both(size(1)).both(is(48).either(is(0)).either(is(55)));
        let fields = fields.into_iter().chain(long.iter().map(|n| (n.as_str(), Ty::when(when.clone(), Ty::u8())))).collect();
        let t = Template::new("demo", Ty::structure("File", fields)).with_type("Kind", Ty::enumeration("Kind", Ty::u8(), kinds));
        let text = render(&t);
        for line in [
            "a: optional(when kind in (file, contiguous file)) u8be",
            // `in` binds as a comparison does, so the `or` lost its brackets.
            "b: optional(when size != 0 and kind in (link, file)) u8be",
            // 17 is `numbers` as well, and 0 is `file` as well.
            "c: optional(when kind == 16) u8be",
            "d: optional(when kind == 48) u8be",
            // A name with a comma, and a number with no name.
            "e: optional(when kind == 3) u8be",
            "f: optional(when kind == 9) u8be",
            // The opposite of a test, however it was said.
            "g: optional(when kind not in (link)) u8be",
            "n: optional(when kind not in (link)) u8be",
            "o: optional(when kind in (link, contiguous file)) u8be",
            // One that has to keep its numbers keeps them in the opposite too.
            "q: optional(when kind == 16 == 0) u8be",
            // Case 6 is named `5.1`, which is not a word.
            "r: optional(when kind == 6) u8be",
            // A flag's two names say no more than its two numbers.
            "s: optional(when flag == 0) u8be",
            "h: optional(when size == 1) u8be",
            // One number with no name keeps the whole test in numbers.
            "i: optional(when kind == 48 or kind == 0 or kind == 9) u8be",
            "j: optional(when kind not in (link, contiguous file)) u8be",
            // `in` inside the name would read as a second test.
            "k: optional(when kind == 5) u8be",
            // A colon would read as part of a ternary.
            "l: optional(when kind == 7) u8be",
            // An optional field is still an enumeration when it is there.
            "m: optional(when opt in (link)) u8be",
        ] {
            assert!(text.contains(line), "no {line:?} in\n{text}");
        }
        assert!(text.contains("entries: repeat(until kind == 49) Entry {"), "{text}");
        // A fold comes only after the comma between two cases.
        for line in text.lines() {
            let rest = line.trim_start();
            assert!(!line.ends_with(" kind") && !line.ends_with(" contiguous") && !rest.starts_with("in ("), "{text}");
            assert!(!line.contains(KEEP), "{line:?}");
        }
        assert!(text.contains("kind in (file,\n"), "{text}");
        // Outside a template, nothing says the field is an enumeration.
        assert_eq!(expr(&is(48).either(is(0))), "kind == 48 or kind == 0");
    }
}
